//! 2.16: the connected library between two copies of the app, on 127.0.0.1 (core
//! `connlib.rs` and the `/library` and `/changes` requests of `remote.rs`).  The computer with
//! the songs (a `remote::Server` with its `Hub`, standing for the PC) offers its songs, likes,
//! dislikes, playlists and play history by code, never by path, only while it shares its
//! library and only to a paired computer; the other computer (the test, with the core's
//! client) turns them into the songs' addresses, makes changes, and sends what changed, which
//! the PC then applies to its own state and history.

use std::process::Command;

use realhires::connlib::{self, Change, Data, Snapshot};
use realhires::musiclib::{Library, Track};
use realhires::playerstate::{PlayerState, Playlist};
use realhires::remote::{self, Hub, Offer};
use realhires::stats::Play;
use realhires::{netshare, upnp};

fn song(dir: &std::path::Path, n: i64, title: &str) -> Track {
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=2", 300 + 50 * n);
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-metadata", &format!("title={title}"), &path])
        .status()
        .unwrap()
        .success());
    Track { path, title: title.into(), artist: "Desk Band".into(), album: "Desk Album".into(), track: n, duration: 2.0, ..Default::default() }
}

fn play(t: &Track, started: f64) -> Play {
    Play { path: t.path.clone(), started, seconds: 2.0, duration: 2.0, title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), ..Default::default() }
}

/// The data with every list in one order (likes are kept as sets).
fn sorted(mut d: Data) -> Data {
    d.liked.sort();
    d.disliked.sort();
    d
}

