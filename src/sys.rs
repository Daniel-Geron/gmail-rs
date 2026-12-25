//! Small Windows bits: file pickers, Downloads, single instance.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Files to attach (`pictures`: to put into the text), from the standard Windows "Open" window.
/// It blocks like [`ask_save`]. Empty: cancelled. (The window-less test gets `GM_ATTACH`.)
pub fn ask_files(pictures: bool) -> Result<Vec<PathBuf>, String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::{GUID, w};
    if headless() {
        return Ok(std::env::var("GM_ATTACH").map(|v| v.split('|').map(PathBuf::from).collect()).unwrap_or_default());
    }
    let _com = Com::new();
    let ask = || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        // (with its own name Windows remembers the folder used last for these, apart from the
        // one things are saved in)
        d.SetClientGuid(&GUID::from_u128(0x6b1f4c5e_7d0a_4a43_9d55_2f1c6f0a9e31))?;
        d.SetTitle(if pictures { w!("Insert photos") } else { w!("Attach files") })?;
        d.SetOkButtonLabel(if pictures { w!("Insert") } else { w!("Attach") })?;
        let all = COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") };
        if pictures {
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Pictures"), pszSpec: w!("*.png;*.jpg;*.jpeg;*.gif;*.webp;*.bmp") }, all])?;
        } else {
            d.SetFileTypes(&[all])?;
        }
        if !show(&d, None, FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST)? {
            return Ok(vec![]);
        }
        let items = d.GetResults()?;
        (0..items.GetCount()?).map(|i| Ok(taken(items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?).into())).collect()
    };
    ask().map_err(|e: windows::core::Error| e.message())
}

/// One .wav file for a notification sound.
pub fn pick_wav() -> Option<PathBuf> {
    if headless() {
        return Some("C:\\Sounds\\My own.wav".into());
    }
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

/// COM on this (background) thread for as long as it's held.
struct Com(bool);

impl Com {
    fn new() -> Com {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// A string Windows gave us to keep: copied, then freed.
unsafe fn taken(p: windows::core::PWSTR) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    unsafe {
        let s = std::ffi::OsString::from_wide(p.as_wide());
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// "Israel Standard Time": the time zone Windows is set to, in its language.
pub fn time_zone() -> String {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    unsafe {
        let mut t: TIME_ZONE_INFORMATION = std::mem::zeroed();
        // (2: it's daylight saving time)
        let name = if GetTimeZoneInformation(&mut t) == 2 { t.DaylightName } else { t.StandardName };
        String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())])
    }
}

/// The Downloads folder, wherever Windows has it (it can be moved to another drive).
pub fn downloads_dir() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    if !headless() {
        if let Ok(p) = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) } {
            return unsafe { taken(p) }.into();
        }
    }
    // (never the real one in a test: what it downloads isn't the user's)
    #[cfg(test)]
    let home = crate::config::data_dir();
    #[cfg(not(test))]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = home.join("Downloads");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The "Save as" window with `name` filled in, starting in `dir`. `None`: cancelled. Windows
/// itself asks before a file is replaced. It blocks until it's closed, so call it on a
/// background thread: the window keeps working (sending, refreshing) behind it.
pub fn ask_save(dir: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FILEOPENDIALOGOPTIONS, FileSaveDialog, IFileSaveDialog};
    use windows::core::{HSTRING, PCWSTR, w};
    if headless() {
        return Ok(test_pick(dir).map(|d| d.join(name)));
    }
    let _com = Com::new();
    let ask = || unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let all = COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") };
        match crate::save::split_ext(name).1.strip_prefix('.') {
            Some(ext) => {
                let (what, files) = (HSTRING::from(format!("{} file (*.{ext})", ext.to_uppercase())), HSTRING::from(format!("*.{ext}")));
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(what.as_ptr()), pszSpec: PCWSTR(files.as_ptr()) }, all])?;
                // a new name typed without an ending gets the same one
                d.SetDefaultExtension(&HSTRING::from(ext))?;
            }
            None => d.SetFileTypes(&[all])?,
        }
        d.SetFileName(&HSTRING::from(name))?;
        ask(&d, dir, FILEOPENDIALOGOPTIONS(0))
    };
    ask().map_err(|e: windows::core::Error| e.message())
}

