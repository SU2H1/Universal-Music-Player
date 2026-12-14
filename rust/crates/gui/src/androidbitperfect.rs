//! Bit-perfect playback on Android (APK 1.1; the user's ask of 2026-12-13, "bit-perfect output").
//!
//! Android 14 and later let an app set the mixer of a USB DAC or headset to pass its music
//! through unchanged (`AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT`, set for media playback
//! with `AudioManager.setPreferredMixerAttributes`; packaging/android/java/…/BitPerfect.java).
//! Android then sends the app's own playback of exactly that format, rate and channel count to
//! the device as it is: no mixing, volume or effects, and other sounds are not mixed in.
//!
//! `probe()` asks Android for the device's bit-perfect formats (each one a single rate, so a
//! `Mode` per format and rate), and `open()` sets the format of the song's plan on the device's
//! mixer, then opens an AAudio stream of the same format, rate and channels on that device (the
//! AAudio of Android 8, called directly, because cpal's AAudio host writes only 16-bit integers
//! and floats, while USB DACs take 24 and 32-bit integers).  The stream is a normal one (no
//! low-latency mode, so never MMAP, which bit-perfect mixers refuse), for media and music (AAudio's
//! defaults).  Its callback fills each buffer with `render_ints()` (or `render()` for a float
//! format), as the cpal and WASAPI outputs do.  Dropping the stream closes it and gives the mixer
//! back to Android (`BitPerfect.clear()`).  When the device goes away the error callback asks
//! the engine to open the output again on the device music plays on now (`stream_error()`).
//!
//! The reasons are English, as the core's sentence around them (`bitperfect::failure_reason`),
//! and shown with `tr_text()`.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use realhires::bitperfect::{Format, Mode};
use realhires::n_;

/// AudioFormat.ENCODING_* (Android's constants).
const ENCODING_PCM_16BIT: i32 = 2;
const ENCODING_PCM_FLOAT: i32 = 4;
const ENCODING_PCM_24BIT_PACKED: i32 = 21;
const ENCODING_PCM_32BIT: i32 = 22;

/// AudioDeviceInfo.TYPE_* of the USB outputs (the only ones Android allows it for).
const USB_KINDS: [i32; 3] = [11, 12, 22];

/// The format of Android's encoding (None: one the player does not write).
pub fn format_of(encoding: i32) -> Option<Format> {
    match encoding {
        ENCODING_PCM_16BIT => Some(Format::I16),
        ENCODING_PCM_24BIT_PACKED => Some(Format::I24),
        ENCODING_PCM_32BIT => Some(Format::I32),
        ENCODING_PCM_FLOAT => Some(Format::F32),
        _ => None,
    }
}

/// Android's encoding of the format.
pub fn encoding_of(format: Format) -> i32 {
    match format {
        Format::I16 => ENCODING_PCM_16BIT,
        Format::I24 => ENCODING_PCM_24BIT_PACKED,
        Format::I32 => ENCODING_PCM_32BIT,
        Format::F32 => ENCODING_PCM_FLOAT,
    }
}

/// Why Android did not give bit-perfect playback, from BitPerfect.java's answer word.
fn reason(answer: &str) -> String {
    let (word, detail) = answer.split_once('\t').unwrap_or((answer, ""));
    match word.trim() {
        "android" => n_!("Android 14 or later is needed for it").into(),
        "gone" => n_!("the device is gone").into(),
        "format" => n_!("the device does not offer that format bit-perfect").into(),
        "refused" => n_!("Android refused it").into(),
        _ if !detail.trim().is_empty() => detail.trim().to_string(),
        _ => n_!("Android could not be asked").into(),
    }
}

