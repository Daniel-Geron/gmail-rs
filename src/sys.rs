//! Small Windows bits: file pickers, Downloads, single instance.

use std::path::PathBuf;
use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Files to attach, from the standard Windows "Open" dialog (blocking).
pub fn pick_files() -> Vec<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 64 * 1024];
    let filter: Vec<u16> = "All files\0*.*\0\0".encode_utf16().collect();
    let title = wide("Attach files");
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed) as _;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_ALLOWMULTISELECT;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return vec![];
        }
    }
    // one file: the full path; several: the folder, then each name, separated by NULs
    let parts: Vec<String> = buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.len() {
        0 => vec![],
        1 => vec![PathBuf::from(&parts[0])],
        _ => parts[1..].iter().map(|n| PathBuf::from(&parts[0]).join(n)).collect(),
    }
}

pub fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() { "attachment".into() } else { s }
}

/// A free file name in the Downloads folder ("report (1).pdf" if "report.pdf" exists).
pub fn download_path(name: &str) -> PathBuf {
    let dir = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Downloads");
    let _ = std::fs::create_dir_all(&dir);
    let name = safe_name(name);
    let p = dir.join(&name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    for i in 1..1000 {
        let p = dir.join(format!("{stem} ({i}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(name)
}

/// Shows a saved file in Explorer.
pub fn reveal(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
}

fn hwnd_file() -> PathBuf {
    crate::config::data_dir().join("window.txt")
}

/// Remembers the main window so a second start (or a notification click) can bring it back.
pub fn remember_window() {
    let h = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        let _ = std::fs::write(hwnd_file(), h.to_string());
    }
}

/// Brings the open window to the front. False if there is none.
pub fn focus_existing() -> bool {
    let Some(h) = std::fs::read_to_string(hwnd_file()).ok().and_then(|s| s.trim().parse::<isize>().ok()) else { return false };
    let hwnd = h as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        // an idle window draws no frames; make it paint so it sees the request at once
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, std::ptr::null(), 0);
    }
    true
}

/// Single-instance guard. Returns false if another window is already open (and brings that
/// one to the front).
pub fn claim_main_instance() -> bool {
    unsafe {
        let name = wide("gmail-rs-main-window");
        // the handle is deliberately never closed: it lives as long as the process
        let _ = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS {
            focus_existing();
            return false;
        }
        true
    }
}
