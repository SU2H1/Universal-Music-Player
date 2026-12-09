//! Network audio players (2.13, issue #13 item 10, second batch): UPnP / DLNA
//! MediaRenderer:1 devices on the local network (a network speaker, an AV receiver, a TV,
//! a streamer, or a program such as another media player acting as one) that the app sends
//! its songs to instead of playing them on this computer.
//!
//! * `find_players()` asks the local network for them (SSDP) and reads their descriptions;
//! * `NetPlayer` drives one through its AVTransport (`load()`, `play()`, `pause()`,
//!   `seek()`, `stop()`, `status()`), its RenderingControl (`set_volume()`) and its
//!   ConnectionManager (`sink()`: the formats it takes);
//! * `accepts()` says whether a song's format is among them, `convert_args()` makes FFmpeg
//!   turn a song it does not take into FLAC or WAV.
//!
//! Only devices on the local network are asked (`upnp::is_local_url()`), through no proxy,
//! and a song is sent as an address on this computer's media server (`netshare::Server`),
//! which names it by a code (`netshare::song_hash()`), never by its path.
//!
//! `FakePlayer` is a small MediaRenderer on 127.0.0.1 for the tests: it reads the songs it is
//! sent from their addresses and plays them against a clock.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::upnp::{self, child_text, join_url, soap_call, CONNECTION_MANAGER};

pub const MEDIA_RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
pub const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
pub const RENDERING_CONTROL: &str = "urn:schemas-upnp-org:service:RenderingControl:1";

/// A network audio player's description: its name and where its services answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetPlayer {
    pub location: String,
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub udn: String,
    /// the AVTransport's control address
    pub transport: String,
    /// the RenderingControl's control address ("" when it has none: no volume)
    pub rendering: String,
    /// the ConnectionManager's control address ("" when it has none)
    pub connection: String,
}

/// What a network player says it is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// PLAYING, PAUSED_PLAYBACK, STOPPED, TRANSITIONING, NO_MEDIA_PRESENT (UPnP's words)
    pub state: String,
    /// seconds into the song
    pub position: f64,
    /// the song's length in seconds (0: unknown)
    pub duration: f64,
    /// the address it plays
    pub uri: String,
}

impl Status {
    pub fn playing(&self) -> bool {
        self.state == "PLAYING"
    }

    pub fn paused(&self) -> bool {
        self.state == "PAUSED_PLAYBACK" || self.state == "PAUSED_RECORDING"
    }

    /// Stopped, or with nothing to play.
    pub fn stopped(&self) -> bool {
        self.state == "STOPPED" || self.state == "NO_MEDIA_PRESENT"
    }
}

/// A description document read as a network player: the first device (or embedded device)
/// with an AVTransport.  An error is a sentence for the user.
pub fn parse_player(location: &str, xml: &str) -> Result<NetPlayer, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("The network player's description could not be read ({e})."))?;
    let root = doc.root_element();
    let base = child_text(root, "URLBase").map(str::trim).filter(|b| !b.is_empty()).unwrap_or(location).to_string();
    for dev in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "device") {
        let Some(list) = dev.children().find(|c| c.is_element() && c.tag_name().name() == "serviceList") else { continue };
        let control = |kind: &str| {
            list.children()
                .filter(|c| c.is_element())
                .find(|s| child_text(*s, "serviceType").is_some_and(|t| t.trim().starts_with(kind)))
                .and_then(|s| child_text(s, "controlURL"))
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .map(|c| join_url(&base, &c))
                .unwrap_or_default()
        };
        let transport = control("urn:schemas-upnp-org:service:AVTransport:");
        if transport.is_empty() {
            continue;
        }
        let text = |name: &str| child_text(dev, name).unwrap_or("").trim().to_string();
        return Ok(NetPlayer {
            location: location.to_string(),
            name: text("friendlyName"),
            manufacturer: text("manufacturer"),
            model: text("modelName"),
            udn: text("UDN"),
            transport,
            rendering: control("urn:schemas-upnp-org:service:RenderingControl:"),
            connection: control("urn:schemas-upnp-org:service:ConnectionManager:"),
        });
    }
    Err("The device is not a network player: it has no AVTransport.".into())
}

/// Reads a network player's description from `location` (an address on the local network).
pub fn describe_player(location: &str) -> Result<NetPlayer, String> {
    parse_player(location, &upnp::get_text(location)?)
}

