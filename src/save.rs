//! Downloads: asking where to save (or not, see Settings), fetching, writing, and saying where
//! the files went.

use crate::api::Api;
use crate::app::App;
use crate::bidi::{Tip, island};
use crate::mail::Ev;
use crate::sys;
use crate::theme::{font, icon, icon_font};
use crate::widgets::radio_value;
use egui::RichText;
use std::borrow::Cow;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Where a file's bytes come from.
enum Source {
    /// they're here already
    Here(Vec<u8>),
    /// an attachment: message id, attachment id
    Attachment(String, String),
    /// the whole message with this id
    Message(String),
}

struct File {
    name: String,
    size: u64,
    from: Source,
}

/// What to save. The account goes along: another one may be on screen by the time the
/// "Save as" window is closed.
pub struct Save {
    files: Vec<File>,
    api: Option<Api>,
}

enum To {
    /// this very file, picked in the "Save as" window (which asks before replacing one)
    File(PathBuf),
    /// this folder, each under its own name, or "name (1)" if that's taken
    Folder(PathBuf),
}

impl To {
    fn dir(&self) -> &Path {
        match self {
            To::File(p) => p.parent().unwrap_or(p),
            To::Folder(d) => d,
        }
    }
}

/// Held while a "Save as" or folder window is open, or about to be: a double click on Download
/// opens one, not two.
struct Asking(Arc<AtomicBool>);

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

impl App {
    /// Saves an attachment of a message, or (`None`) all of them.
    pub fn download(&mut self, msg: &str, att: Option<usize>) {
        let Some(a) = self.acct() else { return };
        let Some(m) = self.message(msg) else { return };
        let picked = m.attachments.iter().enumerate().filter(|(i, x)| att.map_or(!x.inline, |n| n == *i));
        let files = picked
            .map(|(_, x)| File {
                name: sys::safe_name(&x.filename),
                size: x.size,
                from: match (&x.data, self.part_of(msg, &x.id)) {
                    (Some(d), _) => Source::Here(d.clone()),
                    // (of a message that's on its way: it's here, or still in the one forwarded)
                    (_, Some(p)) => match p.from {
                        Some((m, a)) => Source::Attachment(m, a),
                        None => Source::Here(p.data.to_vec()),
                    },
                    _ if self.demo => Source::Here(crate::demo::file(&x.filename).unwrap_or_else(|| b"demo file".to_vec())),
                    _ => Source::Attachment(m.id.clone(), x.id.clone()),
                },
            })
            .collect();
        let api = a.api.clone();
        self.save(Save { files, api });
    }

