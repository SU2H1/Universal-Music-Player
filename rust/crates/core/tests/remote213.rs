//! 2.13 (issue #13 item 10, third batch): the paired remote between copies of the app, on
//! 127.0.0.1.  A `remote::Server` with its `Hub` stands for the controlled player: it is found
//! by a search sent to its own SSDP port and by the address of its shared library, refuses a
//! wrong code and every request without a token, pairs with the code it shows, answers its
//! status and searches (codes, never paths), passes the commands on in order, serves covers,
//! drops a code after five wrong tries, and stops answering a device whose pairing was removed.

use std::process::Command;
use std::time::Duration;

use realhires::musiclib::Track;
use realhires::remote::{self, Command as Cmd, Hub, Song, Status};
use realhires::{netshare, upnp};

fn song(dir: &std::path::Path, n: i64, title: &str) -> Track {
    let path = dir.join(format!("0{n} {title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=2", 300 + 50 * n);
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-metadata", &format!("title={title}"), &path])
        .status()
        .unwrap()
        .success());
    Track { path, title: title.into(), artist: "Desk Band".into(), album: "Desk Album".into(), track: n, duration: 2.0, ..Default::default() }
}

#[test]
fn a_copy_is_paired_with_a_code_and_controlled_213() {
    let tmp = std::env::temp_dir().join(format!("rhr-remote213-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let album = tmp.join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    let tracks = vec![song(&album, 2, "Two"), song(&album, 1, "One"), song(&album, 3, "Three")];
    // a folder picture, so the album has a cover
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", &album.join("folder.png").to_string_lossy()])
        .status()
        .unwrap()
        .success());

    // ---- the controlled player
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    hub.set_status(Status {
        song: Some(Song::of(&tracks[1])),
        playing: true,
        position: 0.5,
        volume: 0.8,
        up_next: vec![Song::of(&tracks[0]), Song::of(&tracks[2])],
        up_next_count: 2,
        ..Default::default()
    });
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("remote-test"), covers: Some(tmp.join("covers")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    assert!(server.discoverable);

    // ---- found by a search, and by the address of the library it shares
    let target = std::net::SocketAddr::from(([127, 0, 0, 1], ssdp));
    let (players, _) = remote::find_players(&[], Duration::from_millis(800), Some(target));
    assert_eq!(players.len(), 1, "{players:?}");
    let p = players[0].clone();
    assert_eq!(p.name, "Office PC (Universal Music Player)");
    assert_eq!(p.udn, netshare::udn_for("remote-test"));
    let base = format!("http://127.0.0.1:{}", server.port);
    assert_eq!(p.base, base);
    assert_eq!(remote::player_location_of("http://192.168.1.5:52100/description.xml").as_deref(), Some("http://192.168.1.5:52101/description.xml"));
    let place = format!("{base}/description.xml");
    let (by_address, answered) = remote::find_players(&[place.clone()], Duration::from_millis(100), Some(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
    assert_eq!(by_address.len(), 1);
    assert_eq!(answered, [place.clone()], "the address answered as a player");
    // a media server is not a player that can be controlled
    assert!(upnp::describe(&place).is_ok_and(|d| d.control.is_empty()), "no library to browse there");

    // ---- nothing without a token; no code, a wrong code, the right one
    assert_eq!(remote::status(&base, &"0".repeat(64)).unwrap_err(), remote::NOT_PAIRED);
    assert_eq!(remote::search(&base, "", "desk").unwrap_err(), remote::NOT_PAIRED);
    assert_eq!(remote::pair(&base, "123456", "Studio Mac", "uuid:mac").unwrap_err(), remote::NO_CODE);
    let code = hub.new_code();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    assert_eq!(remote::pair(&base, wrong, "Studio Mac", "uuid:mac").unwrap_err(), remote::WRONG_CODE);
    let (token, name, id) = remote::pair(&base, &code, "Studio Mac", "uuid:mac").unwrap();
    assert_eq!((name.as_str(), id.as_str()), ("Office PC (Universal Music Player)", server.udn()));
    assert!(matches!(hub.take_events().as_slice(), [remote::Event::Paired(x)] if x.name == "Studio Mac" && x.id == "uuid:mac"));
    assert_eq!(remote::pair(&base, &code, "Laptop", "uuid:laptop").unwrap_err(), remote::NO_CODE, "a code pairs once");

    // ---- its status and its library, by codes
    let s = remote::status(&base, &token).unwrap();
    assert_eq!(s.name, "Office PC (Universal Music Player)");
    assert_eq!(s.song.as_ref().map(|x| x.title.as_str()), Some("One"));
    assert!(s.playing && s.position == 0.5 && s.volume == 0.8);
    assert_eq!(s.up_next.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Two", "Three"]);
    let found = remote::search(&base, &token, "desk thr").unwrap();
    assert_eq!(found.songs.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Three"]);
    let found = remote::search(&base, &token, "Desk Album").unwrap();
    assert_eq!(found.albums.len(), 1);
    let codes = found.albums[0].codes.clone();
    assert_eq!(codes.len(), 3);
    assert_eq!(hub.paths_of(&codes), [tracks[1].path.clone(), tracks[0].path.clone(), tracks[2].path.clone()], "in track order");
    assert!(found.albums[0].codes.iter().chain(found.songs.iter().map(|s| &s.code)).all(|c| !c.contains("Desk") && !c.contains('/') && !c.contains('\\')));
    let png = remote::cover(&base, &token, &codes[0]).unwrap();
    assert!(png.starts_with(b"\x89PNG"), "a cover");
    assert!(remote::cover(&base, &token, "abcdef").unwrap().is_empty(), "no cover for an unknown song");

    // ---- commands arrive in order; unknown songs are refused
    let sent = [
        Cmd::PlayPause,
        Cmd::Next,
        Cmd::Seek(1.25),
        Cmd::Volume(0.3),
        Cmd::Play { codes: codes.clone(), start: 1, name: "Desk Album".into() },
        Cmd::PlayNext(vec![codes[2].clone()]),
        Cmd::AddToQueue(vec![codes[0].clone()]),
        Cmd::Jump(1),
        Cmd::Remove(0),
        Cmd::Previous,
    ];
    for c in &sent {
        remote::command(&base, &token, c).unwrap();
    }
    assert_eq!(hub.take_commands(), sent);
    assert_eq!(remote::command(&base, &token, &Cmd::PlayNext(vec!["abcdef".into()])).unwrap_err(), remote::NO_SUCH_SONG);
    assert!(hub.take_commands().is_empty());

    // ---- five wrong codes drop the code
    let code = hub.new_code();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..remote::MAX_TRIES {
        assert_eq!(remote::pair(&base, wrong, "Laptop", "uuid:laptop").unwrap_err(), remote::WRONG_CODE);
    }
    assert_eq!(remote::pair(&base, &code, "Laptop", "uuid:laptop").unwrap_err(), remote::NO_CODE);
    assert!(hub.take_events().contains(&remote::Event::CodeDropped));

    // ---- a pairing removed there: the token no longer works
    hub.forget("uuid:mac");
    assert_eq!(remote::status(&base, &token).unwrap_err(), remote::NOT_PAIRED);
    assert_eq!(remote::command(&base, &token, &Cmd::Next).unwrap_err(), remote::NOT_PAIRED);
    assert!(hub.take_commands().is_empty());

    // ---- stopped: it no longer answers
    server.stop();
    assert!(remote::describe(&place).is_err());
    let _ = std::fs::remove_dir_all(&tmp);
}
