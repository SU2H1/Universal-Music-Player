//! 2.57 (the user's asks of 2026-12-26) in the player, headlessly: the song plays beside its music
//! video, which has no sound until the user wants to hear it, and then the song is silent and the
//! next one waits for the video's end; on other pages the video goes on in a small window; and a
//! song's video may be a file of this computer.  What a page makes of what it is told is tested by
//! `tests/webview_window.rs`, a file's pictures by `videofile.rs`.

use egui::PointerButton;
use realhires::i18n;
use std::time::{Duration, Instant};

use crate::player::{ConfirmAction, Page, Player};
use crate::video31::*;
use crate::videowin::Heard;
use crate::webview::{Follow, Said, Show};

const LINK: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=43s";

fn told(p: &Player) -> Follow {
    p.video_win.as_ref().expect("a video").told.expect("told of the song").0
}

fn says(ctx: &egui::Context, p: &mut Player, said: Said) {
    p.video_win.as_ref().unwrap().tell.send(Heard::Said(said)).unwrap();
    settle(ctx, p);
}

fn playing(ctx: &egui::Context, p: &mut Player) {
    let from = p.engine.position().unwrap_or(0.0);
    run_until(ctx, p, "the song going on", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) > from + 0.2);
}

#[test]
fn the_song_plays_and_its_video_is_heard_only_when_asked_257() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, ctx, mut p, files) = player("video257", &["Alpha", "Bravo", "Charlie"]);
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    let (alpha, bravo) = (&files[0], &files[1]);
    p.set_video_url(alpha, LINK).unwrap();
    p.set_video_url(bravo, LINK).unwrap();
    p.play_list(files.clone(), Some(alpha), "All Songs");
    playing(&ctx, &mut p);

    // ---- the song plays on where it is, and its video goes with it, without a sound
    let (before, token) = (p.engine.position().unwrap(), p.now.as_ref().unwrap().token);
    p.watch_music_video(alpha);
    let (t, _) = settle(&ctx, &mut p);
    assert!(p.is_playing() && !p.engine.is_silent() && p.engine.position().unwrap() >= before);
    assert_eq!(p.now.as_ref().unwrap().token, token, "it did not begin again");
    let f = told(&p);
    assert!(f.playing && f.follow && !f.sound && !f.over && f.start == 43, "{f:?}");
    assert!((f.at - p.engine.position().unwrap()).abs() < 1.5);
    assert_eq!(p.engine.next_path().as_ref(), Some(bravo));

    // ---- Hear the Video: the song goes on in silence, and leaves its device to the video
    click(&ctx, &mut p, at(&t, "Hear the Video").center());
    let (t, _) = settle(&ctx, &mut p);
    assert!(shown(&t, "Hear the Song") && !shown(&t, "Hear the Video"), "{t:?}");
    assert!(p.engine.is_silent() && p.is_playing() && told(&p).sound);
    assert_eq!(p.now.as_ref().unwrap().token, token);
    assert_eq!(p.engine.next_path(), None, "the next song waits for the video's end");
    playing(&ctx, &mut p);
    // moved with the playback bar, paused and played: the video too
    p.seek(12.0);
    settle(&ctx, &mut p);
    assert!(p.engine.is_silent() && (told(&p).at - 12.0).abs() < 1.5);
    p.toggle_play();
    settle(&ctx, &mut p);
    assert!(!told(&p).playing && told(&p).sound);
    p.toggle_play();
    settle(&ctx, &mut p);
    assert!(told(&p).playing);
    // the page's own Pause and Play
    says(&ctx, &mut p, Said::Plays(false));
    assert!(!p.is_playing());
    says(&ctx, &mut p, Said::Plays(true));
    assert!(p.is_playing());
    // the volume is the player's
    p.scanner.cfg.bit_perfect = false;
    p.set_volume(0.5);
    settle(&ctx, &mut p);
    assert!((told(&p).volume - p.engine.gain()).abs() < 1e-6 && told(&p).volume < 0.9);
    p.scanner.cfg.bit_perfect = true;
    settle(&ctx, &mut p);

    // ---- the page's own sound button: the song is heard again
    says(&ctx, &mut p, Said::Sound(false));
    assert!(!p.engine.is_silent() && p.is_playing() && !told(&p).sound);
    assert_eq!(p.engine.next_path().as_ref(), Some(bravo));
    assert_eq!(p.now.as_ref().unwrap().token, token);
    // (then its Pause is only the video's)
    says(&ctx, &mut p, Said::Plays(false));
    assert!(p.is_playing());
    // and on again: the song had the device for itself, so the page begins again and is heard later
    playing(&ctx, &mut p);
    says(&ctx, &mut p, Said::Sound(true));
    assert!(p.engine.is_silent() && !told(&p).sound);
    let (t, _) = settle(&ctx, &mut p);
    assert!(shown(&t, "The video is heard in a few seconds.") && shown(&t, "Hear the Song"), "{t:?}");
    let Show::Page(html) = p.video_win.as_ref().unwrap().shown() else { panic!("YouTube's player") };
    let from: f64 = html.split("start: ").nth(1).and_then(|h| h.split(',').next()).unwrap().parse().unwrap();
    assert!((from - 43.0 - p.engine.position().unwrap()).abs() < 3.0, "{from}");
    p.video_win.as_mut().unwrap().hush = Some(Instant::now());
    let (t, _) = settle(&ctx, &mut p);
    assert!(told(&p).sound && !shown(&t, "The video is heard in a few seconds."));

    // ---- the song ends before the video that is heard: the video goes on to its end, then the
    // next song plays, and is heard
    p.seek(29.0);
    run_until(&ctx, &mut p, "the song's end", |p| p.video_win.as_ref().is_some_and(|w| w.over.is_some()));
    settle(&ctx, &mut p);
    assert!(p.now.as_ref().unwrap().path == *alpha && p.is_playing() && told(&p).over && told(&p).playing);
    p.toggle_play();
    settle(&ctx, &mut p);
    assert!(!told(&p).playing && told(&p).over);
    p.toggle_play();
    says(&ctx, &mut p, Said::Over);
    assert!(p.video_win.is_none() && !p.engine.is_silent());
    assert_eq!(&p.now.as_ref().unwrap().path, bravo);
    playing(&ctx, &mut p);
    // Hear the Song there: the next song at once
    p.watch_music_video(bravo);
    p.hear_video(true);
    p.seek(29.0);
    run_until(&ctx, &mut p, "the song's end", |p| p.video_win.as_ref().is_some_and(|w| w.over.is_some()));
    p.switch_video_sound();
    assert!(p.video_win.is_none() && !p.engine.is_silent() && p.now.as_ref().unwrap().path == files[2]);

    // ---- not heard, nothing waits: the next song follows, with its cover
    p.play_list(files.clone(), Some(alpha), "All Songs");
    playing(&ctx, &mut p);
    p.watch_music_video(alpha);
    p.seek(29.0);
    run_until(&ctx, &mut p, "the next song", |p| p.now.as_ref().is_some_and(|n| n.path == *bravo));
    settle(&ctx, &mut p);
    assert!(p.video_win.is_none() && p.is_playing());

    // ---- closed while it is heard: the song is
    p.watch_music_video(bravo);
    p.hear_video(true);
    playing(&ctx, &mut p);
    p.close_video();
    assert!(!p.engine.is_silent() && p.is_playing());
    // a video chosen in the window of a search is heard too
    p.state.video_urls.clear();
    p.watch_music_video(bravo);
    p.video_win.as_mut().unwrap().url = LINK.into();
    let (t, _) = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Hear the Video").center());
    settle(&ctx, &mut p);
    assert!(p.engine.is_silent() && told(&p).sound && told(&p).start == 43);
    // (another song: nothing to do with it any more)
    p.next();
    assert!(p.video_win.is_none() && !p.engine.is_silent());

    i18n::set_thread_language("日本語");
    for s in ["Hear the Video", "Hear the Song", "The video is heard in a few seconds."] {
        assert_ne!(i18n::tr(s), s);
    }
    done(tmp, p);
}

