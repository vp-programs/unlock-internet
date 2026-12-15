#![allow(dead_code)]

use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::ui::*;

pub const PING_SITES: [(&str, &str); 4] = [
    ("instagram", "instagram.com"),
    ("whatsapp", "whatsapp.com"),
    ("telegram", "telegram.org"),
    ("youtube", "youtube.com"),
];

#[derive(Clone)]
pub struct PingRes {
    pub ok: bool,
    pub ip: String,
    pub lat_ms: u128,
    pub stage: String,
}

pub fn test_site_ping(host: &str) -> PingRes {
    let t0 = Instant::now();
    let addrs = match (host, 443u16).to_socket_addrs() {
        Ok(a) => a.collect::<Vec<_>>(),
        Err(_) => {
            return PingRes {
                ok: false,
                ip: "n/a".into(),
                lat_ms: 0,
                stage: "dns".into(),
            }
        }
    };
    let addr = match addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()) {
        Some(a) => *a,
        None => {
            return PingRes {
                ok: false,
                ip: "n/a".into(),
                lat_ms: 0,
                stage: "dns".into(),
            }
        }
    };
    let ip = addr.ip().to_string();
    match TcpStream::connect_timeout(&addr, Duration::from_millis(3000)) {
        Ok(_) => PingRes {
            ok: true,
            ip,
            lat_ms: t0.elapsed().as_millis(),
            stage: String::new(),
        },
        Err(_) => PingRes {
            ok: false,
            ip,
            lat_ms: 0,
            stage: "connect".into(),
        },
    }
}

pub fn ping_one(idx: usize, banner: &dyn Fn()) {
    let (name, host) = PING_SITES[idx];
    crate::ui::cls();
    banner();
    header(&format!("PING {}", name.to_uppercase()), CYAN);
    write_c(&format!("   target : {}   (dns + tcp/443, best of 3)", host), GRAY);
    println!();
    let mut best: Option<PingRes> = None;
    let mut ok_count = 0;
    for i in 1..=3 {
        let r = test_site_ping(host);
        if r.ok {
            ok_count += 1;
            if best.as_ref().map(|b| r.lat_ms < b.lat_ms).unwrap_or(true) {
                best = Some(r.clone());
            }
        }
        let (tag, tag_col) = if r.ok { ("[ok]", GREEN) } else { ("[!!]", RED) };
        let (val, val_col) = if r.ok {
            (format!("{}  {} ms", r.ip, r.lat_ms), CYAN)
        } else if r.stage == "dns" {
            ("DNS RESOLVE FAILED".to_string(), YELLOW)
        } else {
            (format!("{}  tcp connect failed", r.ip), YELLOW)
        };
        write_parts(&[
            (tag, tag_col),
            (&format!("  {:<8}", format!("r{}", i)), WHITE),
            (&val, val_col),
        ]);
        std::thread::sleep(Duration::from_millis(150));
    }
    println!();
    if ok_count > 0 {
        if let Some(b) = best {
            let res = format!("  {} = {} ms ({}/3 ok)", host, b.lat_ms, ok_count);
            write_parts(&[("  RESULT:", CYAN), (&res, GREEN)]);
        }
    } else {
        let res = format!("  {} = UNREACHABLE (0/3 ok)", host);
        write_parts(&[("  RESULT:", CYAN), (&res, RED)]);
    }
}

pub fn ping_all(banner: &dyn Fn()) {
    crate::ui::cls();
    banner();
    header("PING ALL BLOCKED RESOURCES", CYAN);
    write_c("   (dns + tcp/443, best of 3 each)", GRAY);
    println!();
    let mut ok_total = 0;
    for (name, host) in PING_SITES {
        let mut best: Option<PingRes> = None;
        let mut ok_count = 0;
        let mut last_stage = String::new();
        for _ in 1..=3 {
            let r = test_site_ping(host);
            last_stage = r.stage.clone();
            if r.ok {
                ok_count += 1;
                if best.as_ref().map(|b| r.lat_ms < b.lat_ms).unwrap_or(true) {
                    best = Some(r);
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        if ok_count > 0 {
            ok_total += 1;
        }
        if let Some(b) = best {
            write_parts(&[
                ("   [ok ]", GREEN),
                (&format!("  {:<10}", name), WHITE),
                (host, GRAY),
                (&format!("  {} ms", b.lat_ms), CYAN),
                (&format!("  ({}/3 ok)", ok_count), GRAY),
            ]);
        } else {
            let why = if last_stage == "dns" {
                "DNS FAIL"
            } else if last_stage == "connect" {
                "TCP FAIL"
            } else {
                "FAIL"
            };
            write_parts(&[
                ("   [!! ]", RED),
                (&format!("  {:<10}", name), WHITE),
                (host, GRAY),
                (why, YELLOW),
                (&format!("  (0/3 ok)"), GRAY),
            ]);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!();
    let total = PING_SITES.len();
    if ok_total == total {
        let s = format!("  {}/{} reachable - network OK", ok_total, total);
        write_parts(&[("  SUMMARY:", CYAN), (&s, GREEN)]);
    } else if ok_total > 0 {
        let s = format!("  {}/{} reachable - some blocked?", ok_total, total);
        write_parts(&[("  SUMMARY:", CYAN), (&s, YELLOW)]);
    } else {
        let s = format!("  {}/{} reachable - no network / all blocked", ok_total, total);
        write_parts(&[("  SUMMARY:", CYAN), (&s, RED)]);
    }
}

pub fn run_ping_menu(banner: &dyn Fn()) {
    loop {
        crate::ui::cls();
        banner();
        header("PING BLOCKED RESOURCES", CYAN);
        write_c("   test real reachability + latency (dns + tcp/443)", GRAY);
        println!();
        for (i, (name, host)) in PING_SITES.iter().enumerate() {
            menu_row(
                &(i + 1).to_string(),
                &[
                    (&name.to_uppercase(), WHITE),
                    (host, WHITE),
                    ("ping", CYAN),
                ],
            );
        }
        menu_row("all", &[("ping all at once", CYAN)]);
        println!();
        write_c("   [0] back to main menu", WHITE);
        println!();
        let sel = match prompt_choice("   Choice: ") {
            Some(s) => s,
            None => return,
        };
        if sel == "0" {
            return;
        }
        if let Ok(n) = sel.parse::<usize>() {
            if n >= 1 && n <= PING_SITES.len() {
                ping_one(n - 1, banner);
                pause_back();
                continue;
            }
        }
        if sel == "all" || sel == "*" {
            ping_all(banner);
            pause_back();
            continue;
        }
        if !sel.is_empty() {
            write_c("   invalid choice", YELLOW);
            std::thread::sleep(Duration::from_millis(600));
        }
    }
}