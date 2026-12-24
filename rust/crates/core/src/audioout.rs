//! Resampling quality, a fixed output rate and the output format (2.5): the
//! decisions and the texts, shared by both players.  The port of
//! `realhires/audioout.py` (`tests/python_audioout.json`).
//!
//! * `resampler_quality`: soxr with a precision of 20, 28 or 33 bits, or FFmpeg's
//!   own resampler with a 32-, 64- or 128-tap filter (`resample_filter()`).
//! * `resample_to`: "Only when the device needs it", or a rate every song is
//!   converted to when the device takes it (`fixed_rate()`, `fixed_usable()`).
//! * `output_format`: the sample format the device is opened with where it offers
//!   it, else the nearest one it has (`pick_format()`, `format_note()`).
//! * `exact_fit()`: whether a song's own integers fit an integer format unchanged.
//! * The Playback info window's texts: `resampling_text()`, `status()` (the
//!   Bit-perfect line with everything that changes the samples), and which
//!   controls cannot apply and why.

use crate::bitperfect::{self, fmt_khz, Access, Format, Plan, Song};

/// The choices of `resampler_quality`.
pub const QUALITIES: [&str; 3] = ["Standard", "High", "Very high"];
pub const DEFAULT_QUALITY: &str = "High";
pub const RESAMPLE_AUTO: &str = "Only when the device needs it";
pub const RESAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// The choices of `resample_to`.
pub const RESAMPLE_CHOICES: [&str; 7] = [RESAMPLE_AUTO, "44.1 kHz", "48 kHz", "88.2 kHz", "96 kHz", "176.4 kHz", "192 kHz"];
pub const FLOAT32: &str = "32-bit float";
/// The choices of `output_format`.
pub const OUTPUT_FORMATS: [&str; 4] = [FLOAT32, "16-bit", "24-bit", "32-bit"];

pub const VOLUME_OFF: &str = "Not used with bit-perfect playback: set the volume on your amplifier or DAC.";
pub const FORMAT_OFF: &str = "Bit-perfect playback chooses the format: the song's own where the device has it.";
pub const DITHER_OFF: &str = "Only used when the output format is 16-, 24- or 32-bit.";

pub fn clean_quality(quality: &str) -> &'static str {
    QUALITIES.iter().copied().find(|q| *q == quality).unwrap_or(DEFAULT_QUALITY)
}

fn quality_index(quality: &str) -> usize {
    QUALITIES.iter().position(|q| *q == clean_quality(quality)).unwrap_or(1)
}

// --------------------------------------------------------------- resampling ---

/// The FFmpeg filter that converts a song to `out_rate`.
pub fn resample_filter(out_rate: u32, quality: &str, soxr: bool) -> String {
    let i = quality_index(quality);
    if soxr {
        format!("aresample={out_rate}:resampler=soxr:precision={}", [20, 28, 33][i])
    } else {
        format!("aresample={out_rate}:filter_size={}", [32, 64, 128][i])
    }
}

/// The rate of a `resample_to` value in Hz; 0 for "Only when the device needs it".
pub fn fixed_rate(setting: &str) -> u32 {
    RESAMPLE_CHOICES[1..].iter().position(|c| *c == setting).map(|i| RESAMPLE_RATES[i]).unwrap_or(0)
}

/// Whether a device that runs at `device_rates` (empty, or a 0 in it: any rate)
/// takes the fixed rate.
pub fn fixed_usable(fixed: u32, device_rates: &[u32]) -> bool {
    fixed > 0 && (device_rates.is_empty() || device_rates.contains(&0) || device_rates.contains(&fixed))
}

/// 2.50.2: why a song is converted for a device that stays at one rate (`steady_rate()`).
pub const STEADY: &str = "A TV or monitor stays at one sample rate, because changing it between songs can leave it without sound.";

/// 2.50.2: the rate a TV or monitor stays at when it runs at `now`: that one, or 48 kHz when it
/// is below CD quality.
pub fn steady_rate(now: u32) -> u32 {
    if now < 44_100 {
        48_000
    } else {
        now
    }
}

