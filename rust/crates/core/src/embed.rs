//! Lyrics inside the audio file (2.0), the counterpart of `realhires/embed.py`,
//! writing byte-identical files: FLAC Vorbis comments `LYRICS` (synced) and
//! `UNSYNCEDLYRICS` (plain), MP3 ID3v2 frames `SYLT` and `USLT` (language
//! "XXX", empty description), as LRCGET embeds them.  Only the tag is
//! rewritten; the audio frames are copied byte for byte, through a temporary
//! file that replaces the original.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::paths::{extension, file_name};

pub const SUPPORTED: [&str; 2] = [".flac", ".mp3"];
pub const VENDOR: &str = "Real-Hi-Res";
const FLAC_SYNCED: &str = "LYRICS";
const FLAC_PLAIN: &str = "UNSYNCEDLYRICS";
const LANG: &[u8] = b"XXX";
pub const NEW_PADDING: usize = 4096;
/// More room than this (a removed cover picture) is not kept as FLAC padding.
pub const MAX_KEPT_PADDING: usize = 1 << 20;

#[derive(Debug)]
pub enum EmbedError {
    Format(String),
    Io(std::io::Error),
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EmbedError::Format(m) => f.write_str(m),
            EmbedError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<std::io::Error> for EmbedError {
    fn from(e: std::io::Error) -> Self {
        EmbedError::Io(e)
    }
}

fn err<T>(m: &str) -> Result<T, EmbedError> {
    Err(EmbedError::Format(m.to_string()))
}

pub fn supported(path: &str) -> bool {
    SUPPORTED.contains(&extension(&file_name(path)).to_lowercase().as_str())
}

/// (milliseconds, text) of every timed line, sorted by time (Python `lrc_entries`).
pub fn lrc_entries(synced: &str) -> Vec<(u32, String)> {
    let norm = synced.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = vec![];
    for line in norm.split('\n') {
        let mut stamps = vec![];
        let mut rest = line;
        while let Some((ms, after)) = stamp(rest.trim_start_matches(crate::pyunicode::is_space)) {
            stamps.push(ms);
            rest = after;
        }
        if !stamps.is_empty() {
            let text = crate::pyunicode::strip(rest).to_string();
            for ms in stamps {
                out.push((ms, text.clone()));
            }
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// Whether lyrics text is really LRC: at least half of its non-empty lines start with a
/// timestamp (Python `looks_synced`).  Some programs keep LRC in a .txt file or in the
/// plain-lyrics tag (USLT, UNSYNCEDLYRICS), and the player should still follow it.
pub fn looks_synced(text: &str) -> bool {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = norm.split('\n').filter(|l| !crate::pyunicode::strip(l).is_empty()).collect();
    let timed = lines.iter().filter(|l| stamp(l.trim_start_matches(crate::pyunicode::is_space)).is_some()).count();
    timed > 0 && timed * 2 >= lines.len()
}

/// `\[(\d+):(\d{1,2})(?:[.:](\d{1,3}))?\]` at the start of `s`.
fn stamp(s: &str) -> Option<(u32, &str)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let digits = |from: usize, max: usize| {
        let mut i = from;
        while i < b.len() && i - from < max && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let m_end = digits(1, usize::MAX);
    if m_end == 1 || b.get(m_end) != Some(&b':') {
        return None;
    }
    let s_end = digits(m_end + 1, 2);
    if s_end == m_end + 1 {
        return None;
    }
    let mut end = s_end;
    let mut frac = "0";
    if matches!(b.get(s_end), Some(b'.') | Some(b':')) {
        let f_end = digits(s_end + 1, 3);
        if f_end > s_end + 1 && b.get(f_end) == Some(&b']') {
            frac = &s[s_end + 1..f_end];
            end = f_end;
        }
    }
    if b.get(end) != Some(&b']') {
        return None;
    }
    let minutes: u64 = s[1..m_end].parse().ok()?;
    let secs: u64 = s[m_end + 1..s_end].parse().ok()?;
    let mut f = frac.to_string();
    while f.len() < 3 {
        f.push('0');
    }
    let ms = minutes * 60000 + secs * 1000 + f[..3].parse::<u64>().ok()?;
    Some((ms as u32, &s[end + 1..]))
}

// ------------------------------------------------------------------ FLAC ---

fn syncsafe(b: &[u8]) -> usize {
    ((b[0] as usize) << 21) | ((b[1] as usize) << 14) | ((b[2] as usize) << 7) | b[3] as usize
}

fn to_syncsafe(n: usize) -> [u8; 4] {
    [((n >> 21) & 0x7F) as u8, ((n >> 14) & 0x7F) as u8, ((n >> 7) & 0x7F) as u8, (n & 0x7F) as u8]
}

pub(crate) fn id3_len(data: &[u8]) -> usize {
    if data.len() >= 10 && &data[..3] == b"ID3" {
        10 + syncsafe(&data[6..10]) + if data[5] & 0x10 != 0 { 10 } else { 0 }
    } else {
        0
    }
}

pub(crate) fn flac_blocks(data: &[u8], start: usize) -> Result<(Vec<(u8, Vec<u8>)>, usize), EmbedError> {
    let mut pos = start + 4;
    let mut blocks = vec![];
    loop {
        if pos + 4 > data.len() {
            return err("The FLAC file ends inside its metadata.");
        }
        let head = data[pos];
        let size = ((data[pos + 1] as usize) << 16) | ((data[pos + 2] as usize) << 8) | data[pos + 3] as usize;
        if pos + 4 + size > data.len() {
            return err("The FLAC file ends inside its metadata.");
        }
        blocks.push((head & 0x7F, data[pos + 4..pos + 4 + size].to_vec()));
        pos += 4 + size;
        if head & 0x80 != 0 {
            return Ok((blocks, pos));
        }
    }
}

fn le32(b: &[u8], at: usize) -> Result<usize, EmbedError> {
    b.get(at..at + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
        .ok_or_else(|| EmbedError::Format("The FLAC file's Vorbis comment is damaged.".into()))
}

fn parse_vorbis(body: &[u8]) -> Result<(Vec<u8>, Vec<Vec<u8>>), EmbedError> {
    let damaged = || EmbedError::Format("The FLAC file's Vorbis comment is damaged.".into());
    let vlen = le32(body, 0)?;
    let vendor = body.get(4..4 + vlen).ok_or_else(damaged)?.to_vec();
    let count = le32(body, 4 + vlen)?;
    let mut pos = 8 + vlen;
    let mut comments = vec![];
    for _ in 0..count {
        let n = le32(body, pos)?;
        comments.push(body.get(pos + 4..pos + 4 + n).ok_or_else(damaged)?.to_vec());
        pos += 4 + n;
    }
    Ok((vendor, comments))
}

pub(crate) fn vorbis_body(vendor: &[u8], comments: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (vendor.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(vendor);
    out.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        out.extend_from_slice(&(c.len() as u32).to_le_bytes());
        out.extend_from_slice(c);
    }
    out
}

pub(crate) fn comment_key(c: &[u8]) -> String {
    let key = c.split(|b| *b == b'=').next().unwrap_or(&[]);
    String::from_utf8_lossy(key).to_uppercase()
}

/// The FLAC file with its Vorbis comments replaced by `edit(comments)`; every
/// other metadata block and the audio stay as they are (Python `flac_rewrite`).
pub fn flac_rewrite(
    data: &[u8],
    edit: impl FnOnce(Vec<Vec<u8>>) -> Vec<Vec<u8>>,
    too_long: &str,
) -> Result<Vec<u8>, EmbedError> {
    let edit_blocks = |mut blocks: Vec<(u8, Vec<u8>)>| -> Result<Vec<(u8, Vec<u8>)>, EmbedError> {
        let mut vendor = VENDOR.as_bytes().to_vec();
        let mut comments = vec![];
        let vi = blocks.iter().position(|(k, _)| *k == 4);
        if let Some(i) = vi {
            (vendor, comments) = parse_vorbis(&blocks[i].1)?;
        }
        let body = vorbis_body(&vendor, &edit(comments));
        match vi {
            Some(i) => blocks[i] = (4, body),
            None => blocks.insert(1.min(blocks.len()), (4, body)),
        }
        Ok(blocks)
    };
    flac_rewrite_blocks(data, edit_blocks, too_long)
}

/// The FLAC file with its metadata blocks replaced by `edit(blocks)` (type,
/// body); the padding is laid out again and the audio stays as it is (Python
/// `flac_rewrite_blocks`).
pub fn flac_rewrite_blocks(
    data: &[u8],
    edit: impl FnOnce(Vec<(u8, Vec<u8>)>) -> Result<Vec<(u8, Vec<u8>)>, EmbedError>,
    too_long: &str,
) -> Result<Vec<u8>, EmbedError> {
    let start = id3_len(data);
    if data.get(start..start + 4) != Some(b"fLaC") {
        return err("This is not a FLAC file.");
    }
    let (blocks, audio) = flac_blocks(data, start)?;
    let old_meta = audio - start - 4;
    let mut blocks = edit(blocks)?;
    if blocks.iter().any(|(_, b)| b.len() >= 1 << 24) {
        return err(too_long);
    }
    blocks.retain(|(k, _)| *k != 1);
    let used: usize = blocks.iter().map(|(_, b)| 4 + b.len()).sum();
    let pad = if old_meta >= used + 4 && old_meta - used - 4 <= MAX_KEPT_PADDING {
        old_meta - used - 4
    } else {
        NEW_PADDING
    };
    blocks.push((1, vec![0u8; pad]));
    let mut out = data[..start].to_vec();
    out.extend_from_slice(b"fLaC");
    let n = blocks.len();
    for (i, (kind, b)) in blocks.iter().enumerate() {
        out.push(kind | if i == n - 1 { 0x80 } else { 0 });
        out.extend_from_slice(&(b.len() as u32).to_be_bytes()[1..]);
        out.extend_from_slice(b);
    }
    out.extend_from_slice(&data[audio..]);
    Ok(out)
}

pub fn flac_with_lyrics(data: &[u8], synced: &str, plain: &str) -> Result<Vec<u8>, EmbedError> {
    let edit = |mut comments: Vec<Vec<u8>>| {
        comments.retain(|c| {
            let k = comment_key(c);
            k != FLAC_SYNCED && k != FLAC_PLAIN
        });
        if !synced.is_empty() {
            comments.push(format!("{FLAC_SYNCED}={synced}").into_bytes());
        }
        if !plain.is_empty() {
            comments.push(format!("{FLAC_PLAIN}={plain}").into_bytes());
        }
        comments
    };
    flac_rewrite(data, edit, "The lyrics are too long for a FLAC tag.")
}

pub fn flac_lyrics(data: &[u8]) -> Result<(String, String), EmbedError> {
    let start = id3_len(data);
    if data.get(start..start + 4) != Some(b"fLaC") {
        return Ok((String::new(), String::new()));
    }
    let (blocks, _) = flac_blocks(data, start)?;
    let (mut synced, mut plain) = (String::new(), String::new());
    for (kind, body) in &blocks {
        if *kind != 4 {
            continue;
        }
        for c in parse_vorbis(body)?.1 {
            let key = comment_key(&c);
            let value = match c.iter().position(|b| *b == b'=') {
                Some(i) => String::from_utf8_lossy(&c[i + 1..]).into_owned(),
                None => String::new(),
            };
            if key == FLAC_SYNCED && synced.is_empty() {
                synced = value;
            } else if key == FLAC_PLAIN && plain.is_empty() {
                plain = value;
            }
        }
    }
    Ok((synced, plain))
}

// ------------------------------------------------------------------- ID3 ---

pub type Frame = ([u8; 4], [u8; 2], Vec<u8>);

fn be32(b: &[u8]) -> usize {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize
}

/// (version, frames, length of the whole tag) of the ID3v2 tag `data` starts with.
pub(crate) fn id3_frames(data: &[u8]) -> Result<(u8, Vec<Frame>, usize), EmbedError> {
    let t = id3_parse(data)?;
    Ok((t.major, t.frames, t.total))
}

/// An ID3v2 tag taken apart.
struct Id3 {
    major: u8,
    frames: Vec<Frame>,
    /// 2.38.1: what follows the last frame that could be read, without its padding.  It is
    /// written back after the frames, so nothing of an odd tag is lost.
    tail: Vec<u8>,
    total: usize,
}

/// The id of a frame.  2.38.1: iTunes writes ID3v2.2's three-letter ids into ID3v2.3 tags
/// ("TCP" and a space or a zero byte), and some programs write small letters.
fn is_frame_id(id: &[u8]) -> bool {
    id[..3].iter().all(u8::is_ascii_alphanumeric) && (id[3].is_ascii_alphanumeric() || id[3] == b' ' || id[3] == 0)
}

/// The frames from `pos` on whose sizes are read by `size`, and where they end.
fn id3_walk(data: &[u8], mut pos: usize, end: usize, size: fn(&[u8]) -> Option<usize>) -> (Vec<Frame>, usize) {
    let mut frames = vec![];
    while pos + 10 <= end && is_frame_id(&data[pos..pos + 4]) {
        let Some(n) = size(&data[pos + 4..pos + 8]).filter(|n| pos + 10 + n <= end) else { break };
        let fid = &data[pos..pos + 4];
        frames.push((
            [fid[0], fid[1], fid[2], fid[3]],
            [data[pos + 8], data[pos + 9]],
            data[pos + 10..pos + 10 + n].to_vec(),
        ));
        pos += 10 + n;
    }
    (frames, pos)
}

fn id3_parse(data: &[u8]) -> Result<Id3, EmbedError> {
    if data.len() < 10 || &data[..3] != b"ID3" {
        return Ok(Id3 { major: 4, frames: vec![], tail: vec![], total: 0 });
    }
    let (major, flags) = (data[3], data[5]);
    if major != 3 && major != 4 {
        return Err(EmbedError::Format(format!("The MP3 file has an ID3v2.{major} tag, which cannot be updated.")));
    }
    if flags & 0x80 != 0 {
        return err("The MP3 file's ID3 tag uses unsynchronisation, which cannot be updated.");
    }
    let size = syncsafe(&data[6..10]);
    let total = 10 + size + if major == 4 && flags & 0x10 != 0 { 10 } else { 0 };
    let end = (10 + size).min(data.len());
    let mut pos = 10;
    if flags & 0x40 != 0 && data.len() >= 14 {
        pos += if major == 4 { syncsafe(&data[10..14]) } else { be32(&data[10..14]) + 4 };
    }
    pos = pos.min(end);
    let plain = |b: &[u8]| Some(be32(b));
    let (frames, stop) = if major == 3 {
        id3_walk(data, pos, end, plain)
    } else {
        // 2.38.1: ID3v2.4 keeps the sizes with seven bits a byte; old versions of iTunes (and
        // others) wrote plain numbers, which differ for a frame over 127 bytes.  Taken the wrong
        // way the frames end early, and the rest of the tag was lost at the next edit.
        let proper = id3_walk(data, pos, end, |b| b.iter().all(|x| x & 0x80 == 0).then(|| syncsafe(b)));
        let whole = |at: usize| data[at..end].iter().all(|b| *b == 0);
        if whole(proper.1) {
            proper
        } else {
            let other = id3_walk(data, pos, end, plain);
            if whole(other.1) || other.0.len() > proper.0.len() {
                other
            } else {
                proper
            }
        }
    };
    let rest = &data[stop..end];
    let tail = rest[..rest.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)].to_vec();
    Ok(Id3 { major, frames, tail, total })
}

/// (encoding byte, encoded text, terminator)
pub(crate) fn enc(text: &str, major: u8) -> (u8, Vec<u8>, &'static [u8]) {
    if major == 4 {
        return (3, text.as_bytes().to_vec(), b"\x00");
    }
    let mut b = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        b.extend_from_slice(&u.to_le_bytes());
    }
    (1, b, b"\x00\x00")
}

fn uslt(plain: &str, major: u8) -> Vec<u8> {
    let (e, text, term) = enc(plain, major);
    let (_, desc, _) = enc("", major);
    let mut out = vec![e];
    out.extend_from_slice(LANG);
    out.extend_from_slice(&desc);
    out.extend_from_slice(term);
    out.extend_from_slice(&text);
    out
}

fn sylt(entries: &[(u32, String)], major: u8) -> Vec<u8> {
    let (e, _, term) = enc("", major);
    let (_, desc, _) = enc("", major);
    let mut out = vec![e];
    out.extend_from_slice(LANG);
    out.extend_from_slice(&[2, 1]);
    out.extend_from_slice(&desc);
    out.extend_from_slice(term);
    for (ms, line) in entries {
        out.extend_from_slice(&enc(line, major).1);
        out.extend_from_slice(term);
        out.extend_from_slice(&ms.to_be_bytes());
    }
    out
}

/// The MP3 file with its ID3v2 frames replaced by `edit(major, frames)`; the
/// audio after the tag stays as it is (Python `mp3_rewrite`).
pub fn mp3_rewrite(
    data: &[u8],
    edit: impl FnOnce(u8, Vec<Frame>) -> Vec<Frame>,
    too_long: &str,
) -> Result<Vec<u8>, EmbedError> {
    let Id3 { major, frames, tail, total } = id3_parse(data)?;
    let mut body = vec![];
    for (id, flags, fb) in &edit(major, frames) {
        body.extend_from_slice(id);
        if major == 4 {
            body.extend_from_slice(&to_syncsafe(fb.len()));
        } else {
            body.extend_from_slice(&(fb.len() as u32).to_be_bytes());
        }
        body.extend_from_slice(flags);
        body.extend_from_slice(fb);
    }
    body.extend_from_slice(&tail);
    let old_body = if total > 0 { total - 10 } else { 0 };
    let pad = if total == 0 || old_body < body.len() { NEW_PADDING } else { old_body - body.len() };
    body.resize(body.len() + pad, 0);
    if body.len() >= 1 << 28 {
        return err(too_long);
    }
    let mut out = b"ID3".to_vec();
    out.extend_from_slice(&[major, 0, 0]);
    out.extend_from_slice(&to_syncsafe(body.len()));
    out.extend_from_slice(&body);
    out.extend_from_slice(&data[total.min(data.len())..]);
    Ok(out)
}

pub fn mp3_with_lyrics(data: &[u8], synced: &str, plain: &str) -> Result<Vec<u8>, EmbedError> {
    let edit = |major: u8, mut frames: Vec<Frame>| {
        frames.retain(|(id, _, _)| id != b"USLT" && id != b"SYLT");
        let entries = if synced.is_empty() { vec![] } else { lrc_entries(synced) };
        if !entries.is_empty() {
            frames.push((*b"SYLT", [0, 0], sylt(&entries, major)));
        }
        if !plain.is_empty() {
            frames.push((*b"USLT", [0, 0], uslt(plain, major)));
        }
        frames
    };
    mp3_rewrite(data, edit, "The lyrics are too long for an ID3 tag.")
}

pub(crate) fn split_text(b: &[u8], encoding: u8) -> (String, &[u8]) {
    if encoding == 1 || encoding == 2 {
        let mut i = 0;
        while i + 1 < b.len() && !(b[i] == 0 && b[i + 1] == 0) {
            i += 2;
        }
        let raw = &b[..i.min(b.len())];
        let rest = b.get(i + 2..).unwrap_or(&[]);
        return (decode_utf16(raw, encoding == 2), rest);
    }
    let i = b.iter().position(|x| *x == 0).unwrap_or(b.len());
    let text = if encoding == 3 {
        String::from_utf8_lossy(&b[..i]).into_owned()
    } else {
        b[..i].iter().map(|c| *c as char).collect()
    };
    (text, b.get(i + 1..).unwrap_or(&[]))
}

pub(crate) fn decode_utf16(raw: &[u8], big_endian: bool) -> String {
    let (mut be, mut data) = (big_endian, raw);
    if !big_endian && raw.len() >= 2 {
        if raw[..2] == [0xFF, 0xFE] {
            data = &raw[2..];
        } else if raw[..2] == [0xFE, 0xFF] {
            be = true;
            data = &raw[2..];
        }
    }
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16_lossy(&units)
}

fn sylt_to_lrc(body: &[u8]) -> String {
    let (encoding, fmt) = (body[0], body[4]);
    let (_, mut rest) = split_text(&body[6..], encoding);
    let mut lines = vec![];
    while !rest.is_empty() {
        let (text, after) = split_text(rest, encoding);
        if after.len() < 4 {
            break;
        }
        let t = be32(after);
        rest = &after[4..];
        if fmt == 2 {
            let line = format!("[{:02}:{:02}.{:02}] {text}", t / 60000, t / 1000 % 60, t % 1000 / 10);
            lines.push(line.trim_end_matches(crate::pyunicode::is_space).to_string());
        }
    }
    lines.join("\n")
}

pub fn mp3_lyrics(data: &[u8]) -> (String, String) {
    let Ok((_, frames, _)) = id3_frames(data) else {
        return (String::new(), String::new());
    };
    let (mut synced, mut plain) = (String::new(), String::new());
    for (id, _, body) in &frames {
        if id == b"USLT" && plain.is_empty() && body.len() > 4 {
            let (_, rest) = split_text(&body[4..], body[0]);
            plain = if body[0] == 1 || body[0] == 2 {
                decode_utf16(rest, body[0] == 2)
            } else if body[0] == 3 {
                String::from_utf8_lossy(rest).into_owned()
            } else {
                rest.iter().map(|c| *c as char).collect()
            };
            plain = plain.trim_end_matches('\u{0}').to_string();
        } else if id == b"SYLT" && synced.is_empty() && body.len() > 6 {
            synced = sylt_to_lrc(body);
        }
    }
    (synced, plain)
}

// -------------------------------------------------------------- the files ---

/// Only the tag area of the file (Python `_tag_bytes`).
pub(crate) fn tag_bytes(path: &str, ext: &str) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let mut head = [0u8; 10];
    let n = f.read(&mut head)?;
    let mut lead = vec![];
    if n == 10 && &head[..3] == b"ID3" {
        f.seek(SeekFrom::Start(0))?;
        lead.resize(id3_len(&head), 0);
        let got = f.read(&mut lead)?;
        lead.truncate(got);
    }
    if ext == ".mp3" {
        return Ok(lead);
    }
    f.seek(SeekFrom::Start(lead.len() as u64))?;
    let mut magic = [0u8; 4];
    if f.read(&mut magic)? < 4 || &magic != b"fLaC" {
        return Ok(vec![]);
    }
    loop {
        let mut h = [0u8; 4];
        if f.read(&mut h)? < 4 {
            break;
        }
        let size = ((h[1] as usize) << 16) | ((h[2] as usize) << 8) | h[3] as usize;
        if h[0] & 0x7F == 4 {
            let mut body = vec![0u8; size];
            f.read_exact(&mut body)?;
            let mut out = b"fLaC".to_vec();
            out.push(0x84);
            out.extend_from_slice(&h[1..4]);
            out.extend_from_slice(&body);
            return Ok(out);
        }
        if h[0] & 0x80 != 0 {
            break;
        }
        f.seek(SeekFrom::Current(size as i64))?;
    }
    Ok(b"fLaC\x81\x00\x00\x00".to_vec())
}

/// (synced, plain) lyrics inside an MP3 or FLAC file ("" when none).
pub fn embedded_lyrics(path: &str) -> (String, String) {
    let ext = extension(&file_name(path)).to_lowercase();
    if !SUPPORTED.contains(&ext.as_str()) {
        return (String::new(), String::new());
    }
    let Ok(data) = tag_bytes(path, &ext) else {
        return (String::new(), String::new());
    };
    if ext == ".flac" {
        flac_lyrics(&data).unwrap_or_default()
    } else {
        mp3_lyrics(&data)
    }
}

/// Write the lyrics into the file's tag (replacing earlier ones).
pub fn embed_lyrics(path: &str, synced: &str, plain: &str) -> Result<(), EmbedError> {
    let ext = extension(&file_name(path)).to_lowercase();
    if !SUPPORTED.contains(&ext.as_str()) {
        return err("Lyrics can only be embedded in MP3 and FLAC files.");
    }
    let data = std::fs::read(path)?;
    let new =
        if ext == ".flac" { flac_with_lyrics(&data, synced, plain)? } else { mp3_with_lyrics(&data, synced, plain)? };
    replace_file(path, &new).map_err(EmbedError::Io)
}

/// 2.4: on Windows a file that another program has open (FFmpeg reading it for the mood
/// analysis or a scan, an antivirus scanner, the search indexer) cannot be replaced for a
/// moment, so the rename is tried again for up to this long (Python `REPLACE_RETRY_S`).
pub const REPLACE_RETRY_S: f64 = 5.0;

// 2.5: the player itself keeps the song it plays open (FFmpeg decodes it into a pipe and
// waits there while the song is paused or the buffer is full), and the next song too once
// it is decoded for a gapless join, for as long as that lasts.  On Windows such a file
// cannot be replaced or renamed, so a write that is refused because a file is in use asks
// the parts of this program that read audio files to let go of it (Python
// `add_release_hook()`): every release hook (the player's engine registers one) stops what
// reads the file and returns what takes it up again (the song where it was, paused or
// playing, the next song prepared again), which runs once the write is done or has failed.

/// What takes a file up again after a write (returned by a release hook).
pub type FileRelease = Box<dyn FnOnce() + Send>;
/// `hook(path)`: let go of `path` and say how to take it up again (None: it did not have
/// the file open).  It runs in the writer's thread.
pub type ReleaseHook = dyn Fn(&str) -> Option<FileRelease> + Send + Sync;
/// Tests: `check(path)` true while `path` counts as in use (Python `add_in_use_check()`).
pub type InUseCheck = dyn Fn(&str) -> bool + Send + Sync;

static RELEASE_HOOKS: std::sync::Mutex<Vec<(u64, std::sync::Arc<ReleaseHook>)>> = std::sync::Mutex::new(Vec::new());
static IN_USE_CHECKS: std::sync::Mutex<Vec<(u64, std::sync::Arc<InUseCheck>)>> = std::sync::Mutex::new(Vec::new());
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Register a release hook; the id is for `remove_release_hook()`.
pub fn add_release_hook(hook: std::sync::Arc<ReleaseHook>) -> u64 {
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    RELEASE_HOOKS.lock().unwrap_or_else(|e| e.into_inner()).push((id, hook));
    id
}

pub fn remove_release_hook(id: u64) {
    RELEASE_HOOKS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
}

/// Ask every release hook to let go of `path`; what takes it up again, one per hook that
/// had it open (Python `release_file()`).
pub fn release_file(path: &str) -> Vec<FileRelease> {
    let hooks: Vec<std::sync::Arc<ReleaseHook>> =
        RELEASE_HOOKS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, h)| h.clone()).collect();
    hooks.iter().filter_map(|h| h(path)).collect()
}

