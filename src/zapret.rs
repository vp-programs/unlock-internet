#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use winreg::enums::*;
use winreg::RegKey;

use crate::proc::*;
use crate::state::*;
use crate::ui::*;
use crate::win::pid_alive;

pub fn game_filter_flag(p: &P) -> PathBuf {
    p.zapret.join("utils").join("game_filter.enabled")
}

pub fn get_game_filter(p: &P) -> String {
    let flag = game_filter_flag(p);
    if !flag.exists() {
        return "disabled".into();
    }
    let m = std::fs::read_to_string(&flag)
        .map(|s| s.lines().next().unwrap_or("").trim().to_lowercase())
        .unwrap_or_default();
    match m.as_str() {
        "all" => "(TCP+UDP)".into(),
        "tcp" => "(TCP)".into(),
        "udp" => "(UDP)".into(),
        _ => "(TCP+UDP)".into(),
    }
}

pub fn set_game_filter(p: &P, mode: &str) {
    let flag = game_filter_flag(p);
    if mode.is_empty() {
        let _ = std::fs::remove_file(&flag);
    } else {
        if let Some(dir) = flag.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&flag, mode);
    }
}

pub fn get_ipset_state(p: &P) -> String {
    let f = p.zapret_lists.join("ipset-all.txt");
    if !f.exists() {
        return "any".into();
    }
    let content = std::fs::read_to_string(&f).unwrap_or_default();
    let lines = content.lines().filter(|l| !l.trim().is_empty()).count();
    if lines == 0 {
        return "any".into();
    }
    if content.contains("203.0.113.113/32") {
        "none".into()
    } else {
        "loaded".into()
    }
}

pub fn set_ipset(p: &P, mode: &str) -> bool {
    let f = p.zapret_lists.join("ipset-all.txt");
    let bak = PathBuf::from(format!("{}.backup", f.to_string_lossy()));
    match mode {
        "none" => {
            let _ = std::fs::remove_file(&bak);
            if f.exists() {
                let _ = std::fs::rename(&f, &bak);
            }
            let _ = std::fs::write(&f, "203.0.113.113/32");
        }
        "any" => {
            let _ = std::fs::write(&f, "");
        }
        "loaded" if bak.exists() => {
            if f.exists() {
                let _ = std::fs::remove_file(&f);
            }
            let _ = std::fs::rename(&bak, &f);
        }
        _ => return false,
    }
    true
}

pub fn check_updates_flag(p: &P) -> PathBuf {
    p.zapret.join("utils").join("check_updates.enabled")
}

pub fn get_check_updates(p: &P) -> bool {
    check_updates_flag(p).exists()
}

pub fn set_check_updates(p: &P, on: bool) {
    let flag = check_updates_flag(p);
    if on {
        if let Some(dir) = flag.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&flag, "ENABLED");
    } else {
        let _ = std::fs::remove_file(&flag);
    }
}

