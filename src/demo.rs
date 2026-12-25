//! `gmail-rs --demo`: made-up accounts and mail, no Google account or network needed. Used for
//! screenshots and for testing the window.

use crate::config::AccountInfo;
use crate::mail::Folder;
use crate::model::*;

pub fn accounts() -> Vec<AccountInfo> {
    vec![
        AccountInfo { email: "alex.morgan@gmail.com".into(), name: "Alex Morgan".into(), ..Default::default() },
        AccountInfo { email: "alex@northwind.dev".into(), name: "Alex Morgan".into(), ..Default::default() },
        // a Hebrew account, for checking right-to-left and mixed text everywhere
        AccountInfo { email: "yotam.cohen@gmail.com".into(), name: "יותם כהן".into(), ..Default::default() },
    ]
    .into_iter()
    // GMAIL_DEMO_ACCOUNTS=10 adds more, for checking the account bar and switcher with many
    .chain(EXTRA.iter().take(std::env::var("GMAIL_DEMO_ACCOUNTS").ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0).saturating_sub(3)).map(|(e, n)| AccountInfo { email: e.to_string(), name: n.to_string(), ..Default::default() }))
    .collect()
}

const EXTRA: [(&str, &str); 9] = [
    ("alex.games@gmail.com", "Alex Games"),
    ("morgan.studio@gmail.com", "Morgan Studio"),
    ("alex.shop@gmail.com", "Alex Morgan"),
    ("hello@northwind.dev", "Northwind"),
    ("alex.school@gmail.com", "Alex M."),
    ("dana.levi@gmail.com", "דנה לוי"),
    ("alex.backup@gmail.com", "Alex Backup"),
    ("lists.alex@gmail.com", "Alex (lists)"),
    ("alex.old@gmail.com", "Alex Morgan"),
];

fn label(id: &str, name: &str, system: bool, unread: u32, total: u32, color: Option<(&str, &str)>) -> Label {
    Label {
        id: id.into(),
        name: name.into(),
        system,
        threads_unread: unread,
        threads_total: total,
        messages_total: total,
        color: color.map(|(a, b)| (a.into(), b.into())),
        list_visibility: "labelShow".into(),
        not_on_rows: false,
    }
}

pub fn labels(acct: usize) -> Vec<Label> {
    let k = if acct == 0 { 1 } else { 0 };
    vec![
        label(INBOX, "INBOX", true, 4 * k + 2, 1284, None),
        label(STARRED, "STARRED", true, 0, 12, None),
        label(SENT, "SENT", true, 0, 530, None),
        label(DRAFT, "DRAFT", true, 0, 2, None),
        label(IMPORTANT, "IMPORTANT", true, 1, 200, None),
        label(SPAM, "SPAM", true, 3, 14, None),
        label(TRASH, "TRASH", true, 0, 40, None),
        label(UNREAD, "UNREAD", true, 0, 0, None),
        label(CAT_PERSONAL, "CATEGORY_PERSONAL", true, 4, 800, None),
        label(CAT_SOCIAL, "CATEGORY_SOCIAL", true, 2, 80, None),
        label(CAT_PROMOTIONS, "CATEGORY_PROMOTIONS", true, 9, 300, None),
        label(CAT_UPDATES, "CATEGORY_UPDATES", true, 5, 100, None),
        label(CAT_FORUMS, "CATEGORY_FORUMS", true, 0, 4, None),
        label("Label_1", "Travel", false, 0, 9, Some(("#16a766", "#ffffff"))),
        label("Label_2", "Receipts", false, 1, 40, Some(("#4a86e8", "#ffffff"))),
        label("Label_3", "Family", false, 0, 22, Some(("#f691b3", "#000000"))),
        label("Label_4", "Projects", false, 0, 7, None),
        label("Label_5", "Projects/Website", false, 0, 3, None),
        label("Label_6", "עבודה", false, 1, 12, Some(("#ffad46", "#000000"))),
        label("Label_7", "ביטוח 2026 (car)", false, 0, 4, Some(("#4a86e8", "#ffffff"))),
    ]
}

struct T {
    from: (&'static str, &'static str),
    subject: &'static str,
    snippet: &'static str,
    mins_ago: i64,
    labels: &'static [&'static str],
    count: usize,
    attach: bool,
}