/// The network players that answer within `wait` (or the one at `target`, for the tests),
/// each described, in the order they answered; devices that are not players are left out.
pub fn find_players(wait: Duration, target: Option<SocketAddr>) -> Result<Vec<NetPlayer>, String> {
    let found = upnp::discover(MEDIA_RENDERER, wait, target)?;
    let handles: Vec<_> = found.into_iter().map(|f| std::thread::spawn(move || describe_player(&f.location))).collect();
    let mut out: Vec<NetPlayer> = vec![];
    for h in handles {
        if let Ok(Ok(p)) = h.join() {
            if !out.iter().any(|o| o.udn == p.udn && !p.udn.is_empty()) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

impl NetPlayer {
    fn transport_call(&self, action: &str, mut args: Vec<(&str, String)>) -> Result<HashMap<String, String>, String> {
        args.insert(0, ("InstanceID", "0".into()));
        soap_call(&self.transport, AV_TRANSPORT, action, &args)
    }

    /// Gives it the song at `url` with its DIDL-Lite `metadata` (it does not play yet).
    pub fn load(&self, url: &str, metadata: &str) -> Result<(), String> {
        self.transport_call("SetAVTransportURI", vec![("CurrentURI", url.to_string()), ("CurrentURIMetaData", metadata.to_string())]).map(|_| ())
    }

    pub fn play(&self) -> Result<(), String> {
        self.transport_call("Play", vec![("Speed", "1".into())]).map(|_| ())
    }

    pub fn pause(&self) -> Result<(), String> {
        self.transport_call("Pause", vec![]).map(|_| ())
    }

    pub fn stop(&self) -> Result<(), String> {
        self.transport_call("Stop", vec![]).map(|_| ())
    }

    /// Goes to `seconds` into the song.
    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        let target = upnp::format_duration(seconds.max(0.0));
        // H:MM:SS, without the milliseconds many players refuse
        let target = target.split('.').next().unwrap_or(&target).to_string();
        self.transport_call("Seek", vec![("Unit", "REL_TIME".into()), ("Target", target)]).map(|_| ())
    }

    /// What it is doing and where it is in the song.
    pub fn status(&self) -> Result<Status, String> {
        let info = self.transport_call("GetTransportInfo", vec![])?;
        let pos = self.transport_call("GetPositionInfo", vec![])?;
        let get = |m: &HashMap<String, String>, k: &str| m.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        Ok(Status {
            state: get(&info, "CurrentTransportState").to_ascii_uppercase(),
            position: upnp::parse_duration(&get(&pos, "RelTime")),
            duration: upnp::parse_duration(&get(&pos, "TrackDuration")),
            uri: get(&pos, "TrackURI"),
        })
    }

    /// Sets its volume (0..100); nothing for a player without a RenderingControl.
    pub fn set_volume(&self, percent: u32) -> Result<(), String> {
        if self.rendering.is_empty() {
            return Ok(());
        }
        soap_call(
            &self.rendering,
            RENDERING_CONTROL,
            "SetVolume",
            &[("InstanceID", "0".into()), ("Channel", "Master".into()), ("DesiredVolume", percent.min(100).to_string())],
        )
        .map(|_| ())
    }

    /// The formats it takes (its ConnectionManager's Sink protocols; empty: it does not say).
    pub fn sink(&self) -> Vec<String> {
        if self.connection.is_empty() {
            return vec![];
        }
        soap_call(&self.connection, CONNECTION_MANAGER, "GetProtocolInfo", &[])
            .ok()
            .and_then(|m| m.get("Sink").cloned())
            .map(|s| s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
            .unwrap_or_default()
    }
}

/// The MIME types one format goes by.
fn aliases(mime: &str) -> Vec<&'static str> {
    match mime {
        "audio/flac" | "audio/x-flac" => vec!["audio/flac", "audio/x-flac"],
        "audio/wav" | "audio/x-wav" | "audio/wave" => vec!["audio/wav", "audio/x-wav", "audio/wave"],
        "audio/mpeg" | "audio/mp3" => vec!["audio/mpeg", "audio/mp3"],
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "audio/aac" => vec!["audio/mp4", "audio/x-m4a", "audio/m4a", "audio/aac"],
        "audio/ogg" | "audio/x-ogg" | "application/ogg" => vec!["audio/ogg", "audio/x-ogg", "application/ogg"],
        "audio/aiff" | "audio/x-aiff" => vec!["audio/aiff", "audio/x-aiff"],
        _ => vec![],
    }
}

/// Whether a player whose Sink protocols are `sink` takes songs of `mime` over HTTP (an empty
/// list: it did not say, so it is tried).
pub fn accepts(sink: &[String], mime: &str) -> bool {
    if sink.is_empty() {
        return true;
    }
    let mime = mime.to_ascii_lowercase();
    let mut names: Vec<String> = aliases(&mime).into_iter().map(String::from).collect();
    if names.is_empty() {
        names.push(mime);
    }
    sink.iter().any(|p| {
        let parts: Vec<&str> = p.split(':').collect();
        if parts.len() < 3 || !(parts[0] == "http-get" || parts[0] == "*") {
            return false;
        }
        let m = parts[2].trim().to_ascii_lowercase();
        m == "*" || m == "audio/*" || names.iter().any(|n| *n == m)
    })
}

/// What a song the player does not take is turned into: (extension, MIME type), FLAC when
/// it takes FLAC, else WAV, else MP3 at 320 kbps; None when it takes none of them.
pub fn conversion_for(sink: &[String]) -> Option<(&'static str, &'static str)> {
    [("flac", "audio/flac"), ("wav", "audio/wav"), ("mp3", "audio/mpeg")].into_iter().find(|(_, m)| accepts(sink, m))
}

/// FFmpeg's arguments that turn `input` into `output` of kind `ext` (`conversion_for()`),
/// keeping the tags, at most 24 bits.
pub fn convert_args(input: &str, output: &str, ext: &str) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-i", input, "-map", "0:a:0", "-map_metadata", "0"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    match ext {
        "flac" => a.extend(["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"].map(String::from)),
        "wav" => a.extend(["-c:a", "pcm_s24le"].map(String::from)),
        _ => a.extend(["-c:a", "libmp3lame", "-b:a", "320k"].map(String::from)),
    }
    a.push(output.to_string());
    a
}

