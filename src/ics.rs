//! Reading the calendar part of a mail (iCalendar, RFC 5545/5546: what Google Calendar, Outlook,
//! Teams, Zoom and the like send), and writing the answer to an invitation.

use crate::model::Address;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Time {
    /// all day
    Day(NaiveDate),
    At(DateTime<Local>),
}

impl Time {
    pub fn day(&self) -> NaiveDate {
        match self {
            Time::Day(d) => *d,
            Time::At(t) => t.date_naive(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guest {
    pub who: Address,
    /// PARTSTAT: NEEDS-ACTION, ACCEPTED, DECLINED, TENTATIVE…
    pub answer: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// an invitation (or a change to one)
    Invitation,
    Cancelled,
    /// a guest's answer, a proposal for another time
    Answer,
    /// just an event: a ticket, a booking
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Answer {
    Yes,
    No,
    Maybe,
}

impl Answer {
    pub const ALL: [Answer; 3] = [Answer::Yes, Answer::No, Answer::Maybe];

    pub fn name(self) -> &'static str {
        match self {
            Answer::Yes => "Yes",
            Answer::No => "No",
            Answer::Maybe => "Maybe",
        }
    }

    /// The way iCalendar says it.
    pub fn partstat(self) -> &'static str {
        match self {
            Answer::Yes => "ACCEPTED",
            Answer::No => "DECLINED",
            Answer::Maybe => "TENTATIVE",
        }
    }

    /// From that, or the way Google Calendar says it.
    pub fn read(s: &str) -> Option<Answer> {
        match s.to_ascii_lowercase().as_str() {
            "accepted" => Some(Answer::Yes),
            "declined" => Some(Answer::No),
            "tentative" => Some(Answer::Maybe),
            _ => None,
        }
    }

    pub fn google(self) -> &'static str {
        match self {
            Answer::Yes => "accepted",
            Answer::No => "declined",
            Answer::Maybe => "tentative",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub uid: String,
    pub title: String,
    pub place: String,
    pub text: String,
    pub start: Time,
    pub end: Time,
    /// an IANA time zone name (what a repeating event repeats in)
    pub zone: String,
    /// RRULE, EXDATE and RDATE lines, as Google takes them
    pub repeats: Vec<String>,
    pub organizer: Option<Address>,
    pub guests: Vec<Guest>,
    /// where an online meeting is joined
    pub link: Option<String>,
    /// the one occurrence of a repeating event that this is about
    pub occurrence: Option<Time>,
    pub sequence: u32,
    /// lines an answer has to repeat, and the time zones they need
    echo: Vec<String>,
    zones: String,
}

/// One line taken apart: `NAME;PARAM=x;PARAM="y":value`.
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn read(s: &str) -> Option<Line> {
        let (mut quoted, mut cuts, mut end) = (false, vec![], None);
        for (i, c) in s.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' if !quoted => cuts.push(i),
                ':' if !quoted => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let end = end?;
        let name = &s[..cuts.first().copied().unwrap_or(end)];
        // ("group.NAME" is allowed, but nobody writes it)
        let mut params = vec![];
        for (k, from) in cuts.iter().enumerate() {
            let p = &s[from + 1..cuts.get(k + 1).copied().unwrap_or(end)];
            let (a, b) = p.split_once('=').unwrap_or((p, ""));
            params.push((a.trim().to_ascii_uppercase(), b.trim().trim_matches('"').to_string()));
        }
        Some(Line { name: name.trim().to_ascii_uppercase(), params, value: s[end + 1..].to_string() })
    }

    fn param(&self, name: &str) -> &str {
        self.params.iter().find(|p| p.0 == name).map_or("", |p| p.1.as_str())
    }

    /// The text of a TEXT value.
    fn text(&self) -> String {
        let mut out = String::with_capacity(self.value.len());
        let mut it = self.value.chars();
        while let Some(c) = it.next() {
            match c {
                '\\' => match it.next() {
                    Some('n' | 'N') => out.push('\n'),
                    Some(o) => out.push(o),
                    None => {}
                },
                c => out.push(c),
            }
        }
        out.trim().to_string()
    }

    fn person(&self) -> Address {
        let v = self.value.trim();
        let email = v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(v, |_| &v[7..]).trim();
        // (some write the address here and something internal as the value)
        let email = if email.contains('@') { email } else { self.param("EMAIL") };
        let name = self.param("CN").trim();
        Address { name: if name.eq_ignore_ascii_case(email) { String::new() } else { name.to_string() }, email: email.to_string() }
    }
}

/// Long lines are folded: the next one starts with a space. (Before decoding, since some
/// programs cut in the middle of a letter.)
pub fn unfold(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let end = if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
            2
        } else if b[i] == b'\n' {
            1
        } else {
            0
        };
        match (end, b.get(i + end)) {
            (0, _) => {
                out.push(b[i]);
                i += 1;
            }
            (_, Some(b' ' | b'\t')) => i += end + 1,
            _ => {
                out.push(b'\n');
                i += end;
            }
        }
    }
    out
}

// ------------------------------------------------------------------ time zones

/// A time zone as the mail itself describes it (VTIMEZONE).
#[derive(Default)]
struct Zone {
    id: String,
    parts: Vec<Part>,
}

/// From when on which offset (seconds) holds, and how that repeats.
#[derive(Default)]
struct Part {
    start: Option<NaiveDateTime>,
    from: i64,
    to: i64,
    rule: String,
    dates: Vec<NaiveDateTime>,
}

fn stamp(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.trim().trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

fn rule_part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').find_map(|p| p.split_once('=').filter(|k| k.0.trim().eq_ignore_ascii_case(name)).map(|k| k.1.trim()))
}

/// "2SU", "-1FR", "MO"
fn nth_day(s: &str) -> Option<(i32, Weekday)> {
    let at = s.len().checked_sub(2)?;
    let (n, d) = (s.get(..at)?, s.get(at..)?);
    Some((if n.is_empty() { 0 } else { n.parse().ok()? }, weekday(d)?))
}

impl Part {
    /// The day in this year on which it starts.
    fn day_in(&self, year: i32) -> Option<NaiveDate> {
        let start = self.start?;
        let month: u32 = rule_part(&self.rule, "BYMONTH").and_then(|m| m.parse().ok()).unwrap_or(start.month());
        let days: Vec<NaiveDate> = (1..=31).filter_map(|d| NaiveDate::from_ymd_opt(year, month, d)).collect();
        let on: Vec<i32> = rule_part(&self.rule, "BYMONTHDAY").map(|l| l.split(',').filter_map(|d| d.parse().ok()).collect()).unwrap_or_default();
        let Some((n, wd)) = rule_part(&self.rule, "BYDAY").and_then(nth_day) else {
            let day = on.first().copied().unwrap_or(start.day() as i32);
            return days.get(if day < 0 { days.len() as i32 + day } else { day - 1 } as usize).copied();
        };
        let fit: Vec<NaiveDate> = days.into_iter().filter(|d| d.weekday() == wd && (on.is_empty() || on.contains(&(d.day() as i32)))).collect();
        match n {
            0 => fit.first().copied(),
            n if n < 0 => fit.len().checked_sub(n.unsigned_abs() as usize).map(|i| fit[i]),
            n => fit.get(n as usize - 1).copied(),
        }
    }

