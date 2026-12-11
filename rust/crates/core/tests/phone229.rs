//! 2.29 (issue #13 item 26, a phone as a remote): the controlled player's server answers `/`
//! with a page for a phone's browser.  On 127.0.0.1: the page needs no token, loads nothing
//! from elsewhere (its Content-Security-Policy), speaks the app's language, names every text
//! it shows in `PAGE_TEXTS` (or the server's `SENTENCES`), and a phone pairs with the code
//! and controls the player with the same requests as another copy of the app.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use realhires::musiclib::Track;
use realhires::netshare;
use realhires::remote::{self, Command as Cmd, Hub, Song, Status};

/// One HTTP request to 127.0.0.1:`port`: (status, headers in lower case, body).
fn http(port: u16, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut out = vec![];
    s.read_to_end(&mut out).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    (code, head.to_ascii_lowercase(), body.to_string())
}

fn tracks() -> Vec<Track> {
    ["One", "Two", "Three"]
        .iter()
        .enumerate()
        .map(|(i, t)| Track { path: format!("/music/Desk Album/0{} {t}.flac", i + 1), title: t.to_string(), artist: "Desk Band".into(), album: "Desk Album".into(), track: i as i64 + 1, duration: 200.0, ..Default::default() })
        .collect()
}

fn start(hub: std::sync::Arc<Hub>) -> remote::Server {
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("phone-test"), covers: None };
    remote::Server::start(cfg, hub).unwrap()
}

