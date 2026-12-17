#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::state::*;
use crate::ui::*;
use crate::update;
use crate::win;
use crate::zapret::*;

#[link(name = "kernel32")]
extern "system" {
    fn CreatePipe(read: *mut isize, write: *mut isize, sec: *mut c_void, size: u32) -> i32;
    fn ReadFile(
        h: isize,
        buf: *mut c_void,
        len: u32,
        got: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn SetStdHandle(which: i32, handle: isize) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sec: *mut c_void,
        disp: u32,
        flags: u32,
        template: isize,
    ) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: isize, text: *const u16, cap: *const u16, flags: u32) -> i32;
    fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
}

const MB_YESNO: u32 = 0x0004;
const MB_ICONQUESTION: u32 = 0x0000_0020;
const IDYES: i32 = 6;

const BG_BASE: egui::Color32 = egui::Color32::from_rgb(17, 18, 21);
const BG_SECONDARY: egui::Color32 = egui::Color32::from_rgb(27, 29, 33);
const BG_BTN: egui::Color32 = egui::Color32::from_rgb(30, 32, 37);
const BORDER: egui::Color32 = egui::Color32::from_rgb(44, 47, 55);
const TEXT_NORMAL: egui::Color32 = egui::Color32::from_rgb(212, 215, 220);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(130, 136, 146);
const DOT_GREEN: egui::Color32 = egui::Color32::from_rgb(35, 165, 89);
const AMBER: egui::Color32 = egui::Color32::from_rgb(240, 178, 50);
const BTN_RED: egui::Color32 = egui::Color32::from_rgb(237, 66, 69);
const BTN_CYAN: egui::Color32 = egui::Color32::from_rgb(96, 145, 255);

