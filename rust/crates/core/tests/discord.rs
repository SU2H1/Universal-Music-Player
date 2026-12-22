//! The Discord status (`realhires::discord`) against a Discord of the tests' own on this
//! computer: a Unix socket, or on Windows a named pipe.  The tests never talk to a real one.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use realhires::coverart::CoverArtClient;
use realhires::discord::{self, Playing, Presence, State, Timing};
use realhires::json::{self, Value};
use realhires::musicbrainz::MusicBrainzClient;
use realhires::musiclib::Track;
use realhires::webinfo::InfoStore;

/// The environment holds one pipe at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const QUICK: Timing = Timing {
    settle: Duration::from_millis(40),
    gap: Duration::from_millis(120),
    retry: Duration::from_millis(60),
    again: Duration::from_millis(400),
    refused: Duration::from_millis(200),
};

trait Both: Read + Write + Send {}
impl<T: Read + Write + Send> Both for T {}

#[cfg(unix)]
mod pipe {
    use super::*;
    pub struct Server(std::os::unix::net::UnixListener, PathBuf);
    pub fn name(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!("umpd-{}-{n}", std::process::id()))
    }
    impl Server {
        pub fn new(path: &Path) -> Server {
            let _ = std::fs::remove_file(path);
            Server(std::os::unix::net::UnixListener::bind(path).unwrap(), path.into())
        }
        pub fn accept(&mut self) -> Box<dyn Both> {
            Box::new(self.0.accept().unwrap().0)
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.1);
        }
    }
}

#[cfg(windows)]
mod pipe {
    use super::*;
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};
    pub struct Server(PathBuf, Option<File>);
    pub fn name(n: &str) -> PathBuf {
        PathBuf::from(format!(r"\\.\pipe\umpd-{}-{n}", std::process::id()))
    }
    fn make(path: &Path) -> File {
        let name = HSTRING::from(path.as_os_str());
        let h = unsafe { CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 4, 65536, 65536, 0, None) };
        assert!(!h.is_invalid(), "{}", std::io::Error::last_os_error());
        unsafe { File::from_raw_handle(h.0 as _) }
    }
    impl Server {
        pub fn new(path: &Path) -> Server {
            Server(path.into(), Some(make(path)))
        }
        pub fn accept(&mut self) -> Box<dyn Both> {
            let f = self.1.take().unwrap_or_else(|| make(&self.0));
            // (an error when the program came before this: it is connected then)
            let _ = unsafe { ConnectNamedPipe(HANDLE(f.as_raw_handle() as _), None) };
            Box::new(f)
        }
    }
}

fn frame(op: u32, text: &str) -> Vec<u8> {
    let mut f = op.to_le_bytes().to_vec();
    f.extend((text.len() as u32).to_le_bytes());
    f.extend(text.as_bytes());
    f
}

