#![allow(dead_code)]

use std::ffi::c_void;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetStdHandle(n: i32) -> isize;
    fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: isize, mode: u32) -> i32;
    fn SetConsoleTitleW(lp: *const u16) -> i32;
    fn GetCurrentProcess() -> isize;
    fn OpenProcess(desired: u32, inherit: i32, pid: u32) -> isize;
    fn GetExitCodeProcess(h: isize, code: *mut u32) -> i32;
    fn CloseHandle(h: isize) -> i32;
    fn GetLastError() -> u32;
}

#[repr(C)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[repr(C)]
struct MibTcpTableOwnerPid {
    num_rows: u32,
    first: MibTcpRowOwnerPid,
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut u8,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
}

/// PID of the process listening on `port` (any local address), or None.
/// Reads the system TCP table: no socket connection, no handshake noise,
/// and works for processes at other integrity levels.
pub fn tcp_listener_pid(port: u16) -> Option<u32> {
    const AF_INET: u32 = 2;
    const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
    const MIB_TCP_STATE_LISTEN: u32 = 2;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    let mut size: u32 = 0;
    let mut rc = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if rc != ERROR_INSUFFICIENT_BUFFER || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    rc = unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr(),
            &mut size,
            0,
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    let tbl = unsafe { &*(buf.as_ptr() as *const MibTcpTableOwnerPid) };
    let rows = unsafe {
        std::slice::from_raw_parts(&tbl.first as *const MibTcpRowOwnerPid, tbl.num_rows as usize)
    };
    for r in rows {
        if r.state != MIB_TCP_STATE_LISTEN {
            continue;
        }
        let lp = r.local_port;
        let net_order = u16::from_be(lp as u16) == port;
        let host_order = lp as u16 == port;
        if net_order || host_order {
            return Some(r.owning_pid);
        }
    }
    None
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(handle: isize, access: u32, token: *mut isize) -> i32;
    fn GetTokenInformation(
        token: isize,
        class: u32,
        buf: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: isize,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
    fn IsUserAnAdmin() -> i32;
}

pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn console_init() {
    unsafe {
        let h = GetStdHandle(-11);
        let mut mode = 0u32;
        if GetConsoleMode(h, &mut mode) != 0 {
            SetConsoleMode(h, mode | 0x0004);
        }
    }
    print!("\x1b[40m\x1b[37m");
    let title = w("UNLOCK INTERNET");
    unsafe {
        SetConsoleTitleW(title.as_ptr());
    }
}

pub fn is_admin() -> bool {
    unsafe {
        if IsUserAnAdmin() != 0 {
            return true;
        }
    }
    token_elevation()
}

fn token_elevation() -> bool {
    unsafe {
        let mut token = 0isize;
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
            return false;
        }
        let mut info = [0u8; 16];
        let ok = GetTokenInformation(token, 20, info.as_mut_ptr() as *mut _, 16, std::ptr::null_mut());
        CloseHandle(token);
        ok != 0 && u32::from_ne_bytes([info[0], info[1], info[2], info[3]]) == 1
    }
}

pub fn token_diag() -> String {
    unsafe {
        let mut s = String::new();
        s.push_str(&format!("IsUserAnAdmin: {}\n", IsUserAnAdmin()));
        let pseudo = GetCurrentProcess();
        let mut token = 0isize;
        let r1 = OpenProcessToken(pseudo, 0x0008, &mut token);
        let e1 = GetLastError();
        s.push_str(&format!(
            "OpenProcessToken: {r1} (err {e1}) token={token:#x}\n"
        ));
        if r1 != 0 {
            let mut info = [0u8; 64];
            let r2 = GetTokenInformation(token, 20, info.as_mut_ptr() as *mut _, 64, std::ptr::null_mut());
            let e2 = GetLastError();
            s.push_str(&format!(
                "TokenElevation(20): {r2} (err {e2}) first8={:02x?}\n",
                &info[..8]
            ));
            let r3 = GetTokenInformation(token, 8, info.as_mut_ptr() as *mut _, 64, std::ptr::null_mut());
            let e3 = GetLastError();
            s.push_str(&format!("TokenType(8): {r3} (err {e3})\n"));
            CloseHandle(token);
        }
        s
    }
}

pub fn elevate(args: &[String]) -> bool {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return false,
    };
    let mut full: Vec<String> = args.to_vec();
    if let Ok(root) = std::env::var("UNLOCK_ROOT") {
        full.push("--root".into());
        full.push(root);
    }
    full.push("--elevating".into());
    let params: String = full
        .iter()
        .map(|a| format!("\"{}\"", a))
        .collect::<Vec<_>>()
        .join(" ");
    let op = w("runas");
    let file = w(&exe.to_string_lossy());
    let pr = w(&params);
    let dir: Option<Vec<u16>> = std::env::current_dir()
        .ok()
        .map(|d| w(&d.to_string_lossy()));
    let dir_ptr = match &dir {
        Some(d) => d.as_ptr(),
        None => std::ptr::null(),
    };
    unsafe { ShellExecuteW(0, op.as_ptr(), file.as_ptr(), pr.as_ptr(), dir_ptr, 1) > 32 }
}

pub fn pid_alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(0x1000, 0, pid);
        if h == 0 {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == 259
    }
}