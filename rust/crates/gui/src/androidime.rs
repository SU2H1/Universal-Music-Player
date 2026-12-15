//! Typing on Android, Japanese included (issue #13 item 9; the user's ask of 2026-12-13).
//!
//! NativeActivity's view takes only key events, and winit's Android backend turns none of a
//! keyboard's composing into text, so the APK's activity is `UmpActivity`
//! (`packaging/android/java/…/UmpActivity.java`): NativeActivity plus a one-pixel view that the
//! keyboard is connected to. Its connection calls the native methods registered here
//! (`register()`) on Android's UI thread; each one becomes egui's IME or key events
//! (`events_of()`), queued until the app's next frame takes them (`take_events()`, from
//! `GuiApp::raw_input_hook()`). The keyboard is shown while one of the app's text boxes has the
//! focus and put away when none has (`Follow`, `follow_focus()`), through the activity's
//! `showKeyboard(boolean)`.
//!
//! What the keyboard composes (a Japanese reading before it is converted, a word a Latin keyboard
//! is still guessing) is egui's IME preedit, shown underlined in the text box; what it commits
//! replaces it. Delete, Enter and the arrows come as key presses.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use egui::{Event, ImeEvent, Key, Modifiers};

/// What the keyboard did, as `UmpActivity`'s connection tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    /// The text being composed ("" ends the composition without typing anything).
    Preedit(String),
    /// Text typed, in place of the text being composed.
    Commit(String),
    /// A key pressed (Android's `KeyEvent.KEYCODE_*`).
    Key(i32),
    /// Characters to delete before and after the cursor.
    Delete { before: usize, after: usize },
}

/// egui's key for an Android key code that a keyboard sends while typing (None for the others).
pub fn key_of(code: i32) -> Option<Key> {
    Some(match code {
        67 => Key::Backspace,      // KEYCODE_DEL
        112 => Key::Delete,        // KEYCODE_FORWARD_DEL
        66 | 160 => Key::Enter,    // KEYCODE_ENTER, KEYCODE_NUMPAD_ENTER
        61 => Key::Tab,            // KEYCODE_TAB
        19 => Key::ArrowUp,        // KEYCODE_DPAD_UP
        20 => Key::ArrowDown,      // KEYCODE_DPAD_DOWN
        21 => Key::ArrowLeft,      // KEYCODE_DPAD_LEFT
        22 => Key::ArrowRight,     // KEYCODE_DPAD_RIGHT
        122 => Key::Home,          // KEYCODE_MOVE_HOME
        123 => Key::End,           // KEYCODE_MOVE_END
        111 => Key::Escape,        // KEYCODE_ESCAPE
        _ => return None,
    })
}

/// egui's events for what the keyboard did.
pub fn events_of(typed: Typed) -> Vec<Event> {
    match typed {
        Typed::Preedit(text) => vec![Event::Ime(ImeEvent::Preedit { text, active_range_chars: None })],
        Typed::Commit(text) => vec![Event::Ime(ImeEvent::Commit(text))],
        Typed::Delete { before, after } => {
            vec![Event::Ime(ImeEvent::DeleteSurrounding { before_chars: before, after_chars: after })]
        }
        Typed::Key(code) => match key_of(code) {
            Some(key) => [true, false]
                .into_iter()
                .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
                .collect(),
            None => Vec::new(),
        },
    }
}

/// Whether the keyboard should be up, from the text box that has the focus.
#[derive(Default, Debug)]
pub struct Follow {
    /// the text box the keyboard was last shown for
    shown_for: Option<egui::Id>,
}

impl Follow {
    /// `focused`: the text box that has the focus and where it is; `taps`: where fingers were
    /// lifted since the last frame. Some(true) shows the keyboard (another text box got the
    /// focus, or the one that has it was tapped again: Back may have put the keyboard away),
    /// Some(false) puts it away (no text box has the focus any more), None leaves it.
    pub fn step(&mut self, focused: Option<(egui::Id, egui::Rect)>, taps: &[egui::Pos2]) -> Option<bool> {
        match focused {
            Some((id, rect)) => {
                if self.shown_for != Some(id) {
                    self.shown_for = Some(id);
                    Some(true)
                } else if taps.iter().any(|p| rect.contains(*p)) {
                    Some(true)
                } else {
                    None
                }
            }
            None => self.shown_for.take().map(|_| false),
        }
    }
}