#[test]
fn the_video_goes_on_while_another_page_is_shown_257() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, ctx, mut p, files) = player("corner257", &["Alpha", "Bravo"]);
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    let alpha = &files[0];
    p.set_video_url(alpha, LINK).unwrap();
    p.play_list(files.clone(), Some(alpha), "All Songs");
    playing(&ctx, &mut p);
    p.watch_music_video(alpha);
    let (_, large) = settle(&ctx, &mut p);
    let large = large.unwrap();
    assert!(!p.video_win.as_ref().unwrap().corner);

    // ---- in a small window, on every page
    for page in [Page::AllSongs, Page::Library, Page::Settings, Page::Quality] {
        p.go(page.clone());
        let (t, place) = settle(&ctx, &mut p);
        let place = place.unwrap_or_else(|| panic!("no place on {page:?}"));
        assert!(window().contains_rect(place) && place.width() < large.width(), "{place:?}");
        assert!(place.height() >= 200.0 && (place.width() / place.height() - 16.0 / 9.0).abs() < 0.03, "{place:?}");
        assert!(shown(&t, "Music Video") && shown(&t, "Alpha — Band") && shown(&t, "Hear the Video"), "{t:?}");
        let w = p.video_win.as_ref().unwrap();
        assert!(w.corner && !w.covered && told(&p).playing && p.is_playing());
    }
    // heard there as well; Esc is the page's, not the video's
    let (t, _) = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Hear the Video").center());
    settle(&ctx, &mut p);
    assert!(p.engine.is_silent() && told(&p).sound);
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    escape(&ctx, &mut p);
    settle(&ctx, &mut p);
    assert!(p.video_win.is_some() && p.engine.is_silent() && told(&p).sound && told(&p).playing);

    // ---- out of sight altogether: it pauses, and the song is heard; then as before
    p.set_profiles_on(true);
    p.profiles.picker = true;
    let (_, place) = settle(&ctx, &mut p);
    assert!(place.is_none() && !told(&p).playing && !told(&p).sound && !p.engine.is_silent() && p.is_playing());
    p.profiles.picker = false;
    settle(&ctx, &mut p);
    assert!(told(&p).playing && told(&p).sound && p.engine.is_silent());

    // ---- back on Now Playing: in place of the cover
    p.go(Page::NowPlaying);
    let (_, place) = settle(&ctx, &mut p);
    assert!(!p.video_win.as_ref().unwrap().corner && place == Some(large));
    done(tmp, p);
}

