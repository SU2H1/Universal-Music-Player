//! 2.43: songs, playlists, lyrics files, likes and dislikes copied to a phone, on 127.0.0.1.
//! A `remote::Server` whose hub's inbox is open stands for the phone.  It is found as one that
//! receives songs, refuses everything unpaired or while it does not receive, says what it has,
//! saves the songs that were missing (byte for byte, below its folder, never over a file), and
//! hands the playlists and marks on by their paths there.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use realhires::musiclib::Track;
use realhires::remote::{self, Hub};
use realhires::transfer::{self, Arrival, Order, Receive, Step};
use realhires::{lyrics, netshare};

struct Phone {
    hub: std::sync::Arc<Hub>,
    server: remote::Server,
    base: String,
    token: String,
    music: PathBuf,
    root: PathBuf,
}

fn song(dir: &Path, rel: &str, title: &str, n: i64, bytes: usize) -> Track {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data: Vec<u8> = (0..bytes).map(|i| ((i * 31 + n as usize * 7) % 251) as u8).collect();
    std::fs::write(&path, data).unwrap();
    Track {
        path: path.to_string_lossy().into_owned(),
        title: title.into(),
        artist: "Desk Band".into(),
        album: "Desk Album".into(),
        track: n,
        duration: 100.0 + n as f64,
        size: bytes as i64,
        ..Default::default()
    }
}

