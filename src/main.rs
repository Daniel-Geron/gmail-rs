#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(deprecated)]

#[cfg(test)]
mod apptest;
#[cfg(test)]
mod apptest_accounts;
#[cfg(test)]
mod apptest_buttons;
#[cfg(test)]
mod apptest_events;
#[cfg(test)]
mod apptest_find;
#[cfg(test)]
mod apptest_format;
#[cfg(test)]
mod apptest_keys;
#[cfg(test)]
mod apptest_lists;
#[cfg(test)]
mod apptest_menus;
#[cfg(test)]
mod apptest_more;
#[cfg(test)]
mod apptest_outbox;
#[cfg(test)]
mod apptest_people;
#[cfg(test)]
mod apptest_quote;
#[cfg(test)]
mod apptest_rest;
#[cfg(test)]
mod apptest_speed;
#[cfg(test)]
mod apptest_react;
#[cfg(test)]
mod apptest_reader;
#[cfg(test)]
mod apptest_settings;
#[cfg(test)]
mod apptest_signin;
#[cfg(test)]
mod apptest_top;
#[cfg(test)]
mod apptest_tour;
#[cfg(test)]
mod apptest_viewer;
#[cfg(test)]
mod apptest_write;
#[cfg(test)]
mod apptest_ways;
#[cfg(test)]
mod drive;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod live;
#[cfg(test)]
mod mailtest;
#[cfg(test)]
mod shots;
mod anim;
mod api;
mod app;
mod auth;
mod backend;
mod bidi;
mod breaks;
mod clips;
mod codes;
mod cols;
mod compose;
mod css;
mod config;
mod demo;
mod disk;
mod edit;
mod eml;
mod emoji;
mod find;
mod folds;
mod fonts;
mod frames;
mod ground;
mod history;
mod html;
#[allow(dead_code)]
mod icon;
mod icons;
mod ics;
mod images;
mod invite;
mod keep;
mod layout;
mod lines;
mod local;
mod list;
mod mail;
mod mime;
mod more;
mod pdf;
mod model;
mod motion;
mod rich;
mod save;
mod select;
mod sending;
mod sounds;
mod sync;
mod spell;
mod nav;
mod notify;
mod outbox;
mod people;
mod place;
mod press;
mod print;
mod raster;
mod reader;
mod reel;
mod render;
mod settings;
mod sys;
mod theme;
mod top;
mod trail;
mod viewer;
mod weblinks;
mod widgets;
mod write;

/// Panics also go to `crash.log` next to the settings: the window-less notifier has nowhere
/// else to show why it stopped. The log keeps only its newest ~64 KB.
fn log_panics() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = config::data_dir().join("crash.log");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let keep = old.len().saturating_sub(64 * 1024);
        let keep = (keep..=old.len()).find(|&i| old.is_char_boundary(i)).unwrap_or(old.len());
        let role = if std::env::args().any(|a| a == "--background") { "notifier" } else { "window" };
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let line = format!("{} [{role}, thread {thread}] {info}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let _ = std::fs::write(&path, format!("{}{line}", &old[keep..]));
        prev(info);
    }));
}

fn main() {
    log_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `gmailrs:` links (notification clicks and buttons). A link can be started by any web
    // page, so when the app was started by one, no other switches count.
    if let Some(link) = args.iter().find(|a| a.to_ascii_lowercase().starts_with("gmailrs:")) {
        if notify::handle_link(link) {
            return;
        }
    } else {
        let flag = |f: &str| args.iter().any(|a| a == f);
        if flag("--background") {
            notify::run_agent();
            return;
        }
        if flag("--test-notification") {
            notify::test_notification();
            return;
        }
    }
    let demo = args.iter().any(|a| a == "--demo");
    if !demo && std::env::var_os("UI_TEST_POS").is_none() && !sys::claim_main_instance() {
        return; // already open; it was brought to the front
    }
    let px = icon::smooth(64);
    let viewport = egui::ViewportBuilder::default()
        .with_title("gmail-rs")
        .with_app_id("gmail-rs")
        .with_inner_size(test_size().unwrap_or([1400.0, 880.0]))
        .with_min_inner_size([720.0, 480.0])
        .with_icon(egui::IconData { rgba: px, width: 64, height: 64 });
    if let Err(e) = backend::run(viewport, app::App::new) {
        eprintln!("{e}");
    }
    sys::quit();
}

/// `UI_TEST_SIZE=w,h` for screenshots.
fn test_size() -> Option<[f32; 2]> {
    let v = std::env::var("UI_TEST_SIZE").ok()?;
    let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
    Some([it.next()?, it.next()?])
}

/// Without it the exe asks for VCRUNTIME140.dll, and a PC that doesn't have that can't start it.
/// (See `.cargo/config.toml`. A `RUSTFLAGS` variable would switch that off without a word.)
#[test]
fn brings_the_c_runtime_along() {
    assert!(cfg!(target_feature = "crt-static"));
}
