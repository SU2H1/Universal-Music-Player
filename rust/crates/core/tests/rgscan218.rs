//! 2.18 (issue #13 item 5): the ReplayGain scanner.  Its values and texts, the albums it
//! makes, and real files made with FFmpeg (skipped without it): every format gets its
//! gains (R128 for Opus), keeps its audio and its other tags, is written again without
//! doubled tags and loses them on removal; an MP4 whose moov atom comes before the audio
//! keeps playing the same samples; a format FFmpeg drops the tags of is left unchanged;
//! and `write_all()` keeps the library and the loudness it knows.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

use realhires::musiclib::{Library, Track};
use realhires::replaygain::{self, LoudnessStore, MeasureError, Measured, TagGain};
use realhires::rgscan::{self, Gains};
use realhires::{probe, store};

fn ffmpeg() -> Command {
    Command::new(probe::tool("ffmpeg"))
}

fn have_ffmpeg() -> bool {
    ffmpeg().arg("-version").output().is_ok_and(|o| o.status.success())
}

fn encoders() -> String {
    let out = ffmpeg().args(["-hide_banner", "-encoders"]).output().map(|o| o.stdout).unwrap_or_default();
    String::from_utf8_lossy(&out).to_string()
}

fn pcm(path: &str) -> Vec<u8> {
    ffmpeg().args(["-v", "error", "-i", path, "-map", "0:a:0", "-f", "s32le", "-"]).output().unwrap().stdout
}

/// One folder for the whole file: the library and its loudness table live there.
fn base() -> &'static PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("realhires-rgscan218-{}", std::process::id()));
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

fn make(dir: &PathBuf, name: &str, args: &[&str]) -> String {
    let song = dir.join(name).to_string_lossy().into_owned();
    let ok = ffmpeg()
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-ac", "2"])
        .args(["-metadata", "title=Old Title", "-metadata", "artist=Art"])
        .args(args)
        .arg(&song)
        .status()
        .unwrap()
        .success();
    assert!(ok, "{name} could not be made");
    song
}

fn measured(lufs: f64, peak_db: f64) -> Measured {
    Measured { lufs, peak_db: Some(peak_db), duration: 100.0 }
}