pub fn read_zapret_profile(p: &P, bat: &Path) -> Result<Vec<String>, String> {
    let content = std::fs::read_to_string(bat)
        .map_err(|e| format!("cannot read {}: {}", bat.display(), e))?;
    let content = content.trim_start_matches('\u{feff}');
    let raw: Vec<String> = content
        .lines()
        .map(|l| {
            let t = l.trim_end();
            match t.strip_suffix('^') {
                Some(stripped) => stripped.trim().to_string(),
                None => t.trim().to_string(),
            }
        })
        .collect();
    let idx = raw
        .iter()
        .position(|l| l.contains("winws.exe"))
        .ok_or_else(|| format!("winws.exe not found in {}", bat.display()))?;
    let mut line = raw[idx].clone();
    let mut j = idx + 1;
    while j < raw.len() {
        let nxt = &raw[j];
        if nxt.trim().is_empty() {
            j += 1;
            continue;
        }
        let low = nxt.to_lowercase();
        if ["start", "exit", "goto", "echo", "pause"]
            .iter()
            .any(|k| low.starts_with(k))
        {
            break;
        }
        line.push(' ');
        line.push_str(nxt);
        j += 1;
    }

    let mut gtcp = "12".to_string();
    let mut gudp = "12".to_string();
    let flag = game_filter_flag(p);
    if flag.exists() {
        let m = std::fs::read_to_string(&flag)
            .map(|s| s.lines().next().unwrap_or("").trim().to_lowercase())
            .unwrap_or_default();
        match m.as_str() {
            "all" => {
                gtcp = "1024-65535".into();
                gudp = "1024-65535".into();
            }
            "tcp" => gtcp = "1024-65535".into(),
            "udp" => gudp = "1024-65535".into(),
            _ => {}
        }
    }

    let bin_subst = format!("{}\\", p.zapret_bin.to_string_lossy());
    let lists_subst = format!("{}\\", p.zapret_lists.to_string_lossy());

    let mut out: Vec<String> = Vec::new();
    let mut started = false;
    for raw_tok in line.split_whitespace() {
        if !started {
            let t = raw_tok.trim_end_matches('"');
            if t.ends_with("winws.exe") {
                started = true;
            }
            continue;
        }
        let mut t = raw_tok.to_string();
        t = t.replace("%LISTS%", &lists_subst);
        t = t.replace("%BIN%", &bin_subst);
        t = t.replace("%GameFilterTCP%", &gtcp);
        t = t.replace("%GameFilterUDP%", &gudp);
        // The bat wraps paths in quotes for cmd.exe; Rust's args() re-escapes
        // those quotes so winws would receive literal `"` in the path and fail
        // to open the file. Strip them — args() re-quotes paths containing
        // spaces, matching what the bat's `start` command delivers to winws.
        t = t.replace('"', "");
        out.push(t);
    }
    if out.is_empty() {
        return Err("parse error: no arguments extracted".into());
    }
    Ok(out)
}

pub fn zapret_bats(p: &P) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&p.zapret) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_file() {
                let name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.to_lowercase().ends_with(".bat")
                    && !name.to_lowercase().starts_with("service")
                {
                    v.push(path);
                }
            }
        }
    }
    v.sort();
    v
}

pub fn start_zapret(p: &P, bat: &Path) -> bool {
    let bat_str = bat.to_string_lossy().to_string();
    let bat_leaf = Path::new(&bat_str)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    write_c(&format!("   starting zapret ({})", bat_leaf), CYAN);
    let winws = p.zapret_bin.join("winws.exe");
    if !winws.exists() {
        write_c(
            &format!("   [X] winws.exe not found: {}", winws.display()),
            RED,
        );
        write_c(
            "      Run as Administrator + extracted distribution required.",
            YELLOW,
        );
        return false;
    }
    let args = match read_zapret_profile(p, bat) {
        Ok(a) => a,
        Err(e) => {
            write_c(&format!("   [X] {}", e), RED);
            return false;
        }
    };
    write_c(&format!("   starting winws.exe: {} args", args.len()), BLUE);
    match spawn_logged(
        &winws.to_string_lossy(),
        &args,
        Some(&p.zapret_bin),
        "zapret",
    ) {
        Ok(pid) => {
            *zap_slot().lock().unwrap() = Some(SvcRec {
                pid,
                started: SystemTime::now(),
                bat: bat_str.clone(),
                host: String::new(),
                port: 0,
            });
            let (th, tp, ts) = current_tg_identity(p);
            save_current_runtime(p, &bat_str, &th, tp, &ts);
            add_log(&format!("[mgr] zapret started (pid {})", pid), WHITE);
            true
        }
        Err(e) => {
            write_c(&format!("   [X] failed to start: {}", e), RED);
            write_c(
                "      WinDivert requires Administrator. Run launcher elevated.",
                YELLOW,
            );
            false
        }
    }
}

