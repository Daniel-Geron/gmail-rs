//! Spelling, from Windows' own spell checker (the one Edge and Word use): English, and Hebrew
//! when Windows has it. Words added to the dictionary go to Windows' user dictionary, so Edge
//! and Word know them too.
//!
//! Everything here runs on the window's thread (COM objects made there stay there).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString};
use windows::core::{HSTRING, PWSTR};

struct Speller {
    en: Option<ISpellChecker>,
    he: Option<ISpellChecker>,
    /// word → spelled right
    known: HashMap<String, bool>,
    /// "Ignore" for this run of the app
    ignored: HashSet<String>,
}

thread_local! {
    static SP: RefCell<Option<Speller>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Speller) -> R) -> R {
    SP.with(|s| {
        let mut s = s.borrow_mut();
        f(s.get_or_insert_with(make))
    })
}

fn make() -> Speller {
    let mut sp = Speller { en: None, he: None, known: HashMap::new(), ignored: HashSet::new() };
    if cfg!(not(windows)) {
        return sp;
    }
    unsafe {
        // the window's thread is already set up for COM by winit (then this does nothing)
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(f) = CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) else { return sp };
        let langs = strings(f.SupportedLanguages().ok());
        let pick = |want: &[&str], prefix: &str| -> Option<ISpellChecker> {
            let tag = want.iter().map(|w| w.to_string()).find(|w| langs.iter().any(|l| l.eq_ignore_ascii_case(w))).or_else(|| langs.iter().find(|l| l.to_ascii_lowercase().starts_with(prefix)).cloned())?;
            f.CreateSpellChecker(&HSTRING::from(tag)).ok()
        };
        sp.en = pick(&["en-US", "en-GB"], "en");
        sp.he = pick(&["he-IL", "he"], "he");
    }
    sp
}

/// Reads a COM string list (and frees it).
fn strings(e: Option<IEnumString>) -> Vec<String> {
    let mut out = vec![];
    let Some(e) = e else { return out };
    loop {
        let mut item = [PWSTR::null()];
        let mut got = 0u32;
        let hr = unsafe { e.Next(&mut item, Some(&mut got)) };
        if hr.is_err() || got == 0 || item[0].is_null() {
            break;
        }
        unsafe {
            if let Ok(s) = item[0].to_string() {
                out.push(s);
            }
            CoTaskMemFree(Some(item[0].0 as *const _));
        }
        if out.len() > 200 {
            break;
        }
    }
    out
}

fn hebrew(c: char) -> bool {
    ('\u{0590}'..='\u{05FF}').contains(&c) || ('\u{FB1D}'..='\u{FB4F}').contains(&c)
}

impl Speller {
    fn checker(&self, word: &str) -> Option<&ISpellChecker> {
        if word.chars().any(hebrew) { self.he.as_ref() } else if word.chars().all(|c| c.is_ascii_alphabetic() || c == '\'') { self.en.as_ref() } else { None }
    }

    fn right(&mut self, word: &str) -> bool {
        let word = &word.replace('’', "'");
        if self.ignored.contains(word) {
            return true;
        }
        if let Some(&ok) = self.known.get(word) {
            return ok;
        }
        let ok = match self.checker(word) {
            // a word the checker can't judge (another language) counts as right
            None => true,
            Some(c) => unsafe {
                match c.Check(&HSTRING::from(word)) {
                    Ok(errs) => {
                        let mut e = None;
                        errs.Next(&mut e).is_err() || e.is_none()
                    }
                    Err(_) => true,
                }
            },
        };
        if self.known.len() > 20_000 {
            self.known.clear();
        }
        self.known.insert(word.to_string(), ok);
        ok
    }
}

/// Whether there's a spell checker at all.
pub fn available() -> bool {
    with(|s| s.en.is_some() || s.he.is_some())
}

fn word_char(c: char) -> bool {
    c.is_alphabetic()
}

/// Joiners inside a word: don't, צה"ל, ג'ירפה.
fn joiner(c: char) -> bool {
    matches!(c, '\'' | '’' | '"' | '״' | '׳')
}

