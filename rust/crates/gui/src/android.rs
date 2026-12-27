//! The Android version's start (issue #13 item 9).
//!
//! Android starts the app as a NativeActivity, which loads `libuniversal_music_player.so` (this
//! crate's code, built by `crates/android`) and calls `android_main()` with the activity. Before the
//! desktop app's player starts, the folders a desktop finds by itself are pointed at the app's own
//! storage, and FFmpeg at the native library folder of the APK.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid as _;
use winit::window::WindowId;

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

/// A light tick when a finger taps something that takes taps, and the long-press buzz when it
/// holds something (the user's report on 1.0 of 2026-12-14: "no haptic feedback"), from egui's
/// record of the frame (`InteractionSnapshot`: the widget clicked, the one long-touched), or the
/// one the app asked for (APK 1.2, `phone::haptic()`: Up Next's rows lifted, moved, dropped and
/// swiped away), through `UmpActivity.haptic()`, which leaves it out when the phone's touch
/// feedback is off. Its kinds: 0 a tap, 1 a hold, 2 a tick, 3 a confirmation.
pub fn haptics(ctx: &egui::Context) {
    let asked = crate::phone::take_haptic(ctx);
    let (clicked, held) = ctx.interaction_snapshot(|s| (s.clicked.is_some(), s.long_touched.is_some()));
    let kind = match asked {
        Some(crate::phone::Haptic::Hold) => 1,
        Some(crate::phone::Haptic::Tick) => 2,
        Some(crate::phone::Haptic::Confirm) => 3,
        None if held => 1,
        None if clicked => 0,
        None => return,
    };
    let result = with_activity(|env, activity| {
        env.call_method(activity, jni::jni_str!("haptic"), jni::jni_sig!("(I)V"), &[jni::objects::JValue::Int(kind)]).map(|_| ())
    });
    if let Err(e) = result {
        static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            realhires::applog::warning("android", &format!("Could not give haptic feedback: {e}"));
        }
    }
}

/// What the app copied in this frame (`Context::copy_text()`: Copy in the log and in Playback
/// info, Copy Diagnostic Information…) put on Android's clipboard (`UmpActivity.copyText()`):
/// egui-winit has no clipboard on Android, so Copy did nothing there (the user's report of
/// 2026-12-14, "Copy button for log doesn't work").
pub fn clipboard(ctx: &egui::Context) {
    let text = ctx.output(|o| {
        o.commands.iter().rev().find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
    });
    let Some(text) = text else { return };
    let result = with_activity(|env, activity| {
        let text = jni::objects::JString::new(env, text.as_str())?;
        env.call_method(activity, jni::jni_str!("copyText"), jni::jni_sig!("(Ljava/lang/String;)V"), &[jni::objects::JValue::Object(&text)])
            .map(|_| ())
    });
    if let Err(e) = result {
        realhires::applog::warning("android", &format!("Could not copy to the clipboard: {e}"));
    }
}

/// Show Log's Share Log… (the phone's Open Log Folder): Android's share sheet with the log's day
/// files (`UmpActivity.shareLogs()`, served by LogProvider.java from the app's own log folder,
/// which no file manager can open: the user's report of 2026-12-14, "Open log folder doesn't
/// work"). Returns what went wrong.
pub fn share_logs(dir: &std::path::Path) -> Result<(), String> {
    if dir != realhires::applog::folder() {
        return Err(format!("only the log in {} can be shared", realhires::applog::folder().display()));
    }
    let names = realhires::applog::log_files(dir);
    if names.is_empty() {
        return Err("the log has no files yet".into());
    }
    let answer = with_activity(|env, activity| {
        use jni::objects::{JObjectArray, JString};
        let first = JString::new(env, names[0].as_str())?;
        let array = JObjectArray::<JString>::new(env, names.len(), &first)?;
        for (i, name) in names.iter().enumerate().skip(1) {
            let name = JString::new(env, name.as_str())?;
            array.set_element(env, i, &name)?;
        }
        let value = env
            .call_method(activity, jni::jni_str!("shareLogs"), jni::jni_sig!("([Ljava/lang/String;)Ljava/lang/String;"), &[jni::objects::JValue::Object(&array)])?
            .l()?;
        let text = env.cast_local::<JString>(value)?;
        if text.is_null() {
            return Ok(String::new());
        }
        text.try_to_string(env)
    })?;
    if answer.is_empty() {
        Ok(())
    } else {
        Err(answer)
    }
}

