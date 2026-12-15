//! The phone's media controls and playing in the background (issue #13 item 9; the user's ask of
//! 2026-12-13: "Background / screen-off playback" and "Lock screen, notification, headset
//! controls").
//!
//! `MediaControls` (mediacontrols.rs) tells the system what plays only when it changes; on
//! Android that goes to `UmpActivity.mediaState()` (`show()`), which hands it to a MediaSession
//! (the lock screen, the quick settings' player, headsets, cars) and to the notification of
//! `PlaybackService`, a foreground service that keeps the app running while a song is loaded
//! (`packaging/android/java/…/Media.java`, `PlaybackService.java`). Their buttons come back
//! through the native method `mediaAction` (`register()`), as the same `Asked` that the desktop's
//! media controls send, and the player carries them out in `media_controls_tick()`, which
//! `android::Background` keeps calling while the app's window is gone.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use crate::mediacontrols::{Asked, Shown, State};

/// What a button of the phone's controls asks for (`Media.PLAY`… in Media.java; `arg` is the
/// position in milliseconds for SEEK_TO).
pub fn asked_of_action(action: i32, arg: i64) -> Option<Asked> {
    Some(match action {
        1 => Asked::Play,
        2 => Asked::Pause,
        3 => Asked::Toggle,
        4 => Asked::Next,
        5 => Asked::Previous,
        6 => Asked::Stop,
        7 => Asked::SetPosition(arg.max(0) as f64 / 1000.0),
        // Android 1.3.0: the home-screen widget's Like and Dislike (Widget.java)
        8 => Asked::Like,
        9 => Asked::Dislike,
        _ => return None,
    })
}

/// `Media.STOPPED`, `PAUSED` or `PLAYING`.
pub fn state_code(state: State) -> i32 {
    match state {
        State::Stopped => 0,
        State::Paused => 1,
        State::Playing => 2,
    }
}

/// What `UmpActivity.mediaState()` is given: title, artist, album, length (ms), cover file,
/// state, position (ms), and (Android 1.3.0, the widget) liked 1, disliked -1 or neither 0.
/// Nothing loaded is the stopped state with empty texts.
#[allow(clippy::type_complexity)]
pub fn state_of(shown: &Shown) -> (String, String, String, i64, Option<String>, i32, i64, i32) {
    let song = shown.song.clone().unwrap_or_default();
    let state = if shown.song.is_none() { 0 } else { state_code(shown.state) };
    (
        song.title,
        song.artist,
        song.album,
        (song.length.max(0.0) * 1000.0) as i64,
        song.cover.map(|p| p.to_string_lossy().into_owned()),
        state,
        (shown.position.max(0.0) * 1000.0) as i64,
        if shown.song.is_none() { 0 } else { shown.opinion as i32 },
    )
}

#[cfg(target_os = "android")]
pub use android::{auto_error, listen, register, show, stopped};

#[cfg(target_os = "android")]
mod android {
    use std::ffi::c_void;
    use std::sync::mpsc::Sender;
    use std::sync::Mutex;

    use jni::objects::{JClass, JObject, JString};
    use jni::{jni_sig, jni_str, EnvUnowned, JValue, NativeMethod};

    use crate::android::with_activity;
    use crate::mediacontrols::{Asked, Shown};

    /// Where the buttons go: the player's media controls, and its context to wake it up.
    static LISTENER: Mutex<Option<(Sender<Asked>, egui::Context)>> = Mutex::new(None);