#[test]
fn a_snapshot_by_code_and_its_changes_come_back_as_paths_216() {
    let dir = std::path::PathBuf::from(if cfg!(windows) { "C:\\Users\\me\\Music\\Desk Album" } else { "/home/me/Music/Desk Album" });
    let tracks: Vec<Track> = ["One", "Two", "Three"]
        .iter()
        .enumerate()
        .map(|(i, t)| Track {
            path: dir.join(format!("0{} {t}.flac", i + 1)).to_string_lossy().into_owned(),
            title: t.to_string(),
            artist: "Desk Band".into(),
            album: "Desk Album".into(),
            track: i as i64 + 1,
            duration: 200.0,
            ..Default::default()
        })
        .chain(std::iter::once(Track { path: "http://192.168.1.9:52100/media/abc.flac".into(), title: "Elsewhere".into(), ..Default::default() }))
        .collect();
    let mut pc = PlayerState::default();
    pc.set_liked(&tracks[0].path, true);
    pc.set_liked(&tracks[3].path, true); // a song of yet another computer: never offered
    pc.set_disliked(&tracks[2].path, true);
    let rock = pc.create_playlist("Rock", &[tracks[1].path.clone(), tracks[0].path.clone()], 1000.0);
    let old = pc.create_playlist("Old", &[tracks[2].path.clone()], 1001.0);
    let plays = vec![play(&tracks[0], 10.0), play(&tracks[1], 20.0)];

    // ---- the snapshot: codes, never paths
    let snap = Snapshot::of("Office PC", 7, 52100, &tracks, &Data::of(&pc), &plays);
    assert_eq!(snap.songs.len(), 3, "songs of other computers are left out");
    let text = snap.to_json();
    assert!(!text.contains(&tracks[0].path.replace('\\', "\\\\")) && !text.contains("/home/") && !text.contains("C:\\\\"), "{text}");
    let back = Snapshot::from_json(&text).unwrap();
    assert_eq!(back, snap, "read back as it was written");
    assert!(Snapshot::from_json("{\"format\":\"something else\"}").is_err());
    assert!(Snapshot::from_json("not json").is_err());

    // ---- on the other computer: the songs' addresses
    let local = back.for_host("192.168.1.5");
    assert_eq!(local.name, "Office PC");
    assert_eq!(local.generation, 7);
    assert_eq!(local.tracks.len(), 3);
    let url = |t: &Track| connlib::media_url("192.168.1.5", 52100, &netshare::song_hash(&t.path), "flac");
    assert_eq!(local.tracks.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), tracks[..3].iter().map(url).collect::<Vec<_>>());
    assert!(local.tracks.iter().all(|t| upnp::is_network_path(&t.path)));
    assert_eq!(local.tracks[1].title, "Two");
    assert_eq!(local.data.liked, vec![url(&tracks[0])]);
    assert_eq!(local.data.disliked, vec![url(&tracks[2])]);
    assert_eq!(local.data.playlists.len(), 2);
    assert_eq!(local.data.playlists[0].name, "Rock");
    assert_eq!(local.data.playlists[0].songs, vec![url(&tracks[1]), url(&tracks[0])], "in the playlist's order");
    assert_eq!(local.plays.iter().map(|p| (p.path.clone(), p.started)).collect::<Vec<_>>(), vec![(url(&tracks[0]), 10.0), (url(&tracks[1]), 20.0)]);
    assert_eq!(connlib::code_of_url(&url(&tracks[1])), Some(netshare::song_hash(&tracks[1].path)));

    // ---- changes made there
    let mut mac = PlayerState::default();
    local.data.put_into(&mut mac);
    let before = Data::of(&mac);
    mac.set_liked(&url(&tracks[0]), false);
    mac.set_liked(&url(&tracks[1]), true);
    mac.set_disliked(&url(&tracks[2]), false);
    mac.set_disliked(&url(&tracks[0]), true);
    mac.rename_playlist(&rock, "Rock Classics").unwrap();
    mac.add_to_playlist(&rock, &[url(&tracks[2])]);
    mac.delete_playlist(&old);
    let mine = mac.create_playlist("From the Mac", &[url(&tracks[2]), url(&tracks[0])], 2000.0);
    let after = Data::of(&mac);
    let changes = connlib::diff(&before, &after);
    assert!(connlib::diff(&after, &after).is_empty(), "nothing changed, nothing sent");
    assert!(changes.contains(&Change::Like { code: netshare::song_hash(&tracks[1].path), on: true }), "{changes:?}");
    assert!(changes.contains(&Change::DeletePlaylist { id: old.clone() }), "{changes:?}");
    let mut heard = play(&tracks[2], 30.0);
    heard.path = url(&tracks[2]);
    let mut all = changes.clone();
    all.push(connlib::plays_change(&[heard]).unwrap());
    let sent = connlib::changes_to_json(&all, "");
    assert!(!sent.contains("192.168.1.5"), "codes, never addresses: {sent}");
    let received = connlib::changes_from_json(&sent).unwrap();
    assert_eq!(received, (String::new(), all));
    assert!(connlib::changes_from_json("[{\"kind\":\"format c:\"}]").is_none_or(|(_, c)| c.is_empty()));

    // ---- applied on the PC: the same data, by path
    let songs = remote::Songs::new(&tracks);
    let path_of = |code: &str| songs.path_of(code).map(str::to_string);
    let applied = connlib::apply(&received.1, &mut pc, &path_of);
    assert!(applied.changed);
    assert_eq!(applied.plays.len(), 1);
    assert_eq!(applied.plays[0].path, tracks[2].path, "the play of the PC's own song");
    assert_eq!(applied.plays[0].started, 30.0);
    assert!(pc.is_liked(&tracks[1].path) && !pc.is_liked(&tracks[0].path) && pc.is_liked(&tracks[3].path), "the other like is kept");
    assert!(pc.is_disliked(&tracks[0].path) && !pc.is_disliked(&tracks[2].path));
    assert!(pc.playlist(&old).is_none());
    assert_eq!(pc.playlist(&rock).unwrap().name, "Rock Classics");
    assert_eq!(pc.playlist(&rock).unwrap().songs, vec![tracks[1].path.clone(), tracks[0].path.clone(), tracks[2].path.clone()]);
    assert_eq!(pc.playlist(&mine).unwrap().songs, vec![tracks[2].path.clone(), tracks[0].path.clone()]);
    // what the PC offers now is what the Mac has
    let again = Snapshot::of("Office PC", 8, 52100, &tracks, &Data::of(&pc), &[]).for_host("192.168.1.5");
    assert_eq!(sorted(again.data), sorted(after));
    // applied twice: nothing changes
    let mut twice = pc.clone();
    assert!(!connlib::apply(&changes, &mut twice, &path_of).changed);
    assert_eq!(twice, pc);
    // a code the PC does not know is left out
    let unknown = connlib::apply(&[Change::Like { code: "ffff".into(), on: true }], &mut twice, &path_of);
    assert!(!unknown.changed);
}