/// The hooks that let go of files during a write; dropping it (or `restore()`) takes the
/// files up again.  A write of several steps (Fix moves the original away, then puts the
/// new file in its place) passes one to each step, so the player takes the song up only
/// when the file is back (Python `Released`).
#[derive(Default)]
pub struct Released(Vec<FileRelease>);

impl Released {
    pub fn new() -> Released {
        Released::default()
    }

    pub fn restore(&mut self) {
        for again in std::mem::take(&mut self.0) {
            again();
        }
    }
}

impl Drop for Released {
    fn drop(&mut self) {
        self.restore();
    }
}

static RENAMED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Fix has put the song `old` under the name `new` (2.63: an AAC file in the place of a FLAC).
/// Said before the player takes the song up again, which knows it by its old name.
pub fn note_renamed(old: &str, new: &str) {
    RENAMED.lock().unwrap_or_else(|e| e.into_inner()).push((old.to_string(), new.to_string()));
}

/// The songs that Fix has given another name since the app started, as (old, new).
pub fn renamed() -> Vec<(String, String)> {
    let renamed = RENAMED.lock().unwrap_or_else(|e| e.into_inner());
    renamed.iter().filter(|(old, new)| !Path::new(old).exists() && Path::new(new).exists()).cloned().collect()
}

