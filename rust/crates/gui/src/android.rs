//! The Android version's start (issue #13 item 9).
//!
//! Android starts the app as a NativeActivity, which loads `libuniversal_music_player.so` (this
//! crate's code, built by `crates/android`) and calls `android_main()` with the activity. Before the
//! desktop app's player starts, the folders a desktop finds by itself are pointed at the app's own
//! storage, and FFmpeg at the native library folder of the APK.

use winit::platform::android::activity::AndroidApp;

use crate::androidpaths::{native_library_dir, MUSIC_FOLDER};

/// Points HOME, the XDG folders (settings, saved results, library, caches, trash) and the temporary
/// folder at the app's own storage, and FFmpeg at the native library folder.
fn set_folders(app: &AndroidApp) {
    if let Some(files) = app.internal_data_path() {
        let cache = files.parent().map(|p| p.join("cache")).unwrap_or_else(|| files.join("cache"));
        for (var, dir) in [
            ("HOME", files.clone()),
            ("XDG_CONFIG_HOME", files.join("config")),
            ("XDG_DATA_HOME", files.join("data")),
            ("XDG_CACHE_HOME", cache.clone()),
            ("TMPDIR", cache.join("tmp")),
        ] {
            let _ = std::fs::create_dir_all(&dir);
            std::env::set_var(var, dir);
        }
    }
    if let Some(dir) = native_library_dir() {
        std::env::set_var("REALHIRES_FFMPEG_DIR", dir);
    }
}

/// The activity, for its content rect (`safe_area_insets()`).
static APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// The parts of the window (in points) that the status bar, the camera's cutout and the
/// navigation bar lie over: what is outside the activity's content rect (NativeActivity draws
/// over the whole window, and Android tells it where content is seen in
/// `onContentRectChanged`; with `adjustResize` the keyboard is left out too). None before
/// Android has told it.
pub fn safe_area_insets(ctx: &egui::Context, raw: &egui::RawInput) -> Option<egui::SafeAreaInsets> {
    let rect = APP.get()?.content_rect();
    let screen = raw.screen_rect?;
    let ppp = raw.viewport().native_pixels_per_point.map(|n| n * ctx.zoom_factor()).unwrap_or_else(|| ctx.pixels_per_point());
    let (w, h) = (screen.width() * ppp, screen.height() * ppp);
    if rect.right <= rect.left || rect.bottom <= rect.top || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let inset = |px: f32| (px.max(0.0) / ppp).round();
    Some(egui::SafeAreaInsets(egui::epaint::MarginF32 {
        left: inset(rect.left as f32),
        top: inset(rect.top as f32),
        right: inset(w - rect.right as f32),
        bottom: inset(h - rect.bottom as f32),
    }))
}

/// egui lets a finger drag a scrolled list only once it has seen a touch screen, which it learns
/// from the first touch, so that first swipe did nothing (the user's report of 2026-12-11). A
/// phone has one from the start: the first frame tells egui so with a touch that is already over.
pub fn touch_screen_known(raw: &mut egui::RawInput) {
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
        raw.events.push(crate::phone::touch_screen_event());
    }
}

/// Starts the player in the activity's window.
pub fn main(app: AndroidApp) {
    let _ = APP.set(app.clone());
    set_folders(&app);
    let first_start = !realhires::settings::default_path().exists();
    let mut cfg = realhires::settings::load(None);
    if first_start && cfg.library_folders.is_empty() {
        cfg.library_folders = vec![MUSIC_FOLDER.to_string()];
    }
    realhires::i18n::set_language(&cfg.language);
    realhires::applog::start_app(Some(cfg.output_device.clone()));
    crate::androidime::register();
    let options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    let res = eframe::run_native(
        realhires::APP_NAME,
        options,
        Box::new(move |cc| {
            let mut player = crate::player::Player::new(&cc.egui_ctx, cfg, vec![]);
            player.media.attach(cc, &cc.egui_ctx);
            Ok(Box::new(crate::GuiApp(Some(player))))
        }),
    );
    if let Err(e) = res {
        realhires::applog::error("app", &format!("The window could not be opened: {e}"));
    }
}
