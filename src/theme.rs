//! Colors (Gmail's look, light and dark), fonts (Windows system fonts) and egui style.

use crate::frames::contrast;
use crate::ground::Ground;
use egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme};
use std::path::PathBuf;
use std::sync::Arc;

/// Segoe Fluent Icons / Segoe MDL2 Assets code points (ship with Windows).
pub(crate) use crate::icons as icon;

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    /// window background around the panels
    pub bg: Color32,
    /// the list / reading panel
    pub panel: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub hover: Color32,
    /// selected item in the left column
    pub nav_on: Color32,
    pub nav_on_text: Color32,
    pub compose: Color32,
    pub compose_text: Color32,
    pub search: Color32,
    pub search_focus: Color32,
    /// list row for a read conversation
    pub row_read: Color32,
    pub row_unread: Color32,
    pub row_selected: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub link: Color32,
    pub star: Color32,
    pub important: Color32,
    pub red: Color32,
    pub chip: Color32,
    pub tooltip: Color32,
    pub tooltip_text: Color32,
    pub field: Color32,
    /// What's behind everything: `bg`, or a gradient (`bg` is the title bar's color then).
    pub ground: Ground,
    /// What the list and the mails lie on: `panel`, or one that lets the gradient through a little
    /// (`panel` is what that looks like on the whole).
    pub sheet: Color32,
    /// On the background: the search box and the account, and the folder that's open.
    pub boxed: Color32,
    pub here: Color32,
    pub here_text: Color32,
    /// The main buttons, from left to right, and their text.
    pub main: [Color32; 2],
    pub main_text: Color32,
    /// The top of a window a message is written in, from left to right.
    pub bar: [Color32; 2],
}

impl Pal {
    /// Whether it's a theme with a gradient.
    pub fn sweeps(&self) -> bool {
        matches!(self.ground, Ground::Sweep { .. })
    }

    /// "Compose": from left to right, and its text.
    pub fn compose_btn(&self) -> ([Color32; 2], Color32) {
        if self.sweeps() { (self.main, self.main_text) } else { ([self.compose; 2], self.compose_text) }
    }

    /// A row of the list: what it looks like, and what it takes for that on the sheet.
    pub fn row(&self, unread: bool, selected: bool, open: bool) -> (Color32, Color32) {
        let c = match (selected, open, unread) {
            (true, ..) => self.row_selected,
            (_, true, _) if self.dark => mix(self.panel, self.nav_on, 0.55),
            (_, true, _) => self.nav_on,
            (.., true) => self.row_unread,
            _ => self.row_read,
        };
        let on = match (selected || open, unread) {
            _ if !self.sweeps() => c,
            (true, _) => c.gamma_multiply(0.75),
            (_, true) => Color32::from_white_alpha(if self.dark { 14 } else { 150 }),
            _ => Color32::TRANSPARENT,
        };
        (c, on)
    }

    /// The fields that only differ from the others in themes that aren't plain.
    fn plain(self) -> Pal {
        Pal {
            ground: Ground::Flat(self.bg),
            sheet: self.panel,
            boxed: self.search,
            here: self.nav_on,
            here_text: self.nav_on_text,
            main: [self.accent; 2],
            main_text: self.accent_text,
            bar: [if self.dark { self.compose } else { self.row_read }; 2],
            ..self
        }
    }
}

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// What the pointer is on gets a veil of the text's color: it shows on every ground (the list, a
/// menu, a chosen row).
fn over(text: Color32, dark: bool) -> Color32 {
    text.gamma_multiply(if dark { 0.1 } else { 0.09 })
}

fn gmail(dark: bool) -> Pal {
    if dark {
        Pal {
            dark,
            bg: hex(0x111111),
            panel: hex(0x1f1f1f),
            line: hex(0x3c3c3c),
            text: hex(0xe3e3e3),
            dim: hex(0xc4c7c5),
            faint: hex(0x8e918f),
            hover: over(hex(0xe3e3e3), dark),
            nav_on: hex(0x004a77),
            nav_on_text: hex(0xc2e7ff),
            compose: hex(0x37393b),
            compose_text: hex(0xe3e3e3),
            search: hex(0x2a2a2a),
            search_focus: hex(0x303134),
            row_read: hex(0x1f1f1f),
            row_unread: hex(0x2a2b2d),
            row_selected: hex(0x004a77),
            accent: hex(0xa8c7fa),
            accent_text: hex(0x062e6f),
            link: hex(0x7cacf8),
            star: hex(0xfdd663),
            important: hex(0xfdd663),
            red: hex(0xf28b82),
            chip: hex(0x3c3c3c),
            tooltip: hex(0xe3e3e3),
            tooltip_text: hex(0x1f1f1f),
            field: hex(0x2a2a2a),
            ..NONE
        }
        .plain()
    } else {
        Pal {
            dark,
            bg: hex(0xf6f8fc),
            panel: hex(0xffffff),
            line: hex(0xe0e0e0),
            text: hex(0x1f1f1f),
            dim: hex(0x444746),
            faint: hex(0x747775),
            hover: over(hex(0x1f1f1f), dark),
            nav_on: hex(0xd3e3fd),
            nav_on_text: hex(0x041e49),
            compose: hex(0xc2e7ff),
            compose_text: hex(0x001d35),
            search: hex(0xe9eef6),
            search_focus: hex(0xffffff),
            row_read: hex(0xf2f6fc),
            row_unread: hex(0xffffff),
            row_selected: hex(0xc2dbff),
            accent: hex(0x0b57d0),
            accent_text: hex(0xffffff),
            link: hex(0x0b57d0),
            star: hex(0xf4b400),
            important: hex(0xf2c100),
            red: hex(0xd93025),
            chip: hex(0xe8eaed),
            tooltip: hex(0x3c4043),
            tooltip_text: hex(0xffffff),
            field: hex(0xffffff),
            ..NONE
        }
        .plain()
    }
}

