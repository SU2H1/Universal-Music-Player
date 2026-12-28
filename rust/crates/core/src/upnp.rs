//! Music on the local network (2.13, issue #13 item 10): the UPnP / DLNA parts that the
//! library sharing server (`netshare`) and the player that browses other computers share.
//!
//! * SSDP, the discovery protocol: M-SEARCH requests and their answers, NOTIFY messages.
//! * DIDL-Lite, the XML a ContentDirectory answers a Browse with (written by `netshare`,
//!   read here into [`Entry`]s), and the SOAP envelopes around it.
//! * A small HTTP client for addresses on the local network only ([`is_local`]): the
//!   description of a media server and its ContentDirectory's Browse.
//!
//! Nothing here leaves the local network: an answer whose address is not a private,
//! link-local or loopback one is ignored, and no proxy is ever used.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::musiclib::Track;

pub const SSDP_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
pub const SSDP_PORT: u16 = 1900;
pub const MEDIA_SERVER: &str = "urn:schemas-upnp-org:device:MediaServer:1";
pub const CONTENT_DIRECTORY: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
pub const CONNECTION_MANAGER: &str = "urn:schemas-upnp-org:service:ConnectionManager:1";
/// The model name this app's server gives, so another copy knows it.
pub const MODEL_NAME: &str = crate::APP_NAME;
/// How long a Browse may take before the other computer counts as not answering.
pub const TIMEOUT: Duration = Duration::from_secs(8);
/// The most entries read from one container (pages of `PAGE`).
pub const MAX_ENTRIES: usize = 50_000;
const PAGE: usize = 500;

/// Whether an address is on the local network: private (10/8, 172.16/12, 192.168/16),
/// link-local, loopback, or an IPv6 unique-local or link-local one.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// The parts of an `http://` URL: (host, port, path with its query).  None for any other
/// scheme or a URL without a host.
pub fn split_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("HTTP://"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    if hostport.is_empty() || hostport.contains('@') {
        return None;
    }
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        let end = h.find(']')?;
        let port = h[end + 1..].strip_prefix(':').map(|p| p.parse().ok()).unwrap_or(Some(80))?;
        (h[..end].to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()?),
            None => (hostport.to_string(), 80),
        }
    };
    if host.is_empty() {
        return None;
    }
    Some((host, port, path))
}

/// Whether a URL is an `http://` one whose host is an address on the local network.
pub fn is_local_url(url: &str) -> bool {
    split_url(url).and_then(|(h, _, _)| h.parse::<IpAddr>().ok()).is_some_and(is_local)
}

/// Whether a song's path is a song of another computer (an `http://` address) rather than
/// a file: such songs are played, never changed, and kept out of this library's history.
pub fn is_network_path(path: &str) -> bool {
    path.starts_with("http://") || path.starts_with("https://")
}

/// `rel` read against `base` (a description's URLBase or its own address).
pub fn join_url(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let Some((host, port, path)) = split_url(base) else { return rel.to_string() };
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    if rel.starts_with('/') {
        return format!("http://{host}:{port}{rel}");
    }
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    format!("http://{host}:{port}{dir}{rel}")
}

/// The covers the servers offer for their songs (song address -> cover address), so that
/// `covers` can show a song of another computer with its cover.
static ART: std::sync::OnceLock<std::sync::Mutex<HashMap<String, String>>> = std::sync::OnceLock::new();

/// Remembers the cover a server offers for the song at `url`.
pub fn remember_art(url: &str, art: &str) {
    if art.is_empty() || !is_local_url(art) {
        return;
    }
    let mut map = ART.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 200_000 {
        map.clear();
    }
    map.insert(url.to_string(), art.to_string());
}

/// 2.56: ... the picture file an add-on gives for the address it plays ("": none any more).
pub fn remember_picture(url: &str, file: &str) {
    let mut map = ART.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if std::path::Path::new(file).is_file() {
        map.insert(url.to_string(), file.to_string());
    } else {
        map.remove(url);
    }
}

/// The cover address remembered for the song at `url`.
pub fn art_of(url: &str) -> Option<String> {
    ART.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).get(url).cloned()
}

// ------------------------------------------------------------------- XML ---