#[test]
fn values_texts_and_albums() {
    assert_eq!(rgscan::gain_text(-6.484), "-6.48 dB");
    assert_eq!(rgscan::gain_text(2.0), "+2.00 dB");
    assert_eq!(rgscan::gain_text(-0.001), "+0.00 dB");
    assert_eq!(rgscan::peak_text(0.98855312), "0.988553");
    assert_eq!(rgscan::linear_peak(-0.1), 0.988553);
    assert_eq!(rgscan::r128_text(-6.48), "-2939");
    assert_eq!(rgscan::r128_text(500.0), "32767");
    // −18 LUFS minus the loudness; silence has none
    let g = rgscan::gains(&measured(-11.52, -0.1), Some(&measured(-12.0, 0.5))).unwrap();
    assert_eq!(g, Gains { track_gain: -6.48, track_peak: Some(0.988553), album_gain: Some(-6.0), album_peak: Some(1.059254) });
    assert!(rgscan::gains(&measured(-80.0, -60.0), None).is_none());
    // the tags of a FLAC file and of an Opus file
    let flac = rgscan::tag_values("/m/a.flac", Some(&g));
    let get = |v: &[(&str, String)], k: &str| v.iter().find(|(x, _)| *x == k).map(|(_, v)| v.clone()).unwrap();
    assert_eq!(get(&flac, rgscan::TRACK_GAIN), "-6.48 dB");
    assert_eq!(get(&flac, rgscan::TRACK_PEAK), "0.988553");
    assert_eq!(get(&flac, rgscan::ALBUM_GAIN), "-6.00 dB");
    assert_eq!(get(&flac, rgscan::ALBUM_PEAK), "1.059254");
    assert_eq!(get(&flac, rgscan::R128_TRACK), "", "R128 tags are removed from other files");
    let opus = rgscan::tag_values("/m/a.opus", Some(&g));
    assert_eq!(get(&opus, rgscan::TRACK_GAIN), "", "an Opus file's REPLAYGAIN_* tags would win over its R128 ones");
    assert_eq!(get(&opus, rgscan::R128_TRACK), "-2939");
    assert_eq!(get(&opus, rgscan::R128_ALBUM), "-2816");
    assert!(rgscan::tag_values("/m/a.flac", None).iter().all(|(_, v)| v.is_empty()), "None removes every tag");
    let e = rgscan::expected("/m/a.opus", Some(&g));
    assert!((e.track_gain.unwrap() + 6.48).abs() < 0.01 && e.track_peak.is_none());
    assert!(rgscan::same_gains(&rgscan::expected("/m/a.flac", Some(&g)), &TagGain {
        track_gain: Some(-6.48),
        track_peak: Some(0.988553),
        album_gain: Some(-6.0),
        album_peak: Some(1.059254)
    }));
    // albums by their tags: a song without an album name has none, a song that could not
    // be measured is left out of its album
    let t = |path: &str, album: &str, artist: &str| Track {
        path: path.into(),
        album: album.into(),
        artist: artist.into(),
        ..Default::default()
    };
    let tracks = vec![t("1", "A", "X"), t("2", "A", "X"), t("3", "B", "X"), t("4", "", "X"), t("5", "A", "X")];
    assert_eq!(rgscan::album_groups(&tracks, false), vec![Some(0), Some(0), Some(1), None, Some(0)]);
    assert_eq!(rgscan::album_groups(&tracks, true), vec![Some(0); 5]);
    let ms = vec![Some(measured(-10.0, -1.0)), Some(measured(-10.0, -3.0)), Some(measured(-14.0, -2.0)), Some(measured(-20.0, -6.0)), None];
    let plan = rgscan::plan(&tracks, &ms, false);
    assert_eq!(plan[0].unwrap().album_gain, Some(-8.0));
    assert_eq!(plan[0].unwrap().album_peak, Some(rgscan::linear_peak(-1.0)));
    assert_eq!(plan[2].unwrap().album_gain, Some(-4.0));
    assert_eq!(plan[3].unwrap().album_gain, None, "no album name, no album gain");
    assert_eq!(plan[3].unwrap().track_gain, 2.0);
    assert!(plan[4].is_none(), "not measured, nothing written");
    let one = rgscan::plan(&tracks, &ms, true);
    assert!(one.iter().flatten().all(|g| g.album_gain == one[0].unwrap().album_gain));
}

