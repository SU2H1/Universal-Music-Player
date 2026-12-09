//! 2.13 (issue #13 item 10, second batch): a network player, on 127.0.0.1.  `FakePlayer`
//! (core `netplay`) answers a search sent to its own SSDP port; `find_players()` finds and
//! describes it, and `NetPlayer` gives it a song served by a media-only `netshare::Server`
//! (which serves only the songs offered, and has no description to browse), plays, pauses,
//! seeks, sets the volume, reads its state and position, and stops.

use std::process::Command;
use std::time::{Duration, Instant};

use realhires::musiclib::Track;
use realhires::netplay::{self, FakePlayer};
use realhires::{netshare, upnp};

fn wait(what: &str, done: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !done() {
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_network_player_is_found_given_a_song_and_driven_213() {
    let tmp = std::env::temp_dir().join(format!("rhr-netplay213-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let song = tmp.join("Kitchen Song.flac").to_string_lossy().into_owned();
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=3", "-metadata", "title=Kitchen Song", &song])
        .status()
        .unwrap()
        .success());

    // ---- found and described
    let fake = FakePlayer::start("Kitchen Speaker", "http-get:*:audio/flac:*");
    let players = netplay::find_players(Duration::from_millis(800), Some(fake.ssdp)).unwrap();
    assert_eq!(players.len(), 1);
    let p = players[0].clone();
    assert_eq!((p.name.as_str(), p.model.as_str()), ("Kitchen Speaker", "Fake Speaker"));
    assert!(p.transport.ends_with("/avt/control") && p.rendering.ends_with("/rc/control") && p.connection.ends_with("/cm/control"));
    assert_eq!(p.sink(), ["http-get:*:audio/flac:*"]);
    assert!(netplay::accepts(&p.sink(), "audio/flac") && !netplay::accepts(&p.sink(), "audio/aiff"));

    // ---- the media server serves only what is offered, by a code
    let media = netshare::Server::media_only(Some(tmp.join("covers"))).unwrap();
    assert!(media.is_media_only() && !media.discoverable);
    let base = format!("http://127.0.0.1:{}", media.port);
    assert!(upnp::describe(&format!("{base}/description.xml")).is_err(), "nothing to browse");
    let (path, _cover) = media.offer(&song);
    assert!(path.starts_with("/media/") && path.ends_with(".flac") && !path.contains("Kitchen"), "{path}");
    let url = format!("{base}{path}");
    let t = Track { path: song.clone(), title: "Kitchen Song".into(), duration: 3.0, ..Default::default() };
    let meta = upnp::didl(&[upnp::didl_item(&netshare::track_entry(&t, &netshare::song_hash(&song), "0", &base))]);

    // ---- given the song, played, paused, sought, its volume set, stopped
    p.load(&url, &meta).unwrap();
    let s = fake.state();
    assert_eq!(s.uri, url);
    assert!(s.fetched[&url] > 1000, "it read the song from the media server");
    assert_eq!(s.duration, 3.0, "and its length from the metadata");
    p.play().unwrap();
    wait("its position to move", || p.status().unwrap().position > 0.3);
    let st = p.status().unwrap();
    assert!(st.playing() && st.uri == url && (st.duration - 3.0).abs() < 0.01, "{st:?}");
    p.pause().unwrap();
    let st = p.status().unwrap();
    assert!(st.paused());
    std::thread::sleep(Duration::from_millis(300));
    assert!((p.status().unwrap().position - st.position).abs() < 0.01, "paused, the position stands");
    p.seek(2.0).unwrap();
    assert_eq!(fake.state().actions.last().map(String::as_str), Some("Seek 0:00:02"));
    p.play().unwrap();
    p.set_volume(35).unwrap();
    assert_eq!(fake.state().volume, 35);
    wait("the song to end there", || p.status().unwrap().stopped());
    p.stop().unwrap();
    assert_eq!(
        fake.state().actions.iter().map(|a| a.split(' ').next().unwrap().to_string()).collect::<Vec<_>>(),
        ["SetAVTransportURI", "Play", "Pause", "Seek", "Play", "SetVolume", "Stop"]
    );

    // ---- a song that is not served is refused by the player, with its reason
    let err = p.load(&format!("{base}/media/0000000000000000.flac"), &meta).unwrap_err();
    assert!(err.contains("Resource not found"), "{err}");
    drop(media);
    drop(fake);
    let _ = std::fs::remove_dir_all(&tmp);
}