/// The user's logo on the home screen (`applogo.rs`): a shortcut with the picture in `png`, asked
/// for with `ask`, else only given to one that is there (`UmpActivity.homeShortcut()`, which names
/// the answers).
pub fn home_shortcut(png: &std::path::Path, ask: bool) -> Result<String, String> {
    with_activity(|env, activity| {
        use jni::objects::{JString, JValue};
        let png = JString::new(env, png.to_string_lossy().as_ref())?;
        let value = env
            .call_method(activity, jni::jni_str!("homeShortcut"), jni::jni_sig!("(Ljava/lang/String;Z)Ljava/lang/String;"), &[JValue::Object(&png), JValue::Bool(ask)])?
            .l()?;
        env.cast_local::<JString>(value)?.try_to_string(env)
    })
}

/// Android 1.3.0: the network in use costs nothing by the byte (Wi-Fi, Ethernet), for
/// Settings → Library → Download from the internet → On Wi-Fi only (`netpolicy.rs`;
/// `UmpActivity.onUnmeteredNetwork()`).
pub fn unmetered() -> Result<bool, String> {
    with_activity(|env, activity| env.call_method(activity, jni::jni_str!("onUnmeteredNetwork"), jni::jni_sig!("()Z"), &[])?.z())
}

/// The phone's media volume in percent (`UmpActivity.mediaVolume()`), for Playback info's
/// Volume (the user's report of 2026-12-15, "Volume is always 100% while actual volume is 50%").
pub fn media_volume() -> Result<Option<u32>, String> {
    let v = with_activity(|env, activity| env.call_method(activity, jni::jni_str!("mediaVolume"), jni::jni_sig!("()I"), &[])?.i())?;
    Ok((v >= 0).then_some(v as u32))
}

/// Android 1.3.0: the motion sensor for the full-screen player's tilting cover
/// (`UmpActivity.tiltListen()`, `Tilt.java`) starts or stops.
pub fn tilt_listen(on: bool) {
    let told = with_activity(|env, activity| {
        env.call_method(activity, jni::jni_str!("tiltListen"), jni::jni_sig!("(Z)V"), &[jni::objects::JValue::Bool(on)])?;
        Ok(())
    });
    if let Err(e) = told {
        let _ = realhires::applog::warning("android", &format!("The motion sensor could not be used: {e}"));
    }
}

/// Android 1.3.0: the sensor's last reading, gravity along the screen's x (right) and y (up) in g
/// (`UmpActivity.tiltNow()`, both packed into one long); None before the first one.
pub fn tilt_now() -> Option<egui::Vec2> {
    let packed = with_activity(|env, activity| env.call_method(activity, jni::jni_str!("tiltNow"), jni::jni_sig!("()J"), &[])?.j()).ok()?;
    let (x, y) = (f32::from_bits((packed >> 32) as u32), f32::from_bits(packed as u32));
    (x.is_finite() && y.is_finite()).then(|| egui::vec2(x, y))
}