pub fn stop_zapret(p: &P) {
    for sv in ["WinDivert14", "WinDivert", "zapret"] {
        if svc_running(sv) {
            write_c(&format!("   stopping service {} ...", sv), YELLOW);
            net_stop(sv);
        }
    }
    let n = count_procs("winws.exe");
    if n > 0 {
        taskkill_image("winws.exe");
        std::thread::sleep(Duration::from_millis(500));
        if let Some(rec) = zap_slot().lock().unwrap().as_ref() {
            if pid_alive(rec.pid) {
                kill_pid(rec.pid);
            }
        }
        write_c(
            &format!("   killed {} winws.exe (including external)", n),
            YELLOW,
        );
        add_log(&format!("[mgr] killed {} winws.exe", n), YELLOW);
    } else {
        write_c("   winws.exe: none", GRAY);
    }
    std::thread::sleep(Duration::from_millis(400));
    if proc_running("winws.exe") {
        write_c(
            "   [!] winws.exe is still alive — try taskkill /F /IM winws.exe manually",
            RED,
        );
    } else {
        write_c("   zapret stopped", YELLOW);
    }
    *zap_slot().lock().unwrap() = None;
    let vals = get_last_values(p);
    save_current_runtime(p, &vals.bat, &vals.host, vals.port, &vals.secret);
}

pub fn kill_all(p: &P) {
    stop_zapret(p);
    println!();
    crate::tgproxy::stop_tgproxy(p);
}

fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let data = std::fs::read(path).ok()?;
    let mut h = Sha256::new();
    h.update(&data);
    Some(format!("{:X}", h.finalize()))
}

pub fn replace_active_fakes(p: &P) {
    let disc = p.zapret_bin.join("ACTIVE_DISCORD_UDP.bin");
    let game = p.zapret_bin.join("ACTIVE_GAME_UDP.bin");
    let mut fakes: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&p.zapret_bin) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_file() {
                let name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.to_lowercase().ends_with(".bin")
                    && !name.to_uppercase().starts_with("ACTIVE_")
                {
                    fakes.push(path);
                }
            }
        }
    }
    fakes.sort();
    if fakes.is_empty() {
        write_c("   [X] no .bin fake files in bin\\", RED);
        write_c(
            "      (download a zapret release that ships fake .bin files)",
            YELLOW,
        );
        pause_back();
        return;
    }
    let disc_hash = sha256_file(&disc);
    let game_hash = sha256_file(&game);
    let mut cur_disc = "not found".to_string();
    let mut cur_game = "not found".to_string();
    for f in &fakes {
        if let Some(h) = sha256_file(f) {
            let name = f
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            if Some(h.clone()) == disc_hash {
                cur_disc = name.clone();
            }
            if Some(h) == game_hash {
                cur_game = name;
            }
        }
    }
    loop {
        println!();
        write_c("   Fake types:", CYAN);
        write_c(
            &format!("    1. Discord UDP     (current: {})", cur_disc),
            WHITE,
        );
        write_c(
            &format!("    2. GameFilter UDP  (current: {})", cur_game),
            WHITE,
        );
        write_c("   Fake files:", CYAN);
        for (i, f) in fakes.iter().enumerate() {
            write_c(
                &format!(
                    "    {}. {}",
                    i + 1,
                    f.file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or_default()
                ),
                WHITE,
            );
        }
        println!();
        write_c("   Enter 'type number'  (e.g. 1 4)   or   0 to exit", GRAY);
        let sel = match prompt_choice("  Choice: ") {
            Some(s) => s,
            None => break,
        };
        if sel.is_empty() || sel == "0" {
            break;
        }
        let parts: Vec<&str> = sel.split_whitespace().collect();
        if parts.len() < 2 {
            write_c("   need 'type number'", YELLOW);
            pause_back();
            continue;
        }
        let t = parts[0];
        let n: u32 = match parts[1].parse() {
            Ok(v) => v,
            Err(_) => {
                write_c("   invalid choice", YELLOW);
                pause_back();
                continue;
            }
        };
        if (t != "1" && t != "2") || n < 1 || n as usize > fakes.len() {
            write_c("   invalid choice", YELLOW);
            pause_back();
            continue;
        }
        let active = if t == "1" { &disc } else { &game };
        let src = &fakes[(n - 1) as usize];
        match std::fs::copy(src, active) {
            Ok(_) => {
                write_c(
                    &format!(
                        "   [ok] {} = {}",
                        active
                            .file_name()
                            .map(|f| f.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        src.file_name()
                            .map(|f| f.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ),
                    GREEN,
                );
                let name = src
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                if t == "1" {
                    cur_disc = name;
                } else {
                    cur_game = name;
                }
                write_c("      restart zapret to apply", GRAY);
            }
            Err(e) => write_c(&format!("   [X] {}", e), RED),
        }
        pause_back();
    }
}

pub fn replace_fakes_auto(p: &P) {
    let disc = p.zapret_bin.join("ACTIVE_DISCORD_UDP.bin");
    let game = p.zapret_bin.join("ACTIVE_GAME_UDP.bin");
    let mut fakes: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&p.zapret_bin) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_file() {
                let name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.to_lowercase().ends_with(".bin")
                    && !name.to_uppercase().starts_with("ACTIVE_")
                {
                    fakes.push(path);
                }
            }
        }
    }
    fakes.sort();
    if fakes.is_empty() {
        write_c("   [X] no .bin fake files in bin\\", RED);
        return;
    }
    let src = &fakes[0];
    let name = src
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut ok = true;
    for active in [&disc, &game] {
        match std::fs::copy(src, active) {
            Ok(_) => write_c(
                &format!(
                    "[ok] {} = {}",
                    active
                        .file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    name
                ),
                GREEN,
            ),
            Err(e) => {
                write_c(&format!("[X] {}", e), RED);
                ok = false;
            }
        }
    }
    if ok {
        write_c("    restart zapret to apply", GRAY);
    }
}

