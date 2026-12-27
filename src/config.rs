//! Paths, OAuth client credentials and user settings.

use crate::disk::Found;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Tests have settings, copies and caches of their own: the real ones are never touched. The few
/// that are run by hand on a real account ask for `follow_env`.
#[cfg(test)]
mod testing {
    use std::path::PathBuf;
    use std::sync::LazyLock;
    use std::sync::atomic::{AtomicBool, Ordering};
    static REAL: AtomicBool = AtomicBool::new(false);
    static HOME: LazyLock<PathBuf> = LazyLock::new(|| super::test_folder("home"));

    pub fn dir(which: &str) -> Option<PathBuf> {
        (!REAL.load(Ordering::SeqCst)).then(|| HOME.join(which))
    }

    pub fn follow_env() {
        REAL.store(true, Ordering::SeqCst);
    }
}
#[cfg(test)]
pub use testing::follow_env;

/// A folder that belongs to this run of the tests. (A process number alone comes up again, and
/// then what the last one left is still there.)
pub fn test_folder(what: &str) -> PathBuf {
    static RUN: std::sync::LazyLock<u64> = std::sync::LazyLock::new(crate::mime::random);
    std::env::temp_dir().join(format!("gmail-rs-test-{what}-{}-{:x}", std::process::id(), *RUN))
}

fn base(var: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(d) = testing::dir(var) {
        return Some(d);
    }
    std::env::var_os(var).map(PathBuf::from)
}

