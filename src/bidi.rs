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
use std::sync::Arc;
use unicode_bidi::BidiInfo;

fn is_rtl_char(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

pub fn has_rtl(s: &str) -> bool {
    s.chars().any(is_rtl_char)
}

/// True if the first strong character is right-to-left.
pub fn starts_rtl(s: &str) -> bool {
    for c in s.chars() {
        if is_rtl_char(c) {
            return true;
        }
        if c.is_alphabetic() {
            return false;
        }
    }
    false
}

fn mirror(c: char) -> char {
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
fn push(job: &mut LayoutJob, s: &str, fmt: &TextFormat) {
    let start = job.text.len();
    job.text.push_str(s);
    job.sections.push(LayoutSection::new(ByteIndex(start)..ByteIndex(job.text.len()), fmt.clone()));
}

/// Appends a single line (no '\n') in visual order.
fn append_line(job: &mut LayoutJob, line: &str, fmt: &TextFormat, rtl: bool) {
    if line.is_empty() {
        return;
    }
    if !has_rtl(line) {
        push(job, line, fmt);
        return;
    }
    let base = if rtl { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
    let info = BidiInfo::new(line, Some(base));
    let Some(para) = info.paragraphs.first() else {
        push(job, line, fmt);
        return;
    };
    let (levels, runs) = info.visual_runs(para, para.range.clone());
    for run in runs {
        let s = &line[run.clone()];
        if levels[run.start].is_rtl() && !has_rtl(s) {
            let rev: String = s.chars().rev().map(mirror).collect();
            push(job, &rev, fmt);
        } else {
            push(job, s, fmt);
        }
    }
}

/// Appends `text` as its own bidi island (direction from its first strong letter), like an
/// HTML span with dir=auto: for lists of names inside a left-to-right line.
pub fn append_isolated(job: &mut LayoutJob, text: &str, fmt: &TextFormat) {
    append_line(job, &text.replace('\n', " "), fmt, starts_rtl(text));
}

/// Greedy word wrap on the *logical* text. Adds an ellipsis if cut.
fn wrap(p: &Painter, text: &str, font: &FontId, width: f32, max_rows: usize) -> Vec<String> {
    let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    let mut lines: Vec<String> = vec![];
    let mut truncated = false;
    'outer: for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if line.is_empty() || measure(&cand) <= width {
                line = cand;
            } else {
                lines.push(std::mem::take(&mut line));
                if lines.len() >= max_rows {
                    truncated = true;
                    break 'outer;
                }
                line = word.to_string();
            }
        }
        lines.push(line);
        if lines.len() >= max_rows {
            truncated = text.split('\n').count() > lines.len() || truncated;
            break;
        }
    }
    lines.truncate(max_rows.max(1));
    if let Some(last) = lines.last_mut() {
        if truncated || measure(last) > width {
            let mut chars: Vec<char> = last.chars().collect();
            while !chars.is_empty() && measure(&format!("{}…", chars.iter().collect::<String>())) > width {
                chars.pop();
            }
            *last = format!("{}…", chars.iter().collect::<String>().trim_end());
        }
    }
    lines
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
    let lines = wrap(p, text, &fmt.font_id, width.max(1.0), max_rows);
    // one base direction for the whole text, so wrapped rows keep the paragraph's direction
    let rtl = starts_rtl(text);
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            push(&mut job, "\n", &fmt);
        }
        append_line(&mut job, l, &fmt, rtl);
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
            let mut pieces: Vec<(std::ops::Range<usize>, TextFormat)> = vec![];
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
                let t = &job.text[pr];
                if is_rtl && !has_rtl(t) {
                    let rev: String = t.chars().rev().map(mirror).collect();
                    push(&mut out, &rev, &f);
                } else {
                    push(&mut out, t, &f);
                }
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