pub fn diagnose_zapret(p: &P) {
    write_c("   diagnosing zapret environment...", CYAN);
    println!();
    let (out, _) = run_capture("sc.exe", &["query", "BFE"]);
    if out.contains("RUNNING") {
        write_c("   [ok] Base Filtering Engine: running", GREEN);
    } else {
        write_c("   [X] Base Filtering Engine NOT running (required)", RED);
    }
    let (out, _) = run_capture("netsh", &["interface", "tcp", "show", "global"]);
    let ts_line = out
        .lines()
        .find(|l| l.to_lowercase().contains("timestamp"))
        .unwrap_or("")
        .to_string();
    if ts_line.to_lowercase().contains("enabled") {
        write_c("   [ok] TCP timestamps: enabled", GREEN);
    } else {
        write_c("   [?] TCP timestamps disabled — enabling...", YELLOW);
        let (_, ok) = run_capture(
            "netsh",
            &["interface", "tcp", "set", "global", "timestamps=enabled"],
        );
        if ok {
            write_c("   [ok] TCP timestamps enabled", GREEN);
        } else {
            write_c("   [X] failed to enable TCP timestamps", RED);
        }
    }
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    {
        let pe: u32 = k.get_value("ProxyEnable").unwrap_or(0);
        if pe == 1 {
            let ps: String = k.get_value("ProxyServer").unwrap_or_default();
            write_c(
                &format!("   [?] System proxy enabled: {} (make sure it's valid)", ps),
                YELLOW,
            );
        } else {
            write_c("   [ok] System proxy: off", GREEN);
        }
    }
    let (all_svc, _) = run_capture("sc.exe", &["query"]);
    if proc_running("AdguardSvc.exe") {
        write_c("   [X] Adguard running — may conflict with Discord", RED);
    } else {
        write_c("   [ok] Adguard: not running", GREEN);
    }
    let conflicts = [
        "Killer",
        "TracSrvWrapper",
        "EPWD",
        "SmartByte",
        "GoodbyeDPI",
        "discordfix_zapret",
        "winws1",
        "winws2",
    ];
    let found: Vec<&str> = conflicts
        .iter()
        .copied()
        .filter(|c| all_svc.contains(c))
        .collect();
    if !found.is_empty() {
        write_c(
            &format!("   [X] conflicting service(s): {}", found.join(", ")),
            RED,
        );
    } else {
        write_c("   [ok] no conflicting bypass services", GREEN);
    }
    if all_svc.contains("Intel") && all_svc.contains("Connectivity") && all_svc.contains("Network")
    {
        write_c(
            "   [?] Intel Connectivity Network Service found — may conflict with zapret",
            YELLOW,
        );
    }
    if all_svc.contains("VPN") {
        write_c(
            "   [?] VPN service(s) present — disable all VPNs before testing",
            YELLOW,
        );
    } else {
        write_c("   [ok] no VPN services", GREEN);
    }
    let root_str = p.zapret.to_string_lossy().to_string();
    if root_str.contains("OneDrive") {
        write_c(
            "   [X] zapret is in a OneDrive folder — move to e.g. C:\\zapret",
            RED,
        );
    }
    if root_str
        .chars()
        .any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
    {
        write_c(
            "   [?] zapret path has Cyrillic characters — may break some tools",
            YELLOW,
        );
    }
    let has_sys = std::fs::read_dir(&p.zapret_bin)
        .map(|rd| {
            rd.flatten()
                .any(|e| e.path().extension().map(|x| x == "sys").unwrap_or(false))
        })
        .unwrap_or(false);
    if has_sys {
        write_c("   [ok] WinDivert driver present", GREEN);
    } else {
        write_c("   [X] WinDivert64.sys NOT found in bin", RED);
    }
    println!();
    pause_back();
}