/// The shape `video` of an add-on's stage (`docs/components.md`), as the Karaoke add-on uses it.
#[test]
fn an_add_ons_stage_has_the_songs_video_257() {
    use crate::addons27::isolate;
    use realhires::addons::{self as a, Status};
    use realhires::addonstage::Shape;
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-stagevideo-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    let music = tmp.join("Music");
    let (dawn, noon) = (crate::decks242::song(&music, "Morning", 1, "Dawn"), crate::decks242::song(&music, "Morning", 2, "Noon"));
    let cfg = realhires::settings::Settings { library_folders: vec![music.to_string_lossy().into_owned()], analyse_moods: false, ..Default::default() };
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    let manifest = a::probe_here(&built["stage"]).unwrap();
    p.addons.list.install(&built["stage"], manifest).unwrap();
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.stage") == Status::Running);
    let says = |p: &Player, what: &str| {
        let Some(stage) = p.addons.stage.as_ref().and_then(|s| s.shown.as_ref()) else { return false };
        stage.shapes.iter().any(|s| matches!(s, Shape::Text { text, .. } if text.contains(what)))
    };

    // ---- a song without a video, then one with an address, which the stage shows without a sound
    p.set_video_url(&dawn, LINK).unwrap();
    p.play_list(vec![dawn.clone(), noon.clone()], Some(&noon), "Songs");
    p.open_addon_stage("test.stage");
    run_until(&ctx, &mut p, "Noon on the stage", |p| says(p, "Noon is playing"));
    assert!(p.video_win.is_none() && !says(&p, "video"));
    p.play_path(&dawn);
    run_until(&ctx, &mut p, "Dawn's video", |p| says(p, "Dawn is playing") && says(p, "video loading"));
    let w = p.video_win.as_ref().unwrap();
    assert!(w.staged && !w.corner && w.path == dawn && !told(&p).sound && told(&p).playing && told(&p).start == 43);
    w.tell.send(Heard::Said(Said::Shown)).unwrap();
    w.tell.send(Heard::Said(Said::Sound(true))).unwrap(); // (its own sound button)
    run_until(&ctx, &mut p, "the video", |p| says(p, "video shown"));
    assert!(!p.engine.is_silent() && !told(&p).sound && p.is_playing());
    p.engine.pause();
    run_until(&ctx, &mut p, "its pause", |p| !told(p).playing);

    // ---- it goes with the stage, and with its song
    let leave = |p: &mut Player| {
        let (t, _) = settle(&ctx, p);
        click(&ctx, p, at(&t, "Leave").center());
        run_until(&ctx, p, "the stage closed", |p| p.addons.stage.is_none());
        settle(&ctx, p);
    };
    leave(&mut p);
    assert!(p.video_win.is_none());

    // ---- one that the user watches (and hears) is on the stage for a while, and back afterwards
    p.watch_music_video(&dawn);
    p.hear_video(true);
    settle(&ctx, &mut p);
    assert!(p.engine.is_silent());
    p.open_addon_stage("test.stage");
    run_until(&ctx, &mut p, "it on the stage", |p| says(p, "video loading") && !p.engine.is_silent());
    assert!(!p.video_win.as_ref().unwrap().staged);
    leave(&mut p);
    assert!(p.video_in_cover(&dawn) && p.is_playing() && p.page == Page::NowPlaying);

    // ---- its own file is for the add-on to draw
    p.close_video();
    p.set_video_file(&dawn, Some("/videos/dawn.mp4"));
    p.open_addon_stage("test.stage");
    run_until(&ctx, &mut p, "Dawn", |p| says(p, "Dawn is"));
    settle(&ctx, &mut p);
    assert!(p.video_win.is_none() && !says(&p, "video"));
    p.close_addon_stage();
    done(tmp, p);
}

