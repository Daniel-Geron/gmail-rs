//! The window: state, background answers, user actions, keyboard shortcuts. The drawing is in
//! top.rs (search bar, accounts), nav.rs (left column), list.rs, reader.rs, write.rs (messages
//! being written) and settings.rs; sending is in sending.rs.

use crate::api::{self, Api};
use crate::auth;
use crate::compose::{Compose, Kind};
use crate::config::{self, AccountInfo, ClientCreds, Settings, ThemePref};
use crate::images::Images;
use crate::mail::{self, Account, Ev, Folder, Hub, List, Purpose};
use crate::model::*;
use crate::theme::{self, Pal};
use crate::widgets::thousands;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The sign a key stands for, of those that are shortcuts. With the Hebrew layout they are at
/// other places (its `/` types a dot, its [ and ] are the other way round): there the key
/// counts, like it does for the letters.
fn sign(e: &egui::Event, hebrew: bool) -> Option<char> {
    use egui::{Event, Key};
    match e {
        Event::Text(s) => s.chars().next().filter(|c| "#!?[]*;:_/,.`~".contains(*c) && !(hebrew && "[];,.`".contains(*c))),
        Event::Key { physical_key: Some(k), pressed: true, modifiers, .. } if hebrew && !modifiers.any() => match k {
            Key::Slash => Some('/'),
            Key::Comma => Some(','),
            Key::Period => Some('.'),
            Key::Backtick => Some('`'),
            Key::OpenBracket => Some('['),
            Key::CloseBracket => Some(']'),
            Key::Semicolon => Some(';'),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Mail,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Act {
    Open(String),
    CloseThread,
    Go(Folder),
    Switch(usize),
    /// ... only to show something that's there, not for good (see [`App::visit`])
    Visit(usize),
    /// a click on the app's name: back to where the app starts
    Home,
    /// label changes: ids, add, remove, toast text, take the rows out of the current list
    Modify { ids: Vec<String>, add: Vec<String>, remove: Vec<String>, toast: Option<String>, drop: bool, undo: bool },
    Trash(Vec<String>),
    Untrash(Vec<String>),
    DeleteForever(Vec<String>),
    /// conversations' star on or off
    Star(Vec<String>, bool),
    Page(i32),
    Refresh,
    Reply(String, Kind),
    /// answer the open conversation's last message in a window of its own
    ReplyWindow(Kind),
    /// open a conversation and answer its last message
    OpenReply(String, Kind),
    /// a new message with these conversations' messages as files
    ForwardAsFile(Vec<String>),
    /// the drafts in these conversations, and nothing else of them
    DiscardDrafts(Vec<String>),
    /// the scheduled messages in these conversations go back to Drafts
    CancelSends(Vec<String>),
    /// take out of the inbox
    Archive(Vec<String>),
    /// send the message being written with this id (it was checked already)
    SendNow(u64),
    EditDraft(String),
    SignIn,
    SignOut(usize),
    /// ... although there's something from it that isn't sent yet
    SignOutNow(usize),
    Search(String),
    Link(String),
    /// save an attachment, or open a copy of it in its own app
    Download { msg: String, att: usize, open: bool },
    /// every attachment of a message into one folder
    DownloadAll(String),
    ShowOriginal(String),
    /// the open conversation's messages that aren't shown because they're in the trash (or, in
    /// the trash, because they aren't): show them
    ShowHidden,
    /// ... or delete them for good
    DeleteHidden(String),
    Neighbor(i32),
    Undo(u64),
    NewLabel(String, Vec<String>),
    SelectAllMatching,
    /// what was asked about, because it's for more conversations than the ones on screen
    Sure(Box<Act>),
    EmptyFolder(String),
    MarkAllRead,
    Settings,
    /// Settings, where the labels are
    ManageLabels,
    ComposeNew,
    /// ... in full screen
    ComposeFull,
    AllowImages(String),
    /// pictures from the web in this sender's mail: always, or not any more
    ImagesFrom(String, bool),
    Toast(String),
    /// a label of the shown account: new name (sublabels follow), color (background, text),
    /// list visibility (labelShow / labelShowIfUnread / labelHide)
    EditLabel(String, LabelEdit),
    DeleteLabel(String),
    /// out of the inbox until then (unix seconds), back by itself (see local.rs)
    Snooze { ids: Vec<String>, until: i64 },
    Unsnooze(Vec<String>),
    /// mute (true) or unmute: new mail in the conversation skips the inbox
    Mute(Vec<String>, bool),
    /// block (true) or unblock a sender: their new mail goes to Spam
    Block { acct: String, email: String, on: bool },
    /// send the message being written with this id at this time (unix seconds)
    Schedule { compose: u64, at: i64 },
    /// the conversation's scheduled message goes back to Drafts
    CancelSchedule(String),
    /// an emoji reaction to a message of the open conversation
    React { msg: String, emoji: String },
    Print(String),
    /// save the whole message as an .eml file
    DownloadEml(String),
    CreateFilter(Box<crate::more::FilterForm>),
    DeleteFilter { acct: String, id: String },
    LoadFilters(String),
    LoadVacation(String),
    SaveVacation(Box<crate::more::Vacation>),
    /// "End now" on the line that says the vacation responder is on
    EndVacation(String),
    /// sign in to this account again (more permissions, or an expired sign-in)
    SignInAs(String),
    /// the name others see on this account's mail (empty: the account's own)
    SetSentName { acct: String, name: String },
    /// the message being written as a template: a new one, or in place of the one at `replace`
    SaveTemplate { compose: u64, name: String, replace: Option<usize> },
    DeleteTemplate(String),
    /// out of this view, then on to the newer (true) or older conversation ([ and ])
    RemoveAndGo(Vec<String>, bool),
    /// show an attachment in the viewer
    Preview { msg: String, att: usize },
    /// ... from its name in the list
    OpenClip { thread: String, msg: String, name: String },
    /// the messages that couldn't be sent yet
    Outbox,
    /// take back a message that's on its way (its key)
    Unsend(String),
    /// one message of the open conversation into the trash (or back)
    TrashMessage { msg: String, undo: bool },
    /// this message and those after it are unread again
    UnreadFrom(String),
    PrintMessage(String),
    /// what's in the attachment viewer
    PrintFile,
    /// Yes, No or Maybe to the invitation in a message
    Answer { msg: String, answer: crate::ics::Answer },
    /// an event that came by mail into the calendar
    AddEvent(String),
    /// look in the calendar again for the day of this invitation
    AskAgenda(String),
}

impl Act {
    /// "Report spam".
    pub fn spam(ids: Vec<String>) -> Act {
        let text = if ids.len() == 1 { "Conversation marked as spam.".to_string() } else { format!("{} conversations marked as spam.", thousands(ids.len() as u32)) };
        Act::Modify { ids, add: vec![SPAM.into()], remove: vec![INBOX.into()], toast: Some(text), drop: true, undo: true }
    }

    /// "Mark as read" and "Mark as unread".
    pub fn unread(ids: Vec<String>, on: bool) -> Act {
        Act::marked(ids, UNREAD, on, if on { "unread" } else { "read" })
    }

    /// "Mark as important" and "Mark as not important".
    pub fn important(ids: Vec<String>, on: bool) -> Act {
        Act::marked(ids, IMPORTANT, on, if on { "important" } else { "not important" })
    }

    fn marked(ids: Vec<String>, label: &str, on: bool, how: &str) -> Act {
        let text = if ids.len() == 1 { format!("Conversation marked as {how}.") } else { format!("{} conversations marked as {how}.", thousands(ids.len() as u32)) };
        let (l, none) = (vec![label.to_string()], vec![]);
        let (add, remove) = if on { (l, none) } else { (none, l) };
        Act::Modify { toast: (!ids.is_empty()).then_some(text), ids, add, remove, drop: false, undo: true }
    }

    /// The conversations it changes.
    fn conversations(&self) -> &[String] {
        match self {
            Act::Modify { ids, .. } | Act::Snooze { ids, .. } => ids,
            Act::Trash(ids) | Act::Untrash(ids) | Act::DeleteForever(ids) | Act::Star(ids, _) | Act::DiscardDrafts(ids) | Act::CancelSends(ids) | Act::Archive(ids) | Act::Unsnooze(ids) | Act::Mute(ids, _) | Act::NewLabel(_, ids) => ids,
            _ => &[],
        }
    }
}

#[derive(Clone)]
pub enum UndoKind {
    /// whole conversations got and lost these (`Messages` come after it for those that had or
    /// lacked them before, see `Account::exceptions`)
    Labels { acct: String, ids: Vec<String>, add: Vec<String>, remove: Vec<String> },
    /// the same with the trash; `inbox`: the ones that were in the inbox
    Untrash { acct: String, ids: Vec<String>, inbox: Vec<String> },
    /// rows that were taken out of a list
    Rows { acct: String, folder: Folder, rows: Vec<(usize, ThreadSummary)> },
    /// messages that were to be sent later
    Reschedule(Vec<crate::local::Scheduled>),
    /// a change to single messages (with their conversations)
    Messages { acct: String, ids: Vec<(String, String)>, add: Vec<String>, remove: Vec<String> },
    /// a change to conversations that were never loaded here: what it did to which messages
    Far { acct: String, swaps: api::Swaps },
    /// a message on its way (its key)
    Send(String),
    Discard(Box<Compose>),
    /// the same change in several accounts (from the combined inbox)
    Many(Vec<UndoKind>),
    /// snoozed or muted here: the entries to take out of local.json, then the label change
    Rules { snoozed: Vec<crate::local::Snooze>, muted: Vec<(String, String)>, then: Box<UndoKind> },
    /// one message of a conversation was moved to the trash: account, conversation, message, and
    /// whether it was in the inbox
    Message(String, String, String, bool),
    /// scheduled a moment ago: not any more, and the message opens again
    Scheduled { entry: crate::local::Scheduled, compose: Box<Compose> },
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub until: f64,
    pub undo: Option<UndoKind>,
    /// the number of the last change made before it (see [`App::change`]): its own are among them
    pub after: u64,
    /// open this conversation ("View message"): its account and itself. Without an id it's still
    /// to come
    pub view: Option<(String, String)>,
    /// files saved just now ("Open", "Show in folder")
    pub files: Vec<std::path::PathBuf>,
    /// one more button: its text, and what it does
    pub act: Option<(String, Act)>,
}

pub enum Popup {
    Labels { ids: Vec<String>, filter: String, checked: HashMap<String, bool>, mv: bool },
    /// "New label", put on these conversations, or "Edit label" (`id`). `under`: the label it's
    /// to be in, if `nest` is ticked
    Label { id: Option<String>, name: String, nest: bool, under: String, apply: Vec<String> },
    Confirm { title: &'static str, text: String, ok: String, act: Act },
    /// something that didn't work, and why
    Error { title: String, text: String },
    /// the messages that couldn't be sent yet
    Outbox,
    /// the link dialog of the message being written with this id
    Link { compose: u64, sel: (usize, usize), text: String, url: String, first: bool },
    Help,
    /// "Unsubscribe from …?": the sender's name, the account the mail came to, and its links
    Unsubscribe { who: String, acct: String, http: Option<String>, mailto: Option<String>, one_click: bool },
    /// "Snooze until…": Gmail's choices, or a day and time picked
    Snooze { ids: Vec<String>, pick: Option<crate::more::Pick> },
    /// "Schedule send" for the message being written with this id
    Schedule { compose: u64, pick: Option<crate::more::Pick> },
    /// "Create a filter": what to match, then (step 2) what to do
    Filter(Box<crate::more::FilterForm>),
    /// the name for a new template made from this message
    SaveTemplate { compose: u64, name: String },
    /// "Send mail as": the account's own name (`own`), or another one
    SentName { acct: String, own: bool, name: String },
}

impl Popup {
    /// ... with this name typed already, in the label `under` (if that isn't empty).
    pub fn new_label(name: &str, under: &str, apply: Vec<String>) -> Popup {
        Popup::Label { id: None, name: name.into(), nest: !under.is_empty(), under: under.into(), apply }
    }

    pub fn edit_label(l: &Label, all: &[Label]) -> Popup {
        let (over, name) = label_parent(all, &l.name);
        Popup::Label { id: Some(l.id.clone()), name, nest: over.is_some(), under: over.unwrap_or_default(), apply: vec![] }
    }

    pub fn labels(ids: Vec<String>, mv: bool) -> Popup {
        Popup::Labels { ids, filter: String::new(), checked: HashMap::new(), mv }
    }

    /// Which menu it is (see `App::tool_at`).
    pub fn kind(&self) -> u8 {
        match self {
            Popup::Snooze { .. } => 0,
            Popup::Labels { mv: false, .. } => 1,
            _ => 2,
        }
    }
}

pub struct App {
    pub ctx: egui::Context,
    pub s: Settings,
    pub pal: Pal,
    pub demo: bool,
    pub client: Option<ClientCreds>,
    pub hub: Hub,
    pub accts: Vec<Account>,
    pub cur: usize,
    pub folder: Folder,
    pub open: Option<String>,
    pub selected: HashSet<String>,
    pub all_matching: bool,
    /// ... they're being looked for
    pub selecting: bool,
    /// unread messages of the open conversation that weren't on screen yet: they came while it
    /// was open, or the list didn't know of them
    pub unseen: Vec<String>,
    pub cursor: Option<usize>,
    /// scroll the list so the cursor's row can be seen
    pub show_cursor: bool,
    /// where Shift+click selects from
    pub anchor: Option<usize>,
    /// where those two were in the last frame, and at which conversations (see
    /// [`App::hold_cursor`])
    held: [Option<(usize, String)>; 2],
    /// how far the open conversation should scroll (arrow and page keys)
    pub reader_scroll: f32,
    /// the open conversation's messages that were unread when it was opened, those it's settled
    /// for whether they're folded, and the last one
    pub was_unread: HashSet<String>,
    pub sorted: HashSet<String>,
    pub newest: Option<String>,
    /// 2: it was opened just now, 1: it hasn't been scrolled to where one goes on reading yet
    pub start: u8,
    /// how far the list (or the settings page) should scroll
    pub list_scroll: f32,
    /// the combined inbox: the page shown, and which account each row is from
    pub merged: List,
    pub merged_from: Vec<usize>,
    /// The account one is in: the combined inbox has its folders and labels at the left, and the
    /// app starts with it. Another one is on screen (`cur`) while a conversation from there is
    /// open, and in what's opened from it.
    pub home_cur: usize,
    /// answer this conversation's last message once it's loaded
    pub reply_when_open: Option<(String, Kind)>,
    pub search: String,
    pub focus_search: bool,
    pub images: Images,
    pub composes: Vec<Compose>,
    pub next_id: u64,
    pub toasts: Vec<Toast>,
    /// messages on their way, and those sent a moment ago
    pub sends: Vec<crate::sending::Sending>,
    pub apis: crate::sending::Apis,
    /// copies on disk of what's being written and sent
    pub store: crate::keep::Store,
    /// the window is closed, and what's still to do is being done
    pub leaving: bool,
    /// messages that were to be sent then and couldn't be, and why
    pub unsent: Vec<(u64, String)>,
    /// drafts discarded here (Gmail lists them for a moment longer)
    pub gone: Vec<crate::outbox::Slot>,
    /// the open conversation as it's shown (see `App::shown_thread`)
    pub shown: Option<(u64, Arc<Thread>)>,
    /// the conversation whose drafts were opened in it since it's on screen
    pub drafts_opened: Option<String>,
    /// the message being written that a question is about, and the box to go back to after it
    pub back_to: Option<(u64, u8)>,
    /// keys that came too early: they're for the next frame
    pub later: Vec<egui::Event>,
    /// what was copied from a message being written, with its looks
    pub clip: Option<crate::write::Clip>,
    pub paste_picture: bool,
    pub emoji_find: String,
    /// "Frequently used", as it was when the picker was opened (it doesn't move while it's open).
    pub emoji_often: Vec<String>,
    /// "Add reaction" in a message's menu: the picker at its smiley opens
    pub react_to: Option<String>,
    pub signing_in: Option<Arc<AtomicBool>>,
    pub sign_in_error: Option<String>,
    pub page: Page,
    pub account_menu: bool,
    /// label changes made here that Gmail's answers may not have in them yet (see sync.rs)
    pub recent: Vec<crate::sync::Recent>,
    /// how many changes were made in the mailboxes
    pub changes: u64,
    /// the ones that Gmail hasn't confirmed yet, and since when
    pub on_way: Vec<(u64, f64)>,
    /// conversations changed here since the list on screen was opened: they stay in it until it's
    /// opened anew
    pub kept: HashSet<String>,
    /// goes up when another list (or page of it) comes on screen: what's still being loaded for
    /// the last one isn't needed any more
    pub view: Arc<AtomicU64>,
    /// frame the account menu opened on (the opening click isn't a click elsewhere)
    pub account_menu_frame: u64,
    pub nav_more: bool,
    /// ... only while something is dragged
    pub more_for_drag: bool,
    pub nav_cats: bool,
    /// The folded left column is out while the mouse is on it.
    pub nav_out: bool,
    pub bodies: HashMap<String, crate::layout::Body>,
    pub expanded: HashSet<String>,
    pub show_all_msgs: bool,
    /// its deleted messages are shown too
    pub show_hidden: bool,
    pub allow_images: HashSet<String>,
    pub thread_error: Option<String>,
    pub acts: Vec<Act>,
    pub popup: Option<Popup>,
    /// where a popup that's a menu is shown
    pub popup_at: Option<egui::Pos2>,
    /// under the toolbar's buttons Snooze, Labels and Move to, and where they'd be
    pub tool_at: [Option<egui::Pos2>; 4],
    /// "," and "." were pressed: the keyboard goes to the toolbar, or its ⋮ menu opens
    pub to_tools: bool,
    /// whether a text box had the keyboard when the last frame ended (at Esc it's gone from there
    /// before anything here sees the key)
    typing: bool,
    pub to_more: bool,
    /// how often a mouse button went down, and which menu the last press closed
    pub presses: u32,
    pub shut: Option<(u32, u8)>,
    pub key_g: Option<f64>,
    pub hover_link: Option<String>,
    pub title: String,
    pub list_scroll_top: bool,
    pub first_frame: bool,
    pub settings_tab: u8,
    pub last_poll_others: f64,
    pub last_open_check: f64,
    /// the search box's list and options (see find.rs)
    pub find: crate::find::Find,
    /// conversations being dragged from the list onto a folder or label on the left
    pub dragging: Option<Vec<String>>,
    /// where one was before, for going back (see trail.rs)
    pub trail: crate::trail::Trail,
    /// a "Save as" or folder window is open (see save.rs)
    pub asking: Arc<AtomicBool>,
    /// the message `n` / `p` are at in the open conversation, and one to scroll to
    pub msg_focus: Option<usize>,
    pub scroll_to_msg: Option<String>,
    /// snoozed, scheduled, muted, blocked and templates (local.rs), and when its file changed
    pub local: crate::local::Local,
    pub local_stamp: Option<std::time::SystemTime>,
    /// when the settings were last saved, as far as this window knows
    pub s_stamp: Option<std::time::SystemTime>,
    /// (tests share one file of settings: only the one that's about this looks at it)
    pub heeds_tray: bool,
    pub local_checked: f64,
    /// the attachment viewer, and what it has loaded
    pub preview: Option<crate::viewer::Preview>,
    pub viewed: crate::viewer::Viewed,
    /// a file clicked on in the list, whose conversation is on its way: its message and name
    pub clip_wanted: Option<(String, String, String)>,
    /// Settings > Filters: each account's filters (None while they load)
    pub filters: HashMap<String, Option<Result<Vec<serde_json::Value>, String>>>,
    pub vacation: Option<crate::more::Vacation>,
    /// the row that Settings are to be scrolled to
    pub settings_to: &'static str,
    /// `*` was pressed: a, n, r, u, s or t selects next
    pub key_star: Option<f64>,
    /// messages with an event in them (None: it couldn't be read)
    pub invites: HashMap<String, Option<crate::invite::Invitation>>,
    /// accounts that didn't allow looking into their calendar
    pub no_calendar: HashSet<String>,
}

/// A change to single messages of a conversation.
#[derive(Clone, Copy, PartialEq)]
pub enum Change {
    Star,
    Unstar,
    Unread,
    Read,
    Trash,
    /// ... and into the inbox (true)
    Untrash(bool),
}

pub fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let demo = std::env::args().any(|a| a == "--demo") || std::env::var_os("GM_DEMO").is_some();
        crate::images::prune_cache();
        crate::sys::tidy_up();
        let mut s = Settings::load();
        // (that's not the same as having none: nobody would be signed in)
        for _ in 0..4 {
            if s.unread {
                s = Settings::load();
            }
        }
        if demo {
            s.demo = true;
            s.last_inbox = mail::HOME;
            s.accounts = crate::demo::accounts();
            s.active = s.accounts[0].email.clone();
            if let Ok(t) = std::env::var("GM_DEMO_THEME") {
                s.theme = if t == "dark" { ThemePref::Dark } else { ThemePref::Light };
            }
        }
        if demo {
            if let Ok(c) = std::env::var("GM_DEMO_COLORS") {
                s.colors = c;
            }
        }
        let client = config::load_client();
        let mut accts = vec![];
        for (i, info) in s.accounts.iter().enumerate() {
            let mut a = Account { info: info.clone(), ..Default::default() };
            if demo {
                a.labels = crate::demo::labels(i);
                a.unread = a.label_unread(INBOX);
            } else {
                if let (Some(c), Some(r)) = (&client, auth::stored_refresh_token(&info.email)) {
                    a.api = Some(Api::new(c.clone(), r));
                } else {
                    a.error = Some(auth::REAUTH.into());
                }
                mail::load_cache(&mut a, s.rows());
            }
            accts.push(a);
        }
        let mut app = App::with(ctx, s, client, accts, crate::keep::Store::new(demo));
        if cfg!(not(test)) && !app.demo && !app.accts.is_empty() {
            if app.s.notifications {
                crate::notify::set_autostart(true);
                crate::notify::start_agent();
            } else {
                crate::notify::adjust(&app.s);
            }
            crate::notify::register();
        }
        // test hooks
        if let Ok(f) = std::env::var("GM_TEST_FOLDER") {
            app.folder = match f.as_str() {
                "inbox" => Folder::Inbox,
                "starred" => Folder::Label(STARRED.into()),
                "sent" => Folder::Label(SENT.into()),
                "promotions" => Folder::Tab(CAT_PROMOTIONS.into()),
                "settings" => {
                    app.page = Page::Settings;
                    Folder::Inbox
                }
                other => Folder::Search(other.into()),
            };
        }
        if let Ok(id) = std::env::var("GM_TEST_OPEN") {
            app.acts.push(Act::Open(id));
        }
        if std::env::var_os("GM_TEST_COMPOSE").is_some() {
            app.acts.push(Act::ComposeNew);
        }
        if std::env::var_os("GM_TEST_ACCOUNTS").is_some() {
            app.account_menu = true;
        }
        app.check_open_request();
        app
    }

    /// The app with these settings and accounts.
    pub fn with(ctx: &egui::Context, s: Settings, client: Option<ClientCreds>, accts: Vec<Account>, store: crate::keep::Store) -> App {
        let demo = s.demo;
        theme::setup_fonts(ctx);
        theme::setup_style(ctx, &s.colors);
        ctx.set_zoom_factor(if s.zoom.is_finite() { s.zoom.clamp(0.5, 3.0) } else { 1.0 });
        ctx.set_theme(match s.theme {
            ThemePref::System => egui::ThemePreference::System,
            ThemePref::Light => egui::ThemePreference::Light,
            ThemePref::Dark => egui::ThemePreference::Dark,
        });
        let cur = accts.iter().position(|a| a.info.email == s.active).unwrap_or(0);
        let mut app = App {
            ctx: ctx.clone(),
            pal: theme::pal(false, "default"),
            demo,
            client,
            hub: Hub::new(ctx),
            accts,
            cur,
            folder: crate::mail::HOME,
            open: None,
            selected: HashSet::new(),
            all_matching: false,
            selecting: false,
            unseen: vec![],
            cursor: None,
            show_cursor: false,
            anchor: None,
            held: [None, None],
            reader_scroll: 0.0,
            was_unread: HashSet::new(),
            sorted: HashSet::new(),
            newest: None,
            start: 0,
            list_scroll: 0.0,
            merged: List::default(),
            merged_from: vec![],
            home_cur: cur,
            reply_when_open: None,
            search: String::new(),
            focus_search: false,
            images: Images::new(ctx),
            composes: vec![],
            next_id: 1,
            toasts: vec![],
            sends: vec![],
            apis: Default::default(),
            store,
            leaving: false,
            unsent: vec![],
            gone: vec![],
            shown: None,
            drafts_opened: None,
            back_to: None,
            later: vec![],
            clip: None,
            paste_picture: false,
            emoji_find: String::new(),
            emoji_often: vec![],
            react_to: None,
            signing_in: None,
            sign_in_error: None,
            page: Page::Mail,
            account_menu: false,
            recent: vec![],
            changes: 0,
            on_way: vec![],
            kept: HashSet::new(),
            view: Default::default(),
            account_menu_frame: 0,
            nav_more: false,
            more_for_drag: false,
            nav_cats: false,
            nav_out: false,
            bodies: HashMap::new(),
            expanded: HashSet::new(),
            show_all_msgs: false,
            show_hidden: false,
            allow_images: HashSet::new(),
            thread_error: None,
            acts: vec![],
            popup: s.unread.then(|| Popup::Error {
                title: "Your settings can't be read".into(),
                text: "The file settings.json is there, but another program doesn't let gmail-rs read it. Close gmail-rs, and start it again a little later: your accounts and settings will be back.".into(),
            }),
            popup_at: None,
            tool_at: [None; 4],
            to_tools: false,
            typing: false,
            to_more: false,
            presses: 0,
            shut: None,
            key_g: None,
            hover_link: None,
            title: String::new(),
            list_scroll_top: false,
            first_frame: true,
            settings_tab: 0,
            // (a few seconds after the start)
            last_poll_others: -57.0,
            last_open_check: 0.0,
            find: Default::default(),
            dragging: None,
            msg_focus: None,
            scroll_to_msg: None,
            asking: Default::default(),
            trail: Default::default(),
            local: if demo { Default::default() } else { crate::local::load() },
            local_stamp: if demo { None } else { crate::local::stamp() },
            s_stamp: Settings::stamp(),
            heeds_tray: !cfg!(test),
            local_checked: 0.0,
            preview: None,
            clip_wanted: None,
            viewed: Default::default(),
            filters: HashMap::new(),
            vacation: None,
            settings_to: "",
            key_star: None,
            invites: HashMap::new(),
            no_calendar: HashSet::new(),
            s,
        };
        app.folder = app.start_folder();
        app.share_apis();
        app.restore(None);
        app
    }

    pub fn acct(&self) -> Option<&Account> {
        self.accts.get(self.cur)
    }

    pub fn acct_mut(&mut self) -> Option<&mut Account> {
        self.accts.get_mut(self.cur)
    }

    pub fn me(&self) -> String {
        self.acct().map(|a| a.info.email.clone()).unwrap_or_default()
    }

    pub fn tabs_on(&self) -> bool {
        self.s.tabs(&self.me())
    }

    pub fn list(&self) -> Option<&List> {
        if self.folder.is_unified() {
            return Some(&self.merged);
        }
        self.acct()?.lists.get(&self.folder)
    }

    pub fn toast(&mut self, text: impl Into<String>, undo: Option<UndoKind>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let until = now(&self.ctx) + if undo.is_some() { 10.0 } else { 6.0 };
        // (one that can still take back a message on its way stays)
        self.toasts.retain(|t| matches!(t.undo, Some(UndoKind::Send(_))) && t.until > now(&self.ctx));
        self.toasts.push(Toast { id, text: text.into(), until, undo, after: self.changes, view: None, files: vec![], act: None });
        id
    }

    // ------------------------------------------------------------------ requests

    /// The account a conversation in the current view belongs to.
    pub fn owner(&self, id: &str) -> usize {
        if self.folder.is_unified() {
            if let Some(p) = self.merged.threads.iter().position(|t| t.id == id) {
                return self.merged_from[p];
            }
            if self.open.as_deref() == Some(id) {
                return self.cur;
            }
            // (one found while typing in the search box can be from any list)
            if let Some(i) = self.accts.iter().position(|a| a.lists.get(&self.folder).is_some_and(|l| l.threads.iter().any(|t| t.id == id))).or_else(|| self.accts.iter().position(|a| a.row(id).is_some())) {
                return i;
            }
        }
        self.cur
    }

    /// `ids` by account.
    pub fn by_owner(&self, ids: &[String]) -> Vec<(usize, Vec<String>)> {
        let mut v: Vec<(usize, Vec<String>)> = vec![];
        for id in ids {
            let o = self.owner(id);
            match v.iter_mut().find(|x| x.0 == o) {
                Some(x) => x.1.push(id.clone()),
                None => v.push((o, vec![id.clone()])),
            }
        }
        v
    }

    /// Whether what's shown is the trash. Its messages are only shown there, and no others are,
    /// unless a search looks everywhere (None).
    pub fn bin(&self) -> Option<bool> {
        match (&self.folder, self.folder.searched()) {
            (_, Some(q)) if q.contains("in:trash") || q.contains("in:anywhere") => None,
            (f, _) => Some(matches!(f, Folder::Label(l) if l == TRASH)),
        }
    }

    /// Does any of these conversations have the label?
    pub fn any_has(&self, ids: &[String], label: &str) -> bool {
        self.by_owner(ids).iter().any(|(i, ids)| {
            let Some(a) = self.accts.get(*i) else { return false };
            ids.iter().any(|id| match a.row(id) {
                Some(t) => self.bin().and_then(|b| t.partly(b)).as_ref().unwrap_or(t).has(label),
                None => a.threads.get(id).is_some_and(|t| t.labels().iter().any(|l| l == label)),
            })
        })
    }

    /// In the combined inbox, once nothing of another account is on screen any more, it's the one
    /// one's in again.
    fn back_home(&mut self) {
        let other = self.page == Page::Settings || self.open.is_some() || self.preview.is_some() || self.clip_wanted.is_some();
        if self.folder.is_unified() && !other && self.cur != self.home_cur && self.home_cur < self.accts.len() {
            self.cur = self.home_cur;
            self.ctx.request_repaint();
        }
    }

    /// Puts the accounts' lists together into the page of the combined inbox on screen, newest
    /// first, and asks for more where an account's loaded mail doesn't reach back far enough.
    fn merge(&mut self) {
        if !self.folder.is_unified() {
            return;
        }
        self.back_home();
        let size = self.s.rows();
        let mut rows: Vec<(i64, usize, &ThreadSummary)> = vec![];
        // mail older than this may still have newer mail missing between it from some account
        let mut reach = i64::MIN;
        let mut open_ends: Vec<(i64, usize, usize, bool)> = vec![];
        let (mut loading, mut loaded, mut failed) = (false, false, vec![]);
        for (i, a) in self.accts.iter().enumerate() {
            let Some(l) = a.lists.get(&self.folder) else { continue };
            loading |= l.loading;
            loaded |= l.loaded;
            if l.error.is_some() {
                failed.push(a.info.email.clone());
            }
            rows.extend(l.threads.iter().map(|t| (t.date(), i, t)));
            if l.next.is_some() && l.error.is_none() {
                let oldest = l.threads.iter().map(|t| t.date()).min().unwrap_or(i64::MAX);
                reach = reach.max(oldest);
                // (nothing follows those from last time: they're about to be loaded anew)
                open_ends.push((oldest, i, l.page, l.loading || l.past));
            }
        }
        rows.retain(|r| r.0 >= reach);
        rows.sort_by_key(|r| std::cmp::Reverse(r.0));
        let pages = rows.len().div_ceil(size).max(1);
        if open_ends.is_empty() {
            self.merged.page = self.merged.page.min(pages - 1);
        }
        let page = self.merged.page;
        let total = rows.len();
        let slice = &rows[(page * size).min(total)..((page + 1) * size).min(total)];
        let threads: Vec<ThreadSummary> = slice.iter().map(|r| r.2.clone()).collect();
        self.merged_from = slice.iter().map(|r| r.1).collect();
        let short = threads.len() < size;
        self.merged.threads = threads;
        self.merged.next = (total > (page + 1) * size || !open_ends.is_empty()).then(String::new);
        self.merged.est = if open_ends.is_empty() { total as u32 } else { 0 };
        self.merged.loading = loading;
        self.merged.loaded = loaded || !loading;
        self.merged.error = (!failed.is_empty()).then(|| format!("Couldn't load: {}", failed.join(", ")));
        if short {
            for (oldest, i, p, busy) in open_ends {
                if oldest == reach && !busy {
                    self.load_list_of(i, p + 1, true);
                    self.merged.loading = true;
                }
            }
        }
        let ids: HashSet<&String> = self.merged.threads.iter().map(|t| &t.id).collect();
        self.selected.retain(|id| ids.contains(id));
    }

    pub fn open_thread(&mut self, id: &str) {
        self.cur = self.owner(id);
        self.open = Some(id.to_string());
        self.thread_error = None;
        self.show_all_msgs = false;
        self.show_hidden = false;
        self.expanded.clear();
        self.expanded.extend(self.sends.iter().filter(|s| s.thread.as_deref() == Some(id)).map(|s| s.msg.id.clone()));
        self.drafts_opened = None;
        self.msg_focus = None;
        self.scroll_to_msg = None;
        self.unseen.clear();
        self.page = Page::Mail;
        self.ask_again(id);
        let cur = self.cur;
        let demo = self.demo;
        // (in a moment none of them is unread any more)
        self.was_unread = self.accts.get(cur).map(|a| {
            let row = a.row(id).into_iter().flat_map(|t| t.messages.iter()).filter(|m| m.unread()).map(|m| m.id.clone());
            row.chain(a.threads.get(id).into_iter().flat_map(|t| t.messages.iter()).filter(|m| m.has(UNREAD)).map(|m| m.id.clone())).collect()
        }).unwrap_or_default();
        self.sorted.clear();
        (self.newest, self.start) = (None, 2);
        if let Some(t) = self.accts.get(cur).and_then(|a| a.threads.get(id)).cloned() {
            self.unfold(cur, &t);
        }
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let email = a.info.email.clone();
        // mark read right away, like Gmail (before the conversation is there: then it's in it too)
        if a.row(id).is_some_and(|t| t.unread()) {
            self.modify(vec![id.to_string()], vec![], vec![UNREAD.into()], None, false, false);
        }
        let Some(a) = self.accts.get_mut(cur) else { return };
        if demo {
            // a mail scheduled in the demo is only in local.json
            let made = self.local.scheduled_in(&email, id).map(|s| Thread {
                id: id.to_string(),
                subject: s.subject.clone(),
                messages: vec![Message {
                    id: s.draft.clone(),
                    thread_id: id.to_string(),
                    labels: vec![DRAFT.into()],
                    from: a.info.sender(),
                    to: crate::mime::parse_addresses(&s.to),
                    subject: s.subject.clone(),
                    date: s.at * 1000,
                    snippet: s.snippet.clone(),
                    text: Some(s.snippet.clone()),
                    ..Default::default()
                }],
                ..Default::default()
            });
            // (one made here by sending something has no more than that)
            let sent = self.sends.iter().any(|s| s.thread.as_deref() == Some(id)).then(|| Thread { id: id.to_string(), ..Default::default() });
            let res = crate::demo::thread(cur, id).or(made).or(sent).ok_or_else(|| "Not found".to_string());
            self.hub.send_now(Ev::Thread { acct: email, id: id.to_string(), res });
            return;
        }
        self.fetch_thread(cur, id);
    }

    pub fn fetch_bytes(&mut self, msg: &str, att_id: &str, key: String, purpose: Purpose) {
        let Some(a) = self.acct() else { return };
        let email = a.info.email.clone();
        // a file of a message on its way is here (or still in the one it was forwarded from)
        let part = self.part_of(msg, att_id);
        let (msg, att_id) = match part.as_ref().map(|p| (&p.from, &p.data)) {
            Some((None, data)) => {
                self.hub.send_now(Ev::Bytes { acct: email, key, res: Ok(data.to_vec()), purpose });
                return;
            }
            Some((Some((m, a)), _)) => (m.as_str(), a.as_str()),
            None => (msg, att_id),
        };
        if self.demo {
            let name = a.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == msg).and_then(|m| m.attachments.iter().find(|x| x.id == att_id)).map(|x| x.filename.clone()).unwrap_or_default();
            let file = crate::demo::file(&name);
            let res = match (&purpose, file) {
                (_, Some(b)) => Ok(b),
                (Purpose::Inline, None) => Err("demo".to_string()),
                _ => Ok(b"demo file".to_vec()),
            };
            self.hub.send_now(Ev::Bytes { acct: email, key, res, purpose });
            return;
        }
        let Some(api) = a.api.clone() else { return };
        let (msg, att) = (msg.to_string(), att_id.to_string());
        let wanted = matches!(purpose, Purpose::Open(_));
        let get = move || {
            let res = api.attachment(&msg, &att);
            Ev::Bytes { acct: email, key, res, purpose }
        };
        // (a file that's to open in its app does that also when this window is closed meanwhile)
        if wanted { self.hub.must(get) } else { self.hub.run(get) }
    }

    // ------------------------------------------------------------------ answers

    pub(crate) fn idx_of(&self, email: &str) -> Option<usize> {
        self.accts.iter().position(|a| a.info.email == email)
    }

    fn handle(&mut self, ev: Ev) {
        self.answer(ev);
        self.merge();
    }

    pub(crate) fn answer(&mut self, ev: Ev) {
        match ev {
            Ev::Nothing => {}
            Ev::Contacts { acct, res } => self.contacts_came(&acct, res),
            Ev::Counts { acct, labels, all_mail } => self.counts_came(&acct, labels, all_mail),
            Ev::Attached { compose, part, res } => {
                let Some(c) = self.composes.iter_mut().find(|c| c.id == compose) else { return };
                match res {
                    Ok(b) => c.got_file(part, Arc::new(b)),
                    // (saving and sending look for it again)
                    Err(e) if api::is_temporary(&e) || crate::outbox::signed_out(&e) => {}
                    Err(e) => {
                        let name = c.files.iter().find(|f| f.id == part).map(|f| f.name.clone()).unwrap_or_default();
                        self.toast(format!("Couldn't get \"{name}\". {}", crate::sending::plain(&e)), None);
                    }
                }
            }
            Ev::Files { compose, inline, files } => self.files_read(compose, inline, files),
            Ev::Out { key, step } => self.out_step(&key, step),
            Ev::Draft { compose, print: _, files, res } => self.draft_saved(compose, files, res),
            Ev::Profile { acct, res, sent } => {
                let Some(i) = self.idx_of(&acct) else { return };
                if let Some(name) = sent {
                    self.sent_as(i, name);
                }
                let Ok(u) = res else { return };
                if !u.email.eq_ignore_ascii_case(&acct) {
                    return;
                }
                let info = &mut self.accts[i].info;
                let name = if u.name.is_empty() { info.name.clone() } else { u.name };
                if info.picture != u.picture || info.name != name {
                    info.picture = u.picture;
                    info.name = name;
                    let info = info.clone();
                    if let Some(x) = self.s.accounts.iter_mut().find(|x| x.email.eq_ignore_ascii_case(&acct)) {
                        *x = info;
                    }
                    self.s.save();
                }
            }
            Ev::Labels(acct, res) => {
                let Some(i) = self.idx_of(&acct) else { return };
                match res {
                    Ok((l, all_mail)) => {
                        let a = &mut self.accts[i];
                        (a.labels, a.all_mail) = (l, all_mail);
                        a.unread = a.label_unread(INBOX);
                        a.error = None;
                        self.note_drafts(i);
                        self.note_totals(i);
                        mail::save_cache(&self.accts[i], self.s.rows());
                    }
                    Err(e) => {
                        self.fell_behind(i, &e);
                        self.account_error(i, e);
                    }
                }
            }
            Ev::Tab { acct, tab, n, names } => {
                if let Some(i) = self.idx_of(&acct) {
                    self.accts[i].tabs.insert(tab, (n, names));
                }
            }
            Ev::List { acct, folder, page, seq, more, res } => self.list_came(acct, folder, page, seq, more, res),
            Ev::Thread { acct, id, res } => {
                let Some(i) = self.idx_of(&acct) else { return };
                match res {
                    Ok(mut t) => {
                        // a label change made a moment ago may not be in what came back yet
                        self.catch_up(i, &mut t);
                        let on_screen = i == self.cur && self.open.as_deref() == Some(id.as_str());
                        if on_screen {
                            self.thread_error = None;
                        }
                        // a conversation that is only a draft: on with writing it (unless it's
                        // scheduled or on its way: then it's shown)
                        let alone = t.messages.iter().all(|m| m.has(DRAFT)) && self.local.scheduled_in(&acct, &id).is_none() && !self.sends.iter().any(|s| s.thread.as_deref() == Some(id.as_str()));
                        if on_screen && alone {
                            self.open = None;
                            self.reply_when_open = None;
                            if let Some(m) = t.messages.last().cloned() {
                                self.edit_draft(i, &m);
                            }
                        } else if on_screen {
                            let known = |m: &Message| self.accts[i].threads.get(&id).is_some_and(|t| t.messages.iter().any(|x| x.id == m.id));
                            let new: Vec<String> = self.to_read(&t).iter().filter(|m| m.has(UNREAD) && !known(m) && !self.unseen.contains(&m.id)).map(|m| m.id.clone()).collect();
                            self.unseen.extend(new);
                            self.unfold(i, &t);
                            if self.drafts_opened.as_deref() != Some(id.as_str()) {
                                self.drafts_opened = Some(id.clone());
                                self.open_drafts(i, &t);
                            }
                        }
                        self.settle(&t);
                        self.accts[i].cache_thread(t);
                        if i == self.cur {
                            self.clip_came(&id, true);
                        }
                        if i == self.cur && self.reply_when_open.as_ref().is_some_and(|r| r.0 == id) {
                            let (_, kind) = self.reply_when_open.take().unwrap();
                            self.reply_to_last(kind);
                        }
                    }
                    Err(e) => {
                        if i == self.cur && self.open.as_deref() == Some(id.as_str()) {
                            self.thread_error = Some(e.clone());
                            self.fell_behind(i, &e);
                            // (offline: with what's known of it)
                            if let Some(t) = self.accts[i].threads.get(&id).cloned().filter(|_| self.drafts_opened.as_ref() != Some(&id)) {
                                self.drafts_opened = Some(id.clone());
                                self.open_drafts(i, &t);
                            }
                        }
                        if i == self.cur {
                            self.clip_came(&id, false);
                        }
                        self.account_error(i, e);
                    }
                }
            }
            Ev::History { acct, res, expired } => self.history_came(acct, res, expired),
            Ev::Unread { acct, res } => {
                let Some(i) = self.idx_of(&acct) else { return };
                match res {
                    Ok(n) => {
                        self.back_online(i);
                        self.accts[i].unread = n;
                        if let Some(l) = self.accts[i].labels.iter_mut().find(|l| l.id == INBOX) {
                            l.threads_unread = n;
                        }
                    }
                    Err(e) => self.account_error(i, e),
                }
            }
            Ev::Unsubscribed { who, url, ok } => {
                if ok {
                    self.toast(format!("Unsubscribed from {who}. It can take a few days for their mail to stop."), None);
                } else {
                    self.toast(format!("{who} didn't take the request. Their page is open in your browser to finish there."), None);
                    crate::sys::launch(url);
                }
            }
            Ev::Done { acct, what, change, res } => self.change_done(acct, what, change, res),
            Ev::Picked { save, res } => self.picked(save, res),
            Ev::Saved { files, failed, folder, wait } => self.saved(files, failed, folder, wait),
            Ev::Note(text) => {
                self.toast(text, None);
            }
            Ev::Bytes { acct: _, key, res, purpose } => match (res, purpose) {
                (Ok(b), Purpose::Inline) => self.images.provide(&key, b),
                (Err(e), Purpose::Inline) => self.images.failed(&key, !api::is_gone(&e)),
                (res, Purpose::Look) => self.looked(key, res),
                (Ok(b), Purpose::Open(name)) => {
                    match crate::save::to_open(&name, &b) {
                        Ok(path) => crate::sys::launch(&path),
                        Err(e) => drop(self.toast(format!("Couldn't open it: {e}"), None)),
                    }
                }
                (Err(e), _) => {
                    self.toast(format!("Couldn't get the file. {}", crate::sending::plain(&e)), None);
                }
            },
            // (another one may have begun since)
            Ev::SignedIn(Err(e)) if e == auth::CANCELLED => {}
            Ev::SignedIn(res) => {
                self.signing_in = None;
                match res {
                    Ok((u, g)) => self.add_account(u, g),
                    Err(e) => self.sign_in_failed(e),
                }
            }
            Ev::NewLabel { acct, res, apply_to } => match res {
                Ok(l) => {
                    let id = l.id.clone();
                    let name = l.name.clone();
                    if let Some(i) = self.idx_of(&acct) {
                        self.accts[i].labels.push(l);
                    }
                    if !apply_to.is_empty() {
                        self.acts.push(Act::Modify { ids: apply_to, add: vec![id], remove: vec![], toast: Some(format!("Labeled \"{name}\"")), drop: false, undo: true });
                    } else {
                        self.toast(format!("Label \"{name}\" created"), None);
                    }
                }
                Err(e) => {
                    self.toast(format!("Couldn't create the label. {}", crate::sending::plain(&e)), None);
                }
            },
            Ev::AllIds { acct, folder, res } => {
                // (somewhere else by now, or the selection was changed)
                let here = std::mem::take(&mut self.selecting) && acct == self.me() && folder == self.folder;
                match res {
                    Ok(ids) if here && self.page_selected() => {
                        self.selected.extend(ids);
                        self.all_matching = true;
                    }
                    Err(e) if here => {
                        self.toast(format!("Couldn't select them all: {}", crate::sending::plain(&e)), None);
                    }
                    _ => {}
                }
            }
            // (messages, and their conversations)
            Ev::AllUnread { ids, failed } => {
                let mut undos = vec![];
                let mut n = 0;
                for (acct, ids) in ids {
                    let Some(i) = self.idx_of(&acct).filter(|_| !ids.is_empty()) else { continue };
                    let undo = UndoKind::Messages { acct, ids, add: vec![], remove: vec![UNREAD.into()] };
                    n += self.change_messages(i, &undo, false, "mark everything as read");
                    undos.push(undo);
                }
                match (n, failed) {
                    (0, Some(e)) => self.toast(format!("Couldn't mark everything as read: {}", crate::sending::plain(&e)), None),
                    (0, None) => self.toast("Everything is read already.", None),
                    (n, failed) => {
                        let what = if n == 1 { "Conversation marked as read.".to_string() } else { format!("{} conversations marked as read.", crate::widgets::thousands(n as u32)) };
                        // (one of several accounts)
                        let but = failed.map(|e| format!(" Not everywhere: {}", crate::sending::plain(&e))).unwrap_or_default();
                        self.toast(format!("{what}{but}"), Some(UndoKind::Many(undos)))
                    }
                };
            }
            other => self.answer_more(other),
        }
    }

    pub(crate) fn account_error(&mut self, i: usize, e: String) {
        if e == auth::REAUTH || e == api::API_OFF || e.contains("invalid_grant") {
            self.accts[i].error = Some(e);
        } else if api::is_network(&e) {
            self.accts[i].error = Some("Offline. Trying again…".into());
        }
    }

    /// Gmail answered: what waited for a connection goes on.
    pub(crate) fn back_online(&mut self, i: usize) {
        let acct = self.accts[i].info.email.clone();
        let was = self.accts[i].error.take().is_some();
        if was {
            self.images.online();
        }
        if self.accts[i].again_at > 0.0 {
            // what couldn't be loaded: now
            self.accts[i].again_at = now(&self.ctx);
            self.ctx.request_repaint();
        }
        if was || self.sends.iter().any(|s| s.c.from.email == acct && matches!(&s.at, crate::sending::State::Waiting(e, _) if api::is_network(e))) {
            self.try_again(&acct);
        }
    }

    /// The messages of a conversation that are shown as such (reactions and drafts aren't).
    fn to_read<'a>(&self, t: &'a Thread) -> Vec<&'a Message> {
        let bin = self.bin();
        t.messages.iter().filter(|m| !m.has(DRAFT) && !crate::more::hidden_reaction(t, m) && !bin.is_some_and(|b| t.away(b)(m))).collect()
    }

    /// Unfolds the unread messages of the open conversation, and the newest one. That's settled
    /// once for each of them: what somebody folds stays folded.
    fn unfold(&mut self, i: usize, t: &Thread) {
        let shown = self.to_read(t);
        let last = shown.last().map(|m| m.id.clone()).filter(|_| !self.lacks_newest(i, t));
        for m in &shown {
            let unread = m.has(UNREAD) || self.was_unread.contains(&m.id);
            if self.sorted.insert(m.id.clone()) && unread || last.as_ref() == Some(&m.id) && self.newest != last {
                self.expanded.insert(m.id.clone());
            }
        }
        if last.is_some() {
            self.newest = last;
        }
        self.expanded.extend(t.messages.iter().filter(|m| m.has(DRAFT)).map(|m| m.id.clone()));
    }

    /// Whether the list knows of a newer message than there is in this copy of the conversation
    /// (it's on its way then).
    pub(crate) fn lacks_newest(&self, i: usize, t: &Thread) -> bool {
        let row = self.accts.get(i).and_then(|a| a.row(&t.id));
        let last = row.and_then(|r| r.messages.iter().rev().find(|m| !m.id.starts_with("out:") && !m.labels.iter().any(|l| l == DRAFT || l == TRASH || l == SPAM)));
        last.is_some_and(|l| t.messages.last().is_none_or(|m| m.date < l.date) && !t.messages.iter().any(|m| m.id == l.id))
    }

    fn reply_to_last(&mut self, kind: Kind) {
        if let Some(m) = self.last_to_answer() {
            self.acts.push(Act::Reply(m, kind));
        }
    }

    /// The message of the open conversation that's to be answered: the one n and p went to, else
    /// the last one.
    fn last_to_answer(&mut self) -> Option<String> {
        let at = self.msg_focus.and_then(|i| self.shown_messages().get(i).cloned());
        let t = self.shown_thread(&self.open.clone()?)?;
        let quick = |m: &Message| self.sends.iter().any(|s| s.msg.id == m.id && s.c.quick().is_some());
        let mut can = t.messages.iter().rev().filter(|m| !m.has(DRAFT) && m.reaction.is_none() && !quick(m));
        let last = can.clone().next();
        let m = can.find(|m| at.as_ref() == Some(&m.id)).or(last)?.id.clone();
        if at.as_ref() == Some(&m) {
            self.expanded.insert(m.clone());
        }
        Some(m)
    }

    /// The name others see on an account's mail from now on (empty: the account's own).
    pub(crate) fn sent_as(&mut self, i: usize, name: String) {
        let info = &mut self.accts[i].info;
        if info.sent_name == name {
            return;
        }
        info.sent_name = name;
        let info = info.clone();
        self.composes.iter_mut().filter(|c| c.from.email == info.email).for_each(|c| c.from = info.sender());
        if let Some(x) = self.s.accounts.iter_mut().find(|x| x.email.eq_ignore_ascii_case(&info.email)) {
            *x = info;
        }
        self.s.save();
    }

    fn add_account(&mut self, u: auth::UserInfo, g: auth::Grant) {
        let Some(client) = self.client.clone() else { return };
        if let Err(e) = auth::store_refresh_token(&u.email, &g.refresh) {
            return self.sign_in_failed(e);
        }
        let sent_name = self.idx_of(&u.email).map(|i| self.accts[i].info.sent_name.clone()).unwrap_or_default();
        let info = AccountInfo { email: u.email.clone(), name: u.name.clone(), picture: u.picture.clone(), sent_name };
        let api = Api::with_token(client, g.refresh.clone(), g.access.clone(), g.expires_in);
        self.signed_in(info, api);
        if self.s.notifications {
            crate::notify::set_autostart(true);
            crate::notify::start_agent();
            crate::notify::poke_agent();
        }
        crate::notify::register();
    }

    /// An account can be used: a new one, or one that was signed in to again.
    pub(crate) fn signed_in(&mut self, info: AccountInfo, api: Api) {
        let u = info.clone();
        let known = self.accts.iter().position(|a| a.info.email.eq_ignore_ascii_case(&u.email));
        let idx = match known {
            Some(i) => {
                self.accts[i].api = Some(api);
                self.accts[i].info = info.clone();
                self.accts[i].error = None;
                self.accts[i].lists.values_mut().for_each(|l| (l.loading, l.error) = (false, None));
                if let Some(x) = self.s.accounts.iter_mut().find(|x| x.email.eq_ignore_ascii_case(&u.email)) {
                    *x = info;
                }
                i
            }
            None => {
                self.accts.push(Account { info: info.clone(), api: Some(api), ..Default::default() });
                self.s.accounts.push(info);
                self.accts.len() - 1
            }
        };
        self.s.save();
        // (it may have been allowed to look into the calendar this time)
        self.no_calendar.remove(&u.email);
        self.invites.clear();
        // what waited for this account goes on
        self.share_apis();
        self.try_again(&u.email);
        self.restore(Some(&u.email));
        if known.is_none() {
            self.switch(idx);
        } else if idx == self.cur || self.folder.is_unified() {
            // (one goes on where one was)
            self.load_labels(idx);
            self.reload(idx);
            self.poll(idx);
        } else {
            self.poll_unread(idx);
        }
        // the sign-ins to several accounts tend to end together: on to the next one
        let out: Vec<String> = self.accts.iter().filter(|a| a.signed_out() && !self.demo).map(|a| a.info.email.clone()).collect();
        let Some(next) = out.first().cloned() else {
            self.toast(format!("Signed in as {}.", u.email), None);
            return;
        };
        let others = if out.len() == 1 { format!("{next} is signed out, too.") } else { format!("{} other accounts are signed out, too.", out.len()) };
        let id = self.toast(format!("Signed in as {}. {others}", u.email), None);
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
            t.until += 54.0;
            t.act = Some(("Sign in".into(), Act::SignInAs(next)));
        }
    }

    /// The window is new: what it starts with is loaded, over what's known from last time. (For a
    /// notification another account may have come on screen, and its mail is on its way already.)
    fn begin(&mut self) {
        let coming = self.list().is_some_and(|l| l.loading);
        if !coming {
            self.name_folder();
            self.load_list(0, true);
        }
        for i in 0..self.accts.len() {
            if coming && i == self.cur {
                continue;
            }
            self.load_labels(i);
            if i == self.cur || self.folder.is_unified() {
                self.poll(i);
            }
        }
        self.merge();
    }

    /// Another list (or another page, or the same one anew) comes on screen.
    fn new_view(&mut self) {
        self.view.fetch_add(1, Ordering::SeqCst);
        self.kept.clear();
    }

    /// Goes to another account.
    pub fn switch(&mut self, idx: usize) {
        self.visit(idx, mail::HOME, None);
        self.live_in(idx);
    }

    /// This account is the one one's in from now on (see `home_cur`).
    pub(crate) fn live_in(&mut self, idx: usize) {
        let Some(a) = self.accts.get(idx) else { return };
        self.home_cur = idx;
        if self.s.active != a.info.email {
            self.s.active = a.info.email.clone();
            self.s.save();
        }
    }

    /// Shows a folder of another account, but doesn't stay there: the combined inbox and the next
    /// start are those of the account one was in before.
    pub(crate) fn visit(&mut self, idx: usize, f: Folder, page: Option<usize>) {
        if idx >= self.accts.len() {
            return;
        }
        self.cur = idx;
        self.account_menu = false;
        self.go(f, page);
        self.load_labels(idx);
        self.poll(idx);
    }

    /// Shows a folder of this account, whichever is on screen. (The combined inbox is nobody's.)
    pub(crate) fn show(&mut self, idx: usize, f: Folder, page: Option<usize>) {
        if idx == self.cur || f.is_unified() { self.go(f, page) } else { self.visit(idx, f, page) }
    }

    /// It says so where one signs in (without any account), or at the bottom left.
    fn sign_in_failed(&mut self, e: String) {
        let why = if api::is_network(&e) { "There's no connection to Google.".into() } else { e };
        if !self.accts.is_empty() {
            self.toast(format!("Couldn't sign in. {why}"), None);
        }
        self.sign_in_error = Some(why);
    }

    pub fn start_sign_in(&mut self, hint: Option<String>) {
        let Some(client) = self.client.clone() else {
            return self.sign_in_failed("No Google OAuth client found. Put your client_secret.json in %APPDATA%\\gmail-rs.".into());
        };
        // (the browser's page may have been closed: a new one replaces it)
        self.cancel_sign_in();
        self.sign_in_error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.signing_in = Some(cancel.clone());
        self.hub.run(move || {
            let r = auth::sign_in(&client, &cancel, hint.as_deref()).and_then(|g| {
                let u = auth::user_info(&client, &g.access)?;
                Ok((u, g))
            });
            Ev::SignedIn(r)
        });
    }

    pub fn cancel_sign_in(&mut self) {
        if let Some(c) = self.signing_in.take() {
            c.store(true, Ordering::Relaxed);
        }
    }

    fn sign_out(&mut self, idx: usize, sure: bool) {
        let Some(a) = self.accts.get(idx) else { return };
        let email = a.info.email.clone();
        let sending = self.sends.iter().filter(|s| s.c.from.email == email && !matches!(s.at, crate::sending::State::Sent(..))).count();
        let writing = self.composes.iter().filter(|c| c.from.email == email && !c.untouched() && !c.is_blank()).count();
        if !sure {
            let what = match (sending, writing) {
                (0, 0) => String::new(),
                (1, 0) => "A message from this account isn't sent yet.".to_string(),
                (n, 0) => format!("{n} messages from this account aren't sent yet."),
                (0, 1) => "You're still writing a message from this account.".to_string(),
                (0, n) => format!("You're still writing {n} messages from this account."),
                (n, m) => format!("There are {} messages from this account that aren't sent yet.", n + m),
            };
            let text = if what.is_empty() { format!("Sign out of {email}? Its notifications stop too.") } else { format!("Sign out of {email}?\n\n{what} Everything stays on this PC and goes on when you sign in to this account again.") };
            self.popup = Some(Popup::Confirm { title: "", text, ok: "Sign out".into(), act: Act::SignOutNow(idx) });
            return;
        }
        for c in self.composes.iter_mut().filter(|c| c.from.email == email && !c.untouched()) {
            crate::people::finish_all(&self.accts, c);
            if !c.is_blank() {
                self.store.save(c);
            }
        }
        self.composes.retain(|c| c.from.email != email);
        if let (Some(r), Some(client)) = (auth::stored_refresh_token(&email), self.client.clone()) {
            std::thread::spawn(move || auth::revoke(&client, &r));
        }
        auth::clear_refresh_token(&email);
        mail::forget_cache(&email);
        self.accts.remove(idx);
        self.share_apis();
        self.wait_for_sign_in(&email);
        self.s.accounts.retain(|x| x.email != email);
        self.s.notify.remove(&email);
        self.s.save();
        crate::notify::poke_agent();
        let left = |i: usize| i - (idx < i) as usize;
        if self.accts.is_empty() {
            (self.cur, self.home_cur) = (0, 0);
            self.account_menu = false;
        } else if idx == self.cur {
            // on to the one one's in, or from that one to the next
            self.switch(left(self.home_cur).min(self.accts.len() - 1));
        } else {
            // (another one: this one stays on screen)
            self.cur = left(self.cur);
            self.live_in(if idx == self.home_cur { self.cur } else { left(self.home_cur) });
            if self.folder.is_unified() && self.accts.len() == 1 {
                self.go(mail::HOME, None);
            } else {
                self.merge();
            }
        }
        self.toast(format!("Signed out of {email}."), None);
    }

    // ------------------------------------------------------------------ actions

    pub fn thread_ids_in_view(&self) -> Vec<String> {
        self.list().map(|l| l.threads.iter().map(|t| t.id.clone()).collect()).unwrap_or_default()
    }

    /// Whether every conversation on this page is checked.
    pub fn page_selected(&self) -> bool {
        self.list().is_some_and(|l| !l.threads.is_empty() && l.threads.iter().all(|t| self.selected.contains(&t.id)))
    }

    /// Opens a menu here (under the button it belongs to), unless this very click closed it.
    pub fn open_menu(&mut self, p: Popup, at: Option<egui::Pos2>) {
        if self.shut != Some((self.presses, p.kind())) {
            self.popup_at = at;
            self.popup = Some(p);
        }
    }

    /// ... or by keyboard: where the toolbar has it.
    fn open_tool(&mut self, p: Popup) {
        let at = self.tool_at[p.kind() as usize].or(self.tool_at[3]);
        self.popup_at = at;
        self.popup = Some(p);
    }

    /// Ids an action applies to: the open conversation, else the checked ones, else the one the
    /// cursor is at. (None on the settings page: nobody would see what a key does there.)
    pub fn targets(&self) -> Vec<String> {
        if self.page == Page::Settings {
            return vec![];
        }
        if let Some(o) = &self.open {
            return vec![o.clone()];
        }
        let mut v: Vec<String> = self.thread_ids_in_view().into_iter().filter(|id| self.selected.contains(id)).collect();
        if self.all_matching {
            let here: HashSet<String> = v.iter().cloned().collect();
            v.extend(self.selected.iter().filter(|id| !here.contains(*id)).cloned());
        }
        if v.is_empty() {
            if let (Some(c), Some(l)) = (self.cursor, self.list()) {
                if let Some(t) = l.threads.get(c) {
                    v.push(t.id.clone());
                }
            }
        }
        v
    }

    /// The list has changed: the cursor (and the place Shift+click selects from) stays at its
    /// conversation, wherever that is now. Where it's gone, the next one gets it.
    fn hold_cursor(&mut self) {
        let Some(l) = self.list().filter(|l| !l.threads.is_empty()) else { return };
        let last = l.threads.len() - 1;
        let at = |k: Option<usize>, held: &Option<(usize, String)>| match held {
            Some((n, id)) if k == Some(*n) => l.threads.iter().position(|t| t.id == *id).or(Some(last.min(*n))),
            _ => k,
        };
        (self.cursor, self.anchor) = (at(self.cursor, &self.held[0]), at(self.anchor, &self.held[1]));
    }

    /// Notes what's at the cursor on the screen.
    fn note_cursor(&mut self) {
        let at = |k: Option<usize>| k.and_then(|k| Some((k, self.list()?.threads.get(k)?.id.clone())));
        self.held = [at(self.cursor), at(self.anchor)];
    }

    pub(crate) fn after_leaving(&mut self, ids: &[String]) {
        // the open conversation left this view: go on per the setting
        if let Some(o) = self.open.clone() {
            if ids.contains(&o) {
                let pos = self.list().and_then(|l| l.threads.iter().position(|t| t.id == o));
                let next = match self.s.after_action {
                    config::AfterAction::List => None,
                    config::AfterAction::Older => pos.and_then(|p| self.list().and_then(|l| l.threads.get(p + 1)).map(|t| t.id.clone())),
                    config::AfterAction::Newer => pos.filter(|p| *p > 0).and_then(|p| self.list().and_then(|l| l.threads.get(p - 1)).map(|t| t.id.clone())),
                };
                match next {
                    Some(n) => self.open_thread(&n),
                    None => self.open = None,
                }
            }
        }
    }

    pub(crate) fn modify(&mut self, ids: Vec<String>, add: Vec<String>, remove: Vec<String>, toast: Option<String>, drop: bool, undo: bool) -> Vec<UndoKind> {
        if ids.is_empty() {
            return vec![];
        }
        let folder = self.folder.clone();
        let groups = self.by_owner(&ids);
        if drop {
            self.after_leaving(&ids);
        }
        let mut undos = vec![];
        for (i, ids) in groups {
            let Some(a) = self.accts.get(i) else { continue };
            // (after "Select all conversations" most of them were never on screen)
            let (ids, far): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| a.knows(id));
            undos.extend(self.change_far(i, far, None, &add, &remove, "update the conversations"));
            let Some(a) = self.accts.get_mut(i).filter(|_| !ids.is_empty()) else { continue };
            let email = a.info.email.clone();
            let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
            let except = a.exceptions(&ids, &add, &remove);
            a.apply(&ids, &[], &add, &remove);
            if drop {
                a.drop_from(&folder, &ids);
            }
            // out of the inbox: gone from every inbox list, whichever view it was done in
            if remove.iter().any(|l| l == INBOX) {
                for f in [Folder::Inbox, Folder::Unified(String::new()), Folder::Tab(CAT_PROMOTIONS.into()), Folder::Tab(CAT_SOCIAL.into()), Folder::Tab(CAT_UPDATES.into()), Folder::Tab(CAT_FORUMS.into())] {
                    if f != folder {
                        a.drop_from(&f, &ids);
                    }
                }
            }
            if drop {
                undos.push(UndoKind::Rows { acct: email.clone(), folder: folder.clone(), rows });
            }
            undos.push(UndoKind::Labels { acct: email.clone(), ids: ids.clone(), add: add.clone(), remove: remove.clone() });
            undos.extend(except.into_iter().map(|d| UndoKind::Messages { acct: email.clone(), ids: d.messages, add: d.lacked, remove: d.had }));
            self.relabel(i, &ids, &add, &remove, "update the conversation");
        }
        for id in &ids {
            self.selected.remove(id);
            if drop {
                self.kept.remove(id);
            } else {
                self.kept.insert(id.clone());
            }
        }
        if self.selected.is_empty() {
            self.all_matching = false;
        }
        if let Some(t) = toast {
            self.toast(t, undo.then_some(UndoKind::Many(undos.clone())));
        }
        undos
    }

    /// The same change for conversations that were never loaded here: which of their messages it
    /// changes is found out on the way, so that "Undo" takes back that and nothing else.
    pub(crate) fn change_far(&mut self, i: usize, ids: Vec<String>, only: Option<&'static str>, add: &[String], remove: &[String], what: &str) -> Option<UndoKind> {
        if ids.is_empty() || add.is_empty() && remove.is_empty() {
            return None;
        }
        let acct = self.accts.get(i)?.info.email.clone();
        let swaps = api::Swaps::default();
        let (s, a, r) = (swaps.clone(), add.to_vec(), remove.to_vec());
        self.change(i, what, move |api| api.sweep(&ids, only, &a, &r, &s));
        Some(UndoKind::Far { acct, swaps })
    }

    /// The request for a label change that's on screen already.
    fn relabel(&mut self, i: usize, ids: &[String], add: &[String], remove: &[String], what: &str) {
        if add.is_empty() && remove.is_empty() {
            return;
        }
        let acct = self.accts[i].info.email.clone();
        let (t, a, r) = (ids.to_vec(), add.to_vec(), remove.to_vec());
        let change = self.change(i, what, move |api| {
            let a: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
            let r: Vec<&str> = r.iter().map(|s| s.as_str()).collect();
            api.modify_threads(&t, &a, &r)
        });
        self.remember(change, &acct, ids, &[], add, remove);
    }

    /// The star of conversations, as in the list: Gmail puts it on their last message, and takes
    /// it off all of them.
    pub(crate) fn star(&mut self, ids: Vec<String>, on: bool) {
        if !on {
            self.modify(ids, vec![], vec![STARRED.into()], None, false, false);
            return;
        }
        let mut whole = vec![];
        for (i, ids) in self.by_owner(&ids) {
            let acct = self.accts[i].info.email.clone();
            let mut newest = vec![];
            for id in ids {
                let last = self.accts[i].row(&id).and_then(|t| t.messages.iter().rev().find(|m| !m.labels.iter().any(|l| l == DRAFT || l == TRASH)).or(t.messages.last())).map(|m| m.id.clone());
                match last.filter(|m| !m.starts_with("out:")) {
                    Some(m) => {
                        self.selected.remove(&id);
                        newest.push((m, id));
                    }
                    None => whole.push(id),
                }
            }
            self.label_messages(&acct, &newest, Change::Star);
        }
        self.modify(whole, vec![STARRED.into()], vec![], None, false, false);
    }

    /// Changes single messages of a conversation, on screen at once and then in Gmail.
    pub(crate) fn label_message(&mut self, acct: &str, thread: &str, ids: &[String], c: Change) {
        let ids: Vec<(String, String)> = ids.iter().map(|m| (m.clone(), thread.to_string())).collect();
        self.label_messages(acct, &ids, c);
    }

    /// The same for messages of any number of conversations: `ids` are the messages, each with the
    /// one it's in. More than a few take one request together.
    pub(crate) fn label_messages(&mut self, acct: &str, ids: &[(String, String)], c: Change) {
        let Some(i) = self.idx_of(acct).filter(|_| !ids.is_empty()) else { return };
        let l = |x: &[&str]| -> Vec<String> { x.iter().map(|s| s.to_string()).collect() };
        let (add, remove) = match c {
            Change::Star => (l(&[STARRED]), vec![]),
            Change::Unstar => (vec![], l(&[STARRED])),
            Change::Unread => (l(&[UNREAD]), vec![]),
            Change::Read => (vec![], l(&[UNREAD])),
            Change::Trash => (l(&[TRASH]), l(&[INBOX])),
            Change::Untrash(false) => (vec![], l(&[TRASH])),
            Change::Untrash(true) => (l(&[INBOX]), l(&[TRASH])),
        };
        let mut threads: Vec<String> = ids.iter().map(|m| m.1.clone()).collect();
        threads.sort();
        threads.dedup();
        let msgs: Vec<String> = ids.iter().map(|m| m.0.clone()).collect();
        self.accts[i].apply(&threads, &msgs, &add, &remove);
        self.kept.extend(threads.iter().cloned());
        let (m, a, r) = (msgs.clone(), add.clone(), remove.clone());
        let what = if m.len() == 1 { "change the message" } else { "change the messages" };
        let change = self.change(i, what, move |api| {
            let (a, r): (Vec<&str>, Vec<&str>) = (a.iter().map(|s| s.as_str()).collect(), r.iter().map(|s| s.as_str()).collect());
            if m.len() > 3 {
                return api.modify_messages(&m, &a, &r);
            }
            m.iter().try_for_each(|id| match c {
                Change::Trash => api.trash_message(id, false),
                Change::Untrash(inbox) => {
                    api.trash_message(id, true)?;
                    if inbox { api.modify_message(id, &[INBOX], &[]) } else { Ok(()) }
                }
                _ => api.modify_message(id, &a, &r),
            })
        });
        self.remember(change, acct, &threads, &msgs, &add, &remove);
    }

    /// Makes (or takes back) a change to messages of any number of conversations. Returns how
    /// many conversations that is.
    fn change_messages(&mut self, i: usize, u: &UndoKind, back: bool, what: &str) -> usize {
        let UndoKind::Messages { acct, ids, add, remove } = u else { return 0 };
        let (add, remove) = if back { (remove, add) } else { (add, remove) };
        let mut threads: Vec<String> = ids.iter().map(|m| m.1.clone()).collect();
        threads.sort();
        threads.dedup();
        let msgs: Vec<String> = ids.iter().map(|m| m.0.clone()).collect();
        self.accts[i].apply(&threads, &msgs, add, remove);
        self.kept.extend(threads.iter().cloned());
        let (m, a, r) = (msgs.clone(), add.clone(), remove.clone());
        let change = self.change(i, what, move |api| api.modify_messages(&m, &a.iter().map(|s| s.as_str()).collect::<Vec<_>>(), &r.iter().map(|s| s.as_str()).collect::<Vec<_>>()));
        self.remember(change, acct, &threads, &msgs, add, remove);
        threads.len()
    }

    /// Takes conversations out of the inbox. They stay in All Mail, searches and labels.
    pub(crate) fn archive(&mut self, ids: Vec<String>) {
        // (of those that were never loaded, Gmail finds the ones in the inbox itself)
        let ids: Vec<String> = ids.into_iter().filter(|id| self.any_has(std::slice::from_ref(id), INBOX) || !self.accts.get(self.owner(id)).is_some_and(|a| a.knows(id))).collect();
        if ids.is_empty() {
            return;
        }
        let leaves = self.folder.home_label() == Some(INBOX);
        if !leaves {
            self.after_leaving(&ids);
        }
        let text = if ids.len() == 1 { "Conversation archived.".to_string() } else { format!("{} conversations archived.", thousands(ids.len() as u32)) };
        self.modify(ids, vec![], vec![INBOX.into()], Some(text), leaves, true);
    }

    /// Out of the view it's in: the label it's under, else the inbox (y, [ and ]).
    pub(crate) fn remove_from_view(&mut self, ids: Vec<String>) {
        match self.folder.home_label().filter(|h| *h != INBOX).map(String::from) {
            Some(home) if !self.folder.is_trash_or_spam() => {
                let name = self.acct().and_then(|a| a.labels.iter().find(|l| l.id == home)).map(|l| l.name.clone()).unwrap_or_default();
                self.modify(ids, vec![], vec![home], Some(format!("Removed from \"{name}\".")), true, true);
            }
            Some(_) => {}
            None => self.archive(ids),
        }
    }

    pub(crate) fn trash(&mut self, ids: Vec<String>, undo_trash: bool) {
        if ids.is_empty() {
            return;
        }
        if undo_trash {
            self.in_or_out_of_trash(&ids, true);
            return;
        }
        self.after_leaving(&ids);
        // what was to be sent later in them isn't any more
        let timed = self.unschedule(&ids);
        let mut undos = self.bin_them(&ids);
        let n = ids.len();
        let mut text = if n == 1 { "Conversation moved to Trash.".to_string() } else { format!("{} conversations moved to Trash.", thousands(n as u32)) };
        if !timed.is_empty() {
            text += if timed.len() == 1 { " Its scheduled message won't be sent." } else { " Their scheduled messages won't be sent." };
            undos.push(UndoKind::Reschedule(timed));
        }
        self.toast(text, Some(UndoKind::Many(undos)));
    }

    /// Conversations into the trash. Returns how to take that back.
    pub(crate) fn bin_them(&mut self, ids: &[String]) -> Vec<UndoKind> {
        self.in_or_out_of_trash(ids, false)
    }

    fn in_or_out_of_trash(&mut self, ids: &[String], undo_trash: bool) -> Vec<UndoKind> {
        let folder = self.folder.clone();
        let mut undos = vec![];
        let groups = self.by_owner(ids);
        for id in ids {
            self.selected.remove(id);
            self.kept.remove(id);
        }
        self.all_matching &= !self.selected.is_empty();
        for (i, ids) in groups {
            let Some(a) = self.accts.get(i) else { continue };
            let (ids, far): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| a.knows(id));
            let (add, remove) = if undo_trash { (INBOX, TRASH) } else { (TRASH, INBOX) };
            undos.extend(self.change_far(i, far, None, &[add.into()], &[remove.into()], if undo_trash { "take them out of the trash" } else { "move to Trash" }));
            let Some(a) = self.accts.get_mut(i).filter(|_| !ids.is_empty()) else { continue };
            let email = a.info.email.clone();
            let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
            // (what was in the inbox goes back there with "Undo", and messages that were in the
            // trash before stay there)
            let inbox: Vec<String> = ids.iter().filter(|id| a.has(id, INBOX)).cloned().collect();
            let except = a.exceptions(&ids, &[TRASH.into()], &[]);
            if undo_trash {
                a.apply(&ids, &[], &[INBOX.into()], &[TRASH.into()]);
                a.drop_from(&folder, &ids);
                self.untrash(i, &ids, &ids);
                continue;
            }
            a.apply(&ids, &[], &[TRASH.into()], &[INBOX.into()]);
            let folders: Vec<Folder> = a.lists.keys().filter(|f| !matches!(f, Folder::Label(l) if l == TRASH)).cloned().collect();
            for f in folders {
                a.drop_from(&f, &ids);
            }
            let t = ids.clone();
            let change = self.change(i, "move to Trash", move |api| api.trash_threads(&t, false));
            self.remember(change, &email, &ids, &[], &[TRASH.into()], &[INBOX.into()]);
            undos.push(UndoKind::Rows { acct: email.clone(), folder: folder.clone(), rows });
            undos.push(UndoKind::Untrash { acct: email.clone(), ids, inbox });
            undos.extend(except.into_iter().map(|d| UndoKind::Messages { acct: email.clone(), ids: d.messages, add: d.lacked, remove: d.had }));
        }
        undos
    }

    /// Conversations out of the trash, and these of them into the inbox. (On screen they are
    /// there already.)
    fn untrash(&mut self, i: usize, ids: &[String], inbox: &[String]) {
        let acct = self.accts[i].info.email.clone();
        let (t, home) = (ids.to_vec(), inbox.to_vec());
        let change = self.change(i, "take it out of the trash", move |api| {
            api.trash_threads(&t, true)?;
            if home.is_empty() { Ok(()) } else { api.modify_threads(&home, &[INBOX], &[]) }
        });
        self.remember(change, &acct, ids, &[], &[], &[TRASH.into()]);
        self.remember(change, &acct, inbox, &[], &[INBOX.into()], &[]);
    }

    fn undo(&mut self, toast: u64) {
        let Some(pos) = self.toasts.iter().position(|t| t.id == toast) else { return };
        let t = self.toasts.remove(pos);
        // (a message that's taken back, and the like, say so themselves)
        fn labels(u: &UndoKind) -> bool {
            match u {
                UndoKind::Labels { .. } | UndoKind::Untrash { .. } | UndoKind::Messages { .. } | UndoKind::Message(..) | UndoKind::Far { .. } => true,
                UndoKind::Many(v) => v.iter().any(labels),
                UndoKind::Rules { .. } => true,
                _ => false,
            }
        }
        let say = t.undo.as_ref().is_some_and(labels);
        self.undo_one(t.undo);
        if say {
            self.toast("Action undone.", None);
        }
    }

    pub(crate) fn undo_one(&mut self, u: Option<UndoKind>) {
        match u {
            Some(UndoKind::Many(v)) => v.into_iter().for_each(|u| self.undo_one(Some(u))),
            None => {}
            Some(UndoKind::Discard(c)) => self.undiscard(*c),
            Some(UndoKind::Labels { acct, ids, add, remove }) => {
                let Some(i) = self.idx_of(&acct) else { return };
                self.accts[i].apply(&ids, &[], &remove, &add);
                self.relabel(i, &ids, &remove, &add, "undo that");
            }
            Some(UndoKind::Untrash { acct, ids, inbox }) => {
                let Some(i) = self.idx_of(&acct) else { return };
                self.accts[i].apply(&ids, &[], &[], &[TRASH.into()]);
                self.accts[i].apply(&inbox, &[], &[INBOX.into()], &[]);
                self.untrash(i, &ids, &inbox);
            }
            Some(u @ UndoKind::Messages { .. }) => {
                let UndoKind::Messages { acct, .. } = &u else { return };
                let Some(i) = self.idx_of(acct) else { return };
                self.change_messages(i, &u, true, "undo that");
            }
            Some(UndoKind::Far { acct, swaps }) => {
                let Some(i) = self.idx_of(&acct) else { return };
                self.change(i, "undo that", move |api| api.unsweep(&swaps));
            }
            Some(UndoKind::Rules { snoozed, muted, then }) => {
                self.local_change(|l| {
                    l.snoozed.retain(|x| !snoozed.iter().any(|s| s.acct == x.acct && s.thread == x.thread));
                    l.muted.retain(|x| !muted.contains(x));
                });
                self.undo_one(Some(*then));
            }
            Some(UndoKind::Scheduled { entry, compose }) => {
                self.local_change(|l| l.scheduled.retain(|x| !(x.acct == entry.acct && x.draft == entry.draft)));
                self.reopen(*compose);
                self.toast("Scheduled send cancelled.", None);
                self.reload_local_lists();
            }
            Some(UndoKind::Rows { acct, folder, rows }) => {
                if let Some(i) = self.idx_of(&acct) {
                    self.accts[i].bring_back(&folder, rows);
                }
            }
            Some(UndoKind::Reschedule(entries)) => {
                self.local_change(|l| {
                    for e in entries {
                        if !l.scheduled.iter().any(|x| x.acct == e.acct && x.draft == e.draft) {
                            l.scheduled.push(e);
                        }
                    }
                });
                self.reload_local_lists();
            }
            Some(UndoKind::Send(key)) => self.unsend(&key),
            Some(UndoKind::Message(acct, thread, msg, inbox)) => {
                self.label_message(&acct, &thread, &[msg], Change::Untrash(inbox));
            }
        }
    }

    pub(crate) fn apply(&mut self) {
        let acts = std::mem::take(&mut self.acts);
        for a in acts {
            self.act(a);
        }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Sure(a) => self.do_act(*a),
            // (far more than what's on screen: Gmail asks first, too)
            a if self.all_matching && !matches!(a, Act::ForwardAsFile(_)) && a.conversations().len() > self.thread_ids_in_view().len() => {
                let n = thousands(a.conversations().len() as u32);
                let place = match self.folder.searched() {
                    Some(_) => "that match this search".to_string(),
                    None => format!("in {}", self.folder.title(self.labels_here())),
                };
                self.popup = Some(Popup::Confirm { title: "Confirm bulk action", text: format!("This action will affect all {n} conversations {place}. Are you sure you want to continue?"), ok: "OK".into(), act: Act::Sure(Box::new(a)) });
            }
            a => self.do_act(a),
        }
        self.merge();
    }

    /// Someone went to this folder: if it's an inbox, the app starts with it, and a click on its
    /// name comes back to it. (What the app does by itself, say for a notification, doesn't count.)
    pub(crate) fn note_inbox(&mut self, f: &Folder) {
        let inbox = match f {
            Folder::Tab(_) => Folder::Inbox,
            Folder::Inbox | Folder::All => f.clone(),
            Folder::Unified(q) if q.is_empty() => f.clone(),
            _ => return,
        };
        if self.s.last_inbox != inbox {
            self.s.last_inbox = inbox;
            self.s.save();
        }
        if !f.is_unified() {
            self.live_in(self.cur);
        }
    }

    /// Where the app starts, and where a click on its name goes.
    pub(crate) fn start_folder(&self) -> Folder {
        match &self.s.last_inbox {
            _ if !self.s.start_in_last => mail::HOME,
            // (one account has no combined inbox)
            f if f.is_unified() && self.accts.len() < 2 => mail::HOME,
            f => f.clone(),
        }
    }

    /// Shows a folder (or a search) of the account on screen: its first page, or this one. (With a
    /// conversation open in the combined inbox that's the conversation's account: the folders and
    /// labels at the left are its own then.)
    pub(crate) fn go(&mut self, f: Folder, page: Option<usize>) {
        self.new_view();
        self.page = Page::Mail;
        self.open = None;
        self.selected.clear();
        (self.all_matching, self.selecting) = (false, false);
        self.cursor = None;
        self.anchor = None;
        let same = self.folder == f;
        if f.is_unified() {
            self.cur = self.home_cur;
            if !same {
                self.merged = List { loading: true, ..Default::default() };
            }
            self.merged.page = page.unwrap_or(0);
        }
        self.folder = f;
        self.name_folder();
        self.list_scroll_top = true;
        let has = self.list().is_some_and(|l| l.loaded);
        // (a page can only be asked for once the one before it has been there)
        let last = self.list().map_or(0, |l| l.tokens.len().max(1) - 1);
        let page = page.map_or(0, |p| p.min(last));
        self.load_list(page, has);
    }

    fn do_act(&mut self, a: Act) {
        match a {
            Act::Archive(ids) => self.archive(ids),
            Act::SendNow(id) => self.send_now(id),
            Act::Outbox => self.popup = Some(Popup::Outbox),
            Act::Unsend(key) => self.unsend(&key),
            Act::OpenReply(id, kind) => {
                self.account_menu = false;
                self.reply_when_open = None;
                self.open_thread(&id);
                if self.acct().is_some_and(|a| a.threads.contains_key(&id)) {
                    self.reply_to_last(kind);
                } else {
                    self.reply_when_open = Some((id, kind));
                }
            }
            Act::Open(id) => {
                self.account_menu = false;
                self.reply_when_open = None;
                self.open_thread(&id);
            }
            Act::CloseThread => {
                self.open = None;
            }
            Act::Go(f) => {
                self.go(f.clone(), None);
                self.note_inbox(&f);
            }
            Act::Home => {
                self.show(self.home_cur, self.start_folder(), None);
            }
            Act::Switch(i) => {
                self.switch(i);
                self.note_inbox(&mail::HOME);
            }
            Act::Visit(i) => self.visit(i, mail::HOME, None),
            Act::Modify { ids, add, remove, toast, drop, undo } => {
                self.modify(ids, add, remove, toast, drop, undo);
            }
            // in Drafts only the drafts are thrown away, not the mail they answer
            Act::Trash(ids) if self.folder == Folder::Label(DRAFT.into()) => self.discard_drafts(ids),
            Act::Trash(ids) if self.folder == Folder::Label(SCHEDULED.into()) => self.cancel_sends(ids),
            Act::Trash(ids) => self.trash(ids, false),
            Act::DiscardDrafts(ids) => self.discard_drafts(ids),
            Act::CancelSends(ids) => self.cancel_sends(ids),
            Act::ForwardAsFile(ids) => self.forward_as_file(ids),
            Act::Untrash(ids) => {
                let n = ids.len();
                self.after_leaving(&ids);
                self.trash(ids, true);
                self.toast(if n == 1 { "Conversation moved to Inbox.".to_string() } else { format!("{} conversations moved to Inbox.", thousands(n as u32)) }, None);
            }
            Act::Star(ids, on) => self.star(ids, on),
            Act::DeleteForever(ids) => {
                let Folder::Label(label) = self.folder.clone() else { return };
                let groups = self.by_owner(&ids);
                self.after_leaving(&ids);
                let n = ids.len();
                self.toast(if n == 1 { "Conversation deleted forever.".to_string() } else { format!("{} conversations deleted forever.", thousands(n as u32)) }, None);
                for id in &ids {
                    self.selected.remove(id);
                }
                for (i, ids) in groups {
                    self.accts[i].drop_from(&self.folder.clone(), &ids);
                    let label = label.clone();
                    self.change(i, "delete it", move |api| api.delete_forever(&label, Some(&ids)));
                }
            }
            Act::ShowHidden => {
                self.show_hidden = true;
                // the first of them is opened
                let bin = self.bin().unwrap_or(false);
                let t = self.open.as_ref().and_then(|o| self.acct()?.threads.get(o));
                if let Some(m) = t.and_then(|t| t.messages.iter().rev().find(|m| t.away(bin)(m))).map(|m| m.id.clone()) {
                    self.expanded.insert(m);
                }
            }
            Act::DeleteHidden(thread) => {
                let Some(t) = self.acct().and_then(|a| a.threads.get(&thread)) else { return };
                let ids: Vec<String> = t.messages.iter().filter(|m| m.has(TRASH)).map(|m| m.id.clone()).collect();
                let me = self.me();
                self.toast(if ids.len() == 1 { "Message deleted forever.".to_string() } else { format!("{} messages deleted forever.", ids.len()) }, None);
                for a in self.accts.iter_mut().filter(|a| a.info.email == me) {
                    if let Some(t) = a.threads.get_mut(&thread) {
                        t.messages.retain(|m| !ids.contains(&m.id));
                    }
                    for r in a.lists.values_mut().flat_map(|l| l.threads.iter_mut()) {
                        r.messages.retain(|m| !ids.contains(&m.id));
                    }
                }
                self.change(self.cur, "delete it", move |api| api.delete_messages(&ids));
            }
            Act::EmptyFolder(label) => {
                if let Some(l) = self.acct_mut().and_then(|a| a.lists.get_mut(&Folder::Label(label.clone()))) {
                    l.threads.clear();
                    (l.est, l.next) = (0, None);
                }
                self.selected.clear();
                self.toast(if label == SPAM { "All spam is deleted." } else { "The trash is empty." }, None);
                self.change(self.cur, "empty the folder", move |api| api.delete_forever(&label, None));
            }
            Act::Page(d) => {
                let page = self.list().map_or(0, |l| l.page);
                let can_next = self.list().is_some_and(|l| l.next.is_some());
                let np = if d > 0 && can_next { page + 1 } else if d < 0 && page > 0 { page - 1 } else { return };
                self.selected.clear();
                (self.all_matching, self.selecting) = (false, false);
                self.cursor = None;
                self.anchor = None;
                self.list_scroll_top = true;
                self.new_view();
                if self.folder.is_unified() {
                    self.merged.page = np; // merge() loads what's missing
                } else {
                    self.load_list(np, false);
                }
            }
            Act::Refresh => {
                let page = self.list().map_or(0, |l| l.page);
                self.new_view();
                // (what's there stays while it loads)
                self.load_list(page, true);
                if let Some(l) = self.acct_mut().and_then(|a| a.lists.values_mut().find(|l| l.loading)) {
                    l.error = None;
                }
                self.load_labels(self.cur);
                if !self.demo {
                    for i in 0..self.accts.len() {
                        if i == self.cur || self.folder.is_unified() {
                            self.poll(i);
                        }
                    }
                }
            }
            Act::Reply(msg, kind) => self.reply(&msg, kind),
            Act::ReplyWindow(kind) => {
                let Some(m) = self.last_to_answer() else { return };
                self.reply(&m, kind);
                if let Some(id) = self.composes.iter().find(|c| c.inline && !c.closing && c.answers == m).map(|c| c.id) {
                    self.do_compose(id, crate::write::Do::PopOut(false));
                }
            }
            Act::EditDraft(thread) => {
                self.open_thread(&thread);
            }
            Act::SignIn => self.start_sign_in(None),
            Act::SignOut(i) => self.sign_out(i, false),
            Act::SignOutNow(i) => self.sign_out(i, true),
            Act::Search(q) => {
                self.preview = None;
                let q = q.trim().to_string();
                self.find.open = false;
                self.find.pick = None;
                self.find.options = None;
                // ("in:sent" is Sent itself)
                if let Some(f) = self.acct().filter(|_| !self.folder.is_unified()).and_then(|a| crate::find::folder_of(&q, &a.labels)) {
                    self.act(Act::Go(f));
                    return;
                }
                if !q.is_empty() && !self.demo {
                    // for the list under the search box
                    self.s.recent_searches.retain(|r| *r != q);
                    self.s.recent_searches.insert(0, q.clone());
                    self.s.recent_searches.truncate(12);
                    self.s.save();
                } else if !q.is_empty() {
                    self.s.recent_searches.retain(|r| *r != q);
                    self.s.recent_searches.insert(0, q.clone());
                }
                if self.folder.is_unified() {
                    // from the combined inbox: search every account
                    self.search = q.clone();
                    self.act(Act::Go(Folder::Unified(q)));
                } else if q.is_empty() {
                    self.go(mail::HOME, None);
                } else {
                    self.search = q.clone();
                    self.act(Act::Go(Folder::Search(q)));
                }
            }
            Act::Link(url) => {
                if let Some(rest) = url.trim().get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map(|_| &url.trim()[7..]) {
                    // (from a mail in the viewer)
                    self.preview = None;
                    let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
                    let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
                    let c = Compose::mailto(self.next_id, &info, rest, &sig);
                    self.open_window(c);
                } else if let Some(u) = crate::weblinks::address(&url) {
                    crate::sys::launch(u);
                }
            }
            Act::Download { msg, att, open: false } => self.download(&msg, Some(att)),
            Act::Download { msg, att, open: true } => {
                let Some(at) = self.message(&msg).and_then(|m| m.attachments.get(att)).cloned() else { return };
                if crate::sys::is_program(&at.filename) {
                    // (nothing from a mail runs with a single click)
                    self.download(&msg, Some(att));
                    self.toast("This kind of file can change things on your PC. It's only saved, not opened.", None);
                    return;
                }
                let purpose = Purpose::Open(at.filename.clone());
                if let Some(d) = at.data.clone() {
                    self.hub.send_now(Ev::Bytes { acct: self.me(), key: String::new(), res: Ok(d), purpose });
                } else {
                    self.fetch_bytes(&msg, &at.id, String::new(), purpose);
                }
            }
            Act::DownloadAll(msg) => self.download(&msg, None),
            Act::ShowOriginal(msg) => self.show_original(&msg),
            Act::Neighbor(d) => {
                let Some(o) = self.open.clone() else { return };
                let ids = self.thread_ids_in_view();
                if let Some(p) = ids.iter().position(|x| *x == o) {
                    let np = p as i64 + d as i64;
                    if np >= 0 && (np as usize) < ids.len() {
                        let id = ids[np as usize].clone();
                        self.cursor = Some(np as usize);
                        self.show_cursor = true;
                        self.open_thread(&id);
                    }
                }
            }
            Act::Undo(id) => self.undo(id),
            Act::NewLabel(name, apply) => {
                let Some(a) = self.accts.get(apply.first().map_or(self.cur, |id| self.owner(id))) else { return };
                let email = a.info.email.clone();
                if self.demo {
                    let l = Label { id: format!("Label_{}", self.next_id), name: name.clone(), list_visibility: "labelShow".into(), ..Default::default() };
                    self.next_id += 1;
                    self.hub.send_now(Ev::NewLabel { acct: email, res: Ok(l), apply_to: apply });
                    return;
                }
                let Some(api) = a.api.clone() else { return };
                self.hub.must(move || Ev::NewLabel { acct: email, res: api.create_label(&name), apply_to: apply });
            }
            Act::SelectAllMatching => {
                let Some(a) = self.acct().filter(|_| !self.selecting) else { return };
                let (acct, folder) = (a.info.email.clone(), self.folder.clone());
                let api = a.api.clone();
                self.selecting = true;
                if self.demo {
                    let ids = self.thread_ids_in_view();
                    self.hub.send_now(Ev::AllIds { acct, folder, res: Ok(ids) });
                    return;
                }
                let Some(api) = api else { return };
                let (labels, q) = self.folder.query(self.tabs_on());
                self.hub.run(move || {
                    let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                    Ev::AllIds { acct, folder, res: api.all_thread_ids(&l, &q) }
                });
            }
            // everything in the folder, also what's on its other pages
            Act::MarkAllRead => {
                let folder = self.folder.clone();
                let who: Vec<usize> = if folder.is_unified() { (0..self.accts.len()).collect() } else { vec![self.cur] };
                if self.demo {
                    let unread = |a: &Account| a.lists.get(&folder).map(|l| l.threads.iter().flat_map(|t| t.messages.iter().filter(|m| m.unread()).map(|m| (m.id.clone(), t.id.clone()))).collect()).unwrap_or_default();
                    let ids = who.iter().map(|i| (self.accts[*i].info.email.clone(), unread(&self.accts[*i]))).collect();
                    self.hub.send_now(Ev::AllUnread { ids, failed: None });
                    return;
                }
                let todo: Vec<(String, Api, Vec<String>, String)> = who
                    .iter()
                    .filter_map(|i| {
                        let a = &self.accts[*i];
                        let (mut labels, q) = folder.query(self.s.tabs(&a.info.email) && !folder.is_unified());
                        labels.push(UNREAD.into());
                        Some((a.info.email.clone(), a.api.clone()?, labels, q))
                    })
                    .collect();
                self.hub.must(move || {
                    let mut failed = None;
                    let ids = todo
                        .into_iter()
                        .map(|(acct, api, labels, q)| {
                            let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                            let ids = api.message_ids(&l, &q, 20_000).unwrap_or_else(|e| {
                                failed = Some(e);
                                vec![]
                            });
                            (acct, ids)
                        })
                        .collect();
                    Ev::AllUnread { ids, failed }
                });
            }
            Act::Settings => {
                self.page = Page::Settings;
                self.open = None;
            }
            Act::ManageLabels => {
                self.act(Act::Settings);
                self.settings_tab = 1;
            }
            Act::ComposeNew => self.new_message(),
            Act::ComposeFull => {
                self.new_message();
                if let Some(c) = self.composes.last_mut() {
                    c.maximized = true;
                }
            }
            Act::AllowImages(msg) => {
                self.allow_images.insert(msg);
            }
            Act::ImagesFrom(who, on) => {
                self.s.images_from.retain(|x| !x.eq_ignore_ascii_case(&who));
                if on {
                    self.s.images_from.push(who);
                }
                self.s.save();
            }
            Act::Toast(t) => {
                self.toast(t, None);
            }
            Act::EditLabel(id, edit) => {
                let Some(a) = self.accts.get_mut(self.cur) else { return };
                let Some(l) = a.labels.iter_mut().find(|l| l.id == id) else { return };
                let mut kids = vec![];
                let body = match edit {
                    LabelEdit::Name(n) => {
                        let pre = format!("{}/", std::mem::replace(&mut l.name, n.clone()));
                        // sublabels are named after their parent ("Work/Clients"): they follow it
                        for k in a.labels.iter_mut().filter(|k| k.name.starts_with(&pre)) {
                            k.name = format!("{n}/{}", &k.name[pre.len()..]);
                            kids.push((k.id.clone(), k.name.clone()));
                        }
                        serde_json::json!({ "name": n })
                    }
                    LabelEdit::Color(bg, fg) => {
                        l.color = Some((bg.clone(), fg.clone()));
                        serde_json::json!({ "color": { "backgroundColor": bg, "textColor": fg } })
                    }
                    LabelEdit::Show(v) => {
                        l.list_visibility = v.clone();
                        serde_json::json!({ "labelListVisibility": v })
                    }
                    LabelEdit::OnRows(on) => {
                        l.not_on_rows = !on;
                        serde_json::json!({ "messageListVisibility": if on { "show" } else { "hide" } })
                    }
                };
                self.change(self.cur, "change the label", move |api| {
                    api.update_label(&id, &body)?;
                    kids.iter().try_for_each(|(k, n)| api.update_label(k, &serde_json::json!({ "name": n })))
                });
            }
            Act::DeleteLabel(id) => {
                if self.folder == Folder::Label(id.clone()) {
                    self.go(mail::HOME, None);
                }
                let Some(a) = self.accts.get_mut(self.cur) else { return };
                let name = a.labels.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
                a.labels.retain(|l| l.id != id);
                for t in a.lists.values_mut().flat_map(|l| l.threads.iter_mut()) {
                    t.remove_label(&id);
                }
                self.toast(format!("Label \"{name}\" deleted."), None);
                self.change(self.cur, "delete the label", move |api| match api.delete_label(&id) {
                    Err(e) if api::is_gone(&e) => Ok(()),
                    r => r,
                });
            }
            Act::Sure(a) => self.do_act(*a),
            other => self.act_more(other),
        }
    }

    /// A toast click asked to open a conversation (gmailrs:open link, see main.rs).
    pub fn check_open_request(&mut self) {
        let path = config::data_dir().join("open.json");
        let Ok(t) = std::fs::read_to_string(&path) else { return };
        let _ = std::fs::remove_file(&path);
        let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
        let of = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        self.asked_for(&of("account"), &of("thread"));
    }

    /// Someone clicked a notification: this account comes on screen, and this conversation. What
    /// was being looked at makes room; messages being written stay.
    pub(crate) fn asked_for(&mut self, acct: &str, thread: &str) {
        let Some(i) = self.idx_of(acct) else { return };
        if thread.is_empty() {
            if i != self.cur && !self.folder.is_unified() {
                self.visit(i, mail::HOME, None);
            }
            return;
        }
        (self.preview, self.popup, self.find.open) = (None, None, false);
        match &self.folder {
            // the combined inbox stays behind it, if it's from the account one's in
            Folder::Unified(q) if q.is_empty() && (i == self.cur || i == self.home_cur) => self.cur = i,
            Folder::All | Folder::Inbox if i == self.cur => {}
            // (over the trash, say, only what's in the trash would be shown of it)
            _ => self.visit(i, mail::HOME, None),
        }
        self.acts.push(Act::Open(thread.to_string()));
    }

    // ------------------------------------------------------------------ keyboard

    fn keys(&mut self) {
        let ctx = self.ctx.clone();
        let typing = self.typing;
        (self.to_tools, self.to_more) = (false, false);
        // the mouse's back and forward buttons, as in a browser: wherever the cursor is
        let side = |e: &egui::Event| match e {
            egui::Event::PointerButton { button: egui::PointerButton::Extra1, pressed: true, .. } => Some(false),
            egui::Event::PointerButton { button: egui::PointerButton::Extra2, pressed: true, .. } => Some(true),
            _ => None,
        };
        for forward in ctx.input(|i| i.events.iter().filter_map(side).collect::<Vec<_>>()) {
            if self.preview.is_some() {
                self.preview = None;
            } else if self.popup.is_some() {
                self.popup = None;
            } else {
                self.travel(forward);
            }
        }
        // the attachment viewer has its own keys (preview_ui)
        if self.preview.is_some() {
            return;
        }
        // and so has a message being written (write.rs)
        if self.popup.is_none() && self.writing().is_some() {
            return;
        }
        if ctx.text_edit_focused() || self.popup.is_some() {
            // (a list that's open in a dialog closes first)
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !(self.popup.is_some() && egui::Popup::is_any_open(&ctx)) {
                if self.popup.is_some() {
                    self.popup = None;
                    // that was it for this key: the message behind the dialog stays open
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                } else {
                    ctx.memory_mut(|m| {
                        if let Some(f) = m.focused() {
                            m.surrender_focus(f)
                        }
                    });
                }
            }
            return;
        }
        // a menu that's open has the keyboard to itself (Esc closes it, and nothing else)
        if egui::Popup::is_any_open(&ctx) {
            return;
        }
        use egui::Key;
        let t = now(&ctx);
        // (with the keyboard at a button, Enter and Space press that)
        let button = ctx.memory(|m| m.focused()).is_some();
        let events = ctx.input(|i| i.events.clone());
        let hebrew = crate::sys::hebrew_keyboard();
        for e in events {
            if let Some(s) = sign(&e, hebrew) {
                self.key_sign(s, t);
                continue;
            }
            let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { continue };
            if button && matches!(key, Key::Enter | Key::Space) {
                continue;
            }
            // (this Esc was for the text box, or is for the search options)
            if key == Key::Escape && (typing || self.find.options.is_some()) {
                continue;
            }
            if modifiers.alt && !modifiers.ctrl && matches!(key, Key::ArrowLeft | Key::ArrowRight) {
                self.travel(key == Key::ArrowRight);
                continue;
            }
            if self.key_star.take().filter(|at| t - at < 1.5).is_some() && !modifiers.ctrl {
                let rows: Vec<(String, bool, bool)> = self.list().map(|l| l.threads.iter().map(|x| (x.id.clone(), x.unread(), x.starred())).collect()).unwrap_or_default();
                let pick: Option<fn(&(String, bool, bool)) -> bool> = match key {
                    Key::A => Some(|_| true),
                    Key::N => Some(|_| false),
                    Key::R => Some(|r| !r.1),
                    Key::U => Some(|r| r.1),
                    Key::S => Some(|r| r.2),
                    Key::T => Some(|r| !r.2),
                    _ => None,
                };
                if let Some(f) = pick {
                    self.selected = rows.iter().filter(|r| f(r)).map(|r| r.0.clone()).collect();
                    self.all_matching = false;
                    continue;
                }
                // Shift+8 itself comes as a key too
                if key == Key::Num8 {
                    self.key_star = Some(t);
                }
            }
            let g = self.key_g.take().filter(|at| t - at < 1.5).is_some();
            if g {
                let f = match key {
                    Key::I => Some(Folder::Inbox),
                    Key::S => Some(Folder::Label(STARRED.into())),
                    Key::B => Some(Folder::Label(SNOOZED.into())),
                    Key::T => Some(Folder::Label(SENT.into())),
                    Key::D => Some(Folder::Label(DRAFT.into())),
                    Key::A => Some(Folder::All),
                    Key::U if self.accts.len() > 1 => Some(Folder::Unified(String::new())),
                    _ => None,
                };
                match (f, key) {
                    (Some(f), _) => self.acts.push(Act::Go(f)),
                    // the next / previous page of the list
                    (_, Key::N) if self.open.is_none() && self.page == Page::Mail => self.acts.push(Act::Page(1)),
                    (_, Key::P) if self.open.is_none() && self.page == Page::Mail => self.acts.push(Act::Page(-1)),
                    // a label by its name
                    (_, Key::L) => {
                        self.search = "label:".into();
                        self.focus_search = true;
                    }
                    _ => {}
                }
                continue;
            }
            if modifiers.ctrl && !modifiers.shift {
                // Ctrl+1..9: switch account
                let n = match key {
                    Key::Num1 => Some(0),
                    Key::Num2 => Some(1),
                    Key::Num3 => Some(2),
                    Key::Num4 => Some(3),
                    Key::Num5 => Some(4),
                    Key::Num6 => Some(5),
                    Key::Num7 => Some(6),
                    Key::Num8 => Some(7),
                    Key::Num9 => Some(8),
                    _ => None,
                };
                if let Some(n) = n {
                    if n < self.accts.len() {
                        self.acts.push(Act::Switch(n));
                    }
                }
                match key {
                    Key::R | Key::F5 => self.acts.push(Act::Refresh),
                    Key::N => self.acts.push(Act::ComposeNew),
                    // from one message being written to the next
                    // (which would go on to the one after it with the same key)
                    Key::Period | Key::Comma => {
                        self.next_compose(None, if key == Key::Period { 1 } else { -1 });
                        self.ctx.input_mut(|i| i.consume_key(modifiers, key));
                    }
                    // outside a text box Ctrl+Z takes back the last archive, delete, move…
                    Key::Z => {
                        if let Some(t) = self.toasts.iter().rev().find(|t| t.undo.is_some()) {
                            self.acts.push(Act::Undo(t.id));
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if modifiers.ctrl || modifiers.alt {
                continue;
            }
            let n = self.list().map_or(0, |l| l.threads.len());
            match key {
                Key::F5 => self.acts.push(Act::Refresh),
                Key::G => self.key_g = Some(t),
                Key::C if !modifiers.shift => self.acts.push(Act::ComposeNew),
                Key::D if !modifiers.shift => self.acts.push(Act::ComposeFull),
                // in an open conversation the arrows scroll it; next to the list they go through it
                Key::ArrowDown | Key::ArrowUp if self.open.is_some() && !self.s.reading_pane => self.reader_scroll += if key == Key::ArrowDown { 80.0 } else { -80.0 },
                Key::ArrowDown | Key::ArrowUp if self.page == Page::Settings => {
                    // (with the keyboard at a button they go to the next one)
                    if !button {
                        self.list_scroll += if key == Key::ArrowDown { 80.0 } else { -80.0 };
                    }
                }
                Key::PageDown | Key::PageUp | Key::Space | Key::Home | Key::End => {
                    let page = (ctx.content_rect().height() - 180.0).max(100.0);
                    let d = match key {
                        Key::PageDown => page,
                        Key::Space if !modifiers.shift => page,
                        Key::PageUp | Key::Space => -page,
                        Key::Home => -1e6,
                        _ => 1e6,
                    };
                    if self.open.is_some() {
                        self.reader_scroll += d;
                    } else if key != Key::Space || self.page == Page::Settings {
                        self.list_scroll += d;
                    }
                }
                Key::J | Key::K | Key::ArrowDown | Key::ArrowUp if !modifiers.shift => {
                    let d: i32 = if matches!(key, Key::J | Key::ArrowDown) { 1 } else { -1 };
                    if self.page == Page::Settings {
                    } else if self.open.is_some() {
                        self.acts.push(Act::Neighbor(d));
                    } else if n > 0 {
                        let c = self.cursor.map_or(0, |c| (c as i32 + d).clamp(0, n as i32 - 1) as usize);
                        self.cursor = Some(c);
                        self.show_cursor = true;
                    }
                }
                // next / previous message inside the conversation: marked and scrolled to
                Key::N | Key::P if self.open.is_some() && !modifiers.shift => {
                    let msgs = self.shown_messages();
                    if !msgs.is_empty() {
                        let last = msgs.len() - 1;
                        let at = self.msg_focus.unwrap_or(last);
                        let to = if key == Key::N { (at + 1).min(last) } else { at.saturating_sub(1) };
                        let to = if self.msg_focus.is_none() && key == Key::N { last } else { to };
                        self.msg_focus = Some(to);
                        // (one of those that are folded away: they come out)
                        self.show_all_msgs |= to > 0 && to + 2 < msgs.len() && !self.expanded.contains(&msgs[to]);
                        self.scroll_to_msg = Some(msgs[to].clone());
                    }
                }
                Key::O | Key::Enter | Key::X if self.page == Page::Settings => {}
                Key::O | Key::Enter if self.open.is_none() => {
                    if let Some(id) = self.cursor.and_then(|c| self.list().and_then(|l| l.threads.get(c)).map(|t| t.id.clone())) {
                        self.acts.push(Act::Open(id));
                    }
                }
                // ... and this opens the message, or folds it
                Key::O | Key::Enter if !modifiers.shift => {
                    if let Some(m) = self.msg_focus.and_then(|i| self.shown_messages().get(i).cloned()) {
                        if !self.expanded.remove(&m) {
                            self.expanded.insert(m);
                        }
                    }
                }
                Key::U | Key::Escape if !modifiers.shift => {
                    if self.open.is_some() {
                        self.acts.push(Act::CloseThread);
                    } else if self.page == Page::Settings {
                        self.page = Page::Mail;
                    } else if key == Key::Escape && self.selected.is_empty() && !self.account_menu {
                        if self.last_compose() {
                            // (there, the same key would close it)
                            self.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
                        }
                    } else if key == Key::Escape {
                        self.selected.clear();
                        self.account_menu = false;
                    }
                }
                Key::E => {
                    let ids = self.targets();
                    self.acts.push(Act::Archive(ids));
                }
                // out of the view it's in: the inbox, the stars, a label. (In "All Mail", "Sent",
                // "Spam" and the like there's nothing it could be taken out of.)
                Key::Y => {
                    let ids = self.targets();
                    let own = |id: &str| self.acct().and_then(|a| a.labels.iter().find(|l| l.id == id)).map(|l| l.name.clone());
                    let from = match &self.folder {
                        Folder::Label(l) if l == STARRED => Some((l.clone(), "Starred".to_string())),
                        Folder::Label(l) if l == IMPORTANT => Some((l.clone(), "Important".to_string())),
                        Folder::Label(l) => own(l).filter(|_| l.starts_with("Label_")).map(|n| (l.clone(), n)),
                        _ => None,
                    };
                    match (from, &self.folder) {
                        (Some((id, name)), _) => self.acts.push(Act::Modify { ids, add: vec![], remove: vec![id], toast: Some(format!("Removed from \"{name}\".")), drop: true, undo: true }),
                        (None, Folder::Label(l)) if l == TRASH => self.acts.push(Act::Untrash(ids)),
                        (None, f) if f.home_label() == Some(INBOX) => self.acts.push(Act::Archive(ids)),
                        _ => {}
                    }
                }
                Key::Delete => self.key_sign('#', t),
                Key::S if !modifiers.shift => {
                    let ids = self.targets();
                    let starred = ids.first().is_some_and(|id| self.is_starred(id));
                    self.acts.push(Act::Star(ids, !starred));
                }
                Key::X => {
                    if let Some(id) = self.cursor.and_then(|c| self.list().and_then(|l| l.threads.get(c)).map(|t| t.id.clone())) {
                        if !self.selected.remove(&id) {
                            self.selected.insert(id);
                        }
                        self.anchor = self.cursor;
                    }
                }
                Key::I if modifiers.shift => {
                    let ids = self.targets();
                    self.acts.push(Act::unread(ids, false));
                }
                Key::U if modifiers.shift => {
                    let ids = self.targets();
                    self.acts.push(Act::unread(ids, true));
                    self.acts.push(Act::CloseThread);
                }
                Key::R | Key::A | Key::F if self.open.is_some() => {
                    let kind = match key {
                        Key::R => Kind::Reply,
                        Key::A => Kind::ReplyAll,
                        _ => Kind::Forward,
                    };
                    // (with Shift in a window of its own)
                    if modifiers.shift { self.acts.push(Act::ReplyWindow(kind)) } else { self.reply_to_last(kind) }
                }
                Key::N if modifiers.shift => self.acts.push(Act::Refresh),
                Key::Z => {
                    if let Some(t) = self.toasts.iter().rev().find(|t| t.undo.is_some()) {
                        self.acts.push(Act::Undo(t.id));
                    }
                }
                Key::L if !modifiers.shift => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.open_tool(Popup::labels(ids, false));
                    }
                }
                Key::V => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.open_tool(Popup::labels(ids, true));
                    }
                }
                Key::Plus | Key::Equals => {
                    let ids = self.targets();
                    self.acts.push(Act::important(ids, true));
                }
                Key::Minus => {
                    let ids = self.targets();
                    self.acts.push(Act::important(ids, false));
                }
                Key::B if !modifiers.shift => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.open_tool(Popup::Snooze { ids, pick: None });
                    }
                }
                Key::M if !modifiers.shift => {
                    let ids = self.targets();
                    let muted = !ids.is_empty() && ids.iter().all(|id| self.muted(id));
                    self.acts.push(Act::Mute(ids, !muted));
                }
                _ => {}
            }
        }
    }

    /// The shortcuts that are signs.
    fn key_sign(&mut self, s: char, t: f64) {
        match s {
            '#' => {
                let ids = self.targets();
                self.acts.push(if self.folder.is_trash_or_spam() { Act::DeleteForever(ids) } else { Act::Trash(ids) });
            }
            '!' => {
                let ids = self.targets();
                self.acts.push(Act::spam(ids));
            }
            '?' => self.popup = Some(Popup::Help),
            // out of this view, then the newer / older conversation
            '[' | ']' if self.open.is_some() => {
                let ids = self.targets();
                self.acts.push(Act::RemoveAndGo(ids, s == '['));
            }
            // select: * then a (all), n (none), r (read), u (unread), s / t (starred / not)
            '*' if self.open.is_none() && self.page == Page::Mail => self.key_star = Some(t),
            ';' if self.open.is_some() => self.expand_all(true),
            ':' if self.open.is_some() => self.expand_all(false),
            // unread from the message that n and p went to (or the last one) on
            '_' if self.open.is_some() => {
                let msgs = self.shown_messages();
                if let Some(m) = self.msg_focus.and_then(|i| msgs.get(i)).or(msgs.last()) {
                    self.acts.push(Act::UnreadFrom(m.clone()));
                }
            }
            '/' => self.focus_search = true,
            // the toolbar, and its ⋮ menu
            ',' => self.to_tools = self.page == Page::Mail,
            '.' => self.to_more = self.page == Page::Mail,
            // the next / previous tab of the inbox
            '`' | '~' if self.page == Page::Mail && self.open.is_none() && self.folder.is_inbox() && self.tabs_on() => {
                let ids = crate::list::TAB_COLORS[..4].iter().map(|t| t.0);
                let k = if let Folder::Tab(c) = &self.folder { ids.clone().position(|id| id == c).unwrap_or(0) } else { 0 };
                let k = (k + if s == '`' { 1 } else { 3 }) % 4;
                self.acts.push(Act::Go(if k == 0 { Folder::Inbox } else { Folder::Tab(crate::list::TAB_COLORS[k].0.into()) }));
            }
            _ => {}
        }
    }

    /// The open conversation, as it was last drawn.
    pub(crate) fn shown_now(&self) -> Option<&Arc<Thread>> {
        self.shown.as_ref().map(|s| &s.1).filter(|t| self.open.as_ref() == Some(&t.id))
    }

    pub(crate) fn shown_messages(&self) -> Vec<String> {
        self.shown_now().map(|t| t.messages.iter().filter(|m| !crate::more::hidden_reaction(t, m)).map(|m| m.id.clone()).collect()).unwrap_or_default()
    }

    /// Opens (or folds) every message of the open conversation; the newest stays open.
    pub fn expand_all(&mut self, open: bool) {
        let msgs = self.shown_messages();
        if open {
            self.expanded.extend(msgs);
            self.show_all_msgs = true;
        } else {
            self.expanded.retain(|id| msgs.last() == Some(id));
            self.show_all_msgs = false;
        }
    }

    pub fn is_starred(&self, id: &str) -> bool {
        self.accts.get(self.owner(id)).is_some_and(|a| a.row(id).map(|t| t.starred()).or_else(|| a.threads.get(id).map(|t| t.labels().iter().any(|l| l == STARRED))).unwrap_or(false))
    }

    /// Unread conversations in every account's inbox.
    pub fn inbox_unread(&self) -> u32 {
        self.accts.iter().map(|a| a.unread).sum()
    }

    fn update_title(&mut self) {
        let t = match self.acct() {
            None => "gmail-rs".to_string(),
            Some(a) => {
                let name = if self.page == Page::Settings { "Settings".to_string() } else { self.folder.title(&a.labels) };
                let unread = match &self.folder {
                    Folder::Inbox | Folder::Tab(_) => a.label_unread(INBOX),
                    Folder::Label(l) => a.label_unread(l),
                    Folder::Unified(q) if q.is_empty() => self.inbox_unread(),
                    _ => 0,
                };
                let open_subject = self.shown_now().map(|t| if t.subject.is_empty() { "(no subject)".to_string() } else { t.subject.clone() });
                match open_subject {
                    Some(s) => format!("{s} - {} - gmail-rs", a.info.email),
                    None if self.folder.is_unified() => format!("{name}{} - gmail-rs", if unread > 0 { format!(" ({unread})") } else { String::new() }),
                    None if unread > 0 => format!("{name} ({unread}) - {} - gmail-rs", a.info.email),
                    None => format!("{name} - {} - gmail-rs", a.info.email),
                }
            }
        };
        if t != self.title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(t.clone()));
            self.title = t;
        }
    }
}