/// The window to pick a folder in, starting in `dir`. Like [`ask_save`].
pub fn ask_folder(dir: &Path, title: &str, button: &str) -> Result<Option<PathBuf>, String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog};
    use windows::core::HSTRING;
    if headless() {
        return Ok(test_pick(dir));
    }
    let _com = Com::new();
    let ask = || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetTitle(&HSTRING::from(title))?;
        d.SetOkButtonLabel(&HSTRING::from(button))?;
        ask(&d, dir, FOS_PICKFOLDERS)
    };
    ask().map_err(|e: windows::core::Error| e.message())
}

/// Shows a file or folder dialog, and what was picked in it.
unsafe fn ask(d: &windows::Win32::UI::Shell::IFileDialog, dir: &Path, options: windows::Win32::UI::Shell::FILEOPENDIALOGOPTIONS) -> windows::core::Result<Option<PathBuf>> {
    use windows::Win32::UI::Shell::SIGDN_FILESYSPATH;
    unsafe {
        let ok = show(d, Some(dir), options)?;
        if ok { Ok(Some(taken(d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?).into())) } else { Ok(None) }
    }
}

/// Shows a file dialog over the window, starting in `dir` or where it was last. False: cancelled.
unsafe fn show(d: &windows::Win32::UI::Shell::IFileDialog, dir: Option<&Path>, options: windows::Win32::UI::Shell::FILEOPENDIALOGOPTIONS) -> windows::core::Result<bool> {
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, IShellItem, SHCreateItemFromParsingName};
    use windows::core::{HRESULT, HSTRING};
    const CANCELLED: HRESULT = HRESULT(0x800704C7u32 as i32);
    unsafe {
        d.SetOptions(d.GetOptions()? | options | FOS_FORCEFILESYSTEM)?;
        if let Some(dir) = dir {
            // the last folder may be gone (a USB stick that was taken out)
            let dir = if dir.is_dir() { dir.to_path_buf() } else { downloads_dir() };
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None::<&windows::Win32::System::Com::IBindCtx>) {
                d.SetFolder(&item)?;
            }
        }
        let owner = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        match d.Show(Some(windows::Win32::Foundation::HWND(owner as *mut _))) {
            Ok(()) => Ok(true),
            Err(e) if e.code() == CANCELLED => Ok(false),
            Err(e) => Err(e),
        }
    }
}

/// What the window-less test answers instead of a dialog: `GM_PICK=cancel` is Cancel,
/// `GM_PICK=<folder>` picks that folder, and without it it's OK right away.
fn test_pick(dir: &Path) -> Option<PathBuf> {
    let dir = match std::env::var("GM_PICK") {
        Ok(p) if p == "cancel" => return None,
        Ok(p) => p.into(),
        Err(_) => dir.to_path_buf(),
    };
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// A folder's name the way Explorer shows it: "Downloads", "Data (D:)". On a background thread:
/// asking about a network folder can take a while.
pub fn folder_name(dir: &Path) -> String {
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
    if !headless() {
        let _com = Com::new();
        let shown = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&windows::core::HSTRING::from(dir.as_os_str()), None::<&windows::Win32::System::Com::IBindCtx>).and_then(|i| i.GetDisplayName(SIGDN_NORMALDISPLAY)) };
        if let Ok(p) = shown {
            return unsafe { taken(p) }.to_string_lossy().into_owned();
        }
    }
    dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A name Windows takes for a file: none of its special characters, not too long, and no marks
/// that change the writing direction (they can hide what kind of file it is).
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c })
        .collect();
    let (stem, ext) = crate::save::split_ext(s.trim().trim_end_matches(['.', ' ']));
    let mut len = 0;
    let stem: String = stem
        .chars()
        .take_while(|c| {
            len += c.len_utf16();
            len <= 150
        })
        .collect();
    if stem.is_empty() { "attachment".into() } else { format!("{stem}{ext}") }
}