/// The rate of the normal path for a device that runs at the rates `has` says yes to: the one
/// chosen in `resample_to` (`fixed`, 0: none), else the one the device stays at (`steady`, 0: it
/// follows the songs), else the song's own.  None: the device has none of them.
pub fn normal_rate(has: impl Fn(u32) -> bool, fixed: u32, steady: u32, song_rate: u32) -> Option<u32> {
    [fixed, steady, song_rate].into_iter().find(|r| *r > 0 && has(*r))
}

/// `resampling_text()` of a song converted for a device that stays at one rate.
pub fn steady_text(text: &str) -> String {
    format!("{}. {STEADY}", text.trim_end_matches('.'))
}

pub fn resampler_label(soxr: bool) -> &'static str {
    if soxr {
        "soxr"
    } else {
        "FFmpeg's resampler"
    }
}

/// The Playback info's Resampling row.  `fixed`: the rate chosen in `resample_to` (0: none).
pub fn resampling_text(song_rate: u32, out_rate: u32, soxr: bool, quality: &str, fixed: u32) -> String {
    if song_rate == 0 || out_rate == 0 {
        return "—".into();
    }
    let refused = if fixed != 0 && fixed != out_rate {
        format!(" The device cannot run at {}, so the rate chosen in Settings is not used.", fmt_khz(fixed))
    } else {
        String::new()
    };
    let tail = |text: String| if refused.is_empty() { text } else { format!("{text}.{refused}") };
    if song_rate == out_rate {
        if fixed == out_rate {
            return format!("None: the song already has the rate chosen in Settings, {}", fmt_khz(out_rate));
        }
        return tail("None: the device runs at the song's rate".into());
    }
    let text = format!(
        "From {} to {} ({}, {} quality)",
        fmt_khz(song_rate),
        fmt_khz(out_rate),
        resampler_label(soxr),
        clean_quality(quality)
    );
    if fixed == out_rate {
        return format!("{text}. This rate is chosen in Settings.");
    }
    tail(text)
}

// ------------------------------------------------------------ output format ---

/// The sample format of an `output_format` value.
pub fn wanted_format(setting: &str) -> Format {
    match setting {
        "16-bit" => Format::I16,
        "24-bit" => Format::I24,
        "32-bit" => Format::I32,
        _ => Format::F32,
    }
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::F32 => "32-bit float",
        Format::I16 => "16-bit",
        Format::I24 => "24-bit",
        Format::I32 => "32-bit",
    }
}

/// When the device lacks the format asked for: the next larger integers, then float, then smaller ones.
fn nearest(wanted: Format) -> [Format; 4] {
    use Format::*;
    match wanted {
        I16 => [I16, I24, I32, F32],
        I24 => [I24, I32, F32, I16],
        I32 => [I32, F32, I24, I16],
        F32 => [F32, I32, I24, I16],
    }
}

/// The format the device is opened with: the one asked for when the device offers
/// it (or says nothing: empty), else the nearest it offers.
pub fn pick_format(wanted: Format, offered: &[Format]) -> Format {
    let order = nearest(wanted);
    if offered.is_empty() {
        return order[0];
    }
    order.iter().copied().find(|f| offered.contains(f)).unwrap_or(order[0])
}

/// Why the device does not get the format asked for ("" when it does).
pub fn format_note(wanted: Format, got: Format) -> String {
    if wanted == got {
        return String::new();
    }
    format!("The device has no {} format, so {} is used.", format_name(wanted), format_name(got))
}

/// Whether the song's samples are integers that the format holds unchanged.
pub fn exact_fit(song: &Song, format: Format) -> bool {
    let bits = if song.bits > 0 && !song.is_float && !song.is_lossy { song.bits } else { 0 };
    format != Format::F32 && bits > 0 && bits <= format.container_bits().min(24) && song.channels <= 2
}

// --------------------------------------------------- the Playback info window ---

