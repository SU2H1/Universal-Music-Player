//! Converting songs (2.19, issue #13 item 4 "Every encoder": FFmpeg's own encoders and any
//! command-line encoder through a command template, as foobar2000's converter has them).
//!
//! An `Encoder` is either one of FFmpeg's (`builtin()`: FLAC, ALAC, WAV, AIFF, WavPack, MP3,
//! AAC, Opus and Ogg Vorbis, offered when this FFmpeg has the encoder) or a command-line
//! encoder the user adds (`Command`: the program, its parameters with `%s` for the source and
//! `%d` for the destination, the file extension and the bit depth it is given).  FFmpeg decodes
//! the song to WAV for a command-line encoder: into its standard input when the parameters
//! have no `%s` (as foobar2000 does with "-"), else into a temporary WAV file.  A lossless
//! encoder keeps the song's bit depth (16, 24, or 24 for floats where the format has no
//! floats; WAV, AIFF and WavPack keep floats) and its sample rate.  FFmpeg's encoders copy the
//! tags themselves; whatever the new file still lacks (all of them after a command-line
//! encoder) and the song's own embedded picture are written afterwards with the tag writers of
//! 2.0.  Each file is written under a temporary name in the destination folder and renamed
//! when it is complete; a name that is taken gets " (2)".  The song itself is never changed.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

use crate::json::{Obj, Value};
use crate::paths::{extension, file_name};
use crate::probe::{self, AudioInfo};
use crate::tagedit::{self, Changes};

/// `%s` in a command template: the source WAV file (without it, the WAV goes to standard input).
pub const SOURCE: &str = "%s";
/// `%d`: the file the encoder writes.
pub const DEST: &str = "%d";
/// The bit depths a command-line encoder can be given (32 = 32-bit float).
pub const COMMAND_BITS: [u32; 3] = [16, 24, 32];
pub const MAX_NAME: usize = 80;
pub const MAX_ENCODERS: usize = 50;

pub const NO_DEST: &str = "The parameters must say where the encoder writes: put %d where the file name goes.";
pub const NO_PROGRAM: &str = "Choose the encoder's program file.";
pub const BAD_EXTENSION: &str = "The extension must be letters or digits, such as mp3 or m4a.";
pub const NO_NAME: &str = "Give the encoder a name.";
pub const NO_OUTPUT: &str = "The encoder finished without writing a file.";
pub const NOT_FOUND: &str = "The encoder's program could not be found.";
pub const STOPPED: &str = "Stopped before it was converted.";
pub const TAKEN: &str = "Another file took this name in the meantime, so the new file was not put there.";
pub const TAGS_LOST: &str = "Converted, but its tags could not all be copied into the new file.";
/// The core's sentences the app shows (translated through `tr_text()`).
pub const SENTENCES: [&str; 9] = [NO_DEST, NO_PROGRAM, BAD_EXTENSION, NO_NAME, NO_OUTPUT, NOT_FOUND, STOPPED, TAKEN, TAGS_LOST];

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// FFmpeg's encoder `codec` with these arguments; `lossless` keeps the bit depth
    Ffmpeg { codec: String, args: Vec<String>, lossless: bool },
    /// a command-line encoder: its program, its parameters (`%s`, `%d`) and the bits it gets
    Command { program: String, params: String, bits: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Encoder {
    /// shown in the Format list; a command-line encoder's name is its own
    pub name: String,
    /// ".flac"
    pub ext: String,
    pub how: How,
}

impl Encoder {
    pub fn is_command(&self) -> bool {
        matches!(self.how, How::Command { .. })
    }

    pub fn to_json(&self) -> Value {
        match &self.how {
            How::Command { program, params, bits } => Obj::new()
                .put("name", self.name.as_str())
                .put("ext", self.ext.trim_start_matches('.'))
                .put("program", program.as_str())
                .put("params", params.as_str())
                .put("bits", *bits as i64)
                .build(),
            How::Ffmpeg { .. } => Value::Null,
        }
    }

    /// A command-line encoder from player.json; None when it is not one.
    pub fn from_json(v: &Value) -> Option<Encoder> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let bits = v.get("bits").and_then(Value::as_i64).map(|b| b as u32).filter(|b| COMMAND_BITS.contains(b)).unwrap_or(16);
        let e = command_encoder(&s("name")?, &s("program")?, &s("params")?, &s("ext")?, bits).ok()?;
        Some(e)
    }
}

