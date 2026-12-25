//! Where a line of a mail may end, the way browsers do it. (egui only breaks at spaces.) What may
//! stand at the end of a line was measured in Chromium, character by character.

use unicode_segmentation::UnicodeSegmentation;

/// How a stretch of text is broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wrap {
    #[default]
    Words,
    /// not at all (`white-space: nowrap`)
    Never,
    /// between words, but its column needn't be as wide as a word (`word-break: break-word`)
    Loose,
    /// between any two letters (`word-break: break-all`)
    Letters,
}

/// What a character is to the end of a line.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Letter,
    /// Chinese, Japanese, Korean and emoji: lines may end on either side
    Sign,
    /// "—"
    Long,
    /// "–" and "־"
    Dash,
    /// spaces of a fixed width, "|"
    After,
    /// "…", "!", "?" and closing brackets of the East
    Stop,
    /// ".", ",", ")"
    Comma,
    Slash,
    /// "$", "₪"
    Prefix,
    /// "%", "°"
    Suffix,
    Open,
    /// opening brackets of the East
    Wide,
    /// spaces that keep words together
    Glue,
    /// quotation marks
    Quote,
    /// U+200B, which is there for this
    Zero,
}

fn kind(c: char) -> Kind {
    use Kind::*;
    match c {
        '(' | '[' | '{' => Open,
        '$' | '+' | '\\' => Prefix,
        '%' => Suffix,
        ')' | ']' | ',' | '.' | ':' | ';' => Comma,
        '!' | '?' | '}' => Stop,
        '/' => Slash,
        '-' => Dash,
        '|' => After,
        '"' | '\'' => Quote,
        '\0'..='\u{9f}' => Letter,
        _ => match c as u32 {
            0xa0 | 0x2007 | 0x2011 | 0x202f => Glue,
            0xab | 0xbb | 0x2018 | 0x2019 | 0x201b..=0x201d | 0x201f | 0x2039 | 0x203a | 0x200d | 0x2060 | 0x275b..=0x2760 | 0xfeff => Quote,
            0xa1 | 0xbf | 0x201a | 0x201e | 0x2045 | 0x207d | 0x208d | 0x2308 | 0x230a | 0x2768 | 0x276a | 0x276c | 0x276e | 0x2770 | 0x2772 | 0x2774 | 0x27e6 | 0x27e8 | 0x27ea => Open,
            0xa2 | 0xb0 | 0x609..=0x60b | 0x66a | 0x2030..=0x2037 | 0x2057 | 0x20a7 | 0x20b6 | 0x20bb | 0x20be | 0x20c0 | 0x2103 | 0x2109 | 0xfe6a | 0xff05 | 0xffe0 => Suffix,
            0xa3..=0xa5 | 0xb1 | 0x58f | 0x20a0..=0x20bf | 0x2116 | 0x2212 | 0x2213 | 0xfe69 | 0xff04 | 0xffe1 | 0xffe5 | 0xffe6 => Prefix,
            0x37e | 0x589 | 0x60c | 0x60d | 0x2044 => Comma,
            0x58a | 0x5be | 0x2010 | 0x2012 | 0x2013 => Dash,
            0x2014 => Long,
            0x200b => Zero,
            0xad | 0x2000..=0x200a | 0x2027..=0x2029 | 0x2056 | 0x2058..=0x205b | 0x205d..=0x205f | 0x2800 | 0x3000 => After,
            0x61b | 0x61d..=0x61f | 0x6d4 | 0x2024..=0x2026 | 0x203c | 0x203d | 0x2046..=0x2049 | 0x207e | 0x208e | 0x22ef | 0x2309 | 0x230b | 0x232a | 0x2762 | 0x2763 | 0x2769 | 0x276b | 0x276d | 0x276f | 0x2771 | 0x2773 | 0x2775 | 0x27e7 | 0x27e9 | 0x27eb => Stop,
            0x3001 | 0x3002 | 0x3005 | 0x3009 | 0x300b | 0x300d | 0x300f | 0x3011 | 0x3015 | 0x3017 | 0x3019 | 0x301b | 0x301c | 0x301e | 0x301f | 0x303b | 0x303c | 0x309b..=0x309e | 0x30a0 | 0x30fb | 0x30fd | 0x30fe => Stop,
            0xfe50 | 0xfe52..=0xfe57 | 0xfe5a | 0xfe5c | 0xfe5e | 0xff01 | 0xff09 | 0xff0c | 0xff0e | 0xff1a | 0xff1b | 0xff1f | 0xff3d | 0xff5d | 0xff60 | 0xff61 | 0xff63..=0xff65 | 0xff9e | 0xff9f => Stop,
            0xb4 | 0x2c8 | 0x2cc | 0x2df | 0x2329 | 0x3008 | 0x300a | 0x300c | 0x300e | 0x3010 | 0x3014 | 0x3016 | 0x3018 | 0x301a | 0x301d | 0xfe59 | 0xfe5b | 0xfe5d | 0xff08 | 0xff3b | 0xff5b | 0xff5f | 0xff62 => Wide,
            0x231a | 0x231b | 0x23f0..=0x23f3 | 0x2600..=0x2603 | 0x2614 | 0x2615 | 0x2618 | 0x261a..=0x261f | 0x2639..=0x263b | 0x2668 | 0x267f | 0x26bd..=0x26c8 | 0x26cd | 0x26cf..=0x26d1 | 0x26d3 | 0x26d4 | 0x26d8 | 0x26d9 | 0x26dc | 0x26df..=0x26e1 | 0x26ea | 0x26f1..=0x26f5 | 0x26f7..=0x26fa | 0x26fd..=0x2704 | 0x2708..=0x270d | 0x2764 => Sign,
            0x1100..=0x115f | 0x2e80..=0x9fff | 0xa000..=0xa4cf | 0xa960..=0xa97f | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff02..=0xffee => Sign,
            0x1f000..=0x1faff | 0x20000..=0x3fffd => Sign,
            // a picture, or a box in the line
            0xfffc => Sign,
            _ => Letter,
        },
    }
}

