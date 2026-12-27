//! Paired devices reach each other through `link` (issue #140), here two of them in one process
//! on 127.0.0.1 and without iroh's servers (`Config::internet` false).  The computer with the
//! songs has the app's own two servers; the phone pairs with it by the code it shows, and then
//! uses its library, its songs and its covers through a door on 127.0.0.1 with the core's own
//! client, exactly as it does on the local network.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use realhires::connlib::{Change, Data};
use realhires::link::{self, Admitted, Config, Node, Offered};
use realhires::musiclib::Track;
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Event, Hub, Link, Offer, Paired};
use realhires::{netshare, upnp};

const SONG: &[u8] = b"these bytes stand for a song, long enough to ask for a part of it";

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A computer that shares its library: its servers, its node, and what the app does between.
struct Computer {
    hub: Arc<Hub>,
    remote: remote::Server,
    media: netshare::Server,
    node: Node,
    tracks: Vec<Track>,
}

fn node(dir: &Path, name: &str, idle: Duration) -> Node {
    Node::new(Config { key: dir.join(format!("{name}.key")), idle, internet: false, proton: None, relay: None })
}

fn computer(dir: &Path) -> Computer {
    let album = dir.join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    let tracks: Vec<Track> = (1..=3)
        .map(|n| {
            let path = album.join(format!("0{n}.flac"));
            std::fs::write(&path, SONG).unwrap();
            Track { path: realhires::paths::abspath(&path.to_string_lossy()), title: format!("Song {n}"), artist: "Desk Band".into(), duration: 2.0, ..Default::default() }
        })
        .collect();
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_control(false);
    hub.set_songs(remote::Songs::new(&tracks));
    let covers = Some(dir.join("covers"));
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("link-pc"), covers: covers.clone() };
    let remote = remote::Server::start(cfg, hub.clone()).unwrap();
    let cfg = netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("link-pc-songs"), covers };
    let media = netshare::Server::start(cfg, netshare::Library::new(&tracks, &[], &Default::default())).unwrap();
    let mut state = PlayerState::default();
    state.set_liked(&tracks[1].path, true);
    hub.set_offer(Some(Offer { generation: 7, media_port: media.port, data: Data::of(&state), history: Some(dir.join("history.sqlite")), ..Default::default() }));
    Computer { hub, remote, media, node: node(dir, "pc", Duration::from_secs(60)), tracks }
}

impl Computer {
    fn keys(&self) -> Vec<String> {
        self.hub.paired().into_iter().map(|p| p.key).filter(|k| !k.is_empty()).collect()
    }

    fn let_in(&self) {
        self.node.serve(&self.keys(), self.remote.port, self.media.port);
    }

    /// Shows a code and returns it.
    fn code(&self) -> String {
        let (hub, udn) = (self.hub.clone(), self.remote.udn().to_string());
        self.node.offer(move |a| Admitted { token: hub.admit(&a.name, &a.id, &a.key), name: hub.name(), id: udn.clone(), key: String::new() });
        let mut code = String::new();
        wait_for("a code", || match self.node.offered() {
            Offered::Code(c, left) => {
                assert!(left > Duration::from_secs(590) && left <= remote::CODE_VALID);
                code = c;
                true
            }
            other => {
                assert_eq!(other, Offered::Preparing);
                false
            }
        });
        code
    }
}