/// To begin a palette with.
const NONE: Pal = {
    let c = Color32::BLACK;
    Pal { dark: true, bg: c, panel: c, line: c, text: c, dim: c, faint: c, hover: c, nav_on: c, nav_on_text: c, compose: c, compose_text: c, search: c, search_focus: c, row_read: c, row_unread: c, row_selected: c, accent: c, accent_text: c, link: c, star: c, important: c, red: c, chip: c, tooltip: c, tooltip_text: c, field: c, ground: Ground::Flat(c), sheet: c, boxed: c, here: c, here_text: c, main: [c; 2], main_text: c, bar: [c; 2] }
};

/// A color theme. Each has a light and a dark version, so "Same as Windows" keeps working.
pub struct Look {
    /// in the settings
    pub id: &'static str,
    pub name: &'static str,
    of: Of,
}

/// What a theme's colors are made of.
enum Of {
    Gmail,
    /// Pure black in dark mode (nice on OLED), plain greys in light mode.
    Black,
    /// The hue in degrees, and how colorful it is (0 to 1).
    Hue(f32, f32),
    /// Colors of their own, dark and light.
    Own(Own, Own),
    /// A gradient behind everything, dark and light. (The hue and how colorful: for what lies on it.)
    Sweep(f32, f32, Blend, Blend),
}

/// Behind the panel, the panel, an unread row; text, dim text; what's chosen; two colors that stand
/// out (links and the like have the first, the main buttons go from one to the other).
struct Own([u32; 8]);

/// The window's corners (top left, top right, bottom left, bottom right), and the main buttons'
/// two ends.
struct Blend([u32; 4], [u32; 2]);

const fn hue(id: &'static str, name: &'static str, h: f32, k: f32) -> Look {
    Look { id, name, of: Of::Hue(h, k) }
}

const fn own(id: &'static str, name: &'static str, dark: [u32; 8], light: [u32; 8]) -> Look {
    Look { id, name, of: Of::Own(Own(dark), Own(light)) }
}

const fn sweep(id: &'static str, name: &'static str, (h, k): (f32, f32), dark: ([u32; 4], [u32; 2]), light: ([u32; 4], [u32; 2])) -> Look {
    Look { id, name, of: Of::Sweep(h, k, Blend(dark.0, dark.1), Blend(light.0, light.1)) }
}

/// The themes, as Settings show them.
pub const THEMES: [(&str, &[Look]); 3] = [("Gradients", &SWEEPS), ("One color", &HUES), ("Classics", &CLASSICS)];

const HUES: [Look; 24] = [
    Look { id: "default", name: "Gmail", of: Of::Gmail },
    Look { id: "graphite", name: "Black", of: Of::Black },
    hue("slate", "Slate", 215.0, 0.3),
    hue("cherry", "Cherry", 352.0, 0.9),
    hue("coral", "Coral", 8.0, 0.95),
    hue("sunset", "Sunset", 18.0, 1.0),
    hue("amber", "Amber", 40.0, 1.0),
    hue("lemon", "Lemon", 52.0, 0.9),
    hue("lime", "Lime", 85.0, 0.7),
    hue("forest", "Forest", 130.0, 0.75),
    hue("mint", "Mint", 155.0, 0.8),
    hue("teal", "Teal", 178.0, 0.9),
    hue("ocean", "Ocean", 198.0, 1.0),
    hue("sky", "Sky", 210.0, 0.7),
    hue("cobalt", "Cobalt", 224.0, 1.0),
    hue("indigo", "Indigo", 242.0, 0.9),
    hue("lavender", "Lavender", 258.0, 0.75),
    hue("violet", "Violet", 270.0, 1.0),
    hue("grape", "Grape", 285.0, 0.85),
    hue("orchid", "Orchid", 304.0, 0.8),
    hue("fuchsia", "Fuchsia", 318.0, 1.0),
    hue("rose", "Rose", 330.0, 0.8),
    hue("sepia", "Sepia", 35.0, 0.45),
    hue("coffee", "Coffee", 22.0, 0.4),
];

