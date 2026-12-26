//! Right-to-left text (Hebrew, Arabic) for egui.
//!
//! egui shapes text with harfrust, which guesses ONE direction per shaped run from its first
//! strong character, and it doesn't run the Unicode bidi algorithm. So a Hebrew word on its
//! own comes out right, but mixed lines ("פגישה עם Dan 12:30") don't.
//!
//! The fix: run the bidi algorithm ourselves, split each line into directional runs in visual
//! order, and give every run its own `LayoutJob` section. Then harfrust shapes each run with
//! the correct direction. RTL runs are passed in logical order (harfrust reverses them), and
//! RTL runs without RTL letters (spaces, punctuation) are reversed by hand.
//! Line wrapping happens *before* reordering, so wrapped Hebrew reads top-to-bottom correctly.

use egui::epaint::text::{ByteIndex, LayoutSection};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Color32, FontId, Galley, Painter, TextFormat};
use std::ops::Range;
use std::sync::Arc;
use unicode_bidi::{Level, ParagraphBidiInfo};
use unicode_segmentation::UnicodeSegmentation;

pub fn is_rtl_char(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

pub fn has_rtl(s: &str) -> bool {
    s.chars().any(is_rtl_char)
}

/// The direction of the first letter that has one (true: right to left).
pub fn strong(s: &str) -> Option<bool> {
    s.chars().find_map(|c| if is_rtl_char(c) { Some(true) } else { c.is_alphabetic().then_some(false) })
}

/// True if the first strong character is right-to-left.
pub fn starts_rtl(s: &str) -> bool {
    strong(s) == Some(true)
}

pub fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        c => c,
    }
}

/// Appends a section without merging it into the previous one. `LayoutJob::append` merges
/// sections with equal formats, which would glue the directional runs back into one shaping
/// run (whose direction harfrust would then guess wrongly).
pub fn push(job: &mut LayoutJob, s: &str, fmt: &TextFormat) {
    let start = job.text.len();
    job.text.push_str(s);
    job.sections.push(LayoutSection::new(ByteIndex(start)..ByteIndex(job.text.len()), fmt.clone()));
}

/// Appends a single line (no '\n') in visual order.
fn append_line(job: &mut LayoutJob, line: &str, fmt: &TextFormat, rtl: bool) {
    for (run, back) in line_runs(line, rtl) {
        push_run(job, &line[run], fmt, back);
    }
}

/// Appends a piece of one direction. egui draws the letters of every font file by themselves and
/// puts these pieces from left to right, so in right-to-left text a piece with an emoji in it, or
/// in a font without Hebrew letters, has to be turned here.
pub fn push_run(job: &mut LayoutJob, s: &str, fmt: &TextFormat, rtl: bool) {
    if !rtl {
        push(job, s, fmt);
        return;
    }
    let file = |t: &str| t.chars().next().map_or(0, |c| crate::fonts::file_of(&fmt.font_id.family, c));
    let first = file(s);
    let one = s.chars().all(|c| crate::fonts::file_of(&fmt.font_id.family, c) == first);
    let mut pieces: Vec<(u8, &str)> = vec![];
    if one {
        pieces.push((first, s));
    } else {
        let mut start = 0;
        for (i, g) in s.grapheme_indices(true) {
            let f = file(g);
            match pieces.last_mut() {
                Some((last, t)) if *last == f => *t = &s[start..i + g.len()],
                _ => {
                    start = i;
                    pieces.push((f, g));
                }
            }
        }
    }
    for (_, t) in pieces.into_iter().rev() {
        if has_rtl(t) {
            push(job, t, fmt);
        } else {
            push(job, &reversed(t), fmt);
        }
    }
}

/// Spaces, signs and emoji of a right-to-left line, as egui needs them. (A flag or a hand with a
/// skin color is several characters that belong together.)
pub fn reversed(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for g in s.graphemes(true).rev() {
        out.extend(g.chars().map(mirror));
    }
    out
}

/// Appends `text` as its own bidi island (direction from its first strong letter), like an
/// HTML span with dir=auto: for lists of names inside a left-to-right line.
pub fn append_isolated(job: &mut LayoutJob, text: &str, fmt: &TextFormat) {
    append_line(job, &text.replace('\n', " "), fmt, starts_rtl(text));
}