pub fn run_zapret_tests(p: &P) {
    let test = p.zapret.join("utils").join("test zapret.ps1");
    if !test.exists() {
        write_c("   [X] utils\\test zapret.ps1 not found", RED);
        pause_back();
        return;
    }
    write_c(
        &format!(
            "   launching: {}",
            test.file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default()
        ),
        CYAN,
    );
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &test.to_string_lossy(),
        ])
        .spawn();
    pause_back();
}

pub fn check_status(p: &P) {
    write_c("   :: STATUS", CYAN);
    if svc_running("zapret") {
        write_c("   zapret service: RUNNING", GREEN);
    } else {
        write_c("   zapret service: not running", GRAY);
    }
    if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"System\CurrentControlSet\Services\zapret")
    {
        let s: String = k.get_value("zapret-discord-youtube").unwrap_or_default();
        if !s.is_empty() {
            write_c(&format!("   strategy installed: {}", s), WHITE);
        }
    }
    if svc_running("WinDivert") {
        write_c("   WinDivert service: RUNNING", GREEN);
    } else {
        write_c("   WinDivert service: not running", GRAY);
    }
    let n = count_procs("winws.exe");
    if n > 0 {
        write_c(&format!("   winws.exe: RUNNING ({})", n), GREEN);
    } else {
        write_c("   winws.exe: NOT running", RED);
    }
    if p.zapret_bin.join("WinDivert64.sys").exists() {
        write_c("   WinDivert64.sys: ok", GREEN);
    } else {
        write_c("   [X] WinDivert64.sys NOT found", RED);
    }
    write_c(
        &format!(
            "   game filter: {} / ipset: {} / auto-update: {}",
            get_game_filter(p),
            get_ipset_state(p),
            if get_check_updates(p) { "on" } else { "off" }
        ),
        WHITE,
    );
}