/// Text made safe for XML (element text and attribute values).
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // characters XML 1.0 does not allow
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// A length as UPnP writes it: H:MM:SS.mmm.
pub fn format_duration(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// A UPnP length (H+:MM:SS[.F+], also MM:SS) in seconds; 0 when it cannot be read.
pub fn parse_duration(text: &str) -> f64 {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let mut seconds = 0.0;
    for p in &parts {
        let Ok(v) = p.trim().parse::<f64>() else { return 0.0 };
        seconds = seconds * 60.0 + v;
    }
    if parts.len() > 3 || !seconds.is_finite() {
        return 0.0;
    }
    seconds
}

pub(crate) fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children().find(|c| c.is_element() && c.tag_name().name() == name).and_then(|c| c.text())
}

// ------------------------------------------------------------- DIDL-Lite ---

/// One entry of a ContentDirectory: a container (album, artist, folder…) or a song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub parent: String,
    pub title: String,
    pub container: bool,
    pub child_count: Option<usize>,
    /// upnp:class, such as object.container.album.musicAlbum or object.item.audioItem.musicTrack
    pub class: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub composer: String,
    pub track: i64,
    pub disc: i64,
    pub year: String,
    /// upnp:albumArtURI
    pub art: String,
    /// the address the song plays from (its first http-get audio resource)
    pub url: String,
    pub mime: String,
    pub size: i64,
    pub duration: f64,
    pub rate: i64,
    pub bits: i64,
    pub channels: i64,
    /// bytes per second, as UPnP gives it
    pub bitrate: i64,
}

impl Entry {
    /// Whether the entry is a song that can be played.
    pub fn playable(&self) -> bool {
        !self.container && !self.url.is_empty() && (self.class.starts_with("object.item.audioItem") || self.mime.starts_with("audio/"))
    }

    /// The song as a library track (its path is the address it plays from).
    pub fn to_track(&self) -> Track {
        let ext = extension_of_mime(&self.mime);
        Track {
            path: self.url.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            genre: self.genre.clone(),
            wiki_genre: String::new(),
            composer: self.composer.clone(),
            disc: self.disc,
            track: self.track,
            year: self.year.clone(),
            duration: self.duration,
            codec: ext.to_string(),
            sample_rate: self.rate,
            bits: self.bits,
            is_float: false,
            is_lossy: matches!(ext, "mp3" | "aac" | "ogg" | "opus" | "wma"),
            channels: self.channels,
            bit_rate: self.bitrate * 8,
            size: self.size,
            mtime_ns: 0,
            added: 0,
        }
    }
}

/// The MIME type of an audio file's extension (what DLNA players expect).
pub fn mime_of(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().trim_start_matches('.') {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" | "alac" | "m4b" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" | "wave" | "w64" | "rf64" => "audio/wav",
        "aif" | "aiff" | "aifc" => "audio/aiff",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wma" => "audio/x-ms-wma",
        "ape" => "audio/x-ape",
        "wv" => "audio/x-wavpack",
        "dsf" => "audio/x-dsf",
        "dff" => "audio/x-dff",
        "mka" => "audio/x-matroska",
        "tta" => "audio/x-tta",
        "mpc" => "audio/x-musepack",
        "ac3" => "audio/ac3",
        "dts" => "audio/vnd.dts",
        "caf" => "audio/x-caf",
        "tak" => "audio/x-tak",
        _ => "application/octet-stream",
    }
}

/// The usual extension of an audio MIME type ("" when unknown).
pub fn extension_of_mime(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/aac" => "aac",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        "audio/ogg" | "audio/x-ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/x-ms-wma" => "wma",
        "audio/x-ape" => "ape",
        "audio/x-wavpack" => "wv",
        "audio/x-dsf" => "dsf",
        "audio/x-dff" => "dff",
        "audio/x-matroska" => "mka",
        _ => "",
    }
}

/// The DLNA protocolInfo of a song's resource.
pub fn protocol_info(mime: &str) -> String {
    format!("http-get:*:{mime}:DLNA.ORG_OP=01;DLNA.ORG_FLAGS=01700000000000000000000000000000")
}

/// A DIDL-Lite document of the given `<container>`/`<item>` elements.
pub fn didl(elements: &[String]) -> String {
    let mut out = String::from(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\">",
    );
    for e in elements {
        out.push_str(e);
    }
    out.push_str("</DIDL-Lite>");
    out
}