fn ff(name: &str, ext: &str, codec: &str, args: &[&str], lossless: bool) -> Encoder {
    Encoder {
        name: name.into(),
        ext: ext.into(),
        how: How::Ffmpeg { codec: codec.into(), args: args.iter().map(|s| s.to_string()).collect(), lossless },
    }
}

/// FFmpeg's encoders the Format list offers (each only when this FFmpeg has its encoder).
pub fn builtin_all() -> Vec<Encoder> {
    vec![
        ff("FLAC", ".flac", "flac", &["-compression_level", "8"], true),
        ff("ALAC (M4A)", ".m4a", "alac", &[], true),
        ff("WAV", ".wav", "pcm", &[], true),
        ff("AIFF", ".aiff", "pcm_be", &["-write_id3v2", "1"], true),
        ff("WavPack", ".wv", "wavpack", &[], true),
        ff("MP3 (LAME V0)", ".mp3", "libmp3lame", &["-q:a", "0"], false),
        ff("MP3 (LAME 320 kbps)", ".mp3", "libmp3lame", &["-b:a", "320k"], false),
        ff("AAC 256 kbps (M4A)", ".m4a", "aac", &["-b:a", "256k"], false),
        ff("Opus 160 kbps", ".opus", "libopus", &["-b:a", "160k"], false),
        ff("Ogg Vorbis (quality 6)", ".ogg", "libvorbis", &["-q:a", "6"], false),
    ]
}

