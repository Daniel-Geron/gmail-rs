//! Background notifications: `gmail-rs.exe --background`.
//!
//! A tiny headless process (no window, no egui) with a tray icon. Every few seconds it asks
//! Gmail what changed in each signed-in account (one cheap `history` request per account) and
//! pops a Windows notification for new mail, with Archive and Mark as read buttons. It starts
//! with Windows, so mail is announced even when the Gmail window is closed. It also looks after
//! what has to happen without the window: snoozed and scheduled mail (local.rs), and messages
//! that couldn't be sent before it was closed (outbox.rs).

use crate::api::{self, Api};
use crate::auth;
use crate::config::{self, NotifyMode, Settings};
use crate::model::*;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    if crate::sys::headless() || agent_running() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--background").spawn();
    }
}

pub fn stop_agent() {
    let h = find_agent();
    if !h.is_null() && !crate::sys::headless() {
        unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
    }
}

/// Which accounts have something the helper looks after, also with notifications off.
fn chores(s: &Settings) -> Vec<String> {
    let rules = crate::local::load();
    let mail = crate::outbox::waiting(&crate::keep::Store::new(false));
    s.accounts.iter().map(|a| a.email.clone()).filter(|e| rules.needs_watch(e) || mail.contains(e)).collect()
}

/// Whether the helper has nothing to announce and nothing to look after. (It also runs with
/// notifications off while something is snoozed, scheduled, muted or blocked, or waits to be
/// sent.)
fn idle(s: &Settings) -> bool {
    // what can't be read right now may say otherwise
    !s.unread && (s.accounts.is_empty() || !s.notifications && crate::local::known() && chores(s).is_empty())
}

/// Something the helper looks after came or went: starts, wakes or ends it.
pub fn adjust(s: &Settings) {
    if !chores(s).is_empty() {
        set_autostart(true);
        start_agent();
        poke_agent();
    } else if s.notifications {
        poke_agent();
    } else {
        set_autostart(false);
        stop_agent();
    }
}