fn action_color(act: &Action) -> egui::Color32 {
    match act {
        Action::StartZapret | Action::StartTgp => DOT_GREEN,
        Action::StopZapret | Action::StopTgp | Action::StopAll => BTN_RED,
        Action::DiagZ | Action::DiagT | Action::Tests | Action::Ping | Action::StatusZ => BTN_CYAN,
        Action::ToggleUpd | Action::UpdateZ | Action::UpdateUI => AMBER,
        Action::ReplaceFakes | Action::UpdateIpset | Action::UpdateHosts => AMBER,
        Action::InstallService => DOT_GREEN,
        Action::RemoveService => BTN_RED,
        _ => TEXT_NORMAL,
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    StartZapret,
    StopZapret,
    StartTgp,
    StopTgp,
    StopAll,
    ToggleAuto,
    SetAuto(bool),
    SetGame(String),
    SetIpset(String),
    CycleGame,
    CycleIpset,
    ToggleUpd,
    ReplaceFakes,
    StatusZ,
    InstallService,
    RemoveService,
    UpdateIpset,
    UpdateHosts,
    UacMin,
    DiagZ,
    DiagT,
    Tests,
    Ping,
    UpdateZ,
    UpdateUI,
    SelectZVersion(String),
    SelectStrategy(String),
}

#[derive(Default)]
pub struct GuiShared {
    pub log: Mutex<Vec<String>>,
    pub busy: AtomicIsize,
    pub quit: AtomicIsize,
    pub auto_on: AtomicBool,
    pub game: Mutex<String>,
    pub ipset: Mutex<String>,
    pub strategy: Mutex<String>,
    pub strategies: Mutex<Vec<(String, String)>>,
    pub z_on: AtomicIsize,
    pub t_on: AtomicIsize,
    pub t_port: AtomicIsize,
    pub ppp: AtomicU32,
    pub want_h: AtomicU32,
    pub app_ver: Mutex<String>,
    pub z_ver: Mutex<String>,
    pub tgp_ver: Mutex<String>,
    pub z_versions: Mutex<Vec<(String, String)>>,
}

static SHARED: OnceLock<Arc<GuiShared>> = OnceLock::new();
static TX: OnceLock<Sender<Action>> = OnceLock::new();

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c2 in chars.by_ref() {
                    if c2.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn spawn_pipe_reader(read_h: isize, shared: Arc<GuiShared>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut rest = String::new();
        loop {
            let mut got = 0u32;
            let ok = unsafe {
                ReadFile(
                    read_h,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || got == 0 {
                break;
            }
            let s = String::from_utf8_lossy(&buf[..got as usize]).to_string();
            let clean = strip_ansi(&s);
            rest.push_str(&clean);
            let mut log = shared.log.lock().unwrap_or_else(|e| e.into_inner());
            let mut start = 0usize;
            for (i, ch) in rest.char_indices() {
                if ch == '\n' {
                    let line = rest[start..i].trim_end_matches('\r').trim_end().to_string();
                    if !line.is_empty() {
                        log.push(line);
                    }
                    start = i + 1;
                }
            }
            if start > 0 {
                rest.drain(..start);
            }
            if log.len() > 3000 {
                log.drain(..1000);
            }
        }
    });
}

pub fn init_output_nul() {
    unsafe {
        let nul = CreateFileW(
            win::w("NUL").as_ptr(),
            0x4000_0000,
            0,
            std::ptr::null_mut(),
            3,
            0x8000_0000,
            0,
        );
        if nul != 0 && nul != -1 {
            SetStdHandle(-11, nul);
            SetStdHandle(-12, nul);
        }
    }
}

pub fn init_capture() -> Receiver<Action> {
    let shared = Arc::new(GuiShared::default());
    let (tx, rx) = channel::<Action>();
    let _ = SHARED.set(shared.clone());
    let _ = TX.set(tx);
    unsafe {
        let mut read_h = 0isize;
        let mut write_h = 0isize;
        if CreatePipe(&mut read_h, &mut write_h, std::ptr::null_mut(), 65536) != 0 && write_h != 0 {
            SetStdHandle(-11, write_h);
            SetStdHandle(-12, write_h);
        }
        if read_h != 0 {
            spawn_pipe_reader(read_h, shared.clone());
        }
    }
    rx
}

pub fn msg_box(title: &str, text: &str, flags: u32) {
    let t = win::w(title);
    let x = win::w(text);
    unsafe {
        MessageBoxW(0, x.as_ptr(), t.as_ptr(), flags);
    }
}

fn confirm(text: &str) -> bool {
    let t = win::w(text);
    let c = win::w("UNLOCK INTERNET");
    unsafe { MessageBoxW(0, t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

fn send_action(act: Action) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(act);
    }
}

fn refresh_status_line(p: &P, shared: &Arc<GuiShared>) {
    let z = zapret_running();
    let (h, port) = tg_defaults(p);
    let t = crate::tgproxy::tgproxy_running(p, &h, port);
    let auto = get_autostart();
    let game = get_game_filter(p);
    let ipset = get_ipset_state(p);
    shared.z_on.store(z as isize, Ordering::Relaxed);
    shared.t_on.store(t as isize, Ordering::Relaxed);
    shared.t_port.store(port as isize, Ordering::Relaxed);
    shared.auto_on.store(auto, Ordering::Relaxed);
    *shared.app_ver.lock().unwrap_or_else(|e| e.into_inner()) = get_app_version(p);
    *shared.z_ver.lock().unwrap_or_else(|e| e.into_inner()) = get_zapret_version(p);
    *shared.tgp_ver.lock().unwrap_or_else(|e| e.into_inner()) = get_tgproxy_version(p);
    *shared.game.lock().unwrap_or_else(|e| e.into_inner()) = game;
    *shared.ipset.lock().unwrap_or_else(|e| e.into_inner()) = ipset;
    let vals = get_last_values(p);
    let mut strats: Vec<(String, String)> = zapret_bats(p)
        .iter()
        .map(|b| {
            let stem = b
                .file_stem()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            (stem, b.to_string_lossy().to_string())
        })
        .collect();
    strats.sort();
    let strat = if vals.bat.is_empty() {
        strats
            .first()
            .map(|(s, _)| s.clone())
            .unwrap_or_else(|| "none".to_string())
    } else {
        std::path::Path::new(&vals.bat)
            .file_stem()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "none".to_string())
    };
    *shared.strategy.lock().unwrap_or_else(|e| e.into_inner()) = strat;
    *shared.strategies.lock().unwrap_or_else(|e| e.into_inner()) = strats;
}

/// Greedy word wrap at `max` characters, so lines never overflow the log pane.
fn wrap_chars(line: &str, max: usize) -> Vec<String> {
    if line.chars().count() <= max {
        return vec![line.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in line.split_inclusive(' ') {
        if cur.chars().count() + word.chars().count() > max && !cur.is_empty() {
            out.push(cur.trim_end().to_string());
            cur.clear();
        }
        cur.push_str(word);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim_end().to_string());
    }
    if out.is_empty() {
        out.push(line.to_string());
    }
    out
}

/// Splits one log line into colored pieces, llama-UI style: blue timestamp,
/// magenta [tag], severity words colored (warning yellow, error red, ok green),
/// the rest in plain white.
fn log_line_parts(line: &str) -> Vec<egui::RichText> {
    const TS: egui::Color32 = egui::Color32::from_rgb(96, 145, 255);
    const MAGENTA: egui::Color32 = egui::Color32::from_rgb(205, 105, 230);
    const GREEN: egui::Color32 = egui::Color32::from_rgb(105, 210, 120);
    const YELLOW: egui::Color32 = egui::Color32::from_rgb(230, 190, 90);
    const RED: egui::Color32 = egui::Color32::from_rgb(255, 95, 95);
    const WHITE: egui::Color32 = egui::Color32::from_rgb(222, 222, 228);
    let mono = |t: String, c: egui::Color32| egui::RichText::new(t).monospace().size(11.0).color(c);
    let mut parts: Vec<egui::RichText> = Vec::new();
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    if !indent.is_empty() {
        parts.push(mono(indent.to_string(), WHITE));
    }
    let b = trimmed.as_bytes();
    let ts = if b.len() >= 8
        && b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[2] == b':'
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit()
        && b[5] == b':'
        && b[6].is_ascii_digit()
        && b[7].is_ascii_digit()
    {
        8
    } else {
        0
    };
    if ts > 0 {
        parts.push(mono(trimmed[..ts].to_string(), TS));
    }
    let mut rest = &trimmed[ts..];
    if rest.starts_with('[') {
        if let Some(end) = rest.find(']') {
            parts.push(mono(rest[..end + 1].to_string(), MAGENTA));
            rest = &rest[end + 1..];
        }
    }
    let mut plain = String::new();
    let flush = |plain: &mut String, parts: &mut Vec<egui::RichText>| {
        if !plain.is_empty() {
            parts.push(mono(plain.clone(), WHITE));
            plain.clear();
        }
    };
    for word in rest.split_inclusive(' ') {
        let w = word.trim_end_matches(' ');
        let tail = &word[w.len()..];
        let color = match w.to_uppercase().as_str() {
            "WARNING" | "WARN" | "[!]" => Some(YELLOW),
            "ERROR" | "FAILED" | "FAIL" | "CRITICAL" | "[X]" => Some(RED),
            "[OK]" | "OK" => Some(GREEN),
            _ => None,
        };
        match color {
            Some(c) => {
                flush(&mut plain, &mut parts);
                parts.push(mono(format!("{}{}", w, tail), c));
            }
            None => plain.push_str(word),
        }
    }
    flush(&mut plain, &mut parts);
    if parts.is_empty() {
        parts.push(mono(line.to_string(), WHITE));
    }
    parts
}

fn fname(path: &std::path::Path) -> String {
    path.file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn run_action(act: &Action, p: &P, shared: &Arc<GuiShared>) {
    match act {
        Action::StartZapret => {
            let bats = zapret_bats(p);
            if bats.is_empty() {
                write_c(
                    &format!("[X] no .bat profiles in {}", p.zapret.display()),
                    RED,
                );
            } else {
                let vals = get_last_values(p);
                let bat = if !vals.bat.is_empty() && std::path::Path::new(&vals.bat).exists() {
                    std::path::PathBuf::from(&vals.bat)
                } else {
                    bats[0].clone()
                };
                write_c(&format!("[zapret] starting: {}", fname(&bat)), CYAN);
                start_zapret(p, &bat);
            }
        }
        Action::StopZapret => {
            write_c("[zapret] stopping (incl. external)...", YELLOW);
            stop_zapret(p);
        }
        Action::StartTgp => {
            let (h, port, secret) = current_tg_identity(p);
            write_c(&format!("[tg-proxy] starting on {}:{} ...", h, port), CYAN);
            let _ = crate::tgproxy::start_tgproxy(p, &h, port, &secret);
        }
        Action::StopTgp => {
            write_c("[tg-proxy] stopping (incl. external)...", YELLOW);
            crate::tgproxy::stop_tgproxy(p);
        }
        Action::StopAll => {
            write_c("[all] stopping everything (incl. external)...", YELLOW);
            kill_all(p);
        }
        Action::ToggleAuto => {
            let on = !get_autostart();
            if set_autostart(on) {
                write_c(
                    &format!("[ok] autostart {}", if on { "enabled" } else { "disabled" }),
                    GREEN,
                );
            } else {
                write_c("[X] autostart toggle failed (registry)", RED);
            }
        }
        Action::SetAuto(on) => {
            if set_autostart(*on) {
                write_c(
                    &format!(
                        "[ok] autostart {}",
                        if *on { "enabled" } else { "disabled" }
                    ),
                    GREEN,
                );
            } else {
                write_c("[X] autostart toggle failed (registry)", RED);
            }
        }
        Action::SetGame(mode) => {
            set_game_filter(p, mode);
            write_c(
                &format!(
                    "[ok] game filter: {} (restart zapret to apply)",
                    get_game_filter(p)
                ),
                GREEN,
            );
        }
        Action::SetIpset(mode) => {
            if set_ipset(p, mode) {
                write_c(
                    &format!(
                        "[ok] ipset: {} (restart zapret to apply)",
                        get_ipset_state(p)
                    ),
                    GREEN,
                );
            } else {
                write_c("[X] ipset change failed (no backup)", RED);
            }
        }
        Action::CycleGame => {
            let cur = get_game_filter(p);
            let next = match cur.as_str() {
                "disabled" => "all",
                "(TCP+UDP)" => "tcp",
                "(TCP)" => "udp",
                "(UDP)" => "",
                _ => "all",
            };
            set_game_filter(p, next);
            write_c(
                &format!(
                    "[ok] game filter: {} (restart zapret to apply)",
                    get_game_filter(p)
                ),
                GREEN,
            );
        }
        Action::CycleIpset => {
            let cur = get_ipset_state(p);
            let next = match cur.as_str() {
                "loaded" => "none",
                "none" => "any",
                _ => "loaded",
            };
            if set_ipset(p, next) {
                write_c(
                    &format!(
                        "[ok] ipset: {} (restart zapret to apply)",
                        get_ipset_state(p)
                    ),
                    GREEN,
                );
            } else {
                write_c("[X] ipset change failed (no backup)", RED);
            }
        }
        Action::ToggleUpd => {
            let on = !get_check_updates(p);
            set_check_updates(p, on);
            write_c(
                &format!("[ok] auto-update check: {}", if on { "on" } else { "off" }),
                GREEN,
            );
        }
        Action::ReplaceFakes => {
            replace_fakes_auto(p);
        }
        Action::StatusZ => {
            check_status(p);
        }
        Action::InstallService => {
            let sp = shared
                .strategy
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let bat = if sp.is_empty() {
                get_last_values(p).bat
            } else {
                sp
            };
            let bp = std::path::Path::new(&bat);
            if !bp.exists() {
                write_c("[X] strategy bat not found, pick STRATEGY first", RED);
            } else if install_service(p, bp) {
                write_c("[ok] zapret service installed and started", GREEN);
            } else {
                write_c("[X] service install failed (admin rights required?)", RED);
            }
        }
        Action::RemoveService => {
            remove_service(p);
        }
        Action::UpdateIpset => {
            update_ipset(p);
        }
        Action::UpdateHosts => {
            update_hosts();
        }
        Action::UacMin => {
            if set_uac_min() {
                write_c("[ok] UAC prompts minimized", GREEN);
            } else {
                write_c("[X] UAC minimize failed", RED);
            }
        }
        Action::DiagZ => {
            diagnose_zapret(p);
        }
        Action::DiagT => {
            crate::tgproxy::diagnose_tgproxy(p);
        }
        Action::Tests => {
            run_zapret_tests(p);
        }
        Action::Ping => {
            crate::ping::ping_all(&|| {});
        }
        Action::UpdateZ => {
            if update::update_zapret(p) {
                write_c("[ok] zapret updated", GREEN);
            } else {
                write_c("[X] zapret update failed", RED);
            }
        }
        Action::SelectZVersion(tag) => {
            if tag == &get_zapret_version(p) {
                write_c(&format!("[ok] zapret {} already installed", tag), GREEN);
                return;
            }
            let url = {
                let versions = shared.z_versions.lock().unwrap_or_else(|e| e.into_inner());
                versions
                    .iter()
                    .find(|(t, _)| t == tag)
                    .map(|(_, u)| u.clone())
            };
            let url = match url {
                Some(u) => u,
                None => match update::fetch_zapret_versions()
                    .into_iter()
                    .find(|(t, _)| t == tag)
                {
                    Some((_, u)) => u,
                    None => {
                        write_c(&format!("[X] version {} not found in releases", tag), RED);
                        return;
                    }
                },
            };
            write_c(&format!("[zapret] switching to version {} ...", tag), CYAN);
            if update::install_zapret_version(p, tag, &url) {
                write_c("[ok] zapret version applied", GREEN);
            } else {
                write_c("[X] zapret version install failed", RED);
            }
        }
        Action::UpdateUI => {
            write_c("[update] updating unlock-internet...", CYAN);
            if update::update_unlock_internet(p) {
                write_c("[ok] updated — restarting app...", CYAN);
                let exe = std::env::current_exe().unwrap_or_default();
                let _ = std::process::Command::new(exe).current_dir(&p.root).spawn();
                shared.quit.store(1, Ordering::Relaxed);
            } else {
                write_c("[X] update failed or cancelled", RED);
            }
        }
        Action::SelectStrategy(path) => {
            set_zapret_bat(p, path);
            write_c(
                &format!(
                    "[zapret] strategy selected: {}",
                    fname(std::path::Path::new(path))
                ),
                GREEN,
            );
        }
    }
}

fn worker(p: P, shared: Arc<GuiShared>, rx: Receiver<Action>) {
    shared.busy.store(1, Ordering::Relaxed);
    write_c(&format!("[init] root: {}", p.root.display()), GRAY);
    write_c(
        "[init] closing this window leaves services running — use STOP EVERYTHING to stop them",
        GRAY,
    );
    if read_last_cfg(&p).is_some() {
        write_c("[auto] restoring last config (zapret + tg-proxy)...", CYAN);
        crate::auto_launch(&p);
    }
    refresh_status_line(&p, &shared);
    let shared_v = shared.clone();
    std::thread::spawn(move || {
        let list = update::fetch_zapret_versions();
        if !list.is_empty() {
            *shared_v
                .z_versions
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = list;
        }
    });
    shared.busy.store(0, Ordering::Relaxed);

    loop {
        match rx.recv_timeout(Duration::from_millis(700)) {
            Ok(act) => {
                shared.busy.store(1, Ordering::Relaxed);
                run_action(&act, &p, &shared);
                shared.busy.store(0, Ordering::Relaxed);
                refresh_status_line(&p, &shared);
            }
            Err(RecvTimeoutError::Timeout) => {
                refresh_status_line(&p, &shared);
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn tab_buttons(tab: Tab) -> Vec<(&'static str, Action)> {
    match tab {
        Tab::Zapret => vec![
            ("ZAPRET TESTS", Action::Tests),
            ("DIAGNOSE ZAPRET", Action::DiagZ),
            ("AUTO-UPDATE CHECK", Action::ToggleUpd),
            ("UPDATE ZAPRET", Action::UpdateZ),
            ("REPLACE FAKES", Action::ReplaceFakes),
            ("UPDATE IPSET", Action::UpdateIpset),
            ("UPDATE HOSTS", Action::UpdateHosts),
            ("SERVICE STATUS", Action::StatusZ),
            ("INSTALL SERVICE", Action::InstallService),
            ("REMOVE SERVICE", Action::RemoveService),
        ],
        Tab::TgProxy => vec![
            ("DIAGNOSE TG-PROXY", Action::DiagT),
            ("PING RESOURCES", Action::Ping),
        ],
        Tab::System => vec![
            ("AUTOSTART", Action::ToggleAuto),
            ("STOP EVERYTHING", Action::StopAll),
            ("UAC MINIMIZE", Action::UacMin),
            ("UPDATE APP", Action::UpdateUI),
        ],
    }
}

fn draw_wire_planet(painter: &egui::Painter, rect: egui::Rect) {
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    let t = T0
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f32();
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0 - 2.0;
    let rot = t * 0.6;
    let tilt: f32 = -0.3;
    let (sr, cr) = (rot.sin(), rot.cos());
    let (st, ct) = (tilt.sin(), tilt.cos());
    let front = egui::Color32::from_rgba_unmultiplied(205, 209, 220, 175);
    let back = egui::Color32::from_rgba_unmultiplied(115, 119, 132, 70);
    let proj = |p: (f32, f32, f32)| -> (egui::Pos2, f32) {
        let xr = p.0 * cr + p.2 * sr;
        let zr = -p.0 * sr + p.2 * cr;
        let yr = p.1 * ct - zr * st;
        let z2 = p.1 * st + zr * ct;
        (egui::pos2(c.x + r * xr, c.y + r * yr), z2)
    };
    let seg = |a: (f32, f32, f32), b: (f32, f32, f32)| {
        let (pa, za) = proj(a);
        let (pb, zb) = proj(b);
        let col = if (za + zb) * 0.5 > 0.0 { front } else { back };
        painter.line_segment([pa, pb], egui::Stroke::new(1.0, col));
    };
    let nm = 12;
    for i in 0..nm {
        let lam = i as f32 * std::f32::consts::TAU / nm as f32;
        let (sl, cl) = (lam.sin(), lam.cos());
        let mut prev: Option<(f32, f32, f32)> = None;
        for j in 0..=20 {
            let th = j as f32 * std::f32::consts::PI / 20.0;
            let p = (th.sin() * sl, -th.cos(), th.sin() * cl);
            if let Some(q) = prev {
                seg(q, p);
            }
            prev = Some(p);
        }
    }
    for k in 1..6 {
        let th = k as f32 * std::f32::consts::PI / 6.0;
        let (s, y) = (th.sin(), -th.cos());
        let mut prev: Option<(f32, f32, f32)> = None;
        for j in 0..=36 {
            let ph = j as f32 * std::f32::consts::TAU / 36.0;
            let p = (s * ph.sin(), y, s * ph.cos());
            if let Some(q) = prev {
                seg(q, p);
            }
            prev = Some(p);
        }
    }
}

fn load_font(path: &str) -> Option<Arc<egui::FontData>> {
    let bytes = std::fs::read(path).ok()?;
    Some(Arc::new(egui::FontData::from_owned(bytes)))
}

fn install(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_BASE;
    visuals.faint_bg_color = BG_SECONDARY;
    visuals.extreme_bg_color = egui::Color32::from_rgb(9, 10, 12);
    visuals.text_edit_bg_color = Some(BG_BTN);
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(33, 35, 40);
    visuals.widgets.noninteractive.weak_bg_fill = egui::Color32::from_rgb(33, 35, 40);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_NORMAL);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.inactive.weak_bg_fill = BG_BTN;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_NORMAL);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(45, 48, 56);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(88, 101, 242);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(4);
    visuals.widgets.open.weak_bg_fill = egui::Color32::from_rgb(45, 48, 56);
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, BORDER);
    ctx.set_visuals(visuals);

    let mut fonts = egui::FontDefinitions::default();
    let mut has_custom = false;
    if let Some(segoe) = load_font("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe".to_owned(), segoe);
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".to_owned());
        has_custom = true;
    }
    if let Some(consolas) = load_font("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert("consolas".to_owned(), consolas);
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
        has_custom = true;
    }
    if has_custom {
        ctx.set_fonts(fonts);
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Zapret,
    TgProxy,
    System,
}

struct UnlockApp {
    p: P,
    lines: Vec<String>,
    tab: Tab,
    show_log: bool,
    size_set: bool,
}

impl UnlockApp {
    fn new(p: P) -> Self {
        Self {
            p,
            lines: Vec::new(),
            tab: Tab::Zapret,
            show_log: true,
            size_set: false,
        }
    }
}

impl eframe::App for UnlockApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let shared = match SHARED.get() {
            Some(s) => s.clone(),
            None => return,
        };
        if shared.quit.load(Ordering::Relaxed) != 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let mut all = drain_logq();
        {
            let mut cap = shared.log.lock().unwrap_or_else(|e| e.into_inner());
            all.extend(cap.drain(..));
        }
        if !all.is_empty() {
            self.lines.extend(all);
            if self.lines.len() > 1500 {
                self.lines.drain(..500);
            }
        }

        let busy = shared.busy.load(Ordering::Relaxed) != 0;
        let auto_on = shared.auto_on.load(Ordering::Relaxed);
        let game = shared
            .game
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let ipset = shared
            .ipset
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let z_on = shared.z_on.load(Ordering::Relaxed) != 0;
        let t_on = shared.t_on.load(Ordering::Relaxed) != 0;
        let t_port = shared.t_port.load(Ordering::Relaxed);

        let strat = shared
            .strategy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let strategies = shared
            .strategies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let app_ver = shared
            .app_ver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let z_ver = shared
            .z_ver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let tgp_ver = shared
            .tgp_ver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let z_versions = shared
            .z_versions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        egui::CentralPanel::default().show(ui, |ui| {
            const PLANET: f32 = 56.0;
            let content_top = ui.cursor().min.y;
            let full = ui.available_rect_before_wrap();
            ui.add(egui::Label::new(egui::WidgetText::concat(
                ui,
                vec![
                    egui::RichText::new("UNLOCK INTERNET")
                        .strong()
                        .size(16.0)
                        .color(TEXT_NORMAL),
                    egui::RichText::new(format!("  v{}", app_ver))
                        .color(TEXT_MUTED)
                        .size(12.0),
                ],
            )));
            let pr = egui::Rect::from_min_size(
                egui::pos2(full.max.x - PLANET, content_top),
                egui::vec2(PLANET, PLANET),
            );
            draw_wire_planet(ui.painter(), pr);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let z_btn = ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.active.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = if z_on {
                        egui::Color32::from_rgb(21, 40, 28)
                    } else {
                        BG_BTN
                    };
                    ui.visuals_mut().widgets.hovered.weak_bg_fill = if z_on {
                        egui::Color32::from_rgb(32, 62, 44)
                    } else {
                        egui::Color32::from_rgb(45, 48, 56)
                    };
                    ui.visuals_mut().widgets.active.weak_bg_fill = if z_on {
                        egui::Color32::from_rgb(40, 80, 56)
                    } else {
                        egui::Color32::from_rgb(55, 58, 68)
                    };
                    ui.add(
                        egui::Button::new(
                            egui::RichText::new("● ZAPRET")
                                .color(if z_on { DOT_GREEN } else { TEXT_MUTED })
                                .strong()
                                .size(12.0),
                        )
                        .stroke(egui::Stroke::new(
                            1.0,
                            if z_on { DOT_GREEN } else { BORDER },
                        )),
                    )
                })
                .inner;
                if z_btn.clicked() && !busy {
                    send_action(if z_on {
                        Action::StopZapret
                    } else {
                        Action::StartZapret
                    });
                }
                let t_btn = ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.active.corner_radius = egui::CornerRadius::same(10);
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = if t_on {
                        egui::Color32::from_rgb(21, 40, 28)
                    } else {
                        BG_BTN
                    };
                    ui.visuals_mut().widgets.hovered.weak_bg_fill = if t_on {
                        egui::Color32::from_rgb(32, 62, 44)
                    } else {
                        egui::Color32::from_rgb(45, 48, 56)
                    };
                    ui.visuals_mut().widgets.active.weak_bg_fill = if t_on {
                        egui::Color32::from_rgb(40, 80, 56)
                    } else {
                        egui::Color32::from_rgb(55, 58, 68)
                    };
                    ui.add(
                        egui::Button::new(
                            egui::RichText::new(format!("● TG-PROXY :{}", t_port))
                                .color(if t_on { DOT_GREEN } else { TEXT_MUTED })
                                .strong()
                                .size(12.0),
                        )
                        .stroke(egui::Stroke::new(
                            1.0,
                            if t_on { DOT_GREEN } else { BORDER },
                        )),
                    )
                })
                .inner;
                if t_btn.clicked() && !busy {
                    send_action(if t_on {
                        Action::StopTgp
                    } else {
                        Action::StartTgp
                    });
                }
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let p_cb = self.p.clone();
                egui::ComboBox::from_id_salt("hdr_zver")
                    .selected_text(format!("zapret v{}", z_ver))
                    .width(128.0)
                    .show_ui(ui, |ui| {
                        if z_versions.is_empty() {
                            ui.label(
                                egui::RichText::new("loading releases...")
                                    .color(TEXT_MUTED)
                                    .size(12.0),
                            );
                        }
                        for (tag, _) in &z_versions {
                            let cached = update::zapret_zip_cached(&p_cb, tag);
                            let label = if cached {
                                format!("{}  (cached)", tag)
                            } else {
                                tag.clone()
                            };
                            if ui.selectable_label(tag == &z_ver, label).clicked() && !busy {
                                if tag != &z_ver {
                                    send_action(Action::SelectZVersion(tag.clone()));
                                }
                                ui.close();
                            }
                        }
                    });
                ui.label(egui::RichText::new("|").color(TEXT_MUTED).size(12.0));
                ui.label(
                    egui::RichText::new(format!("tg-proxy v{}", tgp_ver))
                        .color(TEXT_MUTED)
                        .size(12.0),
                );
            });
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.visuals_mut().widgets.noninteractive.bg_stroke =
                    egui::Stroke::new(1.0, BORDER);
                ui.separator();
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.selectable_value(&mut self.tab, Tab::Zapret, "ZAPRET");
                ui.selectable_value(&mut self.tab, Tab::TgProxy, "TG-PROXY");
                ui.selectable_value(&mut self.tab, Tab::System, "SETTINGS");
            });
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.visuals_mut().widgets.noninteractive.bg_stroke =
                    egui::Stroke::new(1.0, BORDER);
                ui.separator();
            });
            ui.add_space(4.0);
            if self.tab == Tab::Zapret {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("STRATEGY:").color(TEXT_MUTED).size(12.0));
                egui::ComboBox::from_id_salt("strategy_dd")
                    .selected_text(strat.clone())
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        if strategies.is_empty() {
                            ui.label(
                                egui::RichText::new("no .bat profiles")
                                    .color(TEXT_MUTED)
                                    .size(12.0),
                            );
                        }
                        for (name, path) in &strategies {
                            if ui.selectable_label(name == &strat, name).clicked() && !busy {
                                if name != &strat {
                                    send_action(Action::SelectStrategy(path.clone()));
                                }
                                ui.close();
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("AUTO:").color(TEXT_MUTED).size(12.0),
                );
                egui::ComboBox::from_id_salt("auto_dd")
                    .selected_text(if auto_on { "on" } else { "off" })
                    .width(52.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(auto_on, "on").clicked() {
                            send_action(Action::SetAuto(true));
                            ui.close();
                        }
                        if ui.selectable_label(!auto_on, "off").clicked() {
                            send_action(Action::SetAuto(false));
                            ui.close();
                        }
                    });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("GAME:").color(TEXT_MUTED).size(12.0),
                );
                egui::ComboBox::from_id_salt("game_dd")
                    .selected_text(game.clone())
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for (label, mode) in [
                            ("(TCP+UDP)", "all"),
                            ("(TCP)", "tcp"),
                            ("(UDP)", "udp"),
                            ("disabled", ""),
                        ] {
                            if ui.selectable_label(game == label, label).clicked() {
                                send_action(Action::SetGame(mode.to_string()));
                                ui.close();
                            }
                        }
                    });
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("IPSET:").color(TEXT_MUTED).size(12.0),
                );
                egui::ComboBox::from_id_salt("ipset_dd")
                    .selected_text(ipset.clone())
                    .width(68.0)
                    .show_ui(ui, |ui| {
                        for v in ["any", "loaded", "none"] {
                            if ui.selectable_label(ipset == v, v).clicked() {
                                send_action(Action::SetIpset(v.to_string()));
                                ui.close();
                            }
                        }
                    });
            });
            }
            ui.add_space(8.0);
            let items = tab_buttons(self.tab);
            let rows_now = items.len().div_ceil(2);
            let rows_max = [Tab::Zapret, Tab::TgProxy, Tab::System]
                .iter()
                .map(|t| tab_buttons(*t).len().div_ceil(2))
                .max()
                .unwrap_or(rows_now);
            egui::Grid::new("btns")
                .num_columns(2)
                .spacing([8.0, 8.0])
                .show(ui, |ui| {
                    let bw = ((ui.available_width() - 8.0) / 2.0).clamp(120.0, 420.0);
                    for (i, (label, act)) in items.into_iter().enumerate() {
                        let c = action_color(&act);
                        let resp = ui.add(
                            egui::Button::new(egui::RichText::new(label).color(c).strong())
                                .min_size(egui::vec2(bw, 24.0)),
                        );
                        if resp.clicked() && !busy {
                            match act {
                                Action::StopAll => {
                                    if confirm(
                                        "Stop ALL services?\n(zapret + tg-proxy + WinDivert)",
                                    ) {
                                        send_action(act);
                                    }
                                }
                                Action::UpdateUI => {
                                    if confirm(
                                        "Update unlock-internet from GitHub?\nServices will be stopped, then the app restarts.",
                                    ) {
                                        send_action(act);
                                    }
                                }
                                _ => send_action(act),
                            }
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(((rows_max - rows_now) as f32) * 32.0);
            ui.add_space(10.0);
            let mut log_toggled = false;
            let log_row = ui.horizontal(|ui| {
                let arrow = if self.show_log { "▾" } else { "▸" };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("{} LOG", arrow))
                                .color(TEXT_MUTED)
                                .size(12.0),
                        )
                        .min_size(egui::vec2(64.0, 20.0)),
                    )
                    .clicked()
                {
                    log_toggled = true;
                }
                ui.add_space(12.0);
                if busy {
                    ui.label(egui::RichText::new("WORKING...").color(AMBER).strong());
                } else {
                    ui.label(egui::RichText::new("READY").color(TEXT_MUTED));
                }
            });
            let content_h =
                (log_row.response.rect.max.y - content_top + 20.0).round().max(220.0);
            if !self.size_set {
                self.size_set = true;
                let h0 = if self.show_log {
                    content_h + 300.0
                } else {
                    content_h
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    300.0, h0,
                )));
            }
            if log_toggled {
                self.show_log = !self.show_log;
                let h = if self.show_log {
                    content_h + 300.0
                } else {
                    content_h
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    300.0, h,
                )));
            }
            if self.show_log {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.lines {
                            for chunk in wrap_chars(line, 40) {
                                let parts = log_line_parts(&chunk);
                                ui.add(egui::Label::new(egui::WidgetText::concat(ui, parts)).wrap());
                            }
                        }
                    });
            }
        });
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

pub fn run(p: P, rx: Receiver<Action>) {
    unsafe {
        SetProcessDpiAwarenessContext(-4);
    }
    let shared_w = SHARED.get().unwrap().clone();
    let wp = p.clone();
    std::thread::spawn(move || worker(wp, shared_w, rx));

    let viewport = egui::ViewportBuilder::default()
        .with_title("UNLOCK INTERNET 2.0")
        .with_inner_size([300.0, 450.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "UNLOCK INTERNET",
        options,
        Box::new(move |cc| {
            install(&cc.egui_ctx);
            Ok(Box::new(UnlockApp::new(p)))
        }),
    );
}