/// The volume a player is given for the app's gain (0..1, the slider's curve already applied).
pub fn volume_percent(gain: f32) -> u32 {
    (gain.clamp(0.0, 1.0).sqrt() * 100.0).round() as u32
}

// ------------------------------------------------------------- the fake player ---

/// What `FakePlayer` was asked and is doing (the tests read it).
#[derive(Clone, Debug, Default)]
pub struct FakeState {
    pub uri: String,
    pub metadata: String,
    pub state: String,
    /// seconds into the song when `since` was set
    pub at: f64,
    pub since: Option<Instant>,
    pub duration: f64,
    pub volume: u32,
    /// every action, as "Play", "Seek 0:00:01", "SetAVTransportURI <uri>"…
    pub actions: Vec<String>,
    /// bytes read from each address it was given
    pub fetched: HashMap<String, usize>,
    /// the Sink it answers GetProtocolInfo with
    pub sink: String,
}

impl FakeState {
    fn position(&self) -> f64 {
        let p = self.at + self.since.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0);
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }

    /// A song played to its end stops, as a real player does.
    fn tick(&mut self) {
        if self.state == "PLAYING" && self.duration > 0.0 && self.position() >= self.duration {
            self.state = "STOPPED".into();
            self.at = 0.0;
            self.since = None;
        }
    }
}

/// A MediaRenderer on 127.0.0.1 for the tests: description, AVTransport, RenderingControl,
/// ConnectionManager and an SSDP answer on its own UDP port (`ssdp`).
pub struct FakePlayer {
    pub location: String,
    pub ssdp: SocketAddr,
    pub state: Arc<Mutex<FakeState>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl FakePlayer {
    /// Starts it, named `name`, taking the formats of `sink` ("" = it does not say).
    pub fn start(name: &str, sink: &str) -> FakePlayer {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for the fake player");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a UDP port for the fake player");
        udp.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let ssdp = udp.local_addr().unwrap();
        let location = format!("http://127.0.0.1:{port}/player.xml");
        let state = Arc::new(Mutex::new(FakeState { state: "NO_MEDIA_PRESENT".into(), volume: 50, sink: sink.to_string(), ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = vec![];
        {
            let (state, stop, name) = (state.clone(), stop.clone(), name.to_string());
            threads.push(std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((s, _)) => {
                            let (state, name) = (state.clone(), name.clone());
                            std::thread::spawn(move || {
                                let _ = fake_handle(s, &state, &name);
                            });
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            }));
        }
        {
            let (stop, location) = (stop.clone(), location.clone());
            threads.push(std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while !stop.load(Ordering::Relaxed) {
                    let Ok((n, from)) = udp.recv_from(&mut buf) else { continue };
                    let text = String::from_utf8_lossy(&buf[..n]).to_string();
                    if text.starts_with("M-SEARCH") && (text.contains(MEDIA_RENDERER) || text.contains("ssdp:all")) {
                        let answer = format!(
                            "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nEXT:\r\nLOCATION: {location}\r\nSERVER: test UPnP/1.0 FakePlayer/1\r\nST: {MEDIA_RENDERER}\r\nUSN: uuid:fake-player::{MEDIA_RENDERER}\r\n\r\n"
                        );
                        let _ = udp.send_to(answer.as_bytes(), from);
                    }
                }
            }));
        }
        FakePlayer { location, ssdp, state, stop, threads }
    }

