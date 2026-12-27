//! A paired phone (or computer) reaches this copy of the app from any network, without a VPN
//! and without an address, a port or a network setting (issue #140).
//!
//! The connection is made by iroh: two devices find each other by their public keys, connect
//! directly where the networks allow it, and otherwise through a relay, which sees encrypted
//! data only.  This module carries the requests the app already has (`remote.rs` and
//! `netshare.rs`) through that connection:
//!
//! * Each copy has a [`Node`] with a key of its own, kept in [`key_file()`].
//! * The computer with the songs lets its paired devices in ([`Node::serve`]): each request goes
//!   to the app's own servers on 127.0.0.1, and only the requests of [`service()`] pass.  Any
//!   other key is turned away before it can ask anything.
//! * The other device opens a door for each paired computer ([`Node::reach`]): an address
//!   `http://127.0.0.1:<port>` that answers exactly like the computer's servers on the local
//!   network, so the rest of the app needs to know nothing about this.  The connection is made
//!   by the first request and closed when nothing was asked for a while (`Config::idle`), so
//!   it exists only while the library is used.
//! * Songs of the device itself, played on the computer (`playthere`), go the other way through
//!   the same connection: the computer fetches them at a port of its own ([`PORT_HEADER`]), and
//!   the device gives only what its media server serves for that ([`lend`]).
//! * Pairing: the computer shows a code of eight characters ([`Node::offer`]).  Both devices turn
//!   it into the same key, under which the computer listens for ten minutes, so the code alone
//!   finds it ([`Node::pair`]).  The two then tell each other their own keys, and the computer
//!   gives a token as the pairing on the local network does.  The code works once.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{presets, BindOpts, Connection, ConnectionError, PortmapperConfig, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, TransportAddr};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::ahead::{self, Answer, Asked, Refusal, Shelf};
use crate::json::{self, Obj, Value};
use crate::linkport::{self, Forwarded, RouterPort};
use crate::{remote, smaller};

const ALPN: &[u8] = b"universal-music-player/link/1";
const PAIR_ALPN: &[u8] = b"universal-music-player/link-pair/1";
/// The characters of a code: no 0/O and no 1/I/L.
const LETTERS: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
/// How many characters a code has.
pub const CODE_LEN: usize = 8;
/// The port of the first door ([`Node::reach`]) on this device.
pub const DEFAULT_PORT: u16 = 52110;
/// Why a connection is closed: the device's key is not among the paired ones.
const CLOSED_NOT_PAIRED: u32 = 1;
/// The head of a request may be this long, as in `netshare`.
const MAX_HEAD: usize = 16 * 1024;
/// How long a pairing is tried, and a connection is waited for.
const CONNECT: Duration = Duration::from_secs(30);
/// For how long a computer that cannot be found is looked for again.
const NEW_THERE: Duration = Duration::from_secs(6);
/// A connection that was quiet for longer is asked for a sign of life before it is used.
const FRESH: Duration = Duration::from_secs(5);
/// How long a computer the user is done with has to be left alone before the connection ends
/// (2.55.1): what the app still sends it at that moment has begun by then.
const DONE: Duration = Duration::from_secs(2);
/// How long songs wait for the direct way; it is found within a second when there is one.
const DIRECT_WAY: Duration = Duration::from_secs(8);
/// How long that sign may take.
const SIGN_OF_LIFE: Duration = Duration::from_secs(5);
/// How long the computer may take to begin with a song (its disk may have to wake up first).
const FIRST_BYTE: Duration = Duration::from_secs(30);
/// ...and with its smaller version, which it may have to make first (Android 1.11, `smaller.rs`).
const FIRST_SMALL_BYTE: Duration = Duration::from_secs(120);

/// The sentences of this module that the app shows (each has its Japanese).
pub const NO_ANSWER: &str = "The other device did not answer. It may be turned off, asleep or offline, or the app is not open there.";
pub const NO_INTERNET: &str = "This device could not reach the internet, which the connection to the other device needs.";
pub const NO_SUCH_CODE: &str = "No device answered to this code. Check that it is typed as shown, and that the other device still shows it.";
pub const CODE_LENGTH: &str = "The code has eight letters and digits.";
pub const NOT_OFFERED: &str = "The other device does not let paired devices do that now.";
pub const NO_PORT: &str = "The computer can only be reached over a slow detour that cannot carry music. On the computer, connect Proton VPN with port forwarding turned on, or turn on UPnP in its router.";
pub const BLOCKED: &str = "The computer can only be reached over a slow detour that cannot carry music. Its firewall probably blocks the app: on the computer, allow it in Settings → Network.";
pub const SENTENCES: [&str; 7] = [NO_ANSWER, NO_INTERNET, NO_SUCH_CODE, CODE_LENGTH, NOT_OFFERED, NO_PORT, BLOCKED];

/// Added to a paired device's `POST /play-on`: the port of 127.0.0.1 where this computer fetches
/// that device's own songs.
pub const PORT_HEADER: &str = "x-link-port";

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// The port of the media server whose songs the paired computers may fetch (0: there is none).
static LENT: AtomicU16 = AtomicU16::new(0);

/// Lets the paired computers this device is connected to fetch what the media server on `port`
/// serves (`netshare::Server::media_only`: the songs sent to them, and no other).
pub fn lend(port: u16) {
    LENT.store(port, Ordering::SeqCst);
}

// --------------------------------------------------------------------------------- keys ---

/// Where this device's own key is kept (`$REALHIRES_LINK_KEY`, else in the data folder).
pub fn key_file() -> PathBuf {
    std::env::var_os("REALHIRES_LINK_KEY").filter(|x| !x.is_empty()).map(PathBuf::from).unwrap_or_else(|| crate::store::data_dir().join("link.key"))
}

/// The key kept in `file`; a new one is made and kept when there is none.
fn own_key(file: &Path) -> SecretKey {
    let kept = std::fs::read_to_string(file).ok().and_then(|t| bytes_of(t.trim()));
    if let Some(bytes) = kept {
        return SecretKey::from_bytes(&bytes);
    }
    let bytes = remote::random::<32>();
    if let Err(e) = keep_key(file, &remote::hex(&bytes)) {
        crate::applog::warning("Link", &format!("This device's key could not be kept ({e}), so devices must be paired again after the app is closed."));
    }
    SecretKey::from_bytes(&bytes)
}

fn keep_key(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}

fn bytes_of(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn id_of(key: &str) -> Option<EndpointId> {
    EndpointId::from_bytes(&bytes_of(key)?).ok()
}

/// Whether `key` is a device's public key, as [`Node::key`] writes it.
pub fn is_key(key: &str) -> bool {
    id_of(key).is_some()
}

fn new_code() -> String {
    let mut code = String::new();
    while code.len() < CODE_LEN {
        let [b] = remote::random::<1>();
        // (only whole multiples of the alphabet, so every letter is equally likely)
        if (b as usize) < LETTERS.len() * (256 / LETTERS.len()) {
            code.push(LETTERS[b as usize % LETTERS.len()] as char);
        }
    }
    code
}

/// A code as it was typed, without spaces and in capitals.
pub fn tidy_code(typed: &str) -> String {
    typed.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

/// The key a code stands for; slow on purpose, so that trying codes is slow too.
fn key_of_code(code: &str) -> SecretKey {
    let mut key = [0u8; 32];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        std::num::NonZeroU32::new(200_000).expect("not zero"),
        b"universal-music-player link 1",
        tidy_code(code).as_bytes(),
        &mut key,
    );
    SecretKey::from_bytes(&key)
}

// ----------------------------------------------------------------------------- requests ---

/// Which of the app's servers answers a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// `remote`: the library, its changes, the control
    Remote,
    /// `netshare`: the songs and their covers
    Media,
}

