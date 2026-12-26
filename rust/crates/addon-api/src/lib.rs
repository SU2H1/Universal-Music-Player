//! The C interface of Universal Music Player's add-ons (2.7, issue #13 item 6), and a small
//! kit for writing an add-on in Rust.
//!
//! An add-on is a native library (`.dll` on Windows, `.dylib` on macOS, `.so` on Linux) that
//! runs inside the player, as foobar2000's components do.  It exports one function,
//! `ump_addon_main` (`ENTRY`), which the player calls once with its `UmpHost` and which gives
//! back the add-on's `UmpAddon`.  Everything else goes through two calls that carry JSON text:
//! the player's messages to the add-on (`UmpAddon::handle`) and the add-on's requests to the
//! player (`UmpHost::call`).  New messages and requests can be added without changing this
//! interface; `API_VERSION` changes only when the structures below change.
//! `include/ump_addon.h` is the same interface for C and C++, and `docs/components.md`
//! ("Add-ons") lists the messages and requests.
//!
//! The rules every add-on and the player keep:
//!
//! * Text is UTF-8 and ends with a NUL byte.  A string returned by `handle` belongs to the
//!   add-on and is given back to it through `free_string`; a string returned by the host's
//!   `call` belongs to the player and is given back through the host's `free_string`.
//! * `info` is the add-on's description as JSON (see `docs/components.md`); it stays valid
//!   until `close`.
//! * The player calls `handle` from one thread at a time, never from the user interface's
//!   thread, so an add-on may take its time.
//! * `process` is for audio (add-ons that set `"dsp": true`): the player calls it with every
//!   block of decoded samples (interleaved 32-bit floats, after the VST plugins), from its
//!   decoding thread, which works about two seconds ahead of what is heard, possibly while
//!   `handle` runs on another thread.  It must be quick and must not wait for long.  The kit
//!   below makes `handle` and `process` take turns, so an add-on made with it that processes
//!   the sound should answer `handle` quickly.
//! * `close` is the last call; the player never calls the add-on after it.  The library stays
//!   loaded until the player quits, so threads the add-on started may still end.
//! * The host's functions may be called from any thread between `ump_addon_main` and `close`.
//! * Some requests (2.56: the library, Up Next, playlists and so on; `docs/components.md`,
//!   "The rest of the player") wait for the player's window, for a moment as a rule and for 5
//!   seconds at most until it takes them on.  They are refused within `process`, which must not
//!   wait, and the lock an add-on holds meanwhile is best one that `process` does not need.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Mutex;

pub mod json;

/// The version of the structures below.  The player loads add-ons built for this version.
pub const API_VERSION: u32 = 1;
/// The name of the function every add-on exports.
pub const ENTRY: &str = "ump_addon_main";

/// Log levels for `UmpHost::log`.
pub const LOG_INFO: i32 = 0;
pub const LOG_WARNING: i32 = 1;
pub const LOG_ERROR: i32 = 2;

/// What the player gives an add-on.
#[repr(C)]
pub struct UmpHost {
    pub api_version: u32,
    pub ctx: *mut c_void,
    /// A request to the player (`{"call": "now_playing"}` and so on); the answer is JSON,
    /// or NULL when the player has none.
    pub call: Option<unsafe extern "C" fn(ctx: *mut c_void, request: *const c_char) -> *mut c_char>,
    pub free_string: Option<unsafe extern "C" fn(ctx: *mut c_void, text: *mut c_char)>,
    /// A line for the player's log (Settings → Show Log…).
    pub log: Option<unsafe extern "C" fn(ctx: *mut c_void, level: i32, message: *const c_char)>,
}

/// What an add-on gives the player.
#[repr(C)]
pub struct UmpAddon {
    pub api_version: u32,
    /// The add-on's own data, passed back on every call.
    pub state: *mut c_void,
    /// The add-on's description as JSON.
    pub info: *const c_char,
    /// A message from the player (`{"type": "command", ...}` and so on); the answer is JSON or NULL.
    pub handle: Option<unsafe extern "C" fn(state: *mut c_void, message: *const c_char) -> *mut c_char>,
    pub free_string: Option<unsafe extern "C" fn(state: *mut c_void, text: *mut c_char)>,
    /// Audio: `frames` frames of `channels` interleaved 32-bit floats at `rate` Hz, changed in place.
    pub process: Option<unsafe extern "C" fn(state: *mut c_void, samples: *mut f32, frames: u32, channels: u32, rate: u32)>,
    pub close: Option<unsafe extern "C" fn(state: *mut c_void)>,
}

/// The type of `ump_addon_main`.
pub type EntryFn = unsafe extern "C" fn(host: *const UmpHost) -> *const UmpAddon;

// ---- the kit for add-ons written in Rust -------------------------------------------------

/// The player, as an add-on sees it.
#[derive(Clone, Copy)]
pub struct Host {
    raw: *const UmpHost,
}