/// Marks a name inside a sentence as its own bidi island, for [`sentence`].
pub fn island(name: &str) -> String {
    format!("\u{2068}{name}\u{2069}")
}

/// A left-to-right sentence with [`island`]s in it, so a Hebrew file name in the middle of
/// English words reads like it does by itself.
pub fn sentence(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let fmt = TextFormat::simple(font, color);
    let mut job = LayoutJob::default();
    for part in text.split('\u{2068}') {
        match part.split_once('\u{2069}') {
            Some((name, rest)) => {
                append_isolated(&mut job, name, &fmt);
                append_line(&mut job, rest, &fmt, false);
            }
            None => append_line(&mut job, part, &fmt, false),
        }
    }
    job
}

/// How many bytes at the start of `s` fit in `width`: at least one sign, and none cut in two.
fn fitting(s: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> usize {
    let ends: Vec<usize> = s.grapheme_indices(true).map(|(i, g)| i + g.len()).collect();
    let n = ends.partition_point(|&e| measure(&s[..e]) <= width);
    ends.get(n.saturating_sub(1)).copied().unwrap_or(s.len())
}

/// Greedy word wrap on the *logical* text: its paragraphs, and which parts of each are a row. Adds
/// an ellipsis if cut.
fn wrap(p: &Painter, text: &str, font: &FontId, width: f32, max_rows: usize) -> Vec<(String, Vec<Range<usize>>)> {
    let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    let mut out: Vec<(String, Vec<Range<usize>>)> = vec![];
    let mut left = max_rows.max(1);
    let mut more = false;
    let mut paras = text.split('\n');
    while let Some(para) = paras.next().filter(|_| !more) {
        let mut rows = vec![];
        let (mut start, mut end, mut at) = (0, 0, 0);
        for word in para.split(' ') {
            let to = at + word.len();
            if start < end && measure(&para[start..to]) <= width {
                end = to;
            } else {
                if start < end {
                    rows.push(start..end);
                    left -= 1;
                }
                if left == 0 {
                    more = true;
                    break;
                }
                (start, end) = (at, to);
            }
            // a word that's longer than a row goes on in the next one
            while left > 1 && measure(&para[start..end]) > width {
                let to = start + fitting(&para[start..end], width, &measure);
                if to == end {
                    break;
                }
                rows.push(start..to);
                left -= 1;
                start = to;
            }
            at = to + 1;
        }
        if left > 0 {
            rows.push(start..end);
            left -= 1;
        }
        out.push((para.to_string(), rows));
        more |= left == 0 && paras.clone().any(|p| !p.trim().is_empty());
        if left == 0 {
            break;
        }
    }
    if let Some((para, rows)) = out.last_mut() {
        if let Some(last) = rows.last_mut().filter(|r| more || measure(&para[(*r).clone()]) > width) {
            let row = &para[last.clone()];
            let ends: Vec<usize> = row.grapheme_indices(true).map(|(i, g)| i + g.len()).collect();
            let n = ends.partition_point(|&e| measure(&format!("{}…", &row[..e])) <= width);
            let shown = row[..n.checked_sub(1).map_or(0, |i| ends[i])].trim_end().len();
            para.truncate(last.start + shown);
            para.push('…');
            last.end = para.len();
        }
    }
    out
}

/// Builds a layout job for `text`, wrapped to `width` and at most `max_rows` rows.
/// RTL paragraphs get right alignment (draw them at the right edge, see [`draw_x`]).
pub fn job(p: &Painter, text: &str, fmt: TextFormat, width: f32, max_rows: usize) -> LayoutJob {
    let mut job = LayoutJob::default();
    let max_rows = max_rows.max(1);
    if !has_rtl(text) {
        job.append(text, 0.0, fmt);
        job.wrap = TextWrapping {
            max_width: width.max(1.0),
            max_rows,
            break_anywhere: max_rows == 1,
            overflow_character: Some('…'),
        };
        return job;
    }
    // one base direction for the whole text, so wrapped rows keep the paragraph's direction
    let rtl = starts_rtl(text);
    for (para, rows) in wrap(p, text, &fmt.font_id, width.max(1.0), max_rows) {
        let order = Order::new(&para, rtl);
        for row in rows {
            if !job.sections.is_empty() {
                push(&mut job, "\n", &fmt);
            }
            for (r, back) in order.runs(row) {
                push_run(&mut job, &para[r], &fmt, back);
            }
        }
    }
    if rtl {
        job.halign = Align::RIGHT;
    }
    job.wrap.max_width = f32::INFINITY;
    job
}

pub fn galley(p: &Painter, text: &str, font: FontId, color: Color32, width: f32, max_rows: usize) -> Arc<Galley> {
    p.layout_job(job(p, text, TextFormat::simple(font, color), width, max_rows))
}

/// X coordinate to pass to `Painter::galley` so the text sits inside [left, right].
pub fn draw_x(g: &Galley, left: f32, right: f32) -> f32 {
    if g.job.halign == Align::RIGHT { right } else { left }
}

// ------------------------------------------------------------------ any text, any widget

/// Reorders a finished `LayoutJob` (any number of differently formatted sections) into visual
/// order, so mixed Hebrew/English shows right however it was built. Truncation and wrapping
/// are done on the logical text first, so a cut RTL line loses its end, not its beginning.
pub fn fix_job(p: &Painter, job: LayoutJob) -> LayoutJob {
    fix_job_dir(p, job, None)
}

/// [`fix_job`] with a forced paragraph direction (`Some(true)` = right-to-left, as for a
/// `dir="rtl"` block); `None` takes it from the first strong letter.
pub fn fix_job_dir(p: &Painter, job: LayoutJob, rtl: Option<bool>) -> LayoutJob {
    // "-190 ₪" in a right-to-left paragraph has no Hebrew in it, but still reads from the right
    if !has_rtl(&job.text) && rtl != Some(true) {
        return job;
    }
    let mut job = job;
    let font = job.sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default();
    let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    let w = job.wrap.max_width;
    if w.is_finite() && w > 1.0 {
        if job.wrap.max_rows == 1 {
            // one line: cut logically with an ellipsis
            if measure(&job.text.replace('\n', " ")) > w {
                let ends: Vec<usize> = job.text.char_indices().map(|(i, _)| i).skip(1).chain([job.text.len()]).collect();
                let (mut lo, mut hi) = (0usize, ends.len());
                while lo < hi {
                    let mid = (lo + hi).div_ceil(2);
                    if measure(&format!("{}…", job.text[..ends[mid - 1]].trim_end())) <= w { lo = mid } else { hi = mid - 1 }
                }
                let cut = if lo == 0 { 0 } else { job.text[..ends[lo - 1]].trim_end().len() };
                cut_job(&mut job, cut);
            }
            job.text = job.text.replace('\n', " ");
        } else {
            // a wrapping paragraph: break lines on the logical text first (a space becomes a
            // newline, so every section keeps its byte range), then reorder each row
            let mut breaks = vec![];
            let mut line_w = 0.0;
            let mut pos = 0;
            let text = job.text.clone();
            for word in text.split_inclusive([' ', '\n']) {
                let f = section_at(&job, pos).font_id;
                let ww = p.layout_no_wrap(word.trim_end().to_string(), f.clone(), Color32::WHITE).size().x;
                let sw = if word.ends_with(' ') { p.layout_no_wrap(" ".into(), f, Color32::WHITE).size().x } else { 0.0 };
                if line_w > 0.0 && line_w + ww > w {
                    breaks.push(pos - 1); // the space before this word
                    line_w = 0.0;
                }
                line_w = if word.ends_with('\n') { 0.0 } else { line_w + ww + sw };
                pos += word.len();
            }
            let mut bytes = job.text.into_bytes();
            for b in breaks {
                if bytes.get(b) == Some(&b' ') {
                    bytes[b] = b'\n';
                }
            }
            job.text = String::from_utf8(bytes).unwrap_or_default();
        }
        job.wrap.max_width = f32::INFINITY;
        job.wrap.max_rows = usize::MAX;
    }
    reorder(&job, rtl)
}

/// The reordering half of [`fix_job_dir`]: each line into visual order, formats kept.
fn reorder(job: &LayoutJob, rtl: Option<bool>) -> LayoutJob {
    let mut out = LayoutJob { sections: vec![], text: String::new(), ..job.clone() };
    // paragraph direction from the whole text, so all rows of a paragraph agree
    let rtl = rtl.unwrap_or_else(|| starts_rtl(&job.text));
    let mut line_start = 0;
    for (li, line) in job.text.split('\n').enumerate() {
        if li > 0 {
            let f = section_at(job, line_start - 1);
            push(&mut out, "\n", &f);
        }
        for (r, is_rtl) in line_runs(line, rtl) {
            let abs = (line_start + r.start)..(line_start + r.end);
            // the run cut at section borders: (byte range, format)
            let mut pieces: Vec<(Range<usize>, TextFormat)> = vec![];
            for s in &job.sections {
                let (a, b) = (s.byte_range.start.0.max(abs.start), s.byte_range.end.0.min(abs.end));
                if a < b {
                    pieces.push((a..b, s.format.clone()));
                }
            }
            if is_rtl {
                pieces.reverse();
            }
            for (pr, f) in pieces {
                push_run(&mut out, &job.text[pr], &f, is_rtl);
            }
        }
        line_start += line.len() + 1;
    }
    out
}

fn section_at(job: &LayoutJob, byte: usize) -> TextFormat {
    job.sections.iter().find(|s| s.byte_range.start.0 <= byte && byte < s.byte_range.end.0).or(job.sections.last()).map(|s| s.format.clone()).unwrap_or_default()
}

/// Keeps the first `cut` bytes of the job and adds "…" in the last kept format.
fn cut_job(job: &mut LayoutJob, cut: usize) {
    job.text.truncate(cut);
    job.sections.retain(|s| s.byte_range.start.0 < cut);
    if let Some(last) = job.sections.last_mut() {
        last.byte_range.end = ByteIndex(last.byte_range.end.0.min(cut));
    }
    let f = section_at(job, cut.saturating_sub(1));
    let start = job.text.len();
    job.text.push('…');
    match job.sections.last_mut() {
        Some(last) if last.byte_range.end.0 == start => last.byte_range.end = ByteIndex(job.text.len()),
        _ => job.sections.push(LayoutSection::new(ByteIndex(start)..ByteIndex(job.text.len()), f)),
    }
}

/// `Painter::layout_job` that gets Hebrew right.
pub fn layout(p: &Painter, job: LayoutJob) -> Arc<Galley> {
    p.layout_job(fix_job(p, job))
}

/// `Painter::layout_no_wrap` that gets Hebrew right.
pub fn no_wrap(p: &Painter, text: impl ToString, font: FontId, color: Color32) -> Arc<Galley> {
    let text = text.to_string();
    if !has_rtl(&text) {
        return p.layout_no_wrap(text, font, color);
    }
    layout(p, LayoutJob::simple_singleline(text, font, color))
}

/// One line cut to `width` with "…" (logically, so RTL loses its end).
pub fn truncated(p: &Painter, text: impl ToString, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    layout(p, job)
}

/// `Painter::text` that gets Hebrew right.
pub fn text(p: &Painter, pos: egui::Pos2, anchor: egui::Align2, text: impl ToString, font: FontId, color: Color32) -> egui::Rect {
    let text = text.to_string();
    if !has_rtl(&text) {
        return p.text(pos, anchor, text, font, color);
    }
    let g = no_wrap(p, text, font, color);
    let rect = anchor.anchor_size(pos, g.size());
    p.galley(rect.min, g, color);
    rect
}

/// Text for labels, buttons, menu items and tooltips that gets Hebrew right.
pub fn wt(ui: &egui::Ui, text: impl Into<egui::RichText>) -> egui::WidgetText {
    let rt: egui::RichText = text.into();
    if !has_rtl(rt.text()) {
        return rt.into();
    }
    let job = egui::WidgetText::from(rt).into_layout_job(ui.style(), egui::FontSelection::Default, Align::Center);
    egui::WidgetText::LayoutJob(Arc::new(fix_job(ui.painter(), (*job).clone())))
}

/// Like [`wt`] but the line runs left to right whatever it starts with, so in
/// "יותם <dana@example.com>, Dan" each name keeps its place (Gmail's address lines).
pub fn wt_ltr(ui: &egui::Ui, text: impl Into<egui::RichText>) -> egui::WidgetText {
    let rt: egui::RichText = text.into();
    if !has_rtl(rt.text()) {
        return rt.into();
    }
    let job = egui::WidgetText::from(rt).into_layout_job(ui.style(), egui::FontSelection::Default, Align::Center);
    egui::WidgetText::LayoutJob(Arc::new(fix_job_dir(ui.painter(), (*job).clone(), Some(false))))
}

/// `on_hover_text` that gets Hebrew right: `resp.tip(text)`.
pub trait Tip {
    fn tip(self, text: impl ToString) -> Self;
}

impl Tip for egui::Response {
    fn tip(self, text: impl ToString) -> Self {
        let t = text.to_string();
        if !has_rtl(&t) {
            return self.on_hover_text(t);
        }
        self.on_hover_ui(move |ui| {
            for line in t.split('\n') {
                ui.label(wt(ui, line));
            }
        })
    }
}

/// The directions of a paragraph's letters. (They take all of it: where English words go on in the
/// next row of a Hebrew paragraph, a comma between them is still one of theirs.)
pub struct Order<'a>(Option<ParagraphBidiInfo<'a>>);