/// Palettes many know from their code editor.
const CLASSICS: [Look; 6] = [
    own("nord", "Nord", [0x2e3440, 0x363d4a, 0x414a5a, 0xeceff4, 0xd0d6e2, 0x4d6384, 0x88c0d0, 0x81a1c1], [0xe0e5ed, 0xf6f8fa, 0xffffff, 0x2e3440, 0x4c566a, 0xc3d2e4, 0x41668f, 0x5477a3]),
    own("dracula", "Dracula", [0x21222c, 0x282a36, 0x343746, 0xf8f8f2, 0xc6c8d6, 0x4b4e70, 0xbd93f9, 0xff79c6], [0xece7d3, 0xfffbeb, 0xffffff, 0x1f1f1f, 0x57523c, 0xd6d0f0, 0x644ac9, 0xa3144d]),
    own("tokyonight", "Tokyo Night", [0x13131b, 0x1a1b26, 0x24283b, 0xc0caf5, 0xa9b1d6, 0x2e3c64, 0x7aa2f7, 0xbb9af7], [0xd0d5e3, 0xf0f2f8, 0xffffff, 0x343b58, 0x4c5479, 0xc0cdee, 0x2f5bc4, 0x7847bd]),
    own("catppuccin", "Catppuccin", [0x11111b, 0x1e1e2e, 0x2a2a3d, 0xcdd6f4, 0xb0b8d4, 0x473f63, 0xcba6f7, 0xf5c2e7], [0xdce0e8, 0xf4f5f8, 0xffffff, 0x4c4f69, 0x5c5f77, 0xdccbf8, 0x8839ef, 0x1e66f5]),
    own("gruvbox", "Gruvbox", [0x1d2021, 0x282828, 0x363230, 0xebdbb2, 0xcdbd98, 0x574b3a, 0xfabd2f, 0xfe8019], [0xf0e2b6, 0xfbf1c7, 0xfffae0, 0x3c3836, 0x665c54, 0xecd9a0, 0xaf3a03, 0x9a5f0c]),
    own("solarized", "Solarized", [0x00212b, 0x002b36, 0x0a3d4a, 0xeee8d5, 0xa3b1b1, 0x0f5264, 0x3cc4b8, 0x5bb0ea], [0xeee8d5, 0xfdf6e3, 0xffffff, 0x073642, 0x4f646b, 0xcfe3e6, 0x1a6aa6, 0x1d7a72]),
];