/// The texts the page shows: `t("…")` in its script and `data-t="…"` in its elements.
fn texts_of(page: &str) -> Vec<String> {
    let mut out = vec![];
    for (open, close) in [("t(\"", '"'), ("data-t=\"", '"')] {
        let mut rest = page;
        while let Some(i) = rest.find(open) {
            // (`t(` itself, not the end of `split(` or `toast(`)
            let own = rest[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
            rest = &rest[i + open.len()..];
            let end = rest.find(close).unwrap();
            if own {
                out.push(rest[..end].to_string());
            }
        }
    }
    out
}

#[test]
fn the_phone_page_is_served_and_pairs_229() {
    let tracks = tracks();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    hub.set_status(Status { name: "Office PC".into(), song: Some(Song::of(&tracks[0])), playing: true, position: 12.0, volume: 0.5, up_next: vec![Song::of(&tracks[1])], up_next_count: 1, ..Default::default() });
    let server = start(hub.clone());
    let port = server.port;

    // ---- the page: no token needed, nothing loaded from elsewhere, English at first
    let (code, head, page) = http(port, "GET", "/", None, "");
    assert_eq!(code, 200);
    assert!(head.contains("content-type: text/html; charset=utf-8"), "{head}");
    assert!(head.contains("content-security-policy: default-src 'none'; connect-src 'self'"), "{head}");
    assert!(page.contains("<html lang=\"en\">"));
    assert!(!page.contains("http://") && !page.contains("https://"), "the page loads nothing from elsewhere");
    assert_eq!(http(port, "GET", "/remote", None, "").0, 200);
    // every text it shows is one the app translates
    let shown = texts_of(&page);
    assert!(shown.len() > 20, "{shown:?}");
    for t in &shown {
        assert!(remote::PAGE_TEXTS.contains(&t.as_str()) || remote::SENTENCES.contains(&t.as_str()), "{t:?} is not in PAGE_TEXTS");
    }
    for t in remote::PAGE_TEXTS {
        assert!(t == "Universal Music Player" || shown.iter().any(|s| s == t), "{t:?} is in PAGE_TEXTS but not on the page");
    }

    // ---- in the app's language; a text cannot end the page's script
    hub.set_page_texts("ja", vec![("Pair this phone".into(), "このスマートフォンをペアリング".into()), ("Pair".into(), "</script><b>x".into())]);
    let (_, _, page) = http(port, "GET", "/", None, "");
    assert!(page.contains("<html lang=\"ja\">"));
    // (as JSON escapes, which a script reads as the same text)
    let ja = realhires::json::dumps(&realhires::json::Value::Str("このスマートフォンをペアリング".into()), realhires::json::Style::COMPACT);
    assert!(page.contains(&ja), "{ja}");
    assert!(!page.contains("</script><b>x") && page.contains("<\\/script><b>x"));

    // ---- nothing without pairing
    assert_eq!(http(port, "GET", "/status", None, "").0, 401);
    assert_eq!(http(port, "POST", "/pair", None, r#"{"code":"000000","name":"iPhone","id":"phone-1"}"#).0, 403, "no code shown");

    // ---- pairing with the code the computer shows, as the page sends it
    let digits = hub.new_code();
    let (code, _, body) = http(port, "POST", "/pair", None, &format!(r#"{{"code":"{} {}","name":"iPhone","id":"phone-1"}}"#, &digits[..3], &digits[3..]));
    assert_eq!(code, 200, "{body}");
    let v = realhires::json::parse(&body).unwrap();
    let token = v.get("token").and_then(|t| t.as_str()).unwrap().to_string();
    assert_eq!(v.get("name").and_then(|t| t.as_str()), Some("Office PC"));
    let paired = hub.paired();
    assert_eq!((paired[0].name.as_str(), paired[0].id.as_str()), ("iPhone", "phone-1"));

    // ---- then the same requests as another copy of the app
    let (code, _, body) = http(port, "GET", "/status", Some(&token), "");
    assert_eq!(code, 200);
    assert_eq!(Status::from_json(&body).unwrap().song.unwrap().title, "One");
    let (code, _, body) = http(port, "GET", "/search?q=thr", Some(&token), "");
    assert_eq!(code, 200);
    assert!(body.contains("\"Three\"") && !body.contains("/music/"), "codes, never paths: {body}");
    let three = Song::of(&tracks[2]).code;
    for cmd in [r#"{"do":"play_pause"}"#, r#"{"do":"seek","seconds":30}"#, r#"{"do":"volume","value":0.25}"#, r#"{"do":"jump","index":0}"#] {
        assert_eq!(http(port, "POST", "/command", Some(&token), cmd).0, 200, "{cmd}");
    }
    assert_eq!(http(port, "POST", "/command", Some(&token), &format!(r#"{{"do":"play_next","codes":["{three}"]}}"#)).0, 200);
    assert_eq!(hub.take_commands(), vec![Cmd::PlayPause, Cmd::Seek(30.0), Cmd::Volume(0.25), Cmd::Jump(0), Cmd::PlayNext(vec![three])]);

    // ---- removed on the computer: the phone is told to pair again
    hub.forget("phone-1");
    assert_eq!(http(port, "GET", "/status", Some(&token), "").0, 401);
    server.stop();
}

/// For trying the page in a browser by hand: `cargo test --release -p realhires-core --test
/// phone229 -- --ignored --nocapture`, then open the address it prints and type the code.
#[test]
#[ignore]
fn phone_page_for_a_browser() {
    let tracks = tracks();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    let server = start(hub.clone());
    let code = hub.new_code();
    println!("PHONE http://127.0.0.1:{}/ CODE {code}", server.port);
    let secs: u64 = std::env::var("PHONE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    let mut status = Status { name: "Office PC".into(), song: Some(Song::of(&tracks[0])), playing: true, position: 12.0, volume: 0.5, up_next: vec![Song::of(&tracks[1]), Song::of(&tracks[2])], up_next_count: 5, ..Default::default() };
    for _ in 0..secs * 4 {
        for c in hub.take_commands() {
            println!("COMMAND {c:?}");
            match c {
                Cmd::PlayPause => status.playing = !status.playing,
                Cmd::Seek(s) => status.position = s,
                Cmd::Volume(v) => status.volume = v,
                _ => {}
            }
        }
        if status.playing {
            status.position += 0.25;
        }
        hub.set_status(status.clone());
        std::thread::sleep(Duration::from_millis(250));
    }
    server.stop();
}