fn read(s: &mut Box<dyn Both>) -> Option<(u32, Value)> {
    let mut head = [0u8; 8];
    s.read_exact(&mut head).ok()?;
    let mut body = vec![0u8; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
    s.read_exact(&mut body).ok()?;
    Some((u32::from_le_bytes(head[..4].try_into().unwrap()), json::parse(std::str::from_utf8(&body).unwrap()).unwrap()))
}

const READY: &str = r#"{"cmd":"DISPATCH","data":{"v":1,"user":{"id":"1","username":"desk","global_name":"Desk User"}},"evt":"READY","nonce":null}"#;

/// Lets one program in and posts every activity it sets (with when it came), until it leaves
/// or `leave_after` activities came.
fn serve(mut server: pipe::Server, leave_after: usize) -> (Receiver<(Instant, Value)>, std::thread::JoinHandle<pipe::Server>) {
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let mut s = server.accept();
        let (op, hello) = read(&mut s).unwrap();
        assert_eq!((op, hello.get("v").and_then(Value::as_i64), hello.get("client_id").and_then(Value::as_str)), (0, Some(1), Some("42")));
        s.write_all(&frame(1, READY)).unwrap();
        let mut n = 0;
        while let Some((op, v)) = read(&mut s) {
            assert_eq!(op, 1);
            assert_eq!(v.get("cmd").and_then(Value::as_str), Some("SET_ACTIVITY"));
            assert_eq!(v.get("args").and_then(|a| a.get("pid")).and_then(Value::as_i64), Some(std::process::id() as i64));
            // a ping comes first, and is answered with the same words
            s.write_all(&frame(3, r#"{"ping": 1}"#)).unwrap();
            let (op, pong) = read(&mut s).unwrap();
            assert_eq!((op, pong.get("ping").and_then(Value::as_i64)), (4, Some(1)));
            let nonce = v.get("nonce").and_then(Value::as_str).unwrap();
            s.write_all(&frame(1, &format!(r#"{{"cmd":"SET_ACTIVITY","data":{{}},"evt":null,"nonce":"{nonce}"}}"#))).unwrap();
            let _ = tx.send((Instant::now(), v.get("args").unwrap().get("activity").unwrap().clone()));
            n += 1;
            if n == leave_after {
                break;
            }
        }
        drop(s);
        server
    });
    (rx, t)
}

fn song(title: &str, started_ms: i64) -> Playing {
    Playing { title: title.into(), artist: "Desk Band".into(), album: "Desk Album".into(), started_ms, length_ms: 200_000, cover: String::new() }
}

fn details(v: &Value) -> &str {
    v.get("details").and_then(Value::as_str).unwrap_or("")
}

fn next(rx: &Receiver<(Instant, Value)>) -> Value {
    rx.recv_timeout(Duration::from_secs(20)).expect("an activity").1
}

fn until(p: &Presence, want: State) {
    let t0 = Instant::now();
    while p.state() != want {
        assert!(t0.elapsed() < Duration::from_secs(20), "{:?} instead of {want:?}", p.state());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_activity_as_discord_takes_it() {
    let mut p = song("One", 1_000_000);
    p.cover = "https://coverartarchive.org/release-group/x/front-500".into();
    let v = discord::activity(&p);
    let text = json::dumps(&v, json::Style::COMPACT);
    assert_eq!(
        text,
        r#"{"type":2,"status_display_type":2,"details":"One","state":"Desk Band","timestamps":{"start":1000000,"end":1200000},"assets":{"large_image":"https://coverartarchive.org/release-group/x/front-500","large_text":"Desk Album"}}"#
    );
    // no cover, artist, album or length: the icon, and nothing empty
    let v = discord::activity(&Playing { title: "U".into(), started_ms: 5, ..Default::default() });
    assert_eq!(v.get("assets").and_then(|a| a.get("large_image")).and_then(Value::as_str), Some(discord::ICON));
    assert!(v.get("state").is_none() && v.get("assets").unwrap().get("large_text").is_none());
    assert!(v.get("timestamps").unwrap().get("end").is_none());
    assert_eq!(details(&v), "U\u{200b}", "Discord takes two characters at least");
    // the longest, counted as Discord does (an emoji is two)
    for long in ["あ".repeat(300), "🎵".repeat(300)] {
        let v = discord::activity(&Playing { title: long, ..Default::default() });
        let n = details(&v).encode_utf16().count();
        assert!((127..=128).contains(&n) && details(&v).ends_with('…'), "{n}");
    }
}

#[test]
fn only_songs_with_a_title_tag_and_never_a_file_name() {
    let t = Track { path: "/home/me/Secret/07 demo.flac".into(), artist: "Desk Band".into(), duration: 60.0, ..Default::default() };
    assert_eq!(Playing::of(&t, 3.0, 10_000), None);
    let t = Track { title: " Demo ".into(), artist: String::new(), album_artist: "Desk Band".into(), ..t };
    let p = Playing::of(&t, 3.0, 10_000).unwrap();
    assert_eq!((p.title.as_str(), p.artist.as_str(), p.started_ms, p.length_ms), ("Demo", "Desk Band", 7_000, 60_000));
    assert!(!json::dumps(&discord::activity(&p), json::Style::COMPACT).contains("Secret"));
    assert!(p.same(&Playing { started_ms: 8_000, ..p.clone() }) && !p.same(&Playing { started_ms: 30_000, ..p.clone() }), "a seek");
}

#[test]
fn the_profile_follows_the_player() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = pipe::name("follow");
    std::env::set_var(discord::PIPE_ENV, &path);

    // no Discord yet: it says so, and looks again
    let p = Presence::start("42".into(), QUICK, || {});
    p.set(Some(song("One", 1000)));
    until(&p, State::NotRunning);
    let (rx, left) = serve(pipe::Server::new(&path), 0);
    assert_eq!(details(&next(&rx)), "One");
    until(&p, State::Connected("Desk User".into()));

    // skipping through songs shows the one it ends on
    for t in ["Two", "Three", "Four"] {
        p.set(Some(song(t, 2000)));
    }
    assert_eq!(details(&next(&rx)), "Four");
    // the same start again tells nothing new; a seek does, and not at once after the last
    p.set(Some(song("Four", 2500)));
    p.set(Some(song("Four", 90_000)));
    let (_, v) = rx.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(v.get("timestamps").unwrap().get("start").and_then(Value::as_i64), Some(90_000));
    // it is said again now and then
    assert_eq!(details(&next(&rx)), "Four");
    // paused: taken away
    p.set(None);
    assert!(next(&rx).is_null());
    // turned off while something is shown: taken away too, and the connection ends
    p.set(Some(song("Five", 1)));
    assert_eq!(details(&next(&rx)), "Five");
    drop(p);
    let mut last = Value::Bool(false);
    loop {
        match rx.recv_timeout(Duration::from_secs(20)) {
            Ok((_, v)) => last = v,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(e) => panic!("still connected: {e}"),
        }
    }
    assert!(last.is_null(), "{last:?}");
    drop(left.join().unwrap());
    std::env::remove_var(discord::PIPE_ENV);
}

#[test]
fn updates_keep_their_distance() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = pipe::name("gap");
    std::env::set_var(discord::PIPE_ENV, &path);
    let (rx, left) = serve(pipe::Server::new(&path), 0);
    let p = Presence::start("42".into(), QUICK, || {});
    let mut at = vec![];
    for i in 0..4 {
        p.set(Some(song(&format!("Song {i}"), i)));
        let (t, v) = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(details(&v), format!("Song {i}"));
        at.push(t);
    }
    for w in at.windows(2) {
        assert!(w[1] - w[0] >= QUICK.gap - Duration::from_millis(40), "{:?}", w[1] - w[0]);
    }
    let t = Timing::default();
    assert!(t.gap.as_secs_f64() * 5.0 >= 20.0, "five updates in 20 seconds at most");
    drop(p);
    let _ = left.join();
    std::env::remove_var(discord::PIPE_ENV);
}

#[test]
fn a_discord_started_anew_shows_the_song_too() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = pipe::name("anew");
    std::env::set_var(discord::PIPE_ENV, &path);
    let (rx, left) = serve(pipe::Server::new(&path), 1);
    let p = Presence::start("42".into(), QUICK, || {});
    p.set(Some(song("One", 1000)));
    assert_eq!(details(&next(&rx)), "One");
    let (rx, _left) = serve(left.join().unwrap(), 0); // Discord closed, and is there again
    assert_eq!(details(&next(&rx)), "One", "without a new song");
    until(&p, State::Connected("Desk User".into()));
    drop(p);
    std::env::remove_var(discord::PIPE_ENV);
}

#[test]
fn a_refusal_says_why() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = pipe::name("refuse");
    std::env::set_var(discord::PIPE_ENV, &path);
    let mut server = pipe::Server::new(&path);
    let t = std::thread::spawn(move || {
        let mut s = server.accept();
        read(&mut s).unwrap();
        s.write_all(&frame(2, r#"{"code": 4000, "message": "Invalid Client ID"}"#)).unwrap();
        let _ = read(&mut s); // until the program has read it and left
    });
    let woken = Arc::new(Mutex::new(0));
    let w = woken.clone();
    let p = Presence::start("42".into(), Timing { refused: Duration::from_secs(60), ..QUICK }, move || *w.lock().unwrap() += 1);
    until(&p, State::Refused("Invalid Client ID".into()));
    t.join().unwrap();
    assert_eq!(p.state(), State::Refused("Invalid Client ID".into()));
    assert!(*woken.lock().unwrap() >= 1, "Settings is drawn again");
    drop(p);
    std::env::remove_var(discord::PIPE_ENV);
}

#[test]
fn covers_are_addresses_at_the_archive_asked_once() {
    let tmp = std::env::temp_dir().join(format!("ump-discord-covers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let store = InfoStore::open(Some(&tmp.join("library.sqlite"))).unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let (a, b) = (asked.clone(), asked.clone());
    let mut mb = MusicBrainzClient::new("http://127.0.0.1:9").with_min_interval(0.0).with_transport(Box::new(move |url, _, _| {
        a.lock().unwrap().push(url.to_string());
        let group = |id: &str, title: &str| {
            format!(r#"{{"release-groups":[{{"id":"{id}","title":"{title}","score":100,"artist-credit":[{{"name":"Desk Band","artist":{{"id":"a","name":"Desk Band"}}}}]}}]}}"#)
        };
        let body = if url.contains("Bare") { group("bare", "Bare Album") } else { group("desk", "Desk Album") };
        Ok((200, vec![], body.into_bytes()))
    }));
    let mut art = CoverArtClient::new(Some("https://covers.example")).with_transport(Box::new(move |url, _, _| {
        b.lock().unwrap().push(url.to_string());
        if url.contains("/bare/") {
            return Ok((404, vec![], vec![]));
        }
        Ok((200, vec![], b"\x89PNG\r\n\x1a\n and the picture".to_vec()))
    }));
    let want = Some("https://covers.example/release-group/desk/front-500".to_string());
    let mut ask = |album: &str| discord::cover_address(Some(&store), &mut mb, &mut art, album, "Desk Band").unwrap();
    assert_eq!(ask("Desk Album"), want);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(asked.lock().unwrap()[1], want.clone().unwrap(), "the address Discord gets is the one checked");
    assert_eq!(ask("Desk Album"), want);
    assert_eq!(ask("Bare Album"), None, "no cover there");
    assert_eq!(ask("Bare Album"), None);
    assert_eq!(ask("Another Album"), None, "MusicBrainz's best guess is another album");
    assert_eq!(asked.lock().unwrap().len(), 5, "each album asked once");
    drop(store);
    let _ = std::fs::remove_dir_all(&tmp);
}