/// One `<container>` of a DIDL-Lite document.
pub fn didl_container(id: &str, parent: &str, title: &str, class: &str, children: usize, artist: &str, art: &str) -> String {
    let mut out = format!(
        "<container id=\"{}\" parentID=\"{}\" restricted=\"1\" searchable=\"0\" childCount=\"{children}\"><dc:title>{}</dc:title><upnp:class>{}</upnp:class>",
        xml_escape(id),
        xml_escape(parent),
        xml_escape(title),
        xml_escape(class)
    );
    if !artist.is_empty() {
        out.push_str(&format!("<upnp:artist>{0}</upnp:artist><dc:creator>{0}</dc:creator>", xml_escape(artist)));
    }
    if !art.is_empty() {
        out.push_str(&format!("<upnp:albumArtURI dlna:profileID=\"PNG_TN\">{}</upnp:albumArtURI>", xml_escape(art)));
    }
    out.push_str("</container>");
    out
}

/// One song `<item>` of a DIDL-Lite document: the entry's fields, its `url` as the resource.
pub fn didl_item(e: &Entry) -> String {
    let x = xml_escape;
    let mut out = format!(
        "<item id=\"{}\" parentID=\"{}\" restricted=\"1\"><dc:title>{}</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class>",
        x(&e.id),
        x(&e.parent),
        x(&e.title)
    );
    if !e.artist.is_empty() {
        out.push_str(&format!("<upnp:artist>{0}</upnp:artist><dc:creator>{0}</dc:creator>", x(&e.artist)));
    }
    if !e.album_artist.is_empty() {
        out.push_str(&format!("<upnp:artist role=\"AlbumArtist\">{}</upnp:artist>", x(&e.album_artist)));
    }
    if !e.composer.is_empty() {
        out.push_str(&format!("<upnp:author role=\"Composer\">{}</upnp:author>", x(&e.composer)));
    }
    if !e.album.is_empty() {
        out.push_str(&format!("<upnp:album>{}</upnp:album>", x(&e.album)));
    }
    if !e.genre.is_empty() {
        out.push_str(&format!("<upnp:genre>{}</upnp:genre>", x(&e.genre)));
    }
    if e.track > 0 {
        out.push_str(&format!("<upnp:originalTrackNumber>{}</upnp:originalTrackNumber>", e.track));
    }
    if e.disc > 0 {
        out.push_str(&format!("<upnp:originalDiscNumber>{}</upnp:originalDiscNumber>", e.disc));
    }
    let year: String = e.year.chars().take(4).collect();
    if year.len() == 4 && year.chars().all(|c| c.is_ascii_digit()) {
        out.push_str(&format!("<dc:date>{year}-01-01</dc:date>"));
    }
    if !e.art.is_empty() {
        out.push_str(&format!("<upnp:albumArtURI dlna:profileID=\"PNG_TN\">{}</upnp:albumArtURI>", x(&e.art)));
    }
    let mut res = format!("<res protocolInfo=\"{}\"", x(&protocol_info(&e.mime)));
    if e.size > 0 {
        res.push_str(&format!(" size=\"{}\"", e.size));
    }
    if e.duration > 0.0 {
        res.push_str(&format!(" duration=\"{}\"", format_duration(e.duration)));
    }
    if e.rate > 0 {
        res.push_str(&format!(" sampleFrequency=\"{}\"", e.rate));
    }
    if e.bits > 0 {
        res.push_str(&format!(" bitsPerSample=\"{}\"", e.bits));
    }
    if e.channels > 0 {
        res.push_str(&format!(" nrAudioChannels=\"{}\"", e.channels));
    }
    if e.bitrate > 0 {
        res.push_str(&format!(" bitrate=\"{}\"", e.bitrate));
    }
    out.push_str(&format!("{res}>{}</res></item>", x(&e.url)));
    out
}