/// The bit-perfect formats of the device of `kind` (AudioDeviceInfo.TYPE_*) as BitPerfect.modes()
/// lists them: one `Mode` per format and rate, in Android's order.  Err: why there are none.
pub fn parse_modes(text: &str, kind: i32) -> Result<Vec<Mode>, String> {
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("");
    if head.trim() != "ok" {
        return Err(reason(head));
    }
    let mut modes: Vec<Mode> = vec![];
    for line in lines {
        let parts: Vec<&str> = line.split('\t').map(str::trim).collect();
        let [encoding, rate, channels] = parts[..] else { continue };
        let (Ok(encoding), Ok(rate), Ok(channels)) = (encoding.parse::<i32>(), rate.parse::<u32>(), channels.parse::<u32>()) else {
            continue;
        };
        let Some(format) = format_of(encoding) else { continue };
        if rate == 0 || !(1..=8).contains(&channels) {
            continue;
        }
        let mode = Mode::new(format, rate, rate, channels);
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    if modes.is_empty() {
        return Err(if USB_KINDS.contains(&kind) {
            n_!("the USB device offers no bit-perfect format on this phone").into()
        } else {
            n_!("Android offers it only for USB DACs and headsets").into()
        });
    }
    Ok(modes)
}

/// Why setting the device's mixer failed (BitPerfect.prefer()'s answer; "" took it).
pub fn prefer_failure(answer: &str) -> Option<String> {
    if answer.trim().is_empty() {
        None
    } else {
        Some(reason(answer))
    }
}

#[cfg(target_os = "android")]
pub use android::{open, probe, Stream};

#[cfg(target_os = "android")]
mod android {
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::Arc;

    use jni::objects::{JString, JValue};
    use jni::{jni_sig, jni_str};
    use realhires::bitperfect::{self, Format, Mode};
    use realhires::n_;

    use crate::android::with_activity;
    use crate::audio::{render, render_ints, stream_error, RenderState, Shared};

    type AAudioStreamBuilder = c_void;
    type AAudioStream = c_void;
    type DataCallback = unsafe extern "C" fn(*mut AAudioStream, *mut c_void, *mut c_void, i32) -> i32;
    type ErrorCallback = unsafe extern "C" fn(*mut AAudioStream, *mut c_void, i32);

    // AAudio of Android 8 (API 26), the app's minimum: only these, since an API 28 symbol
    // (setUsage, setContentType) would keep the library from loading on Android 8 and 8.1
    #[link(name = "aaudio")]
    extern "C" {
        fn AAudio_createStreamBuilder(builder: *mut *mut AAudioStreamBuilder) -> i32;
        fn AAudio_convertResultToText(result: i32) -> *const c_char;
        fn AAudioStreamBuilder_setDeviceId(builder: *mut AAudioStreamBuilder, id: i32);
        fn AAudioStreamBuilder_setDirection(builder: *mut AAudioStreamBuilder, direction: i32);
        fn AAudioStreamBuilder_setSampleRate(builder: *mut AAudioStreamBuilder, rate: i32);
        fn AAudioStreamBuilder_setChannelCount(builder: *mut AAudioStreamBuilder, channels: i32);
        fn AAudioStreamBuilder_setFormat(builder: *mut AAudioStreamBuilder, format: i32);
        fn AAudioStreamBuilder_setSharingMode(builder: *mut AAudioStreamBuilder, mode: i32);
        fn AAudioStreamBuilder_setPerformanceMode(builder: *mut AAudioStreamBuilder, mode: i32);
        fn AAudioStreamBuilder_setDataCallback(builder: *mut AAudioStreamBuilder, cb: Option<DataCallback>, user: *mut c_void);
        fn AAudioStreamBuilder_setErrorCallback(builder: *mut AAudioStreamBuilder, cb: Option<ErrorCallback>, user: *mut c_void);
        fn AAudioStreamBuilder_openStream(builder: *mut AAudioStreamBuilder, stream: *mut *mut AAudioStream) -> i32;
        fn AAudioStreamBuilder_delete(builder: *mut AAudioStreamBuilder) -> i32;
        fn AAudioStream_requestStart(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_requestStop(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_close(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getSampleRate(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getChannelCount(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getFormat(stream: *mut AAudioStream) -> i32;
    }

    const DIRECTION_OUTPUT: i32 = 0;
    const SHARING_MODE_SHARED: i32 = 1;
    const PERFORMANCE_MODE_NONE: i32 = 10;
    const CALLBACK_CONTINUE: i32 = 0;
    const CALLBACK_STOP: i32 = 1;
    const FORMAT_I16: i32 = 1;
    const FORMAT_FLOAT: i32 = 2;
    const FORMAT_I24_PACKED: i32 = 3;
    const FORMAT_I32: i32 = 4;

    fn aaudio_format(format: Format) -> i32 {
        match format {
            Format::I16 => FORMAT_I16,
            Format::I24 => FORMAT_I24_PACKED,
            Format::I32 => FORMAT_I32,
            Format::F32 => FORMAT_FLOAT,
        }
    }

    fn result_text(result: i32) -> String {
        // Safety: AAudio returns a static string for every result code
        let text = unsafe { AAudio_convertResultToText(result) };
        if text.is_null() {
            format!("AAudio error {result}")
        } else {
            unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
        }
    }

    /// The output chosen in Settings ("": the one music plays on now) as Android lists it.
    fn find(chosen: &str) -> Option<crate::androidaudio::Output> {
        let listed = crate::androidaudio::list();
        if chosen.is_empty() {
            crate::androidaudio::route(&listed).cloned()
        } else {
            listed.outputs.iter().find(|o| o.name == chosen).cloned()
        }
    }

    fn modes_text(id: i32) -> Result<String, String> {
        with_activity(|env, activity| {
            let value = env.call_method(activity, jni_str!("bitPerfectModes"), jni_sig!("(I)Ljava/lang/String;"), &[JValue::Int(id)])?.l()?;
            let text = env.cast_local::<JString>(value)?;
            if text.is_null() {
                return Ok(String::new());
            }
            text.try_to_string(env)
        })
    }

    fn prefer(id: i32, format: Format, rate: u32, channels: u32) -> Result<String, String> {
        with_activity(|env, activity| {
            let args = [
                JValue::Int(id),
                JValue::Int(super::encoding_of(format)),
                JValue::Int(rate as i32),
                JValue::Int(channels as i32),
            ];
            let value = env.call_method(activity, jni_str!("bitPerfectPrefer"), jni_sig!("(IIII)Ljava/lang/String;"), &args)?.l()?;
            let text = env.cast_local::<JString>(value)?;
            if text.is_null() {
                return Ok(String::new());
            }
            text.try_to_string(env)
        })
    }

    fn clear(id: i32) {
        let result = with_activity(|env, activity| {
            env.call_method(activity, jni_str!("bitPerfectClear"), jni_sig!("(I)V"), &[JValue::Int(id)])?;
            Ok(())
        });
        if let Err(e) = result {
            realhires::applog::warning("playback", &format!("Could not give the USB device's mixer back to Android: {e}"));
        }
    }

    /// What the chosen output offers for bit-perfect playback: (its name, the formats).  Err: (its
    /// name, the reason in `bitperfect::failure_reason`'s words).
    pub fn probe(chosen: &str) -> Result<(String, Vec<Mode>), (String, String)> {
        let Some(out) = find(chosen) else {
            return Err((chosen.to_string(), bitperfect::failure_reason(n_!("no output device was found"))));
        };
        let text = modes_text(out.id).map_err(|e| (out.name.clone(), bitperfect::failure_reason(&e)))?;
        let modes = super::parse_modes(&text, out.kind).map_err(|e| (out.name.clone(), bitperfect::failure_reason(&e)))?;
        Ok((out.name, modes))
    }

    /// What the stream's callbacks work with (owned by the stream, freed after it is closed).
    struct Callback {
        shared: Arc<Shared>,
        st: RenderState,
        format: Format,
        channels: usize,
        ints: Vec<i32>,
        floats: Vec<f32>,
    }

    /// A bit-perfect stream on a USB device; dropping it closes it and gives the mixer back.
    pub struct Stream {
        stream: *mut AAudioStream,
        callback: *mut Callback,
        id: i32,
    }

    // Safety: AAudio's stream handle may be used from any thread; the callback state is only
    // touched by AAudio's callback thread until the stream is closed
    unsafe impl Send for Stream {}

    impl Drop for Stream {
        fn drop(&mut self) {
            // Safety: the stream is open (made by `open()`), closed once here; AAudio calls no
            // callback after AAudioStream_close returns, so the state can be freed then
            unsafe {
                AAudioStream_requestStop(self.stream);
                AAudioStream_close(self.stream);
                drop(Box::from_raw(self.callback));
            }
            clear(self.id);
        }
    }

    unsafe extern "C" fn on_data(_stream: *mut AAudioStream, user: *mut c_void, data: *mut c_void, frames: i32) -> i32 {
        let cb = &mut *(user as *mut Callback);
        let n = frames.max(0) as usize * cb.channels;
        let filled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match cb.format {
            Format::F32 => {
                cb.floats.resize(n, 0.0);
                render(&cb.shared, &mut cb.st, &mut cb.floats, cb.channels);
                std::slice::from_raw_parts_mut(data as *mut f32, n).copy_from_slice(&cb.floats);
            }
            format => {
                cb.ints.resize(n, 0);
                render_ints(&cb.shared, &mut cb.st, &mut cb.ints, cb.channels, format);
                match format {
                    Format::I16 => {
                        for (o, x) in std::slice::from_raw_parts_mut(data as *mut i16, n).iter_mut().zip(&cb.ints) {
                            *o = *x as i16;
                        }
                    }
                    // packed: three little-endian bytes per sample, as the 24-bit integers are
                    Format::I24 => {
                        for (o, x) in std::slice::from_raw_parts_mut(data as *mut u8, n * 3).chunks_exact_mut(3).zip(&cb.ints) {
                            o.copy_from_slice(&x.to_le_bytes()[..3]);
                        }
                    }
                    _ => std::slice::from_raw_parts_mut(data as *mut i32, n).copy_from_slice(&cb.ints),
                }
            }
        }));
        if filled.is_ok() {
            CALLBACK_CONTINUE
        } else {
            CALLBACK_STOP
        }
    }

    unsafe extern "C" fn on_error(_stream: *mut AAudioStream, user: *mut c_void, error: i32) {
        let cb = &*(user as *const Callback);
        realhires::applog::warning("playback", &format!("The bit-perfect USB stream stopped: {}.", result_text(error)));
        // the device went away (or Android took the stream back): the engine opens the output again
        let e: cpal::Error = cpal::ErrorKind::DeviceNotAvailable.into();
        stream_error(&cb.shared, &e);
    }

    /// Set the mixer of the output called `name` (`probe()`'s name of it) to pass `format` at
    /// `rate` through, and start a stream of it on the device.  Err: the reason in
    /// `bitperfect::failure_reason`'s words.
    pub fn open(name: &str, rate: u32, format: Format, channels: u32, shared: Arc<Shared>) -> Result<Stream, String> {
        let fail = |detail: &str| bitperfect::failure_reason(detail);
        let Some(id) = find(name).map(|o| o.id) else {
            return Err(fail(n_!("the device is gone")));
        };
        let answer = prefer(id, format, rate, channels).map_err(|e| fail(&e))?;
        if let Some(why) = super::prefer_failure(&answer) {
            return Err(fail(&why));
        }
        let callback = Box::into_raw(Box::new(Callback {
            st: RenderState::new(&shared, rate),
            shared,
            format,
            channels: channels.max(1) as usize,
            ints: Vec::with_capacity(8192),
            floats: Vec::with_capacity(8192),
        }));
        // Safety: the builder is made, used and deleted here; the callback state outlives the
        // stream (freed by `Stream::drop` after the stream is closed, or below if it never opened)
        unsafe {
            let undo = |detail: String| {
                drop(Box::from_raw(callback));
                clear(id);
                fail(&detail)
            };
            let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
            let r = AAudio_createStreamBuilder(&mut builder);
            if r != 0 || builder.is_null() {
                return Err(undo(result_text(r)));
            }
            AAudioStreamBuilder_setDeviceId(builder, id);
            AAudioStreamBuilder_setDirection(builder, DIRECTION_OUTPUT);
            AAudioStreamBuilder_setSampleRate(builder, rate as i32);
            AAudioStreamBuilder_setChannelCount(builder, channels as i32);
            AAudioStreamBuilder_setFormat(builder, aaudio_format(format));
            AAudioStreamBuilder_setSharingMode(builder, SHARING_MODE_SHARED);
            AAudioStreamBuilder_setPerformanceMode(builder, PERFORMANCE_MODE_NONE);
            AAudioStreamBuilder_setDataCallback(builder, Some(on_data), callback as *mut c_void);
            AAudioStreamBuilder_setErrorCallback(builder, Some(on_error), callback as *mut c_void);
            let mut stream: *mut AAudioStream = std::ptr::null_mut();
            let r = AAudioStreamBuilder_openStream(builder, &mut stream);
            AAudioStreamBuilder_delete(builder);
            if r != 0 || stream.is_null() {
                return Err(undo(result_text(r)));
            }
            // Android gives the stream another rate or format when it cannot have this one: then
            // it would be mixed, so it is not used
            if AAudioStream_getSampleRate(stream) != rate as i32
                || AAudioStream_getFormat(stream) != aaudio_format(format)
                || AAudioStream_getChannelCount(stream) != channels as i32
            {
                AAudioStream_close(stream);
                return Err(undo(n_!("Android opened it at another rate or format").into()));
            }
            let r = AAudioStream_requestStart(stream);
            if r != 0 {
                AAudioStream_close(stream);
                return Err(undo(result_text(r)));
            }
            Ok(Stream { stream, callback, id })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What BitPerfect.modes() writes for a USB DAC: a 16-bit, a packed 24-bit and a 32-bit
    /// format at two rates, a DSD-over-PCM encoding the player does not write, and lines that
    /// make no sense.
    #[test]
    fn a_usb_dac_offers_its_bit_perfect_formats_rate_by_rate() {
        let text = "ok\n2\t44100\t2\n21\t44100\t2\n21\t96000\t2\n22\t192000\t2\n21\t96000\t2\n13\t176400\t2\n21\t0\t2\noops\n";
        let modes = parse_modes(text, 11).unwrap();
        assert_eq!(
            modes,
            vec![
                Mode::new(Format::I16, 44100, 44100, 2),
                Mode::new(Format::I24, 44100, 44100, 2),
                Mode::new(Format::I24, 96000, 96000, 2),
                Mode::new(Format::I32, 192000, 192000, 2),
            ]
        );
        assert_eq!(realhires::bitperfect::rates_offered(&modes), vec![44100, 96000, 192000]);
        for f in [Format::I16, Format::I24, Format::I32, Format::F32] {
            assert_eq!(format_of(encoding_of(f)), Some(f));
        }
    }

    #[test]
    fn the_reason_says_why_android_gives_no_bit_perfect_playback() {
        assert_eq!(parse_modes("android", 11).unwrap_err(), "Android 14 or later is needed for it");
        assert_eq!(parse_modes("gone", 11).unwrap_err(), "the device is gone");
        assert_eq!(parse_modes("ok", 11).unwrap_err(), "the USB device offers no bit-perfect format on this phone");
        assert_eq!(parse_modes("ok\n", 8).unwrap_err(), "Android offers it only for USB DACs and headsets");
        assert_eq!(parse_modes("error\tjava.lang.SecurityException: no", 11).unwrap_err(), "java.lang.SecurityException: no");
        assert_eq!(prefer_failure(""), None);
        assert_eq!(prefer_failure("refused").as_deref(), Some("Android refused it"));
        assert_eq!(prefer_failure("format").as_deref(), Some("the device does not offer that format bit-perfect"));
    }
}
