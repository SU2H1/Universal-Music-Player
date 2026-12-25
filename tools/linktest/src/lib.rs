//! Can the phone and the PC reach each other through iroh on the user's residence Wi-Fi?
//!
//! The PC program shows a code of eight characters.  Both sides turn it into the same key, so
//! the phone finds the PC by the code alone (no address, no account), which is also how pairing
//! is meant to work in the app.  The phone then measures: which way the data goes (directly or
//! through a relay), the delay, and how fast the PC's data arrives, first the best way iroh
//! finds and then through the relay only.  The PC serves random bytes and nothing else, and no
//! address is written into a report, only its kind.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, TransportAddr, Watcher};

pub const ALPN: &[u8] = b"ump-linktest/1";
/// No 0/O, 1/I/L.
const LETTERS: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
/// How long a download runs, and how long the phone waits for a direct way.
const DOWNLOAD: Duration = Duration::from_secs(12);
const DIRECT_WAIT: Duration = Duration::from_secs(20);

type Error = Box<dyn std::error::Error + Send + Sync>;

/// The lines both sides write.
#[derive(Clone, Default)]
pub struct Log {
    lines: Arc<Mutex<String>>,
    echo: bool,
}

impl Log {
    pub fn new(echo: bool) -> Log {
        Log { lines: Arc::default(), echo }
    }

    pub fn line(&self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if self.echo {
            println!("{text}");
        }
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        lines.push_str(text);
        lines.push('\n');
    }

    pub fn text(&self) -> String {
        self.lines.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub fn new_code() -> String {
    use ring::rand::SecureRandom;
    let random = ring::rand::SystemRandom::new();
    let mut code = String::new();
    while code.len() < 8 {
        let mut byte = [0u8; 1];
        random.fill(&mut byte).expect("random bytes");
        // (only whole multiples of the alphabet, so every letter is equally likely)
        if (byte[0] as usize) < LETTERS.len() * (256 / LETTERS.len()) {
            code.push(LETTERS[byte[0] as usize % LETTERS.len()] as char);
        }
    }
    code
}

/// The PC's key, from the code: slow on purpose, so that trying codes is slow too.
pub fn key_of(code: &str) -> SecretKey {
    let code: String = code.to_ascii_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let mut key = [0u8; 32];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        std::num::NonZeroU32::new(200_000).expect("not zero"),
        b"universal-music-player linktest",
        code.as_bytes(),
        &mut key,
    );
    SecretKey::from_bytes(&key)
}

/// The kind of an address, without the address.
fn kind(addr: &TransportAddr) -> String {
    match addr {
        TransportAddr::Relay(url) => format!("relay {}", url.host_str().unwrap_or("?").split('.').next().unwrap_or("?")),
        TransportAddr::Ip(a) => match a.ip().to_canonical() {
            IpAddr::V4(v4) if v4.octets()[0] == 10 && v4.octets()[1] == 12 => "direct, through ZeroTier".into(),
            IpAddr::V4(v4) if v4.is_loopback() => "direct, this device itself".into(),
            IpAddr::V4(v4) if v4.is_private() => format!("direct, local address {}.x", v4.octets()[0]),
            IpAddr::V4(_) => "direct, public IPv4".into(),
            IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfe80 || v6.segments()[0] & 0xfe00 == 0xfc00 => "direct, local IPv6".into(),
            IpAddr::V6(_) => "direct, public IPv6".into(),
        },
        _ => "another way".into(),
    }
}

fn paths_text(c: &Connection) -> String {
    let paths = c.paths();
    let mut out: Vec<String> = paths
        .iter()
        .map(|p| format!("{}{} {:.0} ms", if p.is_selected() { "* " } else { "" }, kind(p.remote_addr()), p.rtt().as_secs_f64() * 1000.0))
        .collect();
    out.sort();
    if out.is_empty() { "none yet".into() } else { out.join(" | ") }
}

fn is_direct(c: &Connection) -> bool {
    c.paths().iter().any(|p| p.is_selected() && p.is_ip())
}

async fn describe_network(e: &Endpoint, log: &Log) {
    let mut watcher = e.net_report();
    let report = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(r) = watcher.get() {
                return Some(r);
            }
            if watcher.updated().await.is_err() {
                return None;
            }
        }
    })
    .await
    .ok()
    .flatten();
    match report {
        Some(r) => log.line(format!(
            "Network: UDP over IPv4 {}, IPv6 {}, the router's port changes with the destination: {}",
            r.udp_v4,
            r.udp_v6,
            r.mapping_varies_by_dest_ipv4.map_or("not known".into(), |v| v.to_string())
        )),
        None => log.line("Network: no report within 10 seconds"),
    }
    let mut kinds: Vec<String> = e.addr().addrs.iter().map(kind).collect();
    kinds.sort();
    kinds.dedup();
    log.line(format!("This device offers: {}", kinds.join(" | ")));
}

