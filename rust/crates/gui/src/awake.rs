//! 2.52: keeps the display from switching itself off, and the screen saver away, while an
//! add-on's stage that asks for it (`"awake": true`) is shown and a song plays: Windows'
//! execution state, an activity of macOS's process info, on Linux the desktop's
//! `org.freedesktop.ScreenSaver` (KDE, GNOME, Xfce and others), and on Android (1.17) a flag of
//! the app's window.  The system's own settings are never changed, and all of it ends with the
//! app.

/// The display kept on, while `set(true)`.
#[derive(Default)]
pub struct Awake {
    on: bool,
    held: Option<Held>,
}

impl Awake {
    pub fn set(&mut self, on: bool) {
        if self.on == on {
            return;
        }
        self.on = on;
        // (dropped: the display follows the system's settings again; the tests leave it alone)
        self.held = if on && !cfg!(test) { Held::new() } else { None };
    }

    #[cfg(test)]
    pub fn is_on(&self) -> bool {
        self.on
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
const WHY: &str = "Showing a screen while music plays";

#[cfg(windows)]
struct Held;

#[cfg(windows)]
impl Held {
    /// The state belongs to the thread that sets it, which is the window's.
    fn new() -> Option<Held> {
        use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
        let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
        said(before.0 != 0).then_some(Held)
    }
}

#[cfg(windows)]
impl Drop for Held {
    fn drop(&mut self) {
        use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(target_os = "macos")]
struct Held(objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>);

#[cfg(target_os = "macos")]
impl Held {
    fn new() -> Option<Held> {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let what = NSActivityOptions::IdleDisplaySleepDisabled | NSActivityOptions::IdleSystemSleepDisabled;
        let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(what, &NSString::from_str(WHY));
        said(true).then_some(Held(activity))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Held {
    fn drop(&mut self) {
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

/// The desktop is asked in a thread of its own, whose connection holds the request until the
/// sender is dropped.
#[cfg(target_os = "linux")]
struct Held(#[allow(dead_code)] std::sync::mpsc::Sender<()>);

#[cfg(target_os = "linux")]
impl Held {
    fn new() -> Option<Held> {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("awake".into())
            .spawn(move || {
                said(hold(realhires::APP_NAME, &rx).is_ok());
            })
            .ok()?;
        Some(Held(tx))
    }
}

/// Holds the display on until `end` is over.
#[cfg(target_os = "linux")]
fn hold(app: &str, end: &std::sync::mpsc::Receiver<()>) -> zbus::Result<()> {
    const NAME: &str = "org.freedesktop.ScreenSaver";
    const PATH: &str = "/org/freedesktop/ScreenSaver";
    let bus = zbus::blocking::Connection::session()?;
    let cookie: u32 = bus.call_method(Some(NAME), PATH, Some(NAME), "Inhibit", &(app, WHY))?.body().deserialize()?;
    let _ = end.recv(); // (an error: the sender is gone)
    bus.call_method(Some(NAME), PATH, Some(NAME), "UnInhibit", &(cookie,))?;
    Ok(())
}

#[cfg(target_os = "android")]
struct Held;

#[cfg(target_os = "android")]
impl Held {
    fn new() -> Option<Held> {
        said(crate::android::keep_awake(true)).then_some(Held)
    }
}

#[cfg(target_os = "android")]
impl Drop for Held {
    fn drop(&mut self) {
        crate::android::keep_awake(false);
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "android")))]
struct Held;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "android")))]
impl Held {
    fn new() -> Option<Held> {
        None
    }
}

/// The log says when the system refused.
#[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "android"))]
fn said(ok: bool) -> bool {
    if !ok {
        realhires::applog::warning("app", "The system did not let the player keep the display on.");
    }
    ok
}
