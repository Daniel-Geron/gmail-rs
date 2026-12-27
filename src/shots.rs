//! Developer tools for checking how mail is drawn (tests that only run when asked for).

/// Saves recent mail as files to check the layout with: `GM_MAILS=<folder>`.
#[test]
#[ignore]
fn fetch_mails() {
    let Ok(dir) = std::env::var("GM_MAILS") else { return };
    let dir = std::path::PathBuf::from(dir);
    crate::config::follow_env();
    let s = crate::config::Settings::load();
    let per: u32 = std::env::var("GM_MAILS_EACH").ok().and_then(|n| n.parse().ok()).unwrap_or(8);
    std::thread::scope(|sc| {
        for (n, a) in s.accounts.iter().enumerate() {
            let dir = dir.clone();
            sc.spawn(move || {
                let Some(client) = crate::config::load_client() else { return };
                let Some(tok) = crate::auth::stored_refresh_token(&a.email) else { return };
                let api = crate::api::Api::new(client, tok);
                let mut ids = vec![];
                for q in std::env::var("GM_MAILS_Q").unwrap_or_default().split('|') {
                    match api.threads(&[], q, None, per) {
                        Ok((t, _, _)) => ids.extend(t.into_iter().map(|t| t.id)),
                        Err(e) => eprintln!("{n}: {e}"),
                    }
                }
                for id in ids {
                    let Ok(t) = api.thread(&id) else { continue };
                    let Some(m) = t.messages.last() else { continue };
                    let base = dir.join(format!("{n}-{}", m.id));
                    if let Some(h) = &m.html {
                        let _ = std::fs::write(base.with_extension("html"), h);
                    } else if let Some(t) = &m.text {
                        let _ = std::fs::write(base.with_extension("txt"), t);
                    }
                    let _ = std::fs::write(base.with_extension("subject"), format!("{}\n{}", m.from.email, m.subject));
                }
            });
        }
    });
}

/// Draws a mail body to a picture `w` points wide, without a window.
pub fn draw(html: &str, text: bool, w: f32, dark: bool, images: bool) -> image::RgbImage {
    let ctx = egui::Context::default();
    crate::theme::setup_fonts(&ctx);
    crate::theme::setup_style(&ctx, "");
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let pal = crate::theme::pal(dark, "");
    let mut body = if text {
        crate::layout::Body::new(crate::render::plain(html, None), false)
    } else {
        let doc = crate::html::parse(html);
        let mut c = crate::render::Compiler::new(&doc.css, None);
        let b = c.compile(&doc.root);
        crate::layout::Body::new(b, c.remote_images)
    };
    let mut pics = crate::images::Images::new(&ctx);
    let mut tex = crate::raster::Textures::default();
    let mut h = 20.0;
    let start = std::time::Instant::now();
    let mut quiet = 0;
    loop {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))), time: Some(start.elapsed().as_secs_f64()), ..Default::default() };
        pics.tick();
        let before = pics.loaded;
        let mut used = 0.0;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.panel)).show(ui, |ui| {
                let mut v = crate::layout::View { images: &mut pics, show_images: images, dark, text: pal.text, link: pal.link, page_bg: pal.panel, cid: &|_| None, clicked: None, hovered: None, salt: egui::Id::new("body") };
                v.show(ui, &mut body);
                used = ui.min_rect().height();
            });
        });
        for (id, d) in &out.textures_delta.set {
            d.iter().for_each(|d| tex.set(*id, d));
        }
        out.textures_delta.clear();
        let want = used.clamp(20.0, 6000.0).ceil();
        if images && start.elapsed().as_secs_f32() < 12.0 && quiet < 40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            quiet = if pics.loaded == before && pics.waiting() == 0 { quiet + 20 } else { 0 };
            h = want;
            continue;
        }
        if want != h {
            h = want;
            continue;
        }
        let prims = ctx.tessellate(out.shapes, 1.0);
        let (wi, hi) = (w as usize, h as usize);
        let mut buf = vec![0u32; wi * hi];
        crate::raster::paint_frame(&mut buf, wi, hi, crate::ground::Ground::Flat(egui::Color32::WHITE), &mut tex, &prims, 1.0);
        return image::RgbImage::from_fn(wi as u32, hi as u32, |x, y| {
            let p = buf[y as usize * wi + x as usize];
            image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
        });
    }
}

