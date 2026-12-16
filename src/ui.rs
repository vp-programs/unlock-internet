#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const BLUE: &str = "\x1b[34m";
pub const MAGENTA: &str = "\x1b[35m";
pub const CYAN: &str = "\x1b[36m";
pub const WHITE: &str = "\x1b[37m";
pub const GRAY: &str = "\x1b[90m";
pub const RESET: &str = "\x1b[0m";

static LOGQ: OnceLock<Mutex<VecDeque<(String, String)>>> = OnceLock::new();

fn logq() -> &'static Mutex<VecDeque<(String, String)>> {
    LOGQ.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn now_hms() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs();
    let local = secs;
    format!(
        "{:02}:{:02}:{:02}",
        (local / 3600) % 24,
        (local / 60) % 60,
        local % 60
    )
}

pub fn write_c(text: &str, color: &str) {
    println!("{}{}{}", color, text, RESET);
}

pub fn write_parts(parts: &[(&str, &str)]) {
    let mut s = String::new();
    for (t, c) in parts {
        s.push_str(c);
        s.push_str(t);
        s.push_str(RESET);
    }
    println!("{}", s);
}

pub fn cls() {
    print!("\x1b[2J\x1b[H");
    let _ = std::io::stdout().flush();
}

pub fn add_log(text: &str, color: &str) {
    let ts = now_hms();
    let mut q = logq().lock().unwrap();
    q.push_back((format!("{} {}", ts, text), color.to_string()));
    while q.len() > 400 {
        q.pop_front();
    }
}

pub fn drain_logq() -> Vec<String> {
    let mut q = logq().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    while let Some((t, _c)) = q.pop_front() {
        out.push(t);
    }
    out
}

pub fn read_line() -> Option<String> {
    let mut s = String::new();
    match std::io::stdin().read_line(&mut s) {
        Ok(0) => None,
        Ok(_) => Some(s.trim().to_string()),
        Err(_) => None,
    }
}

pub fn prompt_choice(prompt: &str) -> Option<String> {
    print!("{}{}{}", GREEN, prompt, RESET);
    let _ = std::io::stdout().flush();
    read_line()
}

pub fn pause_back() {
    std::thread::sleep(std::time::Duration::from_millis(1200));
}

pub fn strip_parens(s: &str) -> String {
    let mut out = s.to_string();
    loop {
        if let Some(st) = out.find('(') {
            if let Some(en) = out[st..].find(')') {
                let mut start = st;
                while start > 0 && out.as_bytes()[start - 1].is_ascii_whitespace() {
                    start -= 1;
                }
                out = format!("{}{}", &out[..start], &out[st + en + 1..]);
                continue;
            }
        }
        break;
    }
    out.trim().to_string()
}

pub fn menu_row(num: &str, fields: &[(&str, &str)]) {
    let mut s = format!("   {:<4}", format!("[{}]", num));
    for (txt, col) in fields {
        let clean = strip_parens(txt);
        if clean.is_empty() {
            continue;
        }
        s.push_str("  ");
        s.push_str(col);
        s.push_str(&clean);
        s.push_str(RESET);
    }
    println!("{}", s);
}

pub fn header(title: &str, color: &str) {
    let fill = 46usize.saturating_sub(4 + title.chars().count()).max(1);
    write_c(&format!("   {} {}", title, "-".repeat(fill)), color);
}

pub fn state_token(on: bool) -> (&'static str, &'static str, &'static str) {
    if on {
        ("[ON ]", GREEN, "RUNNING")
    } else {
        ("[off]", RED, "stopped")
    }
}

pub fn uptime(started: SystemTime) -> String {
    let d = started.elapsed().unwrap_or_default();
    let h = d.as_secs() / 3600;
    let m = (d.as_secs() % 3600) / 60;
    let s = d.as_secs() % 60;
    if h >= 1 {
        format!("{}h {:02}m", h, m)
    } else if m >= 1 {
        format!("{}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}