    /// Saves a whole message as an .eml file, named after its subject.
    pub fn download_message(&mut self, msg: &str) {
        let Some(a) = self.acct() else { return };
        let Some(m) = a.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == msg) else { return };
        let subject: String = m.subject.trim().chars().take(80).collect();
        let from = if self.demo {
            Source::Here(crate::demo::raw(m))
        } else {
            Source::Message(m.id.clone())
        };
        let file = File {
            name: sys::safe_name(&format!("{}.eml", if subject.is_empty() { "message" } else { &subject })),
            size: m.attachments.iter().map(|x| x.size).sum(),
            from,
        };
        let api = a.api.clone();
        self.save(Save { files: vec![file], api });
    }

    /// Asks where to (unless Settings has a folder for everything), then fetches and writes.
    fn save(&mut self, what: Save) {
        if what.files.is_empty() {
            return;
        }
        if what.api.is_none() && what.files.iter().any(|f| !matches!(f.from, Source::Here(_))) {
            self.toast(crate::auth::REAUTH, None);
            return;
        }
        if !self.s.ask_download {
            let dir = self.download_dir();
            self.fetch(what, To::Folder(dir));
            return;
        }
        let start = if self.s.last_download_dir.is_empty() { self.download_dir() } else { PathBuf::from(&self.s.last_download_dir) };
        self.ask(move || {
            let res = match &what.files[..] {
                [one] => sys::ask_save(&start, &one.name),
                many => sys::ask_folder(&start, &format!("Choose a folder for the {} files", many.len()), "Save here"),
            };
            Ev::Picked { save: Some(Box::new(what)), res }
        });
    }

    /// Runs a "Save as" or folder window on its own thread, unless one is open already.
    pub(crate) fn ask(&self, f: impl FnOnce() -> Ev + Send + 'static) {
        if self.asking.swap(true, SeqCst) {
            return;
        }
        let asking = Asking(self.asking.clone());
        self.hub.run(move || {
            let _asking = asking;
            f()
        });
    }

    /// The folder for downloads that aren't asked about.
    fn download_dir(&self) -> PathBuf {
        if self.s.download_dir.is_empty() { sys::downloads_dir() } else { PathBuf::from(&self.s.download_dir) }
    }

    /// The "Save as" or folder window was closed.
    pub fn picked(&mut self, save: Option<Box<Save>>, res: Result<Option<PathBuf>, String>) {
        let path = match res {
            Ok(Some(p)) => p,
            Ok(None) => return, // cancelled
            Err(e) => {
                self.toast(format!("Couldn't ask where to save: {e}"), None);
                return;
            }
        };
        let Some(save) = save else {
            // Settings > Downloads > Change…
            self.s.download_dir = path.to_string_lossy().into_owned();
            self.s.ask_download = false;
            self.s.save();
            return;
        };
        let to = if save.files.len() == 1 { To::File(path) } else { To::Folder(path) };
        self.s.last_download_dir = to.dir().to_string_lossy().into_owned();
        self.s.save();
        self.fetch(*save, to);
    }

    fn fetch(&mut self, what: Save, to: To) {
        // (small ones are done before there's time to read this)
        let big = what.files.iter().map(|f| f.size).sum::<u64>() > 1024 * 1024;
        let wait = big.then(|| {
            let id = self.toast(
                match &what.files[..] {
                    [one] => format!("Downloading {}…", island(&brief(&one.name))),
                    many => format!("Downloading {} files…", many.len()),
                },
                None,
            );
            if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
                t.until += 3600.0; // `saved` takes it away
            }
            id
        });
        self.hub.must(move || {
            let (files, failed) = what.run(&to);
            Ev::Saved { files, failed, folder: sys::folder_name(to.dir()), wait }
        });
    }

    /// The files are on disk (or not): says so, with buttons to open them.
    pub fn saved(&mut self, files: Vec<PathBuf>, failed: Vec<(String, String)>, folder: String, wait: Option<u64>) {
        if let Some(id) = wait {
            self.toasts.retain(|t| t.id != id);
        }
        let n = files.len() + failed.len();
        let folder = island(&folder);
        let not = |f: &(String, String)| format!("Couldn't save {}: {}", island(&brief(&f.0)), f.1);
        let text = match (&files[..], &failed[..]) {
            ([], []) => return,
            ([one], []) => format!("Saved {} to {folder}", island(&brief(&file_name(one)))),
            (_, []) => format!("Saved {n} files to {folder}"),
            ([], [one]) => not(one),
            ([], [first, ..]) => format!("Couldn't save the {n} files: {}", first.1),
            (some, [first, ..]) => format!("Saved {} of {n} files to {folder}. {}", some.len(), not(first)),
        };
        let id = self.toast(text, None);
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
            t.until += 4.0;
            t.files = files;
        }
    }

    pub fn show_in_folder(&self, files: Vec<PathBuf>) {
        self.hub.run(move || match sys::reveal(&files) {
            Ok(()) => Ev::Nothing,
            Err(e) => Ev::Note(e),
        });
    }

    /// Settings > General > Downloads.
    pub fn downloads_row(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let dir = self.download_dir().display().to_string();
        let mut ask = self.s.ask_download;
        let mut change = false;
        self.row(ui, "Downloads:", |ui| {
            radio_value(ui, &mut ask, true, "Ask where to save each file (starts in the folder you used last)");
            radio_value(ui, &mut ask, false, "Save everything to one folder, without asking:");
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                let color = if ask { pal.faint } else { pal.text };
                ui.label(RichText::new(icon::FOLDER).font(icon_font(14.0)).color(color));
                let shown = brief_path(&dir);
                let r = ui.label(crate::bidi::truncated(ui.painter(), &shown, font(14.0), color, (ui.available_width() - 100.0).max(80.0)));
                if shown != dir {
                    r.tip(&dir);
                }
                ui.add_space(4.0);
                change = crate::widgets::link(ui, &pal, None, "Change…").clicked();
            });
        });
        self.s.ask_download = ask;
        if change {
            let start = self.download_dir();
            self.ask(move || Ev::Picked { save: None, res: sys::ask_folder(&start, "Choose a folder for downloads", "Use this folder") });
        }
    }
}