/// The file to play for `path`: itself, or where Fix has put it if it is gone.
pub fn where_now(path: &str) -> String {
    let there = |p: &str| Path::new(p).exists();
    if there(path) {
        return path.to_string();
    }
    let renamed = RENAMED.lock().unwrap_or_else(|e| e.into_inner());
    let now = renamed.iter().rev().find(|(old, new)| old == path && there(new));
    now.map_or(path, |(_, new)| new).to_string()
}

/// Tests: while `check(path)` is true, replacing, renaming or removing `path` through
/// `retrying()` fails as it fails on Windows while another program has the file open.
pub fn add_in_use_check(check: std::sync::Arc<InUseCheck>) -> u64 {
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    IN_USE_CHECKS.lock().unwrap_or_else(|e| e.into_inner()).push((id, check));
    id
}

pub fn remove_in_use_check(id: u64) {
    IN_USE_CHECKS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
}

/// The refusal of an in-use check (Python `FileInUse`).
#[derive(Debug)]
struct FileInUse;

impl std::fmt::Display for FileInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The file is in use by another program")
    }
}

impl std::error::Error for FileInUse {}

fn refuse_if_in_use(path: &str) -> std::io::Result<()> {
    let checks: Vec<std::sync::Arc<InUseCheck>> =
        IN_USE_CHECKS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, c)| c.clone()).collect();
    if checks.iter().any(|c| c(path)) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, FileInUse));
    }
    Ok(())
}