/// The words of `text` worth checking, as char ranges: no web or mail addresses, nothing with
/// digits, no ALL-CAPS or MixedCase names, nothing a letter long.
fn words(text: &str) -> Vec<(usize, usize)> {
    let c: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        // one chunk between spaces
        let start = i;
        while i < c.len() && !c[i].is_whitespace() {
            i += 1;
        }
        let chunk: String = c[start..i].iter().collect();
        let low = chunk.to_ascii_lowercase();
        let dotted = c[start..i].windows(3).any(|w| w[0].is_alphanumeric() && w[1] == '.' && w[2].is_alphanumeric());
        if low.contains('@') || low.contains("://") || low.starts_with("www.") || dotted || chunk.contains('\\') || chunk.contains('/') && !chunk.chars().any(hebrew) {
            continue;
        }
        let mut k = start;
        while k < i {
            if !word_char(c[k]) {
                k += 1;
                continue;
            }
            let ws = k;
            while k < i && (word_char(c[k]) || joiner(c[k]) && k + 1 < i && word_char(c[k + 1]) && ws < k) {
                k += 1;
            }
            let w = &c[ws..k];
            let touches_digit = ws > start && c[ws - 1].is_ascii_digit() || k < i && c[k].is_ascii_digit();
            let caps = w.iter().skip(1).any(|ch| ch.is_uppercase());
            if w.len() >= 2 && !touches_digit && !caps {
                out.push((ws, k));
            }
        }
    }
    out
}

/// Misspelled words in these parts of `text`, as char ranges. The word the cursor is in (still
/// being typed) isn't marked.
pub fn misspelled(text: &str, parts: &[(usize, usize)], cursor: Option<usize>) -> Vec<(usize, usize)> {
    let ws = words(text);
    let c: Vec<char> = text.chars().collect();
    with(|s| {
        if s.en.is_none() && s.he.is_none() {
            return vec![];
        }
        ws.into_iter()
            .filter(|&(a, b)| parts.iter().any(|p| p.0 <= a && b <= p.1) && !cursor.is_some_and(|k| (a..=b).contains(&k)))
            .filter(|&(a, b)| {
                let w: String = c[a..b].iter().collect();
                !s.right(&w)
            })
            .collect()
    })
}

/// The word at char `idx` (or just before it), if it's misspelled.
pub fn wrong_word_at(text: &str, idx: usize) -> Option<(usize, usize, String)> {
    let (a, b) = words(text).into_iter().find(|&(a, b)| (a..=b).contains(&idx))?;
    let w: String = text.chars().skip(a).take(b - a).collect();
    with(|s| !s.right(&w)).then_some((a, b, w))
}

/// Up to five spellings Windows suggests.
pub fn suggestions(word: &str) -> Vec<String> {
    with(|s| {
        let word = &word.replace('’', "'");
        let Some(c) = s.checker(word) else { return vec![] };
        let mut v = strings(unsafe { c.Suggest(&HSTRING::from(word.as_str())) }.ok());
        v.retain(|x| x != word);
        v.truncate(5);
        v
    })
}

/// Adds the word to Windows' dictionary (Edge and Word share it).
pub fn add(word: &str) {
    with(|s| {
        let word = word.replace('’', "'");
        if let Some(c) = s.checker(&word) {
            let _ = unsafe { c.Add(&HSTRING::from(word.as_str())) };
        }
        s.known.insert(word, true);
    });
}

/// Stops marking the word until the app is closed.
pub fn ignore(word: &str) {
    with(|s| {
        s.ignored.insert(word.replace('’', "'"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_skip_addresses_and_codes() {
        let t = "Helo wrold, see www.example.com or me@x.com, code A1B2 and NASA and iPhone don't";
        let ws: Vec<String> = words(t).iter().map(|&(a, b)| t.chars().skip(a).take(b - a).collect()).collect();
        assert_eq!(ws, vec!["Helo", "wrold", "see", "or", "code", "and", "and", "don't"]);
        let h = "שלום עולם צה\"ל";
        let ws: Vec<String> = words(h).iter().map(|&(a, b)| h.chars().skip(a).take(b - a).collect()).collect();
        assert_eq!(ws, vec!["שלום", "עולם", "צה\"ל"]);
    }

    /// Needs Windows' English spell checker (there on every English Windows).
    #[test]
    fn finds_typos() {
        if !available() {
            return;
        }
        let t = "This sentense has a typo";
        let bad = misspelled(t, &[(0, usize::MAX)], None);
        let w: Vec<String> = bad.iter().map(|&(a, b)| t.chars().skip(a).take(b - a).collect()).collect();
        assert_eq!(w, vec!["sentense"]);
        // not while it's being typed
        assert!(misspelled("a sentense", &[(0, usize::MAX)], Some(10)).is_empty());
        // only what's asked about
        assert_eq!(misspelled("sentense wrold sentense", &[(0, 3), (9, 14)], None), [(9, 14)]);
        assert!(suggestions("sentense").iter().any(|s| s == "sentence"));
        eprintln!("hebrew: {}", with(|s| s.he.is_some()));
    }
}
