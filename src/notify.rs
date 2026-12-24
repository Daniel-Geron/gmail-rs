//! Background notifications: `gmail-rs.exe --background`.
//!
//! A tiny headless process (no window, no egui) with a tray icon. Every 30 seconds it asks
//! Gmail what changed in each signed-in account (one cheap `history` request per account) and
//! pops a Windows notification for new mail, with Archive and Mark as read buttons. It starts
//! with Windows, so mail is announced even when the Gmail window is closed.

use crate::api::{self, Api};
use crate::auth;
use crate::config::{self, NotifyMode, Settings};
use crate::model::*;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const AUMID: &str = "gmail-rs.Gmail";
const CLASS: &str = "gmail-rs-notifier";
const WM_TRAY: u32 = WM_APP + 1;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "gmail-rs notifications";
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

const CMD_OPEN: usize = 1;
const CMD_PAUSE: usize = 2;
const CMD_OFF: usize = 3;
const CMD_QUIT: usize = 4;
const CMD_SYNC: usize = 5;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn copy_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    let v: Vec<u16> = s.encode_utf16().take(N - 1).collect();
    dst[..v.len()].copy_from_slice(&v);
    dst[v.len()] = 0;
}

fn find_agent() -> HWND {
    let class = wide(CLASS);
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

pub fn agent_running() -> bool {
    !find_agent().is_null()
}

pub fn start_agent() {
    if agent_running() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--background").spawn();
    }
}

pub fn stop_agent() {
    let h = find_agent();
    if !h.is_null() {
        unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
    }
}

/// Ask a running helper to check now (after signing in or changing settings).
pub fn poke_agent() {
    let h = find_agent();
    if !h.is_null() {
        unsafe { PostMessageW(h, WM_COMMAND, CMD_SYNC, 0) };
    }
}

fn reg_set(key: &str, name: Option<&str>, value: &str) {
    let k = wide(key);
    let n = name.map(wide);
    let v = wide(value);
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
    }
}

