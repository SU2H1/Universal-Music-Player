//! 2.19 (issue #13 item 4): the converter.  Its encoders, templates and names, and real
//! conversions made with FFmpeg (skipped without it): every built-in this FFmpeg has keeps
//! the song's tags, its embedded picture and (lossless) its bit depth and sample rate;
//! command-line encoders (FFmpeg itself plays the encoder) get the WAV through their standard
//! input or as a file, get the tags written by the app, and fail with a clear sentence; names
//! that are taken get " (2)", Stop leaves the rest, and the songs are never changed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use realhires::convert::{self, Encoder, How};
use realhires::{covers, probe, tagedit};

fn ffmpeg_path() -> String {
    probe::tool("ffmpeg").to_string_lossy().into_owned()
}

fn ffmpeg() -> Command {
    Command::new(probe::tool("ffmpeg"))
}

fn have_ffmpeg() -> bool {
    ffmpeg().arg("-version").output().is_ok_and(|o| o.status.success())
}

fn base() -> &'static PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("realhires-convert219-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
        std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", dir.join("settings.json"));
        dir
    })
}

fn folder(name: &str) -> PathBuf {
    let d = base().join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make(dir: &Path, name: &str, args: &[&str]) -> String {
    let song = dir.join(name).to_string_lossy().into_owned();
    let ok = ffmpeg()
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-ac", "2"])
        .args(["-metadata", "title=Night Song", "-metadata", "artist=The Band", "-metadata", "album=First Album"])
        .args(["-metadata", "track=3"])
        .args(args)
        .arg(&song)
        .status()
        .unwrap()
        .success();
    assert!(ok, "{name} could not be made");
    song
}

/// A small PNG, made once: the tests run in parallel, and a test that found the file while
/// another one's FFmpeg was still writing it read half a picture (Windows CI, 2.19.0).
fn picture() -> Vec<u8> {
    static PICTURE: OnceLock<Vec<u8>> = OnceLock::new();
    PICTURE
        .get_or_init(|| {
            let p = base().join("cover.png");
            let ok = ffmpeg()
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1"])
                .arg(&p)
                .status()
                .unwrap()
                .success();
            assert!(ok);
            std::fs::read(p).unwrap()
        })
        .clone()
}

fn tag(path: &str, key: &str) -> String {
    let info = probe::probe(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    probe::tag(&info.tags, key).unwrap_or("").to_string()
}

fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".realhires"))
        .collect()
}

fn command(name: &str, params: &str, ext: &str, bits: u32) -> Encoder {
    convert::command_encoder(name, &ffmpeg_path(), params, ext, bits).unwrap()
}