impl Save {
    /// Fetches the files, a few at a time, and writes them. Where they are now, and those that
    /// didn't work: (name, why).
    fn run(&self, to: &To) -> (Vec<PathBuf>, Vec<(String, String)>) {
        let (mut done, mut failed) = (vec![], vec![]);
        for some in self.files.chunks(4) {
            let got: Vec<Result<Cow<[u8]>, String>> = std::thread::scope(|s| {
                let jobs: Vec<_> = some.iter().map(|f| s.spawn(|| self.bytes(f))).collect();
                jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("something went wrong".into()))).collect()
            });
            for (f, data) in some.iter().zip(got) {
                let written = |d: Cow<[u8]>| match to {
                    To::File(p) => write(p, &d).map(|_| p.clone()),
                    To::Folder(dir) => write_new(dir, &f.name, &d),
                };
                match data.and_then(|d| written(d).map_err(|e| why(&e, to))) {
                    Ok(p) => done.push(p),
                    // (by the name it was given in the "Save as" window)
                    Err(e) => failed.push((if let To::File(p) = to { file_name(p) } else { f.name.clone() }, e)),
                }
            }
        }
        (done, failed)
    }

    fn bytes<'a>(&self, f: &'a File) -> Result<Cow<'a, [u8]>, String> {
        let api = || self.api.as_ref().ok_or(crate::auth::REAUTH.to_string());
        match &f.from {
            Source::Here(b) => Ok(Cow::Borrowed(&b[..])),
            Source::Attachment(msg, att) => api().and_then(|a| a.attachment(msg, att)).map(Cow::from),
            Source::Message(msg) => api().and_then(|a| a.raw(msg)).map(Cow::from),
        }
        .map_err(|e: String| {
            // (it's the end of a sentence there)
            let s = crate::sending::plain(&e);
            if s.starts_with("Gmail") { s } else { s[..1].to_lowercase() + &s[1..] }
        })
    }
}

/// Writes a file the user picked. If it replaces one, the old one stays until the new one is
/// complete.
fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let (Some(dir), Some(name), true) = (path.parent(), path.file_name(), path.exists()) else { return create(path, data) };
    let part = write_new(dir, &format!("{}.part", name.to_string_lossy()), data)?;
    std::fs::rename(&part, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// Writes a file under its name, or "report (1).pdf" and so on if there's one already: nothing
/// is ever replaced.
fn write_new(dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = split_ext(name);
    let mut n = 0;
    loop {
        let path = dir.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match create(&path, data) {
            // (Windows says "access denied" when it's a folder that has the name)
            Err(e) if n < 9999 && (e.kind() == io::ErrorKind::AlreadyExists || path.is_dir()) => n += 1,
            res => return res.map(|_| path),
        }
    }
}

/// Makes a new file. Nothing half-written stays behind if that fails (the disk is full, say).
fn create(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = std::fs::File::create_new(path)?;
    let res = f.write_all(data);
    drop(f);
    match res {
        Ok(()) => sys::from_the_web(path),
        Err(_) => drop(std::fs::remove_file(path)),
    }
    res
}

/// A copy to look at in another app. Opening a file twice doesn't make a second one of it.
pub fn to_open(name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let dir = sys::temp_dir();
    let name = sys::safe_name(name);
    let path = dir.join(&name);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == data.len() as u64) && std::fs::read(&path).is_ok_and(|b| b == data) {
        return Ok(path);
    }
    write_new(&dir, &name, data).map_err(|e| why(&e, &To::Folder(dir)))
}

/// Windows' words for what's wrong, without its number and the dot.
fn said(e: &io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).trim_end_matches('.').to_string()
}

/// Why a file couldn't be read, in plain words.
pub fn unread(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(2 | 3 | 15 | 21 | 53 | 55 | 64 | 67) => "isn't there any more.".into(),
        Some(5) => "can't be read: Windows doesn't allow it.".into(),
        Some(32 | 33) => "can't be read: another program is using it.".into(),
        _ => format!("can't be read: {}.", said(e)),
    }
}

/// Why a file couldn't be written, in plain words.
fn why(e: &io::Error, to: &To) -> String {
    let dir = island(&to.dir().display().to_string());
    match e.raw_os_error() {
        // access denied, or in use
        Some(5 | 32 | 33) if matches!(to, To::File(p) if p.exists()) => "the old file is open in another program or write-protected.".into(),
        Some(5) => format!("Windows doesn't allow saving in {dir}."),
        // no such folder, drive or network folder
        Some(2 | 3 | 15 | 21 | 53 | 55 | 64 | 67) => format!("{dir} isn't there."),
        Some(19) => "the disk is write-protected.".into(),
        Some(39 | 112) => "the disk is full.".into(),
        _ => format!("{}.", said(e)),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// "report.pdf" → ("report", ".pdf"). What doesn't look like a file ending isn't one.
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && (2..=12).contains(&(name.len() - i)) && name[i + 1..].chars().all(|c| c.is_ascii_alphanumeric()) => name.split_at(i),
        _ => (name, ""),
    }
}