/// The text box that has the focus (from the last frame) and where it is.
pub fn focused_text_box(ctx: &egui::Context) -> Option<(egui::Id, egui::Rect)> {
    if !ctx.text_edit_focused() {
        return None;
    }
    let id = ctx.memory(|m| m.focused())?;
    let rect = ctx.read_response(id).map(|r| r.rect).unwrap_or(egui::Rect::NOTHING);
    Some((id, rect))
}

/// Where fingers (or the mouse) were lifted in these events.
pub fn taps(events: &[Event]) -> Vec<egui::Pos2> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(*pos),
            _ => None,
        })
        .collect()
}

#[cfg(target_os = "android")]
pub use android::{follow_focus, register, take_events};

#[cfg(target_os = "android")]
mod android {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    use jni::objects::{JClass, JString};
    use jni::{jni_sig, jni_str, EnvUnowned, JValue, NativeMethod};

    use crate::android::with_activity;

    use super::{events_of, Follow, Typed};

    /// The events typed since the app's last frame.
    static QUEUE: Mutex<Vec<egui::Event>> = Mutex::new(Vec::new());
    /// The app's context, to wake it up when something was typed.
    static CONTEXT: OnceLock<egui::Context> = OnceLock::new();
    /// The native methods are registered (the activity is `UmpActivity`).
    static READY: AtomicBool = AtomicBool::new(false);
    static FOLLOW: Mutex<Follow> = Mutex::new(Follow { shown_for: None });

    fn queue(typed: Typed) {
        if let Ok(mut q) = QUEUE.lock() {
            q.extend(events_of(typed));
        }
        if let Some(ctx) = CONTEXT.get() {
            ctx.request_repaint();
        }
    }

