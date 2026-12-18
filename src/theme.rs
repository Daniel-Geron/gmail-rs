//! Colors (Gmail's look, light and dark), fonts (Windows system fonts) and egui style.

use egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme};
use std::path::PathBuf;
use std::sync::Arc;

/// Segoe Fluent Icons / Segoe MDL2 Assets code points (ship with Windows).
pub mod icon {
    pub const MENU: &str = "\u{E700}";
    pub const SEARCH: &str = "\u{E721}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const MAIL: &str = "\u{E715}";
    pub const INBOX: &str = "\u{E8A0}";
    pub const STAR: &str = "\u{E734}";
    pub const STAR_FILL: &str = "\u{E735}";
    pub const CLOCK: &str = "\u{E823}";
    pub const SEND: &str = "\u{E724}";
    pub const DRAFT: &str = "\u{E8A5}";
    pub const DELETE: &str = "\u{E74D}";
    pub const SPAM: &str = "\u{E7BA}";
    pub const LABEL: &str = "\u{E8EC}";
    pub const IMPORTANT: &str = "\u{E8C9}";
    pub const ARCHIVE: &str = "\u{E7B8}";
    pub const READ: &str = "\u{E8C3}";
    pub const UNREAD: &str = "\u{E715}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const MORE: &str = "\u{E712}";
    pub const MORE_V: &str = "\u{E10C}";
    pub const LEFT: &str = "\u{E76B}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const BACK: &str = "\u{E72B}";
    pub const REPLY: &str = "\u{E97A}";
    pub const REPLY_ALL: &str = "\u{E8C2}";
    pub const FORWARD: &str = "\u{E72A}";
    pub const ATTACH: &str = "\u{E723}";
    pub const PEOPLE: &str = "\u{E716}";
    pub const PERSON: &str = "\u{E77B}";
    pub const ADD_PERSON: &str = "\u{E8FA}";
    pub const SIGN_OUT: &str = "\u{F3B1}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const CLOSE: &str = "\u{E8BB}";
    pub const MINIMIZE: &str = "\u{E921}";
    pub const EXPAND: &str = "\u{E740}";
    pub const SHRINK: &str = "\u{E73F}";
    pub const BELL: &str = "\u{EA8F}";
    pub const INFO: &str = "\u{E946}";
    pub const CHAT: &str = "\u{E8BD}";
    pub const TAG: &str = "\u{E8EC}";
    pub const CHECK: &str = "\u{E73E}";
    pub const BOX: &str = "\u{E739}";
    pub const BOX_CHECKED: &str = "\u{E73A}";
    pub const BOX_PARTIAL: &str = "\u{E73C}";
    pub const PENCIL: &str = "\u{E70F}";
    pub const PRINT: &str = "\u{E749}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const MOVE: &str = "\u{E8DE}";
    pub const FILTER: &str = "\u{E71C}";
    pub const BLOCK: &str = "\u{F140}";
    pub const LINK: &str = "\u{E71B}";
    pub const SCHEDULE: &str = "\u{E787}";
    pub const CODE: &str = "\u{E943}";
    pub const PICTURE: &str = "\u{EB9F}";
    pub const SPLIT: &str = "\u{E89F}";
    pub const DENSITY: &str = "\u{E8FD}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const ADD: &str = "\u{E710}";
    pub const SWITCH: &str = "\u{E8AB}";
}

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

pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            dark,
            bg: hex(0x111111),
            panel: hex(0x1f1f1f),
            line: hex(0x3c3c3c),
            text: hex(0xe3e3e3),
            dim: hex(0xc4c7c5),
            faint: hex(0x8e918f),
            hover: hex(0x2c2d2f),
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
            hover: hex(0xeaebef),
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

/// Letter-avatar background for a sender (Gmail picks from a fixed set by name).
pub fn avatar_color(key: &str) -> Color32 {
    const C: [u32; 12] = [0x5c6bc0, 0xe53935, 0x1e88e5, 0x8e24aa, 0xf4511e, 0x3949ab, 0x00897b, 0xd81b60, 0x7cb342, 0xfb8c00, 0x6d4c41, 0x039be5];
    let h = key.to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    hex(C[h as usize % C.len()])
}

/// A label's color, or a neutral chip.
pub fn label_colors(l: &crate::model::Label, p: &Pal) -> (Color32, Color32) {
    match &l.color {
        Some((bg, fg)) => (crate::render::parse_color(bg).unwrap_or(p.chip), crate::render::parse_color(fg).unwrap_or(p.text)),
        None => (p.chip, p.dim),
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

fn fonts_dir() -> PathBuf {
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

fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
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

/// Uses the fonts Windows already has (Segoe UI, Segoe Fluent Icons, Segoe UI Emoji) instead
/// of bundling any.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let regular = read_first(&["segoeui.ttf", "arial.ttf", "tahoma.ttf"]);
    let semibold = read_first(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    let icons = read_first(&["SegoeIcons.ttf", "segmdl2.ttf"]);
    let emoji = read_first(&["seguiemj.ttf"]);
    let symbols = read_first(&["seguisym.ttf"]);
    let extra = read_first(&["Nirmala.ttc", "nirmala.ttf"]);
    let cjk = read_first(&["YuGothM.ttc", "msyh.ttc", "malgun.ttf"]);
    // Korean (Hangul isn't in the Japanese font) and Thai; memory-mapped, so free until used
    let korean = read_first(&["malgun.ttf"]);
    let thai = read_first(&["LeelawUI.ttf", "leelawui.ttf"]);

    let mut prop = vec![];
    let mut boldf = vec![];
    if let Some(b) = regular {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_static(b)));
        prop.push("ui".to_string());
    }
    if let Some(b) = semibold {
        fonts.font_data.insert("ui-bold".into(), Arc::new(FontData::from_static(b)));
        boldf.push("ui-bold".to_string());
    } else {
        boldf.extend(prop.clone());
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
    fonts.families.insert(FontFamily::Name("bold".into()), boldf);
    fonts.families.insert(FontFamily::Name("icons".into()), iconf);
    ctx.set_fonts(fonts);
}


pub fn setup_style(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let p = pal(theme == Theme::Dark);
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
            s.spacing.menu_margin = egui::Margin::symmetric(0, 8);
            s.interaction.selectable_labels = true;
            let v = &mut s.visuals;
            v.dark_mode = p.dark;
            v.panel_fill = p.bg;
            v.window_fill = if p.dark { hex(0x2d2e30) } else { hex(0xffffff) };
            v.extreme_bg_color = p.field;
            v.faint_bg_color = p.hover;
            v.hyperlink_color = p.link;
            v.selection.bg_fill = if p.dark { hex(0x264f78) } else { hex(0xbcd7f5) };
            v.selection.stroke = Stroke::new(1.0, p.accent);
            v.text_cursor.stroke = Stroke::new(2.0, p.text);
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