#[test]
fn the_library_is_offered_only_while_shared_and_only_to_paired_computers_216() {
    let tmp = std::env::temp_dir().join(format!("rhr-connlib216-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let album = tmp.join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    let tracks = vec![song(&album, 1, "One"), song(&album, 2, "Two")];
    // the PC's play history
    let history = tmp.join("history.sqlite");
    let lib = Library::open(Some(&history)).unwrap();
    lib.add_plays(&[play(&tracks[0], 100.0)]);
    drop(lib);

    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    hub.set_control(false); // only the library is shared
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("connlib-test"), covers: Some(tmp.join("covers")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);

    // ---- nothing without pairing
    assert_eq!(remote::library(&base, &"0".repeat(64), None, "").unwrap_err(), remote::NOT_PAIRED);
    let code = hub.new_code();
    let (token, name, _) = remote::pair(&base, &code, "Studio Mac", "uuid:studio-mac").unwrap();
    assert_eq!(name, "Office PC");

    // ---- paired, but the library is not shared (yet)
    assert_eq!(remote::library(&base, &token, None, "").unwrap_err(), connlib::NOT_SHARED);
    // not controlled: what it plays is not answered
    assert_eq!(remote::status(&base, &token).unwrap_err(), remote::NOT_CONTROLLED);

    // ---- shared
    let mut pc = PlayerState::default();
    pc.set_liked(&tracks[1].path, true);
    let pl = pc.create_playlist("Morning", &[tracks[1].path.clone(), tracks[0].path.clone()], 1.0);
    hub.set_offer(Some(Offer { generation: 41, media_port: 52100, data: Data::of(&pc), history: Some(history.clone()), ..Default::default() }));
    let snap = remote::library(&base, &token, None, "").unwrap().expect("a snapshot");
    assert_eq!(snap.name, "Office PC");
    assert_eq!(snap.generation, 41);
    assert_eq!(snap.media_port, 52100);
    assert_eq!(snap.songs.len(), 2);
    assert_eq!(snap.liked, vec![netshare::song_hash(&tracks[1].path)]);
    assert_eq!(snap.playlists[0].id, pl);
    assert_eq!(snap.plays.len(), 1, "the history");
    assert_eq!(snap.plays[0].started, 100.0);
    let text = snap.to_json();
    assert!(!text.contains(&*tmp.to_string_lossy().replace('\\', "\\\\")) && !text.contains("Desk Album/0"), "never a path: {text}");
    // the same generation: only "the same"
    assert_eq!(remote::library(&base, &token, Some(41), "").unwrap(), None);
    assert!(remote::library(&base, &token, Some(40), "").unwrap().is_some());

    // ---- changes from the other computer, in order
    let changes = vec![
        Change::Like { code: netshare::song_hash(&tracks[0].path), on: true },
        Change::Playlist { id: pl.clone(), name: "Morning".into(), created: 1.0, songs: vec![netshare::song_hash(&tracks[0].path)], before: None },
    ];
    remote::send_changes(&base, &token, &changes, "").unwrap();
    let t0 = std::time::Instant::now();
    let mut got = vec![];
    while got.len() < 2 {
        got.extend(hub.take_changes().into_iter().flat_map(|(_, c)| c));
        assert!(t0.elapsed() < std::time::Duration::from_secs(10), "{got:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(got, changes);
    assert!(remote::send_changes("http://8.8.8.8:52101", &token, &changes, "").is_err(), "only addresses on the local network");
    assert_eq!(remote::send_changes(&base, &"0".repeat(64), &changes, "").unwrap_err(), remote::NOT_PAIRED);

    // ---- no longer shared
    hub.set_offer(None);
    assert_eq!(remote::library(&base, &token, None, "").unwrap_err(), connlib::NOT_SHARED);
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.55.1 (the user's report of 2026-12-26, "Cant swipe for lyrics though"): a song's lyrics,
/// from the file next to it, for a paired computer only.
#[test]
fn a_paired_computer_gets_a_songs_lyrics_2551() {
    use realhires::lyrics::Status;
    let tmp = std::env::temp_dir().join(format!("rhr-lyrics2551-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let tracks = vec![song(&tmp, 1, "One"), song(&tmp, 2, "Two"), song(&tmp, 3, "Three"), song(&tmp, 4, "Four")];
    let beside = |n: usize, ext: &str, text: &str| std::fs::write(realhires::lyrics::sidecar(&tracks[n].path, ext), text).unwrap();
    beside(0, ".lrc", "[00:01.00]夜に駆ける \"quoted\"\n");
    beside(1, ".txt", "No times here\n");
    beside(2, ".lrc", realhires::lyrics::INSTRUMENTAL_LRC);
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    hub.set_control(false); // only the library is shared
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("lyrics-test"), covers: Some(tmp.join("covers")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let code = |n: usize| netshare::song_hash(&tracks[n].path);
    assert_eq!(remote::lyrics(&base, &"0".repeat(64), &code(0)).unwrap_err(), remote::NOT_PAIRED);
    let (token, _, _) = remote::pair(&base, &hub.new_code(), "Phone", "uuid:phone").unwrap();
    assert_eq!(remote::lyrics(&base, &token, &code(0)).unwrap_err(), connlib::NOT_SHARED);
    hub.set_offer(Some(Offer { generation: 1, media_port: 52100, data: Data::of(&PlayerState::default()), history: None, ..Default::default() }));
    let of = |n: usize| remote::lyrics(&base, &token, &code(n)).unwrap();
    assert_eq!(of(0), Some((Status::Synced, "[00:01.00]夜に駆ける \"quoted\"\n".to_string())));
    assert_eq!(of(1), Some((Status::Plain, "No times here\n".to_string())));
    assert_eq!(of(2).map(|l| l.0), Some(Status::Instrumental));
    assert_eq!(of(3), None, "a song without lyrics");
    assert_eq!(remote::lyrics(&base, &token, "abc123").unwrap(), None, "a song the library no longer has");
    assert_eq!(remote::lyrics(&base, &token, "../secret").unwrap(), None, "never anything but a code");
    // open only to devices paired by a code of eight characters (2.55), which this one is not
    hub.set_linked_only(true);
    assert_eq!(remote::lyrics(&base, &token, &code(0)).unwrap_err(), connlib::NOT_SHARED);
    server.stop();

    // ---- a player older than 2.55.1 does not know the address
    let old = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", old.local_addr().unwrap());
    let answers = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut s, _) = old.accept().unwrap();
        let _ = s.read(&mut [0; 4096]);
        s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    assert_eq!(remote::lyrics(&base, &token, &code(0)).unwrap_err(), remote::SENDS_NO_LYRICS);
    answers.join().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_playlist_made_from_codes_keeps_its_id_and_a_name_of_its_own_216() {
    let mut pc = PlayerState::default();
    pc.playlists.push(Playlist { id: "a".into(), name: "Mix".into(), created: 1.0, songs: vec![] });
    let changes = [Change::Playlist { id: "b".into(), name: "Mix".into(), created: 2.0, songs: vec!["c0de".into()], before: None }];
    let applied = connlib::apply(&changes, &mut pc, &|c: &str| (c == "c0de").then(|| "/music/a.flac".to_string()));
    assert!(applied.changed);
    let b = pc.playlist("b").unwrap();
    assert_ne!(b.name, "Mix", "names stay unique");
    assert_eq!(b.songs, vec!["/music/a.flac".to_string()]);
}

/// 2.38.1: a playlist changed on the other computer keeps the songs that computer was not shown.
#[test]
fn songs_the_other_computer_was_not_shown_stay_in_the_playlist_2381() {
    let track = |n: usize| Track { path: format!("/music/{n}.flac"), title: format!("Song {n}"), ..Default::default() };
    let all: Vec<Track> = (1..=5).map(track).collect();
    let paths = |ns: &[usize]| ns.iter().map(|n| all[n - 1].path.clone()).collect::<Vec<_>>();
    let url = |n: usize| connlib::media_url("192.168.1.5", 52100, &netshare::song_hash(&all[n - 1].path), "flac");
    // 2 and 5 are on a drive that is not connected, and one song is another computer's
    let elsewhere = "http://192.168.1.9:52100/media/abc.flac".to_string();
    let shown: Vec<Track> = [1, 3, 4].map(track).to_vec();
    let mut pc = PlayerState::default();
    let mut songs = paths(&[1, 2, 3, 4, 5]);
    songs.insert(3, elsewhere.clone());
    let id = pc.create_playlist("Mix", &songs, 1.0);
    let local = Snapshot::of("Office PC", 1, 52100, &shown, &Data::of(&pc), &[]).for_host("192.168.1.5");
    assert_eq!(local.data.playlists[0].songs, [url(1), url(3), url(4)]);

    // there: the first song goes, the others change places
    let mut mac = PlayerState::default();
    local.data.put_into(&mut mac);
    mac.playlists[0].songs = vec![url(4), url(3)];
    let changes = connlib::changes_from_json(&connlib::changes_to_json(&connlib::diff(&local.data, &Data::of(&mac)), "")).unwrap().1;
    let old_version: Vec<Change> = changes
        .iter()
        .map(|c| match c.clone() {
            Change::Playlist { id, name, created, songs, .. } => Change::Playlist { id, name, created, songs, before: None },
            c => c,
        })
        .collect();
    assert_ne!(changes, old_version, "what was shown is sent along");
    let want = [paths(&[2, 4, 5, 3]), vec![elsewhere.clone()]].concat();
    for (sent, connected) in [(&changes, false), (&changes, true), (&old_version, false)] {
        // (the drive may be connected again by the time the change comes)
        let songs = remote::Songs::new(if connected { &all } else { &shown });
        let path_of = |code: &str| songs.path_of(code).map(str::to_string);
        let mut st = pc.clone();
        assert!(connlib::apply(sent, &mut st, &path_of).changed);
        assert_eq!(st.playlist(&id).unwrap().songs, want, "connected: {connected}");
        assert!(!connlib::apply(sent, &mut st, &path_of).changed, "sent twice: nothing more");
    }
    // a song shown there whose drive has gone since stays too
    let songs = remote::Songs::new(&[]);
    let mut st = pc.clone();
    connlib::apply(&changes, &mut st, &|code: &str| songs.path_of(code).map(str::to_string));
    assert_eq!(st.playlist(&id).unwrap().songs, want);
    // emptied there: only what was not shown is left
    mac.playlists[0].songs.clear();
    connlib::apply(&connlib::diff(&local.data, &Data::of(&mac)), &mut pc, &|_: &str| None);
    assert_eq!(pc.playlist(&id).unwrap().songs, [paths(&[2]), vec![elsewhere], paths(&[5])].concat());
}