#[test]
fn every_format_gets_its_gains_and_keeps_its_audio() {
    if !have_ffmpeg() {
        eprintln!("ffmpeg not installed; skipped");
        return;
    }
    let dir = folder("formats");
    let enc = encoders();
    let mut songs: Vec<(String, &str)> = vec![
        (make(&dir, "a.flac", &[]), "native"),
        (make(&dir, "b.wav", &[]), "native"),
        (make(&dir, "c.m4a", &["-c:a", "aac"]), "native"),
        (make(&dir, "d.m4a", &["-c:a", "alac", "-movflags", "+faststart"]), "native"),
        (make(&dir, "e.aiff", &["-write_id3v2", "1"]), "ffmpeg"),
        (make(&dir, "f.mka", &["-c:a", "flac"]), "ffmpeg"),
    ];
    if enc.contains("libmp3lame") {
        songs.push((make(&dir, "g.mp3", &["-c:a", "libmp3lame"]), "native"));
    }
    if enc.contains("libvorbis") {
        songs.push((make(&dir, "h.ogg", &["-c:a", "libvorbis"]), "native"));
    }
    if enc.contains("libopus") {
        songs.push((make(&dir, "i.opus", &["-c:a", "libopus"]), "native"));
    }
    if enc.contains(" wavpack ") {
        songs.push((make(&dir, "j.wv", &["-c:a", "wavpack"]), "ffmpeg"));
    }
    // the faststart file's moov atom is before its audio, so its chunk offsets must move
    let d = std::fs::read(&songs[3].0).unwrap();
    let moov = d.windows(4).position(|w| w == b"moov").unwrap();
    let mdat = d.windows(4).position(|w| w == b"mdat").unwrap();
    assert!(moov < mdat, "the test file's moov atom should come first");
    let first = Gains { track_gain: -6.48, track_peak: Some(0.988553), album_gain: Some(-7.12), album_peak: Some(1.012345) };
    let second = Gains { track_gain: 3.5, track_peak: Some(0.5), album_gain: None, album_peak: None };
    for (song, how) in &songs {
        let before = pcm(song);
        for g in [Some(&first), Some(&second), None] {
            let got = rgscan::write_gains(song, g);
            assert_eq!(got, Ok(*how), "{song}");
            let tags = replaygain::read_tags(song);
            assert!(rgscan::same_gains(&tags, &rgscan::expected(song, g)), "{song}: {tags:?} after writing {g:?}");
            assert_eq!(pcm(song), before, "{song}: the audio changed");
            let other = probe::probe(song).unwrap().tags;
            assert_eq!(probe::tag(&other, "title"), Some("Old Title"), "{song}: another tag was lost");
        }
        // written again, a tag is never doubled
        rgscan::write_gains(song, Some(&first)).unwrap();
        rgscan::write_gains(song, Some(&first)).unwrap();
        let raw = std::fs::read(song).unwrap();
        let key: &[u8] = if song.ends_with(".opus") { b"R128_TRACK_GAIN" } else if song.ends_with(".m4a") { b"replaygain_track_gain" } else { b"REPLAYGAIN_TRACK_GAIN" };
        if *how == "native" {
            assert_eq!(raw.windows(key.len()).filter(|w| w.eq_ignore_ascii_case(key)).count(), 1, "{song}: doubled tags");
        }
        if song.ends_with(".opus") {
            assert!(!raw.windows(13).any(|w| w.eq_ignore_ascii_case(b"REPLAYGAIN_TR")), "an Opus file gets only R128 gains");
        }
    }
    // FFmpeg keeps no ReplayGain tags in a Wave64 file: it is left as it was
    let w64 = make(&dir, "k.w64", &[]);
    let raw = std::fs::read(&w64).unwrap();
    let err = rgscan::write_gains(&w64, Some(&first)).unwrap_err();
    assert_eq!(err.0, rgscan::NOT_KEPT);
    assert_eq!(std::fs::read(&w64).unwrap(), raw);
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".realhires")).collect();
    assert!(left.is_empty(), "temporary copies were left behind");
}

#[test]
fn the_written_reading_is_checked() {
    // a broken MP4 or WAV is refused before anything is written
    assert_eq!(rgscan::mp4_with_tags(b"\x00\x00\x00\x20ftypM4A ", &[]).unwrap_err().0, rgscan::BAD_MP4);
    assert_eq!(rgscan::wav_with_tags(b"RIFF\x00\x00\x00\x00WAVEdata\xff\xff\x00\x00", &[]).unwrap_err().0, rgscan::BAD_WAV);
    let mut frag = b"\x00\x00\x00\x08moov\x00\x00\x00\x08moof".to_vec();
    assert_eq!(rgscan::mp4_with_tags(&frag, &[]).unwrap_err().0, rgscan::FRAGMENTED);
    frag.truncate(8);
    // the smallest MP4 gets udta/meta/ilst with the iTunes handler
    let out = rgscan::mp4_with_tags(&frag, &[(rgscan::TRACK_GAIN, "-1.00 dB".into())]).unwrap();
    assert!(out.windows(4).any(|w| w == b"mdir") && out.windows(21).any(|w| w == b"replaygain_track_gain"));
    // a WAV without tags gets an id3 chunk after its chunks, and the RIFF size follows
    let mut wav = b"RIFF\x00\x00\x00\x00WAVEfmt \x02\x00\x00\x00ab".to_vec();
    wav.extend_from_slice(b"data\x03\x00\x00\x00xyz");
    let n = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&n.to_le_bytes());
    let out = rgscan::wav_with_tags(&wav, &[(rgscan::TRACK_GAIN, "-1.00 dB".into())]).unwrap();
    assert_eq!(&out[8..wav.len()], &wav[8..], "the chunks before it stay as they were");
    assert_eq!(out[wav.len()], 0, "the odd data chunk got its pad byte");
    assert_eq!(&out[wav.len() + 1..wav.len() + 5], b"id3 ");
    assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize, out.len() - 8);
}

