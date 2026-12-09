//! 2.13 (issue #13 item 10): the library shared on the local network, as another copy of
//! the app (or any DLNA player) finds, browses and plays it.  Everything runs on 127.0.0.1;
//! the SSDP search is sent to the server's own port instead of the multicast group.

use std::io::Read;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use realhires::musiclib::Track;
use realhires::netshare::{self, Config, Library, Titles};
use realhires::upnp;

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("netshare213-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn get(url: &str, range: Option<&str>) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
    let mut req = agent.get(url);
    if let Some(r) = range {
        req = req.set("Range", r);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let headers = resp.headers_names().into_iter().map(|h| (h.clone(), resp.header(&h).unwrap_or("").to_string())).collect();
    let mut body = vec![];
    resp.into_reader().read_to_end(&mut body).unwrap();
    (status, headers, body)
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> &'a str {
    h.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).unwrap_or("")
}

#[test]
fn a_shared_library_is_found_browsed_and_played_213() {
    let dir = tmp("share");
    // a real song, so that FFmpeg can play it from the address with a seek
    let wav = dir.join("Song One.wav");
    let made = std::process::Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-ar", "44100", "-ac", "2"])
        .arg(&wav)
        .status()
        .unwrap();
    assert!(made.success());
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let flac = dir.join("Two.flac");
    std::fs::write(&flac, &bytes).unwrap();
    let song = |path: &std::path::Path, title: &str, n: i64, size: i64| Track {
        path: path.to_string_lossy().into_owned(),
        title: title.into(),
        artist: "Band".into(),
        album: "Album & Co".into(),
        track: n,
        duration: 3.0,
        sample_rate: 44100,
        bits: 16,
        channels: 2,
        size,
        ..Default::default()
    };
    let tracks = vec![song(&wav, "One", 1, std::fs::metadata(&wav).unwrap().len() as i64), song(&flac, "Two", 2, bytes.len() as i64)];
    let ssdp_port = free_udp_port();
    let cfg = Config {
        name: "Test PC (Universal Music Player)".into(),
        port: 0,
        ssdp_port,
        announce: false,
        udn: netshare::udn_for("test"),
        covers: Some(dir.join("covers")),
    };
    let server = netshare::Server::start(cfg, Library::new(&tracks, &[], &Titles::default())).unwrap();
    assert!(server.discoverable);

    // found by a search sent to its SSDP port
    let found = upnp::discover(upnp::MEDIA_SERVER, Duration::from_millis(1500), Some(SocketAddr::from(([127, 0, 0, 1], ssdp_port)))).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    let location = &found[0].location;
    assert_eq!(location, &format!("http://127.0.0.1:{}/description.xml", server.port));
    assert!(found[0].usn.starts_with(server.udn()));

    // described as this app's server
    let dev = upnp::describe(location).unwrap();
    assert_eq!(dev.name, "Test PC (Universal Music Player)");
    assert!(dev.is_ours());
    assert_eq!(dev.control, format!("http://127.0.0.1:{}/cds/control", server.port));

    // browsed: the top folders, an album, its songs in order
    let top = upnp::browse(&dev.control, "0").unwrap();
    assert_eq!(top.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Albums", "Artists", "Genres", "Playlists", "All Songs"]);
    let albums = upnp::browse(&dev.control, "albums").unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].title, "Album & Co");
    let songs = upnp::browse(&dev.control, &albums[0].id).unwrap();
    assert_eq!(songs.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
    assert!(songs.iter().all(|s| s.playable()));
    // a page at a time
    let (page, total) = upnp::browse_page(&dev.control, "all", 1, 1).unwrap();
    assert_eq!((page.len(), total), (1, 2));
    // an unknown folder is a UPnP error, said in a sentence
    let err = upnp::browse(&dev.control, "nope").unwrap_err();
    assert!(err.contains("No such object"), "{err}");

    // the song's bytes, whole and in a range
    let (status, h, body) = get(&songs[1].url, None);
    assert_eq!(status, 200);
    assert_eq!(body, bytes);
    assert_eq!(header(&h, "Content-Type"), "audio/flac");
    assert_eq!(header(&h, "Accept-Ranges"), "bytes");
    let (status, h, body) = get(&songs[1].url, Some("bytes=1000-1999"));
    assert_eq!(status, 206);
    assert_eq!(body, bytes[1000..2000]);
    assert_eq!(header(&h, "Content-Range"), format!("bytes 1000-1999/{}", bytes.len()));
    let (status, _, _) = get(&songs[1].url, Some("bytes=999999999-"));
    assert_eq!(status, 416);
    // only songs of the library: no other file can be asked for
    let (status, _, _) = get(&format!("http://127.0.0.1:{}/media/0000000000000000.flac", server.port), None);
    assert_eq!(status, 404);
    let (status, _, _) = get(&format!("http://127.0.0.1:{}/media/..%2F..%2Fsecret", server.port), None);
    assert_eq!(status, 404);

    // FFmpeg plays it from the address, seeking with a range (as the player does)
    let out = realhires::probe::command(realhires::probe::tool("ffmpeg"))
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .args(["-nostdin", "-v", "error", "-ss", "1.5", "-i", &songs[0].url, "-f", "s16le", "-ac", "2", "-"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let frames = out.stdout.len() / 4;
    assert!((frames as i64 - 66150).abs() < 2000, "1.5 s left after the seek, got {frames} frames");

    // a new library is served at once
    let more = vec![tracks[0].clone()];
    server.set_library(Library::new(&more, &[], &Titles::default()));
    assert_eq!(upnp::browse(&dev.control, "all").unwrap().len(), 1);
    let port = server.port;
    server.stop();
    assert!(upnp::describe(&format!("http://127.0.0.1:{port}/description.xml")).is_err(), "stopped");
    let _ = std::fs::remove_dir_all(&dir);
}