pub fn data_dir() -> PathBuf {
    let base = base("APPDATA").unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("gmail-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn cache_dir() -> PathBuf {
    let base = base("LOCALAPPDATA").unwrap_or_else(data_dir);
    let dir = base.join("gmail-rs").join("cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Writes a file so readers never see it half-written: a temp file first, then it's renamed over
/// the old one. (For what can be fetched again. What can't: see disk.rs.)
pub fn write_atomic(path: &Path, data: impl AsRef<[u8]>) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[derive(Clone, Default)]
pub struct ClientCreds {
    pub id: String,
    pub secret: String,
    /// tests have a server of their own for all of Google's
    pub host: Option<String>,
}

fn client_from_dir(dir: &Path) -> Option<ClientCreds> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("client_secret") && name.ends_with(".json") {
            if let Some(c) = crate::disk::read(&entry.path()).ok().flatten().and_then(|b| parse_client(&String::from_utf8_lossy(&b))) {
                return Some(c);
            }
        }
    }
    None
}

/// Looks for OAuth client credentials, in order:
/// 1. `GMAIL_CLIENT_ID` / `GMAIL_CLIENT_SECRET` environment variables
/// 2. any `client_secret*.json` (as downloaded from Google Cloud Console) in `%APPDATA%\gmail-rs`
/// 3. the one calendar-rs (gcal-rs) uses, so one Google Cloud project serves both apps
pub fn load_client() -> Option<ClientCreds> {
    if let (Ok(id), Ok(secret)) = (std::env::var("GMAIL_CLIENT_ID"), std::env::var("GMAIL_CLIENT_SECRET")) {
        if !id.is_empty() {
            return Some(ClientCreds { id, secret, host: None });
        }
    }
    if let Some(c) = client_from_dir(&data_dir()) {
        return Some(c);
    }
    let gcal = data_dir().parent()?.join("gcal-rs");
    client_from_dir(&gcal)
}

pub fn parse_client(s: &str) -> Option<ClientCreds> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let o = v.get("installed").or_else(|| v.get("web")).unwrap_or(&v);
    Some(ClientCreds {
        id: o.get("client_id")?.as_str()?.to_string(),
        secret: o.get("client_secret").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        host: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum Density {
    #[default]
    Default,
    Comfortable,
    Compact,
}

/// Which new mail pops a Windows notification, per account (like Gmail's own setting).
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum NotifyMode {
    /// Everything that lands in the inbox.
    All,
    /// The inbox minus Promotions, Social, Updates and Forums.
    #[default]
    Primary,
    /// Only mail Gmail marks important.
    Important,
    Off,
}

impl NotifyMode {
    pub fn label(self) -> &'static str {
        match self {
            NotifyMode::All => "All new mail",
            NotifyMode::Primary => "Primary inbox only",
            NotifyMode::Important => "Important mail only",
            NotifyMode::Off => "Off",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
pub struct AccountInfo {
    pub email: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub picture: String,
    /// The name others see on its mail, where Gmail has another one than the account's own
    /// ("Send mail as").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sent_name: String,
}

impl AccountInfo {
    /// Who its mail is from.
    pub fn sender(&self) -> crate::model::Address {
        crate::model::Address { name: if self.sent_name.is_empty() { &self.name } else { &self.sent_name }.clone(), email: self.email.clone() }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePref,
    /// Color theme (see `theme::THEMES`), used in both light and dark mode.
    pub colors: String,
    /// Makes everything bigger or smaller (1.0 = 100%). Ctrl+plus / Ctrl+minus / Ctrl+0 too.
    pub zoom: f32,
    pub density: Density,
    pub accounts: Vec<AccountInfo>,
    pub active: String,
    /// The background helper: tray icon + notifications for every account, even with the
    /// window closed. Starts with Windows.
    pub notifications: bool,
    pub notify: HashMap<String, NotifyMode>,
    pub notify_sound: bool,
    /// The notification sound (see `sounds`), and per-account ones that replace it.
    pub sound: String,
    pub account_sound: HashMap<String, String>,
    /// Show pictures in mail without asking (Gmail's default).
    pub images: bool,
    /// Whose pictures from the web are shown anyway.
    pub images_from: Vec<String>,
    /// Inbox tabs (Primary / Promotions / Social / Updates), per account.
    pub no_tabs: HashMap<String, bool>,
    pub signature: HashMap<String, String>,
    /// Seconds a sent message waits so it can be taken back.
    pub undo_send: u32,
    pub sidebar_collapsed: bool,
    /// Labels whose sublabels aren't listed at the left ("address/label").
    pub folded: Vec<String>,
    /// Split the window: list on the left, the open conversation on the right.
    pub reading_pane: bool,
    /// How much of the page the list takes then.
    pub split: f32,
    pub page_size: u32,
    /// After archiving or deleting an open conversation: go to the next older one, the newer
    /// one, or back to the list.
    pub after_action: AfterAction,
    /// Unguessable part of `gmailrs:` links, so a web page can't make the app archive or
    /// delete mail by opening one.
    pub link_key: String,
    pub hover_actions: bool,
    pub show_snippets: bool,
    /// The grey "Inbox" chip on rows in All Mail, labels and search (off, like the user's Gmail).
    pub inbox_chip: bool,
    /// Gmail's yellow importance tags before the senders (off by default).
    pub importance_markers: bool,
    /// Red lines under misspelled words while writing (Windows' spell checker).
    pub spellcheck: bool,
    /// Searches made lately, newest first, for the list under the search box.
    pub recent_searches: Vec<String>,
    /// Emoji used lately, newest first.
    pub emoji: Vec<String>,
    /// When a message was scheduled for last ("Last scheduled time"), in unix seconds.
    pub last_scheduled: i64,
    /// A "Send & archive" button next to Send in replies.
    pub send_archive: bool,
    /// The formatting bar of messages being written is open.
    pub format_bar: bool,
    /// New messages open in full screen.
    pub compose_full: bool,
    /// Ask where to save each download. Off: they all go to `download_dir`.
    pub ask_download: bool,
    /// The folder for downloads that aren't asked about (empty: Windows' Downloads folder).
    pub download_dir: String,
    /// Where the last download went: the "Save as" window starts there.
    pub last_download_dir: String,
    /// The app starts with the inbox one was in last, and a click on its name goes there. Off:
    /// All Mail.
    pub start_in_last: bool,
    /// ... which is this one: All inboxes, or an account's Inbox or All Mail.
    pub last_inbox: crate::mail::Folder,
    /// Made-up accounts (`--demo`): these settings must never replace the real ones.
    #[serde(skip)]
    pub demo: bool,
    /// The file is there, but couldn't be read: these mustn't replace it.
    #[serde(skip)]
    pub unread: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum AfterAction {
    #[default]
    List,
    Older,
    Newer,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemePref::System,
            colors: "default".into(),
            zoom: 1.0,
            density: Density::Default,
            accounts: vec![],
            active: String::new(),
            notifications: true,
            notify: HashMap::new(),
            notify_sound: true,
            sound: crate::sounds::DEFAULT.into(),
            account_sound: HashMap::new(),
            images: true,
            images_from: vec![],
            no_tabs: HashMap::new(),
            signature: HashMap::new(),
            undo_send: 5,
            sidebar_collapsed: false,
            folded: vec![],
            reading_pane: false,
            split: 0.42,
            page_size: 50,
            after_action: AfterAction::List,
            link_key: String::new(),
            hover_actions: true,
            show_snippets: true,
            inbox_chip: false,
            importance_markers: false,
            spellcheck: true,
            recent_searches: vec![],
            emoji: vec![],
            last_scheduled: 0,
            send_archive: false,
            format_bar: true,
            compose_full: false,
            ask_download: true,
            download_dir: String::new(),
            last_download_dir: String::new(),
            start_in_last: true,
            last_inbox: crate::mail::HOME,
            demo: false,
            unread: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        static LAST: Mutex<Option<Settings>> = Mutex::new(None);
        Self::load_from(&Self::path(), &LAST)
    }

    /// Something may be wrong with the file for a moment. The helper mustn't believe then that
    /// nobody is signed in, and stop: it goes on with what it saw there `last`.
    fn load_from(path: &Path, last: &Mutex<Option<Settings>>) -> Settings {
        let last = || last.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = match crate::disk::load::<Settings>(path) {
            Found::There(s) => s,
            Found::Nothing => Settings::default(),
            Found::Unreadable => return last().clone().unwrap_or_else(|| Settings { unread: true, ..Default::default() }),
        };
        if s.link_key.is_empty() {
            let mut b = [0u8; 12];
            let _ = getrandom::fill(&mut b);
            s.link_key = b.iter().map(|x| format!("{x:02x}")).collect();
            s.save_to(path);
        }
        *last() = Some(s.clone());
        s
    }

    pub fn save(&self) {
        self.save_to(&Self::path());
    }

    fn save_to(&self, path: &Path) {
        if self.demo || self.unread {
            return;
        }
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = crate::disk::keep(path, t.as_bytes());
        }
    }

    /// How many conversations a page has.
    pub fn rows(&self) -> usize {
        self.page_size.clamp(10, 100) as usize
    }

    /// When they were last saved, by the window or the helper.
    pub fn stamp() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }

    /// The sound for new mail in this account ("none" when sounds are off).
    pub fn sound_for(&self, email: &str) -> String {
        if !self.notify_sound {
            return crate::sounds::NONE.into();
        }
        match self.account_sound.get(email) {
            Some(s) if !s.is_empty() => s.clone(),
            _ if self.sound.is_empty() => crate::sounds::DEFAULT.into(),
            _ => self.sound.clone(),
        }
    }

    pub fn notify_mode(&self, email: &str) -> NotifyMode {
        self.notify.get(email).copied().unwrap_or_default()
    }

    pub fn tabs(&self, email: &str) -> bool {
        // off unless turned on in Settings: one inbox, no Primary/Promotions/Social tabs
        !self.no_tabs.get(email).copied().unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_somebody_else_has_open() {
        let d = test_folder("settings");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        let (window, helper) = (Mutex::new(None), || Mutex::new(None));
        // the very first start
        let first = Settings::load_from(&p, &window);
        assert!(!first.link_key.is_empty() && !first.unread && p.exists());
        let mut s = first.clone();
        s.accounts.push(AccountInfo { email: "me@x.com".into(), ..Default::default() });
        s.notifications = false;
        s.save_to(&p);
        let what = |s: &Settings| (s.accounts.len(), s.notifications, s.unread, s.link_key == first.link_key);
        assert_eq!(what(&Settings::load_from(&p, &window)), (1, false, false, true));
        let bytes = std::fs::read(&p).unwrap();
        // in use for a moment
        let t = crate::disk::tests::scanner(&p, 300);
        assert_eq!(what(&Settings::load_from(&p, &helper())), (1, false, false, true));
        t.join().unwrap();
        // for longer: who knew them goes on with that ...
        let t = crate::disk::tests::scanner(&p, 5500);
        assert_eq!(what(&Settings::load_from(&p, &window)), (1, false, false, true));
        // ... and who didn't knows that, and never writes over them
        let s = Settings::load_from(&p, &helper());
        assert_eq!((s.accounts.len(), s.unread), (0, true));
        t.join().unwrap();
        s.save_to(&p);
        assert_eq!(std::fs::read(&p).unwrap(), bytes);
        // half of it (the PC went off, or the disk was full): there's a copy
        std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
        assert_eq!(what(&Settings::load_from(&p, &helper())), (1, false, false, true));
        std::fs::write(&p, "").unwrap();
        assert_eq!(what(&Settings::load_from(&p, &helper())), (1, false, false, true));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