const SWEEPS: [Look; 24] = [
    sweep("afterglow", "Afterglow", (325.0, 0.9), ([0x5b1a7a, 0xc9462b, 0x2a1259, 0xb8175a], [0xc7360f, 0xb0189a]), ([0xffd0e8, 0xffd3ad, 0xe4c8ff, 0xffb9c6], [0xc7360f, 0xb0189a])),
    sweep("nebula", "Nebula", (280.0, 0.9), ([0x2b1a6b, 0x7a1f8f, 0x14123d, 0xa8246c], [0x7c3aed, 0xcf2272]), ([0xd9ccff, 0xf3c4f0, 0xc9d4ff, 0xffc2dc], [0x7c3aed, 0xcf2272])),
    sweep("ultraviolet", "Ultraviolet", (265.0, 1.0), ([0x4a0fa8, 0x2342d6, 0x26086b, 0x8a1fd0], [0x8b2fe6, 0x3a55e8]), ([0xdcc8ff, 0xc2ccff, 0xeacdff, 0xd4b8ff], [0x7a28d6, 0x3450dc])),
    sweep("synthwave", "Synthwave", (300.0, 1.0), ([0x2a0a5e, 0xc0179a, 0x1b0f4f, 0x1465b8], [0xd01c86, 0x5b3fe0]), ([0xe3ccff, 0xffb8e6, 0xcfd0ff, 0xb5e0ff], [0xd01c86, 0x5b3fe0])),
    sweep("bubblegum", "Bubblegum", (320.0, 0.9), ([0xa3206f, 0x7a35cc, 0x7a1552, 0x4a3ac0], [0xc92a7e, 0x7a3fe0]), ([0xffc4e4, 0xe0ccff, 0xffd6e8, 0xcfd0ff], [0xc92a7e, 0x7a3fe0])),
    sweep("cottoncandy", "Cotton candy", (300.0, 0.7), ([0x7a2f6e, 0x3a5fb0, 0x5b2a86, 0x1f7f95], [0xbf3787, 0x4263d6]), ([0xffd1ec, 0xcfe0ff, 0xf6ccff, 0xbfeaff], [0xbf3787, 0x4263d6])),
    sweep("aurora", "Aurora", (170.0, 0.8), ([0x0b4a4f, 0x1d4a9f, 0x0c5c3f, 0x5a1f9a], [0x0a7a5a, 0x3557d6]), ([0xbff0e4, 0xc4d8ff, 0xc9f5c9, 0xdcc8ff], [0x0a7a5a, 0x3557d6])),
    sweep("mermaid", "Mermaid", (200.0, 0.8), ([0x0b5a68, 0x5a3fb8, 0x083f5c, 0xb03a90], [0x0b7a86, 0x8a3fc8]), ([0xb8f0ee, 0xd8ccff, 0xbce0ff, 0xffc8ec], [0x0b7a86, 0x8a3fc8])),
    sweep("lagoon", "Lagoon", (190.0, 1.0), ([0x05505f, 0x0e8078, 0x0a2a5e, 0x0b5f8a], [0x0b7285, 0x1f5fd6]), ([0xbdeef2, 0xb5f0de, 0xbcd6ff, 0xb3e4ff], [0x0b7285, 0x1f5fd6])),
    sweep("deepsea", "Deep sea", (215.0, 1.0), ([0x0b2a66, 0x0f63b0, 0x071737, 0x0a6a78], [0x1b5fc4, 0x0b7a86]), ([0xc4dcff, 0xb4eaf8, 0xd0d8ff, 0xb8f0ea], [0x1b5fc4, 0x0b7a86])),
    sweep("midnight", "Midnight", (232.0, 0.8), ([0x0d1330, 0x1f2f73, 0x080a18, 0x33205e], [0x3b55d0, 0x6541d0]), ([0xd8e0fa, 0xc8d6ff, 0xe4e6f6, 0xd8d0fa], [0x3b55d0, 0x6541d0])),
    sweep("twilight", "Twilight", (255.0, 0.8), ([0x1f2470, 0x6a2a86, 0x10143a, 0xc04a3a], [0x4f46c8, 0xc23b52]), ([0xcfd6ff, 0xe8ccfa, 0xdfe4ff, 0xffd2c4], [0x4f46c8, 0xc23b52])),
    sweep("tropical", "Tropical", (340.0, 0.8), ([0x9c1f5e, 0xc85a14, 0x5a1a80, 0x0c7a78], [0xc42a5e, 0x0f7a78]), ([0xffc6da, 0xffdca0, 0xe6ccff, 0xb8f0e4], [0xc42a5e, 0x0f7a78])),
    sweep("lava", "Lava", (10.0, 0.9), ([0x6a1010, 0xc8480c, 0x240a18, 0xa3153c], [0xc23a0c, 0xb5123c]), ([0xffd2c7, 0xffc49a, 0xffd7dc, 0xffb3bd], [0xc23a0c, 0xb5123c])),
    sweep("goldenhour", "Golden hour", (28.0, 0.9), ([0x8a3210, 0xab6809, 0x4a1538, 0xb0304c], [0xb0500a, 0xb82a4e]), ([0xffd9b8, 0xffe9a3, 0xffd0dc, 0xffc09a], [0xb0500a, 0xb82a4e])),
    sweep("peach", "Peach", (8.0, 0.8), ([0x8c3338, 0xc05a50, 0x5a1f4a, 0x9a3a86], [0xc4432e, 0xa8387f]), ([0xffdcc8, 0xffc8d4, 0xffe6c8, 0xf0ccff], [0xc4432e, 0xa8387f])),
    sweep("berry", "Berry", (325.0, 0.9), ([0x5a0f3c, 0xa3154f, 0x2a0f4a, 0x6a1b9a], [0xbe185d, 0x7e22ce]), ([0xffcfe0, 0xffbcd0, 0xead0ff, 0xf0c0ff], [0xbe185d, 0x7e22ce])),
    sweep("prism", "Prism", (260.0, 0.5), ([0x8c1a44, 0x1f62c8, 0x7a4408, 0x187a50], [0xc22a5e, 0x1f66c4]), ([0xffccd5, 0xc2dcff, 0xffe3b0, 0xc4f2d0], [0xc22a5e, 0x1f66c4])),
    sweep("rainforest", "Rainforest", (150.0, 0.8), ([0x0c4a32, 0x4f8a1c, 0x07302f, 0x0f6b5c], [0x157a38, 0x0d7070]), ([0xc8f0d0, 0xdcf2b0, 0xb5ecdc, 0xb8f0c8], [0x157a38, 0x0d7070])),
    sweep("jade", "Jade", (160.0, 0.9), ([0x06594a, 0x0a8a5a, 0x05302f, 0x0a5a80], [0x0a7a5a, 0x0f6a94]), ([0xb8f2dc, 0xc6f5c4, 0xb4ecec, 0xb8e4ff], [0x0a7a5a, 0x0f6a94])),
    sweep("citrus", "Citrus", (75.0, 0.8), ([0x245a10, 0x9c6a06, 0x0f5a3a, 0xb85210], [0x3f7a10, 0xa85a08]), ([0xe0f5a8, 0xffec9c, 0xc2f2bc, 0xffd6a0], [0x3f7a10, 0xa85a08])),
    sweep("glacier", "Glacier", (205.0, 0.5), ([0x24486a, 0x3f7f98, 0x1a2745, 0x56659a], [0x2f6a94, 0x5566b8]), ([0xd8eaf6, 0xc4ecf4, 0xe6eefa, 0xd6dcfa], [0x2f6a94, 0x5566b8])),
    sweep("mocha", "Mocha", (22.0, 0.5), ([0x4a2f24, 0x86593a, 0x261a1c, 0x6a3f4e], [0x8f5a34, 0x8a4560]), ([0xf2e0d0, 0xf6e6c4, 0xf0dcd8, 0xe8d0c0], [0x8f5a34, 0x8a4560])),
    sweep("smoke", "Smoke", (220.0, 0.15), ([0x2c3038, 0x5a6272, 0x15171b, 0x3c4458], [0x4a5a78, 0x5c5478]), ([0xe2e6ec, 0xd4dae4, 0xf0f1f4, 0xdadce8], [0x4a5a78, 0x5c5478])),
];

fn look(id: &str) -> Option<&'static Look> {
    THEMES.iter().flat_map(|g| g.1).find(|t| t.id == id)
}

pub fn theme_name(id: &str) -> &'static str {
    look(id).map_or("Gmail", |t| t.name)
}

fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s.clamp(0.0, 1.0);
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(f(r), f(g), f(b))
}

/// Blend two colors (t = 0 gives `a`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// `c`, as much lighter or darker as it takes for a text of the one color to be read on the other.
fn clear(c: Color32, other: Color32) -> Color32 {
    let end = if contrast(other, Color32::WHITE) > contrast(other, Color32::BLACK) { Color32::WHITE } else { Color32::BLACK };
    (0..20).map(|i| mix(c, end, i as f32 / 20.0)).find(|c| contrast(*c, other) >= 4.6).unwrap_or(end)
}