/// Marks a file as one from the internet, as browsers do: Windows then asks before it runs a
/// program, and Office opens a document protected.
pub fn from_the_web(path: &std::path::Path) {
    let mut p = path.as_os_str().to_owned();
    p.push(":Zone.Identifier");
    let _ = std::fs::write(p, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

/// Files that do something when they're opened, instead of showing something.
pub fn is_program(name: &str) -> bool {
    const ENDS: &[&str] = &[
        "exe", "com", "scr", "pif", "bat", "cmd", "js", "jse", "vbs", "vbe", "wsf", "wsh", "ws", "sct", "shb", "ps1", "psm1", "msi", "msp", "mst", "hta", "cpl", "jar", "jnlp", "lnk", "url", "reg", "scf", "inf", "msc", "iso", "img", "vhd", "vhdx", "gadget", "chm", "hlp", "xll", "wll", "ade", "adp", "appx",
        "appxbundle", "msix", "msixbundle", "application", "appref-ms", "settingcontent-ms", "library-ms", "search-ms", "py", "pyw", "rdp",
    ];
    name.trim_end_matches(['.', ' ']).rsplit_once('.').is_some_and(|x| ENDS.contains(&x.1.to_ascii_lowercase().as_str()))
}

/// Where copies of attachments go that are looked at in another app.
pub fn temp_dir() -> PathBuf {
    if cfg!(test) { crate::config::test_folder("open") } else { std::env::temp_dir().join("gmail-rs") }
}

/// Deletes the copies of attachments and the pages that were printed after two days: they're
/// private, and nobody else would.
pub fn tidy_up() {
    std::thread::spawn(|| {
        let limit = std::time::SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
        for dir in [temp_dir(), crate::print::folder()] {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t < limit)) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    });
}

/// True in tests: nothing may open on the desktop then, and the clipboard is the user's.
pub fn headless() -> bool {
    cfg!(test) || std::env::var_os("GM_UI_SHOTS").is_some()
}

/// Puts text on the clipboard, with its looks for the programs that take them.
pub fn copy_rich(ctx: &egui::Context, html: &str, plain: &str) {
    if headless() {
        ctx.data_mut(|d| d.insert_temp(copied().with("html"), html.to_string()));
    } else if arboard::Clipboard::new().and_then(|mut b| b.set_html(html, Some(plain))).is_ok() {
        return;
    }
    ctx.copy_text(plain.to_string());
}

/// The text on the clipboard. (In tests: what was copied last in the window that's tested.)
pub fn clipboard_text(ctx: &egui::Context) -> Option<String> {
    if headless() {
        return ctx.data(|d| d.get_temp(copied()));
    }
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Where the driver of the tests keeps that.
pub fn copied() -> egui::Id {
    egui::Id::new("copied")
}

/// Whether the keyboard's language is Hebrew now.
pub fn hebrew_keyboard() -> bool {
    #[cfg(test)]
    return HEBREW.get();
    // (the low ten bits are the language)
    #[cfg(not(test))]
    return unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(0) } as usize & 0x3ff == 0x0d;
}

#[cfg(test)]
thread_local!(pub static HEBREW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// What the tests (all of them) would have opened.
#[cfg(test)]
pub static LAUNCHED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);

/// Shows files (all in one folder) in Explorer, selected. On a background thread.
pub fn reveal(files: &[PathBuf]) -> Result<(), String> {
    use windows::Win32::UI::Shell::{Common::ITEMIDLIST, ILCreateFromPathW, ILFindLastID, ILFree, SHOpenFolderAndSelectItems};
    use windows::core::HSTRING;
    let Some(dir) = files.first().and_then(|f| f.parent()) else { return Ok(()) };
    #[cfg(test)]
    LAUNCHED.lock().unwrap().push(format!("folder of {}", files[0].display()));
    if headless() {
        return Ok(());
    }
    let _com = Com::new();
    unsafe {
        let folder = ILCreateFromPathW(&HSTRING::from(dir.as_os_str()));
        if folder.is_null() {
            return Err(format!("The folder {} isn't there any more.", dir.display()));
        }
        // (files moved or deleted since are left out)
        let items: Vec<*mut ITEMIDLIST> = files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str()))).filter(|p| !p.is_null()).collect();
        let res = if items.is_empty() {
            launch(dir);
            Ok(())
        } else {
            let names: Vec<*const ITEMIDLIST> = items.iter().map(|p| ILFindLastID(*p) as *const _).collect();
            SHOpenFolderAndSelectItems(folder, Some(&names), 0).map_err(|e| format!("Couldn't open the folder: {}", e.message()))
        };
        for p in items.into_iter().chain([folder]) {
            ILFree(Some(p));
        }
        res
    }
}

/// Opens a link or file with its default app (browser, viewer).
pub fn launch(target: impl AsRef<std::ffi::OsStr>) {
    let _ = try_launch(target);
}

/// ... and says if that isn't possible.
pub fn try_launch(target: impl AsRef<std::ffi::OsStr>) -> std::io::Result<()> {
    #[cfg(test)]
    LAUNCHED.lock().unwrap().push(target.as_ref().to_string_lossy().to_string());
    if headless() {
        return Ok(());
    }
    open::that_detached(target)
}