    /// When it started last before this time of the clock.
    fn since(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let start = self.start?;
        let until = rule_part(&self.rule, "UNTIL").and_then(|u| stamp(u).or_else(|| Some(NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok()?.and_hms_opt(23, 59, 59)?)));
        let yearly = (!self.rule.is_empty()).then(|| [t.year(), t.year() - 1].into_iter().filter_map(|y| Some(self.day_in(y)?.and_time(start.time())))).into_iter().flatten().filter(|d| *d >= start && until.is_none_or(|u| *d <= u + Duration::days(1)));
        self.dates.iter().copied().chain([start]).chain(yearly).filter(|d| *d <= t).max()
    }
}

impl Zone {
    fn offset(&self, t: NaiveDateTime) -> Option<i64> {
        let last = self.parts.iter().filter_map(|p| Some((p.since(t)?, p.to))).max_by_key(|x| x.0);
        last.map(|x| x.1).or(self.parts.first().map(|p| p.from))
    }
}

fn offset(s: &str) -> i64 {
    let s = s.trim();
    let (sign, d) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.trim_start_matches('+')),
    };
    let n = |a: usize| d.get(a..a + 2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    sign * (n(0) * 3600 + n(2) * 60 + n(4))
}

/// Windows knows the world's time zones too (its copy of ICU, kept up to date by its updates).
mod icu {
    use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Timelike, Utc};
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    struct Icu {
        open: unsafe extern "C" fn(*const u16, i32, *const u8, i32, *mut i32) -> *mut c_void,
        canonical: unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, *mut i32) -> i32,
        windows: unsafe extern "C" fn(*const u16, i32, *const u8, *mut u16, i32, *mut i32) -> i32,
        set: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, i32, i32, *mut i32),
        millis: unsafe extern "C" fn(*const c_void, *mut i32) -> f64,
        close: unsafe extern "C" fn(*mut c_void),
    }

    fn icu() -> Option<&'static Icu> {
        static ICU: OnceLock<Option<Icu>> = OnceLock::new();
        ICU.get_or_init(|| unsafe {
            let name: Vec<u16> = "icu.dll\0".encode_utf16().collect();
            let lib = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if lib.is_null() {
                return None;
            }
            macro_rules! get {
                ($n:literal) => {
                    std::mem::transmute(GetProcAddress(lib, $n.as_ptr())?)
                };
            }
            Some(Icu {
                open: get!(b"ucal_open\0"),
                canonical: get!(b"ucal_getCanonicalTimeZoneID\0"),
                windows: get!(b"ucal_getTimeZoneIDForWindowsID\0"),
                set: get!(b"ucal_setDateTime\0"),
                millis: get!(b"ucal_getMillis\0"),
                close: get!(b"ucal_close\0"),
            })
        })
        .as_ref()
    }

    /// The IANA name of a time zone, from that or from Windows' name for it.
    pub fn name(zone: &str) -> Option<String> {
        let icu = icu()?;
        let z: Vec<u16> = zone.encode_utf16().collect();
        let mut buf = [0u16; 128];
        unsafe {
            let (mut err, mut known) = (0, 0i8);
            let n = (icu.canonical)(z.as_ptr(), z.len() as i32, buf.as_mut_ptr(), buf.len() as i32, &mut known, &mut err);
            // ("GMT+2" is a zone to ICU, but not one of the world's)
            if err <= 0 && known != 0 && n > 0 && n as usize <= buf.len() {
                return Some(if zone.contains('/') { zone.to_string() } else { String::from_utf16_lossy(&buf[..n as usize]) });
            }
            let mut err = 0;
            let n = (icu.windows)(z.as_ptr(), z.len() as i32, std::ptr::null(), buf.as_mut_ptr(), buf.len() as i32, &mut err);
            (err <= 0 && n > 0 && n as usize <= buf.len()).then(|| String::from_utf16_lossy(&buf[..n as usize]))
        }
    }

    /// When a clock in that zone (its IANA name) shows this time.
    pub fn instant(zone: &str, t: NaiveDateTime) -> Option<DateTime<Utc>> {
        let icu = icu()?;
        let z: Vec<u16> = zone.encode_utf16().collect();
        unsafe {
            let mut err = 0;
            let cal = (icu.open)(z.as_ptr(), z.len() as i32, b"en_US\0".as_ptr(), 0, &mut err);
            if cal.is_null() || err > 0 {
                return None;
            }
            (icu.set)(cal, t.year(), t.month0() as i32, t.day() as i32, t.hour() as i32, t.minute() as i32, t.second() as i32, &mut err);
            let ms = (icu.millis)(cal, &mut err);
            (icu.close)(cal);
            // (the thousandths are this moment's)
            (err <= 0).then(|| Utc.timestamp_opt((ms / 1000.0).floor() as i64, 0).single())?
        }
    }
}