pub fn install_service(p: &P, bat: &Path) -> bool {
    if !crate::win::is_admin() {
        write_c("   [X] administrator privileges required", RED);
        return false;
    }
    let args = match read_zapret_profile(p, bat) {
        Ok(a) => a,
        Err(e) => {
            write_c(&format!("   [X] {}", e), RED);
            return false;
        }
    };
    let winws = p.zapret_bin.join("winws.exe");
    if !winws.exists() {
        write_c("   [X] winws.exe not found", RED);
        return false;
    }
    let leaf = bat
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = std::env::temp_dir().join("unlock_install_svc.bat");
    let body = format!(
        "@echo off\r\nnet stop zapret >nul 2>&1\r\nsc delete zapret >nul 2>&1\r\nsc create zapret binPath= \"\\\"{}\\\" {}\" DisplayName= \"zapret\" start= auto\r\nsc description zapret \"Zapret DPI bypass software\"\r\nsc start zapret\r\nreg add \"HKLM\\System\\CurrentControlSet\\Services\\zapret\" /v zapret-discord-youtube /t REG_SZ /d \"{}\" /f\r\n",
        winws.to_string_lossy(),
        args.join(" "),
        leaf
    );
    if std::fs::write(&tmp, body).is_err() {
        return false;
    }
    let st = std::process::Command::new("cmd")
        .args(["/c", &tmp.to_string_lossy()])
        .status();
    let _ = std::fs::remove_file(&tmp);
    match st {
        Ok(s) if s.success() => true,
        _ => false,
    }
}

pub fn remove_service(p: &P) {
    let _ = p;
    if svc_running("zapret") {
        let _ = std::process::Command::new("sc").args(["stop", "zapret"]).status();
    }
    let _ = std::process::Command::new("sc").args(["delete", "zapret"]).status();
    taskkill_image("winws.exe");
    for sv in ["WinDivert", "WinDivert14"] {
        if svc_running(sv) {
            net_stop(sv);
        }
        let _ = std::process::Command::new("sc").args(["delete", sv]).status();
    }
    write_c(
        "   zapret service removed (winws killed, WinDivert services deleted)",
        YELLOW,
    );
}

pub fn update_ipset(p: &P) -> bool {
    let url = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/ipset-service.txt";
    let dest = p.zapret.join("lists").join("ipset-all.txt");
    match crate::tgproxy::download_file(url, &dest) {
        Ok(n) => {
            write_c(
                &format!("[ok] ipset-all.txt updated ({:.1} KB)", n as f64 / 1024.0),
                GREEN,
            );
            true
        }
        Err(e) => {
            write_c(&format!("[X] ipset update failed: {}", e), RED);
            false
        }
    }
}

pub fn update_hosts() {
    let url = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/hosts";
    let tmp = std::env::temp_dir().join("zapret_hosts.txt");
    if crate::tgproxy::download_file(url, &tmp).is_err() {
        write_c("[X] hosts download failed", RED);
        return;
    }
    let hosts = Path::new(r"C:\Windows\System32\drivers\etc\hosts");
    let lines = |path: &Path| -> Vec<String> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    };
    let new = lines(&tmp);
    let old = lines(hosts);
    let first = new.first().cloned().unwrap_or_default();
    let last = new.last().cloned().unwrap_or_default();
    if !first.is_empty() && old.contains(&first) && old.contains(&last) {
        write_c("[ok] hosts file is up to date", GREEN);
        let _ = std::fs::remove_file(&tmp);
    } else {
        write_c(
            "[?] hosts file needs update - notepad opened with the new version",
            YELLOW,
        );
        let _ = std::process::Command::new("notepad.exe").arg(&tmp).spawn();
        let _ = std::process::Command::new("explorer.exe")
            .args(["/select,", hosts.to_string_lossy().as_ref()])
            .spawn();
    }
}

pub fn set_uac_min() -> bool {
    if !crate::win::is_admin() {
        write_c("   [X] administrator privileges required", RED);
        return false;
    }
    match RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
        KEY_SET_VALUE,
    ) {
        Ok(k) => {
            let _ = k.set_value("ConsentPromptBehaviorAdmin", &0u32);
            let _ = k.set_value("PromptOnSecureDesktop", &0u32);
            let _ = k.set_value("EnableUIA", &1u32);
            let _ = k.set_value("ConsentPromptBehaviorNonadmin", &0u32);
            write_c("   [ok] UAC minimized (no more Y/N prompts)", CYAN);
            write_c(
                "        restart programs / the system for the policy to take effect",
                GRAY,
            );
            true
        }
        Err(e) => {
            write_c(&format!("   [X] {}", e), RED);
            false
        }
    }
}
