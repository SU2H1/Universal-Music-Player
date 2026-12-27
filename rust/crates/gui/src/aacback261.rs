//! 2.61 (the test; the user's ask: "let's have app convert to original format"), headlessly in a
//! 1024 x 768 window: the automatic check turns a song made from AAC back into AAC, and the
//! player goes on with the new file (likes, playlists, plays, the song playing); one that
//! cannot go back is tried once.

use std::path::Path;
use std::process::Command;

use realhires::verdict::Verdict;
use realhires::{i18n, probe, tr};

use crate::autofix2504::{checked, isolate, label, run_until, settings, start};

fn ffmpeg(args: &[&str]) {
    assert!(
        Command::new(probe::tool("ffmpeg")).args(["-v", "error", "-y"]).args(args).status().unwrap().success(),
        "{args:?}"
    );
}

/// A 16-bit FLAC made from an AAC file of noise, and one whose second half never was AAC.
fn songs(dir: &Path, tmp: &Path) -> (String, String) {
    std::fs::create_dir_all(dir).unwrap();
    let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (real, aac) = (tmp.join("real.flac"), tmp.join("real.m4a"));
    let (real, aac) = (real.to_str().unwrap(), aac.to_str().unwrap());
    let noise = "anoisesrc=d=8:c=pink:r=44100:a=0.3:seed=7,pan=stereo|c0=c0|c1=0.7*c0";
    ffmpeg(&["-f", "lavfi", "-i", noise, "-sample_fmt", "s16", real]);
    ffmpeg(&["-i", real, "-c:a", "aac", "-b:a", "256k", "-aac_pns", "0", aac]);
    let (whole, half) = (file("01 Whole.flac"), file("02 Half.flac"));
    let tags = ["-metadata", "artist=Example", "-metadata", "album=Made", "-sample_fmt", "s16"];
    ffmpeg(&[&["-i", aac, "-metadata", "title=Whole"], &tags[..], &[&whole]].concat());
    let join = "[0:a][1:a]concat=n=2:v=0:a=1";
    ffmpeg(
        &[&["-i", aac, "-i", real, "-filter_complex", join, "-metadata", "title=Half"], &tags[..], &[&half]].concat(),
    );
    (realhires::paths::abspath(&whole), realhires::paths::abspath(&half))
}

#[test]
fn the_automatic_check_turns_a_song_made_from_aac_back_into_aac() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-aacback261-{}", std::process::id()));
    isolate(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let music = tmp.join("Music");
    let folder = music.join("Made");
    let (whole, half) = songs(&folder, &tmp);

    // ---- "Do nothing": both are called fake
    let mut cfg = settings(&music);
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the first check", |p| checked(p, 2));
    for s in [&whole, &half] {
        let r = &p.scanner.results[s];
        assert!(r.verdict == Verdict::FakeLossless && r.aac.is_some(), "{s}: {} {:?}", r.verdict, r.reasons);
        assert_eq!(label(&p, s), "Fake lossless");
    }
    p.state.set_liked(&whole, true);
    let list = p.state.create_playlist("Mine", &[whole.clone(), half.clone()], 0.0);
    p.save_state();
    p.on_exit();
    drop(p);

    // ---- "Fix them automatically", while the song plays (again and again: it is short)
    cfg.fix_after_scan = "Fix them automatically".into();
    let (ctx, mut p) = start(&cfg);
    p.set_repeat("song");
    p.play_list(vec![whole.clone()], Some(&whole), "Made");
    let before = std::fs::read(&half).unwrap();
    run_until(&ctx, &mut p, "the fix in the background", |p| p.scanner.autofix.note.is_some());
    let new = whole.replace(".flac", ".m4a");
    run_until(&ctx, &mut p, "the song read again", |p| checked(p, 2) && p.lib.track(&new).is_some());
    let (text, done) = p.scanner.autofix.note.take().unwrap();
    assert_eq!(text, tr!("Fake songs fixed: {n}, failed: {failed}", n = 1, failed = 1));
    assert!(done.lines.iter().any(|l| l.contains("1 file was turned back into AAC")), "{:?}", done.lines);
    assert!(!Path::new(&whole).exists() && p.lib.track(&whole).is_none());
    assert!(label(&p, &new).contains("AAC"), "{}", label(&p, &new));
    assert!(p.state.is_liked(&new) && !p.state.is_liked(&whole));
    assert_eq!(p.state.playlist(&list).unwrap().songs, [new.clone(), half.clone()]);
    // the song playing goes on from the new file, also at another place and from its start again
    assert_eq!(p.playing_path(), new);
    p.engine.seek(6.0);
    run_until(&ctx, &mut p, "the end of the song", |p| p.engine.position().is_some_and(|t| t > 6.2));
    let token = p.now.as_ref().unwrap().token;
    run_until(&ctx, &mut p, "the song again", |p| p.now.as_ref().is_some_and(|n| n.token != token));
    run_until(&ctx, &mut p, "its sound", |p| p.engine.position().is_some_and(|t| (0.2..6.0).contains(&t)));
    assert!(p.playing_path() == new && p.is_playing());
    p.set_repeat("off");
    p.engine.stop();
    // the other one is as it was
    assert_eq!(std::fs::read(&half).unwrap(), before);
    assert_eq!(label(&p, &half), "Fake lossless");
    p.on_exit();
    drop(p);

    // ---- it is not tried again at the next start
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the third check", |p| checked(p, 2));
    assert!(p.scanner.autofix.note.is_none() && p.scanner.fix_win.is_none());

    // ---- the app closes before the player has heard of a song's new name
    p.state.set_liked(&half, true);
    let other = half.replace(".flac", ".m4a");
    std::fs::rename(&half, &other).unwrap();
    realhires::embed::note_renamed(&half, &other);
    p.on_exit();
    drop(p);
    let mut liked = realhires::profiles::load_state().liked;
    liked.sort();
    assert_eq!(liked, [new, other]);
    let _ = std::fs::remove_dir_all(&tmp);
}