const PRIMARY: &[T] = &[
    T { from: ("Maya Cohen", "maya.cohen@example.com"), subject: "Weekend hike on Saturday?", snippet: "Hey! A few of us are going up to the ridge trail on Saturday morning, want to join? We'd leave around 8.", mins_ago: 14, labels: &[INBOX, UNREAD, CAT_PERSONAL, IMPORTANT], count: 3, attach: false },
    T { from: ("Daniel Park", "dpark@example.org"), subject: "Re: Slides for Thursday", snippet: "Thanks, these look great. One small thing on slide 7: the chart's axis labels are cut off.", mins_ago: 52, labels: &[INBOX, UNREAD, CAT_PERSONAL, "Label_4"], count: 4, attach: true },
    T { from: ("נועה לוי", "noa.levi@example.co.il"), subject: "ארוחת שישי אצלנו", snippet: "היי! רצינו להזמין אתכם לארוחת שישי הקרובה. תגידו אם מתאים לכם ונתאם שעה.", mins_ago: 130, labels: &[INBOX, UNREAD, CAT_PERSONAL, "Label_3"], count: 1, attach: false },
    T { from: ("Lisbon Stays", "bookings@lisbonstays.example"), subject: "Your booking is confirmed: 3 nights in Alfama", snippet: "Check-in Friday, March 14 from 3:00 PM. Your host will send you the door code the day before.", mins_ago: 300, labels: &[INBOX, CAT_PERSONAL, "Label_1", STARRED], count: 1, attach: true },
    T { from: ("Sam Rivera", "sam.rivera@example.com"), subject: "Photos from the wedding 📸", snippet: "Finally went through them all! Here's the shared album, some of these turned out really nice.", mins_ago: 60 * 26, labels: &[INBOX, UNREAD, CAT_PERSONAL], count: 2, attach: false },
    T { from: ("GitHub", "noreply@github.com"), subject: "[northwind/site] Fix mobile nav overflow (#142)", snippet: "@alex-m approved these changes. The menu now wraps correctly on narrow screens.", mins_ago: 60 * 30, labels: &[INBOX, CAT_PERSONAL, "Label_5"], count: 1, attach: false },
    T { from: ("Mom", "mom@example.com"), subject: "Grandma's recipe", snippet: "Here it is, finally written down! Don't forget the pinch of cinnamon, that's the secret.", mins_ago: 60 * 50, labels: &[INBOX, CAT_PERSONAL, "Label_3", STARRED], count: 1, attach: true },
    T { from: ("City Library", "notices@library.example"), subject: "Your hold is ready for pickup", snippet: "\"The Overstory\" is waiting for you at the Central branch until Tuesday.", mins_ago: 60 * 75, labels: &[INBOX, CAT_PERSONAL], count: 1, attach: false },
    T { from: ("Priya Shah", "priya@example.net"), subject: "Coffee next week?", snippet: "It's been ages! I'm free Tuesday or Wednesday afternoon if either works for you.", mins_ago: 60 * 24 * 5, labels: &[INBOX, CAT_PERSONAL], count: 2, attach: false },
    T { from: ("Northwind Bank", "alerts@northwind-bank.example"), subject: "Your monthly statement is ready", snippet: "Your statement for February is now available in online banking.", mins_ago: 60 * 24 * 9, labels: &[INBOX, CAT_PERSONAL, "Label_2"], count: 1, attach: true },
    T { from: ("Jonas Weber", "jonas.w@example.de"), subject: "Board game night 🎲", snippet: "We're doing another round of the space trading game, bring snacks!", mins_ago: 60 * 24 * 20, labels: &[INBOX, CAT_PERSONAL], count: 5, attach: false },
    T { from: ("Elena García", "elena.garcia@example.es"), subject: "Spanish lesson notes", snippet: "Here are today's notes plus the verb table we talked about. Practice the subjunctive!", mins_ago: 60 * 24 * 400, labels: &[INBOX, CAT_PERSONAL], count: 1, attach: true },
];