// the player's functions may be called from any thread
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Host {
    /// # Safety
    /// `raw` must be the pointer the player passed to `ump_addon_main`.
    pub unsafe fn from_raw(raw: *const UmpHost) -> Host {
        Host { raw }
    }

    /// Sends a request (JSON) to the player and returns its answer.
    pub fn call(&self, request: &str) -> Option<String> {
        let host = unsafe { self.raw.as_ref()? };
        let call = host.call?;
        let text = CString::new(request).ok()?;
        let answer = unsafe { call(host.ctx, text.as_ptr()) };
        if answer.is_null() {
            return None;
        }
        let out = unsafe { CStr::from_ptr(answer) }.to_string_lossy().into_owned();
        if let Some(free) = host.free_string {
            unsafe { free(host.ctx, answer) };
        }
        Some(out)
    }

    /// Hands over a picture (2.56) for the shape `image` with `"pixels": name`: four bytes a
    /// pixel (red, green, blue, opacity), row by row from the top.  The player keeps a copy; the
    /// next one of the same name takes its place, and one with the width 0 takes it back.
    /// Err: why the player did not take it.
    pub fn pixels(&self, name: &str, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() as u64 != width as u64 * height as u64 * 4 {
            return Err(format!("{width} x {height} pixels are not {} bytes.", rgba.len()));
        }
        // (the address of the bytes: a call carries text only, and the player reads them during it)
        let request = json::obj(vec![("call", "pixels".into()), ("name", name.into())]).to_string();
        let request = format!("{}, \"width\": {width}, \"height\": {height}, \"address\": {}}}", request.trim_end_matches('}'), rgba.as_ptr() as usize);
        let answer = self.call(&request).and_then(|a| json::parse(&a)).ok_or("The player did not answer.")?;
        match answer.str_of("error") {
            "" => Ok(()),
            why => Err(why.to_string()),
        }
    }

    /// Writes a line to the player's log.
    pub fn log(&self, level: i32, message: &str) {
        let Some(host) = (unsafe { self.raw.as_ref() }) else { return };
        let (Some(log), Ok(text)) = (host.log, CString::new(message.replace('\0', " "))) else { return };
        unsafe { log(host.ctx, level, text.as_ptr()) };
    }
}

/// An add-on written in Rust: implement this and export it with `export_addon!`.
pub trait Addon: Send + 'static {
    /// The add-on's description as JSON (see `docs/components.md`).
    fn info(&self) -> String;
    /// A message from the player; the answer is JSON, or None.
    fn handle(&mut self, message: &str) -> Option<String>;
    /// Audio, for add-ons whose description says `"dsp": true`: a block of interleaved samples
    /// (`channels` per frame, at `rate` Hz) to change in place.
    fn process(&mut self, _samples: &mut [f32], _channels: u32, _rate: u32) {}
}

/// What `export_addon!` keeps for the player: the add-on behind a lock (`handle` and
/// `process` can come from two threads) and the strings handed out.
#[doc(hidden)]
pub struct Exported {
    pub addon: Mutex<Box<dyn Addon>>,
    pub info: CString,
    pub raw: UmpAddon,
}

#[doc(hidden)]
pub unsafe extern "C" fn export_handle(state: *mut c_void, message: *const c_char) -> *mut c_char {
    let Some(ex) = (state as *const Exported).as_ref() else { return std::ptr::null_mut() };
    if message.is_null() {
        return std::ptr::null_mut();
    }
    let message = CStr::from_ptr(message).to_string_lossy().into_owned();
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match ex.addon.lock() {
        Ok(mut a) => a.handle(&message),
        Err(_) => None,
    }));
    match answer {
        Ok(Some(text)) => CString::new(text.replace('\0', " ")).map(CString::into_raw).unwrap_or(std::ptr::null_mut()),
        _ => std::ptr::null_mut(),
    }
}

#[doc(hidden)]
pub unsafe extern "C" fn export_free(_state: *mut c_void, text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

#[doc(hidden)]
pub unsafe extern "C" fn export_process(state: *mut c_void, samples: *mut f32, frames: u32, channels: u32, rate: u32) {
    let Some(ex) = (state as *const Exported).as_ref() else { return };
    if samples.is_null() || channels == 0 {
        return;
    }
    let buf = std::slice::from_raw_parts_mut(samples, frames as usize * channels as usize);
    // `handle` and `process` take turns (both need the add-on): the player decodes about two
    // seconds ahead of what is heard, so a short wait for `handle` is never heard, while a
    // block let through unprocessed would be
    if let Ok(mut a) = ex.addon.lock() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.process(buf, channels, rate)));
    }
}

#[doc(hidden)]
pub unsafe extern "C" fn export_close(state: *mut c_void) {
    if !state.is_null() {
        drop(Box::from_raw(state as *mut Exported));
    }
}

/// Builds what `ump_addon_main` returns for `addon`.
#[doc(hidden)]
pub fn export(addon: Box<dyn Addon>) -> *const UmpAddon {
    let info = CString::new(addon.info().replace('\0', " ")).unwrap_or_default();
    let ex = Box::new(Exported {
        addon: Mutex::new(addon),
        info,
        raw: UmpAddon {
            api_version: API_VERSION,
            state: std::ptr::null_mut(),
            info: std::ptr::null(),
            handle: Some(export_handle),
            free_string: Some(export_free),
            process: Some(export_process),
            close: Some(export_close),
        },
    });
    let ex = Box::into_raw(ex);
    unsafe {
        (*ex).raw.state = ex as *mut c_void;
        (*ex).raw.info = (*ex).info.as_ptr();
        &(*ex).raw
    }
}

/// Exports an add-on: `export_addon!(|host| MyAddon::new(host));` in the crate of a
/// `cdylib` library.  The closure gets the `Host` and returns the add-on.
#[macro_export]
macro_rules! export_addon {
    ($make:expr) => {
        #[no_mangle]
        pub unsafe extern "C" fn ump_addon_main(host: *const $crate::UmpHost) -> *const $crate::UmpAddon {
            let made = ::std::panic::catch_unwind(|| {
                let host = unsafe { $crate::Host::from_raw(host) };
                let make = $make;
                let addon: Box<dyn $crate::Addon> = Box::new(make(host));
                addon
            });
            match made {
                Ok(addon) => $crate::export(addon),
                Err(_) => ::std::ptr::null(),
            }
        }
    };
}
