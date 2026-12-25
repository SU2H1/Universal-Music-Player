//! A port under which this computer can be reached from any network, for `link`: without one, two
//! devices whose routers use another address or port for every destination only find each other
//! through a relay, which is too slow for lossless songs (issue #140, measured).
//!
//! * [`RouterPort`]: the router opens one when it is asked (UPnP, NAT-PMP or PCP).
//! * [`Forwarded`]: Proton VPN forwards one to a computer that is connected to it with port
//!   forwarding on.  Its server is asked as Proton's guide does (`natpmpc -a 1 0 udp 60 -g
//!   10.2.0.1`: NAT-PMP, RFC 6886), and the port arrives here under the same number.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use iroh::Endpoint;
use tokio::sync::watch;
use tokio::time::timeout;

/// Proton VPN's server, as a computer connected to it sees it.
pub(crate) const PROTON: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 2, 0, 1), 5351));
/// The port is asked for again this often (it is given for 60 seconds at a time).
pub(crate) const AGAIN: Duration = Duration::from_secs(20);

// -------------------------------------------------------------------------- the router ---

/// A port of the router that leads to this computer, for as long as devices may come in (many
/// routers do not give one, and then nothing changes).
pub(crate) struct RouterPort {
    router: portmapper::Client,
    task: tokio::task::JoinHandle<()>,
}

impl RouterPort {
    pub(crate) fn ask(e: &Endpoint) -> Option<RouterPort> {
        let port = e.bound_sockets().iter().find(|s| s.is_ipv4()).and_then(|s| std::num::NonZeroU16::new(s.port()))?;
        let router = portmapper::Client::default();
        router.update_local_port(port);
        let (e, its) = (e.clone(), router.clone());
        let task = tokio::spawn(async move {
            let mut given = its.watch_external_address();
            let mut told: Option<SocketAddr> = None;
            loop {
                its.procure_mapping();
                // (asked again now and then: the computer may be on another network)
                let _ = timeout(Duration::from_secs(300), given.changed()).await;
                let now = given.borrow_and_update().map(SocketAddr::V4);
                if now == told {
                    continue;
                }
                if let Some(old) = told {
                    e.remove_external_addr(&old).await;
                }
                if let Some(new) = now {
                    crate::applog::info("Link", "The router opened a port for the paired devices.");
                    e.add_external_addr(new).await;
                }
                told = now;
            }
        });
        Some(RouterPort { router, task })
    }

    /// Whether the router gave a port.
    pub(crate) fn given(&self) -> watch::Receiver<Option<SocketAddrV4>> {
        self.router.watch_external_address()
    }

    /// Gives the port back.
    pub(crate) async fn give_back(self) {
        self.task.abort();
        let mut given = self.router.watch_external_address();
        let had_one = given.borrow().is_some();
        self.router.deactivate();
        if had_one {
            let _ = timeout(Duration::from_secs(1), given.wait_for(|a| a.is_none())).await;
            // (the router is told right after that; dropping the client would cut it off)
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
    }
}

// -------------------------------------------------------------------------- Proton VPN ---

/// The address and port under which Proton VPN's server passes everything on to this computer.
pub(crate) type Forwarded = SocketAddrV4;

/// Follows whether a port is forwarded to this computer: None while there is none.  The sender
/// ends with its receivers.
pub(crate) async fn follow(server: SocketAddr, again: Duration, tell: watch::Sender<Option<Forwarded>>) {
    let mut before = None;
    let mut said: Option<String> = None;
    let mut first = true;
    loop {
        let asked = tokio::task::spawn_blocking(move || is_there(server).then(|| forwarded(server))).await.unwrap_or(None);
        let (now, words) = match asked {
            None => (None, None),
            Some(Ok(f)) => (Some(f), Some("Proton VPN forwards a port to this computer, so paired devices reach it directly.".to_string())),
            Some(Err(why)) => (None, Some(format!("Proton VPN is connected, but forwards no port ({why}). With its port forwarding on, paired devices reach this computer directly."))),
        };
        if words.is_some() && words != said {
            crate::applog::info("Link", words.as_deref().unwrap_or_default());
        }
        said = words;
        // (one lost answer is not a change)
        if first || now == before {
            tell.send_if_modified(|t| std::mem::replace(t, now) != now);
        }
        (first, before) = (false, now);
        if timeout(again, tell.closed()).await.is_ok() {
            return;
        }
    }
}

/// Whether this computer is connected to a server at this address: it then has an address of
/// the same network.
fn is_there(server: SocketAddr) -> bool {
    let own = || {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect(server).ok()?; // (no packet is sent)
        socket.local_addr().ok()
    };
    match (own().map(|a| a.ip()), server.ip()) {
        (Some(IpAddr::V4(own)), IpAddr::V4(server)) => own.octets()[..2] == server.octets()[..2],
        _ => false,
    }
}

/// Asks for the forwarded port, UDP and TCP as the guide does, and the address it belongs to.
fn forwarded(server: SocketAddr) -> Result<Forwarded, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(server).map(|_| s)).map_err(|e| e.to_string())?;
    // version, what is wanted, two empty bytes, the port here (0), the port there (1), 60 seconds
    let port = |what: u8| ask(&socket, &[0, what, 0, 0, 0, 0, 0, 1, 0, 0, 0, 60], 16).map(|r| u16::from_be_bytes([r[10], r[11]]));
    let udp = port(1)?;
    port(2)?;
    let public = ask(&socket, &[0, 0], 12).ok().map(|r| Ipv4Addr::new(r[8], r[9], r[10], r[11])).filter(|ip| !ip.is_unspecified() && !ip.is_private());
    match public.or_else(seen_from_outside) {
        Some(ip) if udp != 0 => Ok(SocketAddrV4::new(ip, udp)),
        _ => Err("the public address is not known".into()),
    }
}

