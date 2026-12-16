#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use crate::proc::*;
use crate::state::*;
use crate::ui::*;
use crate::win::pid_alive;
use crate::win::CREATE_NO_WINDOW;

pub fn tgproxy_running(_p: &P, _host: &str, port: u16) -> bool {
    if let Some(rec) = tgp_slot().lock().unwrap().as_ref() {
        if pid_alive(rec.pid) {
            return true;
        }
    }
    if !tgws_pids().is_empty() {
        return true;
    }
    crate::win::tcp_listener_pid(port).is_some()
}

pub fn port_ok(host: &str, port: u16) -> bool {
    let addrs = match format!("{}:{}", host, port).to_socket_addrs() {
        Ok(a) => a.collect::<Vec<_>>(),
        Err(_) => return false,
    };
    let addr = match addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()) {
        Some(a) => *a,
        None => return false,
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

pub fn refresh_path() {
    let script = "[Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')";
    let (out, ok) = run_capture(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    );
    if ok && !out.trim().is_empty() {
        let mut pth = std::env::var("Path").unwrap_or_default();
        pth.push(';');
        pth.push_str(out.trim());
        std::env::set_var("Path", pth);
    }
}

pub fn test_python_cmd(cmd: &str) -> bool {
    let (out, ok) = run_capture(cmd, &["-c", "import sys; print(sys.version_info.major)"]);
    ok && out.contains('3')
}

pub fn have_cmd(prog: &str) -> bool {
    run_capture("where", &[prog]).1
}

pub fn download_file(url: &str, dest: &Path) -> Result<u64, String> {
    let resp = ureq::get(url)
        .set("User-Agent", "unlock-internet")
        .call()
        .map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                total += n as u64;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(total)
}

pub fn ensure_python() -> Option<String> {
    refresh_path();
    for c in ["python", "py"] {
        if test_python_cmd(c) {
            return Some(c.to_string());
        }
    }
    write_c(
        "   [!] python not found — starting automatic install...",
        YELLOW,
    );
    if have_cmd("winget") {
        write_c("   winget install Python.Python.3.12 (silent) ...", CYAN);
        let st = std::process::Command::new("winget")
            .args([
                "install",
                "--id",
                "Python.Python.3.12",
                "--exact",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        match st {
            Ok(s) => write_c(&format!("   winget exit: {}", s), GRAY),
            Err(e) => write_c(&format!("   winget failed: {}", e), YELLOW),
        }
        refresh_path();
        for c in ["python", "py"] {
            if test_python_cmd(c) {
                write_c("   [ok] Python installed via winget", GREEN);
                return Some(c.to_string());
            }
        }
        write_c(
            "   winget install unavailable / failed — falling back to direct download",
            YELLOW,
        );
    }
    let ver = "3.12.9";
    let url = format!(
        "https://www.python.org/ftp/python/{}/python-{}-amd64.exe",
        ver, ver
    );
    let tmp = std::env::temp_dir().join(format!(
        "python_installer_{}_{}.exe",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let result: Result<(), String> = (|| {
        write_c(&format!("   downloading {} (~25 MB) ...", ver), CYAN);
        download_file(&url, &tmp)?;
        write_c(
            "   running installer (/quiet InstallAllUsers=1 PrependPath=1) ...",
            CYAN,
        );
        let st = std::process::Command::new(&tmp)
            .args([
                "/quiet",
                "InstallAllUsers=1",
                "PrependPath=1",
                "Include_launcher=1",
                "Include_pip=1",
                "Include_test=0",
                "Shortcuts=1",
            ])
            .status()
            .map_err(|e| e.to_string())?;
        write_c(&format!("   installer exit: {}", st), GRAY);
        Ok(())
    })();
    if let Err(e) = result {
        write_c(&format!("   [X] Python install failed: {}", e), RED);
    }
    let _ = std::fs::remove_file(&tmp);
    refresh_path();
    for c in ["python", "py"] {
        if test_python_cmd(c) {
            write_c("   [ok] Python installed", GREEN);
            return Some(c.to_string());
        }
    }
    write_c(
        "   [X] python auto-install failed — install manually: https://www.python.org/downloads/",
        RED,
    );
    None
}

pub fn ensure_pip_module(py: &str, module: &str) {
    let (_, ok) = run_capture(py, &["-c", &format!("import {}", module)]);
    if ok {
        return;
    }
    write_c(
        &format!("   [!] module '{}' missing — pip install...", module),
        YELLOW,
    );
    let (_, pipok) = run_capture(py, &["-m", "pip", "--version"]);
    if !pipok {
        write_c("   pip not present — running ensurepip ...", YELLOW);
        let _ = run_capture(py, &["-m", "ensurepip", "--upgrade"]);
    }
    let (_, ok2) = run_capture(
        py,
        &[
            "-m",
            "pip",
            "install",
            "--quiet",
            "--disable-pip-version-check",
            module,
        ],
    );
    if ok2 {
        write_c(&format!("   [ok] {} installed", module), GREEN);
    } else {
        write_c(
            &format!(
                "   [!] pip install {} failed (proxy may still start if certifi is vendored)",
                module
            ),
            YELLOW,
        );
    }
}

pub fn start_tgproxy(p: &P, host: &str, port: u16, secret: &Option<String>) -> bool {
    if tgproxy_running(p, host, port) {
        let own = tgp_slot()
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.pid)
            .unwrap_or(0);
        let who = if own != 0 && pid_alive(own) {
            format!("pid {}", own)
        } else if let Some(l) = crate::win::tcp_listener_pid(port) {
            format!("external pid {}", l)
        } else {
            format!("listener on port {}", port)
        };
        add_log(
            &format!(
                "[tgproxy] already running at {}:{} ({}) — skip start",
                host, port, who
            ),
            GREEN,
        );
        return true;
    }
    write_c(&format!("   starting tg-proxy at {}:{}", host, port), CYAN);
    let py = match ensure_python() {
        Some(c) => c,
        None => return false,
    };
    ensure_pip_module(&py, "certifi");
    ensure_pip_module(&py, "cryptography");
    let mut args: Vec<String> = Vec::new();
    if py == "py" {
        args.push("-3".into());
    }
    args.push("-u".into());
    args.push("proxy/tg_ws_proxy.py".into());
    args.push("--host".into());
    args.push(host.to_string());
    args.push("--port".into());
    args.push(port.to_string());
    if let Some(s) = secret {
        if !s.is_empty() {
            args.push("--secret".into());
            args.push(s.clone());
        }
    }
    write_c(
        &format!("   starting tg-ws-proxy at {}:{}", host, port),
        BLUE,
    );
    match spawn_logged(&py, &args, Some(&p.tgproxy), "tgproxy") {
        Ok(pid) => {
            *tgp_slot().lock().unwrap() = Some(SvcRec {
                pid,
                started: SystemTime::now(),
                bat: String::new(),
                host: host.to_string(),
                port,
            });
            let vals = get_last_values(p);
            save_current_runtime(p, &vals.bat, host, port, secret);
            add_log(
                &format!("[mgr] tg-proxy started at {}:{} (pid {})", host, port, pid),
                WHITE,
            );
            true
        }
        Err(e) => {
            write_c(&format!("   [X] failed to start: {}", e), RED);
            false
        }
    }
}

pub fn stop_tgproxy(p: &P) {
    if let Some(rec) = tgp_slot().lock().unwrap().as_ref() {
        if pid_alive(rec.pid) {
            kill_pid(rec.pid);
            write_c(&format!("   killed tg-proxy (pid {})", rec.pid), YELLOW);
        }
    }
    *tgp_slot().lock().unwrap() = None;
    let pids = tgws_pids();
    let mut killed = 0;
    for pid in pids {
        kill_pid(pid);
        write_c(
            &format!("   killed external tg-proxy (pid {})", pid),
            YELLOW,
        );
        killed += 1;
    }
    if killed == 0 {
        write_c("   tg-proxy (external): none", GRAY);
    }
    std::thread::sleep(Duration::from_millis(400));
    let (dh, dp) = tg_defaults(p);
    if let Some(lpid) = crate::win::tcp_listener_pid(dp) {
        kill_pid(lpid);
        write_c(
            &format!("   killed listener on port {} (pid {})", dp, lpid),
            YELLOW,
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    if tgproxy_running(p, &dh, dp) {
        write_c("   [!] tg-proxy is still responding — check the port", RED);
    } else {
        write_c("   tg-proxy stopped", YELLOW);
    }
    let (h, port, secret) = current_tg_identity(p);
    let vals = get_last_values(p);
    let secret = secret.or(vals.secret);
    save_current_runtime(p, &vals.bat, &h, port, &secret);
}

pub fn diagnose_tgproxy(p: &P) {
    write_c("   diagnosing tg-proxy...", CYAN);
    println!();
    refresh_path();
    let mut py: Option<String> = None;
    for c in ["python", "py"] {
        if test_python_cmd(c) {
            py = Some(c.to_string());
            break;
        }
    }
    let py = match py {
        Some(c) => c,
        None => {
            write_c("   [X] PYTHON NOT FOUND. tg-proxy needs CPython 3.x.", RED);
            write_c(
                "      install: https://www.python.org/downloads/  (tick 'Add python.exe to PATH')",
                YELLOW,
            );
            pause_back();
            return;
        }
    };
    let (ver, _) = run_capture(
        &py,
        &[
            "-c",
            "import sys; print('python %s at %s' % (sys.version.split()[0], sys.executable))",
        ],
    );
    write_c(&format!("   [ok] {}", ver.trim()), GREEN);
    let modules = ["certifi", "cryptography", "ssl", "asyncio", "socket"];
    let mut missed = Vec::new();
    for m in modules {
        let (_, ok) = run_capture(&py, &["-c", &format!("import {}", m)]);
        if !ok {
            missed.push(m);
        }
    }
    if !missed.is_empty() {
        write_c(
            &format!("   [X] MISSING MODULES: {}", missed.join(", ")),
            RED,
        );
        write_c(
            &format!("      run:  {} -m pip install {}", py, missed.join(" ")),
            YELLOW,
        );
    } else {
        write_c(
            "   [ok] required modules present (certifi, cryptography, ssl, asyncio)",
            GREEN,
        );
    }
    let dprobe = std::env::temp_dir().join(format!(
        "tgdiag_{}_{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let _ = std::fs::create_dir_all(&dprobe);
    let imp_py = dprobe.join("import_probe.py");
    let imp_lines = format!(
        "import sys, traceback\nsys.path.insert(0, r\"{}\")\ntry:\n    import proxy.tg_ws_proxy\n    print(\"IMPORT_OK\")\nexcept Exception:\n    print(\"IMPORT_FAIL\")\n    traceback.print_exc()\n",
        p.tgproxy.to_string_lossy()
    );
    let _ = std::fs::write(&imp_py, imp_lines);
    write_c("   [..] importing proxy.tg_ws_proxy ...", GRAY);
    let imp_path = imp_py.to_string_lossy().to_string();
    let (imp_out, _) = run_capture(&py, &[imp_path.as_str()]);
    if imp_out.contains("IMPORT_OK") {
        write_c("   [ok] proxy module imports cleanly", GREEN);
    } else {
        write_c("   [X] proxy module import FAILED:", RED);
        for l in imp_out.lines() {
            if !l.trim().is_empty() {
                write_c(&format!("      {}", l.trim_start()), GRAY);
            }
        }
    }
    let (defh, defp) = tg_defaults(p);
    write_c(&format!("   [..] testing bind port {} ...", defp), GRAY);
    let bind_py = dprobe.join("bind_probe.py");
    let bind_lines = format!(
        "import socket\ns = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\ns.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\ntry:\n    s.bind((\"{}\", {}))\n    print(\"BIND_OK\")\nexcept Exception as e:\n    print(\"BIND_FAIL \" + str(e))\nfinally:\n    s.close()\n",
        defh, defp
    );
    let _ = std::fs::write(&bind_py, bind_lines);
    let bind_path = bind_py.to_string_lossy().to_string();
    let (bind_out, _) = run_capture(&py, &[bind_path.as_str()]);
    if bind_out.contains("BIND_OK") {
        write_c(&format!("   [ok] port {} is free/bindable", defp), GREEN);
    } else {
        write_c(
            &format!(
                "   [X] CANNOT BIND port {}: {}",
                defp,
                bind_out.trim().lines().next().unwrap_or("")
            ),
            RED,
        );
        write_c(
            "      port busy or blocked. close the app holding it, or change the port.",
            YELLOW,
        );
    }
    let _ = std::fs::remove_dir_all(&dprobe);
    println!();
    pause_back();
}
