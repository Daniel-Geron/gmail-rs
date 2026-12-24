//! Paths, OAuth client credentials and user settings.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("gmail-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(data_dir);
    let dir = base.join("gmail-rs").join("cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Writes a file so readers never see it half-written (the background helper reads these files
/// while the app saves them): write a temp file, then rename it over the old one.
pub fn write_atomic(path: &std::path::Path, data: impl AsRef<[u8]>) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[derive(Clone)]
pub struct ClientCreds {
    pub id: String,
    pub secret: String,
}

fn client_from_dir(dir: &std::path::Path) -> Option<ClientCreds> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("client_secret") && name.ends_with(".json") {
            if let Some(c) = std::fs::read_to_string(entry.path()).ok().and_then(|s| parse_client(&s)) {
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
            return Some(ClientCreds { id, secret });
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
    /// Inbox tabs (Primary / Promotions / Social / Updates), per account.
    pub no_tabs: HashMap<String, bool>,
    pub signature: HashMap<String, String>,
    /// Seconds a sent message waits so it can be taken back.
    pub undo_send: u32,
    pub sidebar_collapsed: bool,
    /// Split the window: list on the left, the open conversation on the right.
    pub reading_pane: bool,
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
            no_tabs: HashMap::new(),
            signature: HashMap::new(),
            undo_send: 5,
            sidebar_collapsed: false,
            reading_pane: false,
            page_size: 50,
            after_action: AfterAction::List,
            link_key: String::new(),
            hover_actions: true,
            show_snippets: true,
            inbox_chip: false,
            importance_markers: false,
            spellcheck: true,
            recent_searches: vec![],
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        let mut s: Settings = std::fs::read_to_string(Self::path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if s.link_key.is_empty() {
            let mut b = [0u8; 12];
            let _ = getrandom::fill(&mut b);
            s.link_key = b.iter().map(|x| format!("{x:02x}")).collect();
            s.save();
        }
        s
    }

    pub fn save(&self) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            write_atomic(&Self::path(), t);
        }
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