/// The server a request goes to, from its head; None for what is not carried (browsing the
/// shared library, the page for a phone's browser, pairing, receiving songs).
pub fn service(head: &[u8]) -> Option<Service> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?, first.next()?);
    let path = target.split('?').next()?;
    let reads = method == "GET" || method == "HEAD";
    let has_token = || text.split("\r\n").skip(1).take_while(|l| !l.is_empty()).any(|l| l.to_ascii_lowercase().starts_with("authorization:"));
    match path {
        "/description.xml" | "/status" | "/search" | "/library" if reads => Some(Service::Remote),
        "/command" | "/changes" if method == "POST" => Some(Service::Remote),
        "/play-on" if method == "GET" || method == "POST" => Some(Service::Remote),
        _ if reads && path.starts_with("/lyrics/") => Some(Service::Remote), // 2.55.1
        _ if method == "POST" && path.starts_with("/addon/") => Some(Service::Remote), // 2.60
        _ if reads && path.starts_with("/media/") => Some(Service::Media),
        // (both servers have covers; the one of the control asks for the token)
        _ if reads && path.starts_with("/cover/") => Some(if has_token() { Service::Remote } else { Service::Media }),
        _ => None,
    }
}

/// Reads up to the end of a request's head; the bytes may go on into its body.
async fn read_head(from: &mut (impl AsyncRead + Unpin), mut head: Vec<u8>) -> std::io::Result<Vec<u8>> {
    let mut piece = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = from.read(&mut piece).await?;
        if n == 0 || head.len() + n > MAX_HEAD {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        head.extend_from_slice(&piece[..n]);
    }
    Ok(head)
}

/// An answer made here: a sentence, as `remote`'s server gives them.
async fn refuse(to: &mut (impl AsyncWrite + Unpin), code: u16, sentence: &str) {
    let body = json::dumps(&Obj::new().put("error", sentence).build(), json::Style::COMPACT);
    let reason = match code {
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Bad Gateway",
    };
    let head = format!("HTTP/1.1 {code} {reason}\r\nConnection: close\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n", body.len());
    let _ = to.write_all(head.as_bytes()).await;
    let _ = to.write_all(body.as_bytes()).await;
    let _ = to.shutdown().await;
}

async fn copy(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
    let mut piece = vec![0u8; 64 * 1024];
    loop {
        let n = from.read(&mut piece).await?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&piece[..n]).await?;
    }
}

/// Carries one request, whose head was sent, and its answer from a connection on this device to a
/// stream of the link, until the answer has ended (or either side has gone away).  False: the
/// link was lost before anything was answered.
async fn carry_out(tcp: &mut TcpStream, mut send: SendStream, mut recv: RecvStream) -> bool {
    let (mut tcp_read, mut tcp_write) = tcp.split();
    let body = async {
        let _ = copy(&mut tcp_read, &mut send).await;
        std::future::pending::<()>().await
    };
    let answered = async {
        let mut first = [0u8; 2048];
        let n = match recv.read(&mut first).await {
            Ok(Some(n)) => n,
            Ok(None) => 0,
            Err(_) => return false,
        };
        let rest = async {
            tcp_write.write_all(&first[..n]).await?;
            copy(&mut recv, &mut tcp_write).await?;
            tcp_write.shutdown().await
        };
        if rest.await.is_err() {
            let _ = recv.stop(0u32.into());
        }
        true
    };
    let answered = tokio::select! {
        () = body => true, // (it never ends)
        done = answered => done,
    };
    let _ = send.finish();
    answered
}

/// The same from a stream of the link to one of this device's servers.
async fn carry_in(mut tcp: TcpStream, mut send: SendStream, mut recv: RecvStream) {
    let (mut tcp_read, mut tcp_write) = tcp.split();
    let body = async {
        let _ = copy(&mut recv, &mut tcp_write).await;
        std::future::pending::<()>().await
    };
    tokio::select! {
        () = body => {}
        r = copy(&mut tcp_read, &mut send) => match r {
            Ok(()) => { let _ = send.finish(); }
            // (the answer was cut off: the other side must not take it for whole)
            Err(_) => { let _ = send.reset(1u32.into()); }
        },
    }
}

// --------------------------------------------------------------------------------- node ---

/// What a [`Node`] is started with.
#[derive(Clone, Debug)]
pub struct Config {
    /// the file with this device's own key
    pub key: PathBuf,
    /// a connection nobody used for this long is closed
    pub idle: Duration,
    /// false: only nodes of this process are found, on this computer (for the tests, which
    /// must not use iroh's servers)
    pub internet: bool,
    /// where Proton VPN's server answers and how often it is asked (the tests have their own;
    /// None: it is not asked)
    pub proton: Option<(std::net::SocketAddr, Duration)>,
    /// another relay than iroh's; without `internet`, then the only way between the devices
    pub relay: Option<String>,
}

impl Default for Config {
    fn default() -> Config {
        let internet = std::env::var_os("REALHIRES_LINK_LOCAL").is_none();
        Config { key: key_file(), idle: Duration::from_secs(60), internet, proton: internet.then_some((linkport::PROTON, linkport::AGAIN)), relay: None }
    }
}

/// How a paired computer is reached now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// false: through a relay
    pub direct: bool,
    /// the time to the computer and back, in milliseconds
    pub delay_ms: u32,
    /// why no song comes through (`NO_PORT` or `BLOCKED`), once no direct way was found
    pub trouble: Option<&'static str>,
}

/// The pairing code of [`Node::offer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offered {
    /// none is shown
    Nothing,
    /// the device is getting ready to be found by it
    Preparing,
    Code(String, Duration),
    /// a sentence for the user
    Failed(String),
}

/// A device that asks to be paired ([`Node::offer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub name: String,
    pub id: String,
    pub key: String,
}

/// What it is given: a token, and this copy's name and id.  Also what [`Node::pair`] brings
/// back, with the computer's key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Admitted {
    pub token: String,
    pub name: String,
    pub id: String,
    pub key: String,
}

/// Which devices may come in, and where their requests go.
#[derive(Clone, Default, PartialEq)]
struct Host {
    paired: HashSet<EndpointId>,
    remote_port: u16,
    media_port: u16,
}

struct Offer {
    code: String,
    /// when the code ends (None: still preparing)
    until: Option<Instant>,
    failed: Option<String>,
    task: tokio::task::AbortHandle,
}