/// The entries of a DIDL-Lite document (an unreadable one gives an error).
pub fn parse_didl(xml: &str) -> Result<Vec<Entry>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("The list from the other device could not be read ({e})."))?;
    let mut out = vec![];
    for node in doc.root_element().children().filter(|n| n.is_element()) {
        let container = match node.tag_name().name() {
            "container" => true,
            "item" => false,
            _ => continue,
        };
        let mut e = Entry {
            id: node.attribute("id").unwrap_or("").to_string(),
            parent: node.attribute("parentID").unwrap_or("").to_string(),
            container,
            child_count: node.attribute("childCount").and_then(|c| c.trim().parse().ok()),
            ..Default::default()
        };
        for c in node.children().filter(|c| c.is_element()) {
            let text = c.text().unwrap_or("").trim();
            match c.tag_name().name() {
                "title" => e.title = text.to_string(),
                "class" => e.class = text.to_string(),
                "artist" => match c.attribute("role").unwrap_or("") {
                    r if r.eq_ignore_ascii_case("AlbumArtist") => e.album_artist = text.to_string(),
                    "" | "Performer" | "performer" if e.artist.is_empty() => e.artist = text.to_string(),
                    _ => {}
                },
                "creator" if e.artist.is_empty() => e.artist = text.to_string(),
                "author" if c.attribute("role").is_some_and(|r| r.eq_ignore_ascii_case("Composer")) => e.composer = text.to_string(),
                "album" => e.album = text.to_string(),
                "genre" if e.genre.is_empty() => e.genre = text.to_string(),
                "originalTrackNumber" => e.track = text.parse().unwrap_or(0),
                "originalDiscNumber" => e.disc = text.parse().unwrap_or(0),
                "date" => e.year = text.chars().take(4).collect(),
                "albumArtURI" if e.art.is_empty() => e.art = text.to_string(),
                "res" if e.url.is_empty() => {
                    let info = c.attribute("protocolInfo").unwrap_or("");
                    let mut parts = info.split(':');
                    let (proto, _, mime) = (parts.next().unwrap_or(""), parts.next(), parts.next().unwrap_or(""));
                    if proto != "http-get" || !(mime.starts_with("audio/") || mime == "application/octet-stream") {
                        continue;
                    }
                    e.url = text.to_string();
                    e.mime = mime.to_string();
                    let num = |a: &str| c.attribute(a).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
                    e.size = num("size");
                    e.rate = num("sampleFrequency");
                    e.bits = num("bitsPerSample");
                    e.channels = num("nrAudioChannels");
                    e.bitrate = num("bitrate");
                    e.duration = c.attribute("duration").map(parse_duration).unwrap_or(0.0);
                }
                _ => {}
            }
        }
        out.push(e);
    }
    Ok(out)
}

// ------------------------------------------------------------------ SOAP ---

/// A SOAP request body for `action` of `service` with its arguments in order.
pub fn soap_request(service: &str, action: &str, args: &[(&str, String)]) -> String {
    let mut body = String::new();
    for (k, v) in args {
        body.push_str(&format!("<{k}>{}</{k}>", xml_escape(v)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    )
}

/// A SOAP answer of `action` with its out arguments.
pub fn soap_response(service: &str, action: &str, args: &[(&str, String)]) -> String {
    soap_request(service, &format!("{action}Response"), args)
}

/// A SOAP fault (a UPnP error) with its code and description.
pub fn soap_fault(code: u32, description: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><s:Fault><faultcode>s:Client</faultcode>\
         <faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode>\
         <errorDescription>{}</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>",
        xml_escape(description)
    )
}

/// The action and the arguments of a SOAP request or answer (the first element of the Body).
pub fn soap_args(xml: &str) -> Option<(String, HashMap<String, String>)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let body = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "Body")?;
    let action = body.children().find(|n| n.is_element())?;
    let args = action
        .children()
        .filter(|n| n.is_element())
        .map(|n| (n.tag_name().name().to_string(), n.text().unwrap_or("").to_string()))
        .collect();
    Some((action.tag_name().name().to_string(), args))
}

// ------------------------------------------------------------------ SSDP ---

/// An SSDP message: its first line and its headers (names in lower case).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ssdp {
    pub start: String,
    pub headers: HashMap<String, String>,
}

impl Ssdp {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str).unwrap_or("")
    }
}

pub fn parse_ssdp(text: &str) -> Option<Ssdp> {
    let mut lines = text.split("\r\n").flat_map(|l| l.split('\n'));
    let start = lines.next()?.trim().to_string();
    if start.is_empty() {
        return None;
    }
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Some(Ssdp { start, headers })
}

