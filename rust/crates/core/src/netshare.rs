//! Sharing the library on the local network (2.13, issue #13 item 10): a UPnP / DLNA media
//! server, so another copy of this app (or any DLNA player: a phone app, a TV, VLC,
//! foobar2000…) on the same network can browse the library and play its songs.
//!
//! * SSDP on UDP 1900 answers searches for media servers and announces the server
//!   (`ssdp:alive` at start and every ten minutes, `ssdp:byebye` when it stops).
//! * One small HTTP server (TCP `DEFAULT_PORT`, or any free port when it is taken) serves
//!   the description, the ContentDirectory and ConnectionManager services (SOAP), and the
//!   songs themselves with byte ranges, so the other side can seek.
//!
//! The rules: it is off until the user turns it on (`share_library`); it answers only
//! addresses on the local network (`upnp::is_local`); it serves only the songs of the
//! library, by a hash of their path (never a path or a file name in an address), and
//! only reads them; and covers come from the app's covers folder.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sha1::{Digest, Sha1};

use crate::musiclib::{self, Track};
use crate::smaller::{self, Smaller};
use crate::upnp::{self, Entry, CONNECTION_MANAGER, CONTENT_DIRECTORY, MEDIA_SERVER, SSDP_ADDR, SSDP_PORT};

/// The port the server asks for first (another copy on the network can be added by its
/// address alone when it uses this one).
pub const DEFAULT_PORT: u16 = 52100;
/// The most connections served at once; more get "503 busy".
pub const MAX_CONNECTIONS: usize = 24;
/// How often the server announces itself again.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(600);
const MAX_AGE: u32 = 1800;
/// The size of the covers served.
pub const COVER_SIZE: u32 = 300;

/// The names of the top folders, in the language of the app that shares.
#[derive(Clone, Debug)]
pub struct Titles {
    pub root: String,
    pub all: String,
    pub albums: String,
    pub artists: String,
    pub genres: String,
    pub playlists: String,
}

impl Default for Titles {
    fn default() -> Titles {
        Titles {
            root: "Music".into(),
            all: "All Songs".into(),
            albums: "Albums".into(),
            artists: "Artists".into(),
            genres: "Genres".into(),
            playlists: "Playlists".into(),
        }
    }
}

#[derive(Clone, Debug)]
struct Folder {
    id: String,
    parent: String,
    title: String,
    class: &'static str,
    folders: Vec<usize>,
    songs: Vec<usize>,
    artist: String,
}

/// What is shared: the library's songs and the folders they are browsed in.
#[derive(Clone, Debug, Default)]
pub struct Library {
    songs: Vec<(String, Track)>,
    by_hash: HashMap<String, usize>,
    folders: Vec<Folder>,
    by_id: HashMap<String, usize>,
}

/// The id of a song in addresses: the first 16 hex digits of the SHA-1 of its path.
pub fn song_hash(path: &str) -> String {
    let d = Sha1::digest(path.as_bytes());
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn ext_of(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| e.len() <= 5).unwrap_or_default()
}

impl Library {
    /// The shared library of `tracks` (songs of other computers are left out) and the user's
    /// playlists (name, paths).
    pub fn new(tracks: &[Track], playlists: &[(String, Vec<String>)], titles: &Titles) -> Library {
        let mut tracks: Vec<Track> = tracks.iter().filter(|t| !upnp::is_network_path(&t.path)).cloned().collect();
        musiclib::sort_songs(&mut tracks);
        let mut lib = Library::default();
        for t in &tracks {
            let h = song_hash(&t.path);
            if lib.by_hash.contains_key(&h) {
                continue;
            }
            lib.by_hash.insert(h.clone(), lib.songs.len());
            lib.songs.push((h, t.clone()));
        }
        let index_of = |lib: &Library, path: &str| lib.by_hash.get(&song_hash(path)).copied();
        let add = |lib: &mut Library, id: String, parent: &str, title: &str, class: &'static str, artist: &str, songs: Vec<usize>| {
            let i = lib.folders.len();
            lib.by_id.insert(id.clone(), i);
            lib.folders.push(Folder { id, parent: parent.into(), title: title.into(), class, folders: vec![], songs, artist: artist.into() });
            if let Some(p) = lib.by_id.get(parent).copied() {
                lib.folders[p].folders.push(i);
            }
            i
        };
        add(&mut lib, "0".into(), "-1", &titles.root, "object.container.storageFolder", "", vec![]);
        // albums, in the library's album order, each in track order
        add(&mut lib, "albums".into(), "0", &titles.albums, "object.container.storageFolder", "", vec![]);
        for (i, a) in musiclib::albums(&tracks).iter().enumerate() {
            let songs = a.tracks.iter().filter_map(|t| index_of(&lib, &t.path)).collect();
            add(&mut lib, format!("al:{i}"), "albums", &a.title, "object.container.album.musicAlbum", &a.artist, songs);
        }
        // artists and genres: each one's songs by album, then disc and track
        let by_album = |lib: &Library, ts: &[Track]| -> Vec<usize> {
            let mut v: Vec<&Track> = ts.iter().collect();
            let n = |x: i64| if x == 0 { 9999 } else { x };
            v.sort_by(|a, b| {
                (crate::pyunicode::casefold(&a.display_album()), n(a.disc), n(a.track), &a.path).cmp(&(
                    crate::pyunicode::casefold(&b.display_album()),
                    n(b.disc),
                    n(b.track),
                    &b.path,
                ))
            });
            v.iter().filter_map(|t| index_of(lib, &t.path)).collect()
        };
        add(&mut lib, "artists".into(), "0", &titles.artists, "object.container.storageFolder", "", vec![]);
        for (i, g) in musiclib::artists(&tracks).iter().enumerate() {
            let songs = by_album(&lib, &g.tracks);
            add(&mut lib, format!("ar:{i}"), "artists", &g.name, "object.container.person.musicArtist", "", songs);
        }
        add(&mut lib, "genres".into(), "0", &titles.genres, "object.container.storageFolder", "", vec![]);
        for (i, g) in musiclib::genres(&tracks).iter().enumerate() {
            let songs = by_album(&lib, &g.tracks);
            add(&mut lib, format!("ge:{i}"), "genres", &g.name, "object.container.genre.musicGenre", "", songs);
        }
        add(&mut lib, "playlists".into(), "0", &titles.playlists, "object.container.storageFolder", "", vec![]);
        for (i, (name, paths)) in playlists.iter().enumerate() {
            let songs = paths.iter().filter_map(|p| index_of(&lib, p)).collect();
            add(&mut lib, format!("pl:{i}"), "playlists", name, "object.container.playlistContainer", "", songs);
        }
        let all: Vec<usize> = (0..lib.songs.len()).collect();
        add(&mut lib, "all".into(), "0", &titles.all, "object.container.storageFolder", "", all);
        lib
    }

    pub fn song_count(&self) -> usize {
        self.songs.len()
    }

    /// The path of a shared song by its hash.
    pub fn path_of(&self, hash: &str) -> Option<&str> {
        self.by_hash.get(hash).map(|i| self.songs[*i].1.path.as_str())
    }

    fn song_entry(&self, song: usize, parent: &str, base: &str) -> Entry {
        let (hash, t) = &self.songs[song];
        track_entry(t, hash, parent, base)
    }
}

