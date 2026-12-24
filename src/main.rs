#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(deprecated)]

#[cfg(test)]
mod shots;
mod anim;
mod api;
mod app;
mod auth;
mod backend;
mod bidi;
mod codes;
mod compose;
mod config;
mod demo;
mod html;
#[allow(dead_code)]
mod icon;
mod images;
mod layout;
mod list;
mod mail;
mod mime;
mod model;
mod motion;
mod rich;
mod sounds;
mod spell;
mod nav;
mod notify;
mod press;
mod raster;
mod reader;
mod render;
mod settings;
mod sys;
mod theme;
mod top;
mod widgets;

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
}

/// `UI_TEST_SIZE=w,h` for screenshots.
fn test_size() -> Option<[f32; 2]> {
    let v = std::env::var("UI_TEST_SIZE").ok()?;
    let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
    Some([it.next()?, it.next()?])
}
