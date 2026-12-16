#![allow(dead_code)]
#![windows_subsystem = "windows"]

mod gui;
mod ping;
mod proc;
mod state;
mod tgproxy;
mod ui;
mod update;
mod win;
mod zapret;

use state::*;
use std::sync::atomic::Ordering;

pub(crate) fn auto_launch(p: &P) {
    let last = match read_last_cfg(p) {
        Some(l) => l,
        None => return,
    };
    let vals = get_last_values(p);
    if last.zapret_running && !vals.bat.is_empty() && std::path::Path::new(&vals.bat).exists() {
        let _ = zapret::start_zapret(p, &std::path::PathBuf::from(&vals.bat));
    }
    if last.tgproxy_running {
        let (h, port, secret) = current_tg_identity(p);
        let _ = tgproxy::start_tgproxy(p, &h, port, &secret);
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let dir = std::env::var("TEMP").unwrap_or_else(|_| ".".to_string());
        let _ = std::fs::write(
            std::path::Path::new(&dir).join("unlock-panic.txt"),
            format!("{}", info),
        );
    }));
    let raw_args: Vec<String> = std::env::args().skip(1).collect();

    let mut args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < raw_args.len() {
        if raw_args[i] == "--root" && i + 1 < raw_args.len() {
            std::env::set_var("UNLOCK_ROOT", &raw_args[i + 1]);
            i += 2;
            continue;
        }
        args.push(raw_args[i].clone());
        i += 1;
    }

    if args.iter().any(|a| a == "--selftest") {
        let mut out = String::new();
        out.push_str(&format!("is_admin: {}\n", win::is_admin()));
        out.push_str(&win::token_diag());
        out.push_str(&format!(
            "exe: {}\n",
            std::env::current_exe()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default()
        ));
        out.push_str(&format!(
            "cwd: {}\n",
            std::env::current_dir()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default()
        ));
        out.push_str(&format!(
            "UNLOCK_ROOT: {}\n",
            std::env::var("UNLOCK_ROOT").unwrap_or_default()
        ));
        out.push_str(&format!(
            "discovered root: {}\n",
            discover_root()
                .map(|r| r.to_string_lossy().to_string())
                .unwrap_or_else(|| "none".into())
        ));
        let _ = std::fs::write(std::env::temp_dir().join("unlock-selftest.txt"), out);
        return;
    }

    let headless = args.iter().any(|a| a == "--autostart");
    let rx = if headless {
        gui::init_output_nul();
        None
    } else {
        Some(gui::init_capture())
    };

    let elevating = args.iter().any(|a| a == "--elevating");
    if !win::is_admin() && std::env::var("UNLOCK_NOUAC").is_err() {
        if !elevating && win::elevate(&args) {
            return;
        }
        gui::msg_box(
            "UNLOCK INTERNET",
            "could not elevate to Administrator (UAC declined or account has no rights).\nRight-click the .bat and choose 'Run as administrator'.",
            0x10,
        );
        std::process::exit(1);
    }

    let root = match discover_root() {
        Some(r) => r,
        None => {
            if !headless {
                gui::msg_box(
                    "UNLOCK INTERNET",
                    "layout not found: put 'zapret' and 'tgproxy' folders in the same folder as this .exe,\nor set UNLOCK_ROOT to the folder that contains them.",
                    0x10,
                );
            }
            std::process::exit(1);
        }
    };
    let p = P::from_root(root);

    repair_autostart();

    if headless {
        proc::HEADLESS.store(true, Ordering::Relaxed);
        auto_launch(&p);
        return;
    }

    gui::run(p, rx.unwrap());
}