/// A long name shortened for a message, with its ending still there.
fn brief(name: &str) -> String {
    let (stem, ext) = split_ext(name);
    if stem.chars().count() <= 40 {
        return name.into();
    }
    format!("{}…{ext}", stem.chars().take(38).collect::<String>().trim_end())
}

/// A long path shortened in the middle: its start and its end say the most.
fn brief_path(path: &str) -> String {
    let c: Vec<char> = path.chars().collect();
    if c.len() <= 60 {
        return path.into();
    }
    format!("{}…{}", c[..18].iter().collect::<String>(), c[c.len() - 38..].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of the test's own.
    fn scratch(name: &str) -> PathBuf {
        let d = crate::config::test_folder(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn file(name: &str, data: &[u8]) -> File {
        File { name: name.into(), size: data.len() as u64, from: Source::Here(data.to_vec()) }
    }

    #[test]
    fn files_say_where_they_are_from() {
        let d = scratch("web");
        let p = write_new(&d, "a.txt", b"one").unwrap();
        let mark = |p: &Path| std::fs::read_to_string(format!("{}:Zone.Identifier", p.display())).unwrap_or_default();
        assert!(mark(&p).contains("ZoneId=3"));
        // also one that takes the place of another
        write(&p, b"two").unwrap();
        assert!(mark(&p).contains("ZoneId=3"));
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(names(&d), ["a.txt"]);
        // the same file opened twice is one file, another one with its name isn't
        let (a, b, c) = (to_open("b?.txt", b"one").unwrap(), to_open("b?.txt", b"one").unwrap(), to_open("b?.txt", b"two").unwrap());
        assert!(a == b && b != c && mark(&c).contains("ZoneId=3"), "{a:?} {b:?} {c:?}");
        let _ = std::fs::remove_dir_all(sys::temp_dir());
        for (name, runs) in [("setup.exe", true), ("a.PDF.JS", true), ("x.lnk", true), ("a.docx", false), ("a.pdf", false), ("exe", false), ("page.html", false)] {
            assert_eq!(sys::is_program(name), runs, "{name}");
        }
    }

    #[test]
    fn endings() {
        assert_eq!(split_ext("report.pdf"), ("report", ".pdf"));
        assert_eq!(split_ext("מצגת Q3 - סופי.pdf"), ("מצגת Q3 - סופי", ".pdf"));
        assert_eq!(split_ext("a.tar.gz"), ("a.tar", ".gz"));
        for none in ["README", ".gitignore", "v1. the final one", "ends with dot.", "שלום.עולם", ""] {
            assert_eq!(split_ext(none), (none, ""));
        }
    }

    #[test]
    fn names_windows_takes() {
        assert_eq!(sys::safe_name("Re: a/b \\ c?.eml"), "Re_ a_b _ c_.eml");
        assert_eq!(sys::safe_name("..\\..\\evil.exe"), ".._.._evil.exe");
        assert_eq!(sys::safe_name("  report.pdf. . "), "report.pdf");
        assert_eq!(sys::safe_name(".gitignore"), ".gitignore");
        // the marks that make "annexe\u{202E}fdp.exe" look like "annexeexe.pdf"
        assert_eq!(sys::safe_name("annexe\u{202E}fdp.exe"), "annexefdp.exe");
        for empty in ["", " ", "..", ". ."] {
            assert_eq!(sys::safe_name(empty), "attachment");
        }
        let long = sys::safe_name(&format!("{}.pdf", "ש".repeat(400)));
        assert_eq!((long.chars().count(), long.ends_with("ש.pdf")), (154, true));
        assert_eq!(brief("report.pdf"), "report.pdf");
        assert_eq!(brief(&long).chars().count(), 43);
    }

    #[test]
    fn never_replaces_by_itself() {
        let d = scratch("new");
        std::fs::write(d.join("photo.jpg"), b"old").unwrap();
        std::fs::create_dir(d.join("photo (1).jpg")).unwrap(); // a folder is in the way too
        let save = Save { files: vec![file("photo.jpg", b"one"), file("photo.jpg", b"two"), file("notes", b"three"), file("notes", b"four"), file("empty.txt", b"")], api: None };
        let (done, failed) = save.run(&To::Folder(d.clone()));
        assert!(failed.is_empty(), "{failed:?}");
        let got: Vec<(String, Vec<u8>)> = done.iter().map(|p| (file_name(p), std::fs::read(p).unwrap())).collect();
        let want = [("photo (2).jpg", "one"), ("photo (3).jpg", "two"), ("notes", "three"), ("notes (1)", "four"), ("empty.txt", "")];
        assert_eq!(got, want.map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())));
        assert_eq!(std::fs::read(d.join("photo.jpg")).unwrap(), b"old");
        // a folder that was deleted is made again
        let sub = d.join("Mail").join("2026");
        assert_eq!(Save { files: vec![file("a.txt", b"a")], api: None }.run(&To::Folder(sub.clone())).0, [sub.join("a.txt")]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn replaces_the_picked_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = scratch("replace");
        let p = d.join("report.pdf");
        let save = |data: &[u8]| Save { files: vec![file("ignored name.pdf", data)], api: None }.run(&To::File(p.clone()));
        assert_eq!(save(b"first"), (vec![p.clone()], vec![]));
        assert_eq!(save(b"second"), (vec![p.clone()], vec![]));
        assert_eq!(std::fs::read(&p).unwrap(), b"second");
        // open in another program: the old one stays, and nothing is left next to it
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&p).unwrap();
        let (done, failed) = save(b"third");
        assert!(done.is_empty());
        assert_eq!(failed, [("report.pdf".to_string(), "the old file is open in another program or write-protected.".to_string())]);
        drop(held);
        assert_eq!(std::fs::read(&p).unwrap(), b"second");
        assert_eq!(names(&d), ["report.pdf"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn says_what_went_wrong() {
        // a drive that isn't there (a USB stick that was taken out)
        let gone = ('D'..='Z').rev().map(|c| PathBuf::from(format!("{c}:\\"))).find(|p| !p.exists()).unwrap().join("Mail");
        let two = Save { files: vec![file("a.txt", b"a"), file("b.txt", b"b")], api: None };
        let (done, failed) = two.run(&To::Folder(gone.clone()));
        assert!(done.is_empty());
        assert_eq!(failed.len(), 2);
        assert_eq!(failed[0].1, format!("{} isn't there.", island(&gone.display().to_string())));
        // signed out: no account to fetch with
        let d = scratch("out");
        let f = File { name: "x.pdf".into(), size: 5, from: Source::Attachment("m".into(), "a".into()) };
        let (done, failed) = Save { files: vec![f], api: None }.run(&To::Folder(d.clone()));
        assert!(done.is_empty() && names(&d).is_empty());
        assert_eq!(failed[0].1, "this account is signed out.");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Real mail (`GM_LIVE=1`, run by hand): the newest attachments of at least 1 MB and one whole
    /// message from the first account, into a scratch folder. Only reads, and prints sizes only.
    #[test]
    #[ignore]
    fn live_download() {
        if std::env::var_os("GM_LIVE").is_none() {
            return;
        }
        crate::config::follow_env();
        let s = crate::config::Settings::load();
        let client = crate::config::load_client().unwrap();
        let api = s.accounts.iter().filter_map(|a| crate::auth::stored_refresh_token(&a.email)).map(|t| Api::new(client.clone(), t)).find(|a| a.token().is_ok()).expect("signed in");
        let (threads, _, _) = api.threads(&[], "has:attachment larger:1M", None, 3).unwrap();
        let mut files = vec![];
        for t in &threads {
            for m in api.thread(&t.id).unwrap().messages {
                files.extend(m.attachments.iter().filter(|a| !a.id.is_empty()).map(|a| File { name: sys::safe_name(&a.filename), size: a.size, from: Source::Attachment(m.id.clone(), a.id.clone()) }));
                if files.len() == 1 {
                    files.push(File { name: "message.eml".into(), size: 0, from: Source::Message(m.id.clone()) });
                }
            }
        }
        files.truncate(6);
        let want: Vec<u64> = files.iter().map(|f| f.size).collect();
        let d = scratch("live");
        let t = std::time::Instant::now();
        let (done, failed) = Save { files, api: Some(api) }.run(&To::Folder(d.clone()));
        let got: Vec<u64> = done.iter().map(|p| p.metadata().unwrap().len()).collect();
        std::fs::remove_dir_all(d).unwrap();
        eprintln!("in {:?}: {got:?} bytes, expected {want:?} (0: a whole message), {} failed", t.elapsed(), failed.len());
        assert!(failed.is_empty() && got.len() == want.len());
        assert!(got.iter().zip(&want).all(|(g, w)| g == w || *w == 0 && *g > 0));
    }
}