#[test]
fn encoders_templates_and_names() {
    // what `ffmpeg -encoders` lists: audio encoders only, after the dashes
    let text = "Encoders:\n V..... = Video\n A..... = Audio\n ------\n V....D libx264  H.264\n A....D flac  FLAC\n A....D aac_at  AAC (AudioToolbox)\n A....D aac  AAC\n S..... srt  SubRip\n";
    let have = convert::encoders_of(text);
    assert_eq!(have, vec!["flac", "aac_at", "aac"]);
    let names: Vec<String> = convert::builtin(&have).iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, vec!["FLAC", "WAV", "AIFF", "AAC 256 kbps (M4A)"], "only what this FFmpeg has; PCM always");
    let aac = convert::builtin(&have).into_iter().find(|e| e.ext == ".m4a").unwrap();
    assert!(matches!(&aac.how, How::Ffmpeg { codec, .. } if codec == "aac_at"), "Apple's AAC encoder where FFmpeg has it");
    // a command-line encoder is checked
    assert_eq!(convert::clean_ext(" .MP3 "), Some(".mp3".into()));
    assert_eq!(convert::clean_ext("m p3"), None);
    let err = |n: &str, p: &str, params: &str, ext: &str| convert::command_encoder(n, p, params, ext, 16).unwrap_err();
    assert_eq!(err("  ", "lame", "- %d", "mp3"), convert::NO_NAME);
    assert_eq!(err("LAME", " ", "- %d", "mp3"), convert::NO_PROGRAM);
    assert_eq!(err("LAME", "lame", "-V 0 -", "mp3"), convert::NO_DEST);
    assert_eq!(err("LAME", "lame", "- %d", "mp/3"), convert::BAD_EXTENSION);
    let e = convert::command_encoder("  My   LAME ", "/usr/bin/lame", " -V 0 - %d ", "MP3", 20).unwrap();
    assert_eq!(e.name, "My LAME");
    assert_eq!(e.ext, ".mp3");
    assert_eq!(e.how, How::Command { program: "/usr/bin/lame".into(), params: "-V 0 - %d".into(), bits: 16 }, "an unknown bit depth is 16");
    // kept in player.json; FFmpeg's own are not
    let back = Encoder::from_json(&e.to_json()).unwrap();
    assert_eq!(back, e);
    assert!(convert::builtin_all()[0].to_json().is_null());
    // every preset is a valid encoder
    for (name, params, ext, bits) in convert::PRESETS {
        convert::command_encoder(name, "enc", params, ext, bits).unwrap_or_else(|m| panic!("{name}: {m}"));
    }
    // parameters: quoted parts stay whole, %s and %d are replaced inside words too
    assert_eq!(
        convert::command_args(r#"-q 6 "--comment=two words" -i %s --out=%d """#, "/a b/in.wav", "/c/out.ogg"),
        vec!["-q", "6", "--comment=two words", "-i", "/a b/in.wav", "--out=/c/out.ogg", ""]
    );
    // names: " (2)" for a name that is taken in the folder or by another song of the run
    let dir = folder("names");
    std::fs::write(dir.join("song.flac"), b"x").unwrap();
    let d = dir.to_string_lossy().into_owned();
    let mut taken = vec![];
    assert_eq!(convert::out_path(&d, "/m/a/song.wav", ".flac", &mut taken), dir.join("song (2).flac"));
    assert_eq!(convert::out_path(&d, "/m/b/song.mp3", ".flac", &mut taken), dir.join("song (3).flac"));
    assert_eq!(convert::out_path(&d, "/m/b/other.mp3", ".flac", &mut taken), dir.join("other.flac"));
    assert!(convert::default_folder("/music/Album/01.flac").ends_with("Converted"));
    // Apple's AAC encoder (macOS) takes at most 48 kHz: faster songs go to 44.1 or 48 kHz
    assert_eq!(convert::rate_for("aac_at", 96000), Some(48000));
    assert_eq!(convert::rate_for("aac_at", 88200), Some(44100));
    assert_eq!(convert::rate_for("aac_at", 176400), Some(44100));
    assert_eq!((convert::rate_for("aac_at", 48000), convert::rate_for("aac_at", 44100)), (None, None));
    assert_eq!(convert::rate_for("aac", 96000), None, "FFmpeg's own AAC takes 96 kHz");
    let have: Vec<String> = ["aac_at", "flac"].iter().map(|s| s.to_string()).collect();
    let aac = convert::builtin(&have).into_iter().find(|e| e.name.starts_with("AAC")).unwrap();
    let hires = probe::AudioInfo { sample_rate: 96000, claimed_bits: Some(24), ..Default::default() };
    let args = convert::ffmpeg_args(&aac, &hires, "in.flac", "out.m4a");
    assert!(args.windows(2).any(|w| w == ["-c:a", "aac_at"]) && args.windows(2).any(|w| w == ["-ar", "48000"]), "{args:?}");
    // the bit depth a lossless copy keeps
    let info = |bits: Option<u32>, float: bool| probe::AudioInfo { claimed_bits: bits, is_float: float, ..Default::default() };
    assert_eq!(convert::kept_bits(&info(Some(16), false), false), 16);
    assert_eq!(convert::kept_bits(&info(Some(24), false), false), 24);
    assert_eq!(convert::kept_bits(&info(None, true), false), 24, "floats become 24-bit where the format has none");
    assert_eq!(convert::kept_bits(&info(None, true), true), 32);
}

