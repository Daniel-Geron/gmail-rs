//! Copies on this PC of messages Gmail doesn't have yet: being written, or on their way out (see
//! outbox.rs). Closing the app, a crash or being offline can't lose one. Written a moment after
//! typing stops, gone once Gmail has the message.
//!
//! Each is a file named after its key, with every attachment once in a file of its own next to
//! it, so that typing under a big attachment doesn't write that again and again.

use crate::compose::Compose;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

/// The folder they're in.
#[derive(Clone, Debug)]
pub struct Store(PathBuf);

enum Job {
    Save(PathBuf, Box<Compose>, Sender<Result<(), String>>),
    Remove(PathBuf, String),
    Flush(Sender<()>),
}

/// One thread does all the writing, so that a removal never overtakes the write before it.
fn jobs() -> &'static Sender<Job> {
    static TX: OnceLock<Sender<Job>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for j in rx {
                match j {
                    Job::Save(dir, c, said) => {
                        let _ = said.send(write(&dir, &c).map_err(|e| e.to_string()));
                    }
                    Job::Remove(dir, key) => {
                        if crate::disk::remove(&dir.join(format!("{key}.json"))).is_ok() {
                            clean(&dir, &key, None);
                        }
                    }
                    Job::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        tx
    })
}

fn file_name(key: &str, part: u64) -> String {
    format!("{key}.{part:x}.bin")
}

fn write(dir: &Path, c: &Compose) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    // the files first: what names them must never be there without them
    let mut names = vec![];
    for f in c.files.iter().filter(|f| f.from.is_none()) {
        let name = file_name(&c.key, f.id);
        let path = dir.join(&name);
        if std::fs::metadata(&path).map_or(true, |m| m.len() != f.data.len() as u64) {
            crate::disk::write(&path, &f.data)?;
        }
        names.push(name);
    }
    crate::disk::write(&dir.join(format!("{}.json", c.key)), &serde_json::to_vec(c)?)?;
    clean(dir, &c.key, Some(&names));
    Ok(())
}

