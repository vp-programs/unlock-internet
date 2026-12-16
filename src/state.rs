#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use winreg::enums::*;
use winreg::RegKey;

use crate::proc::{proc_running, svc_running};
use crate::ui::{add_log, write_c, CYAN, GRAY, RED, YELLOW};

pub struct SvcRec {
    pub pid: u32,
    pub started: SystemTime,
    pub bat: String,
    pub host: String,
    pub port: u16,
}

static ZAP: OnceLock<Mutex<Option<SvcRec>>> = OnceLock::new();
static TGP: OnceLock<Mutex<Option<SvcRec>>> = OnceLock::new();

pub fn zap_slot() -> &'static Mutex<Option<SvcRec>> {
    ZAP.get_or_init(|| Mutex::new(None))
}
pub fn tgp_slot() -> &'static Mutex<Option<SvcRec>> {
    TGP.get_or_init(|| Mutex::new(None))
}

#[derive(Clone)]
pub struct P {
    pub root: PathBuf,
    pub zapret: PathBuf,
    pub zapret_bin: PathBuf,
    pub zapret_lists: PathBuf,
    pub tgproxy: PathBuf,
    pub proxy_py: PathBuf,
    pub cfg_json: PathBuf,
    pub last_cfg: PathBuf,
}

impl P {
    pub fn from_root(root: PathBuf) -> P {
        let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
        P {
            zapret: root.join("zapret"),
            zapret_bin: root.join("zapret").join("bin"),
            zapret_lists: root.join("zapret").join("lists"),
            tgproxy: root.join("tgproxy"),
            proxy_py: root.join("tgproxy").join("proxy").join("tg_ws_proxy.py"),
            cfg_json: PathBuf::from(appdata).join("TgWsProxy").join("config.json"),
            last_cfg: PathBuf::from(home).join(".unlock-internet-last.json"),
            root,
        }
    }
}

pub fn discover_root() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(env_root) = std::env::var("UNLOCK_ROOT") {
        cands.push(PathBuf::from(env_root));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let mut c = Some(dir.to_path_buf());
            while let Some(d) = c {
                cands.push(d.clone());
                c = d.parent().map(|p| p.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut c = Some(cwd);
        while let Some(dir) = c {
            cands.push(dir.clone());
            c = dir.parent().map(|p| p.to_path_buf());
        }
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    for c in cands {
        if seen.contains(&c) {
            continue;
        }
        seen.push(c.clone());
        let ok = c.join("zapret").join("bin").join("winws.exe").exists()
            && c.join("tgproxy")
                .join("proxy")
                .join("tg_ws_proxy.py")
                .exists();
        if ok {
            return Some(c);
        }
    }
    None
}

pub fn get_app_version(p: &P) -> String {
    let vfile = p.root.join("version.txt");
    if let Ok(v) = std::fs::read_to_string(&vfile) {
        let v = v.trim().to_string();
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return v;
        }
    }
    let vgh = p.root.join(".version-gh");
    if let Ok(v) = std::fs::read_to_string(&vgh) {
        let v = v.trim().to_string();
        if v.len() >= 7 && v.chars().all(|c| c.is_ascii_hexdigit()) {
            return format!("dev+{}", &v[..v.len().min(10)]);
        }
    }
    "dev".to_string()
}

pub fn get_zapret_version(p: &P) -> String {
    let vfile = p.zapret.join(".version");
    if let Ok(content) = std::fs::read_to_string(&vfile) {
        let content = content.trim_start_matches('\u{feff}');
        if let Some(first) = content.lines().next() {
            let v = first.trim();
            if !v.is_empty() {
                return v.to_string();
            }
        }
    }
    "?".to_string()
}

pub fn get_tgproxy_version(p: &P) -> String {
    let init = p.tgproxy.join("proxy").join("__init__.py");
    if let Ok(content) = std::fs::read_to_string(&init) {
        for line in content.lines().take(10) {
            if let Some(st) = line.find("__version__") {
                let rest = &line[st..];
                if let Some(q1) = rest.find('"') {
                    if let Some(q2) = rest[q1 + 1..].find('"') {
                        return rest[q1 + 1..q1 + 1 + q2].to_string();
                    }
                }
            }
        }
    }
    "?".to_string()
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
pub struct LastCfg {
    #[serde(default, rename = "zapretBat")]
    pub zapret_bat: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default, rename = "zapretRunning")]
    pub zapret_running: bool,
    #[serde(default, rename = "tgproxyRunning")]
    pub tgproxy_running: bool,
}