#[test]
fn every_builtin_keeps_tags_picture_and_resolution() {
    if !have_ffmpeg() {
        eprintln!("FFmpeg not found; skipped");
        return;
    }
    let src_dir = folder("builtin-src");
    let flac = make(&src_dir, "hires.flac", &["-ar", "96000", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]);
    tagedit::write_cover(&flac, Some(&picture())).unwrap();
    let ogg_ok = convert::ffmpeg_encoders().iter().any(|e| e == "libvorbis");
    let ogg = ogg_ok.then(|| make(&src_dir, "stream-tags.ogg", &["-c:a", "libvorbis"]));
    let before = std::fs::read(&flac).unwrap();
    let encoders = convert::builtin(convert::ffmpeg_encoders());
    assert!(encoders.iter().any(|e| e.name == "FLAC") && encoders.iter().any(|e| e.name == "WAV"));
    for e in &encoders {
        let out = folder(&format!("builtin-{}", e.name.replace(|c: char| !c.is_ascii_alphanumeric(), "")));
        let dst = out.join(format!("hires{}", e.ext));
        let note = convert::convert_one(e, &flac, &dst).unwrap_or_else(|m| panic!("{}: {m}", e.name));
        let d = dst.to_string_lossy().into_owned();
        let info = probe::probe(&d).unwrap();
        assert_eq!(tag(&d, "title"), "Night Song", "{}", e.name);
        assert_eq!(tag(&d, "artist"), "The Band", "{}", e.name);
        // WAV's INFO chunk has no place for some tags; every other format keeps them all
        if e.ext != ".wav" {
            assert_eq!(note, "", "{}", e.name);
            assert_eq!(tag(&d, "album"), "First Album", "{}", e.name);
            assert_eq!(tagedit::split_number(&tag(&d, "track")).0, "3", "{}", e.name);
        }
        if let How::Ffmpeg { lossless: true, .. } = e.how {
            assert_eq!(info.sample_rate, 96000, "{}", e.name);
            assert_eq!(info.claimed_bits, Some(24), "{} keeps 24 bits", e.name);
            assert!(!info.is_lossy, "{}", e.name);
        } else {
            assert!(info.is_lossy, "{}", e.name);
        }
        if tagedit::cannot_hold_cover(&d).is_empty() {
            let c = covers::cover_source(&[d.clone()]).unwrap_or_else(|| panic!("{} has no picture", e.name));
            assert_eq!(c.kind, "embedded", "{}", e.name);
        }
        assert!(leftovers(&out).is_empty(), "{}: {:?}", e.name, leftovers(&out));
    }
    // Vorbis comments live in the stream: they still reach a FLAC file
    if let Some(ogg) = ogg {
        let e = encoders.iter().find(|e| e.name == "FLAC").unwrap();
        let dst = folder("from-ogg").join("stream-tags.flac");
        assert_eq!(convert::convert_one(e, &ogg, &dst), Ok(String::new()));
        let d = dst.to_string_lossy().into_owned();
        assert_eq!(tag(&d, "album"), "First Album");
        assert_eq!(probe::probe(&d).unwrap().claimed_bits, Some(24), "a decoded lossy song is kept at 24 bits");
    }
    // a 16-bit song stays 16-bit
    let wav = make(&src_dir, "cd.wav", &["-ar", "44100", "-c:a", "pcm_s16le"]);
    for name in ["FLAC", "ALAC (M4A)", "WavPack"] {
        let Some(e) = encoders.iter().find(|e| e.name == name) else { continue };
        let dst = folder("cd").join(format!("cd-{}{}", e.ext.trim_start_matches('.'), e.ext));
        convert::convert_one(e, &wav, &dst).unwrap();
        let info = probe::probe(&dst.to_string_lossy()).unwrap();
        assert_eq!((info.claimed_bits, info.sample_rate), (Some(16), 44100), "{name}");
    }
    assert_eq!(std::fs::read(&flac).unwrap(), before, "the song itself is never changed");
}