pub fn short_sender(m: &MsgMeta) -> String {
    if m.from_name.is_empty() { m.from_email.split('@').next().unwrap_or("").to_string() } else { m.from_name.clone() }
}

impl crate::backend::App for App {
    fn logic(&mut self, ctx: &egui::Context) {
        crate::fonts::atlas(ctx);
        if !self.later.is_empty() {
            let later = std::mem::take(&mut self.later);
            ctx.input_mut(|i| {
                i.events.splice(0..0, later);
            });
        }
        while let Ok(ev) = self.hub.rx.try_recv() {
            self.handle(ev);
        }
        self.hold_cursor();
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.presses += 1;
        }
        self.images.tick();
        let t = now(ctx);
        if self.first_frame {
            self.first_frame = false;
            if !self.demo {
                crate::sys::remember_window();
            }
            self.begin();
        }
        // a notification click (another process) leaves a request and wakes this window
        if t - self.last_open_check > 0.5 || config::data_dir().join("open.json").exists() {
            self.last_open_check = t;
            self.check_open_request();
        }
        self.keep_up(t);
        self.forget_sent(t);
        self.drop_unused();
        self.autosave();
        self.reload_local(t);
        self.time_undo(t);
        self.toasts.retain(|x| x.until > t);
        if let Some(next) = self.toasts.iter().map(|x| x.until).filter(|u| u.is_finite()).reduce(f64::min) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - t).max(0.05)));
        }
        self.apply();
        self.note_place();
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.pal = theme::pal(ctx.global_style().visuals.dark_mode, &self.s.colors);
        crate::sys::title_bar(self.pal.dark, self.pal.bg, self.pal.text);
        // keep the zoom (also changed with Ctrl+plus / Ctrl+minus / Ctrl+0) for next time
        let z = ctx.zoom_factor();
        if (z - self.s.zoom).abs() > 0.001 {
            self.s.zoom = z;
            self.s.save();
        }
        self.hover_link = None;
        if self.accts.is_empty() {
            self.welcome_ui(ui);
        } else {
            self.keys();
            if self.popup.is_none() {
                // back from a question to where the cursor was
                if let Some((id, focus)) = self.back_to.take() {
                    if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
                        c.focus = focus;
                    }
                }
                self.dropped_and_pasted();
            }
            self.main_ui(ui);
            self.drag_ghost(&ctx);
        }
        self.preview_ui(&ctx);
        self.toasts_ui(&ctx);
        self.popup_ui(&ctx);
        self.apply();
        self.back_home();
        // (what was done just now can have moved its row, too)
        self.hold_cursor();
        self.note_cursor();
        self.update_title();
        self.typing = ctx.text_edit_focused();
        self.pal.ground.lay(&ctx);
    }

    /// The window is gone by now (see backend.rs). Nothing the user wrote or did may be lost:
    /// `App::finish` sees to that.
    fn on_exit(&mut self) {
        let _closing = crate::sys::closing();
        if self.heeds_tray {
            self.heed_tray();
        }
        self.s.save();
        self.finish();
        for a in &self.accts {
            mail::save_cache(a, self.s.rows());
        }
    }
}
