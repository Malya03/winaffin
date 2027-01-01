//! Visible top-level window discovery, including classic consoles whose window
//! belongs to conhost.exe while GetWindowThreadProcessId reports the client
//! (cmd.exe). We inject into the real owner but display the friendly client name.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_NATIVE, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::affinity::{self, AffinityStatus};
use crate::ffi::{
    eq_wide, from_wide, image_path, is_class, load_library, proc_by_name, OwnedHandle, WinResult,
};
use crate::pe::{process_arch, TargetArch};

#[derive(Clone, PartialEq)]
pub struct WindowInfo {
    pub hwnd: HWND,
    /// Thread the window is reported to belong to.
    tid: u32,
    /// Process we inject into (conhost.exe for classic consoles).
    pub target_pid: u32,
    /// Process shown to the user.
    pub display_pid: u32,
    pub name: String,
    /// Native path (\Device\...) of that process' program, empty if unknown.
    pub image: String,
    pub title: String,
    pub arch: TargetArch,
    pub status: AffinityStatus,
    /// Whether the name and target_pid are certain. If not, the next refresh looks
    /// them up again.
    pub resolved: bool,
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
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut c_void,
            4,
        )
    };
    hr == 0 && cloaked != 0
}

/// Enumerate candidate windows, excluding our own window. Windows that are in `prev`,
/// the previous result, cost no process query.
pub fn enumerate(own: HWND, mut prev: Vec<WindowInfo>) -> Vec<WindowInfo> {
    let mut ctx = Ctx {
        own,
        hwnds: Vec::with_capacity(64),
    };
    unsafe { EnumWindows(Some(enum_proc), &mut ctx as *mut Ctx as LPARAM) };

    let mut out: Vec<WindowInfo> = Vec::with_capacity(ctx.hwnds.len());
    let mut buf = [0u16; 512];
    for hwnd in ctx.hwnds {
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        let title = from_wide(&buf[..n.max(0) as usize]);
        let status = affinity::read_status(hwnd);

        let Some((tid, pid)) = thread_and_pid(hwnd) else {
            continue; // closed since EnumWindows
        };
        out.push(match reusable(&prev, hwnd, tid, pid) {
            Some(i) => WindowInfo { title, status, ..prev.swap_remove(i) },
            None => look_up(hwnd, tid, pid, title, status, &out),
        });
    }
    out
}

/// Index of the entry for this very window. A recycled handle does not match, unless
/// its thread and process ids were recycled along with it.
fn reusable(prev: &[WindowInfo], hwnd: HWND, tid: u32, pid: u32) -> Option<usize> {
    prev.iter()
        .position(|w| w.resolved && (w.hwnd, w.tid, w.display_pid) == (hwnd, tid, pid))
}

/// Ask about the processes of a window, unless `listed` has another one of theirs.
fn look_up(
    hwnd: HWND,
    tid: u32,
    pid: u32,
    title: String,
    status: AffinityStatus,
    listed: &[WindowInfo],
) -> WindowInfo {
    let (target_pid, found) = target_of(hwnd, pid);
    let sibling = listed
        .iter()
        .find(|w| w.resolved && (w.display_pid, w.target_pid) == (pid, target_pid));
    let (name, image, arch) = match sibling {
        Some(w) => (Some(w.name.clone()), w.image.clone(), w.arch),
        None => {
            let proc = open(pid).ok();
            let image = proc.as_ref().and_then(native_image).unwrap_or_default();
            let name = if image.is_empty() {
                snapshot_name(pid)
            } else {
                Some(file_name(&image).to_owned())
            };
            let target = if target_pid == pid { proc } else { open(target_pid).ok() };
            let arch = target.and_then(|h| process_arch(h.get()).ok());
            (name, image, arch.unwrap_or(TargetArch::X64))
        }
    };
    WindowInfo {
        hwnd,
        tid,
        target_pid,
        display_pid: pid,
        resolved: found && name.is_some(),
        name: name.unwrap_or_else(|| format!("pid {pid}")),
        image,
        title,
        arch,
        status,
    }
}

/// Thread and process a window is reported to belong to, for a classic console those
/// of its client; None if the window is gone.
fn thread_and_pid(hwnd: HWND) -> Option<(u32, u32)> {
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (tid != 0).then_some((tid, pid))
}