fn get(url: &str, range: Option<&str>) -> (u16, Vec<u8>) {
    let mut req = ureq::AgentBuilder::new().try_proxy_from_env(false).timeout(Duration::from_secs(60)).build().get(url);
    if let Some(r) = range {
        req = req.set("Range", r);
    }
    let r = match req.call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let (code, mut body) = (r.status(), vec![]);
    r.into_reader().read_to_end(&mut body).unwrap();
    (code, body)
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ump-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_phone_pairs_by_code_and_uses_the_library_through_its_door() {
    let dir = folder("library");
    let pc = computer(&dir);
    let phone = node(&dir, "phone", Duration::from_millis(1500));

    // ---- the pairing
    assert_eq!(phone.pair("12", "Phone", "uuid:phone").unwrap_err(), link::CODE_LENGTH);
    let code = pc.code();
    let typed = code.to_lowercase().replace(' ', "");
    let got = phone.pair(&typed, "My Phone", "uuid:phone").unwrap();
    assert_eq!((got.name.as_str(), got.id.as_str()), ("Office PC", pc.remote.udn()));
    assert_eq!(got.key, pc.node.key(), "the computer's own key, not the code's");
    let [Event::Paired(p)] = &pc.hub.take_events()[..] else { panic!("one pairing") };
    assert_eq!((p.name.as_str(), p.id.as_str(), p.key.as_str()), ("My Phone", "uuid:phone", phone.key().as_str()));
    assert_eq!(Paired::from_json(&p.to_json()).unwrap(), *p, "kept with its key");
    wait_for("the code is over once it was used", || pc.node.offered() == Offered::Nothing);

    // ---- its door: nothing is connected before it is used
    let port = phone.reach(&got.key, 0).unwrap();
    assert_eq!(phone.reach(&got.key, 0).unwrap(), port, "one door for a computer");
    let door = Link { name: got.name, location: format!("http://127.0.0.1:{port}/description.xml"), udn: got.id, token: got.token.clone(), phone: false, key: got.key.clone(), ..Default::default() };
    assert_eq!(Link::from_json(&door.to_json()).unwrap(), door);
    assert!(!phone.is_connected(&got.key));
    pc.let_in();
    assert_eq!(remote::describe(&door.location).unwrap().udn, pc.remote.udn());
    assert!(phone.is_connected(&got.key));
    wait_for("the direct way", || phone.way(&got.key).is_some_and(|w| w.direct));

    // ---- the library, its changes, the songs and the covers
    let base = door.base();
    let snap = remote::library(&base, &door.token, None, "").unwrap().expect("a snapshot");
    assert_eq!((snap.name.as_str(), snap.generation, snap.songs.len()), ("Office PC", 7, 3));
    assert_eq!(snap.liked, [netshare::song_hash(&pc.tracks[1].path)]);
    assert_eq!(remote::library(&base, &door.token, Some(7), "").unwrap(), None);
    let change = Change::Like { code: netshare::song_hash(&pc.tracks[0].path), on: true };
    remote::send_changes(&base, &door.token, &[change.clone()], "").unwrap();
    assert_eq!(pc.hub.take_changes(), [(String::new(), vec![change])]);
    assert_eq!(remote::status(&base, &door.token).unwrap_err(), remote::NOT_CONTROLLED);
    std::fs::write(realhires::lyrics::sidecar(&pc.tracks[2].path, ".lrc"), "[00:01.00]A line\n").unwrap();
    let lyrics = remote::lyrics(&base, &door.token, &netshare::song_hash(&pc.tracks[2].path)).unwrap();
    assert_eq!(lyrics, Some((realhires::lyrics::Status::Synced, "[00:01.00]A line\n".into())), "2.55.1");
    let song = format!("{base}/media/{}.flac", netshare::song_hash(&pc.tracks[2].path));
    assert!(upnp::is_local_url(&song));
    assert_eq!(get(&song, None), (200, SONG.to_vec()));
    assert_eq!(get(&song, Some("bytes=6-10")), (206, SONG[6..=10].to_vec()));
    let at_once: Vec<_> = (0..12).map(|_| (song.clone(), std::thread::spawn({ let s = song.clone(); move || get(&s, None).1 }))).collect();
    assert!(at_once.into_iter().all(|(_, t)| t.join().unwrap() == SONG));
    // what the library does not need is not carried, and the token still counts
    assert_eq!(get(&format!("{base}/cds.xml"), None).0, 404);
    assert_eq!(get(&format!("{base}/"), None).0, 404);
    assert_eq!(remote::library(&base, &"0".repeat(64), None, "").unwrap_err(), remote::NOT_PAIRED);
    assert!(remote::pair(&base, "123456", "x", "y").is_err());

    // ---- not used for a while: closed, and made again by the next request
    wait_for("closed when nothing uses it", || !phone.is_connected(&got.key));
    assert_eq!(get(&song, None), (200, SONG.to_vec()), "what was loaded needs no connection");
    assert!(!phone.is_connected(&got.key));
    let another = |n: usize| format!("{base}/media/{}.flac", netshare::song_hash(&pc.tracks[n].path));
    assert_eq!(get(&another(0), None).0, 200);
    assert!(phone.is_connected(&got.key));

    // ---- the app on the computer is closed and opened again
    pc.node.stop_serving();
    let start = Instant::now();
    pc.let_in();
    assert_eq!(get(&another(1), None), (200, SONG.to_vec()));
    assert!(start.elapsed() < Duration::from_secs(12), "{:?}", start.elapsed());

    // ---- the library is not shared now
    pc.node.serve(&pc.keys(), 0, 0);
    assert_eq!(remote::library(&base, &door.token, None, "").unwrap_err(), link::NOT_OFFERED);

    // ---- the pairing is removed on the computer, while another device stays paired
    let other = node(&dir, "other", Duration::from_secs(60));
    pc.hub.forget("uuid:phone");
    pc.hub.admit("Other", "uuid:other", &other.key());
    pc.let_in();
    assert_eq!(remote::library(&base, &door.token, None, "").unwrap_err(), remote::NOT_PAIRED);
    phone.leave(&got.key);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err() || !phone.is_connected(&got.key));

    drop(phone);
    pc.node.stop_serving();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 2.55.1 (the user's ask of 2026-12-26, "VPN auto disconnects when disconnecting from windows
/// library"): Disconnect ends the connection at once, not after the time without use.
#[test]
fn the_connection_ends_with_the_library_2551() {
    let dir = folder("done");
    let pc = computer(&dir);
    let phone = node(&dir, "phone", Duration::from_secs(60));
    let got = phone.pair(&pc.code(), "My Phone", "uuid:phone").unwrap();
    pc.let_in();
    let base = format!("http://127.0.0.1:{}", phone.reach(&got.key, 0).unwrap());
    let library = || remote::library(&base, &got.token, None, "").unwrap().expect("a snapshot").songs.len();
    assert_eq!(library(), 3);
    assert!(phone.is_connected(&got.key));

    // ---- what is sent at that moment still arrives, and then it ends
    let start = Instant::now();
    phone.done_with(&got.key);
    let change = Change::Like { code: netshare::song_hash(&pc.tracks[0].path), on: true };
    remote::send_changes(&base, &got.token, &[change.clone()], "").unwrap();
    assert_eq!(pc.hub.take_changes(), [(String::new(), vec![change])]);
    assert!(phone.is_connected(&got.key), "not before that");
    wait_for("the end of the connection", || !phone.is_connected(&got.key));
    assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());

    // ---- used again, by the same door; chosen again at once, it stays
    assert_eq!(library(), 3);
    phone.done_with(&got.key);
    phone.take_up(&got.key);
    std::thread::sleep(Duration::from_secs(4));
    assert!(phone.is_connected(&got.key));

    // ---- something else goes on asking that computer (Play On): it stays
    phone.done_with(&got.key);
    for _ in 0..5 {
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(library(), 3);
    }
    std::thread::sleep(Duration::from_secs(3));
    assert!(phone.is_connected(&got.key));

    drop(phone);
    pc.node.stop_serving();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Android 1.9.2 (the user, 2026-12-26: "The songs a little choppy though"): a song is loaded ahead
/// of the player, and the beginning of the next one too, so that they play on without the network.
#[test]
fn songs_are_loaded_ahead_of_the_music_192() {
    let dir = folder("ahead");
    let mut pc = computer(&dir);
    let long: Vec<u8> = (0..12u32 << 20).map(|i| i.wrapping_mul(2_654_435_761).to_be_bytes()[0]).collect();
    for t in &pc.tracks[..2] {
        std::fs::write(&t.path, &long).unwrap();
    }
    let phone = node(&dir, "phone", Duration::from_secs(60));
    let got = phone.pair(&pc.code(), "My Phone", "uuid:phone").unwrap();
    pc.hub.take_events();
    pc.let_in();
    let port = phone.reach(&got.key, 0).unwrap();
    let song = |n: usize| format!("http://127.0.0.1:{port}/media/{}.flac", netshare::song_hash(&pc.tracks[n].path));

    // the player reads the beginning, and has enough for now
    let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
    let answer = agent.get(&song(0)).set("Range", "bytes=0-").call().unwrap();
    assert_eq!((answer.status(), answer.header("Content-Length")), (206, Some(long.len().to_string().as_str())));
    let mut player = answer.into_reader();
    let mut heard = vec![0u8; 50_000];
    player.read_exact(&mut heard).unwrap();
    let next = song(1);
    phone.load_next(Some(&next));
    std::thread::sleep(Duration::from_secs(6));

    // the computer is gone: this song plays to its end, and the next one follows
    pc.node = node(&dir, "nobody", Duration::from_secs(60));
    player.read_to_end(&mut heard).unwrap();
    assert!(heard == long, "{} bytes", heard.len());
    let (code, body) = get(&next, None);
    assert!(code == 200 && body == long, "{code}, {} bytes", body.len());
    phone.load_next(None);
}

/// 2.58 / Android 1.11, the data saver: on mobile data a song comes as Opus, made by the computer,
/// and as it is once the phone is on Wi-Fi; one that is lossy, or saved on the phone, always does.
#[test]
fn songs_come_smaller_while_data_is_saved_258() {
    let dir = folder("saver");
    let pc = computer(&dir);
    let make = |args: &[&str], to: &str| {
        let ok = realhires::probe::command(realhires::probe::tool("ffmpeg")).args(["-v", "error", "-y"]).args(args).arg(to).status().unwrap().success();
        assert!(ok, "{to}");
    };
    make(&["-f", "lavfi", "-i", "anoisesrc=d=20:c=pink:r=96000:a=0.3", "-ac", "2", "-sample_fmt", "s32", "-metadata", "title=Loud", "-metadata", "REPLAYGAIN_TRACK_GAIN=-7.10 dB"], &pc.tracks[0].path);
    let mp3 = format!("{}.aac.m4a", pc.tracks[1].path);
    make(&["-f", "lavfi", "-i", "sine=d=2", "-c:a", "aac"], &mp3);
    std::fs::rename(&mp3, &pc.tracks[1].path).unwrap();
    let phone = node(&dir, "phone", Duration::from_secs(60));
    let got = phone.pair(&pc.code(), "My Phone", "uuid:phone").unwrap();
    pc.hub.take_events();
    pc.let_in();
    phone.save_data(true);
    let port = phone.reach(&got.key, 0).unwrap();
    let song = |n: usize| format!("http://127.0.0.1:{port}/media/{}.flac", netshare::song_hash(&pc.tracks[n].path));
    let file = |n: usize| std::fs::read(&pc.tracks[n].path).unwrap();

    let (code, small) = get(&song(0), None);
    assert_eq!((code, &small[..4], phone.is_small(&song(0))), (200, &b"OggS"[..], Some(true)));
    assert!(small.len() < 900_000 && small.len() * 4 < file(0).len(), "{} of {}", small.len(), file(0).len());
    let (code, end) = get(&song(0), Some(&format!("bytes={}-", small.len() - 5000)));
    assert!(code == 206 && end == small[small.len() - 5000..]);
    // FFmpeg, as the player: the whole song, its length and its tags, under the address of a FLAC
    let info = realhires::probe::probe(&song(0)).unwrap();
    assert_eq!((info.codec.as_str(), info.channels, info.duration.map(|d| d.round())), ("opus", 2, Some(20.0)));
    assert_eq!(realhires::probe::tag(&info.tags, "title"), Some("Loud"));
    assert_eq!(realhires::replaygain::read_tags(&song(0)).track_gain, Some(-7.1), "as loud as the file with the volume adjustment on");

    assert_eq!((get(&song(1), None).1 == file(1), phone.is_small(&song(1))), (true, Some(false)), "lossy already");
    let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
    let mut saved = vec![];
    agent.get(&song(0)).set("Cache-Control", "no-store").call().unwrap().into_reader().read_to_end(&mut saved).unwrap();
    assert!(saved == file(0), "what is saved on the phone is the file");

    phone.save_data(false);
    assert!(get(&song(0), None).1 == small, "the song that plays stays what it is");
    assert!(get(&song(2), None).1 == file(2));
    std::thread::sleep(Duration::from_secs(11));
    assert!(get(&song(0), None).1 == file(0), "played again on Wi-Fi");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn songs_of_the_phone_play_on_the_computer_and_only_linked_devices_get_an_unshared_library() {
    use realhires::playthere::{Item, Order, Request};
    let dir = folder("back");
    let mut pc = computer(&dir);
    pc.hub.set_control(true);
    // the library is not shared: both servers answer this computer only
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("link-pc"), covers: None };
    pc.remote = remote::Server::start_private(cfg, pc.hub.clone()).unwrap();
    let cfg = netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("link-pc-songs"), covers: None };
    pc.media = netshare::Server::start_private(cfg, netshare::Library::new(&pc.tracks, &[], &Default::default())).unwrap();
    assert!(pc.remote.is_private() && pc.media.is_private() && !pc.remote.discoverable && !pc.media.discoverable);
    let outside = netshare::local_ip_towards("192.0.2.1:9".parse().unwrap()).filter(|ip| !ip.is_loopback());
    for port in [pc.remote.port, pc.media.port] {
        if let Some(ip) = outside {
            assert!(std::net::TcpStream::connect_timeout(&(ip, port).into(), Duration::from_secs(1)).is_err(), "only on 127.0.0.1");
        }
    }
    pc.hub.set_linked_only(true);
    let nearby = pc.hub.admit("Laptop", "uuid:laptop", "");
    let here = format!("http://127.0.0.1:{}", pc.remote.port);
    assert_eq!(remote::library(&here, &nearby, None, "").unwrap_err(), realhires::connlib::NOT_SHARED);
    assert!(remote::send_changes(&here, &nearby, &[], "").is_ok());
    let change = Change::Like { code: netshare::song_hash(&pc.tracks[0].path), on: true };
    assert_eq!(remote::send_changes(&here, &nearby, &[change], "").unwrap_err(), realhires::connlib::NOT_SHARED);

    let phone = node(&dir, "phone", Duration::from_secs(60));
    let got = phone.pair(&pc.code(), "My Phone", "uuid:phone").unwrap();
    pc.let_in();
    let base = format!("http://127.0.0.1:{}", phone.reach(&got.key, 0).unwrap());
    assert!(remote::library(&base, &got.token, None, "").unwrap().is_some(), "a linked device gets it");

    // ---- a song that only the phone has, and one of the computer's own library
    let own = dir.join("of the phone.flac");
    std::fs::write(&own, SONG).unwrap();
    let media = netshare::Server::media_only(Some(dir.join("phone-covers"))).unwrap();
    let (song, art) = media.offer(&own.to_string_lossy());
    let at = |path: &str| format!("http://127.0.0.1:{}{path}", media.port);
    let items = vec![
        Item { id: 1, url: at(&song), art: at(&art), ..Default::default() },
        Item { id: 2, code: netshare::song_hash(&pc.tracks[0].path), url: at("/media/none.flac"), ..Default::default() },
    ];
    let order = Request { session: "s1".into(), seq: 1, order: Order::Load { items, at: 0.0, paused: false } };
    remote::play_on(&base, &got.token, &order).unwrap();
    let received = pc.hub.take_play_on().pop().unwrap();
    assert_eq!(received.songs[1].1, pc.tracks[0].path);
    let url = received.songs[0].1.clone();
    assert!(!url.contains(&format!(":{}/", media.port)), "{url}");
    assert_eq!(get(&url, None).0, 404, "nothing is lent yet");
    link::lend(media.port);
    assert_eq!(get(&url, None), (200, SONG.to_vec()));
    assert_eq!(get(&url, Some("bytes=6-10")), (206, SONG[6..=10].to_vec()));
    let root = url.split("/media/").next().unwrap().to_string();
    assert_eq!(get(&format!("{root}/media/{}.flac", "0".repeat(16)), None).0, 404, "only the songs that were sent");
    assert_eq!(get(&format!("{root}/library"), None).0, 404);
    assert_eq!(remote::play_on_report(&base, &got.token).unwrap().session, "");
    link::lend(0);

    // ---- the computer is gone: it may be back in a moment
    pc.node.stop_serving();
    let away = remote::play_on_report(&base, &got.token).unwrap_err();
    assert!(matches!(&away, realhires::playthere::Trouble::Away(why, false) if why == link::NO_ANSWER), "{away:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_code_works_once_and_only_while_it_is_shown() {
    let dir = folder("codes");
    let pc = computer(&dir);
    let phone = node(&dir, "phone", Duration::from_secs(60));
    let first = pc.code();
    let second = pc.code();
    assert_ne!(first, second);
    // three wrong ones at once (each is tried for a while, because the right one may have been shown a moment ago)
    std::thread::scope(|s| {
        let wrong = [first.as_str(), "2222 2222", "ABCD EFGH"].map(|c| s.spawn(|| phone.pair(c, "Phone", "uuid:phone").unwrap_err()));
        for w in wrong {
            assert_eq!(w.join().unwrap(), link::NO_SUCH_CODE);
        }
    });
    assert!(pc.hub.paired().is_empty());
    phone.pair(&second, "Phone", "uuid:phone").unwrap();
    assert_eq!(pc.keys(), [phone.key()]);
    // pairing again replaces the old pairing
    let third = pc.code();
    phone.pair(&third, "Phone", "uuid:phone").unwrap();
    assert_eq!(pc.keys(), [phone.key()]);
    // taken back
    pc.code();
    pc.node.withdraw();
    assert_eq!(pc.node.offered(), Offered::Nothing);
    // nobody shares: the door says that the computer did not answer
    let door = phone.reach(&pc.node.key(), 0).unwrap();
    let why = remote::library(&format!("http://127.0.0.1:{door}"), &"0".repeat(64), None, "").unwrap_err();
    assert_eq!(why, link::NO_ANSWER);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stands for Proton VPN's server: it forwards the port of `given` (None: it refuses).
fn proton(given: Arc<std::sync::Mutex<Option<u16>>>) -> std::net::SocketAddr {
    let server = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        while let Ok((_, from)) = server.recv_from(&mut buf) {
            let port = *given.lock().unwrap();
            let mut reply = vec![0, buf[1] + 128, 0, if port.is_some() { 0 } else { 2 }, 0, 0, 0, 9];
            match buf[1] {
                0 => reply.extend([127, 0, 0, 1]),
                _ => {
                    reply.extend([0, 0]);
                    reply.extend(port.unwrap_or(0).to_be_bytes());
                    reply.extend([0, 0, 0, 60]);
                }
            }
            let _ = server.send_to(&reply, from);
        }
    });
    addr
}

#[test]
fn the_port_proton_vpn_forwards_is_used_and_followed() {
    let dir = folder("proton");
    let mut pc = computer(&dir);
    let free = || std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (first, second) = (free(), free());
    let given = Arc::new(std::sync::Mutex::new(Some(first)));
    let cfg = Config { key: dir.join("pc.key"), idle: Duration::from_secs(60), internet: false, proton: Some((proton(given.clone()), Duration::from_millis(200))), relay: None };
    pc.node = Node::new(cfg);
    let phone = node(&dir, "phone", Duration::from_secs(60));
    pc.hub.admit("Phone", "uuid:phone", &phone.key());
    assert_eq!(pc.node.has_port(), None, "nobody is let in yet");
    pc.let_in();
    let song = format!("http://127.0.0.1:{}/media/{}.flac", phone.reach(&pc.node.key(), 0).unwrap(), netshare::song_hash(&pc.tracks[0].path));
    let in_use = |port: u16| std::net::UdpSocket::bind(("127.0.0.1", port)).is_err();
    assert_eq!(get(&song, None), (200, SONG.to_vec()));
    assert!(in_use(first) && pc.node.has_port() == Some(true));
    // another port, and then none: the phone still finds the computer
    *given.lock().unwrap() = Some(second);
    wait_for("the new port", || in_use(second));
    assert!(!in_use(first));
    assert_eq!(get(&song, None), (200, SONG.to_vec()));
    *given.lock().unwrap() = None;
    wait_for("no port any more", || !in_use(second) && pc.node.has_port() == Some(false));
    assert_eq!(get(&song, None), (200, SONG.to_vec()));
    pc.node.stop_serving();
    assert_eq!(pc.node.has_port(), None);
    let _ = std::fs::remove_dir_all(&dir);
}