struct Inner {
    cfg: Config,
    secret: SecretKey,
    /// open while devices may come in or a connection to a computer is used
    endpoint: tokio::sync::Mutex<Option<Endpoint>>,
    /// the port forwarded to this computer, which the endpoint then uses
    forwarded: Mutex<Option<Forwarded>>,
    /// the port of the router, when it was asked for one
    router: Mutex<Option<watch::Receiver<Option<Forwarded>>>>,
    /// how many connections to computers need the endpoint
    users: AtomicUsize,
    host: watch::Sender<Host>,
    hosting: AtomicBool,
    /// whether something is open for the paired devices, the router's port included
    letting_in: watch::Sender<bool>,
    doors: Mutex<HashMap<EndpointId, Arc<Door>>>,
    /// Android 1.11: songs are asked for in their smaller version
    save_data: AtomicBool,
    offer: Mutex<Option<Offer>>,
    /// the devices that came in, by whose connections their own songs are fetched
    guests: Mutex<HashMap<EndpointId, Guest>>,
}

/// A paired device that is connected to this computer, or was.
struct Guest {
    connection: Option<Connection>,
    /// where its songs are fetched (0: nothing was asked for yet)
    port: u16,
}

/// This device's end of its connections.  Dropping it closes them.
pub struct Node {
    inner: Arc<Inner>,
}

/// The threads of every node.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("link").enable_all().build().expect("the threads of the link"))
}

/// The nodes of this process that do not use the internet (`Config::internet`).
fn neighbours() -> &'static MemoryLookup {
    static NEIGHBOURS: OnceLock<MemoryLookup> = OnceLock::new();
    NEIGHBOURS.get_or_init(MemoryLookup::new)
}

async fn bind(cfg: &Config, secret: SecretKey, alpns: Vec<Vec<u8>>, forwarded: Option<Forwarded>) -> Result<Endpoint, Failure> {
    let mut builder = if cfg.internet {
        // (the router is asked for a port by `RouterPort`)
        Endpoint::builder(presets::N0).portmapper_config(PortmapperConfig::Disabled)
    } else {
        Endpoint::builder(presets::Minimal).clear_ip_transports().bind_addr((Ipv4Addr::LOCALHOST, forwarded.map_or(0, |f| f.port())))?.address_lookup(neighbours().clone())
    };
    if let Some(relay) = &cfg.relay {
        builder = builder.relay_mode(RelayMode::custom([relay.parse::<RelayUrl>()?]));
        if !cfg.internet {
            builder = builder.clear_ip_transports();
        }
    }
    if let Some(f) = forwarded {
        if cfg.internet {
            let not_needed = BindOpts::default().set_is_required(false);
            builder = builder.clear_ip_transports().bind_addr((Ipv4Addr::UNSPECIFIED, f.port()))?.bind_addr_with_opts((Ipv6Addr::UNSPECIFIED, 0), not_needed)?;
        }
        builder = builder.external_addr(f.into());
    }
    let e = builder.secret_key(secret).alpns(alpns).bind().await?;
    if !cfg.internet {
        let relay = cfg.relay.as_ref().and_then(|r| r.parse().ok()).map(TransportAddr::Relay);
        let addrs = e.bound_sockets().into_iter().map(TransportAddr::Ip).chain(relay).collect();
        neighbours().set_endpoint_info(EndpointAddr { id: e.id(), addrs });
    }
    Ok(e)
}

/// Whether the endpoint has reached iroh's servers, within `wait`.
async fn online(cfg: &Config, e: &Endpoint, wait: Duration) -> bool {
    !cfg.internet || timeout(wait, e.online()).await.is_ok()
}

impl Node {
    pub fn new(cfg: Config) -> Node {
        let secret = own_key(&cfg.key);
        Node {
            inner: Arc::new(Inner {
                cfg,
                secret,
                endpoint: Default::default(),
                forwarded: Default::default(),
                router: Default::default(),
                users: AtomicUsize::new(0),
                host: watch::Sender::new(Host::default()),
                hosting: AtomicBool::new(false),
                letting_in: watch::Sender::new(false),
                doors: Default::default(),
                offer: Default::default(),
                guests: Default::default(),
                save_data: AtomicBool::new(false),
            }),
        }
    }

    /// This device's public key (64 hexadecimal digits), by which the others know it.
    pub fn key(&self) -> String {
        remote::hex(self.inner.secret.public().as_bytes())
    }

    /// Lets the devices with the keys `paired` in: their requests go to the app's servers on
    /// these ports of this computer (0: that server does not run).  Without any key, nobody is
    /// let in and nothing is open.
    pub fn serve(&self, paired: &[String], remote_port: u16, media_port: u16) {
        let host = Host { paired: paired.iter().filter_map(|k| id_of(k)).collect(), remote_port, media_port };
        let some = !host.paired.is_empty();
        self.inner.host.send_if_modified(|h| {
            let changed = *h != host;
            *h = host;
            changed
        });
        if some && !self.inner.hosting.swap(true, Ordering::SeqCst) {
            runtime().spawn(host_loop(Arc::downgrade(&self.inner), self.inner.host.subscribe()));
        }
    }

    /// Lets nobody in any more and waits until everything that was open for them is closed (at
    /// most three seconds), so that the app can end and leaves no port open in the router.
    pub fn stop_serving(&self) {
        self.serve(&[], 0, 0);
        let mut open = self.inner.letting_in.subscribe();
        runtime().block_on(async move {
            let _ = timeout(Duration::from_secs(3), open.wait_for(|open| !open)).await;
        });
    }