impl<'a> Order<'a> {
    /// `text`: without a '\n'. `rtl`: the direction of the paragraph itself.
    pub fn new(text: &'a str, rtl: bool) -> Order<'a> {
        Order((rtl || has_rtl(text)).then(|| ParagraphBidiInfo::new(text, Some(if rtl { Level::rtl() } else { Level::ltr() }))))
    }

    /// The pieces of one row, from left to right: (which bytes of the text, is right-to-left).
    pub fn runs(&self, row: Range<usize>) -> Vec<(Range<usize>, bool)> {
        if row.is_empty() {
            return vec![];
        }
        let Some(info) = &self.0 else { return vec![(row, false)] };
        let (levels, runs) = info.visual_runs(row);
        runs.into_iter().map(|r| { let back = levels[r.start].is_rtl(); (r, back) }).collect()
    }
}

/// Visual runs of one line, left to right: (byte range in `line`, is right-to-left).
pub fn line_runs(line: &str, rtl: bool) -> Vec<(Range<usize>, bool)> {
    Order::new(line, rtl).runs(0..line.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(line: &str, rtl: bool) -> Vec<String> {
        let mut job = LayoutJob::default();
        append_line(&mut job, line, &TextFormat::default(), rtl);
        job.sections.iter().map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect()
    }

    #[test]
    fn mixed_runs_stay_separate_and_visual() {
        // RTL paragraph: visual left-to-right is "12:30", " בשעה ", "Dan", " פגישה עם" (each RTL
        // run logical; the shaper reverses it)
        let r = runs("פגישה עם Dan בשעה 12:30", true);
        assert_eq!(r, vec!["12:30", " בשעה ", "Dan", "פגישה עם "]);
        // LTR paragraph with a Hebrew word inside
        let r = runs("Lunch at בית קפה today", false);
        assert_eq!(r, vec!["Lunch at ", "בית קפה", " today"]);
        assert_eq!(runs("plain", false), vec!["plain"]);
        // a Hebrew paragraph without Hebrew letters: the full stop is at its left
        assert_eq!(runs("ok (12).", true), vec![".", "ok (12)"]);
        // a row of it that ends in the middle of English words
        let text = "אמר hello, world, bye";
        let to = text.find(" world").unwrap();
        let r: Vec<&str> = Order::new(text, true).runs(0..to).into_iter().map(|(r, _)| &text[r]).collect();
        assert_eq!(r, vec!["hello,", "אמר "]);
    }

    /// A word that's longer than a row goes on in the next one, as in English.
    #[test]
    fn long_words_break() {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let link = format!("ראו https://example.com/{}", "a1/".repeat(60));
            let g = galley(ui.painter(), &link, crate::theme::font(14.0), Color32::WHITE, 200.0, 50);
            assert!(g.rows.len() > 4 && g.rect.width() <= 201.0, "{} rows, {}", g.rows.len(), g.rect.width());
            assert_eq!(g.rows.iter().flat_map(|r| &r.glyphs).filter(|g| g.chr == '1').count(), 60, "all of it is there");
            // one row: it's cut short
            let g = galley(ui.painter(), &link, crate::theme::font(14.0), Color32::WHITE, 200.0, 1);
            assert!(g.rows.len() == 1 && g.rect.width() <= 201.0 && g.job.text.contains('…'));
        });
        out.textures_delta.clear();
    }