fn phone(name: &str) -> Phone {
    let root = std::env::temp_dir().join(format!("rhr-transfer243-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let music = root.join("phone").join("Music");
    let hub = Hub::new("Pixel", vec![]);
    hub.set_control(false);
    let cfg = remote::Config { port: 0, ssdp_port: 0, announce: false, udn: netshare::udn_for(name), covers: Some(root.join("covers")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let (token, _, _) = remote::pair(&base, &hub.new_code(), "Office PC", "uuid:pc").unwrap();
    Phone { hub, server, base, token, music, root }
}

fn receive(p: &Phone) -> Receive {
    Receive { folder: p.music.clone(), extensions: [".flac".to_string(), ".mp3".into()].into(), ..Default::default() }
}

fn files(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            } else {
                out.push(e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn only_missing_songs_are_copied_with_playlists_lyrics_and_marks() {
    let p = phone("copy");
    let place = format!("{}/description.xml", p.base);
    let nowhere = Some(std::net::SocketAddr::from(([127, 0, 0, 1], 9)));
    let find = || {
        let players = remote::find_players(&[place.clone()], Duration::from_millis(100), nowhere).0;
        players.into_iter().filter(|p| p.receives).collect::<Vec<_>>()
    };

    // ---- it does not receive yet; unpaired computers are told nothing
    assert!(find().is_empty());
    assert_eq!(transfer::inventory(&p.base, &p.token).unwrap_err(), transfer::NOT_RECEIVING);
    p.hub.inbox().set(Some(receive(&p)));
    assert_eq!(transfer::inventory(&p.base, &"0".repeat(64)).unwrap_err(), remote::NOT_PAIRED);
    let found = find();
    assert_eq!(found.len(), 1);
    assert!(found[0].receives && !found[0].plays, "a phone, not a player to control");

    // ---- the computer's songs; the phone has the second one, in another folder and format
    let pc = p.root.join("pc");
    let one = song(&pc, "Desk Band/Desk Album/01 One.flac", "One", 1, 700_000);
    let two = song(&pc, "Desk Band/Desk Album/02 Two.flac", "Two", 2, 5000);
    let three = song(&pc, "Desk Band/Desk Album/03 夜?.flac".replace('?', if cfg!(windows) { "" } else { "?" }).as_str(), "夜", 3, 6000);
    std::fs::write(lyrics::sidecar(&one.path, ".lrc"), "[00:01.00]one\n").unwrap();
    std::fs::write(lyrics::sidecar(&two.path, ".lrc"), "[00:01.00]two\n").unwrap();
    std::fs::write(lyrics::sidecar(&two.path, ".txt"), "two\n").unwrap();
    let there = Track { size: 900, ..song(&p.music, "old/two.mp3", "Two", 2, 900) };
    p.hub.set_songs(remote::Songs::new(std::slice::from_ref(&there)));
    p.hub.inbox().set(Some(Receive {
        playlists: vec![("Phone's own".into(), vec![there.path.clone()])],
        disliked: vec![there.path.clone()],
        ..receive(&p)
    }));

    let mine = [one.clone(), two.clone(), three.clone()];
    let inv = transfer::inventory(&p.base, &p.token).unwrap();
    assert_eq!((inv.name.as_str(), inv.songs.len()), ("Pixel", 1));
    assert_eq!(inv.playlists, [("Phone's own".to_string(), vec![netshare::song_hash(&there.path)])]);
    assert_eq!(inv.disliked, [netshare::song_hash(&there.path)]);
    assert_eq!(inv.free.is_some(), cfg!(unix));
    let known = transfer::compare(&mine, &inv.songs);
    assert_eq!(known.keys().collect::<Vec<_>>(), [&two.path]);

    // ---- sent: the two that are missing
    let order = Order {
        songs: vec![one.clone(), three.clone()],
        playlists: vec![("Evening".into(), vec![three.path.clone(), two.path.clone(), one.path.clone()])],
        liked: vec![one.path.clone(), two.path.clone()],
        disliked: vec![three.path.clone()],
        there: known,
        no_lyrics: inv.songs.iter().filter(|h| !h.lyrics).map(|h| h.code.clone()).collect(),
        songs_only: false,
        folders: vec![pc.to_string_lossy().into_owned()],
    };
    let mut steps = vec![];
    let (done, result) = transfer::send(&p.base, &p.token, &order, &AtomicBool::new(false), &mut |s| steps.push(s));
    result.unwrap();
    assert_eq!((done.songs, done.lyrics, done.playlists, done.left_out), (2, 3, 1, 0));
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    let last = steps.iter().filter_map(|s| if let Step::Bytes(n) = s { Some(*n) } else { None }).next_back();
    assert_eq!(last, Some(706_000));
    let night = if cfg!(windows) { "03 夜.flac" } else { "03 夜_.flac" };
    let dir = "Desk Band/Desk Album";
    assert_eq!(files(&p.music), [format!("{dir}/01 One.flac"), format!("{dir}/01 One.lrc"), format!("{dir}/{night}"), "old/two.lrc".into(), "old/two.mp3".into(), "old/two.txt".into()]);
    let here = |rel: String| p.music.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let (one_there, three_there) = (here(format!("{dir}/01 One.flac")), here(format!("{dir}/{night}")));
    assert_eq!(std::fs::read(&one_there).unwrap(), std::fs::read(&one.path).unwrap());
    assert_eq!(std::fs::read(&three_there).unwrap(), std::fs::read(&three.path).unwrap());
    // the app gets paths, also of the songs its library does not list yet
    let s = |p: &Path| p.to_string_lossy().into_owned();
    assert_eq!(
        p.hub.inbox().take_arrivals(),
        [
            Arrival::Playlist("Evening".into(), vec![s(&three_there), there.path.clone(), s(&one_there)]),
            Arrival::Marks(vec![s(&one_there), there.path.clone()], vec![s(&three_there)]),
        ]
    );
    assert_eq!(p.hub.inbox().take_fresh(), 2);
    assert_eq!(p.hub.inbox().progress().saved, 2);
    assert_eq!(p.hub.inbox().progress().from, "Office PC");
    assert!(!p.hub.inbox().progress().running(p.hub.inbox().idle()), "over with the last song");

    // ---- asked again before the library lists them: nothing is missing any more
    let inv = transfer::inventory(&p.base, &p.token).unwrap();
    assert_eq!(transfer::compare(&mine, &inv.songs).len(), 3);
    // the same file again (an answer that was lost) is not saved twice; another file of that
    // name gets a number, and nothing is replaced
    let again = |songs: Vec<Track>| {
        let order = Order { songs, folders: order.folders.clone(), ..Default::default() };
        transfer::send(&p.base, &p.token, &order, &AtomicBool::new(false), &mut |_| {})
    };
    assert_eq!(again(vec![one.clone()]).0.songs, 1);
    assert_eq!(files(&p.music).len(), 6);
    std::fs::write(&one.path, b"another recording").unwrap();
    assert_eq!(again(vec![one.clone()]).0.songs, 1);
    assert_eq!(std::fs::read(&one_there).unwrap().len(), 700_000);
    assert_eq!(std::fs::read(here(format!("{dir}/01 One (2).flac"))).unwrap(), b"another recording");
    // 2.48: the songs only, without the lyrics files beside them, also of songs that were there
    let bare = song(&pc, "04 Bare.flac", "Bare", 4, 5_000);
    std::fs::write(pc.join("04 Bare.lrc"), "[00:01.00]bare").unwrap();
    let order_bare = Order { songs: vec![bare], songs_only: true, ..order.clone() };
    let (done, result) = transfer::send(&p.base, &p.token, &order_bare, &AtomicBool::new(false), &mut |_| {});
    assert_eq!((done.songs, done.lyrics, result), (1, 0, Ok(())));
    assert!(files(&p.music).iter().any(|f| f.ends_with("04 Bare.flac")) && !files(&p.music).iter().any(|f| f.ends_with("04 Bare.lrc")));
    // a song that is gone, and a kind of file the phone does not read, are left out
    let gone = Track { path: s(&pc.join("gone.flac")), ..one.clone() };
    let program = song(&pc, "x.exe", "X", 1, 10);
    let (done, result) = again(vec![gone.clone(), program.clone(), two.clone()]);
    result.unwrap();
    assert_eq!(done.songs, 1);
    assert_eq!(done.failed.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), [gone.path.as_str(), program.path.as_str()]);
    assert_eq!(done.failed[1].1, transfer::NOT_A_SONG);

    // ---- it receives no more
    p.hub.inbox().set(None);
    assert_eq!(again(vec![two]).1.unwrap_err(), transfer::NOT_RECEIVING);
    p.server.stop();
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn a_song_cut_off_or_damaged_leaves_nothing() {
    let p = phone("cut");
    // a file an earlier run left behind is removed when the inbox opens, other files are not
    std::fs::create_dir_all(p.music.join("a")).unwrap();
    let left = p.music.join("a").join(".realhires-recv-0-1-2.part");
    std::fs::write(&left, b"x").unwrap();
    std::fs::write(p.music.join("a").join("mine.part"), b"x").unwrap();
    p.hub.inbox().set(Some(receive(&p)));
    for _ in 0..100 {
        if !left.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(files(&p.music), ["a/mine.part"]);

    let post = |body: &[u8], len: usize| {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", p.server.port)).unwrap();
        write!(s, "POST /transfer/song?place=b/x.flac HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {len}\r\n\r\n", p.token).unwrap();
        s.write_all(body).unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = String::new();
        let _ = s.read_to_string(&mut answer);
        answer
    };
    // a wrong SHA-256, and a song that ends early
    assert!(post(&[7u8; 1032], 1032).contains(transfer::DAMAGED));
    post(&[7u8; 500], 100_000);
    assert_eq!(files(&p.music), ["a/mine.part"]);

    // stopped in the middle, once the phone has begun to write the song: what is sent before it
    // reads waits in the connection's buffers (a slow Linux arm64 runner took 2 MB so)
    let big = song(&p.root.join("pc"), "big.flac", "Big", 1, 40_000_000);
    let stop = AtomicBool::new(false);
    let order = Order { songs: vec![big.clone(), big], ..Default::default() };
    let (done, result) = transfer::send(&p.base, &p.token, &order, &stop, &mut |s| {
        if matches!(s, Step::Bytes(n) if n > 2_000_000) && files(&p.music).len() > 1 {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!((done.songs, result.unwrap_err().as_str()), (0, transfer::STOPPED));
    for _ in 0..100 {
        if files(&p.music).len() == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(files(&p.music), ["a/mine.part"]);
    assert_eq!(p.hub.inbox().take_fresh(), 0);
    let codes: HashSet<String> = transfer::inventory(&p.base, &p.token).unwrap().songs.into_iter().map(|h| h.code).collect();
    assert!(codes.is_empty());
    p.server.stop();
    let _ = std::fs::remove_dir_all(&p.root);
}