fn hwnd_file() -> PathBuf {
    crate::config::data_dir().join("window.txt")
}

/// Remembers the main window so a second start (or a notification click) can bring it back.
pub fn remember_window() {
    let h = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        let _ = crate::disk::write(&hwnd_file(), h.to_string().as_bytes());
    }
}

/// Brings the open window to the front. False if there is none.
pub fn focus_existing() -> bool {
    let Some(h) = crate::disk::read(&hwnd_file()).ok().flatten().and_then(|b| String::from_utf8_lossy(&b).trim().parse::<isize>().ok()) else { return false };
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

/// A named flag every gmail-rs process can see, up for as long as one of them holds it.
pub struct Flag(windows_sys::Win32::Foundation::HANDLE);

impl Flag {
    /// Puts it up; true if it was up already.
    fn raise(name: &str) -> (Flag, bool) {
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr());
            let already = GetLastError() == windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
            (Flag(h), already)
        }
    }

    fn is_up(name: &str) -> bool {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        !Flag(unsafe { OpenMutexW(SYNCHRONIZE, 0, wide(name).as_ptr()) }).0.is_null()
    }
}

impl Drop for Flag {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

const WINDOW: &str = "gmail-rs-main-window";
const CLOSING: &str = "gmail-rs-closing";

/// Hold it while the window is gone but mail is still being sent or saved.
pub fn closing() -> Flag {
    Flag::raise(CLOSING).0
}

/// Single-instance guard. Returns false if another window is already open (and brings that
/// one to the front).
pub fn claim_main_instance() -> bool {
    claim(WINDOW, CLOSING, focus_existing, Duration::from_secs(10), Duration::from_secs(900))
}

/// The other process may be on its way out. While it's still sending or saving (`closing` is up)
/// it's waited for, up to `busy`: its message would open here as "not sent". But one that's
/// stuck mustn't keep the app from opening for longer than `stuck`.
fn claim(window: &str, closing: &str, focus: impl Fn() -> bool, stuck: Duration, busy: Duration) -> bool {
    let start = Instant::now();
    loop {
        let (flag, already) = Flag::raise(window);
        if !already {
            std::mem::forget(flag); // up for as long as the process lives
            return true;
        }
        drop(flag);
        if focus() {
            return false;
        }
        if start.elapsed() > if Flag::is_up(closing) { busy } else { stuck } {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Ends the process, right now. The usual way out first lets everything clean up after itself,
/// and there Windows' spell checker waits forever for an answer from its own helper process:
/// closing the window left a hidden gmail-rs behind that kept the app from opening again.
/// Everything is saved by the time this is called.
pub fn quit() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::exit(0)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_unless_a_window_is_there() {
        let ms = Duration::from_millis;
        let name = |s: &str| format!("gmail-rs-test-{s}-{}", std::process::id());
        let timed = |w: &str, c: &str, focus: bool| {
            let t = Instant::now();
            (claim(w, c, || focus, ms(600), ms(1500)), t.elapsed())
        };
        // nothing open
        let (ok, t) = timed(&name("free"), &name("c0"), false);
        assert!(ok && t < ms(200));
        // open: that one comes to the front
        let (w, c) = (name("held"), name("c1"));
        let held = Flag::raise(&w).0;
        let (ok, t) = timed(&w, &c, true);
        assert!(!ok && t < ms(200));
        // stuck without a window: opens anyway, soon
        let (ok, t) = timed(&w, &c, false);
        assert!(ok && t > ms(550) && t < ms(1300), "{t:?}");
        // still sending: waits longer
        let sending = Flag::raise(&c).0;
        let (ok, t) = timed(&w, &c, false);
        assert!(ok && t > ms(1450), "{t:?}");
        // and opens right after it's done
        let (up, ready) = std::sync::mpsc::channel();
        let (w2, c2) = (w.clone(), c.clone());
        std::thread::spawn(move || {
            let _flags = (Flag::raise(&w2), Flag::raise(&c2));
            up.send(()).unwrap();
            std::thread::sleep(ms(300));
        });
        ready.recv().unwrap();
        drop((held, sending));
        let (ok, t) = timed(&w, &c, false);
        assert!(ok && t > ms(200) && t < ms(900), "{t:?}");
    }
}