/// What `ffmpeg -encoders` lists (its names).
pub fn encoders_of(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut table = false;
    for line in text.lines() {
        if line.trim_start().starts_with("------") {
            table = true;
            continue;
        }
        if !table {
            continue;
        }
        let mut words = line.split_whitespace();
        if let (Some(flags), Some(name)) = (words.next(), words.next()) {
            if flags.starts_with('A') {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The audio encoders of the FFmpeg in use (asked once).
pub fn ffmpeg_encoders() -> &'static Vec<String> {
    static ENCODERS: OnceLock<Vec<String>> = OnceLock::new();
    ENCODERS.get_or_init(|| {
        let out = probe::command(probe::tool("ffmpeg"))
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        out.map(|o| encoders_of(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
    })
}

/// The FFmpeg encoder a built-in really uses: AAC through Apple's AudioToolbox where
/// FFmpeg has it (macOS), which sounds better than FFmpeg's own.
fn codec_for(codec: &str, have: &[String]) -> Option<String> {
    let has = |c: &str| have.iter().any(|h| h == c);
    match codec {
        "pcm" | "pcm_be" => Some(codec.into()),
        "aac" if has("aac_at") => Some("aac_at".into()),
        c if has(c) => Some(c.into()),
        _ => None,
    }
}

/// The built-ins this FFmpeg can make (`have`: `ffmpeg_encoders()`).
pub fn builtin(have: &[String]) -> Vec<Encoder> {
    builtin_all()
        .into_iter()
        .filter_map(|mut e| {
            if let How::Ffmpeg { codec, .. } = &mut e.how {
                *codec = codec_for(codec, have)?;
            }
            Some(e)
        })
        .collect()
}

/// ".mp3" from "mp3", ".MP3" or " .mp3 "; None when it is not letters and digits.
pub fn clean_ext(ext: &str) -> Option<String> {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    (!e.is_empty() && e.len() <= 10 && e.chars().all(|c| c.is_ascii_alphanumeric())).then(|| format!(".{e}"))
}

/// A command-line encoder, checked (the message is a full sentence).
pub fn command_encoder(name: &str, program: &str, params: &str, ext: &str, bits: u32) -> Result<Encoder, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(NO_NAME.into());
    }
    let program = program.trim();
    if program.is_empty() {
        return Err(NO_PROGRAM.into());
    }
    if !params.contains(DEST) {
        return Err(NO_DEST.into());
    }
    let ext = clean_ext(ext).ok_or_else(|| BAD_EXTENSION.to_string())?;
    let bits = if COMMAND_BITS.contains(&bits) { bits } else { 16 };
    Ok(Encoder {
        name: name.chars().take(MAX_NAME).collect(),
        ext,
        how: How::Command { program: program.into(), params: params.trim().into(), bits },
    })
}

/// Ready-made parameters for well-known command-line encoders (name, parameters, extension,
/// bits); the user chooses the program file.
pub const PRESETS: [(&str, &str, &str, u32); 6] = [
    ("LAME MP3 (V0)", "-S --noreplaygain -V 0 - %d", "mp3", 24),
    ("qaac AAC (TVBR 91)", "--ignorelength -s --no-optimize --tvbr 91 --quality 2 - -o %d", "m4a", 24),
    ("qaac ALAC", "--ignorelength -s --no-optimize -A - -o %d", "m4a", 24),
    ("opusenc (160 kbps)", "--ignorelength --bitrate 160 - %d", "opus", 24),
    ("flac (level 8)", "-s -8 --ignore-chunk-size -o %d -", "flac", 24),
    ("oggenc (quality 6)", "-Q -q 6 --ignorelength -o %d -", "ogg", 24),
];

/// The parameters as arguments: split at spaces, "quoted parts" kept whole; `%s` and `%d`
/// replaced (also inside a word).
pub fn command_args(params: &str, source: &str, dest: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in params.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|a| a.replace(SOURCE, source).replace(DEST, dest)).collect()
}

// ------------------------------------------------------------------ a song ---

/// The bit depth a lossless copy keeps: 16, 24 or 32 (floats: 32 where the format has
/// floats, else 24).
pub fn kept_bits(info: &AudioInfo, float_ok: bool) -> u32 {
    if info.is_float {
        return if float_ok { 32 } else { 24 };
    }
    match info.claimed_bits.unwrap_or(16) {
        0..=16 => 16,
        17..=24 => 24,
        _ => 32,
    }
}

fn pcm_codec(bits: u32, float: bool, big_endian: bool) -> String {
    let e = if big_endian { "be" } else { "le" };
    if float {
        format!("pcm_f32{e}")
    } else {
        format!("pcm_s{bits}{e}")
    }
}

/// The sample rate an encoder must be given instead of the song's, if any: Apple's AAC
/// encoder (`aac_at`, macOS) takes at most 48 kHz and writes nothing from a 96 kHz song, so
/// a faster song goes to 44.1 kHz (from the 44.1 kHz family) or 48 kHz.  The other encoders
/// say what they take, and FFmpeg converts on its own.
pub fn rate_for(codec: &str, rate: u32) -> Option<u32> {
    (codec == "aac_at" && rate > 48000).then_some(if rate % 11025 == 0 { 44100 } else { 48000 })
}

/// The FFmpeg arguments (after the program) that make `dst` from `src` with a built-in.
pub fn ffmpeg_args(e: &Encoder, info: &AudioInfo, src: &str, dst: &str) -> Vec<String> {
    let How::Ffmpeg { codec, args, lossless } = &e.how else { return vec![] };
    let mut a: Vec<String> = ["-v", "error", "-nostdin", "-y", "-i", src, "-map", "0:a:0", "-map_metadata", "0", "-vn"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let float_ok = matches!(codec.as_str(), "pcm" | "pcm_be" | "wavpack");
    let bits = kept_bits(info, float_ok);
    let float = info.is_float && float_ok;
    let codec = match codec.as_str() {
        "pcm" => pcm_codec(bits, float, false),
        "pcm_be" => pcm_codec(bits, float, true),
        c => c.to_string(),
    };
    a.extend(["-c:a".to_string(), codec.clone()]);
    if let Some(rate) = rate_for(&codec, info.sample_rate) {
        a.extend(["-ar".to_string(), rate.to_string()]);
    }
    if *lossless && matches!(codec.as_str(), "flac" | "alac" | "wavpack") {
        // FFmpeg's ALAC and WavPack encoders take planar samples, its FLAC encoder interleaved ones
        let planar = if codec == "flac" { "" } else { "p" };
        if float {
            a.extend(["-sample_fmt".to_string(), "fltp".to_string()]);
        } else if bits <= 16 {
            a.extend(["-sample_fmt".to_string(), format!("s16{planar}")]);
        } else {
            a.extend(["-sample_fmt".to_string(), format!("s32{planar}"), "-bits_per_raw_sample".to_string(), bits.min(24).to_string()]);
        }
    }
    a.extend(args.iter().cloned());
    a.push(dst.into());
    a
}

/// FFmpeg's arguments that decode `src` to WAV at `bits` (32: float) into `dst` ("-": its output).
pub fn wav_args(src: &str, bits: u32, dst: &str) -> Vec<String> {
    let codec = if bits >= 32 { "pcm_f32le".to_string() } else { format!("pcm_s{bits}le") };
    ["-v", "error", "-nostdin", "-y", "-i", src, "-map", "0:a:0", "-vn", "-map_metadata", "-1", "-c:a", &codec, "-f", "wav", dst]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// The song's tags that the tag writers carry over (title, artist, album, …).
pub fn tag_changes(info: &AudioInfo) -> Changes {
    tagedit::FIELDS
        .iter()
        .filter_map(|f| {
            let v = probe::tag(&info.tags, f).map(tagedit::clean_value).filter(|v| !v.is_empty())?;
            Some((f.to_string(), v.chars().take(tagedit::MAX_VALUE).collect()))
        })
        .collect()
}

/// `folder/stem.ext`, or "stem (2).ext" … when that is taken (or being written by another song
/// of the same run, `taken`).
pub fn out_path(folder: &str, src: &str, ext: &str, taken: &mut Vec<PathBuf>) -> PathBuf {
    let stem = crate::paths::stem(src);
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") };
        let p = Path::new(folder).join(name);
        if !p.exists() && !taken.contains(&p) {
            taken.push(p.clone());
            return p;
        }
        n += 1;
    }
}

fn last_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim().lines().filter(|l| !l.trim().is_empty()).last().map(|l| l.trim().to_string()).unwrap_or_default()
}

fn failed(what: &str, status: std::process::ExitStatus, err: &[u8]) -> String {
    let last = last_line(err);
    let code = status.code().map(|c| format!("exit code {c}")).unwrap_or_else(|| "it was stopped".into());
    format!("{what} failed: {}.", if last.is_empty() { code } else { last.trim_end_matches('.').to_string() })
}

/// Encode `src` into `tmp` with a command-line encoder.
fn run_command(program: &str, params: &str, bits: u32, src: &str, tmp: &str, folder: &str) -> Result<(), String> {
    let program_path = program.to_string();
    if params.contains(SOURCE) {
        // the song as a WAV file first
        static N: AtomicUsize = AtomicUsize::new(0);
        let wav = Path::new(folder)
            .join(format!(".realhires-wav-{}-{}.wav", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
            .to_string_lossy()
            .into_owned();
        let res = (|| {
            let out = probe::command(probe::tool("ffmpeg"))
                .args(wav_args(src, bits, &wav))
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("FFmpeg could not be started: {e}."))?;
            if !out.status.success() {
                return Err(failed("Decoding", out.status, &out.stderr));
            }
            let out = probe::command(&program_path)
                .args(command_args(params, &wav, tmp))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .output()
                .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { NOT_FOUND.to_string() } else { format!("The encoder could not be started: {e}.") })?;
            if !out.status.success() {
                return Err(failed("The encoder", out.status, &out.stderr));
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(&wav);
        return res;
    }
    // FFmpeg's WAV into the encoder's standard input
    let mut dec = probe::command(probe::tool("ffmpeg"))
        .args(wav_args(src, bits, "-"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg could not be started: {e}."))?;
    let pipe = dec.stdout.take().ok_or_else(|| "FFmpeg gave no output.".to_string())?;
    let enc = probe::command(&program_path)
        .args(command_args(params, "-", tmp))
        .stdin(Stdio::from(pipe))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let enc = match enc {
        Ok(c) => c,
        Err(e) => {
            let _ = dec.kill();
            let _ = dec.wait();
            return Err(if e.kind() == std::io::ErrorKind::NotFound { NOT_FOUND.to_string() } else { format!("The encoder could not be started: {e}.") });
        }
    };
    let enc_out = enc.wait_with_output().map_err(|e| e.to_string())?;
    let dec_out = dec.wait_with_output().map_err(|e| e.to_string())?;
    if !enc_out.status.success() {
        return Err(failed("The encoder", enc_out.status, &enc_out.stderr));
    }
    if !dec_out.status.success() {
        return Err(failed("Decoding", dec_out.status, &dec_out.stderr));
    }
    Ok(())
}

/// The song's tags that `path` does not hold (yet).
fn missing_tags(info: &AudioInfo, path: &str) -> Changes {
    let got = probe::probe(path).map(|i| i.tags).unwrap_or_default();
    tag_changes(info)
        .into_iter()
        .filter(|(f, v)| !probe::tag(&got, f).is_some_and(|g| tagedit::same_value(f, v, g)))
        .collect()
}

/// Convert one song into `dst` (which must not exist); Ok holds a note ("" or `TAGS_LOST`).
/// Never changes the song.
pub fn convert_one(e: &Encoder, src: &str, dst: &Path) -> Result<String, String> {
    let info = probe::probe(src).map_err(|err| err.to_string())?;
    let folder = dst.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    static N: AtomicUsize = AtomicUsize::new(0);
    let tmp = Path::new(&folder)
        .join(format!(".realhires-conv-{}-{}{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed), e.ext))
        .to_string_lossy()
        .into_owned();
    let res = (|| -> Result<String, String> {
        match &e.how {
            How::Ffmpeg { .. } => {
                let out = probe::command(probe::tool("ffmpeg"))
                    .args(ffmpeg_args(e, &info, src, &tmp))
                    .stdin(Stdio::null())
                    .output()
                    .map_err(|err| format!("FFmpeg could not be started: {err}."))?;
                if !out.status.success() {
                    return Err(failed("FFmpeg", out.status, &out.stderr));
                }
            }
            How::Command { program, params, bits } => {
                run_command(program, params, *bits, src, &tmp, &folder)?;
            }
        }
        if std::fs::metadata(&tmp).map_or(true, |m| m.len() == 0) {
            return Err(NO_OUTPUT.into());
        }
        // the tags FFmpeg did not carry over (a command-line encoder knows none), written by
        // the app's tag writers
        let mut note = String::new();
        let missing = missing_tags(&info, &tmp);
        if !missing.is_empty() {
            let written = tagedit::cannot_edit(&tmp).is_empty() && tagedit::write_tags(&tmp, &missing).is_ok();
            if !written || !missing_tags(&info, &tmp).is_empty() {
                note = TAGS_LOST.into();
            }
        }
        // the song's own picture (a folder image stays in its folder)
        if let Some(c) = crate::covers::cover_source(&[src.to_string()]).filter(|c| c.kind == "embedded") {
            if tagedit::cannot_hold_cover(&tmp).is_empty() {
                let _ = tagedit::write_cover(&tmp, Some(&c.data));
            }
        }
        if dst.exists() {
            return Err(TAKEN.into());
        }
        crate::keepfile::sync_path(Path::new(&tmp)).map_err(|err| err.to_string())?;
        std::fs::rename(&tmp, dst).map_err(|err| err.to_string())?;
        Ok(note)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// One song converted (or not).
#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    pub src: String,
    /// the new file ("" when it failed)
    pub dst: String,
    /// why it failed (a full sentence), "" when converted
    pub message: String,
    /// converted, with this to say (`TAGS_LOST`), else ""
    pub note: String,
}

/// Convert the songs into `folder` with `jobs` at a time; `started(i)` and `done(i, result)`
/// as each goes.  Songs not started when `stop` is set are reported as `STOPPED`.
pub fn convert_all(
    e: &Encoder,
    songs: &[String],
    folder: &str,
    jobs: usize,
    stop: &AtomicBool,
    started: &(dyn Fn(usize) + Sync),
    done: &(dyn Fn(usize, Converted) + Sync),
) {
    if let Err(err) = std::fs::create_dir_all(folder) {
        for (i, s) in songs.iter().enumerate() {
            done(i, Converted { src: s.clone(), dst: String::new(), message: err.to_string(), note: String::new() });
        }
        return;
    }
    let mut taken = vec![];
    let targets: Vec<PathBuf> = songs.iter().map(|s| out_path(folder, s, &e.ext, &mut taken)).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, songs.len().max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(src) = songs.get(i) else { break };
                if stop.load(Ordering::Relaxed) {
                    done(i, Converted { src: src.clone(), dst: String::new(), message: STOPPED.into(), note: String::new() });
                    continue;
                }
                started(i);
                let dst = &targets[i];
                let r = convert_one(e, src, dst);
                done(
                    i,
                    match r {
                        Ok(note) => Converted { src: src.clone(), dst: dst.to_string_lossy().into_owned(), message: String::new(), note },
                        Err(m) => Converted { src: src.clone(), dst: String::new(), message: m, note: String::new() },
                    },
                );
            });
        }
    });
}

/// The folder a conversion writes into when none was chosen: "Converted" beside the first song.
pub fn default_folder(first: &str) -> String {
    Path::new(&crate::paths::parent(&crate::paths::abspath(first))).join("Converted").to_string_lossy().into_owned()
}

/// The extension of a path, for tests and labels.
pub fn ext_of(path: &str) -> String {
    extension(&file_name(path)).to_lowercase()
}