/// The Bit-perfect line: `bitperfect::status_eq()`, and with `more` (other things
/// that change the samples: ReplayGain, a fixed rate, later the DSP chain) "No: "
/// with every reason, and what the device still does when the plan has no reason.
pub fn status(
    song: Option<&Song>,
    plan: Option<&Plan>,
    access: Access,
    device: &str,
    enabled: bool,
    eq_on: bool,
    more: &[String],
) -> String {
    let more: Vec<&String> = more.iter().filter(|m| !m.is_empty()).collect();
    let (Some(s), Some(p), true, false) = (song, plan, enabled, more.is_empty()) else {
        return bitperfect::status_eq(song, plan, access, device, enabled, eq_on);
    };
    let mut reasons: Vec<String> = p.reasons.clone();
    if eq_on {
        reasons.push(bitperfect::EQ_ON.into());
    }
    reasons.extend(more.into_iter().cloned());
    if p.reasons.is_empty() {
        reasons.push(bitperfect::still_runs(p.rate, access, device));
    }
    if s.is_lossy {
        reasons.push(bitperfect::LOSSY_NOTE.into());
    }
    format!("No: {}", reasons.join(" "))
}

/// The Bit-perfect line's reason when the rate chosen in Settings resamples the song ("" otherwise).
pub fn fixed_reason(song_rate: u32, out_rate: u32, fixed: u32) -> String {
    if fixed != 0 && fixed == out_rate && song_rate != 0 && song_rate != out_rate {
        format!("The song is resampled to {} as set in Settings, so the samples are changed.", fmt_khz(fixed))
    } else {
        String::new()
    }
}

/// (whether the volume can be set, why not).
pub fn volume_control(bit_perfect: bool) -> (bool, &'static str) {
    if bit_perfect {
        (false, VOLUME_OFF)
    } else {
        (true, "")
    }
}

pub fn format_control(bit_perfect: bool) -> (bool, &'static str) {
    if bit_perfect {
        (false, FORMAT_OFF)
    } else {
        (true, "")
    }
}

/// Dither applies when the app itself may convert to integers: a device opened with
/// integers, or bit-perfect playback (whose device often takes integers).  `in_use` is
/// the format the device runs with now: a device without a float format gets integers
/// even when `output_format` asks for float.  While no device is open (None), the
/// format `output_format` asks for counts.
pub fn dither_control(output_format: &str, bit_perfect: bool, in_use: Option<Format>) -> (bool, &'static str) {
    let format = in_use.unwrap_or_else(|| wanted_format(output_format));
    if bit_perfect || format != Format::F32 {
        (true, "")
    } else {
        (false, DITHER_OFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.50.2: a TV stays at the rate it runs at, unless Settings chooses another that it has; one
    /// left at a rate below CD quality goes to 48 kHz; other devices follow the songs.
    #[test]
    fn the_rate_of_the_normal_path() {
        let tv = |r: u32| [32_000, 44_100, 48_000].contains(&r);
        for (now, fixed, song, rate) in [
            (48_000, 0, 44_100, Some(48_000)),
            (44_100, 0, 48_000, Some(44_100)),
            (32_000, 0, 44_100, Some(48_000)),
            (0, 0, 44_100, Some(48_000)),
            (48_000, 44_100, 96_000, Some(44_100)),
            (48_000, 192_000, 44_100, Some(48_000)),
        ] {
            assert_eq!(normal_rate(tv, fixed, steady_rate(now), song), rate, "{now} {fixed} {song}");
        }
        assert_eq!(normal_rate(tv, 0, 0, 44_100), Some(44_100), "not a TV: the song's own rate");
        assert_eq!(normal_rate(tv, 0, 0, 96_000), None);
        assert_eq!(steady_text("From 44.1 kHz to 48 kHz (soxr, High quality)"), format!("From 44.1 kHz to 48 kHz (soxr, High quality). {STEADY}"));
        assert_eq!(steady_text("One. Two."), format!("One. Two. {STEADY}"));
    }
}