/// A video of `seconds` with a tone (`sound`) or without one.
fn film(dir: &std::path::Path, name: &str, seconds: u32, sound: bool) -> String {
    let out = dir.join(name).to_string_lossy().into_owned();
    let picture = format!("testsrc=size=160x120:rate=10:duration={seconds}");
    let tone = format!("sine=sample_rate=48000:duration={seconds}");
    let mut args = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &picture];
    if sound {
        args.extend(["-f", "lavfi", "-i", &tone, "-c:a", "flac"]);
    }
    args.extend(["-c:v", "mpeg4", &out]);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

#[test]
fn a_video_file_is_a_songs_video_257() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, ctx, mut p, files) = player("file257", &["Alpha", "Bravo"]);
    let alpha = &files[0];
    let (short, silent) = (film(&tmp, "曲 (4K).mkv", 4, true), film(&tmp, "silent.mkv", 4, false));

    // ---- the entries: a right-click on Watch Music Video, and the song menus
    p.play_list(files.clone(), Some(alpha), "All Songs");
    p.go(Page::NowPlaying);
    playing(&ctx, &mut p);
    let menu = |p: &mut Player| {
        let (button, _) = p.np_hits.video.unwrap();
        let pos = button.center();
        run(&ctx, p, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            run(&ctx, p, vec![egui::Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Default::default() }]);
        }
        settle(&ctx, p).0
    };
    settle(&ctx, &mut p);
    let t = menu(&mut p);
    assert!(shown(&t, "Music Video Address…") && shown(&t, "Music Video File…") && !shown(&t, "Remove the Video File"), "{t:?}");
    escape(&ctx, &mut p);
    settle(&ctx, &mut p);

    // ---- the file is shown rather than the address, also where the system has no web view (Linux)
    p.set_video_url(alpha, LINK).unwrap();
    p.set_video_file(alpha, Some(&short));
    assert_eq!(p.video_file(alpha).as_ref(), Some(&short));
    assert_eq!(realhires::playerstate::load(None).video_files.get(alpha), Some(&short), "kept");
    p.watch_music_video(alpha);
    let (t, place) = settle(&ctx, &mut p);
    let w = p.video_win.as_ref().unwrap();
    assert!(p.video_in_cover(alpha) && w.file.is_some() && w.url == short);
    assert!(shown(&t, "Hear the Video") && shown(&t, "Back to the Cover") && !shown(&t, "Open in Browser"), "{t:?}");
    run_until(&ctx, &mut p, "the file's shape", |p| p.video_win.as_ref().unwrap().file.as_ref().unwrap().shape().is_some());
    let place = settle(&ctx, &mut p).1.or(place).unwrap();
    assert!((place.width() / place.height() - 4.0 / 3.0).abs() < 0.03, "as the file is: {place:?}");
    assert!(p.is_playing() && !p.engine.is_silent() && p.video_win.as_ref().unwrap().voice.is_none());

    // ---- its sound: the song is silent, and the file, shorter than it, begins again
    p.seek(9.0);
    p.hear_video(true);
    run_until(&ctx, &mut p, "the file's sound", |p| p.video_win.as_ref().unwrap().voice.as_ref().is_some_and(|v| v.position().unwrap_or(0.0) > 1.2));
    assert!(p.engine.is_silent() && p.is_playing());
    let off = |p: &Player| {
        let (song, own) = (p.engine.position().unwrap() % 4.0, p.video_win.as_ref().unwrap().voice.as_ref().unwrap().position().unwrap());
        let d = (song - own).abs();
        d.min(4.0 - d)
    };
    assert!(off(&p) < 0.9, "{}", off(&p));
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(off(&p) < 0.9 && p.engine.position().unwrap() > 13.0, "{}", off(&p));
    // the song ends: the file goes on to its end, then the next song
    p.seek(29.0);
    run_until(&ctx, &mut p, "the song's end", |p| p.video_win.as_ref().is_some_and(|w| w.over.is_some()));
    run_until(&ctx, &mut p, "the file's end", |p| p.now.as_ref().is_some_and(|n| n.path == files[1]));
    assert!(p.video_win.is_none() && !p.engine.is_silent());

    // ---- a file without a sound says so, and the song is heard
    p.set_video_file(alpha, Some(&silent));
    p.watch_music_video(alpha);
    p.hear_video(true);
    run_until(&ctx, &mut p, "the note", |p| p.lcd_note.as_ref().is_some_and(|n| n.0 == "This video file has no sound."));
    assert!(!p.engine.is_silent() && !p.video_win.as_ref().unwrap().sound && p.is_playing());

    // ---- taken away: the address again (here for the browser, so the cover is back)
    let t = menu(&mut p);
    click(&ctx, &mut p, at(&t, "Remove the Video File").center());
    assert!(p.video_file(alpha).is_none() && p.video_win.is_none());
    assert_eq!(p.music_video_url(alpha).as_deref(), Some(LINK));
    // an address given after a file is the one meant
    p.set_video_file(alpha, Some(&short));
    p.set_video_url(alpha, LINK).unwrap();
    assert!(p.video_file(alpha).is_none());

    // ---- a file that is gone says so
    p.set_video_file(alpha, Some(&short));
    crate::videofile::tests::remove(std::path::Path::new(&short));
    p.watch_music_video(alpha);
    assert!(p.video_win.is_none());
    assert!(matches!(&p.confirm, Some(ConfirmAction::Notice { text, .. }) if text.contains(&short)));
    p.confirm = None;

    i18n::set_thread_language("日本語");
    for s in ["Music Video File…", "Remove the Video File", "This video file has no sound.", "Right-click: this song's own video"] {
        assert_ne!(i18n::tr(s), s);
    }
    done(tmp, p);
}