/// An M-SEARCH request for `st` (answers within `mx` seconds).
pub fn msearch(st: &str, mx: u32) -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_ADDR}:{SSDP_PORT}\r\nMAN: \"ssdp:discover\"\r\nMX: {mx}\r\nST: {st}\r\nUSER-AGENT: {}\r\n\r\n", server_header())
}

/// The SERVER / USER-AGENT header of this app.
pub fn server_header() -> String {
    format!("{} UPnP/1.0 UniversalMusicPlayer/{}", std::env::consts::OS, crate::VERSION)
}

/// A device found by an M-SEARCH: where its description is and who it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub location: String,
    pub usn: String,
    pub server: String,
}

/// Asks the local network (or `target`, for the tests) for devices of type `st` and
/// collects the answers that arrive within `wait`.  Answers from outside the local network
/// and duplicates are left out.
pub fn discover(st: &str, wait: Duration, target: Option<SocketAddr>) -> Result<Vec<Found>, String> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| format!("Could not look for devices on the network ({e})."))?;
    let target = target.unwrap_or(SocketAddr::from((SSDP_ADDR, SSDP_PORT)));
    let _ = sock.set_multicast_ttl_v4(2);
    let mx = wait.as_secs().clamp(1, 5) as u32;
    let request = msearch(st, mx);
    // UDP can lose a datagram: ask twice
    for _ in 0..2 {
        sock.send_to(request.as_bytes(), target).map_err(|e| format!("Could not look for devices on the network ({e})."))?;
    }
    let deadline = Instant::now() + wait;
    let mut out: Vec<Found> = vec![];
    let mut buf = [0u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let _ = sock.set_read_timeout(Some(left.max(Duration::from_millis(10))));
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        if !is_local(from.ip()) {
            continue;
        }
        let Some(msg) = parse_ssdp(&String::from_utf8_lossy(&buf[..n])) else { continue };
        if !msg.start.starts_with("HTTP/1.1 200") && !msg.start.starts_with("HTTP/1.0 200") {
            continue;
        }
        let location = msg.header("location").to_string();
        if !is_local_url(&location) {
            continue;
        }
        let usn = msg.header("usn").to_string();
        if out.iter().any(|f| f.location == location || (!usn.is_empty() && f.usn == usn)) {
            continue;
        }
        out.push(Found { location, usn, server: msg.header("server").to_string() });
    }
    Ok(out)
}

// ------------------------------------------------------------- the client ---

/// A media server's description: its name and where its ContentDirectory answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub location: String,
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub udn: String,
    /// the ContentDirectory's control address (empty: not a media server)
    pub control: String,
    pub icon: String,
}

impl Device {
    /// Whether the device is another copy of this app.
    pub fn is_ours(&self) -> bool {
        self.model == MODEL_NAME
    }
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(4))
        .timeout(TIMEOUT)
        .redirects(0)
        .user_agent(&server_header())
        .build()
}

pub(crate) fn get_text(url: &str) -> Result<String, String> {
    if !is_local_url(url) {
        return Err(format!("{url} is not an address on the local network."));
    }
    let resp = agent().get(url).call().map_err(|e| format!("The other device did not answer ({}).", short_error(&e)))?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(resp.into_reader(), 8 << 20), &mut text)
        .map_err(|e| format!("The other device's answer could not be read ({e})."))?;
    Ok(text)
}

fn short_error(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        ureq::Error::Transport(t) => t.to_string(),
    }
}

/// Reads a device's description from `location` (an address on the local network).
pub fn describe(location: &str) -> Result<Device, String> {
    parse_description(location, &get_text(location)?)
}