/// Visual runs of one line, left to right: (byte range in `line`, is right-to-left).
fn line_runs(line: &str, rtl: bool) -> Vec<(std::ops::Range<usize>, bool)> {
    if !has_rtl(line) && !rtl {
        return vec![(0..line.len(), false)];
    }
    let base = if rtl { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
    let info = BidiInfo::new(line, Some(base));
    let Some(para) = info.paragraphs.first() else {
        return vec![(0..line.len(), false)];
    };
    let (levels, runs) = info.visual_runs(para, para.range.clone());
    runs.into_iter().map(|r| { let l = levels[r.start].is_rtl(); (r, l) }).collect()
}

/// Galley for a `TextEdit` holding RTL text.
///
/// egui's text edit maps the cursor through `galley.rows[..].glyphs[i]` = the i-th *logical*
/// character. So: lay the text out in visual order (correct picture), then replace every row's
/// glyph list with one glyph per logical character whose x is where the cursor goes *before*
/// that character (its left edge for LTR, its right edge for RTL). RTL rows are right-aligned.
///
/// `boxes` (if given) receives, per row, each logical character's (left, width) in row coordinates,
/// so selections can be painted where the characters really are.
///
/// `styles`: one format per character (bold, links…), or empty for all the same.
fn edit_galley(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32, multiline: bool, styles: &[TextFormat], mut boxes: Option<&mut Vec<Vec<(f32, f32)>>>) -> Arc<Galley> {
    let fmt = TextFormat::simple(font.clone(), color);
    let style = |i: usize| styles.get(i).unwrap_or(&fmt);
    if !has_rtl(text) {
        let mut job = if styles.is_empty() {
            LayoutJob::single_section(text.to_owned(), fmt)
        } else {
            let mut job = LayoutJob::default();
            for (f, s) in same_style(text, 0, &style) {
                push(&mut job, s, f);
            }
            job
        };
        job.wrap.max_width = if multiline { width } else { f32::INFINITY };
        job.keep_trailing_whitespace = true;
        return ui.fonts_mut(|f| f.layout_job(job));
    }
    let width = if width.is_finite() && width > 1.0 { width } else { 0.0 };
    // `first`: where `s` starts in the whole text, in characters
    let measure = |s: &str, first: usize| -> f32 {
        same_style(s, first, &style).into_iter().map(|(f, s)| ui.fonts_mut(|x| x.layout_no_wrap(s.to_owned(), f.font_id.clone(), color)).size().x).sum()
    };

    // logical rows: (text, ends with '\n', right-to-left paragraph)
    let text_rtl = starts_rtl(text);
    let paras: Vec<&str> = text.split('\n').collect();
    let mut rows: Vec<(String, bool, bool)> = vec![];
    let mut para_at = 0;
    for (pi, para) in paras.iter().enumerate() {
        let strong = para.chars().any(|c| is_rtl_char(c) || c.is_alphabetic());
        let rtl = if strong { starts_rtl(para) } else { text_rtl };
        let mut pieces: Vec<String> = vec![];
        if multiline && width > 0.0 {
            let mut cur = String::new();
            let mut at = para_at;
            for tok in para.split_inclusive(' ') {
                let cand = format!("{cur}{tok}");
                if cur.is_empty() || measure(cand.trim_end(), at) <= width {
                    cur = cand;
                } else {
                    at += cur.chars().count();
                    pieces.push(std::mem::replace(&mut cur, tok.to_string()));
                }
            }
            pieces.push(cur);
        } else {
            pieces.push(para.to_string());
        }
        para_at += para.chars().count() + 1;
        let n = pieces.len();
        let last_para = pi + 1 == paras.len();
        for (k, p) in pieces.into_iter().enumerate() {
            rows.push((p, k + 1 == n && !last_para, rtl));
        }
    }

    let mut job = LayoutJob::default();
    let mut all_runs = vec![];
    // where each row starts in the whole text, in characters
    let mut row_at = vec![];
    let mut at = 0;
    for (t, nl, _) in &rows {
        row_at.push(at);
        at += t.chars().count() + usize::from(*nl);
    }
    for (i, (t, _, rtl)) in rows.iter().enumerate() {
        if i > 0 {
            push(&mut job, "\n", &fmt);
        }
        let runs = line_runs(t, *rtl);
        for (r, is_rtl) in &runs {
            let mut pieces = same_style(&t[r.clone()], row_at[i] + t[..r.start].chars().count(), &style);
            if *is_rtl {
                pieces.reverse();
            }
            for (f, s) in pieces {
                if *is_rtl && !has_rtl(s) {
                    let rev: String = s.chars().rev().map(mirror).collect();
                    push(&mut job, &rev, f);
                } else {
                    push(&mut job, s, f);
                }
            }
        }
        all_runs.push(runs);
    }
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    let visual = ui.fonts_mut(|f| f.layout_job(job));
    if visual.rows.len() != rows.len() {
        // shouldn't happen; fall back to plain logical layout
        let mut job = LayoutJob::single_section(text.to_owned(), fmt);
        job.wrap.max_width = if multiline { width.max(1.0) } else { f32::INFINITY };
        return ui.fonts_mut(|f| f.layout_job(job));
    }

    let mut g: Galley = (*visual).clone();
    let mut right = g.rect.right();
    if let Some(b) = boxes.as_deref_mut() {
        b.clear();
    }
    for (i, (t, newline, rtl)) in rows.iter().enumerate() {
        let placed = &mut g.rows[i];
        let content_w = placed.row.size.x;
        let byte_to_char: Vec<usize> = {
            let mut v = vec![0; t.len() + 1];
            for (ci, (bi, _)) in t.char_indices().enumerate() {
                v[bi] = ci;
            }
            v
        };
        let n = t.chars().count();
        let mut geo = vec![(0.0f32, 0.0f32, false); n];
        let mut x = 0.0;
        for (r, is_rtl) in &all_runs[i] {
            let s = &t[r.clone()];
            let first = byte_to_char[r.start];
            let at = row_at[i] + first;
            let run_w = measure(s, at);
            let ws: Vec<f32> = s.chars().enumerate().map(|(j, c)| measure(&c.to_string(), at + j)).collect();
            let sum: f32 = ws.iter().sum();
            let k = if sum > 0.0 { run_w / sum } else { 1.0 };
            let mut acc = 0.0;
            for (j, w) in ws.iter().enumerate() {
                let w = w * k;
                let left = if *is_rtl { x + run_w - acc - w } else { x + acc };
                geo[first + j] = (left, w, *is_rtl);
                acc += w;
            }
            x += run_w;
        }
        let scale = if x > 0.0 { content_w / x } else { 1.0 };
        let off = if *rtl && width > content_w { width - content_w } else { 0.0 };
        if let Some(b) = boxes.as_deref_mut() {
            b.push(geo.iter().map(|&(l, w, _)| (l * scale, w * scale)).collect());
        }
        placed.pos.x += off;
        right = right.max(placed.pos.x + content_w);
        placed.ends_with_newline = *newline;
        let row = Arc::make_mut(&mut placed.row);
        if let Some(template) = row.glyphs.first().copied() {
            let vend = row.visuals.glyph_vertex_range.end as u32;
            row.glyphs = geo
                .iter()
                .zip(t.chars())
                .map(|(&(l, w, r), c)| {
                    let mut gl = template;
                    gl.chr = c;
                    gl.pos.x = if r { (l + w) * scale } else { l * scale };
                    gl.advance_width = w * scale;
                    gl.first_vertex = vend;
                    gl
                })
                .collect();
        } else {
            row.glyphs.clear();
        }
        // x_offset(end of row) is `size.x`: the logical end of an RTL row is its left edge
        if *rtl {
            row.size.x = 0.0;
        }
    }
    g.rect.max.x = right.max(width);
    g.rect.min.x = g.rect.min.x.min(0.0);
    g.mesh_bounds = g.mesh_bounds.union(g.rect);
    g.job = Arc::new(LayoutJob::single_section(text.to_owned(), fmt));
    Arc::new(g)
}

/// `s` cut where the style changes. `first`: the index of its first character for `style`.
fn same_style<'a, 'f>(s: &'a str, first: usize, style: &impl Fn(usize) -> &'f TextFormat) -> Vec<(&'f TextFormat, &'a str)> {
    let mut out: Vec<(&TextFormat, &str)> = vec![];
    let mut start = 0;
    let mut cur: Option<&TextFormat> = None;
    for (i, (b, _)) in s.char_indices().enumerate() {
        let f = style(first + i);
        if let Some(c) = cur {
            if !std::ptr::eq(c, f) && c != f {
                out.push((c, &s[start..b]));
                start = b;
                cur = Some(f);
            }
        } else {
            cur = Some(f);
        }
    }
    if let Some(c) = cur {
        out.push((c, &s[start..]));
    }
    out
}

/// Cursor index (in chars) closest to `p` (galley coordinates).
fn cursor_at(g: &Galley, p: egui::Vec2) -> usize {
    let mut base = 0;
    let mut best = (f32::INFINITY, 0usize);
    for row in &g.rows {
        let n = row.glyphs.len();
        let (top, bottom) = (row.pos.y, row.pos.y + row.size.y);
        let dy = if p.y < top { top - p.y } else if p.y > bottom { p.y - bottom } else { 0.0 };
        for k in 0..=n {
            let x = row.pos.x + row.x_offset(egui::epaint::text::CharIndex(k));
            let d = dy * 1000.0 + (x - p.x).abs();
            if d < best.0 {
                best = (d, base + k);
            }
        }
        base += n + usize::from(row.ends_with_newline);
    }
    best.1
}

/// Where the cursor sits before logical character `idx`: (row, x in galley coordinates).
fn caret_x(g: &Galley, idx: usize) -> (usize, f32) {
    let lc = g.layout_from_cursor(egui::text::CCursor::new(idx));
    let row = lc.row.min(g.rows.len().saturating_sub(1));
    match g.rows.get(row) {
        Some(r) => (row, r.pos.x + r.x_offset(lc.column)),
        None => (0, 0.0),
    }
}

/// First logical index of every row and its character count.
fn row_starts(g: &Galley) -> Vec<(usize, usize)> {
    let mut base = 0;
    g.rows
        .iter()
        .map(|r| {
            let n = r.glyphs.len();
            let out = (base, n);
            base += n + usize::from(r.ends_with_newline);
            out
        })
        .collect()
}

/// The cursor one step to the visual right (or left) of `idx`: what ←/→ should do in mixed
/// text, where "next character" and "one step right" aren't the same thing.
fn visual_step(g: &Galley, idx: usize, right: bool, total: usize) -> usize {
    let rows = row_starts(g);
    let (r, x) = caret_x(g, idx);
    let Some(&(base, n)) = rows.get(r) else { return idx };
    let mut best: Option<(f32, usize)> = None;
    for k in base..=base + n {
        if k == idx {
            continue;
        }
        let kx = caret_x(g, k).1;
        let d = if right { kx - x } else { x - kx };
        if d > 0.5 && best.is_none_or(|b| d < b.0) {
            best = Some((d, k));
        }
    }
    if let Some((_, k)) = best {
        return k;
    }
    // at the row's visual edge: continue on the next/previous row in reading order
    let row_rtl = n > 0 && caret_x(g, base).1 > caret_x(g, base + n).1;
    if right != row_rtl {
        let nl = usize::from(g.rows[r].ends_with_newline);
        (base + n + nl).min(total)
    } else if base > 0 {
        base - 1
    } else {
        idx
    }
}

/// A text box that handles Hebrew / mixed text: shows it in the right order, and makes the
/// cursor, ←/→, dragging and the selection highlight follow what's on screen.
pub fn text_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    font: FontId,
    multiline: bool,
    salt: &str,
    cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit,
) -> egui::Response {
    rich_edit(ui, text, font, multiline, salt, &|_| vec![], cfg)
}