/// Process to inject into for a window reported to belong to `pid`, and whether that
/// is certain: false if the host of a console was not found.
fn target_of(hwnd: HWND, pid: u32) -> (u32, bool) {
    if !is_class(hwnd, "ConsoleWindowClass") {
        return (pid, true);
    }
    console_host_pid(hwnd, pid).map_or((pid, false), |host| (host, true))
}

/// Process to inject into for this window; None if the window is gone.
pub fn target_pid(hwnd: HWND) -> Option<u32> {
    thread_and_pid(hwnd).map(|(_, pid)| target_of(hwnd, pid).0)
}

/// Whether `target`, an earlier target_pid, still is the one for this window. Queries
/// no process in the usual cases, so timers can ask for every window.
pub fn owned_by(hwnd: HWND, target: u32) -> bool {
    thread_and_pid(hwnd).is_some_and(|(_, pid)| {
        pid == target || real_owner(hwnd) == Some(target) || target_of(hwnd, pid).0 == target
    })
}

/// Friendly name of the program a window belongs to.
pub fn display_name(hwnd: HWND) -> Option<String> {
    thread_and_pid(hwnd).and_then(|(_, pid)| process_name(pid))
}

fn open(pid: u32) -> WinResult<OwnedHandle> {
    OwnedHandle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
}

/// Image name of a process (e.g. "cmd.exe").
fn process_name(pid: u32) -> Option<String> {
    let image = open(pid).ok().as_ref().and_then(native_image);
    image.map(|i| file_name(&i).to_owned()).or_else(|| snapshot_name(pid))
}

fn native_image(proc: &OwnedHandle) -> Option<String> {
    image_path(proc.get(), PROCESS_NAME_NATIVE, &mut [0u16; 1024]).map(from_wide)
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// For a process that cannot be opened.
fn snapshot_name(pid: u32) -> Option<String> {
    with_snapshot(|e| (e.th32ProcessID == pid).then(|| from_wide(&e.szExeFile)))
}

/// Process that owns a window, for a classic console its conhost.exe, from
/// win32u!NtUserQueryWindow(hwnd, 1).
fn real_owner(hwnd: HWND) -> Option<u32> {
    type QueryWindow = unsafe extern "system" fn(HWND, i32) -> isize;
    static QUERY: OnceLock<Option<QueryWindow>> = OnceLock::new();
    let query = (*QUERY.get_or_init(|| {
        let p = proc_by_name(load_library("win32u.dll")?, c"NtUserQueryWindow")?;
        Some(unsafe { std::mem::transmute::<*const c_void, QueryWindow>(p) })
    }))?;
    Some(unsafe { query(hwnd, 1) } as u32).filter(|&pid| pid != 0)
}

/// Resolve the conhost.exe that actually owns a classic console window.
fn console_host_pid(hwnd: HWND, client_pid: u32) -> Option<u32> {
    if let Some(pid) = real_owner(hwnd)
        && pid != client_pid
        && process_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("conhost.exe"))
    {
        return Some(pid);
    }
    // Fallback: a conhost.exe child of the console client.
    with_snapshot(|e| {
        let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
        (e.th32ParentProcessID == client_pid && eq_wide(&e.szExeFile[..end], "conhost.exe"))
            .then_some(e.th32ProcessID)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_same_window_is_reused() {
        let window = |hwnd: usize, resolved| WindowInfo {
            hwnd: hwnd as HWND,
            tid: 20,
            target_pid: 31,
            display_pid: 30,
            name: "cmd.exe".into(),
            image: String::new(),
            title: String::new(),
            arch: TargetArch::X64,
            status: AffinityStatus::Normal,
            resolved,
        };
        let prev = [window(1, true), window(2, true), window(3, false)];
        assert_eq!(reusable(&prev, 2 as HWND, 20, 30), Some(1));
        assert_eq!(reusable(&prev, 4 as HWND, 20, 30), None);
        assert_eq!(reusable(&prev, 2 as HWND, 21, 30), None);
        // The process id of a console is that of its client, not of its host.
        assert_eq!(reusable(&prev, 2 as HWND, 20, 31), None);
        assert_eq!(reusable(&prev, 3 as HWND, 20, 30), None); // to be looked up again
    }

    #[test]
    fn file_name_of_a_native_path() {
        assert_eq!(file_name(r"\Device\HarddiskVolume3\Dir\app.exe"), "app.exe");
        assert_eq!(file_name("app.exe"), "app.exe");
    }
}