    /// Opens the door to the paired computer with this key: the port of 127.0.0.1 that answers
    /// as its servers do (`port` when it is free).  Nothing is connected before it is used.
    pub fn reach(&self, key: &str, port: u16) -> Result<u16, String> {
        let id = id_of(key).ok_or(remote::NOT_PAIRED)?;
        let mut doors = self.inner.doors.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = doors.get(&id) {
            return Ok(d.port);
        }
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).or_else(|_| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)));
        let opened = listener.and_then(|l| {
            l.set_nonblocking(true)?;
            let port = l.local_addr()?.port();
            let _threads = runtime().enter();
            Ok((TcpListener::from_std(l)?, port))
        });
        let (listener, port) = opened.map_err(|e| format!("The connection to the other device could not be prepared: no port could be opened ({e})."))?;
        let door = Arc::new_cyclic(|this: &std::sync::Weak<Door>| Door { id, port, connection: Default::default(), active: AtomicUsize::new(0), asked: AtomicUsize::new(0), used: Mutex::new(Instant::now()), task: OnceLock::new(), made: Mutex::new(Instant::now()), trouble: Mutex::new(None), leaving: AtomicBool::new(false), ahead: shelf(Arc::downgrade(&self.inner), this.clone()) });
        let task = runtime().spawn(door_loop(Arc::downgrade(&self.inner), door.clone(), listener)).abort_handle();
        let _ = door.task.set(task);
        door.ahead.save_data(self.inner.save_data.load(Ordering::SeqCst));
        doors.insert(id, door);
        Ok(port)
    }

    /// Closes the door to a computer (its pairing was removed).
    pub fn leave(&self, key: &str) {
        let door = id_of(key).and_then(|id| self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).remove(&id));
        if let Some(d) = door {
            d.shut();
            let inner = self.inner.clone();
            runtime().spawn(async move { d.hang_up(&inner).await });
        }
    }

    /// 2.55.1: the user is done with this computer (Disconnect): the connection ends as soon as
    /// what was just sent, such as the play of the last song, is through, not after
    /// `Config::idle`.  [`Node::take_up`] keeps it after all, and so does whatever else asks that
    /// computer for something from then on (Play On, its page).
    pub fn done_with(&self, key: &str) {
        let Some(door) = self.door(key) else { return };
        door.leaving.store(true, Ordering::SeqCst);
        door.ahead.load_next(None);
        let inner = self.inner.clone();
        runtime().spawn(async move {
            tokio::time::sleep(DONE).await;
            let asked = door.asked.load(Ordering::SeqCst);
            while door.active.load(Ordering::SeqCst) > 0 || door.quiet_for() < DONE {
                tokio::time::sleep(DONE / 8).await;
                if door.asked.load(Ordering::SeqCst) != asked {
                    return; // (`door_loop()` closes it later)
                }
            }
            if door.leaving.swap(false, Ordering::SeqCst) {
                door.ahead.clear();
                if door.hang_up(&inner).await {
                    crate::applog::info("Link", "The connection to the paired computer was closed.");
                }
            }
        });
    }

    /// 2.55.1: this computer is used again.
    pub fn take_up(&self, key: &str) {
        if let Some(d) = self.door(key) {
            d.leaving.store(false, Ordering::SeqCst);
        }
    }

    /// Android 1.9.2: the song that comes after the one that plays, by its address (None: there is
    /// none).  When it is behind one of the doors, its beginning is loaded as soon as the song
    /// that plays needs nothing, so that the change does not wait for the network.
    pub fn load_next(&self, song: Option<&str>) {
        let doors: Vec<Arc<Door>> = self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        let _threads = runtime().enter();
        for d in doors {
            let path = song.and_then(|s| s.strip_prefix(&format!("http://127.0.0.1:{}", d.port))).filter(|p| p.starts_with("/media/"));
            d.ahead.load_next(path);
        }
    }

    /// Android 1.11, the data saver: from now on the songs of the paired computers are asked for in
    /// a smaller version (`smaller.rs`), or as they are.  A song that plays stays as it came.
    pub fn save_data(&self, on: bool) {
        if self.inner.save_data.swap(on, Ordering::SeqCst) == on {
            return;
        }
        for d in self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).values() {
            d.ahead.save_data(on);
        }
        crate::applog::info("Link", if on { "Data saver: songs of the paired computer come in a smaller version." } else { "Songs of the paired computer come as they are." });
    }

    /// Whether the song at this address came in its smaller version (None: it did not come yet, or
    /// from somewhere else).
    pub fn is_small(&self, song: &str) -> Option<bool> {
        self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).values().find_map(|d| d.ahead.is_small(song.strip_prefix(&format!("http://127.0.0.1:{}", d.port))?))
    }

    fn door(&self, key: &str) -> Option<Arc<Door>> {
        self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).get(&id_of(key)?).cloned()
    }

    /// Whether a connection to the computer with this key is open, or just being made.
    pub fn is_connected(&self, key: &str) -> bool {
        self.door(key).is_some_and(|d| d.connection.try_lock().map_or(true, |c| c.is_some()))
    }

    /// How the computer with this key is reached now (None: no connection is open, or it is just
    /// changing its way; [`Node::is_connected`] tells them apart).
    pub fn way(&self, key: &str) -> Option<Way> {
        let door = self.door(key)?;
        let connection = door.connection.try_lock().ok()?.as_ref().map(|(c, _)| c.clone())?;
        let way = way_of(&connection)?;
        let trouble = *door.trouble.lock().unwrap_or_else(|e| e.into_inner());
        Some(Way { trouble: trouble.filter(|_| !way.direct), ..way })
    }

    /// Whether this computer has a port under which paired devices reach it directly from any
    /// network (None: nobody is let in now).
    pub fn has_port(&self) -> Option<bool> {
        self.inner.letting_in.borrow().then(|| self.inner.has_port())
    }

    // ------------------------------------------------------------------------ pairing ---

    /// Makes a pairing code and listens for the device that types it: `admit` gives that
    /// device its token.  A code offered before no longer works.
    pub fn offer(&self, admit: impl Fn(Asking) -> Admitted + Send + Sync + 'static) {
        self.withdraw();
        let code = new_code();
        let inner = Arc::downgrade(&self.inner);
        // (the lock is held until the offer is there, so that the task finds it)
        let mut offer = self.inner.offer.lock().unwrap_or_else(|e| e.into_inner());
        let (cfg, own, its_code) = (self.inner.cfg.clone(), self.key(), code.clone());
        let task = runtime().spawn(async move {
            let failed = pairing_loop(&inner, &cfg, &its_code, &own, &admit).await.err();
            let Some(inner) = inner.upgrade() else { return };
            let mut offer = inner.offer.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(o) = offer.as_mut().filter(|o| o.code == its_code) {
                match failed {
                    Some(why) => o.failed = Some(why),
                    None => *offer = None,
                }
            }
        });
        *offer = Some(Offer { code, until: None, failed: None, task: task.abort_handle() });
    }

    /// The code to show now.
    pub fn offered(&self) -> Offered {
        let offer = self.inner.offer.lock().unwrap_or_else(|e| e.into_inner());
        match offer.as_ref() {
            None => Offered::Nothing,
            Some(Offer { failed: Some(why), .. }) => Offered::Failed(why.clone()),
            Some(Offer { until: None, .. }) => Offered::Preparing,
            Some(Offer { code, until: Some(until), .. }) => match until.saturating_duration_since(Instant::now()) {
                left if left.is_zero() => Offered::Nothing,
                left => Offered::Code(format!("{} {}", &code[..4], &code[4..]), left),
            },
        }
    }

    /// Takes the code back.
    pub fn withdraw(&self) {
        if let Some(o) = self.inner.offer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            o.task.abort();
        }
    }

    /// Pairs this device (its name and id) with the one that shows `code`.  This can take half
    /// a minute, so it is called from a thread.  An error is a sentence for the user.
    pub fn pair(&self, code: &str, name: &str, id: &str) -> Result<Admitted, String> {
        let code = tidy_code(code);
        if code.len() != CODE_LEN {
            return Err(CODE_LENGTH.into());
        }
        let ask = json::dumps(&Obj::new().put("name", name).put("id", id).build(), json::Style::COMPACT);
        let inner = self.inner.clone();
        runtime().block_on(async move {
            let user = User::new(&inner);
            let result = match inner.open().await {
                Ok(e) => match timeout(CONNECT, ask_to_pair(&e, &code, &ask)).await {
                    Ok(Ok(admitted)) => Ok(admitted),
                    _ if !online(&inner.cfg, &e, Duration::from_secs(1)).await => Err(NO_INTERNET.to_string()),
                    Ok(Err(e)) => {
                        crate::applog::info("Link", &format!("Pairing by a code ended: {e}"));
                        Err(NO_SUCH_CODE.to_string())
                    }
                    Err(_) => Err(NO_SUCH_CODE.to_string()),
                },
                Err(e) => Err(e),
            };
            drop(user);
            inner.close_if_unused().await;
            result
        })
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.withdraw();
        let doors: Vec<Arc<Door>> = self.inner.doors.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, d)| d).collect();
        self.inner.host.send_replace(Host::default());
        let inner = self.inner.clone();
        for d in &doors {
            d.shut();
        }
        runtime().spawn(async move {
            for d in doors {
                d.hang_up(&inner).await;
            }
            if let Some(e) = inner.endpoint.lock().await.take() {
                e.close().await;
            }
        });
    }
}