// ------------------------------------------------------------------------------ the PC ---

/// The PC's address on the network that leads to the internet.  Only this one is used, so the
/// phone cannot come in through ZeroTier, and nobody has to turn ZeroTier off for the test.
fn internet_address() -> Option<std::net::Ipv4Addr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("1.1.1.1:53").ok()?; // (no packet is sent)
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// Serves until `hours` have passed.
pub async fn serve(code: &str, hours: f64, log: Log) -> Result<(), Error> {
    let mut builder = Endpoint::builder(presets::N0).secret_key(key_of(code)).alpns(vec![ALPN.to_vec()]);
    if let Some(ip) = internet_address() {
        builder = builder.clear_ip_transports().bind_addr((ip, 0))?;
    }
    let e = builder.bind().await?;
    log.line("Connecting to iroh's relays...");
    match tokio::time::timeout(Duration::from_secs(30), e.online()).await {
        Ok(()) => log.line("Ready."),
        Err(_) => log.line("No relay could be reached within 30 seconds. Still waiting for the phone."),
    }
    describe_network(&e, &log).await;
    let _ = tokio::time::timeout(Duration::from_secs_f64(hours * 3600.0), accept_all(&e, &log)).await;
    log.line("The time is over: the test program ends.");
    e.close().await;
    Ok(())
}

async fn accept_all(e: &Endpoint, log: &Log) {
    while let Some(incoming) = e.accept().await {
        let log = log.clone();
        tokio::spawn(async move {
            let c = match incoming.await {
                Ok(c) => c,
                Err(e) => return log.line(format!("A connection failed: {e}")),
            };
            log.line(format!("Phone connected. Ways: {}", paths_text(&c)));
            while let Ok((send, recv)) = c.accept_bi().await {
                if let Err(e) = answer(&c, send, recv, &log).await {
                    log.line(format!("A request ended early: {e}"));
                }
            }
            log.line("Phone disconnected.");
        });
    }
}

/// `D`: random bytes for as long as the phone reads; `R`: the phone's report, for the log.
async fn answer(c: &Connection, mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream, log: &Log) -> Result<(), Error> {
    let mut what = [0u8; 1];
    recv.read_exact(&mut what).await?;
    match what[0] {
        b'D' => {
            use ring::rand::SecureRandom;
            let mut block = vec![0u8; 256 * 1024];
            ring::rand::SystemRandom::new().fill(&mut block).map_err(|_| "no random bytes")?;
            let end = Instant::now() + DOWNLOAD + Duration::from_secs(5);
            while Instant::now() < end && send.write_all(&block).await.is_ok() {}
            let _ = send.finish();
            log.line(format!("Sent test data. Ways: {}", paths_text(c)));
        }
        b'R' => {
            let report = recv.read_to_end(64 * 1024).await?;
            log.line(format!("--- the phone's report ---\n{}\n--- end ---", String::from_utf8_lossy(&report)));
            send.write_all(b"ok").await?;
            send.finish()?;
        }
        _ => {}
    }
    Ok(())
}

// --------------------------------------------------------------------------- the phone ---

pub async fn test(code: &str, log: Log) -> Result<(), Error> {
    let pc: EndpointId = key_of(code).public();
    log.line("1. The best way iroh finds");
    let e = Endpoint::builder(presets::N0).bind().await?;
    let best = measure(&e, pc.into(), &log, true).await;
    if let Err(e) = &best {
        log.line(format!("FAILED: {e}"));
    }
    log.line("");
    log.line("2. Through the relay only");
    let r = Endpoint::builder(presets::N0).clear_ip_transports().bind().await?;
    if let Err(e) = measure(&r, pc.into(), &log, false).await {
        log.line(format!("FAILED: {e}"));
    }
    r.close().await;
    log.line("");
    match best {
        Ok(c) => match report(&c, &log.text()).await {
            Ok(()) => log.line("DONE. The PC has this report."),
            Err(e) => log.line(format!("DONE, but the PC did not get this report ({e}). Please send a screenshot.")),
        },
        Err(_) => log.line("DONE. Please send a screenshot of this page."),
    }
    e.close().await;
    Ok(())
}