pub fn pal(dark: bool, theme: &str) -> Pal {
    match look(theme).map(|t| &t.of) {
        None | Some(Of::Gmail) => gmail(dark),
        Some(Of::Hue(h, k)) => tinted(dark, *h, *k).plain(),
        Some(Of::Black) => black(dark).plain(),
        Some(Of::Own(d, l)) => with_own(dark, if dark { d } else { l }),
        Some(Of::Sweep(h, k, d, l)) => with_sweep(dark, *h, *k, if dark { d } else { l }),
    }
}

/// Everything in one hue (`h` degrees), more or less colorful (`k`, 0 to 1).
fn tinted(dark: bool, h: f32, k: f32) -> Pal {
    let s = |v: f32| v * k;
    let base = gmail(dark);
    if dark {
        Pal {
            dark,
            bg: hsl(h, s(0.35), 0.075),
            panel: hsl(h, s(0.25), 0.12),
            line: hsl(h, s(0.12), 0.24),
            text: hsl(h, s(0.15), 0.91),
            dim: hsl(h, s(0.10), 0.79),
            faint: hsl(h, s(0.06), 0.57),
            hover: over(hsl(h, s(0.15), 0.91), dark),
            nav_on: hsl(h, s(0.75), 0.25),
            nav_on_text: hsl(h, s(0.9), 0.88),
            compose: hsl(h, s(0.45), 0.24),
            compose_text: hsl(h, s(0.15), 0.92),
            search: hsl(h, s(0.22), 0.16),
            search_focus: hsl(h, s(0.16), 0.19),
            row_read: hsl(h, s(0.25), 0.12),
            row_unread: hsl(h, s(0.24), 0.165),
            row_selected: clear(hsl(h, s(0.75), 0.25), hsl(h, s(0.10), 0.79)),
            accent: if k > 0.0 { hsl(h, 0.85, 0.80) } else { hex(0xe3e3e3) },
            accent_text: if k > 0.0 { hsl(h, 0.9, 0.14) } else { hex(0x111111) },
            link: if k > 0.0 { hsl(h, 0.85, 0.72) } else { base.link },
            chip: hsl(h, s(0.12), 0.24),
            tooltip: hsl(h, s(0.15), 0.91),
            tooltip_text: hsl(h, s(0.25), 0.12),
            field: hsl(h, s(0.22), 0.16),
            ..base
        }
    } else {
        Pal {
            dark,
            bg: hsl(h, s(0.65), 0.925),
            panel: hsl(h, s(0.5), 0.995),
            line: hsl(h, s(0.3), 0.85),
            text: hsl(h, s(0.25), 0.12),
            dim: hsl(h, s(0.12), 0.28),
            faint: hsl(h, s(0.08), 0.46),
            hover: over(hsl(h, s(0.25), 0.12), dark),
            nav_on: hsl(h, s(0.85), 0.81),
            nav_on_text: hsl(h, s(0.9), 0.15),
            compose: hsl(h, s(0.9), 0.78),
            compose_text: hsl(h, s(0.9), 0.12),
            search: hsl(h, s(0.6), 0.895),
            search_focus: hsl(h, s(0.5), 0.995),
            row_read: hsl(h, s(0.6), 0.955),
            row_unread: hsl(h, s(0.5), 0.995),
            row_selected: clear(hsl(h, s(0.9), 0.80), hsl(h, s(0.12), 0.28)),
            accent: if k > 0.0 { clear(hsl(h, 0.85, 0.38), hex(0xf4f4f4)) } else { hex(0x1f1f1f) },
            accent_text: hex(0xffffff),
            link: if k > 0.0 { clear(hsl(h, 0.85, 0.36), hex(0xf4f4f4)) } else { base.link },
            chip: hsl(h, s(0.4), 0.88),
            tooltip: hsl(h, s(0.15), 0.24),
            tooltip_text: hex(0xffffff),
            field: hsl(h, s(0.5), 0.995),
            ..base
        }
    }
}

fn black(dark: bool) -> Pal {
    let p = tinted(dark, 0.0, 0.0);
    if dark {
        Pal { bg: hex(0x000000), panel: hex(0x000000), row_read: hex(0x000000), row_unread: hex(0x121212), search: hex(0x141414), field: hex(0x141414), compose: hex(0x1e1e1e), line: hex(0x2a2a2a), ..p }
    } else {
        Pal { nav_on: hex(0xdddddd), nav_on_text: hex(0x111111), compose: hex(0x1f1f1f), compose_text: hex(0xffffff), row_selected: hex(0xd6d6d6), ..p }
    }
}

fn with_own(dark: bool, own: &Own) -> Pal {
    let [bg, panel, raised, text, dim, on, accent, second] = own.0.map(hex);
    let on = clear(on, dim);
    let base = gmail(dark);
    let p = Pal {
        dark,
        bg,
        panel,
        line: mix(panel, text, if dark { 0.17 } else { 0.16 }),
        text,
        dim,
        faint: mix(panel, dim, if dark { 0.68 } else { 0.78 }),
        hover: over(text, dark),
        nav_on: on,
        nav_on_text: if dark { mix(text, Color32::WHITE, 0.5) } else { mix(text, Color32::BLACK, 0.4) },
        compose: mix(panel, accent, if dark { 0.3 } else { 0.35 }),
        compose_text: if dark { mix(text, Color32::WHITE, 0.5) } else { mix(text, Color32::BLACK, 0.4) },
        search: mix(bg, raised, if dark { 0.75 } else { 0.55 }),
        search_focus: mix(panel, raised, 0.9),
        row_read: if dark { panel } else { mix(panel, bg, 0.3) },
        row_unread: raised,
        row_selected: on,
        accent,
        accent_text: if dark { mix(bg, Color32::BLACK, 0.4) } else { Color32::WHITE },
        link: accent,
        chip: clear(mix(panel, text, if dark { 0.17 } else { 0.12 }), dim),
        tooltip: text,
        tooltip_text: panel,
        field: if dark { mix(panel, raised, 0.6) } else { raised },
        ..base
    }
    .plain();
    Pal { main: [accent, second], ..p }
}