/// The IANA name in a TZID ("/citadel.org/20210210_1/Europe/London" and the like have it at the
/// end), if it's one that is known.
fn zone_name(id: &str) -> Option<String> {
    let id = id.trim().trim_matches('/');
    icu::name(id).or_else(|| {
        let parts: Vec<&str> = id.split('/').collect();
        (1..parts.len()).find_map(|i| icu::name(&parts[i..].join("/")))
    })
}

/// A point in time, and the IANA name of the time zone it was given in (if that's known).
fn time(l: &Line, zones: &[Zone]) -> Option<(Time, String)> {
    let v = l.value.trim();
    if l.param("VALUE").eq_ignore_ascii_case("DATE") || v.len() == 8 {
        return Some((Time::Day(NaiveDate::parse_from_str(v.get(..8)?, "%Y%m%d").ok()?), String::new()));
    }
    // (without seconds: seen in the wild)
    let t = stamp(v).or_else(|| NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M").ok())?;
    let at = |t: DateTime<Utc>| Time::At(t.with_timezone(&Local));
    if v.ends_with('Z') {
        return Some((at(Utc.from_utc_datetime(&t)), "UTC".into()));
    }
    let id = l.param("TZID");
    if !id.is_empty() {
        if let Some(name) = zone_name(id) {
            if let Some(i) = icu::instant(&name, t) {
                return Some((at(i), name));
            }
        }
        if let Some(o) = zones.iter().find(|z| z.id == id).and_then(|z| z.offset(t)) {
            return Some((at(Utc.from_utc_datetime(&(t - Duration::seconds(o)))), String::new()));
        }
    }
    // no zone: whatever the clock here shows
    Some((Time::At(Local.from_local_datetime(&t).earliest()?), String::new()))
}

/// "PT1H30M", "P1D", "P1W"
fn duration(v: &str) -> Option<Duration> {
    let v = v.trim().trim_start_matches('+').strip_prefix('P')?;
    let (mut total, mut num, mut in_time) = (0i64, String::new(), false);
    for c in v.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (c, in_time) {
                    ('W', _) => 7 * 86400,
                    ('D', _) => 86400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    Some(Duration::seconds(total))
}

// ------------------------------------------------------------------ the event

/// Where a meeting is joined, if this text has such a link.
fn meeting_link(s: &str) -> Option<String> {
    const AT: [&str; 14] = ["meet.google.com/", "teams.microsoft.com/l/meetup-join", "teams.microsoft.com/meet", "teams.live.com/meet", "zoom.us/j/", "zoom.us/my/", "zoom.us/w/", "zoomgov.com/j/", "webex.com/", "whereby.com/", "meet.jit.si/", "gotomeeting.com/join", "meet.goto.com/", "chime.aws/"];
    let mut rest = s;
    while let Some(p) = rest.find("https://") {
        rest = &rest[p..];
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']')).unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';']);
        if AT.iter().any(|a| url.contains(a)) {
            return Some(url.to_string());
        }
        rest = &rest[end.max(8)..];
    }
    None
}