/// A description document read: the first device (or embedded device) with a
/// ContentDirectory, else the root device without one.
pub fn parse_description(location: &str, xml: &str) -> Result<Device, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("The other device's description could not be read ({e})."))?;
    let root = doc.root_element();
    let base = child_text(root, "URLBase").map(str::trim).filter(|b| !b.is_empty()).unwrap_or(location).to_string();
    let devices: Vec<roxmltree::Node> = doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "device").collect();
    let Some(first) = devices.first().copied() else { return Err("The other device sent no device description.".into()) };
    let with_cd = devices.iter().copied().find_map(|d| {
        let list = d.children().find(|c| c.is_element() && c.tag_name().name() == "serviceList")?;
        let svc = list.children().filter(|c| c.is_element()).find(|s| {
            child_text(*s, "serviceType").is_some_and(|t| t.trim().starts_with("urn:schemas-upnp-org:service:ContentDirectory:"))
        })?;
        Some((d, child_text(svc, "controlURL").unwrap_or("").trim().to_string()))
    });
    let (dev, control) = match with_cd {
        Some((d, c)) if !c.is_empty() => (d, join_url(&base, &c)),
        _ => (first, String::new()),
    };
    let text = |name: &str| child_text(dev, name).unwrap_or("").trim().to_string();
    let icon = dev
        .children()
        .find(|c| c.is_element() && c.tag_name().name() == "iconList")
        .and_then(|l| {
            let mut icons: Vec<(i64, String)> = l
                .children()
                .filter(|c| c.is_element())
                .filter_map(|i| {
                    let url = child_text(i, "url")?.trim().to_string();
                    let w: i64 = child_text(i, "width").and_then(|w| w.trim().parse().ok()).unwrap_or(0);
                    let png = child_text(i, "mimetype").is_some_and(|m| m.contains("png"));
                    Some(((w - 120).abs() - if png { 1 } else { 0 }, url))
                })
                .collect();
            icons.sort();
            icons.into_iter().next().map(|(_, u)| join_url(&base, &u))
        })
        .unwrap_or_default();
    Ok(Device {
        location: location.to_string(),
        name: text("friendlyName"),
        manufacturer: text("manufacturer"),
        model: text("modelName"),
        udn: text("UDN"),
        control,
        icon,
    })
}

/// The children of `object_id` (a container) on a media server, every page of them.
pub fn browse(control: &str, object_id: &str) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = vec![];
    loop {
        let (entries, total) = browse_page(control, object_id, out.len(), PAGE)?;
        let got = entries.len();
        out.extend(entries);
        if got == 0 || out.len() >= total || out.len() >= MAX_ENTRIES {
            break;
        }
    }
    out.truncate(MAX_ENTRIES);
    Ok(out)
}

/// Calls `action` of `service` at `control` (an address on the local network) with its
/// arguments in order, and returns the answer's out arguments.  An error is a sentence for the
/// user (with the device's own UPnP error description when it sent one).
pub fn soap_call(control: &str, service: &str, action: &str, args: &[(&str, String)]) -> Result<HashMap<String, String>, String> {
    if !is_local_url(control) {
        return Err(format!("{control} is not an address on the local network."));
    }
    let body = soap_request(service, action, args);
    let resp = agent()
        .post(control)
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPACTION", &format!("\"{service}#{action}\""))
        .send_string(&body);
    let text = match resp {
        Ok(r) => r.into_string().map_err(|e| format!("The other device's answer could not be read ({e})."))?,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let why = roxmltree::Document::parse(&text)
                .ok()
                .and_then(|d| d.descendants().find(|n| n.tag_name().name() == "errorDescription").and_then(|n| n.text()).map(|s| s.trim().to_string()))
                .unwrap_or_default();
            return Err(if why.is_empty() {
                format!("The other device refused the request (HTTP {code}).")
            } else {
                format!("The other device refused the request (HTTP {code}: {why}).")
            });
        }
        Err(e) => return Err(format!("The other device did not answer ({}).", short_error(&e))),
    };
    let (_, out) = soap_args(&text).ok_or_else(|| "The other device's answer could not be read.".to_string())?;
    Ok(out)
}

/// One page of a Browse: (entries, TotalMatches).
pub fn browse_page(control: &str, object_id: &str, start: usize, count: usize) -> Result<(Vec<Entry>, usize), String> {
    let args = soap_call(
        control,
        CONTENT_DIRECTORY,
        "Browse",
        &[
            ("ObjectID", object_id.to_string()),
            ("BrowseFlag", "BrowseDirectChildren".into()),
            ("Filter", "*".into()),
            ("StartingIndex", start.to_string()),
            ("RequestedCount", count.to_string()),
            ("SortCriteria", String::new()),
        ],
    )?;
    let entries = parse_didl(args.get("Result").map(String::as_str).unwrap_or(""))?;
    let total = args.get("TotalMatches").and_then(|t| t.trim().parse().ok()).unwrap_or(start + entries.len());
    Ok((entries, total))
}

