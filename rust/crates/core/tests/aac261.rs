//! 2.61.0 (the user's report: some songs of an album "are fake while some are real", though all
//! were made from AAC, and "let's have app convert to original format"): a lossless file made
//! from AAC is found by AAC's own steps, and Fix turns it back into AAC without encoding it
//! again, with its tags, picture and lyrics, and with what the library knows of the song.
//! The songs are synthesised and encoded by FFmpeg.

#[path = "common/synth.rs"]
mod synth;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use realhires::fix::{self, plan_fix, run_fix, Backup};
use realhires::musiclib::{self, Library};
use realhires::settings::Settings;
use realhires::verdict::{analyze_file, FileResult, SavedInfo, Verdict, FLAG_AAC_SOURCE};
use realhires::{covers, embed, playerstate, probe, profiles, tagedit};

fn base() -> &'static PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("realhires-aac261-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
        std::env::set_var(musiclib::LIBRARY_ENV, dir.join("library.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", dir.join("settings.json"));
        std::env::set_var(playerstate::PLAYER_ENV, dir.join("player.json"));
        dir
    })
}

fn folder(name: &str) -> PathBuf {
    let d = base().join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 16-bit song of `seconds`, and the 16-bit FLAC made from an AAC file of it.
fn songs(dir: &Path, seconds: f64, seed: u64) -> (String, String) {
    let real = dir.join("real.flac");
    let song = synth::music_like(44100, seconds, Some(17000.0), seed, 4);
    synth::ffmpeg_write(&real, &song, 44100, &["-c:a", "flac", "-sample_fmt", "s16"]);
    let aac = dir.join("song.aac.m4a");
    // (without the noise that FFmpeg's encoder puts in the place of values)
    synth::ffmpeg_convert(&real.to_string_lossy(), &aac, &["-c:a", "aac", "-b:a", "256k", "-aac_pns", "0"]);
    let fake = dir.join("song.flac");
    synth::ffmpeg_convert(&aac.to_string_lossy(), &fake, &["-c:a", "flac", "-sample_fmt", "s16"]);
    (real.to_string_lossy().into_owned(), fake.to_string_lossy().into_owned())
}

fn check(path: &str) -> FileResult {
    analyze_file(path, None, false, false, None)
}

fn samples(path: &str) -> Vec<i32> {
    let mut reader = probe::PcmReader::open(path, 2, 1 << 16, None).unwrap();
    let mut all = vec![];
    while let Some(block) = reader.next_block().unwrap() {
        all.extend(block.iter().map(|v| v >> 16));
    }
    all
}

#[test]
fn a_song_made_from_aac_becomes_aac_again() {
    let dir = folder("back");
    let (real, fake) = songs(&dir, 12.0, 1);
    assert_eq!(check(&real).aac, None, "a song that was never AAC");

    // everything the song has beside its sound
    let tags =
        [("title", "Night Song"), ("artist", "The Band"), ("album", "First Album"), ("track", "3"), ("date", "2005")];
    let tags: Vec<(String, String)> = tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    tagedit::write_tags(&fake, &tags).unwrap();
    let picture = dir.join("cover.png");
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1"];
    assert!(Command::new(probe::tool("ffmpeg")).args(args).arg(&picture).status().unwrap().success());
    let picture = std::fs::read(&picture).unwrap();
    assert!(tagedit::set_cover(&[fake.clone()], &picture, "image/png", None, |_, _, _| {})[0].ok);
    embed::embed_lyrics(&fake, "[00:01.00]la la", "").unwrap();
    let library = Library::open(None).unwrap();
    library.update_file(&fake);
    let added = library.tracks()[0].added;
    drop(library);
    // liked by the first profile, on a playlist of the second
    profiles::change_state(profiles::FIRST, |st| {
        st.set_liked(&fake, true);
        true
    })
    .unwrap();
    let mut list = profiles::Profiles::default();
    list.set_enabled(true, "One", 0.0);
    let second = list.add("Two", &Settings::default(), 0.0).unwrap();
    list.save(None).unwrap();
    profiles::change_state(&second, |st| {
        st.create_playlist("Mine", &[fake.clone()], 0.0);
        true
    })
    .unwrap();

    let found = check(&fake);
    assert_eq!(found.verdict, Verdict::FakeLossless, "{:?}", found.reasons);
    assert!(
        found.flags.iter().any(|f| f == FLAG_AAC_SOURCE) && found.summary.starts_with("Made from an AAC file"),
        "{}",
        found.summary
    );
    assert_eq!((found.aac.unwrap().offset, found.estimated()), (0, "AAC/44.1".to_string()));
    let again = FileResult::from_store_json(&found.to_store_json(), &fake).unwrap();
    assert_eq!(again.aac.map(|a| (a.offset, a.top)), found.aac.map(|a| (a.offset, a.top)), "saved and read again");

    let cfg = Settings::default();
    assert_eq!(fix::fix_outlook(&found, &cfg), "Back to AAC, its original format");
    let plan = plan_fix(&found, &cfg).unwrap();
    assert_eq!((plan.description.as_str(), plan.backup), ("16/44.1 → AAC/44.1", Backup::Folder));
    let before = samples(&fake);
    let done = run_fix(&plan, &cfg);
    assert!(done.ok && done.how == "aac", "{}", done.message);
    let new = done.output.clone().unwrap();
    assert_eq!(new, fake.replace(".flac", ".m4a"));
    assert!(!Path::new(&fake).exists() && dir.join("Real-Hi-Res backups/song.flac").exists());
    assert_eq!(done.new_result.as_ref().unwrap().verdict, Verdict::Lossy);
    assert!(done.bytes_after < done.bytes_before / 2, "{} of {}", done.bytes_after, done.bytes_before);

    assert_eq!((embed::where_now(&fake), embed::where_now(&real)), (new.clone(), real.clone()));
    let renamed: Vec<_> = embed::renamed().into_iter().filter(|(old, _)| *old == fake).collect();
    assert_eq!(renamed, [(fake.clone(), new.clone())]);
    profiles::songs_renamed(&renamed, None);
    assert_eq!(profiles::state_of(profiles::FIRST).liked, [new.clone()]);
    assert_eq!(profiles::state_of(&second).playlists[0].songs, [new.clone()]);

    // the sound: the same samples from the first one on
    let after = samples(&new);
    assert!(after.len() >= before.len() && after.len() < before.len() + 4096, "{} {}", after.len(), before.len());
    let off = before.iter().zip(&after).filter(|(a, b)| (*a - *b).abs() > 1).count();
    assert!((off as f64) < 0.03 * before.len() as f64, "{off} of {} samples differ: {}", before.len(), done.message);

    let info = probe::probe(&new).unwrap();
    for (k, v) in &tags {
        assert_eq!(probe::tag(&info.tags, k), Some(v.as_str()), "{k}");
    }
    let cover = covers::cover_source(&[new.clone()]).expect("a cover");
    assert_eq!((cover.kind, cover.data), ("embedded", picture));
    assert_eq!(std::fs::read_to_string(dir.join("song.lrc")).unwrap().trim(), "[00:01.00]la la");
    let library = Library::open(None).unwrap();
    let mine: Vec<_> = library.tracks().into_iter().filter(|t| t.path.contains("aac261")).collect();
    assert_eq!(mine.iter().map(|t| (t.path.as_str(), t.added)).collect::<Vec<_>>(), [(new.as_str(), added)]);
    let (head, lines) = fix::done_summary(&[done], 0, &|v| v.to_string());
    assert_eq!(head, "Turned 1 file back into AAC");
    assert!(lines.iter().any(|l| l.contains("without being encoded a second time")), "{lines:?}");
}

/// Half a song that was AAC and half one that was not: nothing is written.
#[test]
fn a_song_that_is_only_partly_aac_is_left_alone() {
    let dir = folder("part");
    let (real, fake) = songs(&dir, 12.0, 2);
    let both = dir.join("both.flac").to_string_lossy().into_owned();
    let join = "[0:a][1:a]concat=n=2:v=0:a=1";
    let args = ["-v", "error", "-y", "-i", &fake, "-i", &real, "-filter_complex", join, "-sample_fmt", "s16", &both];
    assert!(Command::new(probe::tool("ffmpeg")).args(args).status().unwrap().success());
    let mut r = check(&both);
    r.verdict = Verdict::FakeLossless; // (also when the check had not said so)
    r.aac = check(&fake).aac;
    let before = std::fs::read(&both).unwrap();
    let done = run_fix(&plan_fix(&r, &Settings::default()).unwrap(), &Settings::default());
    assert!(
        !done.ok && done.message.contains("of the values that AAC had stored could be read back"),
        "{}",
        done.message
    );
    assert!(std::fs::read(&both).unwrap() == before);
    let names: Vec<String> =
        std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert!(!names.iter().any(|n| n.starts_with(".realhires") || n == "both.m4a"), "{names:?}");
}

/// The setting, and results of versions that did not look for AAC.
#[test]
fn what_fix_says_of_songs_made_from_aac() {
    let mut r = FileResult::new("/music/Song.flac", Verdict::FakeLossless);
    (r.sample_rate, r.channels, r.claimed_bits, r.effective_bits) = (44100, 2, Some(16), Some(16));
    let cfg = Settings::default();
    assert!(plan_fix(&r, &cfg).unwrap_err().starts_with("Already 16/44.1"));
    r.saved = Some(SavedInfo {
        time: 0.0,
        version: "2.60.0".into(),
        detector: 1,
        outdated: true,
        graphs: false,
        moved_from: None,
    });
    let why = plan_fix(&r, &cfg).unwrap_err();
    assert!(why.contains("Re-scan it") && fix::fix_advice(&r, &cfg).unwrap().contains("Re-scan it"), "{why}");
    assert_eq!(fix::skip_group(&r, &why), "rescan");
    r.saved = None;
    r.aac = Some(realhires::aacsource::AacSource { offset: 960, share: 0.8, top: 700 });
    assert!(plan_fix(&r, &cfg).unwrap().output.ends_with("Song.m4a"));
    let keep = Settings { fix_aac: "Keep their format".into(), ..Default::default() };
    assert!(plan_fix(&r, &keep).unwrap_err().starts_with("Already 16/44.1"));
    assert_eq!(fix::fix_outlook(&r, &keep), "Stays fake: MP3/AAC source");
}