    extern "system" fn ime_preedit<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, text: JString<'local>) {
        env.with_env(|env| -> jni::errors::Result<()> {
            queue(Typed::Preedit(text.try_to_string(env)?));
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    extern "system" fn ime_commit<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, text: JString<'local>) {
        env.with_env(|env| -> jni::errors::Result<()> {
            queue(Typed::Commit(text.try_to_string(env)?));
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    extern "system" fn ime_key<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, code: jni::sys::jint) {
        env.with_env(|_| -> jni::errors::Result<()> {
            queue(Typed::Key(code));
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    extern "system" fn ime_delete<'local>(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        before: jni::sys::jint,
        after: jni::sys::jint,
    ) {
        env.with_env(|_| -> jni::errors::Result<()> {
            queue(Typed::Delete { before: before.max(0) as usize, after: after.max(0) as usize });
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    /// Android 1.3.1: a line for the app's log from the Java side (`UmpActivity.log()`): a
    /// warning (the keyboard was asked for and did not come up, with what stopped it), or an
    /// entry of Debug mode (what another app's sound did: the audio focus, `Focus.java`).
    extern "system" fn log_line<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, warning: jni::sys::jboolean, line: JString<'local>) {
        env.with_env(|env| -> jni::errors::Result<()> {
            let line = line.try_to_string(env)?;
            if warning == jni::sys::jboolean::from(true) {
                let _ = realhires::applog::warning("android", &line);
            } else {
                let _ = realhires::applog::debug("android", &line);
            }
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>()
    }

    /// Hands `UmpActivity`'s native methods the functions above. Without them (an activity that
    /// is not `UmpActivity`) the keyboard types nothing, and the reason is logged.
    pub fn register() {
        let result = with_activity(|env, activity| {
            let class = env.get_object_class(activity)?;
            // Safety: each function has the parameters its signature names, after the JNI
            // environment and the class (the methods are static)
            let methods = unsafe {
                [
                    NativeMethod::from_raw_parts(jni_str!("imePreedit"), jni_str!("(Ljava/lang/String;)V"), ime_preedit as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("imeCommit"), jni_str!("(Ljava/lang/String;)V"), ime_commit as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("imeKey"), jni_str!("(I)V"), ime_key as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("imeDelete"), jni_str!("(II)V"), ime_delete as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("logLine"), jni_str!("(ZLjava/lang/String;)V"), log_line as *mut c_void),
                ]
            };
            unsafe { env.register_native_methods(&class, &methods) }
        });
        match result {
            Ok(()) => READY.store(true, Ordering::Relaxed),
            Err(e) => {
                realhires::applog::warning("android", &format!("The keyboard cannot type into the app: {e}"));
            }
        }
    }

    /// Shows or hides the keyboard (`UmpActivity.showKeyboard()`, which does it on the UI thread).
    fn show_keyboard(show: bool) {
        if !READY.load(Ordering::Relaxed) {
            return;
        }
        let result = with_activity(|env, activity| {
            env.call_method(activity, jni_str!("showKeyboard"), jni_sig!("(Z)V"), &[JValue::Bool(show)])?;
            Ok(())
        });
        if let Err(e) = result {
            let _ = realhires::applog::warning("android", &format!("Could not show or hide the keyboard: {e}"));
        }
    }

    /// Before each frame: shows the keyboard for a text box that got the focus (or was tapped
    /// again), puts it away when none has it.
    pub fn follow_focus(ctx: &egui::Context, raw: &egui::RawInput) {
        let _ = CONTEXT.set(ctx.clone());
        let focused = super::focused_text_box(ctx);
        let taps = super::taps(&raw.events);
        let step = FOLLOW.lock().ok().and_then(|mut f| f.step(focused, &taps));
        if let Some(show) = step {
            show_keyboard(show);
        }
    }

    /// The events typed since the last frame.
    pub fn take_events() -> Vec<egui::Event> {
        QUEUE.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typing Japanese the way a phone's keyboard does it reaches a text box: the reading is
    /// composed, then converted and committed, Delete takes a character away and Enter is a key.
    #[test]
    fn keyboard_events_type_into_a_text_box() {
        let ctx = egui::Context::default();
        let mut text = String::from("ab");
        let id = egui::Id::new("typing-test");
        let mut frame = |ctx: &egui::Context, text: &mut String, events: Vec<Event>| {
            let raw = egui::RawInput { events, ..Default::default() };
            ctx.run_ui(raw, |ui| {
                let r = ui.add(egui::TextEdit::singleline(text).id(id));
                r.request_focus();
            })
            .drop_without_applying_deltas();
        };
        frame(&ctx, &mut text, Vec::new());
        frame(&ctx, &mut text, Vec::new());
        // the cursor at the end
        frame(&ctx, &mut text, events_of(Typed::Key(123)));
        frame(&ctx, &mut text, events_of(Typed::Preedit("に".into())));
        assert_eq!(text, "abに");
        frame(&ctx, &mut text, events_of(Typed::Preedit("にほん".into())));
        assert_eq!(text, "abにほん");
        frame(&ctx, &mut text, events_of(Typed::Commit("日本".into())));
        assert_eq!(text, "ab日本");
        frame(&ctx, &mut text, events_of(Typed::Commit("語".into())));
        assert_eq!(text, "ab日本語");
        frame(&ctx, &mut text, events_of(Typed::Key(67)));
        assert_eq!(text, "ab日本");
        frame(&ctx, &mut text, events_of(Typed::Delete { before: 1, after: 0 }));
        assert_eq!(text, "ab日");
        // an abandoned composition leaves nothing behind
        frame(&ctx, &mut text, events_of(Typed::Preedit("か".into())));
        assert_eq!(text, "ab日か");
        frame(&ctx, &mut text, events_of(Typed::Preedit(String::new())));
        assert_eq!(text, "ab日");
        assert_eq!(events_of(Typed::Key(66)).len(), 2);
        assert!(events_of(Typed::Key(4)).is_empty(), "Back is not a typing key");
    }

    #[test]
    fn keyboard_follows_the_focused_text_box() {
        let mut f = Follow::default();
        let a = egui::Id::new("a");
        let b = egui::Id::new("b");
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(100.0, 30.0));
        assert_eq!(f.step(None, &[]), None);
        assert_eq!(f.step(Some((a, rect)), &[]), Some(true));
        assert_eq!(f.step(Some((a, rect)), &[]), None);
        // tapped again (Back may have put the keyboard away)
        assert_eq!(f.step(Some((a, rect)), &[egui::pos2(20.0, 20.0)]), Some(true));
        // a tap elsewhere leaves it
        assert_eq!(f.step(Some((a, rect)), &[egui::pos2(300.0, 300.0)]), None);
        assert_eq!(f.step(Some((b, rect)), &[]), Some(true));
        assert_eq!(f.step(None, &[]), Some(false));
        assert_eq!(f.step(None, &[]), None);
    }
}
