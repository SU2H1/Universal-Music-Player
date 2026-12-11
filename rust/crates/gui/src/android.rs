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

/// Starts the player in the activity's window.
pub fn main(app: AndroidApp) {
    set_folders(&app);
    let first_start = !realhires::settings::default_path().exists();
    let mut cfg = realhires::settings::load(None);
    if first_start && cfg.library_folders.is_empty() {
        cfg.library_folders = vec![MUSIC_FOLDER.to_string()];
    }
    realhires::i18n::set_language(&cfg.language);
    realhires::applog::start_app(Some(cfg.output_device.clone()));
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