#[test]
fn measuring_reuses_what_the_library_knows_and_writing_keeps_it() {
    if !have_ffmpeg() {
        eprintln!("ffmpeg not installed; skipped");
        return;
    }
    let dir = folder("library");
    let paths = [make(&dir, "1.flac", &[]), make(&dir, "2.flac", &[])];
    let lib = Library::open(None).unwrap();
    for p in &paths {
        lib.update_file(p);
    }
    let tracks: Vec<Track> = lib.tracks().into_iter().filter(|t| paths.contains(&t.path)).collect();
    assert_eq!(tracks.len(), 2);
    let calls = AtomicUsize::new(0);
    let fake = |_: &str, _: f64, _: u32| -> Result<Measured, MeasureError> {
        calls.fetch_add(1, Ordering::Relaxed);
        Ok(Measured { lufs: -12.0, peak_db: Some(-1.0), duration: 2.0 })
    };
    let results = std::sync::Mutex::new(vec![None; 2]);
    let stop = AtomicBool::new(false);
    let done = |i: usize, r: Result<Measured, String>| results.lock().unwrap()[i] = Some(r);
    rgscan::measure_all(&tracks, 2, &stop, &done, &fake);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert!(results.lock().unwrap().iter().all(|r| matches!(r, Some(Ok(m)) if m.lufs == -12.0)));
    // measured again: the library's measurements are used
    rgscan::measure_all(&tracks, 2, &stop, &done, &fake);
    assert_eq!(calls.load(Ordering::Relaxed), 2, "an unchanged song was measured again");
    // stopped before it starts: nothing is measured
    stop.store(true, Ordering::Relaxed);
    let none = std::sync::Mutex::new(0);
    rgscan::measure_all(&tracks, 2, &stop, &|_, _| *none.lock().unwrap() += 1, &fake);
    assert_eq!(*none.lock().unwrap(), 0);
    // written: the library has the new size and tags, the loudness stays known
    let m = Measured { lufs: -12.0, peak_db: Some(-1.0), duration: 2.0 };
    let g = rgscan::gains(&m, Some(&m));
    let items: Vec<(String, Option<Gains>, Option<Measured>)> = paths.iter().map(|p| (p.clone(), g, Some(m))).collect();
    let out = rgscan::write_all(&items, None, |_, _, _| {});
    assert!(out.iter().all(|w| w.ok), "{out:?}");
    let loud = LoudnessStore::open(None).unwrap();
    for p in &paths {
        let (size, _) = store::stat(p).unwrap();
        let t = lib.tracks().into_iter().find(|t| &t.path == p).unwrap();
        assert_eq!(t.size, size, "the library did not read the file again");
        assert!(loud.todo(std::slice::from_ref(&t)).is_empty(), "the loudness was forgotten");
        assert_eq!(loud.get(p).map(|m| m.lufs), Some(-12.0));
        assert_eq!(replaygain::read_tags(p).track_gain, Some(-6.0));
    }
    // a file that is gone is reported, the others are still written
    let gone = dir.join("gone.flac").to_string_lossy().into_owned();
    let out = rgscan::write_all(&[(gone, None, None), (paths[0].clone(), None, Some(m))], None, |_, _, _| {});
    assert!(!out[0].ok && !out[0].message.is_empty());
    assert!(out[1].ok && !replaygain::read_tags(&paths[0]).any());
}
