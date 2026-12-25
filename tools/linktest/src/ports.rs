//! What the PC's network does with UDP, whether its router opens a port when asked, and the port
//! Proton VPN forwards.  No address goes into the log.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::Log;

/// The port the server saw a packet of `socket` come from (STUN, RFC 8489), and the delay.
fn seen_port(socket: &UdpSocket, to: SocketAddr) -> Option<(u16, u128, Ipv4Addr)> {
    let id = [7u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, (to.port() % 251) as u8];
    let mut ask = vec![0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42];
    ask.extend(id);
    let start = Instant::now();
    socket.send_to(&ask, to).ok()?;
    let mut buf = [0u8; 1024];
    loop {
        let (n, from) = socket.recv_from(&mut buf).ok()?;
        if from == to && n >= 20 && buf[8..20] == id {
            let delay = start.elapsed().as_millis();
            let mut at = 20;
            while at + 4 <= n {
                let (kind, len) = (u16::from_be_bytes([buf[at], buf[at + 1]]), u16::from_be_bytes([buf[at + 2], buf[at + 3]]) as usize);
                if kind == 0x0020 && at + 12 <= n && buf[at + 5] == 1 {
                    let port = u16::from_be_bytes([buf[at + 6], buf[at + 7]]) ^ 0x2112;
                    let ip: Vec<u8> = (0..4).map(|i| buf[at + 8 + i] ^ [0x21, 0x12, 0xa4, 0x42][i]).collect();
                    return Some((port, delay, Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3])));
                }
                at += 4 + len.div_ceil(4) * 4;
            }
            return None;
        }
    }
}

pub fn udp_report(log: &Log) {
    let servers = ["stun.cloudflare.com:3478", "stun.cloudflare.com:53", "stun.l.google.com:19302", "stun1.l.google.com:19302", "stun2.l.google.com:19302", "stun3.l.google.com:19302", "stun4.l.google.com:19302"];
    for round in 1..=3 {
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { continue };
        let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
        let own = socket.local_addr().map(|a| a.port()).unwrap_or(0);
        let (mut told, mut before, mut address) = (vec![], None::<u16>, None::<Ipv4Addr>);
        for name in servers {
            let to = name.to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4()));
            let short = name.trim_start_matches("stun").trim_start_matches('.');
            match to.and_then(|to| seen_port(&socket, to)) {
                Some((port, ms, ip)) => {
                    let step = match before {
                        None if port == own => "the same port as inside".to_string(),
                        None => "another port than inside".to_string(),
                        Some(b) => format!("port {:+} from the one before", port as i32 - b as i32),
                    };
                    let other = address.is_some_and(|a| a != ip);
                    told.push(format!("{short}: {ms} ms, {step}{}", if other { ", another public address" } else { "" }));
                    before = Some(port);
                    address.get_or_insert(ip);
                }
                None => told.push(format!("{short}: no answer")),
            }
        }
        log.line(format!("UDP round {round}: {}", told.join(" | ")));
    }
}

/// Whether the router opens a port when a program asks (nothing is opened here).
pub async fn router_report(log: &Log) {
    let client = portmapper::Client::default();
    match tokio::time::timeout(Duration::from_secs(10), client.probe()).await {
        Ok(Ok(Ok(p))) => log.line(format!("The router opens ports when asked: UPnP {}, NAT-PMP {}, PCP {}", p.upnp, p.nat_pmp, p.pcp)),
        other => log.line(format!("The router opens ports when asked: not known ({})", if other.is_err() { "no answer" } else { "the question failed" })),
    }
}

/// Proton VPN's server, seen from inside its connection (its guide: "How to manually set up port
/// forwarding").
const PROTON: Ipv4Addr = Ipv4Addr::new(10, 2, 0, 1);

/// The PC's end of a Proton connection, when there is one.
pub fn proton_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((PROTON, 5351)).ok()?; // (no packet is sent)
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.octets()[..2] == [10, 2] => Some(ip),
        _ => None,
    }
}

/// The port Proton forwards to this PC, asked for as its guide does (`natpmpc -a 1 0 udp 60`), and
/// the public address it belongs to.
pub fn proton_port() -> Result<(Ipv4Addr, u16), String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect((PROTON, 5351)).map_err(|e| e.to_string())?;
    let ask = |request: &[u8], answer: u8, length: usize| -> Result<Vec<u8>, String> {
        let mut buf = [0u8; 64];
        for wait in [250, 500, 1000, 2000] {
            socket.set_read_timeout(Some(Duration::from_millis(wait))).map_err(|e| e.to_string())?;
            socket.send(request).map_err(|e| e.to_string())?;
            while let Ok(n) = socket.recv(&mut buf) {
                if n >= 4 && buf[1] == answer {
                    return match u16::from_be_bytes([buf[2], buf[3]]) {
                        0 if n >= length => Ok(buf[..n].to_vec()),
                        code => Err(format!("refused with code {code}")),
                    };
                }
            }
        }
        Err("no answer".into())
    };
    let mut port = 0;
    for (what, answer) in [(1u8, 129u8), (2, 130)] {
        // version, UDP or TCP, two empty bytes, the port inside (0), the port outside (1), 60 seconds
        let reply = ask(&[0, what, 0, 0, 0, 0, 0, 1, 0, 0, 0, 60], answer, 16)?;
        if what == 1 {
            port = u16::from_be_bytes([reply[10], reply[11]]);
        }
    }
    let told = ask(&[0, 0], 128, 12).ok().map(|r| Ipv4Addr::new(r[8], r[9], r[10], r[11])).filter(|ip| !ip.is_unspecified() && !ip.is_private());
    let seen = || {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let to = "stun.cloudflare.com:3478".to_socket_addrs().ok()?.find(|a| a.is_ipv4())?;
        seen_port(&socket, to).map(|(_, _, ip)| ip)
    };
    let ip = told.or_else(seen).ok_or("the public address is not known")?;
    Ok((ip, port))
}