/// Says that the endpoint is needed.
struct User(Arc<Inner>);

impl User {
    fn new(inner: &Arc<Inner>) -> User {
        inner.users.fetch_add(1, Ordering::SeqCst);
        User(inner.clone())
    }
}

impl Drop for User {
    fn drop(&mut self) {
        self.0.users.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Inner {
    /// The endpoint, opened when it is not.  The caller holds a [`User`] or is the host.
    async fn open(&self) -> Result<Endpoint, String> {
        let mut slot = self.endpoint.lock().await;
        if let Some(e) = slot.as_ref().filter(|e| !e.is_closed()) {
            return Ok(e.clone());
        }
        let forwarded = *self.forwarded.lock().unwrap_or_else(|e| e.into_inner());
        let mut bound = bind(&self.cfg, self.secret.clone(), vec![], forwarded).await;
        if let (Err(e), Some(_)) = (&bound, forwarded) {
            crate::applog::warning("Link", &format!("The forwarded port could not be used: {e}"));
            bound = bind(&self.cfg, self.secret.clone(), vec![], None).await;
        }
        match bound {
            Ok(e) => Ok(slot.insert(e).clone()),
            Err(e) => {
                crate::applog::warning("Link", &format!("The connection to paired devices could not be prepared: {e}"));
                Err(NO_INTERNET.into())
            }
        }
    }

    fn has_port(&self) -> bool {
        let router = self.router.lock().unwrap_or_else(|e| e.into_inner());
        self.forwarded.lock().unwrap_or_else(|e| e.into_inner()).is_some() || router.as_ref().is_some_and(|r| r.borrow().is_some())
    }

    /// From now on the endpoint uses this forwarded port: one that is open with another is
    /// closed.  (Its connections end; with the port, the way to the internet has changed.)
    async fn use_port(&self, port: Option<Forwarded>) {
        let mut slot = self.endpoint.lock().await;
        let before = std::mem::replace(&mut *self.forwarded.lock().unwrap_or_else(|e| e.into_inner()), port);
        if before != port {
            if let Some(e) = slot.take() {
                e.close().await;
            }
        }
    }

    async fn close_if_unused(&self) {
        let mut slot = self.endpoint.lock().await;
        if self.users.load(Ordering::SeqCst) == 0 && self.host.borrow().paired.is_empty() {
            if let Some(e) = slot.take() {
                e.close().await;
            }
        }
    }
}

fn way_of(c: &Connection) -> Option<Way> {
    c.paths().iter().find(|p| p.is_selected()).map(|p| Way { direct: p.is_ip(), delay_ms: p.rtt().as_millis().min(u32::MAX as u128) as u32, trouble: None })
}

fn way_text(way: Option<Way>) -> String {
    match way {
        Some(Way { direct: true, delay_ms, .. }) => format!("directly, {delay_ms} ms"),
        Some(Way { direct: false, delay_ms, .. }) => format!("through a relay, {delay_ms} ms"),
        None => "the way is not known yet".into(),
    }
}

// ----------------------------------------------------------- the computer with the songs ---

/// Lets paired devices in for as long as there are any.
async fn host_loop(inner: std::sync::Weak<Inner>, mut host: watch::Receiver<Host>) {
    loop {
        // nobody is paired: nothing is open
        if host.wait_for(|h| !h.paired.is_empty()).await.is_err() {
            return;
        }
        let Some(i) = inner.upgrade() else { return };
        i.letting_in.send_replace(true);
        let (tell, mut forwarded) = watch::channel(None);
        if let Some((server, again)) = i.cfg.proton {
            tokio::spawn(linkport::follow(server, again, tell));
            let _ = timeout(Duration::from_secs(12), forwarded.changed()).await;
        }
        drop(i);
        let mut over = false;
        while !over && !host.borrow().paired.is_empty() {
            let Some(i) = inner.upgrade() else { return };
            let port = *forwarded.borrow_and_update();
            i.use_port(port).await;
            let Ok(endpoint) = i.open().await else {
                drop(i);
                let _ = timeout(Duration::from_secs(15), host.changed()).await;
                continue;
            };
            let router = if i.cfg.internet && port.is_none() { RouterPort::ask(&endpoint) } else { None };
            *i.router.lock().unwrap_or_else(|e| e.into_inner()) = router.as_ref().map(RouterPort::given);
            drop(i);
            endpoint.set_alpns(vec![ALPN.to_vec()]);
            loop {
                tokio::select! {
                    incoming = endpoint.accept() => match incoming {
                        Some(incoming) => {
                            tokio::spawn(let_in(inner.clone(), incoming, host.clone()));
                        }
                        None => break, // closed
                    },
                    changed = host.changed() => {
                        over = changed.is_err();
                        if over || host.borrow().paired.is_empty() {
                            break;
                        }
                    }
                    Ok(()) = forwarded.changed() => break,
                }
            }
            endpoint.set_alpns(vec![]);
            if let Some(r) = router {
                r.give_back().await;
            }
        }
        match inner.upgrade() {
            Some(i) if !over => {
                i.close_if_unused().await;
                i.letting_in.send_replace(false);
            }
            _ => return,
        }
    }
}

/// One connection of another device, until it ends or its pairing is removed.
async fn let_in(inner: std::sync::Weak<Inner>, incoming: iroh::endpoint::Incoming, mut host: watch::Receiver<Host>) {
    let Ok(Ok(c)) = timeout(CONNECT, incoming).await else { return };
    let id = c.remote_id();
    if let Some(i) = inner.upgrade().filter(|_| host.borrow().paired.contains(&id)) {
        let mut guests = i.guests.lock().unwrap_or_else(|e| e.into_inner());
        let port = guests.get(&id).map_or(0, |g| g.port);
        guests.insert(id, Guest { connection: Some(c.clone()), port });
    }
    'paired: while host.borrow_and_update().paired.contains(&id) {
        tokio::select! {
            stream = c.accept_bi() => match stream {
                Ok((send, recv)) => {
                    let host = host.borrow().clone();
                    tokio::spawn(answer(inner.clone(), id, host, send, recv));
                }
                Err(_) => break 'paired,
            },
            changed = host.changed() => if changed.is_err() { break },
        }
    }
    if let Some(i) = inner.upgrade() {
        let mut guests = i.guests.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = guests.get_mut(&id).filter(|g| g.connection.as_ref().is_some_and(|o| o.stable_id() == c.stable_id())) {
            g.connection = None; // (kept, it would keep the endpoint's port open)
        }
    }
    // (nobody is let in any more: the app is being closed, and the pairing stays)
    let removed = !host.borrow().paired.is_empty();
    c.close(if removed { CLOSED_NOT_PAIRED } else { 0 }.into(), b"");
    let _ = timeout(SIGN_OF_LIFE, c.closed()).await;
}

/// One stream of a paired device: a sign of life (a zero; the answer says whether this computer
/// has a port for direct connections), or a request.
async fn answer(inner: std::sync::Weak<Inner>, id: EndpointId, host: Host, mut send: SendStream, mut recv: RecvStream) {
    let mut first = [0u8; 1];
    if recv.read_exact(&mut first).await.is_err() {
        return;
    }
    if first == [0] {
        let has_port = inner.upgrade().is_some_and(|i| i.has_port());
        let _ = send.write_all(&[has_port as u8]).await;
        let _ = send.finish();
        return;
    }
    let Ok(Ok(mut head)) = timeout(Duration::from_secs(15), read_head(&mut recv, first.to_vec())).await else { return };
    if head.starts_with(b"POST /play-on") {
        if let (Some(port), Some(end)) = (fetching_port(&inner, id).await, head.windows(2).position(|w| w == b"\r\n")) {
            head.splice(end..end, format!("\r\n{PORT_HEADER}: {port}").into_bytes());
        }
    }
    let port = match service(&head) {
        Some(Service::Remote) => host.remote_port,
        Some(Service::Media) => host.media_port,
        None => return refuse(&mut send, 404, remote::BAD_REQUEST).await,
    };
    if port == 0 {
        return refuse(&mut send, 403, NOT_OFFERED).await;
    }
    match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
        Ok(mut tcp) => {
            if tcp.write_all(&head).await.is_ok() {
                carry_in(tcp, send, recv).await;
            }
        }
        Err(_) => refuse(&mut send, 403, NOT_OFFERED).await,
    }
}