/// A song of this computer as a ContentDirectory item served at `base` under `hash`
/// (`song_hash()` of its path): the shared library's items, and the songs sent to a network
/// player (2.13, batch 2).
pub fn track_entry(t: &Track, hash: &str, parent: &str, base: &str) -> Entry {
        let ext = ext_of(&t.path);
        Entry {
            id: format!("{parent}/{hash}"),
            parent: parent.to_string(),
            title: t.display_title(),
            container: false,
            class: "object.item.audioItem.musicTrack".into(),
            artist: if t.artist.is_empty() { t.album_artist.clone() } else { t.artist.clone() },
            album: t.album.clone(),
            album_artist: t.album_artist.clone(),
            genre: t.genre_field().into_owned(),
            composer: t.composer.clone(),
            track: t.track,
            disc: t.disc,
            year: t.year.clone(),
            art: format!("{base}/cover/{hash}.png"),
            url: format!("{base}/media/{hash}.{}", if ext.is_empty() { "bin" } else { &ext }),
            mime: upnp::mime_of(&ext).to_string(),
            size: t.size.max(0),
            duration: t.duration,
            rate: t.sample_rate,
            bits: t.bits,
            channels: t.channels,
            bitrate: t.bit_rate / 8,
            child_count: None,
        }
}

impl Library {
    fn folder_element(&self, f: usize, base: &str) -> String {
        let folder = &self.folders[f];
        let art = match folder.class {
            "object.container.album.musicAlbum" => folder.songs.first().map(|s| format!("{base}/cover/{}.png", self.songs[*s].0)).unwrap_or_default(),
            _ => String::new(),
        };
        let children = folder.folders.len() + folder.songs.len();
        upnp::didl_container(&folder.id, &folder.parent, &folder.title, folder.class, children, &folder.artist, &art)
    }

    /// A Browse: (DIDL-Lite, number returned, total), or a UPnP error code (701: no such
    /// object, 402: bad arguments).
    pub fn browse(&self, id: &str, flag: &str, start: usize, count: usize, base: &str) -> Result<(String, usize, usize), u32> {
        if flag == "BrowseMetadata" {
            if let Some(f) = self.by_id.get(id) {
                return Ok((upnp::didl(&[self.folder_element(*f, base)]), 1, 1));
            }
            let (parent, hash) = id.rsplit_once('/').ok_or(701u32)?;
            let song = *self.by_hash.get(hash).ok_or(701u32)?;
            if !self.by_id.contains_key(parent) {
                return Err(701);
            }
            return Ok((upnp::didl(&[upnp::didl_item(&self.song_entry(song, parent, base))]), 1, 1));
        }
        if flag != "BrowseDirectChildren" {
            return Err(402);
        }
        let f = *self.by_id.get(id).ok_or(701u32)?;
        let folder = &self.folders[f];
        let total = folder.folders.len() + folder.songs.len();
        let end = if count == 0 { total } else { total.min(start.saturating_add(count)) };
        let mut elements = vec![];
        for i in start.min(end)..end {
            if i < folder.folders.len() {
                elements.push(self.folder_element(folder.folders[i], base));
            } else {
                let song = folder.songs[i - folder.folders.len()];
                elements.push(upnp::didl_item(&self.song_entry(song, &folder.id, base)));
            }
        }
        let n = elements.len();
        Ok((upnp::didl(&elements), n, total))
    }
}

// ------------------------------------------------------------- the server ---

/// How the server is started.
#[derive(Clone, Debug)]
pub struct Config {
    /// the name other devices show
    pub name: String,
    /// the TCP port asked for first (0: any free port)
    pub port: u16,
    /// the SSDP port (1900; the tests use another one)
    pub ssdp_port: u16,
    /// whether to announce the server with NOTIFY messages (the tests do not)
    pub announce: bool,
    /// the device's unique id ("uuid:…"), the same at every start
    pub udn: String,
    /// the folder covers are kept in (None: `covers::cache_dir()`)
    pub covers: Option<std::path::PathBuf>,
}

impl Default for Config {
    fn default() -> Config {
        Config { name: default_name(), port: DEFAULT_PORT, ssdp_port: SSDP_PORT, announce: true, udn: udn_for(&default_seed()), covers: None }
    }
}