    fn fixed(job: LayoutJob) -> Vec<String> {
        let j = reorder(&job, None);
        j.sections.iter().map(|s| j.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect()
    }

    /// What's seen of a line, from left to right (without the marks, which have no place of
    /// their own).
    fn seen(g: &Galley) -> String {
        let mut all: Vec<(f32, char)> = g.rows[0].row.glyphs.iter().filter(|g| g.advance_width > 0.0).map(|g| (g.pos.x, g.chr)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        alike(&all.into_iter().map(|a| a.1).collect::<String>())
    }

    /// (egui says which character a glyph is for, not which way a bracket faces; and of a flag
    /// it names the first letter twice)
    fn alike(s: &str) -> String {
        s.chars().map(|c| if matches!(c, '(' | ')') { '|' } else if matches!(c, '\u{1f1e6}'..='\u{1f1ff}') { '#' } else { c }).collect()
    }

    /// In every font a mail can ask for, also in those without Hebrew letters: the words of a
    /// line and what's between them go from right to left.
    #[test]
    fn any_font_and_any_sign() {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let mut fonts = vec![crate::theme::font(14.0), crate::theme::medium(14.0), crate::theme::bold(14.0), crate::theme::font(22.0), crate::theme::medium(22.0), crate::theme::bold(22.0)];
        for name in ["arial", "times new roman", "georgia", "verdana", "tahoma", "trebuchet ms", "calibri", "arial black", "arial narrow", "comic sans ms", "garamond", "consolas", "segoe ui", "courier new", "david", "gisha", "miriam", "impact"] {
            let Some(i) = crate::fonts::find(name) else { continue };
            for (w, it) in [(400, false), (700, false), (400, true), (700, true)] {
                fonts.push(FontId::new(14.0, crate::fonts::face(i, w, it, "שלום").0));
            }
        }
        // (each as it's seen from left to right)
        let lines = [
            ("שורה בעברית", "תירבעב הרוש"),
            ("מבצע 🎉 היום", "םויה 🎉 עצבמ"),
            ("בוצע ✓ (50%) → הבא", "אבה → (50%) ✓ עצוב"),
            ("צ׳ק של ג׳ון", "ןו׳ג לש ק׳צ"),
            ("ארה״ב וצה\"ל", "ל\"הצו ב״הרא"),
            ("Hi שלום 🎉 עולם!", "Hi םלוע 🎉 םולש!"),
            ("مرحبا دنيا", "ايند ابحرم"),
            ("מחיר 50 ₪ בלבד", "דבלב ₪ 50 ריחמ"),
            ("דגל 🇮🇱 שלנו", "ונלש 🇮🇱 לגד"),
            // (flags are left-to-right letters)
            // (the hand's color isn't a sign of its own)
            ("שלום Dan 🇮🇱 👍🏽!", "!👍 Dan 🇮🇱 םולש"),
        ];
        let mut wrong = vec![];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for f in &fonts {
                for (text, right) in lines {
                    let (rtl, got) = (starts_rtl(text), seen(&no_wrap(ui.painter(), text, f.clone(), Color32::WHITE)));
                    let mut job = LayoutJob::default();
                    append_line(&mut job, text, &TextFormat::simple(f.clone(), Color32::WHITE), rtl);
                    let same = seen(&ui.painter().layout_job(job));
                    let right = alike(right);
                    if got != right || same != right {
                        wrong.push(format!("{:?} {text}: {got} / {same}", f.family));
                    }
                }
            }
        });
        out.textures_delta.clear();
        assert!(wrong.is_empty(), "{} of {}\n{}", wrong.len(), fonts.len() * lines.len(), wrong.join("\n"));
    }

    #[test]
    fn fix_job_reorders_mixed_greeting() {
        let j = LayoutJob::simple_singleline("Hi, יותם!".into(), FontId::default(), Color32::WHITE);
        assert_eq!(fixed(j), vec!["Hi, ", "יותם", "!"]);
        // two formats inside one RTL run: visual order flips the pieces
        let mut j = LayoutJob::default();
        j.append("דניה ", 0.0, TextFormat::default());
        j.append("דבסטני", 0.0, TextFormat { italics: true, ..Default::default() });
        assert_eq!(fixed(j), vec!["דבסטני", "דניה "]);
        // an address line forced left-to-right keeps the name before the email
        let j = LayoutJob::simple_singleline("יותם <m@x.com>".into(), FontId::default(), Color32::WHITE);
        let r = reorder(&j, Some(false));
        let v: Vec<&str> = r.sections.iter().map(|s| &r.text[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(v, vec!["יותם", " <m@x.com>"]);
    }
}