/// Removes the files a message no longer has. `has` None: it's gone itself, and so is what a crash
/// may have left half-written.
fn clean(dir: &Path, key: &str, has: Option<&[String]>) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    for f in all.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let old = match has {
            Some(has) => name.ends_with(".bin") && !has.contains(&name),
            None => name.ends_with(".bin") || name.ends_with(".tmp"),
        };
        if old && name.starts_with(&format!("{key}.")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// A copy being written.
pub struct Saving(Receiver<Result<(), String>>);

impl Saving {
    /// Waits until it's on disk (or couldn't be put there).
    pub fn done(self) -> Result<(), String> {
        self.0.recv_timeout(std::time::Duration::from_secs(60)).unwrap_or_else(|_| Err("the disk doesn't answer".into()))
    }
}

/// While this lives, no one else (window or notifier) sends the message.
pub struct Claim(#[allow(dead_code)] File);

impl Store {
    pub fn at(dir: PathBuf) -> Store {
        Store(dir)
    }

    /// The app's own. (Demo messages must never get among the real ones.)
    pub fn new(demo: bool) -> Store {
        Store(crate::config::data_dir().join(if demo { "unsaved-demo" } else { "unsaved" }))
    }

    /// Writes it down, after everything asked for before.
    pub fn save(&self, c: &Compose) -> Saving {
        let (tx, rx) = channel();
        let _ = jobs().send(Job::Save(self.0.clone(), Box::new(c.clone()), tx));
        Saving(rx)
    }

    pub fn remove(&self, key: &str) {
        let _ = jobs().send(Job::Remove(self.0.clone(), key.to_string()));
    }

    /// Waits until everything asked for is on disk.
    pub fn flush(&self) {
        let (tx, rx) = channel();
        let _ = jobs().send(Job::Flush(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(20));
    }

    pub fn keys(&self) -> Vec<String> {
        let Ok(all) = std::fs::read_dir(&self.0) else { return vec![] };
        let mut v: Vec<String> = all.flatten().filter_map(|f| f.file_name().to_string_lossy().strip_suffix(".json").map(String::from)).collect();
        v.sort();
        v
    }

    /// The message, but not the bytes of its files.
    pub fn peek(&self, key: &str) -> Option<Compose> {
        serde_json::from_slice(&crate::disk::read(&self.0.join(format!("{key}.json"))).ok()??).ok()
    }

    /// Whether it's still there (it may be that it can't be read right now).
    pub fn has(&self, key: &str) -> bool {
        self.0.join(format!("{key}.json")).exists()
    }

    pub fn read(&self, key: &str) -> Option<Compose> {
        let mut c = self.peek(key)?;
        for f in c.files.iter_mut().filter(|f| f.from.is_none() && f.data.is_empty() && f.size > 0) {
            match crate::disk::read(&self.0.join(file_name(key, f.id))) {
                Ok(Some(b)) => f.data = Arc::new(b),
                // it can't go without this file: that comes out as an error when it's sent
                _ => f.from = Some(Default::default()),
            }
        }
        Some(c)
    }

    /// Every message left from last time, in the order they were written.
    pub fn all(&self) -> Vec<Compose> {
        let mut keys = self.keys();
        keys.sort_by_key(|k| std::fs::metadata(self.0.join(format!("{k}.json"))).and_then(|m| m.modified()).ok());
        keys.iter().filter_map(|k| self.read(k)).collect()
    }

    /// The right to send this message. Only one process at a time gets it, and it ends with it:
    /// Windows closes (and removes) the file then, also after a crash.
    pub fn claim(&self, key: &str) -> Option<Claim> {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let _ = std::fs::create_dir_all(&self.0);
        let path = self.0.join(format!("{key}.lock"));
        std::fs::OpenOptions::new().write(true).create(true).access_mode(GENERIC_WRITE | DELETE).share_mode(0).custom_flags(DELETE_ON_CLOSE).open(path).ok().map(Claim)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mime::Part;

    /// A folder of its own for a test.
    pub fn scratch(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("gmail-rs-test-{name}-{:x}", crate::mime::random()));
        Store::at(dir)
    }

    impl Store {
        pub fn files(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(&self.0).map(|d| d.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
            v.sort();
            v
        }

        pub fn delete(&self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }

        pub fn path(&self, key: &str) -> PathBuf {
            self.0.join(format!("{key}.json"))
        }
    }

    #[test]
    fn comes_back_with_its_files() {
        let store = scratch("keep");
        let mut c = Compose::new(1, &crate::compose::tests::me(), "");
        c.body = "שלום".into();
        c.files.push(Part::new("a.txt", "text/plain", b"one".to_vec()));
        c.files.push(Part::new("a.txt", "text/plain", b"two!".to_vec()));
        store.save(&c).done().unwrap();
        assert_eq!(store.files().len(), 3);
        let back = store.all().remove(0);
        assert_eq!((back.body.as_str(), back.files == c.files), ("שלום", true));
        // one taken off again: its file goes too, the other one isn't written again
        let kept = store.0.join(file_name(&c.key, c.files[1].id));
        let before = std::fs::metadata(&kept).unwrap().modified().unwrap();
        c.files.remove(0);
        store.save(&c).done().unwrap();
        assert_eq!(store.files().len(), 2);
        assert_eq!(std::fs::metadata(&kept).unwrap().modified().unwrap(), before);
        // a file that got lost: known, so that it isn't sent without it
        std::fs::remove_file(&kept).unwrap();
        assert!(store.read(&c.key).unwrap().waiting());
        // (it goes, too, while something has it open, and whatever a crash left of it)
        std::fs::write(store.0.join(format!("{}.1a-2.tmp", c.key)), "half").unwrap();
        let t = crate::disk::tests::scanner(&store.path(&c.key), 300);
        store.remove(&c.key);
        store.flush();
        t.join().unwrap();
        assert!(store.files().is_empty() && store.read(&c.key).is_none());
        store.delete();
    }

    #[test]
    fn one_claim_at_a_time() {
        let store = scratch("claim");
        let a = store.claim("k");
        assert!(a.is_some() && store.claim("k").is_none() && store.claim("other").is_some());
        drop(a);
        assert!(store.claim("k").is_some());
        assert!(store.files().is_empty(), "{:?}", store.files());
        store.delete();
    }
}