const PROMOS: &[T] = &[
    T { from: ("Trailhead Outfitters", "deals@trailhead.example"), subject: "Spring gear sale: up to 40% off", snippet: "Tents, packs and boots for your next adventure. This weekend only.", mins_ago: 90, labels: &[INBOX, UNREAD, CAT_PROMOTIONS], count: 1, attach: false },
    T { from: ("Bean & Leaf", "hello@beanleaf.example"), subject: "Your free drink is waiting ☕", snippet: "Thanks for being a member! Redeem your birthday reward any time this month.", mins_ago: 60 * 7, labels: &[INBOX, UNREAD, CAT_PROMOTIONS], count: 1, attach: false },
    T { from: ("PixelPlay", "news@pixelplay.example"), subject: "New releases this week", snippet: "Five new indie games just landed, plus a sale on puzzle classics.", mins_ago: 60 * 30, labels: &[INBOX, CAT_PROMOTIONS], count: 1, attach: false },
];

const SOCIAL: &[T] = &[
    T { from: ("Ravelry Friends", "notify@social.example"), subject: "Maya mentioned you in a comment", snippet: "\"@Alex you have to try this pattern!\"", mins_ago: 200, labels: &[INBOX, UNREAD, CAT_SOCIAL], count: 1, attach: false },
    T { from: ("Photo Club", "club@social.example"), subject: "3 new photos in Street Photography", snippet: "See what members shared this week.", mins_ago: 60 * 40, labels: &[INBOX, CAT_SOCIAL], count: 1, attach: false },
];

const UPDATES: &[T] = &[
    T { from: ("Northwind ID", "no-reply@id.northwind.example"), subject: "Your sign-in code", snippet: "Your verification code is 482 910. It expires in 10 minutes. Don't share it with anyone.", mins_ago: 3, labels: &[INBOX, UNREAD, CAT_UPDATES], count: 1, attach: false },
    T { from: ("Quickship", "tracking@quickship.example"), subject: "Your package is out for delivery", snippet: "Order #44120 will arrive today between 2 PM and 6 PM.", mins_ago: 45, labels: &[INBOX, UNREAD, CAT_UPDATES], count: 1, attach: false },
    T { from: ("Cloud Notes", "no-reply@cloudnotes.example"), subject: "Security alert: new sign-in on Windows", snippet: "We noticed a new sign-in to your account. If this was you, you can ignore this message.", mins_ago: 60 * 12, labels: &[INBOX, CAT_UPDATES], count: 1, attach: false },
];

const WORK: &[T] = &[
    T { from: ("Jordan Lee", "jordan@northwind.dev"), subject: "Q2 roadmap draft", snippet: "Pushed a first pass at the roadmap. Can you take a look at the API section before Friday?", mins_ago: 20, labels: &[INBOX, UNREAD, CAT_PERSONAL, IMPORTANT], count: 2, attach: true },
    T { from: ("Build Bot", "ci@northwind.dev"), subject: "✅ main: all checks passed", snippet: "Build #1893 finished in 4m 12s.", mins_ago: 70, labels: &[INBOX, UNREAD, CAT_PERSONAL], count: 1, attach: false },
    T { from: ("Rita Okafor", "rita@northwind.dev"), subject: "Offsite agenda", snippet: "Here's what I have so far for the offsite. Let me know if anything's missing.", mins_ago: 60 * 28, labels: &[INBOX, CAT_PERSONAL], count: 3, attach: false },
];

