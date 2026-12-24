//! Small Windows bits: file pickers, Downloads, single instance.

use std::path::PathBuf;
use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow};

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

/// One .wav file for a notification sound.
pub fn pick_wav() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 4096];
    let filter: Vec<u16> = "Sounds (*.wav)\0*.wav\0\0".encode_utf16().collect();
    let title = wide("Choose a notification sound");
    let media = std::env::var("WINDIR").map(|w| format!("{w}\\Media")).unwrap_or_default();
    let dir = wide(&media);
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed) as _;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrInitialDir = dir.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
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

/// True in the window-less UI test (`shots::ui_shots`): nothing may open on the desktop then.
fn headless() -> bool {
    std::env::var_os("GM_UI_SHOTS").is_some()
}

/// Shows a saved file in Explorer.
pub fn reveal(path: &std::path::Path) {
    if headless() {
        return;
    }
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
}

/// Opens a link or file with its default app (browser, viewer).
pub fn launch(target: impl AsRef<std::ffi::OsStr>) {
    if headless() {
        return;
    }
    let _ = open::that_detached(target);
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
        if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 {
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
    let name = wide("gmail-rs-main-window");
    for _ in 0..240 {
        unsafe {
            // on success the handle is deliberately never closed: it lives as long as the process
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if GetLastError() != windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS {
                return true;
            }
            if !h.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
        if focus_existing() {
            return false;
        }
        // the other one is closing and still sending or saving something: open when it's done
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

/// Paints Windows' title bar in the app's theme (light or dark, and the theme's colors), so it
/// doesn't stay dark when the app is light or the other way round. Only calls Windows when the
/// colors change.
pub fn title_bar(dark: bool, bg: egui::Color32, text: egui::Color32) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    let hwnd = crate::backend::HWND.load(Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }
    let bgr = |c: egui::Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
    let key = (hwnd as u64) << 49 ^ (dark as u64) << 48 ^ (bgr(bg) as u64) << 24 ^ bgr(text) as u64;
    if LAST.swap(key, Ordering::Relaxed) == key {
        return;
    }
    // DWMWA_USE_IMMERSIVE_DARK_MODE 20, DWMWA_BORDER_COLOR 34, DWMWA_CAPTION_COLOR 35, DWMWA_TEXT_COLOR 36
    let set = |attr: u32, v: u32| unsafe { DwmSetWindowAttribute(hwnd as _, attr, &v as *const u32 as *const _, 4) };
    set(20, dark as u32);
    set(35, bgr(bg));
    set(34, bgr(bg));
    set(36, bgr(text));
}