/// The computer's name, as the system shows it ("" when it cannot be found).
pub fn computer_name() -> String {
    if cfg!(windows) {
        return std::env::var("COMPUTERNAME").unwrap_or_default().trim().to_string();
    }
    if cfg!(target_os = "android") {
        // (a phone's host name is "localhost"; its model is what its owner calls it)
        let model = crate::probe::command("getprop").arg("ro.product.model").output();
        let name = model.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        if !name.is_empty() {
            return name;
        }
    }
    if cfg!(target_os = "macos") {
        if let Ok(out) = crate::probe::command("scutil").args(["--get", "ComputerName"]).output() {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !name.is_empty() {
                return name;
            }
        }
    }
    for file in ["/etc/hostname", "/proc/sys/kernel/hostname"] {
        if let Ok(text) = std::fs::read_to_string(file) {
            let name = text.trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    crate::probe::command("hostname").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// The name other devices show when the user gave none: "<computer> (Universal Music Player)".
pub fn default_name() -> String {
    let pc = computer_name();
    if pc.is_empty() {
        crate::APP_NAME.to_string()
    } else {
        format!("{pc} ({})", crate::APP_NAME)
    }
}

/// 2.53: the name of a computer as a phone shows it: "Desk" for "Desk (Universal Music Player)".
pub fn short_name(name: &str) -> &str {
    let name = name.trim();
    let short = name.strip_suffix(')').and_then(|n| n.strip_suffix(crate::APP_NAME)).and_then(|n| n.strip_suffix('(')).map(str::trim_end);
    short.filter(|n| !n.is_empty()).unwrap_or(name)
}

fn default_seed() -> String {
    format!("{}|{}", computer_name(), crate::store::data_dir().display())
}

/// A UPnP device id made from `seed`, so that it stays the same at every start.
pub fn udn_for(seed: &str) -> String {
    let d = Sha1::digest(format!("universal-music-player-share|{seed}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("uuid:{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
}

struct Shared {
    library: RwLock<Library>,
    name: RwLock<String>,
    update_id: AtomicUsize,
    udn: String,
    covers: Option<std::path::PathBuf>,
    stop: AtomicBool,
    active: AtomicUsize,
    served: AtomicUsize,
    /// 2.13 (batch 2): songs offered to a network player, by `song_hash()`, also those that
    /// are not in the shared library
    extra: RwLock<HashMap<String, String>>,
    /// 2.13 (batch 2): a server only for the network players (sharing off): no description,
    /// no ContentDirectory, no SSDP
    media_only: bool,
    /// 2.58: the songs as a phone on mobile data asks for them
    smaller: Smaller,
}

/// A running media server; dropping it (or `stop()`) says goodbye and ends its threads.
pub struct Server {
    shared: Arc<Shared>,
    pub port: u16,
    /// Whether other devices can find it by themselves (false: UDP 1900 could not be opened,
    /// so it can only be added by its address).
    pub discoverable: bool,
    private: bool,
    ssdp_port: u16,
    announce: bool,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// Starts the server with `library`.  An error is a sentence for the user.
    pub fn start(cfg: Config, library: Library) -> Result<Server, String> {
        Server::start_as(cfg, library, false, false)
    }

    /// 2.55: a server that answers only this computer itself and that nothing can find: for the
    /// devices that come in through `link` while the library is not shared.
    pub fn start_private(cfg: Config, library: Library) -> Result<Server, String> {
        Server::start_as(cfg, library, false, true)
    }

    /// 2.13 (batch 2): a server that only serves the songs `offer()` names, for the network
    /// players while the library is not shared: on any free port, without SSDP, a description
    /// or a ContentDirectory, so other devices cannot find or browse it.
    pub fn media_only(covers: Option<std::path::PathBuf>) -> Result<Server, String> {
        let cfg = Config { name: String::new(), port: 0, ssdp_port: 0, announce: false, udn: udn_for("media-only"), covers };
        Server::start_as(cfg, Library::default(), true, false)
    }

    fn start_as(cfg: Config, library: Library, media_only: bool, private: bool) -> Result<Server, String> {
        let ip = if private { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        let listener = TcpListener::bind((ip, cfg.port))
            .or_else(|_| TcpListener::bind((ip, 0)))
            .map_err(|e| format!("Could not start sharing: no network port could be opened ({e})."))?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
        listener.set_nonblocking(true).map_err(|e| format!("Could not start sharing ({e})."))?;
        let shared = Arc::new(Shared {
            library: RwLock::new(library),
            name: RwLock::new(cfg.name.clone()),
            update_id: AtomicUsize::new(1),
            udn: cfg.udn.clone(),
            covers: cfg.covers.clone(),
            stop: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            served: AtomicUsize::new(0),
            extra: RwLock::new(HashMap::new()),
            media_only,
            smaller: Smaller::default(),
        });
        let mut threads = vec![];
        let s = shared.clone();
        threads.push(std::thread::Builder::new().name("share-http".into()).spawn(move || serve(listener, s, port)).map_err(|e| e.to_string())?);
        let hidden = media_only || private;
        let ssdp = if hidden { Err(std::io::Error::other("no SSDP")) } else { ssdp_socket(cfg.ssdp_port) };
        let discoverable = ssdp.is_ok();
        match ssdp {
            Ok(sock) => {
                let s = shared.clone();
                let announce = cfg.announce;
                threads.push(
                    std::thread::Builder::new()
                        .name("share-ssdp".into())
                        .spawn(move || ssdp_loop(sock, s, port, announce))
                        .map_err(|e| e.to_string())?,
                );
            }
            Err(_) if hidden => {}
            Err(e) => {
                crate::applog::warning("Sharing", &format!("Other devices cannot find this computer by themselves: UDP port {} could not be opened ({e}).", cfg.ssdp_port));
            }
        }
        Ok(Server { shared, port, discoverable, private, ssdp_port: cfg.ssdp_port, announce: cfg.announce, threads })
    }

    /// Shares another library (after the library or a playlist changed).
    pub fn set_library(&self, library: Library) {
        *self.shared.library.write().unwrap_or_else(|e| e.into_inner()) = library;
        self.shared.update_id.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_name(&self, name: &str) {
        *self.shared.name.write().unwrap_or_else(|e| e.into_inner()) = name.to_string();
    }

    pub fn name(&self) -> String {
        self.shared.name.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn udn(&self) -> &str {
        &self.shared.udn
    }

    /// 2.13 (batch 2): serves `path` (a song of this computer) also when it is not in the
    /// shared library, and returns its address on the server (`/media/<hash>.<ext>`) and its
    /// cover's (`/cover/<hash>.png`).
    pub fn offer(&self, path: &str) -> (String, String) {
        let hash = song_hash(path);
        let ext = ext_of(path);
        self.shared.extra.write().unwrap_or_else(|e| e.into_inner()).insert(hash.clone(), path.to_string());
        (format!("/media/{hash}.{}", if ext.is_empty() { "bin" } else { &ext }), format!("/cover/{hash}.png"))
    }

    /// 2.55: whether only this computer itself is answered ([`Server::start_private`]).
    pub fn is_private(&self) -> bool {
        self.private
    }

    /// Whether the server only serves offered songs (`media_only()`).
    pub fn is_media_only(&self) -> bool {
        self.shared.media_only
    }

    /// How many requests it has answered (for the tests).
    pub fn served(&self) -> usize {
        self.shared.served.load(Ordering::Relaxed)
    }

    /// The address other devices reach it at, as the user can type it on another device.
    pub fn address(&self) -> String {
        let ip = local_ip_towards(SocketAddr::from((SSDP_ADDR, SSDP_PORT))).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        if self.port == DEFAULT_PORT {
            ip.to_string()
        } else {
            format!("{ip}:{}", self.port)
        }
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        if self.shared.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.announce && self.discoverable {
            notify_all(&self.shared, self.port, "ssdp:byebye", self.ssdp_port);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.halt();
    }
}

/// The address of this computer that packets to `to` leave from (no packet is sent).
pub fn local_ip_towards(to: SocketAddr) -> Option<IpAddr> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect(to).ok()?;
    sock.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
}

/// 2.43: the addresses of the routers this computer sends to when nothing nearer is known (its
/// default routes), those on the local network only.  A phone whose hotspot or USB tethering this
/// computer uses is the router of that network, so it is found without a search
/// (`transfer::find_phones()`).
pub fn gateways() -> Vec<Ipv4Addr> {
    let text = |program: &str, args: &[&str]| {
        crate::probe::command(program).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    let mut found = if cfg!(windows) {
        gateways_of_route_print(&text("route", &["print", "-4", "0.0.0.0"]))
    } else if cfg!(target_os = "macos") {
        gateways_of_netstat(&text("netstat", &["-rn", "-f", "inet"]))
    } else {
        gateways_of_proc(&std::fs::read_to_string("/proc/net/route").unwrap_or_default())
    };
    found.retain(|ip| upnp::is_local(IpAddr::V4(*ip)) && !ip.is_loopback());
    let mut seen = std::collections::HashSet::new();
    found.retain(|ip| seen.insert(*ip));
    found
}

/// Linux's /proc/net/route: the gateway is the third column, hexadecimal in the machine's order.
fn gateways_of_proc(text: &str) -> Vec<Ipv4Addr> {
    text.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let gateway = u32::from_str_radix(c.get(2)?, 16).ok()?;
            (*c.get(1)? == "00000000" && gateway != 0).then(|| Ipv4Addr::from(gateway.to_ne_bytes()))
        })
        .collect()
}

/// Windows' `route print`: "0.0.0.0  0.0.0.0  <gateway>  <interface>  <metric>", the same in
/// every language ("On-link", also translated, is no address).
fn gateways_of_route_print(text: &str) -> Vec<Ipv4Addr> {
    text.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (*c.first()? == "0.0.0.0" && *c.get(1)? == "0.0.0.0").then(|| c.get(2)?.parse().ok()).flatten()
        })
        .collect()
}

/// macOS's `netstat -rn`: "default  <gateway>  <flags>  <interface>" (a "link#12" is no address).
fn gateways_of_netstat(text: &str) -> Vec<Ipv4Addr> {
    text.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (*c.first()? == "default").then(|| c.get(1)?.parse().ok()).flatten()
        })
        .collect()
}

/// 2.43: every address of this device on a local network (a phone with its hotspot on has two or
/// more: Wi-Fi's or the hotspot's, and the cable's), for the user to type elsewhere.
pub fn local_addresses() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = vec![];
    #[cfg(unix)]
    unsafe {
        let mut list = std::mem::MaybeUninit::<*mut libc::ifaddrs>::uninit();
        if libc::getifaddrs(list.as_mut_ptr()) == 0 {
            let list = list.assume_init(); // (written by the call that succeeded)
            let mut at = list;
            // (the list ends with a null pointer, and an address can be missing)
            while let Some(a) = at.as_ref() {
                if a.ifa_addr.as_ref().is_some_and(|x| i32::from(x.sa_family) == libc::AF_INET) {
                    if let Some(v4) = a.ifa_addr.cast::<libc::sockaddr_in>().as_ref() {
                        out.push(Ipv4Addr::from(v4.sin_addr.s_addr.to_ne_bytes()));
                    }
                }
                at = a.ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }
    if out.is_empty() {
        if let Some(IpAddr::V4(ip)) = local_ip_towards(SocketAddr::from((SSDP_ADDR, SSDP_PORT))) {
            out.push(ip);
        }
    }
    out.retain(|ip| upnp::is_local(IpAddr::V4(*ip)) && !ip.is_loopback());
    out.dedup();
    out
}

pub(crate) fn ssdp_socket(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    let _ = sock.set_reuse_port(true);
    sock.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    // joining the group can fail on a machine without a network; the server still answers
    // searches sent to it directly
    if let Err(e) = sock.join_multicast_v4(&SSDP_ADDR, &Ipv4Addr::UNSPECIFIED) {
        crate::applog::warning("Sharing", &format!("Could not join the SSDP multicast group ({e})."));
    }
    let _ = sock.set_multicast_ttl_v4(2);
    let sock: UdpSocket = sock.into();
    sock.set_read_timeout(Some(Duration::from_millis(250)))?;
    Ok(sock)
}

/// The service types the server answers for, with the device itself.
fn types(udn: &str) -> Vec<String> {
    vec!["upnp:rootdevice".into(), udn.to_string(), MEDIA_SERVER.into(), CONTENT_DIRECTORY.into(), CONNECTION_MANAGER.into()]
}

fn usn(udn: &str, st: &str) -> String {
    if st == udn {
        udn.to_string()
    } else {
        format!("{udn}::{st}")
    }
}

pub(crate) fn http_date() -> String {
    chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

fn location(ip: IpAddr, port: u16, path: &str) -> String {
    match ip {
        IpAddr::V6(v6) => format!("http://[{v6}]:{port}{path}"),
        IpAddr::V4(v4) => format!("http://{v4}:{port}{path}"),
    }
}

fn notify_all(shared: &Shared, port: u16, nts: &str, ssdp_port: u16) {
    notify(&shared.udn, &types(&shared.udn), port, "/description.xml", nts, ssdp_port);
}

/// Sends NOTIFY messages (`nts` "ssdp:alive" or "ssdp:byebye") for the device `udn` with the
/// types `kinds`, whose description is at `path` on TCP `port` (2.13, batch 3: also the
/// remote control's device).
pub(crate) fn notify(udn: &str, kinds: &[String], port: u16, path: &str, nts: &str, ssdp_port: u16) {
    let to = SocketAddr::from((SSDP_ADDR, ssdp_port));
    let Some(ip) = local_ip_towards(to) else { return };
    let Ok(sock) = UdpSocket::bind((ip, 0)) else { return };
    let _ = sock.set_multicast_ttl_v4(2);
    for nt in kinds {
        let mut msg = format!("NOTIFY * HTTP/1.1\r\nHOST: {SSDP_ADDR}:{SSDP_PORT}\r\nNT: {nt}\r\nNTS: {nts}\r\nUSN: {}\r\n", usn(udn, nt));
        if nts == "ssdp:alive" {
            msg.push_str(&format!("CACHE-CONTROL: max-age={MAX_AGE}\r\nLOCATION: {}\r\nSERVER: {}\r\n", location(ip, port, path), upnp::server_header()));
        }
        msg.push_str("\r\n");
        let _ = sock.send_to(msg.as_bytes(), to);
    }
}

fn ssdp_loop(sock: UdpSocket, shared: Arc<Shared>, port: u16, announce: bool) {
    let kinds = types(&shared.udn);
    ssdp_serve(sock, &shared.stop, &shared.udn, &kinds, port, "/description.xml", announce);
}

/// Answers the searches for `kinds` (and "ssdp:all") that devices of the local network send,
/// and with `announce` says every 10 minutes that the device is there, until `stop` is set.
pub(crate) fn ssdp_serve(sock: UdpSocket, stop: &AtomicBool, udn: &str, kinds: &[String], port: u16, path: &str, announce: bool) {
    let ssdp_port = sock.local_addr().map(|a| a.port()).unwrap_or(SSDP_PORT);
    let mut next_announce = Instant::now();
    let mut buf = [0u8; 2048];
    while !stop.load(Ordering::Relaxed) {
        if announce && Instant::now() >= next_announce {
            notify(udn, kinds, port, path, "ssdp:alive", ssdp_port);
            next_announce = Instant::now() + ANNOUNCE_EVERY;
        }
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        if !upnp::is_local(from.ip()) {
            continue;
        }
        let Some(msg) = upnp::parse_ssdp(&String::from_utf8_lossy(&buf[..n])) else { continue };
        if !msg.start.starts_with("M-SEARCH") || !msg.header("man").contains("ssdp:discover") {
            continue;
        }
        let st = msg.header("st").to_string();
        let answer: Vec<String> = if st == "ssdp:all" { kinds.to_vec() } else { kinds.iter().filter(|t| **t == st).cloned().collect() };
        if answer.is_empty() {
            continue;
        }
        let Some(ip) = local_ip_towards(from) else { continue };
        for t in answer {
            let reply = format!(
                "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age={MAX_AGE}\r\nDATE: {}\r\nEXT:\r\nLOCATION: {}\r\nSERVER: {}\r\nST: {t}\r\nUSN: {}\r\nContent-Length: 0\r\n\r\n",
                http_date(),
                location(ip, port, path),
                upnp::server_header(),
                usn(udn, &t)
            );
            let _ = sock.send_to(reply.as_bytes(), from);
        }
    }
}

fn serve(listener: TcpListener, shared: Arc<Shared>, port: u16) {
    let mut tidied = Instant::now();
    while !shared.stop.load(Ordering::Relaxed) {
        if tidied.elapsed() > Duration::from_secs(60) {
            tidied = Instant::now();
            shared.smaller.tidy();
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                if !upnp::is_local(peer.ip()) {
                    continue; // dropped: only the local network is answered
                }
                let _ = stream.set_nonblocking(false);
                if shared.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    shared.active.fetch_sub(1, Ordering::SeqCst);
                    let mut s = stream;
                    let _ = respond(&mut s, 503, "Service Unavailable", &[], b"", false);
                    continue;
                }
                let s = shared.clone();
                let spawned = std::thread::Builder::new().name("share-conn".into()).spawn(move || {
                    let _ = handle(stream, &s, port);
                    s.active.fetch_sub(1, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    shared.active.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

pub(crate) struct Request {
    pub method: String,
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

/// The most a request's first line and headers may take together.
const MAX_HEAD: u64 = 32 * 1024;

/// A request's first line and headers, read up to its body: the request (its body empty), the
/// body's length and the reader that stands at its start (2.43: a song sent to a phone is read
/// from it piece by piece, `transfer`).
pub(crate) fn read_head(stream: &TcpStream) -> std::io::Result<Option<(Request, u64, BufReader<TcpStream>)>> {
    let mut reader = BufReader::new(stream.try_clone()?);
    // 2.38.2: the head is read up to its limit and no further; a line without an end was taken
    // into the memory whole, before anything asked who sends it
    let mut top = (&mut reader).take(MAX_HEAD);
    let mut line = String::new();
    if top.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else { return Ok(None) };
    let (method, target) = (method.to_string(), target.to_string());
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        let n = top.read_line(&mut h)?;
        if top.limit() == 0 {
            return Ok(None);
        }
        if n == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: u64 = headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
    Ok(Some((Request { method, target, headers, body: vec![] }, len, reader)))
}

/// The body of a request read by `read_head()`; None when it is longer than a request may be.
pub(crate) fn read_body(req: &mut Request, len: u64, reader: &mut BufReader<TcpStream>) -> std::io::Result<Option<()>> {
    if len > 4 * 1024 * 1024 { // 2.16: a connected library's changes (a long playlist)
        return Ok(None);
    }
    req.body = vec![0u8; len as usize];
    reader.read_exact(&mut req.body)?;
    Ok(Some(()))
}

pub(crate) fn read_request(stream: &TcpStream) -> std::io::Result<Option<Request>> {
    let Some((mut req, len, mut reader)) = read_head(stream)? else { return Ok(None) };
    Ok(read_body(&mut req, len, &mut reader)?.map(|_| req))
}

pub(crate) fn respond(stream: &mut TcpStream, code: u16, reason: &str, headers: &[(&str, String)], body: &[u8], head: bool) -> std::io::Result<()> {
    let mut out = format!("HTTP/1.1 {code} {reason}\r\nServer: {}\r\nDate: {}\r\nConnection: close\r\n", upnp::server_header(), http_date());
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Length")) {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    stream.write_all(out.as_bytes())?;
    if !head {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn xml(stream: &mut TcpStream, code: u16, body: String, head: bool) -> std::io::Result<()> {
    let reason = if code == 200 { "OK" } else { "Internal Server Error" };
    respond(stream, code, reason, &[("Content-Type", "text/xml; charset=\"utf-8\"".into())], body.as_bytes(), head)
}

fn handle(mut stream: TcpStream, shared: &Shared, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    let Some(req) = read_request(&stream)? else { return Ok(()) };
    shared.served.fetch_add(1, Ordering::Relaxed);
    let local = stream.local_addr()?.ip();
    let base = match local {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => format!("http://{v4}:{port}"),
            None => format!("http://[{v6}]:{port}"),
        },
        IpAddr::V4(v4) => format!("http://{v4}:{port}"),
    };
    let path = req.target.split('?').next().unwrap_or("").to_string();
    let head = req.method == "HEAD";
    let find = |hash: &str| {
        shared
            .library
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .path_of(hash)
            .map(str::to_string)
            .or_else(|| shared.extra.read().unwrap_or_else(|e| e.into_inner()).get(hash).cloned())
    };
    if shared.media_only && !path.starts_with("/media/") && !path.starts_with("/cover/") {
        return respond(&mut stream, 404, "Not Found", &[], b"", head);
    }
    match (req.method.as_str(), path.as_str()) {
        ("GET" | "HEAD", "/description.xml") => xml(&mut stream, 200, description(shared), head),
        ("GET" | "HEAD", "/cds.xml") => xml(&mut stream, 200, CDS_SCPD.to_string(), head),
        ("GET" | "HEAD", "/cms.xml") => xml(&mut stream, 200, CMS_SCPD.to_string(), head),
        ("POST", "/cds/control") => {
            let (code, body) = cds_control(shared, &req, &base);
            xml(&mut stream, code, body, false)
        }
        ("POST", "/cms/control") => {
            let (code, body) = cms_control(&req);
            xml(&mut stream, code, body, false)
        }
        ("SUBSCRIBE", "/cds/event" | "/cms/event") => {
            let sid = req.headers.get("sid").cloned().unwrap_or_else(|| udn_for(&format!("{}|{}", shared.udn, Instant::now().elapsed().as_nanos())));
            respond(&mut stream, 200, "OK", &[("SID", sid), ("TIMEOUT", "Second-1800".into())], b"", false)
        }
        ("UNSUBSCRIBE", "/cds/event" | "/cms/event") => respond(&mut stream, 200, "OK", &[], b"", false),
        ("GET" | "HEAD", p) if p.starts_with("/media/") => {
            let hash = p["/media/".len()..].split('.').next().unwrap_or("");
            match find(hash) {
                Some(f) => {
                    let range = req.headers.get("range").map(String::as_str);
                    // 2.58: the data saver of a phone (`smaller.rs`)
                    let small = req.headers.get(&smaller::ASKS.to_ascii_lowercase()).and_then(|_| shared.smaller.of(&f));
                    match small {
                        Some(s) => send_small(&mut stream, &s, range, head),
                        None => send_file(&mut stream, &f, range, head),
                    }
                }
                None => respond(&mut stream, 404, "Not Found", &[], b"", head),
            }
        }
        ("GET" | "HEAD", p) if p.starts_with("/cover/") => {
            let hash = p["/cover/".len()..].split('.').next().unwrap_or("");
            let png = find(hash).and_then(|f| {
                let paths = [f];
                match &shared.covers {
                    Some(dir) => crate::covers::cached_cover_png_in(dir, &crate::probe::tool("ffmpeg"), &paths, COVER_SIZE),
                    None => crate::covers::cached_cover_png(&paths, COVER_SIZE),
                }
            });
            match png {
                Some(png) if !png.is_empty() => respond(&mut stream, 200, "OK", &[("Content-Type", "image/png".into())], &png, head),
                _ => respond(&mut stream, 404, "Not Found", &[], b"", head),
            }
        }
        ("GET" | "HEAD" | "POST" | "SUBSCRIBE" | "UNSUBSCRIBE", _) => respond(&mut stream, 404, "Not Found", &[], b"", head),
        _ => respond(&mut stream, 405, "Method Not Allowed", &[], b"", false),
    }
}

/// `Range: bytes=a-b` of a file of `len` bytes: (first, last), None when absent or unusable.
pub fn parse_range(range: &str, len: u64) -> Option<(u64, u64)> {
    let spec = range.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if len == 0 {
        return None;
    }
    if a.is_empty() {
        let n: u64 = b.trim().parse().ok()?;
        if n == 0 {
            return None;
        }
        return Some((len.saturating_sub(n), len - 1));
    }
    let first: u64 = a.trim().parse().ok()?;
    let last: u64 = if b.trim().is_empty() { len - 1 } else { b.trim().parse::<u64>().ok()?.min(len - 1) };
    if first > last || first >= len {
        return None;
    }
    Some((first, last))
}

fn send_file(stream: &mut TcpStream, path: &str, range: Option<&str>, head: bool) -> std::io::Result<()> {
    let Ok(mut file) = std::fs::File::open(path) else { return respond(stream, 404, "Not Found", &[], b"", head) };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mime = upnp::mime_of(&ext_of(path)).to_string();
    let dlna = [
        ("Content-Type", mime),
        ("Accept-Ranges", "bytes".to_string()),
        ("transferMode.dlna.org", "Streaming".to_string()),
        ("contentFeatures.dlna.org", "DLNA.ORG_OP=01;DLNA.ORG_FLAGS=01700000000000000000000000000000".to_string()),
    ];
    send_part(stream, &dlna, len, range, head, &mut |buf, at| {
        file.seek(SeekFrom::Start(at))?;
        file.read(buf)
    })
}

/// 2.58: a song in its smaller version.
fn send_small(stream: &mut TcpStream, small: &smaller::Small, range: Option<&str>, head: bool) -> std::io::Result<()> {
    let headers = [("Content-Type", smaller::MIME.to_string()), ("Accept-Ranges", "bytes".to_string()), (smaller::SENT, smaller::label())];
    send_part(stream, &headers, small.len, range, head, &mut |buf, at| small.read_at(buf, at))
}

/// Answers with `len` bytes, or the part of them that was asked for, from `read` (into the buffer,
/// from a byte on).
fn send_part(stream: &mut TcpStream, headers: &[(&str, String)], len: u64, range: Option<&str>, head: bool, read: &mut dyn FnMut(&mut [u8], u64) -> std::io::Result<usize>) -> std::io::Result<()> {
    let (first, last, code, reason) = match range {
        Some(r) => match parse_range(r, len) {
            Some((a, b)) => (a, b, 206, "Partial Content"),
            None if r.trim().starts_with("bytes=") && len > 0 => {
                let mut h: Vec<(&str, String)> = headers.to_vec();
                h.push(("Content-Range", format!("bytes */{len}")));
                return respond(stream, 416, "Range Not Satisfiable", &h, b"", head);
            }
            None => (0, len.saturating_sub(1), 200, "OK"),
        },
        None => (0, len.saturating_sub(1), 200, "OK"),
    };
    let count = if len == 0 { 0 } else { last - first + 1 };
    let mut h: Vec<(&str, String)> = headers.to_vec();
    h.push(("Content-Length", count.to_string()));
    if code == 206 {
        h.push(("Content-Range", format!("bytes {first}-{last}/{len}")));
    }
    respond(stream, code, reason, &h, b"", true)?;
    if head || count == 0 {
        return Ok(());
    }
    let mut at = first;
    let mut buf = vec![0u8; 64 * 1024];
    while at <= last {
        let want = ((last - at + 1) as usize).min(buf.len());
        let n = read(&mut buf[..want], at)?;
        if n == 0 {
            break;
        }
        stream.write_all(&buf[..n])?;
        at += n as u64;
    }
    stream.flush()
}

fn description(shared: &Shared) -> String {
    let name = shared.name.read().unwrap_or_else(|e| e.into_inner()).clone();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<root xmlns=\"urn:schemas-upnp-org:device-1-0\" xmlns:dlna=\"urn:schemas-dlna-org:device-1-0\">\
         <specVersion><major>1</major><minor>0</minor></specVersion><device>\
         <deviceType>{MEDIA_SERVER}</deviceType><friendlyName>{}</friendlyName><manufacturer>SU2H1</manufacturer>\
         <manufacturerURL>{}</manufacturerURL><modelName>{}</modelName><modelNumber>{}</modelNumber><modelURL>{}</modelURL>\
         <UDN>{}</UDN><dlna:X_DLNADOC>DMS-1.50</dlna:X_DLNADOC><serviceList>\
         <service><serviceType>{CONTENT_DIRECTORY}</serviceType><serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>\
         <SCPDURL>/cds.xml</SCPDURL><controlURL>/cds/control</controlURL><eventSubURL>/cds/event</eventSubURL></service>\
         <service><serviceType>{CONNECTION_MANAGER}</serviceType><serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId>\
         <SCPDURL>/cms.xml</SCPDURL><controlURL>/cms/control</controlURL><eventSubURL>/cms/event</eventSubURL></service>\
         </serviceList></device></root>",
        upnp::xml_escape(&name),
        crate::PROJECT_URL,
        upnp::xml_escape(upnp::MODEL_NAME),
        crate::VERSION,
        crate::PROJECT_URL,
        upnp::xml_escape(&shared.udn)
    )
}

fn soap_action(req: &Request) -> (String, HashMap<String, String>) {
    let from_header = req.headers.get("soapaction").map(|a| a.trim_matches('"').rsplit('#').next().unwrap_or("").to_string()).unwrap_or_default();
    let (action, args) = upnp::soap_args(&String::from_utf8_lossy(&req.body)).unwrap_or_default();
    (if from_header.is_empty() { action } else { from_header }, args)
}

fn cds_control(shared: &Shared, req: &Request, base: &str) -> (u16, String) {
    let (action, args) = soap_action(req);
    let arg = |k: &str| args.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
    let ok = |a: &[(&str, String)]| (200, upnp::soap_response(CONTENT_DIRECTORY, &action, a));
    match action.as_str() {
        "Browse" => {
            let start = arg("StartingIndex").parse().unwrap_or(0);
            let count = arg("RequestedCount").parse().unwrap_or(0);
            let lib = shared.library.read().unwrap_or_else(|e| e.into_inner());
            match lib.browse(&arg("ObjectID"), &arg("BrowseFlag"), start, count, base) {
                Ok((didl, n, total)) => ok(&[
                    ("Result", didl),
                    ("NumberReturned", n.to_string()),
                    ("TotalMatches", total.to_string()),
                    ("UpdateID", shared.update_id.load(Ordering::Relaxed).to_string()),
                ]),
                Err(701) => (500, upnp::soap_fault(701, "No such object")),
                Err(code) => (500, upnp::soap_fault(code, "Invalid Args")),
            }
        }
        "GetSearchCapabilities" => ok(&[("SearchCaps", String::new())]),
        "GetSortCapabilities" => ok(&[("SortCaps", String::new())]),
        "GetSystemUpdateID" => ok(&[("Id", shared.update_id.load(Ordering::Relaxed).to_string())]),
        _ => (500, upnp::soap_fault(401, "Invalid Action")),
    }
}

fn cms_control(req: &Request) -> (u16, String) {
    let (action, _) = soap_action(req);
    let ok = |a: &[(&str, String)]| (200, upnp::soap_response(CONNECTION_MANAGER, &action, a));
    match action.as_str() {
        "GetProtocolInfo" => {
            let mut mimes: Vec<&str> = crate::settings::DEFAULT_EXTENSIONS.split_whitespace().map(upnp::mime_of).collect();
            mimes.sort_unstable();
            mimes.dedup();
            let source: Vec<String> = mimes.into_iter().filter(|m| m.starts_with("audio/")).map(upnp::protocol_info).collect();
            ok(&[("Source", source.join(",")), ("Sink", String::new())])
        }
        "GetCurrentConnectionIDs" => ok(&[("ConnectionIDs", "0".into())]),
        "GetCurrentConnectionInfo" => ok(&[
            ("RcsID", "-1".into()),
            ("AVTransportID", "-1".into()),
            ("ProtocolInfo", String::new()),
            ("PeerConnectionManager", String::new()),
            ("PeerConnectionID", "-1".into()),
            ("Direction", "Output".into()),
            ("Status", "OK".into()),
        ]),
        _ => (500, upnp::soap_fault(401, "Invalid Action")),
    }
}

const CDS_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0"><specVersion><major>1</major><minor>0</minor></specVersion><actionList>
<action><name>Browse</name><argumentList>
<argument><name>ObjectID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ObjectID</relatedStateVariable></argument>
<argument><name>BrowseFlag</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_BrowseFlag</relatedStateVariable></argument>
<argument><name>Filter</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Filter</relatedStateVariable></argument>
<argument><name>StartingIndex</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Index</relatedStateVariable></argument>
<argument><name>RequestedCount</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>SortCriteria</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SortCriteria</relatedStateVariable></argument>
<argument><name>Result</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Result</relatedStateVariable></argument>
<argument><name>NumberReturned</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>TotalMatches</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>UpdateID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_UpdateID</relatedStateVariable></argument>
</argumentList></action>
<action><name>GetSearchCapabilities</name><argumentList><argument><name>SearchCaps</name><direction>out</direction><relatedStateVariable>SearchCapabilities</relatedStateVariable></argument></argumentList></action>
<action><name>GetSortCapabilities</name><argumentList><argument><name>SortCaps</name><direction>out</direction><relatedStateVariable>SortCapabilities</relatedStateVariable></argument></argumentList></action>
<action><name>GetSystemUpdateID</name><argumentList><argument><name>Id</name><direction>out</direction><relatedStateVariable>SystemUpdateID</relatedStateVariable></argument></argumentList></action>
</actionList><serviceStateTable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ObjectID</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_BrowseFlag</name><dataType>string</dataType><allowedValueList><allowedValue>BrowseMetadata</allowedValue><allowedValue>BrowseDirectChildren</allowedValue></allowedValueList></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Filter</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Index</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Count</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_SortCriteria</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Result</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_UpdateID</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>SearchCapabilities</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>SortCapabilities</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>SystemUpdateID</name><dataType>ui4</dataType></stateVariable>
</serviceStateTable></scpd>"#;

const CMS_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0"><specVersion><major>1</major><minor>0</minor></specVersion><actionList>
<action><name>GetProtocolInfo</name><argumentList>
<argument><name>Source</name><direction>out</direction><relatedStateVariable>SourceProtocolInfo</relatedStateVariable></argument>
<argument><name>Sink</name><direction>out</direction><relatedStateVariable>SinkProtocolInfo</relatedStateVariable></argument>
</argumentList></action>
<action><name>GetCurrentConnectionIDs</name><argumentList><argument><name>ConnectionIDs</name><direction>out</direction><relatedStateVariable>CurrentConnectionIDs</relatedStateVariable></argument></argumentList></action>
<action><name>GetCurrentConnectionInfo</name><argumentList>
<argument><name>ConnectionID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
<argument><name>RcsID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_RcsID</relatedStateVariable></argument>
<argument><name>AVTransportID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_AVTransportID</relatedStateVariable></argument>
<argument><name>ProtocolInfo</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ProtocolInfo</relatedStateVariable></argument>
<argument><name>PeerConnectionManager</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionManager</relatedStateVariable></argument>
<argument><name>PeerConnectionID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
<argument><name>Direction</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Direction</relatedStateVariable></argument>
<argument><name>Status</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionStatus</relatedStateVariable></argument>
</argumentList></action>
</actionList><serviceStateTable>
<stateVariable sendEvents="yes"><name>SourceProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>SinkProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>CurrentConnectionIDs</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionStatus</name><dataType>string</dataType><allowedValueList><allowedValue>OK</allowedValue><allowedValue>ContentFormatMismatch</allowedValue><allowedValue>InsufficientBandwidth</allowedValue><allowedValue>UnreliableChannel</allowedValue><allowedValue>Unknown</allowedValue></allowedValueList></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionManager</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Direction</name><dataType>string</dataType><allowedValueList><allowedValue>Input</allowedValue><allowedValue>Output</allowedValue></allowedValueList></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionID</name><dataType>i4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_AVTransportID</name><dataType>i4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_RcsID</name><dataType>i4</dataType></stateVariable>
</serviceStateTable></scpd>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_shows_a_computers_name_without_the_apps_253() {
        assert_eq!(short_name("Desk (Universal Music Player)"), "Desk");
        assert_eq!(short_name("Living room"), "Living room");
        assert_eq!(short_name("Desk (upstairs)"), "Desk (upstairs)");
        assert_eq!(short_name("Universal Music Player"), "Universal Music Player");
        assert_eq!(short_name(" (Universal Music Player)"), "(Universal Music Player)");
    }

    fn track(path: &str, title: &str, artist: &str, album: &str, n: i64) -> Track {
        Track {
            path: path.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            genre: "Rock".into(),
            track: n,
            duration: 3.0,
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            size: 10,
            ..Default::default()
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(parse_range("bytes=90-200", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=5-1", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    /// What `read_request()` makes of `text` followed by `endless` more bytes without a line's
    /// end, and how many bytes the sender got rid of.
    fn asked(text: &str, endless: usize) -> (Option<Request>, usize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (addr, text) = (listener.local_addr().unwrap(), text.to_string());
        let sender = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            s.write_all(text.as_bytes()).unwrap();
            let block = vec![b'a'; 1 << 16];
            let mut sent = 0;
            while sent < endless && s.write_all(&block).is_ok() {
                sent += block.len();
            }
            sent
        });
        let (stream, _) = listener.accept().unwrap();
        let req = read_request(&stream).unwrap();
        drop(stream);
        (req, sender.join().unwrap())
    }

    #[test]
    fn a_request_without_an_end_is_not_read_into_the_memory_2382() {
        let (req, _) = asked("POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nok", 0);
        let req = req.unwrap();
        assert_eq!((req.method.as_str(), req.target.as_str(), req.body.as_slice()), ("POST", "/x", &b"ok"[..]));
        assert_eq!(req.headers.get("host").map(String::as_str), Some("a"));
        const LOT: usize = 256 << 20;
        for start in ["", "GET /", "GET / HTTP/1.1\r\nX: "] {
            let (req, sent) = asked(start, LOT);
            assert!(req.is_none(), "{start:?}");
            assert!(sent < LOT, "{start:?}: the connection is closed, not read to its end ({sent} bytes)");
        }
        // many short headers are too much as well, and a head up to the limit is not
        let many = |n: usize| format!("GET / HTTP/1.1\r\n{}\r\n", "A: 23456\r\n".repeat(n));
        assert!(asked(&many(4000), 0).0.is_none());
        assert!(asked(&many(3000), 0).0.is_some());
    }

    #[test]
    fn the_same_device_id_at_every_start() {
        let a = udn_for("pc|/data");
        assert_eq!(a, udn_for("pc|/data"));
        assert_ne!(a, udn_for("other|/data"));
        assert!(a.starts_with("uuid:") && a.len() == 41, "{a}");
    }

    #[test]
    fn the_library_as_folders() {
        let tracks = vec![
            track("/m/a/2.flac", "Second", "Band", "First Album", 2),
            track("/m/a/1.flac", "First", "Band", "First Album", 1),
            track("/m/b/1.mp3", "Other", "Singer", "Second Album", 1),
            track("http://192.168.1.9:52100/media/x.flac", "Not mine", "X", "Y", 1),
        ];
        let lib = Library::new(&tracks, &[("Mix".into(), vec!["/m/b/1.mp3".into(), "/m/a/1.flac".into(), "/gone.flac".into()])], &Titles::default());
        assert_eq!(lib.song_count(), 3, "songs of other computers are not shared again");
        let base = "http://192.168.1.5:52100";
        let (doc, n, total) = lib.browse("0", "BrowseDirectChildren", 0, 0, base).unwrap();
        assert_eq!((n, total), (5, 5));
        let top: Vec<String> = upnp::parse_didl(&doc).unwrap().into_iter().map(|e| e.title).collect();
        assert_eq!(top, ["Albums", "Artists", "Genres", "Playlists", "All Songs"]);
        let albums = upnp::parse_didl(&lib.browse("albums", "BrowseDirectChildren", 0, 0, base).unwrap().0).unwrap();
        assert_eq!(albums.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["First Album", "Second Album"]);
        assert_eq!(albums[0].child_count, Some(2));
        assert!(albums[0].art.starts_with("http://192.168.1.5:52100/cover/"));
        let songs = upnp::parse_didl(&lib.browse(&albums[0].id, "BrowseDirectChildren", 0, 0, base).unwrap().0).unwrap();
        assert_eq!(songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["First", "Second"], "in track order");
        assert_eq!(songs[0].url, format!("{base}/media/{}.flac", song_hash("/m/a/1.flac")));
        assert_eq!(songs[0].mime, "audio/flac");
        assert!(!songs[0].url.contains("/m/a"), "no path in an address");
        assert_eq!(lib.path_of(&song_hash("/m/a/1.flac")), Some("/m/a/1.flac"));
        // paging
        let (_, n, total) = lib.browse("all", "BrowseDirectChildren", 1, 1, base).unwrap();
        assert_eq!((n, total), (1, 3));
        // playlists keep their order and leave out songs that are not in the library
        let pl = upnp::parse_didl(&lib.browse("pl:0", "BrowseDirectChildren", 0, 0, base).unwrap().0).unwrap();
        assert_eq!(pl.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Other", "First"]);
        // metadata of a folder and of a song
        let me = upnp::parse_didl(&lib.browse("albums", "BrowseMetadata", 0, 0, base).unwrap().0).unwrap();
        assert_eq!((me[0].id.as_str(), me[0].parent.as_str()), ("albums", "0"));
        let one = upnp::parse_didl(&lib.browse(&songs[1].id, "BrowseMetadata", 0, 0, base).unwrap().0).unwrap();
        assert_eq!(one[0].title, "Second");
        assert_eq!(lib.browse("nope", "BrowseDirectChildren", 0, 0, base), Err(701));
        assert_eq!(lib.browse("0", "Sideways", 0, 0, base), Err(402));
    }
}

#[cfg(test)]
mod tests243 {
    use super::*;

    #[test]
    fn default_routes_of_every_system() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let hex = |s: &str| format!("{:08X}", u32::from_ne_bytes(ip(s).octets()));
        let proc = format!(
            "Iface\tDestination\tGateway\tFlags\nusb0\t00000000\t{}\t0003\nusb0\t{}\t00000000\t0001\n",
            hex("10.236.24.17"),
            hex("10.236.24.0")
        );
        assert_eq!(gateways_of_proc(&proc), [ip("10.236.24.17")]);
        let windows = "IPv4 ルート テーブル\r\nアクティブ ルート:\r\n          0.0.0.0          0.0.0.0       172.18.0.1      172.18.0.8     25\r\n          0.0.0.0          0.0.0.0    192.168.42.129   192.168.42.5     50\r\n          0.0.0.0          0.0.0.0         リンク上      10.0.0.2     50\r\n        127.0.0.0        255.0.0.0         On-link         127.0.0.1    331\r\n";
        assert_eq!(gateways_of_route_print(windows), [ip("172.18.0.1"), ip("192.168.42.129")]);
        let mac = "Routing tables\n\nInternet:\nDestination        Gateway            Flags               Netif Expire\ndefault            172.17.0.1         UGScg                 en0\ndefault            192.168.42.129     UGScIg                en7\ndefault            link#22            UCSIg           bridge100      !\n127                127.0.0.1          UCS                   lo0\n";
        assert_eq!(gateways_of_netstat(mac), [ip("172.17.0.1"), ip("192.168.42.129")]);
        assert!(gateways().iter().chain(&local_addresses()).all(|ip| upnp::is_local(IpAddr::V4(*ip)) && !ip.is_loopback()));
    }
}