/// Ask a running helper to check now (after signing in or changing settings).
pub fn poke_agent() {
    let h = find_agent();
    if !h.is_null() && !crate::sys::headless() {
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
    if crate::sys::headless() {
        return;
    }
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
    if crate::sys::headless() {
        return;
    }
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
    #[cfg(test)]
    {
        crate::sys::LAUNCHED.lock().unwrap().push(format!("notification: {title}: {text}"));
        return;
    }
    #[cfg(not(test))]
    tell_windows(title, text);
}

#[cfg_attr(test, allow(dead_code))]
fn tell_windows(title: &str, text: &str) {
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

/// A quiet notice (scheduled mail sent or not); a click opens the conversation.
fn toast_info(account: &str, thread: &str, title: &str, text: &str, key: &str) -> windows::core::Result<()> {
    let mut x = format!(r#"<toast activationType="protocol" launch="{}">"#, esc(&link("open", account, thread, key)));
    x += r#"<visual><binding template="ToastGeneric">"#;
    x += &format!("<text>{}</text><text>{}</text>", esc(title), esc(text));
    x += &format!(r#"<text placement="attribution">{}</text>"#, esc(account));
    x += r#"</binding></visual><audio silent="true"/></toast>"#;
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
    #[cfg(test)]
    crate::sys::LAUNCHED.lock().unwrap().push("test notification".into());
    if crate::sys::headless() {
        return;
    }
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
    /// (account, conversation, title, text): scheduled mail went out or couldn't
    infos: Mutex<Vec<(String, String, String, String)>>,
    /// how many accounts have mail going out this moment
    busy: AtomicUsize,
}

impl Shared {
    fn say(&self, email: &str, thread: String, title: &str, text: String) {
        self.infos.lock().unwrap().push((email.to_string(), thread, title.to_string(), text));
        show_now();
    }
}

struct Agent {
    hwnd: HWND,
    icon: HICON,
    large_icon: HICON,
    shared: Arc<Shared>,
    wake: mpsc::Sender<()>,
    paused_until: Option<Instant>,
    /// accounts whose sign-in has ended, as told in the last notice, and when that was
    out_told: Vec<String>,
    told_at: Option<Instant>,
    /// one more ended then
    out_since: Option<Instant>,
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
    match crate::disk::load(&state_path()) {
        crate::disk::Found::There(m) => m,
        _ => HashMap::new(),
    }
}

fn save_state(m: &HashMap<String, u64>) {
    if let Ok(s) = serde_json::to_vec(m) {
        let _ = crate::disk::write(&state_path(), &s);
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
fn check(api: &Api, email: &str, mode: NotifyMode, start: Option<u64>, rules: &crate::local::Local) -> Result<(u64, Vec<Note>), String> {
    let Some(start) = start else { return Ok((api.profile()?.1, vec![])) };
    let h = match api.history(start) {
        Ok(h) => h,
        Err(api::HistoryErr::Expired) => return Ok((api.profile()?.1, vec![])),
        Err(api::HistoryErr::Other(e)) => return Err(e),
    };
    let mut out = vec![];
    // muted conversations and blocked senders (local.rs) need a look at every new message
    let ruled = rules.muted.iter().any(|m| m.0 == email) || rules.blocked.iter().any(|b| b.0 == email);
    for (id, labels) in h.added.iter().take(25) {
        let mine = labels.iter().any(|l| l == SENT || l == DRAFT);
        if !wanted(labels, mode) && !(ruled && !mine) {
            continue;
        }
        let v = match api.message_meta(id) {
            Ok(v) => v,
            Err(e) if e.starts_with("404") => continue, // deleted already
            Err(e) => return Err(e),                    // tried again at the next look
        };
        // labels may have changed since (read on the phone already)
        let now_labels: Vec<String> = v.get("labelIds").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        if !wanted(&now_labels, mode) && !ruled {
            continue;
        }
        let meta = crate::mime::meta(&v);
        let thread = v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if ruled && crate::local::apply_rule(api, rules, email, id, &thread, &meta.from_email, &now_labels) {
            continue; // muted or blocked: moved, and not announced
        }
        if !wanted(&now_labels, mode) {
            continue;
        }
        let subject = v.pointer("/payload/headers").and_then(|h| h.as_array()).and_then(|a| a.iter().find(|h| h.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case("Subject")))).and_then(|h| h.get("value")?.as_str()).map(crate::mime::decode_words).unwrap_or_default();
        out.push(Note {
            account: email.to_string(),
            thread,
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

impl Watch {
    /// Whether its thread still runs. (It has the other half of `stop` for as long as it does.)
    fn alive(&self) -> bool {
        Arc::strong_count(&self.stop) > 1
    }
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
        let mut online = false;
        let store = crate::keep::Store::new(false);
        while !gone.load(Ordering::Relaxed) {
            let s = Settings::load();
            // (all tests write to the same settings)
            let mode = if cfg!(test) { NotifyMode::Primary } else if s.notifications { s.notify_mode(&email) } else { NotifyMode::Off };
            let start = state.lock().unwrap().get(&email).copied();
            let rules = crate::local::load();
            let named = |subject: &str| if subject.is_empty() { "(no subject)".to_string() } else { subject.to_string() };
            shared.busy.fetch_add(1, Ordering::SeqCst);
            // snoozed mail coming back, scheduled mail going out
            for d in crate::local::run_due(&api, &email, &rules) {
                match d {
                    crate::local::Done::Back { thread, subject, from } if mode != NotifyMode::Off => {
                        shared.notes.lock().unwrap().push_back(vec![Note { account: email.clone(), thread, msg: String::new(), from, subject, snippet: "Snoozed conversation, back in your inbox".into() }]);
                    }
                    crate::local::Done::Back { .. } => {}
                    crate::local::Done::Sent { thread, subject, to } => {
                        let to: Vec<String> = crate::mime::parse_addresses(&to).iter().map(|a| a.display()).collect();
                        shared.say(&email, thread, "Scheduled message sent", format!("{} to {}", named(&subject), to.join(", ")));
                    }
                    crate::local::Done::Failed { subject, error } => {
                        shared.say(&email, String::new(), "Scheduled message not sent", format!("{}: {} It's in Drafts.", named(&subject), crate::sending::plain(&error)));
                    }
                }
                show_now();
            }
            // messages the window couldn't send before it was closed
            for l in crate::outbox::visit(&store, &email, &api, online) {
                match l {
                    crate::outbox::Left::Sent { thread, subject, to } => shared.say(&email, thread, "Message sent", format!("{} to {to}", named(&subject))),
                    crate::outbox::Left::Refused { subject, error } => shared.say(&email, String::new(), "Your message wasn't sent", format!("{}: {} It's open again when you start gmail-rs.", named(&subject), crate::sending::plain(&error))),
                }
            }
            shared.busy.fetch_sub(1, Ordering::SeqCst);
            let checked = check(&api, &email, mode, start, &rules);
            online = checked.is_ok();
            if online {
                shared.reauth.lock().unwrap().retain(|e| *e != email);
            }
            match checked {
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
    if !h.is_null() && !crate::sys::headless() {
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
        let chores = chores(&s);
        let wanted: Vec<&String> = s.accounts.iter().map(|a| &a.email).filter(|e| s.notifications && s.notify_mode(e) != NotifyMode::Off || chores.contains(e)).collect();
        for email in &wanted {
            if let Some(refresh) = auth::stored_refresh_token(email) {
                on.insert(email.to_string(), refresh);
            }
        }
        // signed out, turned off, or signed in anew (which replaces the token); one that crashed
        // starts again
        watches.retain(|email, w| on.get(email) == Some(&w.refresh) && w.alive());
        // (right after Windows starts it may not give out the sign-ins yet: the place where the
        // last look ended is kept, or what came since would never be announced)
        state.lock().unwrap().retain(|k, _| wanted.contains(&k));
        shared.unread.lock().unwrap().retain(|(k, _)| on.contains_key(k));
        for (email, refresh) in on {
            if !watches.contains_key(&email) {
                let api = Api::new(client.clone(), refresh.clone());
                watches.insert(email.clone(), watch(api, email, refresh, shared.clone(), state.clone()));
            }
        }
        match wake.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => watches.values().for_each(|w| {
                let _ = w.look.send(());
            }),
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

/// How big icons in the tray are. (This process isn't told the screen's scale, so it asks as one
/// that is.)
fn tray_size() -> usize {
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, GetDpiForSystem, GetSystemMetricsForDpi, SetThreadDpiAwarenessContext};
    unsafe {
        let was = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let n = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        SetThreadDpiAwarenessContext(was);
        n.clamp(16, 64) as usize
    }
}

fn make_icon(size: usize) -> HICON {
    let mut bgra = crate::icon::smooth(size);
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let and_mask = vec![0u8; size.div_ceil(16) * 2 * size]; // (its lines are whole words)
    unsafe { CreateIcon(GetModuleHandleW(std::ptr::null()), size as i32, size as i32, 1, 32, and_mask.as_ptr(), bgra.as_ptr()) }
}

/// The notice that accounts have to be signed in to again: title and text.
fn signed_out(who: &[String]) -> (String, String) {
    match who {
        [one] => (format!("Signed out: {one}"), "Click here to open gmail-rs and sign in again. Until then there's no new mail from this account.".into()),
        _ => (format!("{} accounts are signed out", who.len()), format!("Click here to open gmail-rs and sign in again. Until then there's no new mail from {}.", who.join(", "))),
    }
}

fn tick(a: &mut Agent) {
    let s = Settings::load();
    for (account, thread, title, text) in std::mem::take(&mut *a.shared.infos.lock().unwrap()) {
        let _ = toast_info(&account, &thread, &title, &text, &s.link_key);
    }
    // it's not needed any more
    if a.shared.busy.load(Ordering::SeqCst) == 0 && idle(&s) {
        set_autostart(false);
        unsafe { PostMessageW(a.hwnd, WM_CLOSE, 0, 0) };
        return;
    }
    let paused = a.paused_until.is_some_and(|t| Instant::now() < t);
    // tray tooltip: unread per account
    let mut unread = a.shared.unread.lock().unwrap().clone();
    unread.sort_by_key(|(e, _)| s.accounts.iter().position(|x| x.email == *e));
    let mut tip = "gmail-rs".to_string();
    let out: Vec<String> = a.shared.reauth.lock().unwrap().clone();
    for (e, n) in unread.iter().filter(|u| !out.contains(&u.0)) {
        tip += &format!("\n{e}: {n} unread");
    }
    if !out.is_empty() {
        tip += &format!("\n{}", signed_out(&out).0);
    }
    if paused {
        tip += "\nNotifications paused";
    }
    if tip != a.tip {
        unsafe { set_tip(a.hwnd, a.icon, &tip) };
        a.tip = tip;
    }
    a.out_told.retain(|e| out.contains(e));
    if out.iter().all(|e| a.out_told.contains(e)) {
        a.out_since = None;
    } else if a.out_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20) && a.told_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
        // (they tend to end one after the other: one notice for all of them)
        let (title, text) = signed_out(&out);
        let _ = toast_info(&out[0], "", &title, &text, &s.link_key);
        (a.out_told, a.told_at, a.out_since) = (out, Some(Instant::now()), None);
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
            unsafe { show_balloon(a.hwnd, a.large_icon, &n.from, &n.subject, win) };
        }
        if own && !crate::sounds::quiet() {
            crate::sounds::play(&sound);
        }
    }
}

fn show_menu(hwnd: HWND, paused: bool) {
    let on = Settings::load().notifications;
    unsafe {
        let menu = CreatePopupMenu();
        let items: [(usize, &str); 4] = [(CMD_OPEN, "Open Gmail"), (CMD_SYNC, "Check for mail now"), (CMD_PAUSE, if paused { "Resume notifications" } else { "Pause for 1 hour" }), (CMD_OFF, if on { "Turn off notifications" } else { "Turn on notifications" })];
        for (id, text) in items.into_iter().filter(|i| on || i.0 != CMD_PAUSE) {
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
                    a.shared.reauth.lock().unwrap().clear();
                    let _ = a.wake.send(());
                }
                CMD_OFF => {
                    let mut s = Settings::load();
                    s.notifications = !s.notifications;
                    s.save();
                    if s.notifications {
                        set_autostart(true);
                    }
                    let _ = a.wake.send(());
                    // (without anything else to do it ends here)
                    tick(a);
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
    if idle(&Settings::load()) {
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
        let (icon, large_icon) = (make_icon(tray_size()), make_icon(32));
        add_tray(hwnd, icon, "gmail-rs");
        let tc = wide("TaskbarCreated");
        AGENT.with(|cell| {
            *cell.borrow_mut() = Some(Agent { hwnd, icon, large_icon, shared, wake: wake_tx, paused_until: None, out_told: vec![], told_at: None, out_since: None, taskbar_created: RegisterWindowMessageW(tc.as_ptr()), tip: "Gmail".into() })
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
            // (a connection that's gone for a moment isn't the end of it)
            let start = Instant::now();
            while let Err(e) = api.modify_threads(std::slice::from_ref(&thread), &[], remove) {
                if !api::is_temporary(&e) || start.elapsed() > Duration::from_secs(60) {
                    tell(if action == "archive" { "The conversation couldn't be archived" } else { "The conversation couldn't be marked as read" }, &crate::sending::plain(&e));
                    break;
                }
                std::thread::sleep(Duration::from_secs(3));
            }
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
                let _ = crate::disk::write(&config::data_dir().join("open.json"), v.to_string().as_bytes());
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

/// What the helper does for an account all day, against the stand-in for Gmail.
#[test]
fn looks_after_an_account() {
    use crate::fake::{Fake, Trouble};
    use crate::local::{Scheduled, Snooze, update};
    let g = Fake::start();
    let me = "dana.helper@gmail.com".to_string();
    let (later, talk) = {
        let mut s = g.now();
        s.me = me.clone();
        let a = s.mail_from("Ron <ron@x.com>", "Later", "x", None, &[], 60);
        let b = s.mail_from("Noa <noa@x.com>", "Long talk", "x", None, &["INBOX"], 50);
        (a.thread, b.thread)
    };
    let shared = Arc::new(Shared::default());
    let state: State = Default::default();
    let w = std::cell::RefCell::new(watch(g.api(), me.clone(), "refresh".into(), shared.clone(), state.clone()));
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(40);
        while !f() {
            assert!(Instant::now() < end, "{what}: {:?}, {:?}", shared.infos.lock().unwrap(), g.now().log.iter().rev().take(5).collect::<Vec<_>>());
            let _ = w.borrow().look.send(());
            std::thread::sleep(Duration::from_millis(60));
        }
    };
    // the next notification, and that nothing else comes with it
    let news = |what: &str| -> String {
        until(what, &|| !shared.notes.lock().unwrap().is_empty());
        let all: Vec<Note> = shared.notes.lock().unwrap().drain(..).flatten().collect();
        assert!(all.iter().all(|n| n.account == me));
        all.iter().map(|n| format!("{}: {} ({})", n.from, n.subject, n.snippet)).collect::<Vec<_>>().join(", ")
    };
    let told = |what: &str| -> (String, String) {
        until(what, &|| !shared.infos.lock().unwrap().is_empty());
        let (account, _, title, text) = shared.infos.lock().unwrap().remove(0);
        assert_eq!(account, me);
        (title, text)
    };
    let come = |from: &str, subject: &str, thread: Option<&str>, labels: &[&str]| drop(g.now().mail_from(from, subject, "At eight?", thread, labels, 0));
    // what's there already isn't news
    until("where it begins", &|| state.lock().unwrap().contains_key(&me));
    until("the number for the tray", &|| shared.unread.lock().unwrap().contains(&(me.clone(), 0)));
    assert!(shared.notes.lock().unwrap().is_empty());
    // new mail; the other tabs' isn't announced unless one wants it
    come("Shop <shop@x.com>", "Sale", None, &["INBOX", "UNREAD", "CATEGORY_PROMOTIONS"]);
    come("Ron Cohen <ron@x.com>", "Dinner", None, &["INBOX", "UNREAD"]);
    assert_eq!(news("new mail"), "Ron Cohen: Dinner (At eight?)");
    // muted and blocked: out of the way, without a word
    update(|l| {
        l.muted.push((me.clone(), talk.clone()));
        l.blocked.push((me.clone(), "pest@x.com".into()));
    });
    // (the look that's going on may not know that yet)
    let looks = g.asked("history");
    until("another look", &|| g.asked("history") > looks + 1);
    come("Noa <noa@x.com>", "Re: Long talk", Some(&talk), &["INBOX", "UNREAD"]);
    come("Pest <pest@x.com>", "Buy this", None, &["INBOX", "UNREAD"]);
    until("muted and blocked", &|| {
        let s = g.now();
        s.mail.iter().any(|m| m.read().subject == "Re: Long talk" && !m.has(INBOX)) && s.mail.iter().any(|m| m.read().subject == "Buy this" && m.has(SPAM) && !m.has(INBOX))
    });
    // snoozed mail comes back when it's time, and mail that was scheduled goes out
    let draft = {
        let mut s = g.now();
        s.draft(&format!("From: {me}\r\nTo: Noa <noa@x.com>\r\nSubject: Report\r\n\r\nHere it is."), "");
        s.drafts.keys().next().unwrap().clone()
    };
    update(|l| {
        l.snoozed.push(Snooze { acct: me.clone(), thread: later.clone(), until: 1000, subject: "Later".into(), from: "Ron".into() });
        l.scheduled.push(Scheduled { acct: me.clone(), draft, at: 1000, subject: "Report".into(), to: "Noa <noa@x.com>".into(), ..Default::default() });
    });
    assert_eq!(told("scheduled mail"), ("Scheduled message sent".to_string(), "Report to Noa".to_string()));
    assert_eq!(news("snoozed mail"), "Ron: Later (Snoozed conversation, back in your inbox)");
    let mailbox = || {
        let s = g.now();
        (s.labels_of(&later), s.sent().len(), s.drafts.len())
    };
    assert_eq!(mailbox(), ("INBOX,UNREAD".to_string(), 1, 0));
    let l = crate::local::load();
    assert!(!l.snoozed.iter().any(|s| s.acct == me) && !l.scheduled.iter().any(|s| s.acct == me));
    // what the window left behind when it was closed: sent as soon as there's a connection
    let store = crate::keep::Store::new(false);
    let left = |subject: &str| {
        let mut c = crate::compose::Compose::new(1, &config::AccountInfo { email: me.clone(), name: "Dana".into(), ..Default::default() }, "");
        c.to = vec![crate::model::Address { name: "Noa".into(), email: "noa@x.com".into() }].into();
        (c.subject, c.body) = (subject.into(), "see you".into());
        c.out = Some(crate::outbox::Out::now(5));
        store.save(&c);
        store.flush();
        c.key
    };
    g.now().offline = true;
    let key = left("Plan");
    until("a try without a connection", &|| store.peek(&key).is_some_and(|c| c.out.is_some_and(|o| crate::api::is_network(&o.error))));
    g.now().offline = false;
    assert_eq!(told("what the window left"), ("Message sent".to_string(), "Plan to Noa".to_string()));
    assert_eq!((mailbox().1, mailbox().2, store.peek(&key).is_none()), (2, 0, true));
    // Gmail doesn't want it: it says why, and doesn't try again
    g.trouble("drafts/send", &[Trouble::Status(400, "Invalid To header")]);
    let key = left("Plan B");
    let (title, text) = told("what's wrong with it");
    assert_eq!(title, "Your message wasn't sent");
    assert_eq!(text, "Plan B: Gmail doesn't accept an address in the \"To\" field. Please check the addresses, then send it again. It's open again when you start gmail-rs.");
    assert!(store.peek(&key).is_some_and(|c| c.out.is_none() && c.body == "see you"));
    // the sign-in ends, and comes back
    g.now().signed_out = true;
    until("signed out", &|| shared.reauth.lock().unwrap().contains(&me));
    come("Ron <ron@x.com>", "Are you there?", None, &["INBOX", "UNREAD"]);
    std::thread::sleep(Duration::from_millis(300));
    assert!(shared.notes.lock().unwrap().is_empty());
    // (that's another token: see `worker`)
    g.now().signed_out = false;
    w.replace(watch(g.api(), me.clone(), "another".into(), shared.clone(), state.clone()));
    assert_eq!(news("what came meanwhile"), "Ron: Are you there? (At eight?)");
    assert!(shared.reauth.lock().unwrap().is_empty());
    // an account that isn't watched any more
    assert!(w.borrow().alive());
    drop(w);
    std::thread::sleep(Duration::from_millis(500));
    let asked = g.now().log.len();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(g.now().log.len(), asked);
    store.remove(&key);
    store.flush();
    assert!(shared.infos.lock().unwrap().is_empty() && shared.notes.lock().unwrap().is_empty());
    // one that crashed is noticed (and started again)
    let ((look, _looks), stop) = (mpsc::channel(), Arc::new(AtomicBool::new(false)));
    let has = stop.clone();
    let crashed = Watch { refresh: String::new(), look, stop };
    assert!(crashed.alive());
    let end = std::thread::spawn(move || {
        let _has = has;
        panic!("(made for the test)")
    });
    assert!(end.join().is_err() && !crashed.alive());
    // the notice for signed-out accounts
    let who = ["dana@x.com".to_string(), "work@x.com".to_string()];
    assert_eq!(signed_out(&who[..1]).0, "Signed out: dana@x.com");
    assert_eq!(signed_out(&who), ("2 accounts are signed out".to_string(), "Click here to open gmail-rs and sign in again. Until then there's no new mail from dana@x.com, work@x.com.".to_string()));
}

/// How long after a mail lands in the inbox the watcher has read it. Puts mails (already read, so
/// nothing is announced) into the inbox of `GM_SEND_TEST` and bins them again.
#[test]
#[ignore]
fn watch_speed() {
    let Ok(email) = std::env::var("GM_SEND_TEST") else { return };
    config::follow_env();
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