/// [`text_edit`] with a style per character: `styles` gets the text and returns one format for
/// each of its characters (or nothing for all the same).
pub fn rich_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    font: FontId,
    multiline: bool,
    salt: &str,
    styles: &dyn Fn(&str) -> Vec<TextFormat>,
    cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit,
) -> egui::Response {
    use egui::text::{CCursor, CCursorRange};
    let id = ui.make_persistent_id(("bidi_edit", salt));
    // Mixed text: egui's own cursor/selection logic assumes left-to-right glyph order, so we
    // handle the arrows and paint the caret and selection ourselves.
    let custom = has_rtl(text);
    let focused = ui.memory(|m| m.has_focus(id));
    let mut arrows: Vec<(bool, bool)> = vec![]; // (right, shift)
    if custom && focused {
        let rtl = starts_rtl(text);
        ui.input_mut(|i| {
            i.events.retain_mut(|e| {
                if let egui::Event::Key { key: key @ (egui::Key::ArrowLeft | egui::Key::ArrowRight), pressed, modifiers, .. } = e {
                    if modifiers.ctrl || modifiers.alt || modifiers.command {
                        // word jumps stay logical; in a right-to-left line that means swapped
                        if rtl {
                            *key = if *key == egui::Key::ArrowLeft { egui::Key::ArrowRight } else { egui::Key::ArrowLeft };
                        }
                        return true;
                    }
                    if *pressed {
                        arrows.push((*key == egui::Key::ArrowRight, modifiers.shift));
                    }
                    return false;
                }
                true
            });
        });
    }
    let (pressed, shift, multi_click) = ui.input(|i| {
        let p = egui::PointerButton::Primary;
        (i.pointer.any_pressed(), i.modifiers.shift, i.pointer.button_double_clicked(p) || i.pointer.button_triple_clicked(p))
    });
    let caret_stroke = ui.visuals().text_cursor.stroke;
    let sel_fill = ui.visuals().selection.bg_fill;
    let mut boxes: Vec<Vec<(f32, f32)>> = vec![];
    let mut out = ui
        .scope(|ui| {
            if custom {
                ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
            }
            let mut lay = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, w: f32| {
                let color = ui.visuals().text_color();
                edit_galley(ui, buf.as_str(), font.clone(), color, w, multiline, &styles(buf.as_str()), Some(&mut boxes))
            };
            // one-line boxes keep their text in the middle, level with the label or icon beside them
            let te = if multiline { egui::TextEdit::multiline(text) } else { egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER) };
            cfg(te.id(id).font(font.clone()).layouter(&mut lay)).show(ui)
        })
        .inner;
    // a right click puts the cursor where it is (unless it's on the selection, which stays for
    // Copy and Cut): the spelling menu and Paste go by the cursor
    if out.response.response.secondary_clicked() {
        if let Some(p) = out.response.response.interact_pointer_pos() {
            let idx = if custom { cursor_at(&out.galley, p - out.galley_pos) } else { out.galley.cursor_from_pos(p - out.galley_pos).index.0 };
            let on_sel = out.state.cursor.char_range().is_some_and(|r| {
                let [a, b] = r.sorted_cursors();
                a.index.0 < b.index.0 && (a.index.0..=b.index.0).contains(&idx)
            });
            if !on_sel {
                out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(idx))));
                out.state.clone().store(ui.ctx(), id);
            }
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    if !custom {
        return out.response.response;
    }
    let g = &out.galley;
    let total = text.chars().count();
    let resp = &out.response.response;
    let mut st = out.state.clone();
    let mut range = st.cursor.char_range();
    let old = range.map(|r| (r.primary.index, r.secondary.index));
    if resp.is_pointer_button_down_on() && !multi_click {
        if let Some(p) = resp.interact_pointer_pos() {
            let idx = CCursor::new(cursor_at(g, p - out.galley_pos));
            range = Some(match range {
                // press: put the cursor there (shift+press extends); drag: move the free end
                Some(r) if !pressed || shift => CCursorRange { primary: idx, secondary: r.secondary, h_pos: None },
                _ => CCursorRange::one(idx),
            });
        }
    }
    for (right, sh) in arrows {
        let Some(r) = range else { break };
        let (p, s) = (r.primary.index.0, r.secondary.index.0);
        let new = if !sh && p != s {
            // collapse the selection to its left/right end
            let (px, sx) = (caret_x(g, p), caret_x(g, s));
            let p_further = if px.0 != sx.0 { (px.0 > sx.0) == right } else { (px.1 > sx.1) == right };
            CCursorRange::one(CCursor::new(if p_further { p } else { s }))
        } else {
            let to = CCursor::new(visual_step(g, p, right, total));
            if sh { CCursorRange { primary: to, secondary: r.secondary, h_pos: None } } else { CCursorRange::one(to) }
        };
        range = Some(new);
    }
    if range.map(|r| (r.primary.index, r.secondary.index)) != old {
        st.cursor.set_char_range(range);
        st.store(ui.ctx(), id);
        ui.ctx().request_repaint();
    }

    // paint the selection and the caret where the characters really are
    let painter = ui.painter_at(resp.rect);
    if let Some(r) = range {
        let [a, b] = r.sorted_cursors();
        let (a, b) = (a.index.0, b.index.0);
        let rows = row_starts(g);
        for (ri, &(base, n)) in rows.iter().enumerate() {
            let (lo, hi) = (a.max(base), b.min(base + n));
            if lo >= hi {
                continue;
            }
            let Some(bx) = boxes.get(ri) else { continue };
            let row = &g.rows[ri];
            let mut spans: Vec<(f32, f32)> = (lo..hi).filter_map(|k| bx.get(k - base)).map(|&(l, w)| (row.pos.x + l, row.pos.x + l + w)).collect();
            spans.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut merged: Vec<(f32, f32)> = vec![];
            for sp in spans {
                match merged.last_mut() {
                    Some(m) if sp.0 <= m.1 + 0.5 => m.1 = m.1.max(sp.1),
                    _ => merged.push(sp),
                }
            }
            for (l, rr) in merged {
                let rect = egui::Rect::from_min_max(out.galley_pos + egui::vec2(l, row.pos.y), out.galley_pos + egui::vec2(rr, row.pos.y + row.size.y));
                painter.rect_filled(rect, 0.0, sel_fill.gamma_multiply(0.5));
            }
        }
        if resp.has_focus() {
            let (ri, x) = caret_x(g, r.primary.index.0);
            if let Some(row) = g.rows.get(ri) {
                let top = out.galley_pos + egui::vec2(x, row.pos.y);
                painter.line_segment([top, top + egui::vec2(0.0, row.size.y)], caret_stroke);
            }
        }
    }
    out.response.response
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
    }

    fn fixed(job: LayoutJob) -> Vec<String> {
        let j = reorder(&job, None);
        j.sections.iter().map(|s| j.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect()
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
