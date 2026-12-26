//! 2.57: a video behind an add-on's stage that goes along with the song (the test; `videofile.rs`
//! and `addonstage.rs`), headlessly with the test add-on "Test Relay": it is where the song is, also
//! after a jump past the video's own end, stands while the song is paused, and is gone with
//! the stage; a file that cannot be read leaves the song's cover there.

use realhires::i18n;

use crate::addons256::{player, quoted, says};
use crate::addons27::{run_until, settle};
use crate::player::Player;
use crate::videofile::tests::film;

/// The song's second of the picture shown behind the stage.
fn shown(p: &Player) -> Option<f64> {
    p.addons.stage.as_ref()?.film.as_ref()?.second
}

#[test]
fn a_video_behind_a_stage_goes_along_with_the_song_257() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-stagevideo257-{}", std::process::id()));
    let Some((ctx, mut p, songs)) = player(&tmp) else { return };
    let (ctx, p) = (&ctx, &mut p);
    let video = film("stage.mkv", 6.0, &[]);
    let back = |file: &str, more: &str| format!(r#"{{"stage": {{"bar": false, "background": {{"file": {}{more}, "dim": 0.2}}}}}}"#, quoted(file));
    let file = video.to_str().unwrap();

    says(ctx, p, r#"{"stage": true}"#);
    says(ctx, p, &back(file, r#", "follow": true"#));
    p.play_list(vec![songs[0].clone()], None, "Songs");
    let near = |p: &Player| shown(p).zip(p.engine.position()).is_some_and(|(video, song)| (video - song).abs() < 0.2);
    run_until(ctx, p, "the video where the song is", |p| p.engine.position().is_some_and(|s| s > 0.5) && near(p));
    // (the third second of the video, the second time round)
    p.engine.seek(9.0);
    run_until(ctx, p, "the video after a jump", |p| p.engine.position().is_some_and(|s| s > 9.2) && near(p));
    p.engine.pause();
    p.engine.seek(4.0);
    run_until(ctx, p, "the picture of the song at rest", |p| shown(p).is_some_and(|s| (s - 4.0).abs() < 0.05));
    settle(ctx, p);
    assert!(shown(p).is_some_and(|s| (s - 4.0).abs() < 0.05));

    // ---- a video that goes at its own speed, as before 2.57, and one that is none
    says(ctx, p, &back(file, ""));
    assert!(p.addons.stage.as_ref().is_some_and(|s| s.film.is_none()));
    let broken = tmp.join("broken.mp4");
    std::fs::write(&broken, "no video").unwrap();
    says(ctx, p, &back(broken.to_str().unwrap(), r#", "follow": true"#));
    run_until(ctx, p, "the cover instead", |p| p.addons.stage.as_ref().is_some_and(|s| s.film.is_none()));
    p.close_addon_stage();
    p.engine.stop();
    i18n::set_thread_language("en");
    std::fs::remove_file(&video).unwrap();
}