#[test]
fn command_line_encoders_through_stdin_or_a_file() {
    if !have_ffmpeg() {
        eprintln!("FFmpeg not found; skipped");
        return;
    }
    let src_dir = folder("cmd-src");
    let song = make(&src_dir, "song.flac", &["-ar", "48000", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]);
    tagedit::write_cover(&song, Some(&picture())).unwrap();
    // the WAV through standard input (as foobar2000's "-")
    let out = folder("cmd-out");
    let piped = command("FFmpeg FLAC", "-v error -i - -c:a flac %d", "flac", 24);
    let dst = out.join("piped.flac");
    assert_eq!(convert::convert_one(&piped, &song, &dst), Ok(String::new()));
    let d = dst.to_string_lossy().into_owned();
    let info = probe::probe(&d).unwrap();
    assert_eq!((info.claimed_bits, info.sample_rate), (Some(24), 48000), "the encoder got 24-bit WAV");
    assert_eq!(tag(&d, "title"), "Night Song", "the app writes the tags a command-line encoder knows nothing of");
    assert_eq!(tag(&d, "album"), "First Album");
    assert_eq!(covers::cover_source(&[d.clone()]).map(|c| c.kind), Some("embedded"));
    // the WAV as a file (%s), 16 bits, and quoted parameters
    let filed = command("FFmpeg WAV", r#"-v error -i "%s" -c:a pcm_s16le "%d""#, "wav", 16);
    let dst = out.join("filed.wav");
    convert::convert_one(&filed, &song, &dst).unwrap();
    let d = dst.to_string_lossy().into_owned();
    assert_eq!(probe::probe(&d).unwrap().claimed_bits, Some(16));
    assert_eq!(tag(&d, "title"), "Night Song");
    assert!(leftovers(&out).is_empty(), "no temporary WAV or file is left: {:?}", leftovers(&out));
    // failures are full sentences and leave nothing behind
    let missing = convert::command_encoder("Gone", "/nonexistent/encoder-219", "- %d", "mp3", 16).unwrap();
    assert_eq!(convert::convert_one(&missing, &song, &out.join("gone.mp3")), Err(convert::NOT_FOUND.to_string()));
    let missing_file = convert::command_encoder("Gone", "/nonexistent/encoder-219", "%s %d", "mp3", 16).unwrap();
    assert_eq!(convert::convert_one(&missing_file, &song, &out.join("gone.mp3")), Err(convert::NOT_FOUND.to_string()));
    let broken = command("Broken", "-v error -i - -c:a no-such-codec-219 %d", "flac", 16);
    let m = convert::convert_one(&broken, &song, &out.join("broken.flac")).unwrap_err();
    assert!(m.starts_with("The encoder failed: ") && m.ends_with('.'), "{m}");
    let silent = command("Writes nothing", "-v error -i - -f null %d", "flac", 16);
    assert_eq!(convert::convert_one(&silent, &song, &out.join("none.flac")), Err(convert::NO_OUTPUT.to_string()));
    for n in ["gone.mp3", "broken.flac", "none.flac"] {
        assert!(!out.join(n).exists(), "{n}");
    }
    assert!(leftovers(&out).is_empty(), "{:?}", leftovers(&out));
}

#[test]
fn convert_all_names_reports_and_stops() {
    if !have_ffmpeg() {
        eprintln!("FFmpeg not found; skipped");
        return;
    }
    let a = make(&folder("all-a"), "song.wav", &["-c:a", "pcm_s16le"]);
    let b = make(&folder("all-b"), "song.wav", &["-c:a", "pcm_s16le"]);
    let bad = folder("all-b").join("broken.wav");
    std::fs::write(&bad, b"RIFF this is not a song").unwrap();
    let bad = bad.to_string_lossy().into_owned();
    let flac = convert::builtin(convert::ffmpeg_encoders()).into_iter().find(|e| e.name == "FLAC").unwrap();
    let out = folder("all-out");
    let o = out.to_string_lossy().into_owned();
    let songs = vec![a.clone(), b.clone(), bad.clone()];
    let started = AtomicUsize::new(0);
    let results = Mutex::new(vec![None; 3]);
    let stop = AtomicBool::new(false);
    convert::convert_all(&flac, &songs, &o, 2, &stop, &|_| {
        started.fetch_add(1, Ordering::Relaxed);
    }, &|i, r| results.lock().unwrap()[i] = Some(r));
    let r: Vec<_> = results.into_inner().unwrap().into_iter().map(Option::unwrap).collect();
    assert_eq!(started.load(Ordering::Relaxed), 3);
    assert_eq!(r[0].dst, out.join("song.flac").to_string_lossy());
    assert_eq!(r[1].dst, out.join("song (2).flac").to_string_lossy(), "two songs of the same name both arrive");
    assert!(r[0].message.is_empty() && r[1].message.is_empty());
    assert!(r[2].dst.is_empty() && !r[2].message.is_empty(), "{:?}", r[2]);
    assert!(!out.join("broken.flac").exists());
    // a second run leaves the first run's files alone
    let again = Mutex::new(vec![]);
    convert::convert_all(&flac, &[a.clone()], &o, 1, &stop, &|_| {}, &|_, r| again.lock().unwrap().push(r));
    assert_eq!(again.into_inner().unwrap()[0].dst, out.join("song (3).flac").to_string_lossy());
    // Stop: nothing that has not started is converted
    stop.store(true, Ordering::Relaxed);
    let stopped = Mutex::new(vec![]);
    convert::convert_all(&flac, &songs, &o, 2, &stop, &|_| panic!("started after Stop"), &|_, r| stopped.lock().unwrap().push(r));
    let stopped = stopped.into_inner().unwrap();
    assert_eq!(stopped.len(), 3);
    assert!(stopped.iter().all(|r| r.message == convert::STOPPED && r.dst.is_empty()));
    assert!(leftovers(&out).is_empty());
}

#[test]
fn player_json_keeps_the_encoders_and_choices() {
    use realhires::playerstate::PlayerState;
    let mut st = PlayerState::from_json(&realhires::json::parse("{}").unwrap());
    let plain = realhires::json::dumps(&st.to_json(), realhires::json::Style::COMPACT);
    assert!(!plain.contains("encoders") && !plain.contains("convert_"), "nothing is written before the converter is used");
    st.encoders.push(convert::command_encoder("LAME", "/usr/bin/lame", "-V 0 - %d", "mp3", 24).unwrap());
    st.convert_format = "LAME".into();
    st.convert_folder = "/music/Converted".into();
    let back = PlayerState::from_json(&st.to_json());
    assert_eq!(back.encoders, st.encoders);
    assert_eq!((back.convert_format.as_str(), back.convert_folder.as_str()), ("LAME", "/music/Converted"));
    // a broken or doubled entry is dropped
    let text = r#"{"encoders": [{"name": "A", "program": "a", "params": "- %d", "ext": "mp3"}, {"name": "A", "program": "b", "params": "- %d", "ext": "ogg"}, {"name": "B", "program": "b", "params": "no destination", "ext": "ogg"}, 5]}"#;
    let st = PlayerState::from_json(&realhires::json::parse(text).unwrap());
    assert_eq!(st.encoders.len(), 1);
    assert_eq!(st.encoders[0].how, How::Command { program: "a".into(), params: "- %d".into(), bits: 16 });
}