/// The port of 127.0.0.1 where this computer fetches the songs of the device `id`.
async fn fetching_port(inner: &std::sync::Weak<Inner>, id: EndpointId) -> Option<u16> {
    let i = inner.upgrade()?;
    let known = i.guests.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map(|g| g.port)?;
    if known != 0 {
        return Some(known);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.ok()?;
    let port = listener.local_addr().ok()?.port();
    i.guests.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&id)?.port = port;
    let inner = inner.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let connection = inner.upgrade().and_then(|i| i.guests.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map(|g| g.connection.clone()));
            match connection {
                Some(Some(c)) => {
                    tokio::spawn(fetch(c, tcp));
                }
                Some(None) => {} // (it is not connected now)
                None => return,
            }
        }
    });
    Some(port)
}

/// One request for a song of a paired device, through the connection it came in by.
async fn fetch(connection: Connection, mut tcp: TcpStream) {
    let Ok(Ok(head)) = timeout(Duration::from_secs(15), read_head(&mut tcp, vec![])).await else { return };
    let sent = async {
        let (mut send, recv) = connection.open_bi().await?;
        send.write_all(&head).await?;
        Ok::<_, Failure>((send, recv))
    };
    let done = match timeout(SIGN_OF_LIFE, sent).await {
        Ok(Ok((send, recv))) => carry_out(&mut tcp, send, recv).await,
        _ => false,
    };
    if !done {
        refuse(&mut tcp, 502, NO_ANSWER).await;
    }
}

/// Listens under the code's key until a device was admitted or the time is over.
async fn pairing_loop(inner: &std::sync::Weak<Inner>, cfg: &Config, code: &str, own: &str, admit: &(impl Fn(Asking) -> Admitted + Send + Sync)) -> Result<(), String> {
    let its_code = code.to_string();
    let secret = tokio::task::spawn_blocking(move || key_of_code(&its_code)).await.map_err(|e| e.to_string())?;
    let e = bind(cfg, secret, vec![PAIR_ALPN.to_vec()], None).await.map_err(|e| {
        crate::applog::warning("Link", &format!("A pairing code could not be prepared: {e}"));
        NO_INTERNET.to_string()
    })?;
    if !online(cfg, &e, CONNECT).await {
        e.close().await;
        return Err(NO_INTERNET.into());
    }
    if let Some(inner) = inner.upgrade() {
        if let Some(o) = inner.offer.lock().unwrap_or_else(|e| e.into_inner()).as_mut().filter(|o| o.code == code) {
            o.until = Some(Instant::now() + remote::CODE_VALID);
        }
    }
    let _ = timeout(remote::CODE_VALID, async {
        while let Some(incoming) = e.accept().await {
            match timeout(CONNECT, admit_one(incoming, own, admit)).await {
                Ok(Ok(())) => return,
                Ok(Err(e)) => {
                    crate::applog::info("Link", &format!("A device could not be paired by the code: {e}"));
                }
                Err(_) => {}
            }
        }
    })
    .await;
    e.close().await;
    Ok(())
}

async fn admit_one(incoming: iroh::endpoint::Incoming, own: &str, admit: &(impl Fn(Asking) -> Admitted + Send + Sync)) -> Result<(), Failure> {
    let c = incoming.await?;
    let (mut send, mut recv) = c.accept_bi().await?;
    let v = json::parse(&String::from_utf8_lossy(&recv.read_to_end(4096).await?)).map_err(|_| "its request could not be read")?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let a = admit(Asking { name: s("name"), id: s("id"), key: remote::hex(c.remote_id().as_bytes()) });
    let reply = Obj::new().put("token", a.token.as_str()).put("name", a.name.as_str()).put("id", a.id.as_str()).put("key", own).build();
    send.write_all(json::dumps(&reply, json::Style::COMPACT).as_bytes()).await?;
    send.finish()?;
    let _ = timeout(SIGN_OF_LIFE, c.closed()).await; // (the other device closes once it has read)
    Ok(())
}

// --------------------------------------------------------------------- the other device ---