const HEB: &[T] = &[
    T { from: ("דניה כהן", "dania@example.co.il"), subject: "פגישה עם Dan ב-12:30", snippet: "הפגישה עם Dan Levi נקבעה ל-12:30 ביום שלישי. הנה הקישור לזום (Zoom).", mins_ago: 25, labels: &[INBOX, UNREAD, CAT_PERSONAL, "Label_6", IMPORTANT], count: 3, attach: true },
    T { from: ("Omer Biton", "omer.b@example.com"), subject: "Dinner at מסעדת הדג הכחול tonight?", snippet: "Hi Yotam, the restaurant is מסעדת הדג הכחול on Dizengoff 99. See you at 20:00!", mins_ago: 80, labels: &[INBOX, UNREAD, CAT_PERSONAL], count: 2, attach: false },
    T { from: ("ביטוח ישיר", "noreply@insure.example"), subject: "הפוליסה שלך מספר 4471-22 חודשה (renewal)", snippet: "שלום יותם, הפוליסה לרכב חודשה בהצלחה עד 31.12.2027. הסכום: 2,340 ₪.", mins_ago: 60 * 6, labels: &[INBOX, CAT_PERSONAL, "Label_7"], count: 1, attach: true },
    T { from: ("Dr. אורי Shalev", "uri@clinic.example"), subject: "Re: תוצאות בדיקה", snippet: "הכל תקין! Vitamin D קצת נמוך (18 ng/mL), כדאי להתחיל תוסף.", mins_ago: 60 * 27, labels: &[INBOX, CAT_PERSONAL, STARRED], count: 4, attach: false },
    T { from: ("GitHub", "noreply@github.com"), subject: "[yotam/בוט-טלגרם] Issue #12: crash on startup", snippet: "@yotam the bot crashes when the message contains עברית and emoji 🙂", mins_ago: 60 * 50, labels: &[INBOX, CAT_PERSONAL], count: 1, attach: false },
];

fn summary(i: usize, t: &T, prefix: &str, me: (&'static str, &'static str)) -> ThreadSummary {
    let now = chrono::Local::now().timestamp_millis();
    let date = now - t.mins_ago * 60_000;
    let mut messages = vec![];
    for k in 0..t.count {
        let mine = k % 2 == 1;
        let (name, email) = if mine { me } else { t.from };
        let mut labels: Vec<String> = t.labels.iter().map(|s| s.to_string()).collect();
        if k + 1 < t.count {
            labels.retain(|l| l != UNREAD);
        }
        messages.push(MsgMeta { id: format!("{prefix}m{i}_{k}"), from_name: name.into(), from_email: email.into(), to: String::new(), date: date - (t.count - 1 - k) as i64 * 3_600_000, labels, file: t.attach && k + 1 == t.count, snippet: String::new() });
    }
    ThreadSummary { id: format!("{prefix}t{i}"), history_id: 1, snippet: t.snippet.into(), subject: t.subject.into(), messages, attachment: t.attach }
}

fn all(acct: usize) -> Vec<ThreadSummary> {
    if acct == 1 {
        return WORK.iter().enumerate().map(|(i, t)| summary(i, t, "w", ("Alex Morgan", "alex@northwind.dev"))).collect();
    }
    if acct == 2 {
        return HEB.iter().enumerate().map(|(i, t)| summary(i, t, "h", ("יותם כהן", "yotam.cohen@gmail.com"))).collect();
    }
    let mut v = vec![];
    for (set, p) in [(PRIMARY, "p"), (PROMOS, "r"), (SOCIAL, "s"), (UPDATES, "u")] {
        v.extend(set.iter().enumerate().map(|(i, t)| summary(i, t, p, ("Alex Morgan", "alex.morgan@gmail.com"))));
    }
    // ids are unique in Gmail, so the same mail in another account needs other ones (and is a
    // bit older there)
    if acct > 2 {
        for t in &mut v {
            t.id = format!("{}@{acct}", t.id);
            for m in &mut t.messages {
                m.id = format!("{}@{acct}", m.id);
                m.date -= acct as i64 * 7 * 60_000;
            }
        }
    }
    v
}

pub fn threads(acct: usize, folder: &Folder, tabs: bool) -> Vec<ThreadSummary> {
    let (labels, q) = folder.query(tabs);
    let mut v: Vec<ThreadSummary> = all(acct).into_iter().filter(|t| labels.iter().all(|l| t.has(l))).collect();
    if *folder == Folder::Inbox {
        v.retain(|t| !tabs || ![CAT_PROMOTIONS, CAT_SOCIAL, CAT_UPDATES].iter().any(|c| t.has(c)));
    } else if !q.is_empty() {
        let q = q.to_lowercase();
        v.retain(|t| t.subject.to_lowercase().contains(&q) || t.snippet.to_lowercase().contains(&q) || t.messages.iter().any(|m| m.from_name.to_lowercase().contains(&q)));
    }
    v.sort_by_key(|t| -t.date());
    v
}

