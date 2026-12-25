//! Colors (Gmail's look, light and dark), fonts (Windows system fonts) and egui style.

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
        }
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
        }
    }
}


/// Color themes. Each has a light and a dark version, so "Same as Windows" keeps working.
/// (id, name, hue in degrees, how colorful 0..1)
pub const THEMES: [(&str, &str, f32, f32); 16] = [
    ("default", "Gmail", 0.0, 0.0),
    ("ocean", "Ocean", 198.0, 1.0),
    ("sky", "Sky", 210.0, 0.7),
    ("teal", "Teal", 178.0, 0.9),
    ("mint", "Mint", 155.0, 0.8),
    ("forest", "Forest", 130.0, 0.75),
    ("lime", "Lime", 85.0, 0.7),
    ("amber", "Amber", 40.0, 1.0),
    ("sunset", "Sunset", 18.0, 1.0),
    ("cherry", "Cherry", 352.0, 0.9),
    ("rose", "Rose", 330.0, 0.8),
    ("grape", "Grape", 285.0, 0.85),
    ("lavender", "Lavender", 258.0, 0.75),
    ("sepia", "Sepia", 35.0, 0.45),
    ("slate", "Slate", 215.0, 0.3),
    ("graphite", "Black", 0.0, 0.0),
];

pub fn theme_name(id: &str) -> &'static str {
    THEMES.iter().find(|t| t.0 == id).map(|t| t.1).unwrap_or("Gmail")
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

pub fn pal(dark: bool, theme: &str) -> Pal {
    let Some(&(id, _, h, k)) = THEMES.iter().find(|t| t.0 == theme) else { return gmail(dark) };
    if id == "default" {
        return gmail(dark);
    }
    // "Black": pure black in dark mode (nice on OLED), plain greys in light mode
    let black = id == "graphite";
    let s = |v: f32| v * k;
    let base = gmail(dark);
    if dark {
        let p = Pal {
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
            row_selected: hsl(h, s(0.75), 0.25),
            accent: if k > 0.0 { hsl(h, 0.85, 0.80) } else { hex(0xe3e3e3) },
            accent_text: if k > 0.0 { hsl(h, 0.9, 0.14) } else { hex(0x111111) },
            link: if k > 0.0 { hsl(h, 0.85, 0.72) } else { base.link },
            chip: hsl(h, s(0.12), 0.24),
            tooltip: hsl(h, s(0.15), 0.91),
            tooltip_text: hsl(h, s(0.25), 0.12),
            field: hsl(h, s(0.22), 0.16),
            ..base
        };
        if black {
            return Pal { bg: hex(0x000000), panel: hex(0x000000), row_read: hex(0x000000), row_unread: hex(0x121212), search: hex(0x141414), field: hex(0x141414), compose: hex(0x1e1e1e), line: hex(0x2a2a2a), ..p };
        }
        p
    } else {
        let p = Pal {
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
            row_selected: hsl(h, s(0.9), 0.80),
            accent: if k > 0.0 { hsl(h, 0.85, 0.38) } else { hex(0x1f1f1f) },
            accent_text: hex(0xffffff),
            link: if k > 0.0 { hsl(h, 0.85, 0.36) } else { base.link },
            chip: hsl(h, s(0.4), 0.88),
            tooltip: hsl(h, s(0.15), 0.24),
            tooltip_text: hex(0xffffff),
            field: hsl(h, s(0.5), 0.995),
            ..base
        };
        if black {
            return Pal { nav_on: hex(0xdddddd), nav_on_text: hex(0x111111), compose: hex(0x1f1f1f), compose_text: hex(0xffffff), row_selected: hex(0xd6d6d6), ..p };
        }
        p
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