pub fn set_autostart(enable: bool) {
    let key = wide(RUN_KEY);
    let name = wide(RUN_VALUE);
    unsafe {
        if enable {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = wide(&format!("\"{}\" --background", exe.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, cmd.as_ptr() as *const _, (cmd.len() * 2) as u32);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

/// Registers the notification identity (name + icon) and the `gmailrs:` link. Idempotent.
pub fn register() {
    let icon = config::data_dir().join("icon.png");
    // rewritten every start, so a new icon reaches the notifications too
    {
        let px = crate::icon::smooth(128);
        let _ = std::fs::write(&icon, crate::icon::png(&px, 128, 128));
    }
    let key = format!(r"Software\Classes\AppUserModelId\{AUMID}");
    reg_set(&key, Some("DisplayName"), "gmail-rs");
    reg_set(&key, Some("IconUri"), &icon.to_string_lossy());
    reg_set(&key, Some("IconBackgroundColor"), "FFFFFFFF");
    if let Ok(exe) = std::env::current_exe() {
        reg_set(r"Software\Classes\gmailrs", None, "URL:Gmail");
        reg_set(r"Software\Classes\gmailrs", Some("URL Protocol"), "");
        reg_set(r"Software\Classes\gmailrs\shell\open\command", None, &format!("\"{}\" \"%1\"", exe.display()));
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[derive(Clone, Debug)]
pub struct Note {
    pub account: String,
    pub thread: String,
    pub msg: String,
    pub from: String,
    pub subject: String,
    pub snippet: String,
}

fn link(action: &str, account: &str, thread: &str, key: &str) -> String {
    format!("gmailrs:{action}?a={}&t={}&k={key}", auth::enc(account), auth::enc(thread))
}

/// The account's profile picture, if the window has cached it, as a file a toast can show.
fn account_picture(email: &str) -> Option<String> {
    let s = Settings::load();
    let url = s.accounts.iter().find(|a| a.email == email)?.picture.clone();
    if url.is_empty() {
        return None;
    }
    let src = config::cache_dir().join("img").join(format!("{:016x}", crate::images::hash(&url)));
    let dst = config::cache_dir().join(format!("avatar-{:016x}.png", crate::images::hash(&url)));
    if !dst.exists() {
        std::fs::copy(&src, &dst).ok()?;
    }
    Some(dst.to_string_lossy().into_owned())
}

fn show_toast(xml: &str) -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
}

/// A plain notification from the app itself; clicking it opens the app.
pub fn tell(title: &str, text: &str) {
    if cfg!(test) {
        eprintln!("notification: {title}: {text}");
        return;
    }
    let x = format!(
        r#"<toast activationType="protocol" launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><audio silent="true"/></toast>"#,
        esc(&link("open", "", "", &Settings::load().link_key)),
        esc(title),
        esc(text)
    );
    let _ = show_toast(&x);
}

/// One new message.
pub fn toast_note(n: &Note, sound: &str, key: &str) -> windows::core::Result<()> {
    let mut x = format!(r#"<toast activationType="protocol" launch="{}">"#, esc(&link("open", &n.account, &n.thread, key)));
    x += r#"<visual><binding template="ToastGeneric">"#;
    x += &format!("<text>{}</text>", esc(&n.from));
    x += &format!("<text>{}</text>", esc(if n.subject.is_empty() { "(no subject)" } else { &n.subject }));
    if !n.snippet.is_empty() {
        x += &format!("<text>{}</text>", esc(&n.snippet.chars().take(180).collect::<String>()));
    }
    x += &format!(r#"<text placement="attribution">{}</text>"#, esc(&n.account));
    if let Some(p) = account_picture(&n.account) {
        x += &format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, esc(&p));
    }
    x += "</binding></visual><actions>";
    // a sign-in or verification code: one click puts it on the clipboard
    if let Some(code) = crate::codes::find(&n.subject, &n.snippet) {
        x += &format!(r#"<action activationType="protocol" arguments="{}" content="Copy {}"/>"#, esc(&format!("gmailrs:copy?c={}&k={key}", auth::enc(&code))), esc(&code));
    }
    x += &format!(r#"<action activationType="protocol" arguments="{}" content="Archive"/>"#, esc(&link("archive", &n.account, &n.thread, key)));
    x += &format!(r#"<action activationType="protocol" arguments="{}" content="Mark as read"/>"#, esc(&link("read", &n.account, &n.thread, key)));
    x += "</actions>";
    x += &crate::sounds::toast_audio(sound);
    x += "</toast>";
    show_toast(&x)
}

/// Several at once for one account: one summary instead of a pile.
fn toast_summary(account: &str, notes: &[Note], sound: &str, key: &str) -> windows::core::Result<()> {
    let mut x = format!(r#"<toast activationType="protocol" launch="{}">"#, esc(&link("open", account, "", key)));
    x += r#"<visual><binding template="ToastGeneric">"#;
    x += &format!("<text>{} new messages</text>", notes.len());
    let names: Vec<String> = notes.iter().map(|n| n.from.clone()).fold(vec![], |mut v, n| {
        if !v.contains(&n) {
            v.push(n);
        }
        v
    });
    x += &format!("<text>{}</text>", esc(&names.join(", ")));
    x += &format!(r#"<text placement="attribution">{}</text>"#, esc(account));
    if let Some(p) = account_picture(account) {
        x += &format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, esc(&p));
    }
    x += "</binding></visual>";
    x += &crate::sounds::toast_audio(sound);
    x += "</toast>";
    show_toast(&x)
}

pub fn test_notification() {
    register();
    let s = Settings::load();
    let account = s.accounts.first().map(|a| a.email.clone()).unwrap_or_else(|| "you@gmail.com".into());
    let n = Note { account, thread: String::new(), msg: String::new(), from: "gmail-rs".into(), subject: "This is how new mail will look".into(), snippet: "Click a notification to open the message.".into() };
    let sound = s.sound_for(&n.account);
    if let Err(e) = toast_note(&n, &sound, &s.link_key) {
        eprintln!("toast failed: {e}");
    }
    if crate::sounds::needs_play(&sound) {
        crate::sounds::play(&sound);
    }
}

// ------------------------------------------------------------------ helper process

#[derive(Default)]
struct Shared {
    notes: Mutex<VecDeque<Vec<Note>>>,
    /// account -> unread in Inbox (for the tray tooltip)
    unread: Mutex<Vec<(String, u32)>>,
    reauth: Mutex<Vec<String>>,
}

struct Agent {
    hwnd: HWND,
    icon: HICON,
    shared: Arc<Shared>,
    wake: mpsc::Sender<()>,
    paused_until: Option<Instant>,
    reauth_shown: Vec<String>,
    taskbar_created: u32,
    tip: String,
}

thread_local! {
    static AGENT: RefCell<Option<Agent>> = const { RefCell::new(None) };
}

fn state_path() -> std::path::PathBuf {
    config::data_dir().join("notify_state.json")
}

fn load_state() -> HashMap<String, u64> {
    std::fs::read_to_string(state_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_state(m: &HashMap<String, u64>) {
    if let Ok(s) = serde_json::to_string(m) {
        config::write_atomic(&state_path(), s);
    }
}

fn wanted(labels: &[String], mode: NotifyMode) -> bool {
    let has = |l: &str| labels.iter().any(|x| x == l);
    if !has(INBOX) || !has(UNREAD) || has(SENT) || has(DRAFT) || has("CHAT") || has(SPAM) || has(TRASH) {
        return false;
    }
    match mode {
        NotifyMode::Off => false,
        NotifyMode::All => true,
        NotifyMode::Important => has(IMPORTANT),
        NotifyMode::Primary => !(has(CAT_PROMOTIONS) || has(CAT_SOCIAL) || has(CAT_UPDATES) || has(CAT_FORUMS)),
    }
}

/// Checks one account: where its history is now, and the new mail worth announcing.
fn check(api: &Api, email: &str, mode: NotifyMode, start: Option<u64>) -> Result<(u64, Vec<Note>), String> {
    let Some(start) = start else { return Ok((api.profile()?.1, vec![])) };
    let h = match api.history(start) {
        Ok(h) => h,
        Err(api::HistoryErr::Expired) => return Ok((api.profile()?.1, vec![])),
        Err(api::HistoryErr::Other(e)) => return Err(e),
    };
    let mut out = vec![];
    for (id, labels) in h.added.iter().take(25) {
        if !wanted(labels, mode) {
            continue;
        }
        let v = match api.message_meta(id) {
            Ok(v) => v,
            Err(e) if e.starts_with("404") => continue, // deleted already
            Err(e) => return Err(e),                    // tried again at the next look
        };
        // labels may have changed since (read on the phone already)
        let now_labels: Vec<String> = v.get("labelIds").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        if !wanted(&now_labels, mode) {
            continue;
        }
        let meta = crate::mime::meta(&v);
        let subject = v.pointer("/payload/headers").and_then(|h| h.as_array()).and_then(|a| a.iter().find(|h| h.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case("Subject")))).and_then(|h| h.get("value")?.as_str()).map(crate::mime::decode_words).unwrap_or_default();
        out.push(Note {
            account: email.to_string(),
            thread: v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            msg: id.clone(),
            from: if meta.from_name.is_empty() { meta.from_email.clone() } else { meta.from_name.clone() },
            subject,
            snippet: crate::mime::unescape(v.get("snippet").and_then(|x| x.as_str()).unwrap_or("")),
        });
    }
    Ok((h.history_id.max(start), out))
}

/// How often to look for new mail: Gmail's history knows about it within half a second, so this is
/// nearly all of the delay. (Its live connection, IMAP IDLE, was measured 25 seconds late.)
const POLL: Duration = Duration::from_secs(5);
/// The same while nobody is at the PC.
const POLL_AWAY: Duration = Duration::from_secs(30);

/// Whether the keyboard and mouse haven't been touched for five minutes.
fn away() -> bool {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { GetLastInputInfo(&mut l) != 0 && GetTickCount().wrapping_sub(l.dwTime) > 300_000 }
}

/// The thread looking after one account. Dropping it ends it.
struct Watch {
    refresh: String,
    look: mpsc::Sender<()>,
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.look.send(());
    }
}

type State = Arc<Mutex<HashMap<String, u64>>>;

/// Each account has its own thread, so a slow one never holds up the others.
fn watch(api: Api, email: String, refresh: String, shared: Arc<Shared>, state: State) -> Watch {
    let (look, looks) = mpsc::channel::<()>();
    let stop = Arc::new(AtomicBool::new(false));
    let gone = stop.clone();
    let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
        let mut counted: Option<Instant> = None;
        while !gone.load(Ordering::Relaxed) {
            let mode = Settings::load().notify_mode(&email);
            let start = state.lock().unwrap().get(&email).copied();
            match check(&api, &email, mode, start) {
                Ok((at, notes)) => {
                    if start != Some(at) {
                        counted = None;
                        let mut s = state.lock().unwrap();
                        if gone.load(Ordering::Relaxed) {
                            break; // signed out meanwhile
                        }
                        s.insert(email.clone(), at);
                        save_state(&s);
                    }
                    if !notes.is_empty() {
                        shared.notes.lock().unwrap().push_back(notes);
                        show_now();
                    }
                }
                Err(e) if e == auth::REAUTH => {
                    let mut r = shared.reauth.lock().unwrap();
                    if !r.contains(&email) {
                        r.push(email.clone());
                    }
                }
                Err(_) => {}
            }
            if counted.is_none_or(|t| t.elapsed().as_secs() >= 120) {
                if let Ok(n) = api.unread_count(INBOX) {
                    let mut u = shared.unread.lock().unwrap();
                    match u.iter_mut().find(|(e, _)| *e == email) {
                        Some(x) => x.1 = n,
                        None => u.push((email.clone(), n)),
                    }
                }
                counted = Some(Instant::now());
            }
            let slept = Instant::now();
            loop {
                match looks.recv_timeout(POLL) {
                    // still away: look less often, but at once when they are back
                    Err(mpsc::RecvTimeoutError::Timeout) if slept.elapsed() < POLL_AWAY && away() => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    _ => break,
                }
            }
            while looks.try_recv().is_ok() {}
        }
    });
    Watch { refresh, look, stop }
}

/// Shows waiting notifications without waiting for the timer.
fn show_now() {
    let h = find_agent();
    if !h.is_null() {
        unsafe { PostMessageW(h, WM_TIMER, 1, 0) };
    }
}

/// Starts and stops the watching as accounts come, go and change.
fn worker(client: config::ClientCreds, shared: Arc<Shared>, wake: mpsc::Receiver<()>) {
    let state: State = Arc::new(Mutex::new(load_state()));
    let mut watches: HashMap<String, Watch> = HashMap::new();
    loop {
        let s = Settings::load();
        let mut on: HashMap<String, String> = HashMap::new();
        for a in &s.accounts {
            if s.notify_mode(&a.email) != NotifyMode::Off {
                if let Some(refresh) = auth::stored_refresh_token(&a.email) {
                    on.insert(a.email.clone(), refresh);
                }
            }
        }
        // signed out, turned off, or signed in anew (which replaces the token)
        watches.retain(|email, w| on.get(email) == Some(&w.refresh));
        state.lock().unwrap().retain(|k, _| on.contains_key(k));
        shared.unread.lock().unwrap().retain(|(k, _)| on.contains_key(k));
        for (email, refresh) in on {
            if !watches.contains_key(&email) {
                let api = Api::new(client.clone(), refresh.clone());
                watches.insert(email.clone(), watch(api, email, refresh, shared.clone(), state.clone()));
            }
        }
        match wake.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => watches.values().for_each(|w| drop(w.look.send(()))),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(crate) fn open_app() {
    if crate::sys::focus_existing() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
}

unsafe fn tray_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.hIcon = icon;
    nid
}

unsafe fn add_tray(hwnd: HWND, icon: HICON, tip: &str) {
    unsafe {
        let mut nid = tray_data(hwnd, icon);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_TRAY;
        copy_wide(&mut nid.szTip, tip);
        Shell_NotifyIconW(NIM_ADD, &nid);
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

unsafe fn set_tip(hwnd: HWND, icon: HICON, tip: &str) {
    unsafe {
        let mut nid = tray_data(hwnd, icon);
        nid.uFlags = NIF_TIP | NIF_SHOWTIP;
        copy_wide(&mut nid.szTip, tip);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

unsafe fn show_balloon(hwnd: HWND, icon: HICON, title: &str, body: &str, sound: bool) {
    unsafe {
        let mut nid = tray_data(hwnd, icon);
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
        nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | if sound { 0 } else { NIIF_NOSOUND };
        nid.hBalloonIcon = icon;
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn make_icon() -> HICON {
    let size = 32usize;
    let rgba = crate::icon::smooth(size);
    let mut bgra = rgba.clone();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let and_mask = vec![0u8; size * size / 8];
    unsafe { CreateIcon(GetModuleHandleW(std::ptr::null()), size as i32, size as i32, 1, 32, and_mask.as_ptr(), bgra.as_ptr()) }
}

fn tick(a: &mut Agent) {
    let s = Settings::load();
    if !s.notifications || s.accounts.is_empty() {
        unsafe { PostMessageW(a.hwnd, WM_CLOSE, 0, 0) };
        return;
    }
    let paused = a.paused_until.is_some_and(|t| Instant::now() < t);
    // tray tooltip: unread per account
    let mut unread = a.shared.unread.lock().unwrap().clone();
    unread.sort_by_key(|(e, _)| s.accounts.iter().position(|x| x.email == *e));
    let mut tip = "gmail-rs".to_string();
    for (e, n) in &unread {
        tip += &format!("\n{e}: {n} unread");
    }
    if paused {
        tip += "\nNotifications paused";
    }
    if tip != a.tip {
        unsafe { set_tip(a.hwnd, a.icon, &tip) };
        a.tip = tip;
    }
    let reauth: Vec<String> = a.shared.reauth.lock().unwrap().clone();
    for e in reauth {
        if !a.reauth_shown.contains(&e) {
            a.reauth_shown.push(e.clone());
            let n = Note { account: e.clone(), thread: String::new(), msg: String::new(), from: "gmail-rs".into(), subject: format!("Sign in again to get notifications for {e}"), snippet: "Open gmail-rs and choose Sign in.".into() };
            let _ = toast_note(&n, crate::sounds::NONE, &s.link_key);
        }
    }
    // one batch per tick, so several at once don't replace each other
    let batch = a.shared.notes.lock().unwrap().pop_front();
    if let Some(notes) = batch {
        if paused {
            return;
        }
        let account = notes[0].account.clone();
        let sound = s.sound_for(&account);
        let ok = if notes.len() > 3 {
            toast_summary(&account, &notes, &sound, &s.link_key).is_ok()
        } else {
            let mut ok = true;
            for (i, n) in notes.iter().enumerate() {
                // one sound per batch, not one per message
                ok &= toast_note(n, if i == 0 { &sound } else { crate::sounds::NONE }, &s.link_key).is_ok();
            }
            ok
        };
        let own = crate::sounds::needs_play(&sound);
        if !ok {
            let n = &notes[0];
            let win = !own && sound != crate::sounds::NONE;
            unsafe { show_balloon(a.hwnd, a.icon, &n.from, &n.subject, win) };
        }
        if own && !crate::sounds::quiet() {
            crate::sounds::play(&sound);
        }
    }
}

fn show_menu(hwnd: HWND, paused: bool) {
    unsafe {
        let menu = CreatePopupMenu();
        let items: [(usize, &str); 4] = [(CMD_OPEN, "Open Gmail"), (CMD_SYNC, "Check for mail now"), (CMD_PAUSE, if paused { "Resume notifications" } else { "Pause for 1 hour" }), (CMD_OFF, "Turn off notifications")];
        for (id, text) in items {
            let t = wide(text);
            AppendMenuW(menu, MF_STRING, id, t.as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let q = wide("Quit until next sign-in");
        AppendMenuW(menu, MF_STRING, CMD_QUIT, q.as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut menu: Option<bool> = None;
    let handled = AGENT.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return None };
        let a = guard.as_mut()?;
        match msg {
            WM_TIMER => tick(a),
            WM_TRAY => match (lp & 0xffff) as u32 {
                WM_LBUTTONUP | NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => open_app(),
                WM_CONTEXTMENU | WM_RBUTTONUP => menu = Some(a.paused_until.is_some_and(|t| Instant::now() < t)),
                _ => {}
            },
            WM_COMMAND => match wp & 0xffff {
                CMD_OPEN => open_app(),
                CMD_PAUSE => {
                    let paused = a.paused_until.is_some_and(|t| Instant::now() < t);
                    a.paused_until = if paused { None } else { Some(Instant::now() + Duration::from_secs(3600)) };
                }
                CMD_SYNC => {
                    a.reauth_shown.clear();
                    a.shared.reauth.lock().unwrap().clear();
                    let _ = a.wake.send(());
                }
                CMD_OFF => {
                    let mut s = Settings::load();
                    s.notifications = false;
                    s.save();
                    set_autostart(false);
                    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                }
                CMD_QUIT => unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                },
                _ => {}
            },
            m if m == a.taskbar_created && m != 0 => unsafe { add_tray(hwnd, a.icon, &a.tip) },
            _ => return None,
        }
        Some(0)
    });
    if let Some(paused) = menu {
        show_menu(hwnd, paused);
    }
    if let Some(r) = handled {
        return r;
    }
    unsafe {
        match msg {
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

pub fn run_agent() {
    if agent_running() {
        return;
    }
    let s = Settings::load();
    if !s.notifications || s.accounts.is_empty() {
        return;
    }
    let Some(client) = config::load_client() else { return };
    register();
    let shared = Arc::new(Shared::default());
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    {
        let shared = shared.clone();
        std::thread::spawn(move || worker(client, shared, wake_rx));
    }
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS);
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let title = wide("Gmail notifications");
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        if hwnd.is_null() {
            return;
        }
        let icon = make_icon();
        add_tray(hwnd, icon, "gmail-rs");
        let tc = wide("TaskbarCreated");
        AGENT.with(|cell| {
            *cell.borrow_mut() = Some(Agent { hwnd, icon, shared, wake: wake_tx, paused_until: None, reauth_shown: vec![], taskbar_created: RegisterWindowMessageW(tc.as_ptr()), tip: "Gmail".into() })
        });
        SetTimer(hwnd, 1, 2_000, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let nid = tray_data(hwnd, icon);
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// `gmailrs:` links from notifications. Returns true when the process is done (no window).
pub fn handle_link(link: &str) -> bool {
    let rest = &link[link.find(':').map_or(0, |p| p + 1)..];
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let action = action.trim_matches('/').to_ascii_lowercase();
    let mut params: HashMap<String, String> = HashMap::new();
    for kv in query.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            params.insert(k.to_string(), pct_decode(v.trim_end_matches('/')));
        }
    }
    let s = Settings::load();
    let key_ok = params.get("k").is_some_and(|k| !s.link_key.is_empty() && *k == s.link_key);
    let account = params.get("a").cloned().unwrap_or_default();
    let thread = params.get("t").cloned().unwrap_or_default();
    match action.as_str() {
        "archive" | "read" if key_ok => {
            let (Some(client), Some(refresh)) = (config::load_client(), auth::stored_refresh_token(&account)) else { return true };
            let api = Api::new(client, refresh);
            let remove: &[&str] = if action == "archive" { &[INBOX, UNREAD] } else { &[UNREAD] };
            let _ = api.modify_threads(&[thread], &[], remove);
            true
        }
        "copy" if key_ok => {
            if let Some(code) = params.get("c").filter(|c| !c.is_empty() && c.len() <= 12) {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(code.clone());
                }
            }
            true
        }
        "open" => {
            if key_ok {
                let v = serde_json::json!({ "account": account, "thread": thread });
                let _ = std::fs::write(config::data_dir().join("open.json"), v.to_string());
            }
            // an open window picks the request up; otherwise start one
            crate::sys::focus_existing()
        }
        _ => crate::sys::focus_existing(),
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How long after a mail lands in the inbox the watcher has read it. Puts mails (already read, so
/// nothing is announced) into the inbox of `GM_SEND_TEST` and bins them again.
#[test]
#[ignore]
fn watch_speed() {
    let Ok(email) = std::env::var("GM_SEND_TEST") else { return };
    let refresh = auth::stored_refresh_token(&email).unwrap();
    let api = Api::new(config::load_client().unwrap(), refresh.clone());
    let state: State = Arc::new(Mutex::new(load_state()));
    let w = watch(api.clone(), email.clone(), refresh, Arc::new(Shared::default()), state.clone());
    std::thread::sleep(Duration::from_secs(3));
    for i in 0..4 {
        let at = || state.lock().unwrap().get(&email).copied();
        let before = at();
        let raw = format!("From: gmail-rs <{email}>\r\nTo: {email}\r\nSubject: gmail-rs speed test {i}\r\n\r\nA test, deleted again.");
        let t = Instant::now();
        let thread = api.put_in_inbox(raw.as_bytes()).unwrap();
        while at() == before && t.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let took = t.elapsed();
        api.trash_threads(&[thread], false).unwrap();
        eprintln!("seen after {took:?} (away: {})", away());
        assert!(took < Duration::from_secs(35));
        std::thread::sleep(Duration::from_millis(5500 + i * 1300)); // the binning is seen too
    }
    drop(w);
}