fn with_sweep(dark: bool, h: f32, k: f32, blend: &Blend) -> Pal {
    let corners = blend.0.map(hex);
    let top = crate::ground::way(corners[0], corners[1])(0.45);
    let ground = Ground::Sweep { corners, top };
    let flat = tinted(dark, h, k);
    // what the list lies on, how much of it there is, and what that looks like on the whole
    let (sheet, thick) = (if dark { hsl(h, 0.35 * k, 0.07) } else { Color32::WHITE }, 0.7);
    let panel = mix(ground.at(0.6, 0.55), sheet, thick);
    let up = |t: f32| mix(panel, Color32::WHITE, t);
    let read = |c: Color32| corners.map(|g| mix(g, sheet, thick)).into_iter().fold(c, clear);
    let p = Pal {
        bg: top,
        panel,
        row_read: if dark { panel } else { mix(panel, flat.text, 0.03) },
        row_unread: up(if dark { 0.055 } else { 0.6 }),
        search: if dark { up(0.06) } else { mix(panel, ground.at(0.3, 0.3), 0.4) },
        search_focus: up(if dark { 0.09 } else { 0.85 }),
        field: up(if dark { 0.06 } else { 0.85 }),
        chip: if dark { up(0.13) } else { mix(panel, flat.text, 0.1) },
        line: if dark { up(0.14) } else { mix(panel, flat.text, 0.15) },
        text: if dark { hsl(h, 0.3 * k, 0.95) } else { flat.text },
        dim: if dark { hsl(h, 0.2 * k, 0.87) } else { flat.dim },
        faint: if dark { hsl(h, 0.15 * k, 0.68) } else { hsl(h, 0.1 * k, 0.4) },
        accent: read(flat.accent),
        link: read(flat.link),
        ..flat
    }
    .plain();
    Pal {
        ground,
        sheet: sheet.gamma_multiply(thick),
        // (a dark veil: in a light one the address can't be read where the gradient is bright)
        boxed: if dark { Color32::from_black_alpha(77) } else { Color32::from_white_alpha(140) },
        here: Color32::from_white_alpha(if dark { 46 } else { 170 }),
        here_text: if dark { Color32::WHITE } else { p.text },
        main: blend.1.map(hex),
        main_text: Color32::WHITE,
        bar: [corners[0], corners[1]].map(|c| if dark { mix(c, Color32::BLACK, 0.2) } else { c }),
        ..p
    }
}

/// Letter-avatar background for a sender (Gmail picks from a fixed set by name).
pub fn avatar_color(key: &str) -> Color32 {
    const C: [u32; 12] = [0x5c6bc0, 0xe53935, 0x1e88e5, 0x8e24aa, 0xf4511e, 0x3949ab, 0x00897b, 0xd81b60, 0x7cb342, 0xfb8c00, 0x6d4c41, 0x039be5];
    let h = key.to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    hex(C[h as usize % C.len()])
}

/// A label's color, or a neutral chip.
pub fn label_colors(l: &crate::model::Label, p: &Pal) -> (Color32, Color32) {
    match &l.color {
        Some((bg, fg)) => (crate::css::parse_color(bg).unwrap_or(p.chip), crate::css::parse_color(fg).unwrap_or(p.text)),
        None => (p.chip, p.dim),
    }
}

/// Gmail's font in a weight. It has one design for small letters and one for large ones.
pub fn family(weight: u16, size: f32) -> FontFamily {
    let name = match (weight, size < 17.5) {
        (..500, true) => return FontFamily::Proportional,
        (..500, false) => "large",
        (..600, true) => "medium",
        (..600, false) => "large-medium",
        (_, true) => "bold",
        (_, false) => "large-bold",
    };
    FontFamily::Name(name.into())
}

/// Unread mail, names and headings.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, family(700, size))
}

/// Buttons.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, family(500, size))
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, family(400, size))
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn fonts_dir() -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    win.join("Fonts")
}

/// The first of these font files that exists, memory-mapped rather than read: the fonts are
/// about 35 MB (emoji and CJK ones are big), but only the few glyphs drawn are ever touched,
/// and mapped file pages are shared with Windows instead of counting as this app's memory.
fn read_first(names: &[&str]) -> Option<&'static [u8]> {
    let dir = fonts_dir();
    names.iter().find_map(|n| map_file(&dir.join(n)))
}

pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, GetFileSizeEx, OPEN_EXISTING};
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let f = CreateFileW(wide.as_ptr(), GENERIC_READ, FILE_SHARE_READ, std::ptr::null(), OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut());
        if f == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut size = 0i64;
        let m = if GetFileSizeEx(f, &mut size) != 0 && size > 0 { CreateFileMappingW(f, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) } else { std::ptr::null_mut() };
        CloseHandle(f);
        if m.is_null() {
            return None;
        }
        let view = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(m); // the view keeps the mapping alive (for the app's lifetime)
        (!view.Value.is_null()).then(|| std::slice::from_raw_parts(view.Value as *const u8, size as usize))
    }
}