    extern "system" fn media_action<'local>(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        action: jni::sys::jint,
        arg: jni::sys::jlong,
    ) {
        env.with_env(|_| -> jni::errors::Result<()> {
            if let (Some(asked), Ok(listener)) = (super::asked_of_action(action, arg), LISTENER.lock()) {
                if let Some((tx, ctx)) = listener.as_ref() {
                    if tx.send(asked).is_ok() {
                        ctx.request_repaint();
                    }
                }
            }
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    /// Hands what was asked to the player; false when it is not there to take it.
    fn send(asked: Asked) -> bool {
        let Ok(listener) = LISTENER.lock() else { return false };
        match listener.as_ref() {
            Some((tx, ctx)) if tx.send(asked).is_ok() => {
                ctx.request_repaint();
                true
            }
            _ => false,
        }
    }

    /// APK 1.1, Android Auto: `UmpActivity.autoPlay(id)`, an item chosen in the car.
    extern "system" fn auto_play<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, id: JString<'local>) -> jni::sys::jboolean {
        env.with_env(|env| -> jni::errors::Result<jni::sys::jboolean> { Ok(jni::sys::jboolean::from(send(Asked::PlayItem(id.try_to_string(env)?)))) })
            .resolve::<jni::errors::LogErrorAndDefault>()
    }

    /// APK 1.1, Android Auto: `UmpActivity.autoSearch(words)`, a voice command.
    extern "system" fn auto_search<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, words: JString<'local>) -> jni::sys::jboolean {
        env.with_env(|env| -> jni::errors::Result<jni::sys::jboolean> { Ok(jni::sys::jboolean::from(send(Asked::Search(words.try_to_string(env)?)))) })
            .resolve::<jni::errors::LogErrorAndDefault>()
    }

    /// APK 1.1: a message for the car's screen (`UmpActivity.autoError` → `Media.error`).
    pub fn auto_error(text: &str) {
        let result = with_activity(|env, activity| {
            let text = JString::new(env, text)?;
            env.call_method(activity, jni_str!("autoError"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&text)])?;
            Ok(())
        });
        if let Err(e) = result {
            let _ = realhires::applog::warning("android", &format!("Android Auto could not be told: {e}"));
        }
    }

    /// Hands `UmpActivity.mediaAction` (and APK 1.1's `autoPlay` and `autoSearch`) their functions.
    pub fn register() {
        let result = with_activity(|env, activity| {
            let class = env.get_object_class(activity)?;
            // Safety: each function takes the JNI environment, the class (a static method) and
            // the arguments its signature names, and returns what it says
            let methods = unsafe {
                [
                    NativeMethod::from_raw_parts(jni_str!("mediaAction"), jni_str!("(IJ)V"), media_action as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("autoPlay"), jni_str!("(Ljava/lang/String;)Z"), auto_play as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("autoSearch"), jni_str!("(Ljava/lang/String;)Z"), auto_search as *mut c_void),
                ]
            };
            unsafe { env.register_native_methods(&class, &methods) }
        });
        if let Err(e) = result {
            let _ = realhires::applog::warning("android", &format!("The phone's media controls cannot reach the app: {e}"));
        }
    }

    /// The buttons go to `tx` from now on; the notification gets its texts in the app's language.
    pub fn listen(tx: Sender<Asked>, ctx: egui::Context) {
        if let Ok(mut l) = LISTENER.lock() {
            *l = Some((tx, ctx));
        }
        let texts = [
            realhires::tr!("Playback"),
            realhires::tr!("Play"),
            realhires::tr!("Pause"),
            realhires::tr!("Next"),
            realhires::tr!("Previous"),
            // (Android 1.3.0: the home-screen widget's buttons)
            realhires::tr!("Like"),
            realhires::tr!("Dislike"),
        ];
        let result = with_activity(|env, activity| {
            let mut strings = Vec::new();
            for t in &texts {
                strings.push(JString::new(env, t.to_string())?);
            }
            let args: Vec<JValue> = strings.iter().map(|s| JValue::Object(s)).collect();
            env.call_method(
                activity,
                jni_str!("mediaTexts"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                &args,
            )?;
            Ok(())
        });
        if let Err(e) = result {
            let _ = realhires::applog::warning("android", &format!("The phone's media controls cannot be used: {e}"));
        }
    }

    /// Tells the phone what plays now (only when it changed: `MediaControls::show()`).
    pub fn show(shown: &Shown) {
        let (title, artist, album, length, cover, state, position, opinion) = super::state_of(shown);
        let result = with_activity(|env, activity| {
            let title = JString::new(env, title.as_str())?;
            let artist = JString::new(env, artist.as_str())?;
            let album = JString::new(env, album.as_str())?;
            let cover = match &cover {
                Some(c) => Some(JString::new(env, c.as_str())?),
                None => None,
            };
            let null = JObject::null();
            let cover_arg = match &cover {
                Some(c) => JValue::Object(c),
                None => JValue::Object(&null),
            };
            env.call_method(
                activity,
                jni_str!("mediaState"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;IJI)V"),
                &[
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Object(&album),
                    JValue::Long(length),
                    cover_arg,
                    JValue::Int(state),
                    JValue::Long(position),
                    JValue::Int(opinion),
                ],
            )?;
            Ok(())
        });
        // (once until it works again: 1.0 wrote it at every change of what plays, hundreds of
        // entries, because the call went to the Application instead of the activity)
        static FAILING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        // (Debug mode: what the media controls were told, APK 1.2)
        let says = ["stopped", "paused", "playing"].get(state as usize).copied().unwrap_or("?");
        let _ = realhires::applog::debug("android", &format!("Told the media controls: {says} at {position} ms, \"{title}\"."));
        match result {
            Ok(()) => FAILING.store(false, std::sync::atomic::Ordering::Relaxed),
            Err(e) => {
                if !FAILING.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let _ = realhires::applog::warning("android", &format!("The phone's media controls could not be told what plays: {e}"));
                }
            }
        }
    }

    /// The app is closing: the notification and the service go.
    pub fn stopped() {
        show(&Shown::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mediacontrols::Song;

    #[test]
    fn phone_buttons_and_states() {
        assert_eq!(asked_of_action(1, 0), Some(Asked::Play));
        assert_eq!(asked_of_action(2, 0), Some(Asked::Pause));
        assert_eq!(asked_of_action(4, 0), Some(Asked::Next));
        assert_eq!(asked_of_action(5, 0), Some(Asked::Previous));
        assert_eq!(asked_of_action(7, 61_500), Some(Asked::SetPosition(61.5)));
        assert_eq!(asked_of_action(8, 0), Some(Asked::Like), "the widget's Like");
        assert_eq!(asked_of_action(9, 0), Some(Asked::Dislike), "the widget's Dislike");
        assert_eq!(asked_of_action(99, 0), None);
        assert_eq!(state_of(&Shown::default()).5, 0, "nothing loaded is stopped");
        let shown = Shown {
            song: Some(Song { title: "Song".into(), artist: "Artist".into(), album: "Album".into(), length: 200.25, cover: None }),
            state: State::Playing,
            position: 12.5,
            opinion: -1,
        };
        let (title, _, _, length, cover, state, position, opinion) = state_of(&shown);
        assert_eq!((title.as_str(), length, cover, state, position, opinion), ("Song", 200_250, None, 2, 12_500, -1));
    }
}