pub fn is_link(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://")) && !s.trim().contains(char::is_whitespace)
}

/// The first event in a calendar file (an unfolded one).
pub fn parse(text: &str) -> Option<Event> {
    let mut zones: Vec<Zone> = vec![];
    let mut raw_zones = String::new();
    let mut method = String::new();
    let mut events: Vec<Vec<(Line, &str)>> = vec![];
    // the blocks we're in
    let mut at: Vec<String> = vec![];
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        let Some(l) = Line::read(raw) else { continue };
        let inside = |b: &str| at.iter().any(|x| x == b);
        if inside("VTIMEZONE") || l.name == "BEGIN" && l.value.trim().eq_ignore_ascii_case("VTIMEZONE") {
            raw_zones += raw;
            raw_zones.push('\n');
        }
        match l.name.as_str() {
            "BEGIN" => {
                let what = l.value.trim().to_ascii_uppercase();
                match what.as_str() {
                    "VEVENT" => events.push(vec![]),
                    "VTIMEZONE" => zones.push(Zone::default()),
                    "STANDARD" | "DAYLIGHT" => {
                        if let Some(z) = zones.last_mut() {
                            z.parts.push(Part::default());
                        }
                    }
                    _ => {}
                }
                at.push(what);
            }
            "END" => {
                let what = l.value.trim().to_ascii_uppercase();
                if let Some(i) = at.iter().rposition(|x| *x == what) {
                    at.truncate(i);
                }
            }
            _ => match at.last().map(String::as_str) {
                Some("VCALENDAR") if l.name == "METHOD" => method = l.value.trim().to_ascii_uppercase(),
                Some("VEVENT") => {
                    if let Some(e) = events.last_mut() {
                        e.push((l, raw));
                    }
                }
                Some("VTIMEZONE") if l.name == "TZID" => {
                    if let Some(z) = zones.last_mut() {
                        z.id = l.value.trim().to_string();
                    }
                }
                Some("STANDARD" | "DAYLIGHT") => {
                    if let Some(p) = zones.last_mut().and_then(|z| z.parts.last_mut()) {
                        match l.name.as_str() {
                            "DTSTART" => p.start = stamp(&l.value),
                            "TZOFFSETFROM" => p.from = offset(&l.value),
                            "TZOFFSETTO" => p.to = offset(&l.value),
                            "RRULE" => p.rule = l.value.trim().to_ascii_uppercase(),
                            "RDATE" => p.dates.extend(l.value.split(',').filter_map(stamp)),
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
        }
    }
    // (a series, and then its exceptions)
    let i = events.iter().position(|e| !e.iter().any(|(l, _)| l.name == "RECURRENCE-ID")).unwrap_or(0);
    let e = events.get(i)?;
    let get = |n: &str| e.iter().find(|(l, _)| l.name == n).map(|x| &x.0);
    let text = |n: &str| get(n).map(Line::text).unwrap_or_default();
    let (start, zone) = time(get("DTSTART")?, &zones)?;
    let length = get("DURATION").and_then(|l| duration(&l.value));
    let end = get("DTEND").and_then(|l| time(l, &zones)).map(|t| t.0);
    let end = end.unwrap_or(match (start, length) {
        (Time::Day(d), l) => Time::Day(d + Duration::days(l.map_or(1, |l| l.num_days().max(1)))),
        (Time::At(t), l) => Time::At(t + l.unwrap_or_default()),
    });
    let cancelled = method == "CANCEL" || text("STATUS").eq_ignore_ascii_case("CANCELLED");
    let organizer = get("ORGANIZER").map(Line::person).filter(|a| !a.email.is_empty());
    let kind = match method.as_str() {
        _ if cancelled => Kind::Cancelled,
        "REQUEST" | "ADD" if organizer.is_some() => Kind::Invitation,
        "REPLY" | "COUNTER" | "DECLINECOUNTER" | "REFRESH" => Kind::Answer,
        _ => Kind::Event,
    };
    let mut guests: Vec<Guest> = vec![];
    for (l, _) in e.iter().filter(|(l, _)| l.name == "ATTENDEE" && !matches!(l.param("CUTYPE").to_ascii_uppercase().as_str(), "RESOURCE" | "ROOM")) {
        let who = l.person();
        if !who.email.is_empty() && !guests.iter().any(|g| g.who.is(&who.email)) {
            guests.push(Guest { who, answer: l.param("PARTSTAT").to_ascii_uppercase() });
        }
    }
    let place = text("LOCATION");
    let about = text("DESCRIPTION");
    let given = ["X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "CONFERENCE"].iter().map(|n| text(n)).find(|u| is_link(u));
    let link = given.or_else(|| meeting_link(&place)).or_else(|| meeting_link(&about)).or_else(|| is_link(&place).then(|| place.clone()));
    Some(Event {
        kind,
        uid: get("UID").map(|l| l.value.trim().to_string()).unwrap_or_default(),
        title: text("SUMMARY"),
        place,
        text: about,
        start,
        end,
        zone,
        repeats: e.iter().filter(|(l, _)| matches!(l.name.as_str(), "RRULE" | "EXDATE" | "RDATE")).map(|x| x.1.trim().to_string()).collect(),
        organizer,
        guests,
        link,
        occurrence: get("RECURRENCE-ID").and_then(|l| time(l, &zones)).map(|t| t.0),
        sequence: get("SEQUENCE").and_then(|l| l.value.trim().parse().ok()).unwrap_or(0),
        echo: e.iter().filter(|(l, _)| matches!(l.name.as_str(), "DTSTART" | "DTEND" | "DURATION" | "RECURRENCE-ID" | "SEQUENCE" | "SUMMARY" | "LOCATION" | "ORGANIZER")).map(|x| x.1.to_string()).collect(),
        zones: raw_zones,
    })
}

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

impl Event {
    /// "Today • 5:15 PM – 5:45 PM"
    pub fn when(&self, today: NaiveDate) -> String {
        let near = |d: NaiveDate| match (d - today).num_days() {
            0 => "Today".to_string(),
            1 => "Tomorrow".into(),
            -1 => "Yesterday".into(),
            _ if d.year() == today.year() => d.format("%a, %b %-d").to_string(),
            _ => d.format("%a, %b %-d, %Y").to_string(),
        };
        let clock = |t: &DateTime<Local>| t.format("%-I:%M %p").to_string();
        let s = match (self.start, self.end) {
            // (the end of a day-long event is the day after it)
            (Time::Day(a), b) => {
                let b = match b {
                    Time::Day(b) => (b - Duration::days(1)).max(a),
                    Time::At(b) => b.date_naive().max(a),
                };
                if a == b { near(a) } else { format!("{} – {}", near(a), near(b)) }
            }
            (Time::At(a), Time::At(b)) if a == b => format!("{} • {}", near(a.date_naive()), clock(&a)),
            // (up to midnight is still that day)
            (Time::At(a), Time::At(b)) if a.date_naive() == (b - Duration::seconds(1)).date_naive() => format!("{} • {} – {}", near(a.date_naive()), clock(&a), clock(&b)),
            (Time::At(a), Time::At(b)) => format!("{}, {} – {}, {}", near(a.date_naive()), clock(&a), near(b.date_naive()), clock(&b)),
            (Time::At(a), Time::Day(b)) => format!("{}, {} – {}", near(a.date_naive()), clock(&a), near(b)),
        };
        match self.repeat() {
            Some(r) => format!("{s} • {r}"),
            None => s,
        }
    }

    /// "Weekly on Monday"
    pub fn repeat(&self) -> Option<String> {
        let rule = self.repeats.iter().find_map(|l| l.strip_prefix("RRULE:"))?.to_ascii_uppercase();
        let part = |n: &str| rule_part(&rule, n);
        let n: u32 = part("INTERVAL").and_then(|x| x.parse().ok()).unwrap_or(1);
        let every = |one: &str, many: &str| if n <= 1 { one.to_string() } else { format!("Every {n} {many}") };
        let days: Vec<(i32, Weekday)> = part("BYDAY").map(|d| d.split(',').filter_map(nth_day).collect()).unwrap_or_default();
        let name = |w: Weekday| DAYS[w.num_days_from_monday() as usize];
        let first = self.start.day();
        let mut s = match part("FREQ")? {
            "DAILY" => every("Daily", "days"),
            "WEEKLY" => {
                let mut on: Vec<Weekday> = days.iter().map(|d| d.1).collect();
                if on.is_empty() {
                    on.push(first.weekday());
                }
                on.sort_by_key(|w| w.num_days_from_sunday());
                if n <= 1 && on.len() == 5 && !on.contains(&Weekday::Sat) && !on.contains(&Weekday::Sun) {
                    "Every weekday (Monday to Friday)".to_string()
                } else {
                    format!("{} on {}", every("Weekly", "weeks"), on.into_iter().map(name).collect::<Vec<_>>().join(", "))
                }
            }
            "MONTHLY" => match days.first().filter(|d| d.0 != 0) {
                Some((k, w)) => format!("{} on the {} {}", every("Monthly", "months"), match k { 1 => "first", 2 => "second", 3 => "third", 4 => "fourth", 5 => "fifth", _ => "last" }, name(*w)),
                None => format!("{} on day {}", every("Monthly", "months"), part("BYMONTHDAY").unwrap_or(&first.day().to_string())),
            },
            "YEARLY" => format!("{} on {}", every("Annually", "years"), first.format("%B %-d")),
            _ => return None,
        };
        if let Some(k) = part("COUNT") {
            s += &format!(", {k} times");
        } else if let Some(u) = part("UNTIL") {
            let d = stamp(u).map(|t| Utc.from_utc_datetime(&t).with_timezone(&Local).date_naive()).or_else(|| NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok());
            if let Some(d) = d {
                s += &format!(", until {}", d.format("%b %-d, %Y"));
            }
        }
        Some(s)
    }

    /// Names one occurrence, or the whole series: what an answer here is remembered by.
    pub fn key(&self) -> String {
        match self.occurrence {
            Some(Time::Day(d)) => format!("{}#{d}", self.uid),
            Some(Time::At(t)) => format!("{}#{}", self.uid, t.timestamp()),
            None => self.uid.clone(),
        }
    }

    /// The answer as a calendar file, to be mailed to the organizer.
    pub fn reply(&self, me: &Address, a: Answer) -> String {
        let quote = |s: &str| s.replace(['"', '\r', '\n'], "'");
        let mut lines: Vec<String> = ["BEGIN:VCALENDAR", "PRODID:-//gmail-rs//Calendar reply//EN", "VERSION:2.0", "CALSCALE:GREGORIAN", "METHOD:REPLY"].map(String::from).to_vec();
        lines.extend(self.zones.lines().map(String::from));
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}", self.uid));
        lines.extend(self.echo.iter().cloned());
        lines.push(format!("DTSTAMP:{}", Utc::now().format("%Y%m%dT%H%M%SZ")));
        let name = if me.name.is_empty() { &me.email } else { &me.name };
        lines.push(format!("ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT={};CN=\"{}\":mailto:{}", a.partstat(), quote(name), me.email));
        lines.extend(["STATUS:CONFIRMED", "END:VEVENT", "END:VCALENDAR"].map(String::from));
        lines.iter().map(|l| fold(l)).collect()
    }
}

/// A line of at most 75 bytes, continued on the next ones.
fn fold(l: &str) -> String {
    let (mut out, mut used) = (String::with_capacity(l.len() + 8), 0);
    for c in l.chars() {
        if used + c.len_utf8() > 74 {
            out += "\r\n ";
            used = 1;
        }
        out.push(c);
        used += c.len_utf8();
    }
    out + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> Time {
        Time::At(DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Local))
    }

    fn read(s: &str) -> Event {
        let text = s.replace('\n', "\r\n");
        parse(&String::from_utf8(unfold(text.as_bytes())).unwrap()).unwrap()
    }

    const GOOGLE: &str = "BEGIN:VCALENDAR
PRODID:-//Google Inc//Google Calendar 70.9054//EN
VERSION:2.0
CALSCALE:GREGORIAN
METHOD:REQUEST
BEGIN:VEVENT
DTSTART:20270108T110000Z
DTEND:20270108T113000Z
DTSTAMP:20261224T100000Z
ORGANIZER;CN=Maya Cohen:mailto:maya.cohen@example.com
UID:abc123@google.com
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;RSVP=TRUE
 ;CN=Maya Cohen;X-NUM-GUESTS=0:mailto:maya.cohen@example.com
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=
 TRUE;CN=dana@example.com;X-NUM-GUESTS=0:mailto:dana@example.com
ATTENDEE;CUTYPE=RESOURCE;PARTSTAT=ACCEPTED;CN=Room 4:mailto:room4@resource.example.com
X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij
DESCRIPTION:Agenda:\\n1. Trail\\, food\\n2. Tents
LOCATION:12 Oak St\\, Springfield
SEQUENCE:2
STATUS:CONFIRMED
SUMMARY:Hike planning: \\\"part 2\\\"
TRANSP:OPAQUE
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:This is an event reminder
TRIGGER:-P0DT0H10M0S
END:VALARM
END:VEVENT
END:VCALENDAR
";

    #[test]
    fn an_invitation_from_google() {
        let e = read(GOOGLE);
        assert_eq!(e.kind, Kind::Invitation);
        assert_eq!((e.start, e.end), (utc("2027-01-08T11:00:00Z"), utc("2027-01-08T11:30:00Z")));
        assert_eq!((e.uid.as_str(), e.sequence, e.occurrence), ("abc123@google.com", 2, None));
        assert_eq!(e.title, "Hike planning: \"part 2\"");
        assert_eq!(e.place, "12 Oak St, Springfield");
        assert_eq!(e.text, "Agenda:\n1. Trail, food\n2. Tents");
        assert_eq!(e.link.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert_eq!(e.organizer.as_ref().unwrap().name, "Maya Cohen");
        let who: Vec<_> = e.guests.iter().map(|g| (g.who.name.as_str(), g.who.email.as_str(), g.answer.as_str())).collect();
        assert_eq!(who, [("Maya Cohen", "maya.cohen@example.com", "ACCEPTED"), ("", "dana@example.com", "NEEDS-ACTION")], "the room isn't a guest");
    }

    #[test]
    fn time_zones() {
        let at = |head: &str, zones: &str| read(&format!("BEGIN:VCALENDAR\nMETHOD:REQUEST\n{zones}BEGIN:VEVENT\nUID:1\nORGANIZER:MAILTO:a@example.com\n{head}\nSUMMARY:x\nEND:VEVENT\nEND:VCALENDAR\n"));
        // the names of the world's time zones, and Windows' names for them (Outlook, Teams)
        for (zone, winter, summer) in [("America/New_York", "14:00", "13:00"), ("Eastern Standard Time", "14:00", "13:00"), ("Israel Standard Time", "07:00", "06:00"), ("Asia/Jerusalem", "07:00", "06:00"), ("/citadel.org/20210210_1/Europe/London", "09:00", "08:00"), ("UTC", "09:00", "09:00")] {
            let e = at(&format!("DTSTART;TZID={zone}:20270108T090000\nDTEND;TZID={zone}:20270108T093000"), "");
            assert_eq!(e.start, utc(&format!("2027-01-08T{winter}:00Z")), "{zone} in winter");
            let e = at(&format!("DTSTART;TZID=\"{zone}\":20270708T090000\nDURATION:PT1H30M"), "");
            assert_eq!(e.start, utc(&format!("2027-07-08T{summer}:00Z")), "{zone} in summer");
            assert_eq!((e.end.day(), e.zone.contains("Standard")), (e.start.day(), false));
        }
        // a zone only the mail itself knows
        let own = "BEGIN:VTIMEZONE
TZID:Customized Time Zone
BEGIN:STANDARD
DTSTART:16010101T020000
TZOFFSETFROM:+0300
TZOFFSETTO:+0200
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
TZOFFSETFROM:+0200
TZOFFSETTO:+0300
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1FR;BYMONTH=3
END:DAYLIGHT
END:VTIMEZONE
";
        for (day, want) in [("20270108", "2027-01-08T07:00:00Z"), ("20270325", "2027-03-25T07:00:00Z"), ("20270326", "2027-03-26T06:00:00Z"), ("20270708", "2027-07-08T06:00:00Z"), ("20271030", "2027-10-30T06:00:00Z"), ("20271031", "2027-10-31T07:00:00Z")] {
            assert_eq!(at(&format!("DTSTART;TZID=Customized Time Zone:{day}T090000"), own).start, utc(want), "{day}");
        }
        // no zone at all: the clock here
        let e = at("DTSTART:20270108T090000", "");
        assert_eq!(e.start, Time::At(Local.with_ymd_and_hms(2027, 1, 8, 9, 0, 0).unwrap()));
        assert_eq!(e.end, e.start);
        // days
        let e = at("DTSTART;VALUE=DATE:20270108\nDTEND;VALUE=DATE:20270111", "");
        assert_eq!((e.start, e.end), (Time::Day(NaiveDate::from_ymd_opt(2027, 1, 8).unwrap()), Time::Day(NaiveDate::from_ymd_opt(2027, 1, 11).unwrap())));
        assert_eq!(e.when(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()), "Fri, Jan 8, 2027 – Sun, Jan 10, 2027");
    }

    #[test]
    fn said_in_words() {
        let mut e = read(GOOGLE);
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let at = |d: NaiveDate, h, m| Time::At(Local.from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap()).unwrap());
        let d = day(2026, 12, 24);
        (e.start, e.end) = (at(d, 17, 15), at(d, 17, 45));
        assert_eq!(e.when(d), "Today • 5:15 PM – 5:45 PM");
        assert_eq!(e.when(day(2026, 12, 23)), "Tomorrow • 5:15 PM – 5:45 PM");
        assert_eq!(e.when(day(2026, 12, 20)), "Thu, Dec 24 • 5:15 PM – 5:45 PM");
        assert_eq!(e.when(day(2027, 1, 2)), "Thu, Dec 24, 2026 • 5:15 PM – 5:45 PM");
        e.end = at(day(2026, 12, 25), 0, 0);
        assert_eq!(e.when(d), "Today • 5:15 PM – 12:00 AM");
        e.end = at(day(2026, 12, 25), 9, 0);
        assert_eq!(e.when(d), "Today, 5:15 PM – Tomorrow, 9:00 AM");
        (e.start, e.end) = (Time::Day(d), Time::Day(day(2026, 12, 25)));
        assert_eq!(e.when(d), "Today");
        for (rule, want) in [
            ("FREQ=WEEKLY;BYDAY=TH", "Weekly on Thursday"),
            ("FREQ=WEEKLY", "Weekly on Thursday"),
            ("FREQ=WEEKLY;INTERVAL=2;BYDAY=TH,MO;COUNT=5", "Every 2 weeks on Monday, Thursday, 5 times"),
            ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;WKST=SU", "Every weekday (Monday to Friday)"),
            ("FREQ=DAILY;UNTIL=20270105", "Daily, until Jan 5, 2027"),
            ("FREQ=MONTHLY;BYDAY=-1FR", "Monthly on the last Friday"),
            ("FREQ=MONTHLY;BYMONTHDAY=24", "Monthly on day 24"),
            ("FREQ=YEARLY", "Annually on December 24"),
        ] {
            e.repeats = vec![format!("RRULE:{rule}")];
            assert_eq!(e.repeat().as_deref(), Some(want));
        }
        assert_eq!(e.when(d), "Today • Annually on December 24");
    }

    #[test]
    fn what_kind_it_is_and_where_to_join() {
        let ics = |method: &str, more: &str| format!("BEGIN:VCALENDAR\n{method}BEGIN:VEVENT\nUID:1\nDTSTART:20270108T110000Z\n{more}END:VEVENT\nEND:VCALENDAR\n");
        assert_eq!(read(&ics("METHOD:CANCEL\n", "")).kind, Kind::Cancelled);
        assert_eq!(read(&ics("METHOD:REQUEST\n", "ORGANIZER:mailto:a@example.com\nSTATUS:CANCELLED\n")).kind, Kind::Cancelled);
        assert_eq!(read(&ics("METHOD:REPLY\n", "")).kind, Kind::Answer);
        assert_eq!(read(&ics("METHOD:PUBLISH\n", "")).kind, Kind::Event);
        assert_eq!(read(&ics("", "")).kind, Kind::Event, "a file without a method");
        let link = |more: &str| read(&ics("", more)).link;
        assert_eq!(link("LOCATION:https://teams.live.com/meet/123?p=xyz\n").as_deref(), Some("https://teams.live.com/meet/123?p=xyz"));
        assert_eq!(link("LOCATION:Zoom\nDESCRIPTION:See https://example.com/a. Join: <https://us02web.zoom.us/j/123?pwd=a>\\nBye\n").as_deref(), Some("https://us02web.zoom.us/j/123?pwd=a"));
        assert_eq!(link("LOCATION:12 Oak St\nDESCRIPTION:https://example.com/agenda\n"), None);
        // a file without an event
        assert_eq!(parse("BEGIN:VCALENDAR\nBEGIN:VTODO\nSUMMARY:x\nEND:VTODO\nEND:VCALENDAR"), None);
        // the series comes first, whatever the order; a colon in a name
        let e = read("BEGIN:VCALENDAR\nMETHOD:REQUEST\nBEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20270115T110000Z\nDTSTART:20270115T120000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:1\nRRULE:FREQ=WEEKLY\nDTSTART:20270108T110000Z\nORGANIZER;CN=\"Doe: J; Jr\":mailto:j@example.com\nEND:VEVENT\nEND:VCALENDAR\n");
        assert_eq!((e.start, e.occurrence, e.organizer.unwrap().name.as_str()), (utc("2027-01-08T11:00:00Z"), None, "Doe: J; Jr"));
    }

    #[test]
    fn answering() {
        let zone = "BEGIN:VTIMEZONE\nTZID:X\nBEGIN:STANDARD\nDTSTART:19700101T000000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0200\nEND:STANDARD\nEND:VTIMEZONE\n";
        let e = read(&format!("BEGIN:VCALENDAR\nMETHOD:REQUEST\n{zone}BEGIN:VEVENT\nUID:77\nSEQUENCE:3\nSUMMARY:פגישה\\, חשובה\nORGANIZER;CN=Maya:mailto:maya@example.com\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:dana@example.com\nDTSTART;TZID=X:20270108T090000\nDTEND;TZID=X:20270108T100000\nRECURRENCE-ID;TZID=X:20270108T080000\nRRULE:FREQ=DAILY\nEND:VEVENT\nEND:VCALENDAR\n"));
        assert_eq!(e.start, utc("2027-01-08T07:00:00Z"));
        let me = Address { name: "Dana \"D\" Levi".into(), email: "dana@example.com".into() };
        let r = e.reply(&me, Answer::Maybe);
        assert!(r.lines().all(|l| l.len() <= 75) && r.ends_with("END:VCALENDAR\r\n"), "{r}");
        let back = parse(&String::from_utf8(unfold(r.as_bytes())).unwrap()).unwrap();
        assert_eq!((back.kind, back.uid.as_str(), back.sequence, back.title.as_str()), (Kind::Answer, "77", 3, "פגישה, חשובה"));
        assert_eq!((back.start, back.end, back.occurrence), (e.start, e.end, e.occurrence));
        assert_eq!(back.organizer, e.organizer);
        assert_eq!(back.guests, [Guest { who: Address { name: "Dana 'D' Levi".into(), email: "dana@example.com".into() }, answer: "TENTATIVE".into() }]);
        assert!(back.repeats.is_empty());
    }

    #[test]
    fn a_letter_cut_in_two() {
        // some programs fold after 75 bytes, wherever that is
        let title = "SUMMARY:שלום לכולם";
        let cut = title.len() - 3;
        let mut b = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20270108T110000Z\r\n".to_vec();
        b.extend(&title.as_bytes()[..cut]);
        b.extend(b"\r\n ");
        b.extend(&title.as_bytes()[cut..]);
        b.extend(b"\r\nEND:VEVENT\r\nEND:VCALENDAR");
        assert_eq!(parse(&String::from_utf8(unfold(&b)).unwrap()).unwrap().title, "שלום לכולם");
    }
}