/// Gmail's font and its icons are bundled (see assets/). Letters they don't have come from the
/// fonts of Windows.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let regular = read_first(&["segoeui.ttf", "arial.ttf", "tahoma.ttf"]);
    let semibold = read_first(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    let icons: Option<&'static [u8]> = Some(include_bytes!("../assets/icons.ttf"));
    // (one file has every weight, and two designs: for text and for what's large)
    for (name, design, weight) in [("text", 17.0, 400.0), ("text-medium", 17.0, 500.0), ("text-bold", 17.0, 700.0), ("text-large", 18.0, 400.0), ("text-large-medium", 18.0, 500.0), ("text-large-bold", 18.0, 700.0)] {
        let mut f = FontData::from_static(include_bytes!("../assets/GoogleSans.ttf"));
        f.tweak.coords = egui::epaint::text::VariationCoords::new([(b"opsz", design), (b"wght", weight)]);
        fonts.font_data.insert(name.into(), Arc::new(f));
    }
    let emoji = read_first(&["seguiemj.ttf"]);
    let symbols = read_first(&["seguisym.ttf"]);
    let extra = read_first(&["Nirmala.ttc", "nirmala.ttf"]);
    let cjk = read_first(&["YuGothM.ttc", "msyh.ttc", "malgun.ttf"]);
    // Korean (Hangul isn't in the Japanese font) and Thai; memory-mapped, so free until used
    let korean = read_first(&["malgun.ttf"]);
    let thai = read_first(&["LeelawUI.ttf", "leelawui.ttf"]);

    let mut prop = vec!["text".to_string()];
    let mut boldf = vec!["text-bold".to_string()];
    if let Some(b) = regular {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_static(b)));
        prop.push("ui".to_string());
    }
    if let Some(b) = semibold {
        fonts.font_data.insert("ui-bold".into(), Arc::new(FontData::from_static(b)));
        boldf.push("ui-bold".to_string());
    } else {
        boldf.push("ui".into());
    }
    let mut iconf = vec![];
    for (name, data) in [("icons", icons), ("emoji", emoji), ("symbols", symbols), ("extra", extra), ("cjk", cjk), ("korean", korean), ("thai", thai)] {
        if let Some(b) = data {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(b)));
            if name == "icons" {
                iconf.push(name.to_string());
            }
            prop.push(name.into());
            boldf.push(name.into());
        }
    }
    iconf.extend(prop.iter().filter(|n| n.as_str() != "icons").cloned());
    fonts.families.insert(FontFamily::Proportional, prop.clone());
    let mut mono = vec![];
    if let Some(b) = read_first(&["consola.ttf", "cour.ttf"]) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_static(b)));
        mono.push("mono".to_string());
    }
    mono.extend(prop.iter().filter(|n| n.as_str() != "icons").cloned());
    fonts.families.insert(FontFamily::Monospace, mono);
    for (name, first, rest) in [("medium", "text-medium", &boldf), ("large", "text-large", &prop), ("large-medium", "text-large-medium", &boldf), ("large-bold", "text-large-bold", &boldf)] {
        let fam = std::iter::once(first.to_string()).chain(rest[1..].iter().cloned()).collect();
        fonts.families.insert(FontFamily::Name(name.into()), fam);
    }
    fonts.families.insert(FontFamily::Name("bold".into()), boldf);
    fonts.families.insert(FontFamily::Name("icons".into()), iconf);
    let own = fonts.families.iter().map(|(f, names)| (f.clone(), names.iter().filter_map(|n| Some((n.clone(), fonts.font_data.get(n)?.clone()))).collect())).collect();
    ctx.set_fonts(fonts);
    crate::fonts::setup(ctx, || own);
}

/// Room on either side of a menu's rows: egui's menu style leaves the text against the edge.
pub fn menu_pad(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding.x = 10.0;
}

/// What's written in or chosen from has a thin line around it, as on Gmail's pages: a white box on
/// a white page can't be seen without one.
pub fn framed(v: &mut egui::Visuals) {
    let w = &mut v.widgets;
    let line = Stroke::new(1.0, mix(w.noninteractive.bg_stroke.color, w.inactive.fg_stroke.color, 0.35));
    for x in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        x.bg_stroke = line;
        x.corner_radius = CornerRadius::same(4);
        x.expansion = 0.0;
    }
}