pub fn tab_counts(acct: usize) -> Vec<(String, u32, Vec<String>)> {
    if acct == 1 {
        return vec![];
    }
    if acct == 2 {
        return vec![(CAT_PROMOTIONS.into(), 2, vec!["שופרסל אונליין".into(), "Bean & Leaf".into()]), (CAT_UPDATES.into(), 1, vec!["דואר ישראל".into()])];
    }
    vec![
        (CAT_PROMOTIONS.into(), 2, vec!["Trailhead Outfitters".into(), "Bean & Leaf".into()]),
        (CAT_SOCIAL.into(), 1, vec!["Ravelry Friends".into()]),
        (CAT_UPDATES.into(), 1, vec!["Quickship".into()]),
    ]
}

const NEWSLETTER: &str = r##"<html><head><style>.hide{display:none}.btn{background:#1a73e8;color:#ffffff;padding:12px 24px;border-radius:6px}</style></head>
<body style="background:#f1f3f4"><div class="hide">Preheader text you should not see</div>
<table width="100%" bgcolor="#f1f3f4" cellpadding="0" cellspacing="0"><tr><td align="center">
<table width="600" bgcolor="#ffffff" cellpadding="24" cellspacing="0">
<tr><td style="font-size:26px;font-weight:bold;color:#202124">Trailhead Outfitters</td></tr>
<tr><td style="font-size:15px;color:#3c4043">Hi Alex,<br><br>Spring is here and so is our biggest sale of the season. Tents, packs and boots are <b>up to 40% off</b> this weekend only.</td></tr>
<tr><td><table width="100%" cellpadding="8"><tr>
<td width="33%" align="center" bgcolor="#e8f0fe"><b>Tents</b><br>from $89</td>
<td width="33%" align="center" bgcolor="#e6f4ea"><b>Packs</b><br>from $49</td>
<td width="33%" align="center" bgcolor="#fef7e0"><b>Boots</b><br>from $69</td></tr></table></td></tr>
<tr><td align="center"><a class="btn" href="https://example.com/sale" style="background:#1a73e8;color:#ffffff;padding:12px 24px;text-decoration:none">Shop the sale</a></td></tr>
<tr><td style="font-size:12px;color:#80868b" align="center">You're getting this because you signed up at example.com.<br><a href="https://example.com/unsub" style="color:#80868b">Unsubscribe</a> · <a href="https://example.com/prefs" style="color:#80868b">Preferences</a></td></tr>
</table></td></tr></table></body></html>"##;

/// One of the demo's mails as it would have come.
pub fn raw(m: &Message) -> Vec<u8> {
    let to = m.to.iter().map(|x| x.full()).collect::<Vec<_>>().join(", ");
    let text = m.text.as_ref().unwrap_or(&m.snippet);
    format!("Message-ID: <{}@example.com>\r\nDate: {}\r\nFrom: {}\r\nTo: {to}\r\nSubject: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{text}\r\n", m.id, local(m.date).to_rfc2822(), m.from.full(), m.subject).into_bytes()
}

/// The demo's attachments: a PDF and a photo to look at in the viewer.
pub fn file(name: &str) -> Option<Vec<u8>> {
    let low = name.to_lowercase();
    if low.ends_with(".pdf") {
        return Some(crate::pdf::sample(&[
            &["Weekend hike itinerary", "Saturday", "7:30   Meet at the Ridgeline trailhead parking", "8:00   Start up the north loop (6.2 mi)", "11:30  Lunch at Eagle Point", "14:00  Back at the cars", "", "Bring: water (2 L), snacks, layers, sunscreen"],
            &["Map and notes", "The north loop is steep for the first mile.", "Parking fills up by 8:30, so carpool if you can.", "Rain plan: the lake trail instead (flat, 4 mi)."],
        ]));
    }
    if !(low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".png")) {
        return None;
    }
    // a made-up landscape: sky, sun, two ridges and a lake
    let (w, h) = (960u32, 640u32);
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let ridge1 = 0.52 - 0.10 * (fx * 7.0).sin() - 0.05 * (fx * 17.0 + 1.0).sin();
        let ridge2 = 0.62 - 0.06 * (fx * 5.0 + 2.0).sin() - 0.03 * (fx * 23.0).sin();
        let sun = ((fx - 0.72) * 1.5).hypot(fy - 0.25) < 0.07;
        let c = if fy > 0.74 {
            let t = (fy - 0.74) / 0.26;
            [(40.0 + 30.0 * t) as u8, (110.0 - 20.0 * t) as u8, (150.0 - 30.0 * t) as u8]
        } else if fy > ridge2 {
            [46, 94, 62]
        } else if fy > ridge1 {
            [92, 120, 150]
        } else if sun {
            [255, 236, 170]
        } else {
            let t = fy / 0.6;
            [(120.0 + 110.0 * t) as u8, (170.0 + 60.0 * t) as u8, (235.0 - 10.0 * t) as u8]
        };
        image::Rgb(c)
    });
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// What else is in the demo's calendars. (One of the accounts doesn't show its own.)
pub fn agenda(acct: usize, mine: Option<crate::ics::Answer>) -> Option<crate::invite::Agenda> {
    let others = [("9:30 AM – 10:00 AM", "Team standup"), ("1:00 PM – 2:00 PM", "Lunch with Noa")];
    let others = others.iter().map(|o| (o.0.to_string(), o.1.to_string())).take(if acct == 0 { 2 } else { 0 }).collect();
    (acct != 1).then(|| crate::invite::Agenda { page: Some("https://calendar.google.com/calendar/r".into()), mine, own: false, others })
}