async fn report(c: &Connection, text: &str) -> Result<(), Error> {
    let (mut send, mut recv) = c.open_bi().await?;
    send.write_all(b"R").await?;
    send.write_all(text.as_bytes()).await?;
    send.finish()?;
    tokio::time::timeout(Duration::from_secs(15), recv.read_to_end(16)).await??;
    Ok(())
}

async fn measure(e: &Endpoint, pc: EndpointAddr, log: &Log, direct: bool) -> Result<Connection, Error> {
    let start = Instant::now();
    match tokio::time::timeout(Duration::from_secs(30), e.online()).await {
        Ok(()) => log.line(format!("Relay reached after {:.1} s", start.elapsed().as_secs_f64())),
        Err(_) => log.line("No relay could be reached within 30 seconds"),
    }
    if direct {
        describe_network(e, log).await;
    }
    let start = Instant::now();
    let c = tokio::time::timeout(Duration::from_secs(40), e.connect(pc, ALPN)).await.map_err(|_| "the PC did not answer within 40 seconds")??;
    log.line(format!("Connected to the PC after {:.1} s", start.elapsed().as_secs_f64()));
    if direct {
        let start = Instant::now();
        while !is_direct(&c) && start.elapsed() < DIRECT_WAIT {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        match is_direct(&c) {
            true => log.line(format!("DIRECT way found after {:.1} s", start.elapsed().as_secs_f64())),
            false => log.line(format!("NO direct way within {} s", DIRECT_WAIT.as_secs())),
        }
    }
    log.line(format!("Ways: {}", paths_text(&c)));
    let (mbit, longest) = download(&c).await?;
    log.line(format!("Speed: {mbit:.1} Mbit/s, longest pause {:.1} s", longest.as_secs_f64()));
    log.line(format!("Ways: {}", paths_text(&c)));
    Ok(c)
}

/// (Mbit/s, the longest time without data)
async fn download(c: &Connection) -> Result<(f64, Duration), Error> {
    let (mut send, mut recv) = c.open_bi().await?;
    send.write_all(b"D").await?;
    send.finish()?;
    let (start, mut last, mut longest, mut bytes) = (Instant::now(), Instant::now(), Duration::ZERO, 0usize);
    let mut buffer = vec![0u8; 64 * 1024];
    while start.elapsed() < DOWNLOAD {
        match tokio::time::timeout(DOWNLOAD, recv.read(&mut buffer)).await {
            Ok(Ok(Some(n))) => bytes += n,
            Ok(Ok(None)) => break,
            Ok(Err(e)) => return Err(e.into()),
            Err(_) => return Err("no data came from the PC".into()),
        }
        longest = longest.max(last.elapsed());
        last = Instant::now();
    }
    let seconds = start.elapsed().as_secs_f64();
    let _ = recv.stop(0u32.into());
    Ok((bytes as f64 * 8.0 / 1e6 / seconds, longest))
}

#[cfg(target_os = "android")]
mod android;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_gives_the_same_key_on_both_sides() {
        let code = new_code();
        assert_eq!(code.len(), 8);
        let typed = format!("{} {}", code[..4].to_lowercase(), &code[4..]);
        assert_eq!(key_of(&code).public(), key_of(&typed).public());
        assert_ne!(key_of(&code).public(), key_of("22222222").public());
    }

    /// Both sides on this computer, without a relay: the download and the report work.
    #[tokio::test(flavor = "multi_thread")]
    async fn both_sides_on_one_computer() {
        let pc = Endpoint::builder(presets::Minimal).secret_key(key_of("K7QF92MD")).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let log = Log::new(true);
        let addr = EndpointAddr { id: pc.id(), addrs: pc.bound_sockets().iter().map(|s| TransportAddr::Ip((std::net::Ipv4Addr::LOCALHOST, s.port()).into())).collect() };
        let served = log.clone();
        tokio::spawn(async move { accept_all(&pc, &served).await });
        let phone = Endpoint::builder(presets::Minimal).bind().await.unwrap();
        let c = phone.connect(addr, ALPN).await.unwrap();
        assert!(is_direct(&c));
        let (mbit, _) = download(&c).await.unwrap();
        assert!(mbit > 1.0, "{mbit}");
        report(&c, "hello from the phone").await.unwrap();
        assert!(log.text().contains("hello from the phone"), "{}", log.text());
    }
}