pub fn setup_style(ctx: &egui::Context, colors: &str) {
    for theme in [Theme::Light, Theme::Dark] {
        let p = pal(theme == Theme::Dark, colors);
        ctx.style_mut_of(theme, |s| {
            s.text_styles = [
                (TextStyle::Small, font(12.0)),
                (TextStyle::Body, font(14.0)),
                (TextStyle::Button, font(14.0)),
                (TextStyle::Heading, font(22.0)),
                (TextStyle::Monospace, FontId::monospace(13.0)),
            ]
            .into();
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.scroll = egui::style::ScrollStyle::floating();
            s.spacing.scroll.bar_width = 8.0;
            // (what scrolls fades out into the panel's color: a panel one can see through would be there twice)
            s.spacing.scroll.fade.strength = if p.sweeps() { 0.0 } else { 0.5 };
            s.spacing.menu_margin = egui::Margin::symmetric(6, 8);
            s.interaction.selectable_labels = true;
            let v = &mut s.visuals;
            v.dark_mode = p.dark;
            v.panel_fill = p.bg;
            v.window_fill = if p.dark { mix(p.panel, p.line, 0.35) } else { p.panel };
            v.extreme_bg_color = p.field;
            v.faint_bg_color = p.hover;
            v.hyperlink_color = p.link;
            v.selection.bg_fill = if p.dark { mix(p.panel, p.accent, 0.35) } else { mix(p.panel, p.accent, 0.25) };
            v.selection.stroke = Stroke::new(1.0, p.accent);
            // (as thin as a browser's)
            v.text_cursor.stroke = Stroke::new(1.0, p.text);
            v.window_corner_radius = CornerRadius::same(16);
            v.menu_corner_radius = CornerRadius::same(8);
            v.window_stroke = Stroke::NONE;
            v.popup_shadow = egui::epaint::Shadow { offset: [0, 2], blur: 12, spread: 0, color: Color32::from_black_alpha(if p.dark { 140 } else { 60 }) };
            v.window_shadow = egui::epaint::Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 160 } else { 80 }) };
            v.override_text_color = None;
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = CornerRadius::same(18);
            }
            v.widgets.noninteractive.fg_stroke.color = p.text;
            v.widgets.noninteractive.bg_stroke.color = p.line;
            v.widgets.inactive.fg_stroke.color = p.dim;
            v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            v.widgets.inactive.bg_fill = p.field;
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.weak_bg_fill = p.hover;
            v.widgets.hovered.bg_fill = p.hover;
            v.widgets.hovered.bg_stroke = Stroke::NONE;
            v.widgets.hovered.fg_stroke.color = p.text;
            v.widgets.active.weak_bg_fill = p.hover;
            v.widgets.active.bg_fill = p.hover;
            v.widgets.active.bg_stroke = Stroke::NONE;
            v.widgets.active.fg_stroke.color = p.text;
            v.widgets.open.weak_bg_fill = p.hover;
            v.widgets.open.fg_stroke.color = p.text;
            v.slider_trailing_fill = true;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything can be read in every theme, wherever in the window it is.
    #[test]
    fn all_can_be_read() {
        let mut bad = std::collections::BTreeMap::<String, f32>::new();
        for look in THEMES.iter().flat_map(|g| g.1) {
            for dark in [true, false] {
                let p = pal(dark, look.id);
                let mut check = |what: &str, text: Color32, on: Color32, least: f32| {
                    let c = contrast(text, on);
                    if c < least {
                        let worst = bad.entry(format!("{} {}, {what} (at least {least})", look.name, if dark { "dark" } else { "light" })).or_insert(c);
                        *worst = worst.min(c);
                    }
                };
                let at = p.ground.colors();
                for (x, y) in (0..=50).flat_map(|x| (0..=30).map(move |y| (x as f32 / 50.0, y as f32 / 30.0))) {
                    let ground = at(x, y);
                    // (the left column takes a quarter of a window of 1000 points)
                    if x <= 0.26 {
                        check("left", p.text, ground, 4.5);
                        check("left, dim", p.dim, ground, 4.5);
                        check("left, open", p.here_text, ground.blend(p.here), 4.5);
                    }
                    if y <= 0.1 {
                        check("top", p.dim, ground.blend(p.boxed), 4.5);
                        check("top, icons", p.dim, ground, 3.0);
                    }
                    let sheet = ground.blend(p.sheet);
                    check("list", p.text, sheet, 7.0);
                    check("list, dim", p.dim, sheet, 4.5);
                    check("list, faint", p.faint, sheet, 3.0);
                    check("link", p.link, sheet, 4.5);
                    check("accent", p.accent, sheet, 4.5);
                    for (unread, selected, open) in [(true, false, false), (true, true, false), (false, true, false), (false, false, true)] {
                        let row = sheet.blend(p.row(unread, selected, open).1);
                        check("row", p.text, row, 4.5);
                        check("row, dim", p.dim, row, 4.5);
                    }
                }
                let ends = |[a, b]: [Color32; 2]| {
                    let way = crate::ground::way(a, b);
                    (0..=10).map(move |i| way(i as f32 / 10.0))
                };
                ends(p.main).for_each(|c| check("button", p.main_text, c, 4.5));
                ends(p.compose_btn().0).for_each(|c| check("compose", p.compose_btn().1, c, 4.5));
                ends(p.bar).for_each(|c| check("message's top", p.text, c, 4.5));
                check("title bar", p.text, p.bg, 4.5);
                check("on accent", p.accent_text, p.accent, 4.5);
                check("tooltip", p.tooltip_text, p.tooltip, 7.0);
                check("search", p.text, p.search_focus, 7.0);
                check("field", p.text, p.field, 7.0);
                check("chip", p.dim, p.chip, 4.5);
            }
        }
        assert!(bad.is_empty(), "{bad:#.2?}");
    }

    /// Whole rows of six in the settings, each theme once, and with its own colors.
    #[test]
    fn themes_are_all_different() {
        let all: Vec<&Look> = THEMES.iter().flat_map(|g| g.1).collect();
        assert!(THEMES.iter().all(|g| g.1.len() % 6 == 0));
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a.id != b.id && a.name != b.name, "{}", a.name);
                let (p, q) = (pal(true, a.id), pal(true, b.id));
                assert!((p.ground, p.panel, p.accent) != (q.ground, q.panel, q.accent), "{} looks like {}", a.name, b.name);
            }
        }
        // what's not known (settings of a newer version) looks like Gmail
        assert!(theme_name("new") == "Gmail" && pal(true, "new").bg == pal(true, "default").bg);
    }
}