    pub fn state(&self) -> FakeState {
        let mut s = self.state.lock().unwrap();
        s.tick();
        s.clone()
    }

    pub fn position(&self) -> f64 {
        self.state.lock().unwrap().position()
    }
}

impl Drop for FakePlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn fake_description(name: &str) -> String {
    let service = |kind: &str, short: &str| {
        format!(
            "<service><serviceType>urn:schemas-upnp-org:service:{kind}:1</serviceType><serviceId>urn:upnp-org:serviceId:{kind}</serviceId>\
             <SCPDURL>/{short}.xml</SCPDURL><controlURL>/{short}/control</controlURL><eventSubURL>/{short}/event</eventSubURL></service>"
        )
    };
    format!(
        "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><specVersion><major>1</major><minor>0</minor></specVersion>\
         <device><deviceType>{MEDIA_RENDERER}</deviceType><friendlyName>{}</friendlyName><manufacturer>Test</manufacturer>\
         <modelName>Fake Speaker</modelName><UDN>uuid:fake-player</UDN><serviceList>{}{}{}</serviceList></device></root>",
        upnp::xml_escape(name),
        service("AVTransport", "avt"),
        service("RenderingControl", "rc"),
        service("ConnectionManager", "cm"),
    )
}

fn fake_handle(mut stream: TcpStream, state: &Arc<Mutex<FakeState>>, name: &str) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; len.min(1 << 20)];
    reader.read_exact(&mut body)?;
    let target = first.split_whitespace().nth(1).unwrap_or("").to_string();
    let reply = |stream: &mut TcpStream, code: u16, body: &str| {
        let head = format!("HTTP/1.1 {code} {}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if code == 200 { "OK" } else { "Error" }, body.len());
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())
    };
    if target == "/player.xml" {
        return reply(&mut stream, 200, &fake_description(name));
    }
    let Some((action, args)) = upnp::soap_args(&String::from_utf8_lossy(&body)) else { return reply(&mut stream, 400, "") };
    let service = match target.as_str() {
        "/avt/control" => AV_TRANSPORT,
        "/rc/control" => RENDERING_CONTROL,
        "/cm/control" => CONNECTION_MANAGER,
        _ => return reply(&mut stream, 404, ""),
    };
    let arg = |k: &str| args.get(k).cloned().unwrap_or_default();
    let mut s = state.lock().unwrap();
    s.tick();
    let mut out: Vec<(&str, String)> = vec![];
    match action.as_str() {
        "SetAVTransportURI" => {
            let uri = arg("CurrentURI");
            s.actions.push(format!("SetAVTransportURI {uri}"));
            // read the song from its address, as a real player does, and take its length
            // from the metadata
            let fetched = upnp::is_local_url(&uri)
                .then(|| upnp::agent().get(&uri).call().ok())
                .flatten()
                .and_then(|r| {
                    let mut v = vec![];
                    r.into_reader().read_to_end(&mut v).ok().map(|_| v.len())
                });
            let Some(n) = fetched.filter(|n| *n > 0) else {
                drop(s);
                return reply(&mut stream, 500, &upnp::soap_fault(716, "Resource not found"));
            };
            s.fetched.insert(uri.clone(), n);
            s.duration = upnp::parse_didl(&arg("CurrentURIMetaData")).ok().and_then(|e| e.first().map(|e| e.duration)).unwrap_or(0.0);
            s.metadata = arg("CurrentURIMetaData");
            s.uri = uri;
            s.state = "STOPPED".into();
            s.at = 0.0;
            s.since = None;
        }
        "Play" => {
            s.actions.push("Play".into());
            if s.uri.is_empty() {
                drop(s);
                return reply(&mut stream, 500, &upnp::soap_fault(701, "Transition not available"));
            }
            if s.state != "PLAYING" {
                s.at = s.position();
                s.since = Some(Instant::now());
                s.state = "PLAYING".into();
            }
        }
        "Pause" => {
            s.actions.push("Pause".into());
            s.at = s.position();
            s.since = None;
            s.state = "PAUSED_PLAYBACK".into();
        }
        "Stop" => {
            s.actions.push("Stop".into());
            s.at = 0.0;
            s.since = None;
            s.state = "STOPPED".into();
        }
        "Seek" => {
            let t = arg("Target");
            s.actions.push(format!("Seek {t}"));
            s.at = upnp::parse_duration(&t);
            if s.since.is_some() {
                s.since = Some(Instant::now());
            }
        }
        "GetTransportInfo" => {
            out = vec![("CurrentTransportState", s.state.clone()), ("CurrentTransportStatus", "OK".into()), ("CurrentSpeed", "1".into())];
        }
        "GetPositionInfo" => {
            out = vec![
                ("Track", "1".into()),
                ("TrackDuration", upnp::format_duration(s.duration)),
                ("TrackMetaData", String::new()),
                ("TrackURI", s.uri.clone()),
                ("RelTime", upnp::format_duration(s.position())),
                ("AbsTime", "NOT_IMPLEMENTED".into()),
                ("RelCount", "2147483647".into()),
                ("AbsCount", "2147483647".into()),
            ];
        }
        "SetVolume" => {
            s.volume = arg("DesiredVolume").parse().unwrap_or(s.volume);
            let v = s.volume;
            s.actions.push(format!("SetVolume {v}"));
        }
        "GetVolume" => out = vec![("CurrentVolume", s.volume.to_string())],
        "GetProtocolInfo" => out = vec![("Source", String::new()), ("Sink", s.sink.clone())],
        _ => {
            drop(s);
            return reply(&mut stream, 500, &upnp::soap_fault(401, "Invalid Action"));
        }
    }
    drop(s);
    reply(&mut stream, 200, &upnp::soap_response(service, &action, &out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_players_formats_and_what_a_song_is_turned_into() {
        let sink: Vec<String> = ["http-get:*:audio/x-flac:*", "http-get:*:audio/mpeg:DLNA.ORG_PN=MP3", "rtsp-rtp-udp:*:audio/wav:*"].map(String::from).to_vec();
        assert!(accepts(&sink, "audio/flac") && accepts(&sink, "audio/mpeg"));
        assert!(!accepts(&sink, "audio/wav"), "only over HTTP");
        assert!(!accepts(&sink, "audio/mp4"));
        assert!(accepts(&[], "audio/x-dsf"), "a player that does not say is tried");
        assert!(accepts(&["http-get:*:*:*".to_string()], "audio/x-dsf"));
        assert_eq!(conversion_for(&sink), Some(("flac", "audio/flac")));
        assert_eq!(conversion_for(&["http-get:*:audio/L16:*".to_string(), "http-get:*:audio/wav:*".to_string()]), Some(("wav", "audio/wav")));
        assert_eq!(conversion_for(&["http-get:*:video/mp4:*".to_string()]), None);
        let a = convert_args("/m/a.dsf", "/tmp/x.flac", "flac");
        assert!(a.windows(2).any(|w| w == ["-c:a", "flac"]) && a.last().unwrap() == "/tmp/x.flac");
        assert_eq!(volume_percent(1.0), 100);
        assert_eq!(volume_percent(0.0), 0);
        assert_eq!(volume_percent(0.25), 50);
    }

    #[test]
    fn a_players_description_is_read() {
        let xml = fake_description("Living Room");
        let p = parse_player("http://192.168.1.20:8080/d.xml", &xml).unwrap();
        assert_eq!(p.name, "Living Room");
        assert_eq!(p.transport, "http://192.168.1.20:8080/avt/control");
        assert_eq!(p.rendering, "http://192.168.1.20:8080/rc/control");
        assert_eq!(p.connection, "http://192.168.1.20:8080/cm/control");
        let server = "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><friendlyName>NAS</friendlyName>\
                      <serviceList><service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/cd</controlURL></service></serviceList></device></root>";
        assert!(parse_player("http://192.168.1.21/d.xml", server).is_err(), "a media server is not a player");
    }
}
