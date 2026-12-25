//! Small files that mustn't get lost or be misread: the settings, what's snoozed and scheduled,
//! messages Gmail doesn't have yet. The window and the background helper both use them, virus
//! scanners and backups open them whenever they like, and the PC can go off at any moment.

use serde::de::DeserializeOwned;
use std::fs::File;
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long somebody else may keep a file to themselves.
const PATIENCE: Duration = Duration::from_secs(2);

/// Tries again for a while if it doesn't work because somebody has the file open.
fn patiently<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    // (access denied, a sharing or lock violation, "a user-mapped section is open")
    const BUSY: [i32; 4] = [5, 32, 33, 1224];
    let start = Instant::now();
    loop {
        match f() {
            Err(e) if e.raw_os_error().is_some_and(|c| BUSY.contains(&c)) && start.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(15)),
            r => return r,
        }
    }
}

/// What's in a file. None: there isn't one.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match patiently(|| std::fs::read(path)) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Writes a file so that nobody ever sees half of it, not even after the PC went off in the
/// middle: another one first, which then takes its place.
pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    static N: AtomicU32 = AtomicU32::new(0);
    // (the window and the helper may write the same one at the same time)
    let tmp = path.with_extension(format!("{:x}-{:x}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let put = || {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        patiently(|| std::fs::rename(&tmp, path))
    };
    put().inspect_err(|_| _ = std::fs::remove_file(&tmp))
}

/// Takes a file away. (One that isn't there is as good.)
pub fn remove(path: &Path) -> Result<()> {
    match patiently(|| std::fs::remove_file(path)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

pub enum Found<T> {
    There(T),
    Nothing,
    /// it's there, but can't be read: it must not be replaced by something new then
    Unreadable,
}

fn copy_of(path: &Path) -> PathBuf {
    path.with_extension("bak")
}

/// Reads a file that was written with [`keep`]. If it's damaged, its copy is read instead.
pub fn load<T: DeserializeOwned>(path: &Path) -> Found<T> {
    let parse = |b: Vec<u8>| serde_json::from_slice::<T>(&b).ok();
    match read(path).map(|b| b.map(parse)) {
        Ok(Some(Some(t))) => Found::There(t),
        Ok(None) => Found::Nothing,
        Ok(Some(None)) => match read(&copy_of(path)).map(|b| b.and_then(parse)) {
            Ok(Some(t)) => Found::There(t),
            // (whatever it is, it's not thrown away)
            Ok(None) => {
                let _ = std::fs::rename(path, path.with_extension("damaged"));
                Found::Nothing
            }
            Err(_) => Found::Unreadable,
        },
        Err(_) => Found::Unreadable,
    }
}

/// Writes a file the app can't do without, and a copy of it.
pub fn keep(path: &Path, data: &[u8]) -> Result<()> {
    write(path, data)?;
    let _ = std::fs::write(copy_of(path), data);
    Ok(())
}

/// Nobody else (window or helper) gets this one while it lives; it ends with the process. None:
/// somebody has had it for too long.
pub fn lock(path: &Path) -> Option<File> {
    use std::os::windows::fs::OpenOptionsExt;
    let start = Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path) {
            Ok(f) => return Some(f),
            Err(_) if start.elapsed() < PATIENCE * 3 => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    fn folder(name: &str) -> PathBuf {
        let d = crate::config::test_folder(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A program that has the file open for a while and lets nobody in.
    pub fn scanner(path: &Path, ms: u64) -> std::thread::JoinHandle<()> {
        let f = std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            drop(f);
        })
    }

    /// ... again and again.
    pub fn nuisance(path: &Path, times: u32) {
        for _ in 0..times {
            let f = std::fs::OpenOptions::new().read(true).share_mode(0).open(path);
            std::thread::sleep(Duration::from_millis(20));
            drop(f);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn somebody_has_it_open() {
        let d = folder("disk");
        let p = d.join("a.json");
        assert!(read(&p).unwrap().is_none());
        write(&p, b"[1]").unwrap();
        let s = scanner(&p, 300);
        assert_eq!(read(&p).unwrap().unwrap(), b"[1]");
        s.join().unwrap();
        let s = scanner(&p, 300);
        write(&p, b"[2]").unwrap();
        s.join().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"[2]");
        // for good: it says so, leaves the old one alone and nothing lying around
        let s = scanner(&p, 5500);
        assert!(matches!(load::<Vec<u32>>(&p), Found::Unreadable));
        assert!(write(&p, b"[3]").is_err());
        s.join().unwrap();
        assert!(matches!(load::<Vec<u32>>(&p), Found::There(v) if v == [2]));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let s = scanner(&p, 300);
        remove(&p).unwrap();
        remove(&p).unwrap();
        s.join().unwrap();
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn damaged() {
        let d = folder("damaged");
        let p = d.join("a.json");
        assert!(matches!(load::<Vec<u32>>(&p), Found::Nothing));
        keep(&p, b"[1]").unwrap();
        // (what's left of a file after a power cut)
        std::fs::write(&p, [0u8; 3]).unwrap();
        assert!(matches!(load::<Vec<u32>>(&p), Found::There(v) if v == [1]));
        std::fs::write(d.join("a.bak"), b"").unwrap();
        assert!(matches!(load::<Vec<u32>>(&p), Found::Nothing));
        assert_eq!(std::fs::read(d.join("a.damaged")).unwrap(), [0u8; 3]);
        // thrown away on purpose: the copy doesn't bring it back
        keep(&p, b"[2]").unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(matches!(load::<Vec<u32>>(&p), Found::Nothing));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn one_at_a_time() {
        let d = folder("lock");
        let (p, count) = (d.join("a.lock"), d.join("n.json"));
        keep(&count, b"0").unwrap();
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..25 {
                        let _one = lock(&p).unwrap();
                        let Found::There(n) = load::<u32>(&count) else { panic!() };
                        keep(&count, (n + 1).to_string().as_bytes()).unwrap();
                    }
                });
            }
            // somebody who only looks
            s.spawn(|| {
                for _ in 0..400 {
                    assert!(matches!(load::<u32>(&count), Found::There(_)));
                }
            });
            s.spawn(|| nuisance(&count, 20));
        });
        assert!(matches!(load::<u32>(&count), Found::There(200)));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