/// Android 1.7: this app's public folder on each of the phone's storages (`Android/media/<package>`,
/// `UmpActivity.mediaDirs()`), which a computer sees over USB and Android makes on asking.
pub fn media_dirs() -> Result<Vec<std::path::PathBuf>, String> {
    let text = with_activity(|env, activity| {
        let value = env.call_method(activity, jni::jni_str!("mediaDirs"), jni::jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        env.cast_local::<jni::objects::JString>(value)?.try_to_string(env)
    })?;
    Ok(text.lines().filter(|l| !l.is_empty()).map(std::path::PathBuf::from).collect())
}

/// 2.43, receiving songs from a computer (`UmpActivity.receiving()`, `Receiving.java`): `on` while
/// the phone receives (it then answers a computer's search on Wi-Fi), and `title` and `text` of
/// the notification that keeps the app running while a computer is connected (both empty: none).
pub fn receiving(on: bool, title: &str, text: &str) {
    let told = with_activity(|env, activity| {
        let title = jni::objects::JString::new(env, title)?;
        let text = jni::objects::JString::new(env, text)?;
        env.call_method(
            activity,
            jni::jni_str!("receiving"),
            jni::jni_sig!("(ZLjava/lang/String;Ljava/lang/String;)V"),
            &[jni::objects::JValue::Bool(on), jni::objects::JValue::Object(&title), jni::objects::JValue::Object(&text)],
        )?;
        Ok(())
    });
    if let Err(e) = told {
        let _ = realhires::applog::warning("android", &format!("Receiving songs could not be kept running in the background: {e}"));
    }
}

/// Android 1.3.0: the phone's own volume panel (`UmpActivity.showVolumePanel()`), for a tap on
/// Playback info's Volume (the app has no volume slider on a phone).
pub fn show_volume_panel() {
    let shown = with_activity(|env, activity| {
        env.call_method(activity, jni::jni_str!("showVolumePanel"), jni::jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Err(e) = shown {
        let _ = realhires::applog::warning("android", &format!("The phone's volume panel could not be shown: {e}"));
    }
}

/// Log's Save to Downloads on the phone (the user's ask of 2026-12-14): the log's day files
/// joined into one text file in the phone's Downloads folder (`UmpActivity.saveLogs()`), where a
/// file manager and other apps find it. Returns where it went, or what went wrong.
pub fn save_logs(dir: &std::path::Path, file_name: &str) -> Result<String, String> {
    if dir != realhires::applog::folder() {
        return Err(format!("only the log in {} can be saved", realhires::applog::folder().display()));
    }
    let names = realhires::applog::log_files(dir);
    if names.is_empty() {
        return Err("the log has no files yet".into());
    }
    let answer = with_activity(|env, activity| {
        use jni::objects::{JObjectArray, JString};
        let first = JString::new(env, names[0].as_str())?;
        let array = JObjectArray::<JString>::new(env, names.len(), &first)?;
        for (i, name) in names.iter().enumerate().skip(1) {
            let name = JString::new(env, name.as_str())?;
            array.set_element(env, i, &name)?;
        }
        let file = JString::new(env, file_name)?;
        let value = env
            .call_method(
                activity,
                jni::jni_str!("saveLogs"),
                jni::jni_sig!("([Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[jni::objects::JValue::Object(&array), jni::objects::JValue::Object(&file)],
            )?
            .l()?;
        let text = env.cast_local::<JString>(value)?;
        if text.is_null() {
            return Ok(String::new());
        }
        text.try_to_string(env)
    })?;
    match answer.strip_prefix("OK:") {
        Some(place) => Ok(place.to_string()),
        None if answer.is_empty() => Err("the phone gave no answer".into()),
        None => Err(answer),
    }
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

/// The activity (`UmpActivity`), a global reference that `AndroidApp` holds for as long as the
/// app runs; None before `main()`. (ndk_context's context is the Application, not the activity:
/// starting an activity from it failed without FLAG_ACTIVITY_NEW_TASK, the user's report on 1.0
/// of 2026-12-14, and it has none of `UmpActivity`'s methods.)
pub fn activity_ptr() -> Option<*mut std::ffi::c_void> {
    APP.get().map(|a| a.activity_as_ptr()).filter(|p| !p.is_null())
}

/// Android 1.15.1: where the phone is, as Android knows it (`Where.java`), for `places.rs`.
pub struct Whereabouts;

impl crate::places::OwnPlace for Whereabouts {
    fn allowed(&self) -> bool {
        with_activity(|env, activity| env.call_method(activity, jni::jni_str!("placeAllowed"), jni::jni_sig!("()Z"), &[])?.z()).unwrap_or(false)
    }

    fn ask(&self, how: crate::places::Ask) {
        let how = jni::objects::JValue::Int(how as i32);
        if let Err(e) = with_activity(|env, activity| env.call_method(activity, jni::jni_str!("askPlace"), jni::jni_sig!("(I)V"), &[how]).map(|_| ())) {
            realhires::applog::warning("android", &format!("Could not ask for the phone's location: {e}"));
        }
    }

    fn now(&self) -> String {
        let told = with_activity(|env, activity| {
            let value = env.call_method(activity, jni::jni_str!("placeNow"), jni::jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            let value = env.cast_local::<jni::objects::JString>(value)?;
            value.try_to_string(env)
        });
        told.unwrap_or_else(|e| {
            realhires::applog::warning("android", &format!("Could not ask where the phone is: {e}"));
            "none".into()
        })
    }
}

/// Android 1.17: whether the app may hear the microphone, for the add-ons
/// (`realhires::addons::Microphone`); `ask` first has Android ask the user for it (`Ask.java`).
pub fn microphone(ask: Option<bool>) -> bool {
    use crate::places::Ask;
    let allowed = with_activity(|env, activity| env.call_method(activity, jni::jni_str!("microphoneAllowed"), jni::jni_sig!("()Z"), &[])?.z()).unwrap_or(false);
    if let Some(surely) = ask.filter(|_| !allowed) {
        let how = jni::objects::JValue::Int(if surely { Ask::Surely } else { Ask::Once } as i32);
        if let Err(e) = with_activity(|env, activity| env.call_method(activity, jni::jni_str!("askMicrophone"), jni::jni_sig!("(I)V"), &[how]).map(|_| ())) {
            realhires::applog::warning("android", &format!("Could not ask for the microphone: {e}"));
        }
    }
    allowed
}

/// Android 1.17: keeps the display on while the app's window is shown, or no longer (`awake.rs`).
pub fn keep_awake(on: bool) -> bool {
    let on = jni::objects::JValue::Bool(on);
    with_activity(|env, activity| env.call_method(activity, jni::jni_str!("keepAwake"), jni::jni_sig!("(Z)V"), &[on]).map(|_| ())).is_ok()
}

/// Runs `f` with the JNI environment and the activity (`UmpActivity`, `activity_ptr()`).
pub fn with_activity<T>(
    f: impl FnOnce(&mut jni::Env, &jni::objects::JObject) -> Result<T, jni::errors::Error>,
) -> Result<T, String> {
    let ctx = ndk_context::android_context();
    let Some(activity) = activity_ptr() else {
        return Err("no Android activity".into());
    };
    if ctx.vm().is_null() {
        return Err("no Android context".into());
    }
    // Safety: checked for null above; AndroidApp holds a global reference to the activity
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm() as _) };
    vm.attach_current_thread(|env| -> Result<T, jni::errors::Error> {
        let activity: jni::sys::jobject = activity as _;
        let activity = unsafe { env.as_cast_raw::<jni::refs::Global<jni::objects::JObject>>(&activity) }?;
        f(env, &activity)
    })
    .map_err(|e| e.to_string())
}

/// The app as eframe runs it: the player, shared with `Background`.
struct Shared(Rc<RefCell<Option<crate::GuiApp>>>);

impl eframe::App for Shared {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(a) = self.0.borrow_mut().as_mut() {
            a.logic(ctx, frame);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(a) = self.0.borrow_mut().as_mut() {
            a.ui(ui, frame);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(a) = self.0.borrow_mut().as_mut() {
            a.raw_input_hook(ctx, raw_input);
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(a) = self.0.borrow_mut().as_mut() {
            a.on_exit(gl);
        }
    }
}

/// How often the player's logic runs while the window is gone.
const HIDDEN_TICK: Duration = Duration::from_millis(200);

/// eframe's event loop, plus what keeps the music going while the app's window is gone (the
/// user's ask of 2026-12-13: playing with the screen off or another app in front). Android takes
/// the window away when the app goes to the background, and eframe then runs nothing at all, so
/// the next song never started and the phone's media controls were never answered. While
/// suspended, this runs the player's logic (`Player::logic()`: the next song, the history,
/// scrobbling, the media controls, saving) every `HIDDEN_TICK`, as eframe does for a minimized
/// window on a desktop; `PlaybackService` keeps the app running meanwhile.
struct Background<'a> {
    eframe: eframe::EframeWinitApplication<'a>,
    app: Rc<RefCell<Option<crate::GuiApp>>>,
    ctx: Rc<RefCell<Option<egui::Context>>>,
    hidden: bool,
    next: Instant,
}

impl Background<'_> {
    fn tick(&mut self) {
        let Some(ctx) = self.ctx.borrow().clone() else { return };
        let mut app = self.app.borrow_mut();
        let Some(player) = app.as_mut().and_then(|a| a.0.as_mut()) else { return };
        let mut raw = egui::RawInput::default();
        raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { minimized: Some(true), ..Default::default() });
        let _ = ctx.run_logic(&raw, |ctx| player.logic(ctx));
    }
}

impl ApplicationHandler<eframe::UserEvent> for Background<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.hidden = false;
        self.eframe.resumed(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.suspended(event_loop);
        self.hidden = true;
        self.next = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        self.eframe.window_event(event_loop, window_id, event);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.eframe.new_events(event_loop, cause);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: eframe::UserEvent) {
        self.eframe.user_event(event_loop, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, device_id: DeviceId, event: DeviceEvent) {
        self.eframe.device_event(event_loop, device_id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.about_to_wait(event_loop);
        if self.hidden {
            let now = Instant::now();
            if now >= self.next {
                self.tick();
                self.next = now + HIDDEN_TICK;
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next));
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.memory_warning(event_loop);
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
    crate::androidmedia::register();
    let event_loop = match EventLoop::<eframe::UserEvent>::with_user_event().with_android_app(app).build() {
        Ok(l) => l,
        Err(e) => {
            realhires::applog::error("app", &format!("The window could not be opened: {e}"));
            return;
        }
    };
    let shared: Rc<RefCell<Option<crate::GuiApp>>> = Rc::new(RefCell::new(None));
    let context: Rc<RefCell<Option<egui::Context>>> = Rc::new(RefCell::new(None));
    let (app_slot, ctx_slot) = (shared.clone(), context.clone());
    let eframe = eframe::create_native(
        realhires::APP_NAME,
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            let mut player = crate::player::Player::new(&cc.egui_ctx, cfg, vec![]);
            player.media.attach(cc, &cc.egui_ctx);
            *ctx_slot.borrow_mut() = Some(cc.egui_ctx.clone());
            *app_slot.borrow_mut() = Some(crate::GuiApp(Some(player)));
            Ok(Box::new(Shared(app_slot)))
        }),
        &event_loop,
    );
    let mut background = Background { eframe, app: shared, ctx: context, hidden: false, next: Instant::now() };
    if let Err(e) = event_loop.run_app(&mut background) {
        realhires::applog::error("app", &format!("The window could not be opened: {e}"));
    }
    // the notification and the playback service go with the app
    crate::androidmedia::stopped();
}
