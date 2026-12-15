#![allow(dead_code)]

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use crate::win::CREATE_NO_WINDOW;

pub static HEADLESS: AtomicBool = AtomicBool::new(false);

pub fn run_capture(program: &str, args: &[&str]) -> (String, bool) {
    match Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stdout).to_string();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            (s, o.status.success())
        }
        Err(_) => (String::new(), false),
    }
}

pub fn count_procs(image: &str) -> usize {
    let (out, _) = run_capture(
        "tasklist",
        &["/FI", &format!("IMAGENAME eq {}", image), "/NH"],
    );
    out.lines()
        .filter(|l| l.to_lowercase().contains(&image.to_lowercase()))
        .count()
}

pub fn proc_running(image: &str) -> bool {
    count_procs(image) > 0
}

pub fn kill_pid(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn taskkill_image(image: &str) {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", image])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn svc_running(name: &str) -> bool {
    let (out, _) = run_capture("sc.exe", &["query", name]);
    out.contains("RUNNING")
}

pub fn net_stop(name: &str) {
    let _ = Command::new("net")
        .args(["stop", name])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn tgws_pids() -> Vec<u32> {
    let script = "Get-CimInstance Win32_Process -Filter \"Name='python.exe' OR Name='pythonw.exe'\" | Where-Object { $_.CommandLine -match 'tg_ws_proxy' } | ForEach-Object { $_.ProcessId }";
    let (out, _) = run_capture(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    );
    out.lines().filter_map(|l| l.trim().parse().ok()).collect()
}

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Command as Cmd;
use crate::ui::add_log;
use crate::ui::{GRAY, RED};

pub fn spawn_logged(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    tag: &str,
) -> std::io::Result<u32> {
    let mut cmd = Cmd::new(program);
    cmd.args(args);
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.stdin(Stdio::null());
    if HEADLESS.load(Ordering::Relaxed) {
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
        let child = cmd.spawn()?;
        return Ok(child.id());
    }
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let pid = child.id();
    if let Some(so) = child.stdout.take() {
        let tag = tag.to_string();
        std::thread::spawn(move || {
            for line in BufReader::new(so).lines() {
                if let Ok(l) = line {
                    if !l.trim().is_empty() {
                        add_log(&format!("[{}] {}", tag, l), GRAY);
                    }
                }
            }
        });
    }
    if let Some(se) = child.stderr.take() {
        let tag = tag.to_string();
        std::thread::spawn(move || {
            for line in BufReader::new(se).lines() {
                if let Ok(l) = line {
                    if !l.trim().is_empty() {
                        add_log(&format!("[{}!] {}", tag, l), RED);
                    }
                }
            }
        });
    }
    drop(child);
    Ok(pid)
}