//! 2.55.1 / Android 1.9.1: the lyrics of a computer's songs on the phone (the tests, Rust app
//! only), the user's report of 2026-12-26 "Cant swipe for lyrics though" with a picture of the
//! full-screen player and its ⋯ menu; headlessly in the window of a phone (412 x 915 points),
//! with the computer of `phonelibrary253.rs`.
//!
//! * A swipe up on the full-screen player shows the lyrics that stand next to the song on the
//!   computer; those of the next song are there before it begins; lyrics saved on the computer
//!   later are found when the song begins again.
//! * The ⋯ menu of the full-screen player does not begin with a line over nothing; since Android
//!   1.9.2 (the user's picture "This is still a issue though") it leads to the album and the
//!   artist, before the sentence that was alone in it.

use egui::vec2;
use realhires::connlib::Data;
use realhires::i18n;
use realhires::lyrics::{sidecar, Status};
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Offer};

use crate::phonelibrary253::{at, free_udp_port, isolate, pair, phone, run_until, serve, settle, shows, song, tap, W};
use crate::phonetouch9::swipe;
use crate::player::{Page, Player, ShownLyrics};

/// How high the straight lines from left to right of a frame are.
fn lines_across(ctx: &egui::Context, p: &mut Player) -> Vec<f32> {
    fn walk(shape: &egui::Shape, out: &mut Vec<f32>) {
        match shape {
            egui::Shape::LineSegment { points: [a, b], .. } if a.y == b.y && (a.x - b.x).abs() > 80.0 => out.push(a.y),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(W, 915.0))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

#[test]
fn a_computers_songs_show_their_lyrics_on_a_phone_2551() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connlyrics2551-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three", "Four"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 60)).collect();
    std::fs::write(sidecar(&songs[0].path, ".lrc"), "[00:00.50]The first line\n[00:59.00]The last line\n").unwrap();
    std::fs::write(sidecar(&songs[1].path, ".txt"), "Words without times\n").unwrap();
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("lyrics-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&songs, &[], &Titles::default()),
    )
    .unwrap();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&songs));
    hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&PlayerState::default()), history: None, ..Default::default() }));
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();

    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected() && p.lib.tracks.len() == 4);
    let far: Vec<String> = ["One", "Two", "Three", "Four"].iter().map(|t| p.lib.tracks.iter().find(|x| x.title == *t).unwrap().path.clone()).collect();

    // ---- the song's lyrics, by a swipe up on the picture of the full-screen player
    p.play_list(far.clone(), Some(&far[0]), "Desk Album");
    run_until(&ctx, &mut p, "the lyrics of One", |p| p.lyrics_of_now().is_some());
    assert_eq!(p.lyrics_of_now(), Some(ShownLyrics::Synced(vec![(500, "The first line".into()), (59000, "The last line".into())])));
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let cover = p.full_screen.as_ref().and_then(|f| f.hits.cover).expect("the cover").center();
    swipe(&ctx, &mut p, cover, cover - vec2(0.0, 250.0), 8);
    assert!(p.full_screen.as_ref().is_some_and(|f| f.lyrics), "a swipe up shows the lyrics");
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "The last line"), "{t:?}");

    // ---- the next song's are there when it begins
    run_until(&ctx, &mut p, "the lyrics of Two", |p| p.connlib.lyrics.of(&far[1]).is_some());
    p.next();
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(far[1].clone()));
    assert_eq!(p.lyrics_of_now(), Some(ShownLyrics::Plain("Words without times\n".into())), "at once");

    // ---- a song without lyrics has none; saved on the computer, they come with its next play
    p.next();
    run_until(&ctx, &mut p, "the song after Three", |p| p.connlib.lyrics.asked(&far[2]) && p.connlib.lyrics.asked(&far[3]));
    assert_eq!(p.lyrics_of_now(), None);
    std::fs::write(sidecar(&songs[2].path, ".lrc"), "[00:00.00]Saved meanwhile\n").unwrap();
    p.next();
    settle(&ctx, &mut p);
    p.play_list(far.clone(), Some(&far[2]), "Desk Album");
    run_until(&ctx, &mut p, "the new lyrics", |p| p.lyrics_of_now().is_some());
    assert_eq!(p.connlib.lyrics.of(&far[2]).map(|l| l.0), Some(Status::Synced));

    // ---- the ⋯ menu: Pin to Home, the song's album and artist, what leaves its files alone
    //      (Android 1.12), then where the rest is changed; no line at its top
    p.full_screen.as_mut().unwrap().lyrics = false;
    settle(&ctx, &mut p);
    let more = p.full_screen.as_ref().and_then(|f| f.hits.buttons.iter().find(|b| b.0 == "more")).expect("⋯").1.center();
    tap(&ctx, &mut p, more);
    let (t, lines) = (settle(&ctx, &mut p), lines_across(&ctx, &mut p));
    let said = "Tags, lyrics and covers are edited on Office PC.";
    assert!(shows(&t, said) && shows(&t, "Properties…") && !shows(&t, "Delete Song…"), "{t:?}");
    let (first, album, artist) = (at(&t, "Pin to Home"), at(&t, "Go to the album"), at(&t, "Go to the artist"));
    assert!(first.bottom() <= album.top() && album.bottom() <= artist.top() && artist.bottom() < at(&t, said).top(), "{t:?}");
    assert!(!lines.iter().any(|y| (first.top() - 40.0..first.top()).contains(y)), "a line at the menu's top: {lines:?}, {first:?}");
    tap(&ctx, &mut p, artist.center());
    settle(&ctx, &mut p);
    assert!(p.full_screen.is_none() && matches!(&p.page, Page::Group("artists", _)), "{:?}", p.page);
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Go to the album").center());
    settle(&ctx, &mut p);
    assert!(p.full_screen.is_none() && matches!(&p.page, Page::Album(_)), "{:?}", p.page);

    // ---- back in the phone's own library nothing of it is kept
    p.disconnect_library();
    settle(&ctx, &mut p);
    assert!(!p.connlib.lyrics.asked(&far[0]));
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}