pub fn read_last_cfg(p: &P) -> Option<LastCfg> {
    let raw = std::fs::read_to_string(&p.last_cfg).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_last_cfg(
    p: &P,
    bat: &str,
    host: &str,
    port: u16,
    secret: &Option<String>,
    z_on: bool,
    t_on: bool,
) {
    let cfg = LastCfg {
        zapret_bat: bat.to_string(),
        host: host.to_string(),
        port,
        secret: secret.clone(),
        zapret_running: z_on,
        tgproxy_running: t_on,
    };
    if let Ok(json) = serde_json::to_string(&cfg) {
        let _ = std::fs::write(&p.last_cfg, json);
    }
}

pub fn set_zapret_bat(p: &P, bat: &str) {
    let mut cfg = read_last_cfg(p).unwrap_or_default();
    cfg.zapret_bat = bat.to_string();
    if let Ok(json) = serde_json::to_string(&cfg) {
        let _ = std::fs::write(&p.last_cfg, json);
    }
}

pub struct LastVals {
    pub bat: String,
    pub bat_name: String,
    pub host: String,
    pub port: u16,
    pub secret: Option<String>,
}

pub fn get_last_values(p: &P) -> LastVals {
    let la = read_last_cfg(p);
    let bat_name = la
        .as_ref()
        .map(|c| {
            Path::new(&c.zapret_bat)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let mut bat = String::new();
    if !bat_name.is_empty() {
        let cand = p.zapret.join(&bat_name);
        if cand.exists() {
            bat = cand.to_string_lossy().to_string();
        } else if Path::new(&bat_name).exists() {
            bat = bat_name.clone();
        } else {
            bat = cand.to_string_lossy().to_string();
        }
    }
    let host = la
        .as_ref()
        .filter(|c| !c.host.is_empty())
        .map(|c| c.host.clone())
        .unwrap_or_else(|| "127.0.0.1".into());
    let port = match &la {
        Some(c) if c.port != 0 => c.port,
        _ => 1443,
    };
    let secret = la.and_then(|c| c.secret);
    LastVals {
        bat,
        bat_name,
        host,
        port,
        secret,
    }
}

pub fn zapret_running() -> bool {
    if proc_running("winws.exe") {
        return true;
    }
    svc_running("WinDivert")
}

pub fn tg_defaults(p: &P) -> (String, u16) {
    let mut h = "127.0.0.1".to_string();
    let mut port = 1443u16;
    if let Ok(raw) = std::fs::read_to_string(&p.cfg_json) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(hs) = v.get("host").and_then(|x| x.as_str()) {
                h = hs.to_string();
            }
            if let Some(pt) = v.get("port").and_then(|x| x.as_u64()) {
                port = pt as u16;
            }
        }
    }
    (h, port)
}

pub const DEFAULT_TG_SECRET: &str = "2788063530d68ca87a74d2eb8149f668";

pub fn tg_secret(p: &P) -> Option<String> {
    let vals = get_last_values(p);
    if let Some(s) = vals.secret {
        if !s.is_empty() {
            return Some(s);
        }
    }
    if let Ok(raw) = std::fs::read_to_string(&p.cfg_json) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(s) = v.get("secret").and_then(|x| x.as_str()) {
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
    }
    Some(DEFAULT_TG_SECRET.to_string())
}

pub fn current_tg_identity(p: &P) -> (String, u16, Option<String>) {
    if let Some(rec) = tgp_slot().lock().unwrap().as_ref() {
        if crate::win::pid_alive(rec.pid) {
            return (rec.host.clone(), rec.port, tg_secret(p));
        }
    }
    let (dh, dp) = tg_defaults(p);
    let vals = get_last_values(p);
    let h = if vals.host.is_empty() { dh } else { vals.host };
    let port = if vals.port != 0 { vals.port } else { dp };
    (h, port, tg_secret(p))
}

pub fn save_current_runtime(p: &P, bat: &str, host: &str, port: u16, secret: &Option<String>) {
    let z_on = zapret_running();
    let t_on = crate::tgproxy::tgproxy_running(p, host, port);
    save_last_cfg(p, bat, host, port, secret, z_on, t_on);
    let bat_leaf = if bat.is_empty() {
        "none".to_string()
    } else {
        Path::new(bat)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    add_log(
        &format!(
            "[mgr] last config saved: bat={} {}:{} zapret={} tg-proxy={}",
            bat_leaf,
            host,
            port,
            if z_on { "on" } else { "off" },
            if t_on { "on" } else { "off" }
        ),
        GRAY,
    );
}

fn autostart_key(write: bool) -> Option<RegKey> {
    let flags = if write {
        KEY_READ | KEY_SET_VALUE
    } else {
        KEY_READ
    };
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", flags)
        .ok()
}

pub fn get_autostart() -> bool {
    autostart_key(false)
        .and_then(|k| k.get_value::<String, _>("UnlockInternet").ok())
        .is_some()
}

pub fn set_autostart(on: bool) -> bool {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return false,
    };
    if on {
        let cmd = format!("\"{}\" --autostart", exe.to_string_lossy());
        match autostart_key(true) {
            Some(k) => {
                if k.set_value("UnlockInternet", &cmd).is_ok() {
                    write_c("   added to autostart", CYAN);
                    true
                } else {
                    write_c("   [X] could not write autostart", RED);
                    false
                }
            }
            None => {
                write_c("   [X] could not open autostart key", RED);
                false
            }
        }
    } else {
        match autostart_key(true) {
            Some(k) => {
                if k.delete_value("UnlockInternet").is_ok() {
                    write_c("   removed from autostart", YELLOW);
                } else {
                    write_c("   autostart entry not found", GRAY);
                }
                true
            }
            None => false,
        }
    }
}

pub fn repair_autostart() {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return,
    };
    if let Some(k) = autostart_key(false) {
        if let Ok(cur) = k.get_value::<String, _>("UnlockInternet") {
            if let Some(st) = cur.find('"') {
                if let Some(en) = cur[st + 1..].find('"') {
                    let stored = &cur[st + 1..st + 1 + en];
                    if !Path::new(stored).exists() && stored != exe.to_string_lossy() {
                        drop(k);
                        if let Some(kw) = autostart_key(true) {
                            let cmd = format!("\"{}\" --autostart", exe.to_string_lossy());
                            let _ = kw.set_value("UnlockInternet", &cmd);
                        }
                    }
                }
            }
        }
    }
}