async fn ask_to_pair(e: &Endpoint, code: &str, ask: &str) -> Result<Admitted, Failure> {
    let code = code.to_string();
    let id = tokio::task::spawn_blocking(move || key_of_code(&code).public()).await?;
    let mut last: Failure = NO_SUCH_CODE.into();
    // (the computer may have shown its code a moment before it can be found everywhere)
    for _ in 0..10 {
        match e.connect(id, PAIR_ALPN).await {
            Ok(c) => {
                let (mut send, mut recv) = c.open_bi().await?;
                send.write_all(ask.as_bytes()).await?;
                send.finish()?;
                let text = String::from_utf8_lossy(&recv.read_to_end(4096).await?).into_owned();
                c.close(0u32.into(), b"");
                let v = json::parse(&text).map_err(|_| "the answer could not be read")?;
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let a = Admitted { token: s("token"), name: s("name"), id: s("id"), key: s("key") };
                return if a.token.len() == 64 && is_key(&a.key) { Ok(a) } else { Err("the answer could not be read".into()) };
            }
            Err(e) => last = e.into(),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(last)
}

/// A paired computer as this device reaches it: a port here, and the connection while it is
/// used.
struct Door {
    id: EndpointId,
    port: u16,
    connection: tokio::sync::Mutex<Option<(Connection, User)>>,
    /// requests under way
    active: AtomicUsize,
    /// all the requests there were
    asked: AtomicUsize,
    /// when the last one ended
    used: Mutex<Instant>,
    task: OnceLock<tokio::task::AbortHandle>,
    /// when the connection there is now was made
    made: Mutex<Instant>,
    /// why it carries no song
    trouble: Mutex<Option<&'static str>>,
    /// the user is done with the computer (`Node::done_with()`)
    leaving: AtomicBool,
    /// its songs, loaded ahead of the music
    ahead: Arc<Shelf>,
}

/// A request under way.
struct Active(Arc<Door>);

impl Active {
    fn new(door: &Arc<Door>) -> Active {
        door.active.fetch_add(1, Ordering::SeqCst);
        door.asked.fetch_add(1, Ordering::SeqCst);
        Active(door.clone())
    }

    /// Something comes that nobody has to have asked for just now (a song is loaded ahead).
    fn quietly(door: &Arc<Door>) -> Active {
        door.active.fetch_add(1, Ordering::SeqCst);
        Active(door.clone())
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Takes the requests at a door, and closes the connection when nobody used it for a while.
async fn door_loop(inner: std::sync::Weak<Inner>, door: Arc<Door>, listener: TcpListener) {
    let idle = inner.upgrade().map(|i| i.cfg.idle).unwrap_or_default();
    let mut tick = tokio::time::interval((idle / 4).clamp(Duration::from_millis(50), Duration::from_secs(5)));
    let mut told = None;
    loop {
        tokio::select! {
            accepted = listener.accept() => match (accepted, inner.upgrade()) {
                (Ok((tcp, _)), Some(inner)) => {
                    tokio::spawn(request(inner, Active::new(&door), tcp));
                }
                (Err(_), Some(_)) => tokio::time::sleep(Duration::from_millis(200)).await,
                (_, None) => return,
            },
            _ = tick.tick() => {
                let Some(inner) = inner.upgrade() else { return };
                door.ahead.tidy();
                if door.active.load(Ordering::SeqCst) == 0 && door.quiet_for() > idle {
                    if door.hang_up(&inner).await {
                        crate::applog::info("Link", "The connection to the paired computer was closed: nothing used it.");
                    }
                    told = None;
                } else if let Some(way) = door.connection.try_lock().ok().and_then(|c| c.as_ref().and_then(|(c, _)| way_of(c))) {
                    if told != Some(way.direct) {
                        told = Some(way.direct);
                        crate::applog::info("Link", &format!("The paired computer is reached {}.", way_text(Some(way))));
                    }
                }
            }
        }
    }
}

/// One request at a door: carried to the computer, or answered with why it could not be.
async fn request(inner: Arc<Inner>, active: Active, mut tcp: TcpStream) {
    let door = &active.0;
    let Ok(Ok(head)) = timeout(Duration::from_secs(15), read_head(&mut tcp, vec![])).await else { return };
    let Some(service) = service(&head) else { return refuse(&mut tcp, 404, remote::BAD_REQUEST).await };
    if let Some(asked) = Asked::read(&head) {
        if let Err(r) = door.ahead.answer(&asked, &mut tcp).await {
            refuse(&mut tcp, r.code, &r.why).await;
        }
        return;
    }
    for last in [false, true] {
        let c = match door.connect_for(&inner, service).await {
            Ok(c) => c,
            Err(r) => return refuse(&mut tcp, r.code, &r.why).await,
        };
        let sent = async {
            let (mut send, recv) = c.open_bi().await?;
            send.write_all(&head).await?;
            Ok::<_, Failure>((send, recv))
        };
        let sent = sent.await;
        // (what a request brings with it is gone once it was sent)
        let once = last || (sent.is_ok() && !(head.starts_with(b"GET ") || head.starts_with(b"HEAD ")));
        if let Ok((send, recv)) = sent {
            if carry_out(&mut tcp, send, recv).await {
                return;
            }
        }
        // it was lost a moment ago: once more, on a new one
        if once {
            let r = refusal(closed_because(&c));
            return refuse(&mut tcp, r.code, &r.why).await;
        }
    }
}

fn refusal(why: &str) -> Refusal {
    Refusal { code: if why == remote::NOT_PAIRED { 401 } else { 502 }, why: why.to_string() }
}

/// The songs of the computer behind a door.
fn shelf(inner: std::sync::Weak<Inner>, door: std::sync::Weak<Door>) -> Arc<Shelf> {
    Shelf::new(Box::new(move |path, from, small| Box::pin(song_from(inner.clone(), door.clone(), path, from, small))), ahead::WINDOW)
}

/// Asks the computer for a song from byte `from` on (`small`: for its smaller version).
async fn song_from(inner: std::sync::Weak<Inner>, door: std::sync::Weak<Door>, path: String, from: u64, small: bool) -> Result<Answer, Refusal> {
    let (Some(inner), Some(door)) = (inner.upgrade(), door.upgrade()) else { return Err(refusal(NO_ANSWER)) };
    let active = Active::quietly(&door);
    let mut why = NO_ANSWER;
    let (saver, wait) = if small { (format!("{}: {}\r\n", smaller::ASKS, smaller::KBITS), FIRST_SMALL_BYTE) } else { (String::new(), FIRST_BYTE) };
    // (a connection that was lost a moment ago: once more, on a new one)
    for _ in 0..2 {
        let c = door.connect_for(&inner, Service::Media).await?;
        let asked = async {
            let (mut send, mut recv) = c.open_bi().await?;
            send.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes={from}-\r\n{saver}Connection: close\r\n\r\n").as_bytes()).await?;
            let head = read_head(&mut recv, vec![]).await?;
            Ok::<_, Failure>((head, send, recv))
        };
        match timeout(wait, asked).await {
            Ok(Ok((mut head, send, recv))) => {
                let end = head.windows(4).position(|w| w == b"\r\n\r\n").map_or(head.len(), |p| p + 4);
                let early = std::io::Cursor::new(head.split_off(end));
                return Ok(Answer { head, body: Box::new(early.chain(Coming { recv, _send: send, _active: active })) });
            }
            _ => why = closed_because(&c),
        }
    }
    Err(refusal(why))
}

/// A song on its way.
struct Coming {
    recv: RecvStream,
    /// (kept, so that the computer goes on)
    _send: SendStream,
    _active: Active,
}

impl AsyncRead for Coming {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        AsyncRead::poll_read(std::pin::Pin::new(&mut self.recv), cx, buf)
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = self.recv.stop(0u32.into());
    }
}

impl Door {
    fn quiet_for(&self) -> Duration {
        self.used.lock().unwrap_or_else(|e| e.into_inner()).elapsed()
    }

    /// Takes no more requests.
    fn shut(&self) {
        if let Some(t) = self.task.get() {
            t.abort();
        }
        self.ahead.clear();
    }

    /// Closes the connection, if there is one.
    async fn hang_up(&self, inner: &Arc<Inner>) -> bool {
        let Some((c, user)) = self.connection.lock().await.take() else { return false };
        c.close(0u32.into(), b"");
        drop(user);
        inner.close_if_unused().await;
        true
    }

    /// The connection to the computer: the one there is when it still answers, else a new one.
    async fn connect(self: &Arc<Self>, inner: &Arc<Inner>) -> Result<Connection, String> {
        let mut slot = self.connection.lock().await;
        if let Some((c, _)) = slot.as_ref() {
            let in_use = self.quiet_for() < FRESH;
            if c.close_reason().is_none() && (in_use || sign_of_life(c).await.is_some()) {
                return Ok(c.clone());
            }
            c.close(0u32.into(), b"");
            *slot = None;
        }
        let user = User::new(inner);
        let started = Instant::now();
        match self.dial(inner).await {
            Ok(c) => {
                crate::applog::info("Link", &format!("Connected to the paired computer after {:.1} s ({}).", started.elapsed().as_secs_f64(), way_text(way_of(&c))));
                *slot = Some((c.clone(), user));
                tokio::spawn(give(self.clone(), c.clone()));
                *self.made.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                // (counted from now, so that the next request does not ask for a sign of life)
                *self.used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                Ok(c)
            }
            Err(why) => {
                crate::applog::warning("Link", &format!("The paired computer was not reached: {why}"));
                drop(user);
                drop(slot);
                inner.close_if_unused().await;
                Err(why)
            }
        }
    }

    /// The connection for a request to that server.  (The relay is far too slow for songs: they
    /// would only stutter.)
    async fn connect_for(self: &Arc<Self>, inner: &Arc<Inner>, service: Service) -> Result<Connection, Refusal> {
        let c = self.connect(inner).await.map_err(|why| refusal(&why))?;
        if service == Service::Media {
            let made = *self.made.lock().unwrap_or_else(|e| e.into_inner());
            let trouble = no_direct_way(&c, made).await;
            *self.trouble.lock().unwrap_or_else(|e| e.into_inner()) = trouble;
            if let Some(why) = trouble {
                return Err(refusal(why));
            }
        }
        Ok(c)
    }

    async fn dial(&self, inner: &Arc<Inner>) -> Result<Connection, String> {
        let e = inner.open().await?;
        let started = Instant::now();
        // (iroh asks a computer it was just connected to only where it was then, so after the app
        // was closed and opened again there, the first try leads nowhere: it is a short one)
        let mut tries = [4, 10, 16].map(Duration::from_secs).into_iter();
        let mut wait = tries.next().unwrap_or(CONNECT);
        let c = loop {
            match timeout(wait, e.connect(self.id, ALPN)).await {
                Ok(Ok(c)) => break c,
                // (its app may have been opened a moment before it can be found everywhere)
                Ok(Err(_)) if started.elapsed() < NEW_THERE => tokio::time::sleep(Duration::from_millis(500)).await,
                other => {
                    if let Ok(Err(e)) = &other {
                        crate::applog::info("Link", &format!("Connecting ended: {e}"));
                    }
                    match tries.next().filter(|_| other.is_err()) {
                        Some(longer) => wait = longer,
                        None => return Err(if online(&inner.cfg, &e, Duration::from_secs(1)).await { NO_ANSWER } else { NO_INTERNET }.into()),
                    }
                }
            }
        };
        // a computer that no longer knows this device says so now
        if sign_of_life(&c).await.is_some() {
            return Ok(c);
        }
        Err(closed_because(&c).into())
    }
}

/// Why a connection that no longer answers was closed.
fn closed_because(c: &Connection) -> &'static str {
    match c.close_reason() {
        Some(ConnectionError::ApplicationClosed(a)) if a.error_code == CLOSED_NOT_PAIRED.into() => remote::NOT_PAIRED,
        _ => NO_ANSWER,
    }
}

/// Gives the computer the songs it was sent (`lend`), for as long as the connection is there.
async fn give(door: Arc<Door>, c: Connection) {
    while let Ok((send, recv)) = c.accept_bi().await {
        tokio::spawn(give_one(Active::new(&door), c.clone(), send, recv));
    }
}

async fn give_one(_active: Active, c: Connection, mut send: SendStream, mut recv: RecvStream) {
    let Ok(Ok(head)) = timeout(Duration::from_secs(15), read_head(&mut recv, vec![])).await else { return };
    let port = LENT.load(Ordering::SeqCst);
    if service(&head) != Some(Service::Media) || port == 0 {
        return refuse(&mut send, 404, remote::BAD_REQUEST).await;
    }
    if !way_of(&c).is_some_and(|w| w.direct) {
        return refuse(&mut send, 502, NO_PORT).await; // (as in `request()`)
    }
    match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
        Ok(mut tcp) => {
            if tcp.write_all(&head).await.is_ok() {
                carry_in(tcp, send, recv).await;
            }
        }
        Err(_) => refuse(&mut send, 404, remote::BAD_REQUEST).await,
    }
}

/// Whether the other end still answers, and then whether it has a port for direct connections.
async fn sign_of_life(c: &Connection) -> Option<bool> {
    let asked = async {
        let (mut send, mut recv) = c.open_bi().await?;
        send.write_all(&[0]).await?;
        send.finish()?;
        let mut answer = [0u8; 1];
        recv.read_exact(&mut answer).await?;
        Ok::<_, Failure>(answer == [1])
    };
    timeout(SIGN_OF_LIFE, asked).await.ok()?.ok()
}

/// Waits for the direct way of a connection made at `made`.  None when there is one, else why
/// there is none.
async fn no_direct_way(c: &Connection, made: Instant) -> Option<&'static str> {
    while !way_of(c).is_some_and(|w| w.direct) {
        if made.elapsed() > DIRECT_WAY {
            return Some(match sign_of_life(c).await {
                Some(true) => BLOCKED,
                Some(false) => NO_PORT,
                None => NO_ANSWER,
            });
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_the_same_key_however_it_is_typed() {
        let code = new_code();
        assert_eq!(code.len(), CODE_LEN);
        assert!(code.bytes().all(|b| LETTERS.contains(&b)), "{code}");
        assert_ne!(code, new_code());
        let typed = format!(" {}-{} ", code[..4].to_lowercase(), &code[4..]);
        assert_eq!(key_of_code(&code).public(), key_of_code(&typed).public());
        assert_ne!(key_of_code(&code).public(), key_of_code("22222222").public());
    }

    #[test]
    fn only_the_requests_the_library_needs_are_carried() {
        let s = |line: &str, more: &str| service(format!("{line} HTTP/1.1\r\nHost: x\r\n{more}\r\n").as_bytes());
        assert_eq!(s("GET /library?since=5", ""), Some(Service::Remote));
        assert_eq!(s("GET /description.xml", ""), Some(Service::Remote));
        assert_eq!(s("POST /changes", ""), Some(Service::Remote));
        assert_eq!(s("GET /play-on", ""), Some(Service::Remote));
        assert_eq!(s("GET /lyrics/ab12", ""), Some(Service::Remote));
        assert_eq!(s("POST /addon/ump.karaoke", ""), Some(Service::Remote));
        assert_eq!(s("GET /media/ab12.flac", "Range: bytes=0-\r\n"), Some(Service::Media));
        assert_eq!(s("HEAD /media/ab12.flac", ""), Some(Service::Media));
        assert_eq!(s("GET /cover/ab12.png", ""), Some(Service::Media));
        assert_eq!(s("GET /cover/ab12.png", "Authorization: Bearer 1\r\n"), Some(Service::Remote));
        for other in ["GET /", "POST /pair", "GET /addon/ump.karaoke", "POST /cds/control", "GET /cds.xml", "POST /transfer/song", "POST /media/ab12.flac", "GET /mediaX", "DELETE /library", ""] {
            assert_eq!(s(other, ""), None, "{other}");
        }
    }

    #[test]
    fn the_key_is_made_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("ump-link-key-{}", std::process::id()));
        let file = dir.join("data").join("link.key");
        let first = own_key(&file);
        assert_eq!(own_key(&file).public(), first.public());
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
        let text = remote::hex(first.public().as_bytes());
        assert!(is_key(&text) && !is_key("") && !is_key("zz") && !is_key(&text[1..]));
        std::fs::write(&file, "damaged").unwrap();
        assert_ne!(own_key(&file).public(), first.public());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