/// One NAT-PMP question and its answer of at least `length` bytes.
fn ask(socket: &UdpSocket, question: &[u8], length: usize) -> Result<Vec<u8>, String> {
    let mut buf = [0u8; 64];
    for wait in [250, 500, 1000, 2000] {
        socket.set_read_timeout(Some(Duration::from_millis(wait))).and_then(|_| socket.send(question)).map_err(|e| e.to_string())?;
        while let Ok(n) = socket.recv(&mut buf) {
            if n >= 4 && buf[1] == question[1] + 128 {
                return match u16::from_be_bytes([buf[2], buf[3]]) {
                    0 if n >= length => Ok(buf[..n].to_vec()),
                    code => Err(format!("refused with code {code}")),
                };
            }
        }
    }
    Err("no answer".into())
}

/// The address the internet sees this computer at (STUN, RFC 8489), for a server that does not
/// tell it.
fn seen_from_outside() -> Option<Ipv4Addr> {
    use std::net::ToSocketAddrs;
    let to = "stun.cloudflare.com:3478".to_socket_addrs().ok()?.find(|a| a.is_ipv4())?;
    let socket = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(to).map(|_| s)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut question = vec![0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42];
    question.extend(crate::remote::random::<12>());
    let mut buf = [0u8; 1024];
    for _ in 0..3 {
        socket.send(&question).ok()?;
        while let Ok(n) = socket.recv(&mut buf) {
            if let Some(ip) = stun_address(&buf[..n], &question[8..]) {
                return Some(ip);
            }
        }
    }
    None
}

/// The IPv4 address in a STUN answer to the question with this id.
fn stun_address(answer: &[u8], id: &[u8]) -> Option<Ipv4Addr> {
    if answer.get(8..20)? != id {
        return None;
    }
    let mut at = 20;
    while let Some(&[a, b, c, d]) = answer.get(at..at + 4) {
        let (kind, length) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]) as usize);
        let value = answer.get(at + 4..at + 4 + length)?;
        if let (0x0020, [_, 1, _, _, a, b, c, d]) = (kind, value) {
            return Some(Ipv4Addr::new(a ^ 0x21, b ^ 0x12, c ^ 0xa4, d ^ 0x42));
        }
        at += 4 + length.div_ceil(4) * 4;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forwarded_port_is_asked_for_as_protons_guide_says() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let answers = std::thread::spawn(move || {
            let mut asked = vec![];
            let mut buf = [0u8; 64];
            for lost in [true, false, false, false, false] {
                let (n, from) = server.recv_from(&mut buf).unwrap();
                asked.push(buf[..n].to_vec());
                let mut reply = vec![0, buf[1] + 128, 0, 0, 0, 0, 0, 9];
                match buf[1] {
                    0 => reply.extend([203, 0, 113, 7]),
                    _ => reply.extend([0, 0, 0xe3, 0x60, 0, 0, 0, 60]),
                }
                if asked.len() == 5 {
                    reply[3] = 2; // refused: port forwarding is off
                }
                if !lost {
                    server.send_to(&reply, from).unwrap();
                }
            }
            asked
        });
        assert!(is_there(addr) && !is_there("198.51.100.1:5351".parse().unwrap()));
        assert_eq!(forwarded(addr).unwrap(), "203.0.113.7:58208".parse().unwrap());
        assert_eq!(forwarded(addr).unwrap_err(), "refused with code 2");
        let (udp, tcp) = (vec![0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 60], vec![0, 2, 0, 0, 0, 0, 0, 1, 0, 0, 0, 60]);
        assert_eq!(answers.join().unwrap(), [udp.clone(), udp.clone(), tcp, vec![0, 0], udp], "a lost question is asked again");
    }

    #[test]
    fn the_address_in_a_stun_answer() {
        let id = [7u8; 12];
        let mut a = vec![1, 1, 0, 20, 0x21, 0x12, 0xa4, 0x42];
        a.extend(id);
        a.extend([0x80, 0x22, 0, 3, b'a', b'b', b'c', 0]); // another attribute, filled up to four bytes
        a.extend([0, 0x20, 0, 8, 0, 1, 0, 0, 203 ^ 0x21, 0x12, 113 ^ 0xa4, 7 ^ 0x42]);
        assert_eq!(stun_address(&a, &id), Some(Ipv4Addr::new(203, 0, 113, 7)));
        assert_eq!(stun_address(&a, &[8u8; 12]), None);
        for cut in 0..a.len() {
            assert_eq!(stun_address(&a[..cut], &id), None, "{cut}");
        }
    }
}