/// An invitation for tomorrow, the way Google Calendar sends them.
pub fn invitation(from: &Address, me: &str, title: &str) -> String {
    let d = (chrono::Local::now().date_naive() + chrono::Duration::days(1)).format("%Y%m%d");
    format!("BEGIN:VCALENDAR\nVERSION:2.0\nMETHOD:REQUEST\nBEGIN:VEVENT\nDTSTART:{d}T171500\nDTEND:{d}T180000\nORGANIZER;CN={}:mailto:{}\nUID:demo-{}@example.com\nATTENDEE;PARTSTAT=ACCEPTED;CN={0}:mailto:{1}\nATTENDEE;PARTSTAT=NEEDS-ACTION;CN=Alex Morgan:mailto:{me}\nATTENDEE;PARTSTAT=ACCEPTED;CN=Noa Bar:mailto:noa.bar@example.com\nX-GOOGLE-CONFERENCE:https://meet.example.com/abc-defg-hij\nLOCATION:12 Oak Street\\, Springfield\nSEQUENCE:0\nSUMMARY:{title}\nEND:VEVENT\nEND:VCALENDAR\n", from.name, from.email, from.email.len())
}

pub fn thread(acct: usize, id: &str) -> Option<Thread> {
    let s = all(acct).into_iter().find(|t| t.id == id)?;
    let me = ["alex.morgan@gmail.com", "alex@northwind.dev", "yotam.cohen@gmail.com"][acct.min(2)];
    let mut messages = vec![];
    let n = s.messages.len();
    for (k, m) in s.messages.iter().enumerate() {
        let (html, text) = if id == "rt0" {
            (Some(NEWSLETTER.to_string()), None)
        } else if id == "ht0" && k + 1 == n {
            (Some("<div dir=\"rtl\"><p>שלום יותם,</p><p>הפגישה עם <b>Dan Levi</b> נקבעה ל-<b>12:30</b> ביום שלישי (14.1). הנה הקישור: <a href=\"https://meet.example.com/abc\">meet.example.com/abc</a></p><ul><li>להביא את ה-laptop</li><li>מצגת Q3 עם הנתונים של March</li></ul><p>תודה,<br>דניה</p></div>".to_string()), None)
        } else if id == "ht1" && k + 1 == n {
            (Some("<div dir=\"ltr\"><p>Hi Yotam,</p><p>The restaurant is <b>מסעדת הדג הכחול</b> on Dizengoff 99, Tel Aviv. Table for 4 at 20:00 under \"Biton\".</p><p>Cheers,<br>Omer</p></div>".to_string()), None)
        } else if id == "ht3" {
            (None, Some(format!("{}\n\nבברכה,\nד\"ר אורי שלו (Dr. Uri Shalev)", s.snippet)))
        } else if id == "pt2" {
            (None, Some("היי אלכס!\n\nרצינו להזמין אתכם לארוחת שישי הקרובה. נעשה משהו פשוט, אולי שקשוקה ופשטידה.\n\nתגידו אם מתאים לכם ונתאם שעה 🙂\n\nנועה".to_string()))
        } else if k + 1 < n {
            (None, Some(format!("{}\n\nSee you soon,\n{}", ["Sounds good to me, let's do it.", "I'll check and get back to you tonight.", "Perfect, thanks!"][k % 3], m.from_name.split(' ').next().unwrap_or(""))))
        } else {
            let body = format!(
                "<div dir=\"ltr\"><p>Hi {},</p><p>{}</p><p>Here's the link we talked about: <a href=\"https://example.com/details\">example.com/details</a>. Let me know what you think, and whether <b>Saturday</b> or <i>Sunday</i> works better.</p><ul><li>Bring water and a snack</li><li>Good shoes!</li></ul><p>Thanks,<br>{}</p>{}</div>",
                if acct == 2 { "Yotam" } else { "Alex" },
                s.snippet,
                m.from_name.split(' ').next().unwrap_or(""),
                if n > 1 { "<div class=\"gmail_quote\"><div dir=\"ltr\" class=\"gmail_attr\">On Mon, Alex Morgan wrote:<br></div><blockquote class=\"gmail_quote\" style=\"margin:0 0 0 .8ex;border-left:1px #ccc solid;padding-left:1ex\">Earlier message text, quoted.</blockquote></div>" } else { "" }
            );
            (Some(body), None)
        };
        let mut attachments = vec![];
        if s.attachment && k + 1 == n {
            let heb = acct == 2;
            attachments.push(Attachment { id: "a1".into(), filename: if heb { "מצגת Q3 - סופי.pdf".into() } else { "itinerary.pdf".into() }, mime: "application/pdf".into(), size: 184_000, content_id: None, inline: false, data: None, charset: String::new() });
            attachments.push(Attachment { id: "a2".into(), filename: "photo.jpg".into(), mime: "image/jpeg".into(), size: 2_400_000, content_id: None, inline: false, data: None, charset: String::new() });
        }
        if id == "pt8" && k == 0 || matches!(id, "wt2" | "ht0") && k + 1 == n {
            attachments.push(Attachment { id: "a3".into(), filename: "invite.ics".into(), mime: "application/ics".into(), size: 1_200, ..Default::default() });
        }
        messages.push(Message {
            id: m.id.clone(),
            thread_id: s.id.clone(),
            labels: m.labels.clone(),
            from: Address { name: m.from_name.clone(), email: m.from_email.clone() },
            to: vec![Address { name: String::new(), email: me.into() }],
            subject: s.subject.clone(),
            date: m.date,
            snippet: s.snippet.clone(),
            message_id: format!("<{}@demo>", m.id),
            html,
            text,
            calendar: match id {
                "pt8" if k == 0 => Some("Coffee with Priya"),
                "wt2" if k + 1 == n => Some("Offsite planning"),
                "ht0" if k + 1 == n => Some("פגישה עם Dan"),
                _ => None,
            }
            .map(|title| invitation(&Address { name: m.from_name.clone(), email: m.from_email.clone() }, me, title)),
            attachments,
            mailed_by: m.from_email.split('@').nth(1).unwrap_or("").into(),
            signed_by: m.from_email.split('@').nth(1).unwrap_or("").into(),
            encrypted: Some(id != "pt11"),
            // the newsletter takes one-click unsubscribes
            unsubscribe: (id == "rt0").then(|| "https://example.com/unsub".to_string()),
            one_click: id == "rt0",
            ..Default::default()
        });
    }
    // Maya reacted to Alex's answer with an emoji (Gmail's reactions are mails of their own)
    if id == "pt0" && messages.len() == 3 {
        let to = messages[1].clone();
        messages.push(Message {
            id: "pm0_r".into(),
            thread_id: s.id.clone(),
            from: messages[0].from.clone(),
            to: vec![Address { name: String::new(), email: me.into() }],
            subject: format!("Re: {}", s.subject),
            date: to.date + 600_000,
            snippet: "👍".into(),
            text: Some("👍".into()),
            reaction: Some("👍".into()),
            in_reply_to: to.message_id.clone(),
            ..Default::default()
        });
    }
    Some(Thread { id: s.id.clone(), subject: s.subject.clone(), messages, ..Default::default() })
}
