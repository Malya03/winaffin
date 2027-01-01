//! Visible top-level window discovery, including classic consoles whose window
//! belongs to conhost.exe while GetWindowThreadProcessId reports the client
//! (cmd.exe). We inject into the real owner but display the friendly client name.

use std::ffi::c_void;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, MAX_PATH};
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::GetModuleBaseNameW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};

use crate::affinity::{self, AffinityStatus};
use crate::ffi::{from_wide, load_library, proc_by_name, OwnedHandle, DWMWA_CLOAKED};
use crate::pe::{process_arch, TargetArch};

pub struct WindowInfo {
    pub hwnd: HWND,
    /// Process we inject into (conhost.exe for classic consoles).
    pub target_pid: u32,
    /// Process shown to the user.
    pub display_pid: u32,
    pub name: String,
    pub title: String,
    pub arch: TargetArch,
    pub status: AffinityStatus,
}

struct Ctx {
    own: HWND,
    hwnds: Vec<HWND>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam as *mut Ctx) };
    if hwnd != ctx.own
        && unsafe { IsWindowVisible(hwnd) } != 0
        && unsafe { GetWindowTextLengthW(hwnd) } != 0
        && !is_cloaked(hwnd)
    {
        ctx.hwnds.push(hwnd);
    }
    1
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            4,
        )
    };
    hr == 0 && cloaked != 0
}

/// Enumerate candidate windows, excluding our own window.
pub fn enumerate(own: HWND) -> Vec<WindowInfo> {
    let mut ctx = Ctx {
        own,
        hwnds: Vec::with_capacity(64),
    };
    unsafe { EnumWindows(Some(enum_proc), &mut ctx as *mut Ctx as LPARAM) };

    let mut out = Vec::with_capacity(ctx.hwnds.len());
    let mut title = [0u16; 512];
    for hwnd in ctx.hwnds {
        let tn = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        let title_s = from_wide(&title[..tn.max(0) as usize]);

        let Some((client_pid, target_pid)) = owner_pids(hwnd) else {
            continue; // closed since EnumWindows
        };

        let name = process_name(client_pid).unwrap_or_else(|| format!("pid {client_pid}"));
        let (arch, status) = probe(target_pid, hwnd);
        out.push(WindowInfo {
            hwnd,
            target_pid,
            display_pid: client_pid,
            name,
            title: title_s,
            arch,
            status,
        });
    }
    out
}

/// (process shown to the user, process to inject into); None if the window is gone.
fn owner_pids(hwnd: HWND) -> Option<(u32, u32)> {
    let mut client_pid = 0u32;
    if unsafe { GetWindowThreadProcessId(hwnd, &mut client_pid) } == 0 {
        return None;
    }
    let mut class = [0u16; 260];
    let cn = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    let target_pid = if from_wide(&class[..cn.max(0) as usize]) == "ConsoleWindowClass" {
        console_host_pid(hwnd, client_pid).unwrap_or(client_pid)
    } else {
        client_pid
    };
    Some((client_pid, target_pid))
}

/// Process to inject into for this window; None if the window is gone.
pub fn target_pid(hwnd: HWND) -> Option<u32> {
    owner_pids(hwnd).map(|(_, target)| target)
}

/// Friendly name of the program a window belongs to.
pub fn display_name(hwnd: HWND) -> Option<String> {
    owner_pids(hwnd).and_then(|(client, _)| process_name(client))
}

fn probe(pid: u32, hwnd: HWND) -> (TargetArch, AffinityStatus) {
    let status = affinity::read_status(hwnd);
    let arch = match OwnedHandle::new(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    }) {
        Ok(h) => process_arch(h.get()).unwrap_or(TargetArch::X64),
        Err(_) => TargetArch::X64,
    };
    (arch, status)
}

/// Friendly image name of a process (e.g. "cmd.exe").
fn process_name(pid: u32) -> Option<String> {
    if let Ok(h) = OwnedHandle::new(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid)
    }) {
        let mut buf = [0u16; MAX_PATH as usize];
        let n =
            unsafe { GetModuleBaseNameW(h.get(), std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) };
        if n != 0 {
            return Some(from_wide(&buf[..n as usize]));
        }
    }
    snapshot_name(pid)
}

/// Resolve the conhost.exe that actually owns a classic console window.
fn console_host_pid(hwnd: HWND, client_pid: u32) -> Option<u32> {
    // Preferred: win32u!NtUserQueryWindow(hwnd, 1) gives the owning process id.
    if let Some(win32u) = load_library("win32u.dll") {
        if let Some(p) = proc_by_name(win32u, b"NtUserQueryWindow\0") {
            type QueryWindow = unsafe extern "system" fn(HWND, i32) -> isize;
            let f: QueryWindow = unsafe { std::mem::transmute(p) };
            let pid = unsafe { f(hwnd, 1) } as u32;
            if pid != 0 && pid != client_pid && name_is(pid, "conhost.exe") {
                return Some(pid);
            }
        }
    }
    // Fallback: a conhost.exe child of the console client.
    with_snapshot(|e| {
        if e.th32ParentProcessID == client_pid
            && from_wide(&e.szExeFile).eq_ignore_ascii_case("conhost.exe")
        {
            Some(e.th32ProcessID)
        } else {
            None
        }
    })
}

fn name_is(pid: u32, name: &str) -> bool {
    process_name(pid)
        .map(|n| n.eq_ignore_ascii_case(name))
        .unwrap_or(false)
}

fn snapshot_name(pid: u32) -> Option<String> {
    with_snapshot(|e| {
        (e.th32ProcessID == pid).then(|| from_wide(&e.szExeFile))
    })
}

/// Iterate the process snapshot, returning the first non-None mapping.
fn with_snapshot<T>(mut f: impl FnMut(&PROCESSENTRY32W) -> Option<T>) -> Option<T> {
    let snap = OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }).ok()?;
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap.get(), &mut e) };
    while ok != 0 {
        if let Some(v) = f(&e) {
            return Some(v);
        }
        ok = unsafe { Process32NextW(snap.get(), &mut e) };
    }
    None
}