/// May a line end between `c` and `next`? `before` is what stands before `c`.
fn may(before: Option<char>, c: char, next: char) -> bool {
    use Kind::*;
    let space = |c: char| c == ' ' || c == '\t';
    if space(c) || space(next) {
        return !space(next);
    }
    if c.is_ascii() && next.is_ascii() {
        return match c {
            // (a minus stays with its number, but "2026-12-25" may be cut)
            '-' => !"!$),./:;?]}".contains(next) && (!next.is_ascii_digit() || before.is_some_and(|b| b.is_ascii_alphanumeric())),
            '?' => !"!\"'),./:;?]}".contains(next),
            _ => "(<[{".contains(next) && !c.is_ascii_alphanumeric() && !"$'(/<@[^_`{".contains(c),
        };
    }
    let n = kind(next);
    match kind(c) {
        Zero => true,
        Glue | Quote | Open | Wide => false,
        _ if matches!(n, Zero | Dash | After | Stop | Comma | Slash | Quote) => false,
        k if n == Glue => matches!(k, Dash | After),
        Letter => matches!(n, Sign | Long | Wide),
        Sign => n != Suffix,
        Long => n != Long,
        // ("ה-iPhone" may be cut behind its hyphen, "-ים" may not, and "בן-5" isn't either)
        Dash => n != Letter || !next.is_ascii_digit() && before.is_some_and(|b| b != '-' && !b.is_whitespace()),
        After | Stop => true,
        Slash => !matches!(next as u32, 0x5d0..=0x5f2 | 0xfb1d..=0xfb4f),
        Comma | Suffix => n != Letter,
        Prefix => !matches!(n, Letter | Sign),
    }
}

/// The places in a text where a line may begin.
pub fn chances(text: &str, wrap: Wrap) -> Vec<usize> {
    let mut out = vec![];
    let (mut before, mut last) = (None, None::<char>);
    let mut one = |i: usize, c: char| {
        if let Some(l) = last {
            let any = wrap == Wrap::Letters && !matches!(c, ' ' | '\t') && !matches!(kind(c), Kind::Comma | Kind::Stop | Kind::Glue) && !matches!(kind(l), Kind::Open | Kind::Glue);
            if wrap != Wrap::Never && (any || may(before, l, c)) {
                out.push(i);
            }
        }
        (before, last) = (last, Some(c));
    };
    if text.is_ascii() {
        text.bytes().enumerate().for_each(|(i, b)| one(i, b as char));
    } else {
        text.grapheme_indices(true).for_each(|(i, g)| one(i, g.chars().next().unwrap_or(' ')));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Chromium does it.
    #[test]
    fn like_a_browser() {
        for (text, parts) in [
            ("ה-iPhone", vec!["ה-", "iPhone"]),
            ("תל-אביב", vec!["תל-", "אביב"]),
            ("בן-5", vec!["בן-5"]),
            ("5-א", vec!["5-", "א"]),
            ("www.x.co.il/a-b_c?d=e&f=g#h", vec!["www.x.co.il/a-", "b_c?", "d=e&f=g#h"]),
            ("2026-12-25 at -5", vec!["2026-", "12-", "25 ", "at ", "-5"]),
            ("א/ב, שלום,עולם!", vec!["א/ב, ", "שלום,עולם!"]),
            ("a—b a–b wait…what don’t", vec!["a", "—", "b ", "a–", "b ", "wait…", "what ", "don’t"]),
            ("(a)(b) C:\\a\\b 100%-צמר", vec!["(a)", "(b) ", "C:\\a\\b ", "100%-", "צמר"]),
            ("א–ב א—ב א־ב", vec!["א–", "ב ", "א", "—", "ב ", "א־", "ב"]),
            ("50 ₪, $-5 ₪50", vec!["50 ", "₪, ", "$-5 ", "₪50"]),
            ("a😀b 👍🏽👍🏽 👨‍👩‍👧x 🇮🇱🇮🇱", vec!["a", "😀", "b ", "👍🏽", "👍🏽 ", "👨‍👩‍👧", "x ", "🇮🇱", "🇮🇱"]),
            ("漢字、漢字。 한국 (漢)", vec!["漢", "字、", "漢", "字。 ", "한", "국 ", "(漢)"]),
            ("a\u{a0}b\u{200b}c  d", vec!["a\u{a0}b\u{200b}", "c  ", "d"]),
        ] {
            let mut at = 0;
            let mut got = vec![];
            for b in chances(text, Wrap::Words).into_iter().chain([text.len()]) {
                got.push(&text[at..b]);
                at = b;
            }
            assert_eq!(got, parts);
        }
        assert_eq!(chances("ab, (c) d", Wrap::Letters), [1, 4, 8]);
        assert!(chances("a b-c", Wrap::Never).is_empty());
    }
}