/// A device's address as typed by the user ("192.168.1.5", "192.168.1.5:52100", or a whole
/// `http://` description address), as the address of its description.
pub fn typed_location(text: &str, default_port: u16) -> Option<String> {
    let t = text.trim().trim_end_matches('/');
    if t.is_empty() {
        return None;
    }
    if t.starts_with("http://") {
        let (host, port, path) = split_url(t)?;
        let host = if host.contains(':') { format!("[{host}]") } else { host };
        let path = if path == "/" { "/description.xml".to_string() } else { path };
        return Some(format!("http://{host}:{port}{path}"));
    }
    let (host, port) = if let Ok(sa) = t.parse::<SocketAddr>() {
        (sa.ip().to_string(), sa.port())
    } else if let Ok(ip) = t.parse::<IpAddr>() {
        (ip.to_string(), default_port)
    } else {
        let (h, p) = t.rsplit_once(':').map(|(h, p)| (h, p.parse().ok())).unwrap_or((t, Some(default_port)));
        (h.to_string(), p?)
    };
    let ip: IpAddr = host.parse().ok()?;
    let host = if ip.is_ipv6() { format!("[{ip}]") } else { ip.to_string() };
    Some(format!("http://{host}:{port}/description.xml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_only() {
        for ok in ["192.168.1.5", "10.0.0.2", "172.16.4.1", "172.31.255.1", "169.254.3.3", "127.0.0.1", "::1", "fe80::1", "fd12::3"] {
            assert!(is_local(ok.parse().unwrap()), "{ok}");
        }
        for no in ["8.8.8.8", "172.32.0.1", "100.64.0.1", "2001:4860::8888", "1.1.1.1"] {
            assert!(!is_local(no.parse().unwrap()), "{no}");
        }
        assert!(is_local_url("http://192.168.1.5:52100/description.xml"));
        assert!(!is_local_url("http://example.com/description.xml"));
        assert!(!is_local_url("https://192.168.1.5/x"));
        assert!(!is_local_url("http://user@192.168.1.5/x"));
    }

    #[test]
    fn urls_are_split_and_joined() {
        assert_eq!(split_url("http://192.168.1.5:52100/a/b.xml"), Some(("192.168.1.5".into(), 52100, "/a/b.xml".into())));
        assert_eq!(split_url("http://[fe80::1]:80/x"), Some(("fe80::1".into(), 80, "/x".into())));
        assert_eq!(split_url("http://10.0.0.1"), Some(("10.0.0.1".into(), 80, "/".into())));
        assert_eq!(join_url("http://10.0.0.1:8200/rootDesc.xml", "/ctl/ContentDir"), "http://10.0.0.1:8200/ctl/ContentDir");
        assert_eq!(join_url("http://10.0.0.1:8200/dev/desc.xml", "ctl"), "http://10.0.0.1:8200/dev/ctl");
        assert_eq!(join_url("http://10.0.0.1:8200/x", "http://10.0.0.1:9000/c"), "http://10.0.0.1:9000/c");
        assert_eq!(typed_location("192.168.1.5", 52100).as_deref(), Some("http://192.168.1.5:52100/description.xml"));
        assert_eq!(typed_location(" 192.168.1.5:8200 ", 52100).as_deref(), Some("http://192.168.1.5:8200/description.xml"));
        assert_eq!(typed_location("http://192.168.1.5:8200/rootDesc.xml", 52100).as_deref(), Some("http://192.168.1.5:8200/rootDesc.xml"));
        assert_eq!(typed_location("http://192.168.1.5:8200/", 52100).as_deref(), Some("http://192.168.1.5:8200/description.xml"));
        assert_eq!(typed_location("my-pc", 52100), None);
    }

    #[test]
    fn durations_both_ways() {
        assert_eq!(format_duration(205.123), "0:03:25.123");
        assert_eq!(format_duration(3725.0), "1:02:05.000");
        assert!((parse_duration("0:03:25.123") - 205.123).abs() < 1e-9);
        assert!((parse_duration("03:25") - 205.0).abs() < 1e-9);
        assert_eq!(parse_duration("nonsense"), 0.0);
    }

    #[test]
    fn didl_round_trip_with_awkward_names() {
        let song = Entry {
            id: "al:1/abc".into(),
            parent: "al:1".into(),
            title: "Rock & Roll <Live> \"1979\"".into(),
            artist: "常田大希".into(),
            album_artist: "King Gnu".into(),
            composer: "J. S. Bach".into(),
            album: "Ceremony".into(),
            genre: "J-Rock".into(),
            track: 3,
            disc: 2,
            year: "2020".into(),
            art: "http://192.168.1.5:52100/cover/abc.png".into(),
            url: "http://192.168.1.5:52100/media/abc.flac".into(),
            mime: "audio/flac".into(),
            size: 12345,
            duration: 201.5,
            rate: 96000,
            bits: 24,
            channels: 2,
            bitrate: 400000,
            class: "object.item.audioItem.musicTrack".into(),
            ..Default::default()
        };
        let doc = didl(&[didl_container("al:1", "albums", "Ceremony", "object.container.album.musicAlbum", 1, "King Gnu", ""), didl_item(&song)]);
        let back = parse_didl(&doc).unwrap();
        assert_eq!(back.len(), 2);
        assert!(back[0].container);
        assert_eq!(back[0].child_count, Some(1));
        assert_eq!(back[0].artist, "King Gnu");
        let mut want = song.clone();
        want.child_count = None;
        assert_eq!(back[1], want);
        assert!(back[1].playable());
        let t = back[1].to_track();
        assert_eq!((t.path.as_str(), t.codec.as_str(), t.sample_rate, t.bits), ("http://192.168.1.5:52100/media/abc.flac", "flac", 96000, 24));
        // the Result of a SOAP answer carries the document as escaped text
        let resp = soap_response(CONTENT_DIRECTORY, "Browse", &[("Result", doc.clone()), ("NumberReturned", "2".into()), ("TotalMatches", "2".into())]);
        let (action, args) = soap_args(&resp).unwrap();
        assert_eq!(action, "BrowseResponse");
        assert_eq!(args["Result"], doc);
    }

    #[test]
    fn didl_of_other_servers() {
        // as MiniDLNA writes it: several res, a thumbnail first, the performer without a role
        let doc = r#"<DIDL-Lite xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/" xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/"><item id="64$0$1" parentID="64$0" restricted="1"><dc:title>Song</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class><dc:creator>Someone</dc:creator><upnp:album>Album</upnp:album><res protocolInfo="http-get:*:image/jpeg:DLNA.ORG_PN=JPEG_TN">http://192.168.1.9:8200/AlbumArt/1.jpg</res><res size="999" duration="0:04:00.000" protocolInfo="http-get:*:audio/mpeg:DLNA.ORG_PN=MP3">http://192.168.1.9:8200/MediaItems/1.mp3</res></item></DIDL-Lite>"#;
        let e = &parse_didl(doc).unwrap()[0];
        assert_eq!((e.artist.as_str(), e.url.as_str(), e.mime.as_str(), e.size), ("Someone", "http://192.168.1.9:8200/MediaItems/1.mp3", "audio/mpeg", 999));
        assert!((e.duration - 240.0).abs() < 1e-9);
        assert!(parse_didl("<not xml").is_err());
    }

    #[test]
    fn descriptions_find_the_content_directory() {
        let xml = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType><friendlyName>NAS</friendlyName><manufacturer>Acme</manufacturer><modelName>Box</modelName><UDN>uuid:1</UDN><iconList><icon><mimetype>image/png</mimetype><width>48</width><url>/i48.png</url></icon><icon><mimetype>image/png</mimetype><width>120</width><url>/i120.png</url></icon></iconList><serviceList><service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>/cm</controlURL></service><service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/ctl/ContentDir</controlURL></service></serviceList></device></root>"#;
        let d = parse_description("http://192.168.1.9:8200/rootDesc.xml", xml).unwrap();
        assert_eq!(d.name, "NAS");
        assert_eq!(d.control, "http://192.168.1.9:8200/ctl/ContentDir");
        assert_eq!(d.icon, "http://192.168.1.9:8200/i120.png");
        assert!(!d.is_ours());
    }

    #[test]
    fn ssdp_messages() {
        let m = parse_ssdp(&msearch(MEDIA_SERVER, 2)).unwrap();
        assert_eq!(m.start, "M-SEARCH * HTTP/1.1");
        assert_eq!(m.header("ST"), MEDIA_SERVER);
        assert_eq!(m.header("man"), "\"ssdp:discover\"");
        assert!(parse_ssdp("").is_none());
    }
}