/// Whether a refusal means that another program has the file open: on Windows access
/// denied or a sharing violation, elsewhere only an in-use check's refusal (a rename never
/// waits for readers there).
pub fn in_use(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<FileInUse>())
        || (cfg!(windows) && (e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32)))
}

/// Run `op`, which replaces, renames or removes the audio files `paths`, and try it again
/// while it is refused because one of them is in use (`in_use()`): each refusal first asks
/// the release hooks to let go of the files (the player stops decoding them), and when
/// none had them, it waits a little for the other program, for up to `REPLACE_RETRY_S`
/// seconds.  The files are taken up again when it returns, or with `released` when the
/// caller's `Released` is dropped (Python `retrying()`).
pub fn retrying<T>(
    paths: &[&str],
    released: Option<&mut Released>,
    mut op: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut own = Released::new();
    let rel = match released {
        Some(r) => r,
        None => &mut own,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(REPLACE_RETRY_S);
    let mut delay = std::time::Duration::from_millis(50);
    loop {
        let res = paths.iter().try_for_each(|p| refuse_if_in_use(p)).and_then(|_| op());
        match res {
            Err(e) if in_use(&e) && std::time::Instant::now() < deadline => {
                let mut got = vec![];
                for (i, p) in paths.iter().enumerate() {
                    if !paths[..i].contains(p) {
                        got.extend(release_file(p));
                    }
                }
                if got.is_empty() {
                    // nothing of this program had it: another program, for a moment
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(std::time::Duration::from_millis(400));
                }
                rel.0.extend(got);
            }
            other => return other,
        }
    }
}

/// `fs::rename(tmp, path)` through `retrying()`: tried again while the file is in use (on
/// Windows), after the player has let go of it (2.5) and while another program holds it;
/// elsewhere a rename never waits for readers.
pub fn rename_retrying(tmp: &Path, path: &str) -> std::io::Result<()> {
    let tmp_name = tmp.to_string_lossy().into_owned();
    retrying(&[path, &tmp_name], None, || std::fs::rename(tmp, path))
}

/// `rename_retrying()` with the files taken up again when `released` is dropped.
pub fn rename_retrying_in(tmp: &Path, path: &str, released: &mut Released) -> std::io::Result<()> {
    let tmp_name = tmp.to_string_lossy().into_owned();
    retrying(&[path, &tmp_name], Some(released), || std::fs::rename(tmp, path))
}

/// Write `data` over the file through a temporary file in its folder (keeping
/// its permissions), so a failure never leaves half a file (Python `replace_file`).
pub fn replace_file(path: &str, data: &[u8]) -> std::io::Result<()> {
    let ext = extension(&file_name(path)).to_lowercase();
    let folder = crate::paths::parent(&crate::paths::abspath(path));
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = Path::new(&folder).join(format!(
        ".realhires-embed-{}-{}{ext}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let res = (|| -> std::io::Result<()> {
        // 2.38.1: on the disk before it takes the song's place, or a power cut leaves half a song
        crate::keepfile::create(&tmp, data)?;
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        rename_retrying(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// (kind, text) of the lyrics embedded in a song, for display (Python `lyrics_of`): the
/// synced lyrics, else the plain ones, which count as synced when they are LRC.
pub fn lyrics_of(path: &str) -> Option<(crate::lyrics::Status, String)> {
    use crate::lyrics::{is_instrumental_lrc, Status};
    if !supported(path) {
        return None;
    }
    let (synced, plain) = embedded_lyrics(path);
    if !synced.is_empty() {
        let kind = if is_instrumental_lrc(&synced) { Status::Instrumental } else { Status::Synced };
        return Some((kind, synced));
    }
    if !plain.is_empty() {
        let kind = if is_instrumental_lrc(&plain) {
            Status::Instrumental
        } else if looks_synced(&plain) {
            Status::Synced
        } else {
            Status::Plain
        };
        return Some((kind, plain));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_like_python() {
        let s = "[ar: Band]\n[00:00.50] First line ♪\n[00:01.20][00:02.40] Twice\n[00:03.00] 日本語の行";
        assert_eq!(
            lrc_entries(s),
            vec![
                (500, "First line ♪".to_string()),
                (1200, "Twice".into()),
                (2400, "Twice".into()),
                (3000, "日本語の行".into())
            ]
        );
        assert_eq!(lrc_entries("[01:02.5]x\n[1:02.345] y"), vec![(62345, "y".to_string()), (62500, "x".into())]);
    }

    #[test]
    fn flac_and_mp3_round_trip_in_memory() {
        // a minimal FLAC: STREAMINFO, a Vorbis comment and padding, then "audio"
        let mut flac = b"fLaC".to_vec();
        flac.push(0);
        flac.extend_from_slice(&[0, 0, 34]);
        flac.extend_from_slice(&[7u8; 34]);
        let vc = vorbis_body(b"x", &[b"TITLE=t".to_vec()]);
        flac.push(4);
        flac.extend_from_slice(&(vc.len() as u32).to_be_bytes()[1..]);
        flac.extend_from_slice(&vc);
        flac.push(0x81);
        flac.extend_from_slice(&[0, 4, 0]);
        flac.extend_from_slice(&[0u8; 1024]);
        flac.extend_from_slice(b"AUDIO");
        let out = flac_with_lyrics(&flac, "[00:01.00] la", "la").unwrap();
        assert_eq!(out.len(), flac.len());
        assert!(out.ends_with(b"AUDIO"));
        assert_eq!(flac_lyrics(&out).unwrap(), ("[00:01.00] la".to_string(), "la".to_string()));
        let mp3 = b"\xff\xfbAUDIO".to_vec();
        for major in [3u8, 4] {
            let mut tagged = b"ID3".to_vec();
            tagged.extend_from_slice(&[major, 0, 0]);
            tagged.extend_from_slice(&to_syncsafe(100));
            tagged.extend_from_slice(&[0u8; 100]);
            tagged.extend_from_slice(&mp3);
            let out = mp3_with_lyrics(&tagged, "[00:01.00] la ♪", "la ♪").unwrap();
            assert!(out.ends_with(&mp3));
            assert_eq!(mp3_lyrics(&out), ("[00:01.00] la ♪".to_string(), "la ♪".to_string()));
        }
    }

    #[test]
    fn retrying_asks_the_release_hooks_once_and_gives_the_file_back_after_the_write() {
        // (Python test_release_25.py::test_retrying_asks_the_hooks_once_and_gives_the_file_back_after_the_write)
        use std::sync::{Arc, Mutex};
        let dir = std::env::temp_dir().join(format!("rhr-embed-release-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dst, other) = (dir.join("new.flac"), dir.join("song.flac"), dir.join("other.flac"));
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(&dst, b"old").unwrap();
        std::fs::write(&other, b"other").unwrap();
        let dst_name = dst.to_string_lossy().into_owned();
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let holding = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let hook = {
            let (log, holding, dst_name, dst) = (log.clone(), holding.clone(), dst_name.clone(), dst.clone());
            add_release_hook(Arc::new(move |p: &str| -> Option<FileRelease> {
                if p != dst_name || !holding.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    return None;
                }
                log.lock().unwrap().push("let go".into());
                let (log, dst) = (log.clone(), dst.clone());
                Some(Box::new(move || {
                    let now = String::from_utf8(std::fs::read(&dst).unwrap()).unwrap();
                    log.lock().unwrap().push(format!("taken up: {now}"));
                }))
            }))
        };
        let check = {
            let (holding, dst_name) = (holding.clone(), dst_name.clone());
            add_in_use_check(Arc::new(move |p: &str| p == dst_name && holding.load(std::sync::atomic::Ordering::SeqCst)))
        };
        rename_retrying(&src, &dst_name).unwrap();
        assert_eq!(*log.lock().unwrap(), ["let go", "taken up: new"]);
        // a write in steps gives the file back when its `Released` is dropped
        log.lock().unwrap().clear();
        holding.store(true, std::sync::atomic::Ordering::SeqCst);
        {
            let mut rel = Released::new();
            rename_retrying_in(&other, &dst_name, &mut rel).unwrap();
            assert_eq!(*log.lock().unwrap(), ["let go"]);
        }
        assert_eq!(*log.lock().unwrap(), ["let go", "taken up: other"]);
        // a refusal that is not "in use" (a real permission problem away from Windows) asks nobody
        if !cfg!(windows) {
            log.lock().unwrap().clear();
            holding.store(true, std::sync::atomic::Ordering::SeqCst);
            let denied = retrying(&["elsewhere.flac"], None, || -> std::io::Result<()> {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            });
            assert!(denied.is_err() && log.lock().unwrap().is_empty());
        }
        remove_release_hook(hook);
        remove_in_use_check(check);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