/// Draws every saved mail in `GM_MAILS` next to it as `<name>.app.png`.
/// `GM_WIDTH`, `GM_DARK=1`, `GM_IMAGES=1`, `GM_ONLY=<part of a name>`.
#[test]
#[ignore]
fn draw_mails() {
    let Ok(dir) = std::env::var("GM_MAILS") else { return };
    let var = |k: &str| std::env::var(k).ok();
    let w = var("GM_WIDTH").and_then(|w| w.parse().ok()).unwrap_or(900.0);
    let (dark, images) = (var("GM_DARK").is_some(), var("GM_IMAGES").is_some());
    let only = var("GM_ONLY").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html" || e == "txt") && only.split(',').any(|o| p.to_string_lossy().contains(o))).collect();
    files.sort();
    let files = std::sync::Mutex::new(files);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                loop {
                    let Some(p) = files.lock().unwrap().pop() else { break };
                    let t = std::time::Instant::now();
                    let html = std::fs::read_to_string(&p).unwrap();
                    let text = p.extension().is_some_and(|e| e == "txt");
                    match std::panic::catch_unwind(|| draw(&html, text, w, dark, images)) {
                        Ok(img) => img.save(p.with_extension("app.png")).unwrap(),
                        Err(_) => eprintln!("PANIC {}", p.display()),
                    }
                    if t.elapsed().as_secs_f32() > 3.0 {
                        eprintln!("slow {:.1}s {}", t.elapsed().as_secs_f32(), p.display());
                    }
                }
            });
        }
    });
}

/// The whole app with its demo mail, without a window: runs `GM_SCRIPT` (see backend.rs; `s:name`
/// saves `<GM_UI_SHOTS>/name.png`) at `UI_TEST_SIZE` (1400,880). Settings and caches go to a
/// scratch folder inside `GM_UI_SHOTS`, so the real ones are never touched.
/// `GM_UI_SHOTS=<folder> GM_SCRIPT="1:s:list;2:c:300,200;3:s:open;4:q" build.ps1 "test -- --ignored ui_shots" -Debug`
#[test]
#[ignore]
fn ui_shots() {
    use crate::backend::App as _;
    let Ok(dir) = std::env::var("GM_UI_SHOTS") else { return };
    let dir = std::path::PathBuf::from(dir);
    // every run starts fresh: no recovered drafts or recent searches from the last one
    let _ = std::fs::remove_dir_all(dir.join("appdata"));
    let _ = std::fs::remove_dir_all(dir.join("local"));
    let _ = std::fs::remove_dir_all(dir.join("home"));
    // SAFETY: set before anything else in this test process reads them
    unsafe {
        std::env::set_var("APPDATA", dir.join("appdata"));
        std::env::set_var("LOCALAPPDATA", dir.join("local"));
        // "Downloads" lands in <dir>/home/Downloads, not the real one
        std::env::set_var("USERPROFILE", dir.join("home"));
        std::env::set_var("GM_DEMO", "1");
    }
    crate::config::follow_env();
    let size = std::env::var("UI_TEST_SIZE").ok().and_then(|v| {
        let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
        Some((it.next()?, it.next()?))
    });
    let (w, h) = size.unwrap_or((1400.0, 880.0));
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = crate::anim::DUR);
    crate::motion::init();
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    let mut app = crate::app::App::new(&ctx);
    let mut script = crate::backend::Script::from_env().expect("GM_SCRIPT");
    let mut tex = crate::raster::Textures::default();
    let start = std::time::Instant::now();
    while !script.quit && start.elapsed().as_secs() < 300 {
        let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))), time: Some(start.elapsed().as_secs_f64()), focused: true, ..Default::default() };
        script.feed(&mut raw.events);
        let mut out = ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
            crate::press::end_frame(ui.ctx());
            crate::motion::end_frame(ui.ctx());
        });
        for (id, d) in &out.textures_delta.set {
            d.iter().for_each(|d| tex.set(*id, d));
        }
        if let Some(name) = script.shot.take() {
            let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
            let (wi, hi) = ((w * out.pixels_per_point) as usize, (h * out.pixels_per_point) as usize);
            let mut buf = vec![0u32; wi * hi];
            crate::raster::paint_frame(&mut buf, wi, hi, crate::ground::Ground::of(&ctx), &mut tex, &prims, out.pixels_per_point);
            let img = image::RgbImage::from_fn(wi as u32, hi as u32, |x, y| {
                let p = buf[y as usize * wi + x as usize];
                image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
            });
            img.save(dir.join(format!("{name}.png"))).unwrap();
        }
        for id in &out.textures_delta.free {
            tex.free(*id);
        }
        out.textures_delta.clear();
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}
