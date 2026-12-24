//! Editing a song's information (2.0), the counterpart of
//! `realhires/tagedit.py`: title, artist, album, album artist, genre, release
//! date, track, disc and composer.  FLAC, MP3, Ogg Vorbis and Opus are written
//! natively with the same bytes as the Python version (only the Vorbis comments,
//! the ID3v2 tag or the Ogg comment header pages change); M4A and WAV files are
//! written by `tagchunks` since 2.38.1 (FFmpeg's copy loses the tags it does not
//! know); other formats, and an M4A or WAV file `tagchunks` cannot read, are
//! copied by FFmpeg with `-c copy` and the same arguments.  Such a copy must
//! decode to exactly the original's samples before it replaces the file.  The
//! saved results move to the new size and time with the new tags, and the library
//! reads the file again.  The cover (2.1, `set_cover()`, `remove_cover()`, at the
//! end) is written the same way: a FLAC PICTURE block, an ID3v2 APIC frame, an Ogg
//! METADATA_BLOCK_PICTURE comment or (2.38.1) an MP4 `covr` item natively, an
//! attached picture through FFmpeg's stream copy for AIFF.

use std::path::Path;

use crate::embed::{self, comment_key, EmbedError, Frame};
use crate::paths::{extension, file_name};
use crate::probe::{self, Tags};
use crate::settings::Settings;
use crate::tagchunks;

pub const FIELDS: [&str; 9] = ["title", "artist", "album", "album_artist", "genre", "date", "track", "disc", "composer"];
/// APK 1.1 (the phone's tag sheet, the user's ask of 2026-12-13): the comment, which
/// `check_changes()` and the writers take after FIELDS but which stays out of them, so the
/// desktop's windows, conversions, MusicBrainz and the library go on as before.  It is not
/// one of the tags `probe` normalises: `read_comment()` reads it.
pub const COMMENT: &str = "comment";
/// Every field `check_changes()` and the writers take: FIELDS, then the comment.
pub const WRITABLE: [&str; 10] = ["title", "artist", "album", "album_artist", "genre", "date", "track", "disc", "composer", COMMENT];
pub const MAX_VALUE: usize = 1000;
pub const NATIVE: [&str; 5] = [".flac", ".mp3", ".ogg", ".oga", ".opus"];
pub const STREAM_TAGS: [&str; 4] = [".ogg", ".oga", ".opus", ".spx"];
pub const ID3_CHUNK: [&str; 3] = [".aif", ".aiff", ".aifc"];
pub const NO_MUXER: [&str; 7] = [".ape", ".dsf", ".dff", ".tak", ".mpc", ".ofr", ".tta"];

pub fn label(field: &str) -> &'static str {
    match field {
        "title" => "Title",
        "artist" => "Artist",
        "album" => "Album",
        "album_artist" => "Album artist",
        "genre" => "Genre",
        "date" => "Release date",
        "track" => "Track",
        "disc" => "Disc",
        COMMENT => "Comment",
        _ => "Composer",
    }
}

pub fn hint(field: &str) -> &'static str {
    match field {
        "date" => "a year (2004) or a date (2004-05-28)",
        "track" => "3, or 3/12 with the number of tracks",
        "disc" => "1, or 1/2 with the number of discs",
        _ => "",
    }
}

/// The changes to write: (field, value) in any order; only WRITABLE fields count.
pub type Changes = Vec<(String, String)>;

pub(crate) fn get<'a>(changes: &'a Changes, field: &str) -> Option<&'a str> {
    changes.iter().find(|(k, _)| k == field).map(|(_, v)| v.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub struct TagError(pub String);

impl std::fmt::Display for TagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<EmbedError> for TagError {
    fn from(e: EmbedError) -> Self {
        TagError(e.to_string())
    }
}

/// One line (Python `" ".join(value.split())`).
pub fn clean_value(value: &str) -> String {
    value.split(crate::pyunicode::is_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `str(int(s))` for a string of ASCII digits.
fn int_text(s: &str) -> String {
    let t = s.trim_start_matches('0');
    if t.is_empty() { "0".into() } else { t.into() }
}

fn number_parts(value: &str) -> Option<(String, Option<String>)> {
    let v: String = value.chars().filter(|c| *c != ' ').collect();
    match v.split_once('/') {
        Some((n, t)) if digits(n) && digits(t) => Some((int_text(n), Some(int_text(t)))),
        None if digits(&v) => Some((int_text(&v), None)),
        _ => None,
    }
}

/// ("3", "12") for "3/12", ("3", "") for "3", ("", "") for "" (Python `split_number`).
pub fn split_number(value: &str) -> (String, String) {
    match number_parts(value) {
        Some((n, t)) => (n, t.unwrap_or_default()),
        None => (String::new(), String::new()),
    }
}

fn starts_with_year(v: &str) -> bool {
    v.len() >= 4 && v.as_bytes()[..4].iter().all(u8::is_ascii_digit)
}

/// The changes, cleaned, in WRITABLE order (Python `check_changes`; the comment is APK 1.1's).
pub fn check_changes(changes: &Changes) -> Result<Changes, TagError> {
    let mut out = vec![];
    for f in WRITABLE {
        let Some(v) = get(changes, f) else { continue };
        let mut v = clean_value(v);
        if v.chars().count() > MAX_VALUE {
            return Err(TagError(format!(
                "The {} is too long: at most {} characters fit.",
                label(f).to_lowercase(),
                crate::stats::thousands(MAX_VALUE as i64)
            )));
        }
        if !v.is_empty() && (f == "track" || f == "disc") {
            let Some((n, total)) = number_parts(&v) else {
                return Err(TagError(format!("The {} must be a number, such as {}.", label(f).to_lowercase(), hint(f))));
            };
            v = match total {
                Some(t) => format!("{n}/{t}"),
                None => n,
            };
        }
        if !v.is_empty() && f == "date" && !starts_with_year(&v) {
            return Err(TagError("Write the release date as a year (2004) or a date (2004-05-28).".into()));
        }
        out.push((f.to_string(), v));
    }
    Ok(out)
}

/// The comment a song holds ("" without one), as FFmpeg reads it (APK 1.1's tag sheet).
pub fn read_comment(path: &str) -> String {
    let tags = crate::tagformat::raw_tags(path).unwrap_or_default();
    let exact = tags.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(COMMENT));
    exact.or_else(|| tags.iter().find(|(k, _)| is_comment_key(k))).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// Whether a tag name from FFmpeg is the song's comment: "comment", or "comment-eng", which
/// newer FFmpeg makes of an MP3's comment (a COMM frame) in any language but "und".
pub fn is_comment_key(key: &str) -> bool {
    let k = key.trim().to_ascii_lowercase();
    k == COMMENT || k.strip_prefix("comment-").is_some_and(|l| l.len() == 3 && l.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// Each field's value when every song has the same one, None where they differ.
pub fn common_values(tags: &[Tags]) -> Vec<(String, Option<String>)> {
    FIELDS
        .iter()
        .map(|f| {
            let mut values: Vec<String> =
                tags.iter().map(|t| clean_value(probe::tag(t, f).unwrap_or(""))).collect();
            values.sort();
            values.dedup();
            let v = match values.len() {
                0 => Some(String::new()),
                1 => Some(values.remove(0)),
                _ => None,
            };
            (f.to_string(), v)
        })
        .collect()
}

// ------------------------------------------------------------------- FLAC ---

pub(crate) fn put<T>(items: Vec<T>, key_of: impl Fn(&T) -> bool, new: Vec<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(items.len() + new.len());
    let mut new = Some(new);
    for it in items {
        if key_of(&it) {
            if let Some(n) = new.take() {
                out.extend(n);
            }
        } else {
            out.push(it);
        }
    }
    if let Some(n) = new {
        out.extend(n);
    }
    out
}

fn flac_keys(field: &str) -> (&'static str, &'static [&'static str]) {
    match field {
        "title" => ("TITLE", &["TITLE"]),
        "artist" => ("ARTIST", &["ARTIST"]),
        "album" => ("ALBUM", &["ALBUM"]),
        "album_artist" => ("ALBUMARTIST", &["ALBUMARTIST", "ALBUM ARTIST", "ALBUM_ARTIST"]),
        "genre" => ("GENRE", &["GENRE"]),
        "date" => ("DATE", &["DATE", "YEAR"]),
        "track" => ("TRACKNUMBER", &["TRACKNUMBER", "TRACK"]),
        "disc" => ("DISCNUMBER", &["DISCNUMBER", "DISC"]),
        // (FFmpeg writes and reads a comment as DESCRIPTION, so both are replaced)
        COMMENT => ("COMMENT", &["COMMENT", "DESCRIPTION"]),
        _ => ("COMPOSER", &["COMPOSER"]),
    }
}

fn flac_total(field: &str) -> Option<(&'static str, &'static [&'static str])> {
    match field {
        "track" => Some(("TRACKTOTAL", &["TRACKTOTAL", "TOTALTRACKS"])),
        "disc" => Some(("DISCTOTAL", &["DISCTOTAL", "TOTALDISCS"])),
        _ => None,
    }
}

fn comment(key: &str, value: &str) -> Vec<Vec<u8>> {
    if value.is_empty() { vec![] } else { vec![format!("{key}={value}").into_bytes()] }
}

fn put_comments(comments: Vec<Vec<u8>>, removes: &[&str], new: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    put(comments, |c| removes.contains(&comment_key(c).as_str()), new)
}

/// Vorbis comments with the (checked) changes (Python `edit_comments`).
pub fn edit_comments(mut comments: Vec<Vec<u8>>, changes: &Changes) -> Vec<Vec<u8>> {
    for f in WRITABLE {
        let Some(value) = get(changes, f) else { continue };
        let (key, removes) = flac_keys(f);
        if let Some((tkey, tremoves)) = flac_total(f) {
            let (number, total) = split_number(value);
            comments = put_comments(comments, removes, comment(key, &number));
            if !total.is_empty() || number.is_empty() {
                comments = put_comments(comments, tremoves, comment(tkey, &total));
            }
        } else {
            comments = put_comments(comments, removes, comment(key, value));
        }
    }
    comments
}

/// The FLAC file with the (checked) changes in its Vorbis comments.
pub fn flac_with_tags(data: &[u8], changes: &Changes) -> Result<Vec<u8>, TagError> {
    Ok(embed::flac_rewrite(data, |c| edit_comments(c, changes), "The tags are too long for a FLAC file.")?)
}

// -------------------------------------------------------------------- Ogg ---

fn crc_table() -> &'static [u32; 256] {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut r = (i as u32) << 24;
            for _ in 0..8 {
                r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04C1_1DB7 } else { r << 1 };
            }
            *slot = r;
        }
        t
    })
}

/// The Ogg page checksum (Python `ogg_crc`).
pub fn ogg_crc(data: &[u8]) -> u32 {
    let t = crc_table();
    data.iter().fold(0u32, |crc, &b| (crc << 8) ^ t[(((crc >> 24) as u8) ^ b) as usize])
}

struct OggPage<'a> {
    htype: u8,
    granule: &'a [u8],
    serial: u32,
    seq: u32,
    segs: &'a [u8],
    body: &'a [u8],
    end: usize,
}

fn ogg_page_at(data: &[u8], pos: usize) -> Result<OggPage<'_>, TagError> {
    if data.len() < pos + 27 || &data[pos..pos + 4] != b"OggS" {
        return Err(TagError("The Ogg file is damaged: a page does not start where it should.".into()));
    }
    let nsegs = data[pos + 26] as usize;
    let start = pos + 27 + nsegs;
    if start > data.len() {
        return Err(TagError("The Ogg file ends inside a page.".into()));
    }
    let segs = &data[pos + 27..start];
    let end = start + segs.iter().map(|v| *v as usize).sum::<usize>();
    if end > data.len() {
        return Err(TagError("The Ogg file ends inside a page.".into()));
    }
    let le = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    Ok(OggPage {
        htype: data[pos + 5],
        granule: &data[pos + 6..pos + 14],
        serial: le(pos + 14),
        seq: le(pos + 18),
        segs,
        body: &data[start..end],
        end,
    })
}

fn ogg_page(htype: u8, granule: &[u8], serial: u32, seq: u32, segs: &[u8], body: &[u8]) -> Vec<u8> {
    let mut page = b"OggS\x00".to_vec();
    page.push(htype);
    page.extend_from_slice(granule);
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0, 0, 0, 0]);
    page.push(segs.len() as u8);
    page.extend_from_slice(segs);
    page.extend_from_slice(body);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

/// Header packets laid out in pages as libogg flushes them (Python `_ogg_pages_for`).
fn ogg_pages_for(packets: &[Vec<u8>], serial: u32, mut seq: u32) -> Vec<Vec<u8>> {
    let mut pages = vec![];
    let (mut segs, mut body, mut cont): (Vec<u8>, Vec<u8>, bool) = (vec![], vec![], false);
    let mut flush = |segs: &mut Vec<u8>, body: &mut Vec<u8>, cont: &mut bool, next: bool| {
        let granule: [u8; 8] = if segs.iter().any(|v| *v < 255) { [0; 8] } else { [0xFF; 8] };
        pages.push(ogg_page(u8::from(*cont), &granule, serial, seq, segs, body));
        seq += 1;
        segs.clear();
        body.clear();
        *cont = next;
    };
    for pkt in packets {
        let mut lace = vec![255u8; pkt.len() / 255];
        lace.push((pkt.len() % 255) as u8);
        let mut pos = 0;
        for (i, v) in lace.into_iter().enumerate() {
            if segs.len() == 255 {
                flush(&mut segs, &mut body, &mut cont, i > 0);
            }
            segs.push(v);
            body.extend_from_slice(&pkt[pos..pos + v as usize]);
            pos += v as usize;
        }
    }
    if !segs.is_empty() {
        flush(&mut segs, &mut body, &mut cont, false);
    }
    pages
}

fn damaged_comments() -> TagError {
    TagError("The Ogg file's comment header is damaged.".into())
}

/// (vendor, comments, end offset) of a Vorbis comment structure at `start`.
fn parse_comment_body(b: &[u8], start: usize) -> Result<(Vec<u8>, Vec<Vec<u8>>, usize), TagError> {
    let le = |at: usize| -> Result<usize, TagError> {
        b.get(at..at + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize).ok_or_else(damaged_comments)
    };
    let vlen = le(start)?;
    let vendor = b.get(start + 4..start + 4 + vlen).ok_or_else(damaged_comments)?.to_vec();
    let mut pos = start + 4 + vlen;
    let count = le(pos)?;
    pos += 4;
    let mut comments = vec![];
    for _ in 0..count {
        let n = le(pos)?;
        comments.push(b.get(pos + 4..pos + 4 + n).ok_or_else(damaged_comments)?.to_vec());
        pos += 4 + n;
    }
    Ok((vendor, comments, pos))
}

/// The Ogg Vorbis or Opus file with the (checked) changes in its comment
/// header (Python `ogg_with_tags`).
pub fn ogg_with_tags(data: &[u8], changes: &Changes) -> Result<Vec<u8>, TagError> {
    ogg_rewrite(data, |comments| edit_comments(comments, changes))
}

/// The Ogg Vorbis or Opus file with its comments replaced by `edit(comments)`
/// (Python `ogg_rewrite`; see `ogg_with_tags()`).
pub fn ogg_rewrite(data: &[u8], edit: impl FnOnce(Vec<Vec<u8>>) -> Vec<Vec<u8>>) -> Result<Vec<u8>, TagError> {
    let err = |m: &str| Err(TagError(m.to_string()));
    let p0 = ogg_page_at(data, 0)?;
    let (serial, first, first_end) = (p0.serial, p0.body.to_vec(), p0.end);
    if p0.htype & 2 == 0 || p0.segs.len() != 1 || p0.segs[0] == 255 {
        return err("The Ogg file does not start with a stream header page of its own.");
    }
    let (need, magic): (usize, &[u8]) = if first.starts_with(b"\x01vorbis") {
        (3, b"\x03vorbis")
    } else if first.starts_with(b"OpusHead") {
        (2, b"OpusTags")
    } else {
        return err("Only Ogg files with Vorbis or Opus audio can be changed directly.");
    };
    let mut packets: Vec<Vec<u8>> = vec![first];
    let mut cur: Vec<u8> = vec![];
    let mut old_pages = 0usize;
    let mut pos = first_end;
    while packets.len() < need {
        if pos >= data.len() {
            return err("The Ogg file ends inside its headers.");
        }
        let p = ogg_page_at(data, pos)?;
        if p.serial != serial {
            return err("The Ogg file holds several streams, which cannot be changed directly.");
        }
        let mut off = 0;
        for &v in p.segs {
            if packets.len() == need {
                return err("The Ogg file's headers share a page with the audio.");
            }
            cur.extend_from_slice(&p.body[off..off + v as usize]);
            off += v as usize;
            if v < 255 {
                packets.push(std::mem::take(&mut cur));
            }
        }
        old_pages += 1;
        pos = p.end;
    }
    if !cur.is_empty() || packets.len() != need {
        return err("The Ogg file's headers share a page with the audio.");
    }
    if !packets[1].starts_with(magic) {
        return Err(damaged_comments());
    }
    let (vendor, comments, end) = parse_comment_body(&packets[1], magic.len())?;
    let mut new_tags = magic.to_vec();
    new_tags.extend_from_slice(&embed::vorbis_body(&vendor, &edit(comments)));
    new_tags.extend_from_slice(&packets[1][end..]);
    let mut header = vec![new_tags];
    header.extend(packets[2..].iter().cloned());
    let pages = ogg_pages_for(&header, serial, 1);
    let mut out = data[..first_end].to_vec();
    for p in &pages {
        out.extend_from_slice(p);
    }
    let delta = pages.len() as i64 - old_pages as i64;
    if delta == 0 {
        out.extend_from_slice(&data[pos..]);
        return Ok(out);
    }
    while pos < data.len() && data[pos..].starts_with(b"OggS") {
        let p = ogg_page_at(data, pos)?;
        if p.serial == serial {
            out.extend(ogg_page(p.htype, p.granule, p.serial, (p.seq as i64 + delta) as u32, p.segs, p.body));
        } else {
            out.extend_from_slice(&data[pos..p.end]);
        }
        pos = p.end;
    }
    out.extend_from_slice(&data[pos..]);
    Ok(out)
}

// -------------------------------------------------------------------- ID3 ---

fn text_frame(fid: &[u8; 4], text: &str, major: u8) -> Frame {
    let (e, raw, _) = embed::enc(text, major);
    let mut body = vec![e];
    body.extend_from_slice(&raw);
    (*fid, [0, 0], body)
}

fn id3_id(field: &str) -> &'static [u8; 4] {
    match field {
        "title" => b"TIT2",
        "artist" => b"TPE1",
        "album" => b"TALB",
        "album_artist" => b"TPE2",
        "genre" => b"TCON",
        "track" => b"TRCK",
        "disc" => b"TPOS",
        _ => b"TCOM",
    }
}

fn full_date(v: &str) -> Option<(&str, &str)> {
    let b = v.as_bytes();
    let ok = b.len() >= 10
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit);
    ok.then(|| (&v[5..7], &v[8..10]))
}

/// A COMM frame (the comment, APK 1.1) with an empty description, in any language: the one
/// players show as the comment.  Frames with a description (iTunNORM, iTunSMPB…) are other
/// programs' data and stay.
fn is_plain_comment(frame: &Frame) -> bool {
    if &frame.0 != b"COMM" {
        return false;
    }
    let b = &frame.2;
    let desc = b.get(4..).unwrap_or(&[]);
    match b.first() {
        Some(1) => desc.starts_with(&[0, 0]) || desc.starts_with(&[0xFF, 0xFE, 0, 0]) || desc.starts_with(&[0xFE, 0xFF, 0, 0]),
        Some(2) => desc.starts_with(&[0, 0]),
        Some(_) => desc.first() == Some(&0),
        None => false,
    }
}

/// A TXXX frame described "comment": FFmpeg writes a song's comment to an MP3 that way and
/// reads it back as the comment, so writing the comment replaces it with the COMM frame.
fn is_comment_txxx(frame: &Frame) -> bool {
    if &frame.0 != b"TXXX" {
        return false;
    }
    let Some((&enc, rest)) = frame.2.split_first() else { return false };
    let desc = match enc {
        1 | 2 => {
            let (big, body) = match rest {
                [0xFE, 0xFF, body @ ..] => (true, body),
                [0xFF, 0xFE, body @ ..] => (false, body),
                body => (enc == 2, body),
            };
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
                .take_while(|u| *u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(rest.split(|b| *b == 0).next().unwrap_or(&[])).into_owned(),
    };
    desc.eq_ignore_ascii_case("comment")
}

/// The comment's COMM frame: no description, the language "eng", as `embed`'s lyrics frames.
fn comment_frame(text: &str, major: u8) -> Frame {
    let (e, raw, term) = embed::enc(text, major);
    let (_, desc, _) = embed::enc("", major);
    let mut body = vec![e];
    body.extend_from_slice(b"eng");
    body.extend_from_slice(&desc);
    body.extend_from_slice(term);
    body.extend_from_slice(&raw);
    (*b"COMM", [0, 0], body)
}

/// The MP3 file with the (checked) changes in its ID3v2 tag (Python `mp3_with_tags`).
pub fn mp3_with_tags(data: &[u8], changes: &Changes) -> Result<Vec<u8>, TagError> {
    let edit = |major: u8, mut frames: Vec<Frame>| {
        for f in WRITABLE {
            let Some(value) = get(changes, f) else { continue };
            if f == COMMENT {
                let new = if value.is_empty() { vec![] } else { vec![comment_frame(value, major)] };
                frames = put(frames, |f| is_plain_comment(f) || is_comment_txxx(f), new);
            } else if f == "date" {
                let mut new = vec![];
                if major == 4 {
                    if !value.is_empty() {
                        new.push(text_frame(b"TDRC", value, major));
                    }
                } else if !value.is_empty() {
                    new.push(text_frame(b"TYER", &value.chars().take(4).collect::<String>(), major));
                    if let Some((month, day)) = full_date(value) {
                        new.push(text_frame(b"TDAT", &format!("{day}{month}"), major));
                    }
                }
                frames = put(frames, |fr| [b"TDRC", b"TYER", b"TDAT", b"TIME"].contains(&&fr.0), new);
            } else {
                let fid = id3_id(f);
                let new = if value.is_empty() { vec![] } else { vec![text_frame(fid, value, major)] };
                frames = put(frames, |fr| &fr.0 == fid, new);
            }
        }
        frames
    };
    Ok(embed::mp3_rewrite(data, edit, "The tags are too long for an ID3 tag.")?)
}

// ----------------------------------------------------------------- FFmpeg ---

fn ext_of(path: &str) -> String {
    extension(&file_name(path)).to_lowercase()
}

/// The arguments (after the program) that copy `src` to `dst` with new tags.
pub fn ffmpeg_args(src: &str, dst: &str, changes: &Changes) -> Vec<String> {
    let ext = ext_of(src);
    let spec = if STREAM_TAGS.contains(&ext.as_str()) { "-metadata:s:a:0" } else { "-metadata" };
    let mut args: Vec<String> = [
        "-v", "error", "-nostdin", "-y", "-i", src, "-map", "0", "-c", "copy", "-map_metadata", "0", "-map_chapters",
        "0", "-fflags", "+bitexact",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for f in WRITABLE {
        if let Some(v) = get(changes, f) {
            args.push(spec.into());
            args.push(format!("{f}={v}"));
        }
    }
    if ID3_CHUNK.contains(&ext.as_str()) {
        args.extend(["-write_id3v2".to_string(), "1".to_string()]);
    }
    args.push(dst.into());
    args
}

/// Why the tags of this file cannot be changed, or "".
pub fn cannot_edit(path: &str) -> String {
    let ext = ext_of(path);
    if NO_MUXER.contains(&ext.as_str()) {
        return format!(
            "The information in {} files cannot be changed here, because FFmpeg can read them but not write them.",
            ext[1..].to_uppercase()
        );
    }
    String::new()
}

/// SHA-1 of the file's first audio stream decoded to 32-bit samples (Python `pcm_digest`).
pub fn pcm_digest(path: &str) -> Result<String, TagError> {
    use sha1::{Digest, Sha1};
    use std::io::Read;
    let mut child = probe::command(probe::tool("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i", path, "-map", "0:a:0", "-f", "s32le", "-acodec", "pcm_s32le", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| TagError(format!("FFmpeg could not be started: {e}.")))?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    if let Some(mut out) = child.stdout.take() {
        loop {
            match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => h.update(&buf[..n]),
            }
        }
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    if !ok {
        return Err(TagError("FFmpeg could not decode the file to compare its audio.".into()));
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn ffmpeg_copy(path: &str, changes: &Changes) -> Result<(), TagError> {
    let why = cannot_edit(path);
    if !why.is_empty() {
        return Err(TagError(why));
    }
    ffmpeg_replace(path, |tmp| ffmpeg_args(path, tmp, changes), "information")
}

/// Run FFmpeg with `make_args(temporary file)` and put the copy in the file's
/// place when it decodes to exactly the same samples (Python `_ffmpeg_replace`).
fn ffmpeg_replace(path: &str, make_args: impl FnOnce(&str) -> Vec<String>, what: &str) -> Result<(), TagError> {
    ffmpeg_replace_checked(path, make_args, what, |_| Ok(()))
}

/// `ffmpeg_replace()` that also asks `check(temporary file)` before the copy takes
/// the file's place (2.18: the ReplayGain scanner reads its tags back).
pub(crate) fn ffmpeg_replace_checked(
    path: &str,
    make_args: impl FnOnce(&str) -> Vec<String>,
    what: &str,
    check: impl FnOnce(&str) -> Result<(), TagError>,
) -> Result<(), TagError> {
    let ext = extension(&file_name(path));
    let folder = crate::paths::parent(&crate::paths::abspath(path));
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = Path::new(&folder)
        .join(format!(
            ".realhires-tags-{}-{}{ext}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
        .to_string_lossy()
        .into_owned();
    let res = (|| -> Result<(), TagError> {
        let out = probe::command(probe::tool("ffmpeg"))
            .args(make_args(&tmp))
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| TagError(format!("FFmpeg could not be started: {e}.")))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stderr).to_string();
            let last = text.trim().lines().last().map(str::to_string);
            let code = out.status.code().map(|c| format!("exit code {c}")).unwrap_or_else(|| "it was stopped".into());
            return Err(TagError(format!(
                "FFmpeg could not copy the file with the new {what}: {}.",
                last.unwrap_or(code)
            )));
        }
        if pcm_digest(&tmp)? != pcm_digest(path)? {
            return Err(TagError(
                "FFmpeg's copy did not have exactly the same audio as the original, so the file was left unchanged."
                    .into(),
            ));
        }
        check(&tmp)?;
        crate::keepfile::sync_path(Path::new(&tmp)).map_err(|e| TagError(e.to_string()))?;
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        crate::embed::rename_retrying(std::path::Path::new(&tmp), path).map_err(|e| TagError(e.to_string()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Write the (checked) changes into the file; returns "native" or "ffmpeg".
pub fn write_tags(path: &str, changes: &Changes) -> Result<&'static str, TagError> {
    if changes.is_empty() {
        return Ok("native");
    }
    let ext = ext_of(path);
    if NATIVE.contains(&ext.as_str()) {
        let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
        let new = match ext.as_str() {
            ".flac" => flac_with_tags(&data, changes),
            ".mp3" => mp3_with_tags(&data, changes),
            _ => ogg_with_tags(&data, changes),
        };
        let new = match new {
            Ok(n) => n,
            Err(_) if ext != ".flac" => {
                // ID3v2.2 or unsynchronised MP3 tags, Ogg FLAC or Speex...: FFmpeg copies the file
                ffmpeg_copy(path, changes)?;
                return Ok("ffmpeg");
            }
            Err(e) => return Err(e),
        };
        embed::replace_file(path, &new).map_err(|e| TagError(e.to_string()))?;
        return Ok("native");
    }
    // 2.38.1: MP4 and WAV files directly, so that every other tag stays; FFmpeg's copy (which
    // keeps only the tags FFmpeg knows) is for the files that cannot be written so
    if (crate::rgscan::MP4.contains(&ext.as_str()) || tagchunks::WAV.contains(&ext.as_str())) && write_chunks(path, &ext, changes).is_ok() {
        return Ok("native");
    }
    ffmpeg_copy(path, changes)?;
    Ok("ffmpeg")
}

/// The (checked) changes written into an MP4 or WAV file directly (`tagchunks`); an error, and
/// the file as it was, when that cannot be done or the copy does not hold what was written.
fn write_chunks(path: &str, ext: &str, changes: &Changes) -> Result<(), TagError> {
    let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
    let (new, holds): (Vec<u8>, Box<dyn Fn(&str) -> bool>) = if tagchunks::WAV.contains(&ext) {
        let (new, id3) = tagchunks::wav_with_tags(&data, changes)?;
        (new, Box::new(move |f| tagchunks::wav_holds(f, id3)))
    } else {
        (tagchunks::mp4_with_tags(&data, changes)?, Box::new(|_| true))
    };
    drop(data);
    crate::rgscan::replace_checked(path, &new, |copy| {
        let tags = probe::probe(copy).map_err(|e| TagError(e.to_string()))?.tags;
        let kept = changes.iter().filter(|(f, _)| holds(f)).all(|(f, wanted)| {
            if f == COMMENT { read_comment(copy) == *wanted } else { same_value(f, wanted, probe::tag(&tags, f).unwrap_or("")) }
        });
        if !kept {
            return Err(TagError("The copy does not give the new values back.".into()));
        }
        same_audio(copy, path)
    })
}

/// An error unless both files decode to exactly the same samples.
fn same_audio(copy: &str, path: &str) -> Result<(), TagError> {
    if pcm_digest(copy)? == pcm_digest(path)? {
        Ok(())
    } else {
        Err(TagError(crate::rgscan::AUDIO_CHANGED.into()))
    }
}

// ----------------------------------------------------------- saving songs ---

#[derive(Debug, Clone, PartialEq)]
pub struct TagOutcome {
    pub path: String,
    pub ok: bool,
    pub message: String,
    pub tags: Tags,
}

pub fn same_value(field: &str, wanted: &str, got: &str) -> bool {
    if field == "track" || field == "disc" {
        return split_number(wanted).0 == split_number(got).0;
    }
    clean_value(wanted) == clean_value(got)
}

fn join(words: &[String]) -> String {
    match words.len() {
        0 => String::new(),
        1 => words[0].clone(),
        n => format!("{} and {}", words[..n - 1].join(", "), words[n - 1]),
    }
}

/// "" when the file holds every change, else what its format could not keep.
pub fn kept_note(name: &str, changes: &Changes, tags: &Tags) -> String {
    let got = |f: &str| probe::tag(tags, f).unwrap_or("").to_string();
    let mut lost = vec![];
    let mut other = vec![];
    for f in FIELDS {
        let Some(wanted) = get(changes, f) else { continue };
        let g = got(f);
        if !wanted.is_empty() && g.is_empty() {
            lost.push(format!("the {}", label(f).to_lowercase()));
        }
        if !g.is_empty() && !same_value(f, wanted, &g) {
            other.push(format!("the {} reads “{g}”", label(f).to_lowercase()));
        }
    }
    let mut parts = vec![];
    if !lost.is_empty() {
        parts.push(format!("its format has no place for {}", join(&lost)));
    }
    if !other.is_empty() {
        parts.push(format!("{}, as far as its format allows", join(&other)));
    }
    if parts.is_empty() { String::new() } else { format!("{name} was saved, but {}.", parts.join("; ")) }
}

/// Write the changes into every file, keep their saved results and update the
/// library.  Never fails; one outcome per file.
pub fn save_tags(
    paths: &[String],
    changes: &Changes,
    cfg: Option<&Settings>,
    progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    let items: Vec<(String, Changes)> = paths.iter().map(|p| (p.clone(), changes.clone())).collect();
    save_tags_each(&items, cfg, progress)
}

/// `save_tags()` with changes of each file's own: (path, changes) (Python `save_tags_each`).
pub fn save_tags_each(
    items: &[(String, Changes)],
    cfg: Option<&Settings>,
    mut progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    let checked: Vec<(String, Result<Changes, TagError>)> =
        items.iter().map(|(p, c)| (p.clone(), check_changes(c))).collect();
    if checked.iter().all(|(_, c)| c.is_err()) {
        return checked
            .into_iter()
            .map(|(path, c)| TagOutcome { path, ok: false, message: c.err().map(|e| e.0).unwrap_or_default(), tags: vec![] })
            .collect();
    }
    let store = cfg.and_then(crate::store::open_store);
    let lib = crate::musiclib::Library::open(None).ok();
    let mut out = vec![];
    let n = checked.len();
    for (i, (path, changes)) in checked.iter().enumerate() {
        progress(i, n, path);
        let changes = match changes {
            Ok(c) => c,
            Err(e) => {
                out.push(TagOutcome { path: path.clone(), ok: false, message: e.0.clone(), tags: vec![] });
                continue;
            }
        };
        let name = file_name(path);
        let before = crate::store::stat(path).map_err(|e| TagError(e.to_string())).and_then(|st| {
            write_tags(path, changes)?;
            Ok(st)
        });
        let (size, mtime) = match before {
            Ok(st) => st,
            Err(e) => {
                out.push(TagOutcome {
                    path: path.clone(),
                    ok: false,
                    message: format!("Could not save the information of {name}: {e}"),
                    tags: vec![],
                });
                continue;
            }
        };
        let tags = probe::probe(path).map(|i| i.tags).unwrap_or_default();
        if let Some(st) = &store {
            st.retag_with(path, size, mtime, Some(&tags));
        }
        if let Some(lib) = &lib {
            lib.retag(path, size, mtime);
            lib.update_file(path);
        }
        out.push(TagOutcome { path: path.clone(), ok: true, message: kept_note(&name, changes, &tags), tags });
    }
    progress(n, n, "");
    out
}

// ---------------------------------------------- renaming and merging groups ---
// The Genres, Composers and Years pages rename a genre, composer or year in every
// song of it, and merge genres, through save_tags_each(): only the tag changes.

/// The tag field of a grouping ("genres" → "genre", "years" → "date").
pub fn group_field(kind: &str) -> &'static str {
    match kind {
        "genres" => "genre",
        "composers" => "composer",
        // 2.6 (1o): artists, album artists and albums are renamed and merged too
        "artists" => "artist",
        "album_artists" => "album_artist",
        "albums" => "album",
        _ => "date",
    }
}

/// "genre", "composer", "year", "artist", "album artist" or "album".
pub fn group_noun(kind: &str) -> &'static str {
    match kind {
        "genres" => "genre",
        "composers" => "composer",
        "artists" => "artist",
        "album_artists" => "album artist",
        "albums" => "album",
        _ => "year",
    }
}

/// The release date with its year replaced and the rest kept: "2001-05-03" with
/// 2004 gives "2004-05-03"; a date without a year ("", "May 2001") gives "2004".
pub fn renamed_date(old: &str, year: &str) -> String {
    let old = clean_value(old);
    if starts_with_year(&old) {
        format!("{year}{}", &old[4..])
    } else {
        year.to_string()
    }
}

/// The new name of a genre, composer or year, cleaned (Python `check_group_name`).
pub fn check_group_name(kind: &str, name: &str) -> Result<String, TagError> {
    let name = clean_value(name);
    let noun = group_noun(kind);
    if name.is_empty() {
        return Err(TagError(if kind == "years" { "Write the year, such as 2004.".into() } else { format!("Give the {noun} a name.") }));
    }
    if kind == "years" && !(name.len() == 4 && digits(&name)) {
        return Err(TagError("Write the year as four digits, such as 2004.".into()));
    }
    if name.chars().count() > MAX_VALUE {
        return Err(TagError(format!(
            "The {noun} is too long: at most {} characters fit.",
            crate::stats::thousands(MAX_VALUE as i64)
        )));
    }
    Ok(name)
}

/// What a song whose tags are `tags` gets when its genre, composer or year becomes `name`.
pub fn group_changes(kind: &str, name: &str, tags: &Tags) -> Changes {
    if kind == "years" {
        let old = tags.iter().find(|(k, _)| k == "date").map(|(_, v)| v.as_str()).unwrap_or("");
        return vec![("date".into(), renamed_date(old, name))];
    }
    vec![(group_field(kind).into(), name.to_string())]
}

/// Give every song in `paths` the genre, composer or year `name` (a year replaces
/// only the year of each song's release date).  Never fails; one outcome per file.
pub fn rename_group(
    kind: &str,
    paths: &[String],
    name: &str,
    cfg: Option<&Settings>,
    progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    let name = match check_group_name(kind, name) {
        Ok(n) => n,
        Err(e) => {
            return paths.iter().map(|p| TagOutcome { path: p.clone(), ok: false, message: e.0.clone(), tags: vec![] }).collect()
        }
    };
    let items: Vec<(String, Changes)> = paths
        .iter()
        .map(|p| {
            let tags = if kind == "years" { probe::probe(p).map(|i| i.tags).unwrap_or_default() } else { vec![] };
            (p.clone(), group_changes(kind, &name, &tags))
        })
        .collect();
    save_tags_each(&items, cfg, progress)
}

/// Give each song of `items` (path, its new genre field) that genre field: renaming or
/// merging a genre inside a field of several changes only that genre (2.6, 1d;
/// `musiclib::renamed_genres()` makes the fields).  Never fails; one outcome per file.
pub fn rename_genres(items: &[(String, String)], cfg: Option<&Settings>, progress: impl FnMut(usize, usize, &str)) -> Vec<TagOutcome> {
    rename_fields("genres", items, cfg, progress)
}

/// As `rename_genres()`, for the genre or (2.9.1) the composer field of each song: renaming
/// or merging a composer inside a field of several changes only that composer
/// (`musiclib::renamed_artists()` makes the fields).  Never fails; one outcome per file.
pub fn rename_fields(
    kind: &str,
    items: &[(String, String)],
    cfg: Option<&Settings>,
    progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    let mut bad = vec![];
    let mut good: Vec<(String, Changes)> = vec![];
    for (path, value) in items {
        match check_group_name(kind, value) {
            Ok(v) => good.push((path.clone(), vec![(group_field(kind).into(), v)])),
            Err(e) => bad.push(TagOutcome { path: path.clone(), ok: false, message: e.0, tags: vec![] }),
        }
    }
    let mut out = save_tags_each(&good, cfg, progress);
    out.extend(bad);
    out
}

/// (headline, sentences) for the editor after saving.
pub fn save_summary(outcomes: &[TagOutcome]) -> (String, Vec<String>) {
    let ok: Vec<&TagOutcome> = outcomes.iter().filter(|o| o.ok).collect();
    let bad: Vec<&TagOutcome> = outcomes.iter().filter(|o| !o.ok).collect();
    let n = ok.len();
    let head = if !ok.is_empty() && bad.is_empty() {
        format!("Saved the information of {} song{}.", crate::stats::thousands(n as i64), if n != 1 { "s" } else { "" })
    } else if !ok.is_empty() {
        format!(
            "Saved {} of {} songs.",
            crate::stats::thousands(n as i64),
            crate::stats::thousands(outcomes.len() as i64)
        )
    } else {
        "Nothing was saved.".to_string()
    };
    let mut lines: Vec<String> = vec![];
    for o in ok.iter().chain(bad.iter()) {
        if !o.message.is_empty() && !lines.contains(&o.message) {
            lines.push(o.message.clone());
        }
    }
    (head, lines)
}

// -------------------------------------------------------------- the cover ---
// The Cover window (2.1, docs/player-spec.md "Inspecting and changing a
// cover"), as Python `tagedit.py` writes it: a FLAC PICTURE block, an ID3v2
// APIC frame or an Ogg METADATA_BLOCK_PICTURE comment of type 3 (front cover)
// at the place of the file's first picture, the earlier covers (types 3 and 0,
// "Other") removed and other pictures kept; M4A and AIFF through FFmpeg's
// stream copy as an attached picture, kept only when the copy decodes to the
// same samples.  `python_covers_embed.json` holds Python's bytes.

pub const FRONT_COVER: u32 = 3;
/// replaced and removed: the front cover, and "Other", which iTunes and FFmpeg write for a cover
pub const COVER_TYPES: [i64; 2] = [3, 0];
pub const MAX_PICTURE: usize = 16_000_000;
pub const PICTURE_FFMPEG: [&str; 7] = [".m4a", ".m4b", ".mp4", ".alac", ".aif", ".aiff", ".aifc"];
pub const NO_PICTURE: [&str; 12] =
    [".wav", ".wave", ".w64", ".rf64", ".caf", ".au", ".snd", ".aac", ".adts", ".ac3", ".dts", ".amr"];
pub const MBP: &str = "METADATA_BLOCK_PICTURE";
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The picture's `PictureInfo`, or why it cannot be a cover (Python `check_picture`).
pub fn check_picture(image: &[u8], mime: &str) -> Result<crate::covers::PictureInfo, TagError> {
    let mut m = mime.trim().to_lowercase();
    if m == "image/jpg" {
        m = "image/jpeg".into();
    }
    if !m.is_empty() && m != "image/jpeg" && m != "image/png" {
        return Err(TagError("Only JPEG and PNG pictures can be used as a cover.".into()));
    }
    if image.len() > MAX_PICTURE {
        return Err(TagError(format!(
            "The picture is too large: a cover can have at most {} MB.",
            MAX_PICTURE / 1_000_000
        )));
    }
    crate::covers::image_info(image)
        .ok_or_else(|| TagError("The picture is not a JPEG or PNG image that could be read.".into()))
}

/// The FLAC picture structure of a front cover (Python `flac_picture`).
pub fn flac_picture(image: &[u8]) -> Result<Vec<u8>, TagError> {
    let info = check_picture(image, "")?;
    let mut out = FRONT_COVER.to_be_bytes().to_vec();
    out.extend_from_slice(&(info.mime.len() as u32).to_be_bytes());
    out.extend_from_slice(info.mime.as_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    for v in [info.width, info.height, info.depth, info.colors, image.len() as u32] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out.extend_from_slice(image);
    Ok(out)
}

/// The items without the covers, with `new` (unless None) at the place of the
/// first picture or else at the end; and how many covers were left out.
fn put_picture<T>(items: Vec<T>, is_picture: impl Fn(&T) -> bool, is_cover: impl Fn(&T) -> bool, new: Option<T>) -> (Vec<T>, usize) {
    let mut out = Vec::with_capacity(items.len() + 1);
    let mut new = new;
    let mut removed = 0;
    for it in items {
        if is_picture(&it) {
            if let Some(n) = new.take() {
                out.push(n);
            }
            if is_cover(&it) {
                removed += 1;
                continue;
            }
        }
        out.push(it);
    }
    if let Some(n) = new {
        out.push(n);
    }
    (out, removed)
}

/// The picture type of a FLAC picture structure (-1 when it is too short).
pub fn picture_type(structure: &[u8]) -> i64 {
    match structure.get(..4) {
        Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64,
        None => -1,
    }
}

/// The FLAC file with `image` as its front cover, or without its covers when
/// `image` is None; and how many covers were replaced or removed.
pub fn flac_with_cover(data: &[u8], image: Option<&[u8]>) -> Result<(Vec<u8>, usize), TagError> {
    let new = match image {
        Some(img) => Some((6u8, flac_picture(img)?)),
        None => None,
    };
    let mut removed = 0;
    let out = embed::flac_rewrite_blocks(
        data,
        |blocks| {
            let (out, n) = put_picture(blocks, |b| b.0 == 6, |b| COVER_TYPES.contains(&picture_type(&b.1)), new);
            removed = n;
            Ok(out)
        },
        "The picture is too large for a FLAC file.",
    )?;
    Ok((out, removed))
}

/// An ID3v2.3/2.4 APIC frame's body: Latin-1, the MIME type, type 3, no description.
pub fn apic_body(image: &[u8]) -> Result<Vec<u8>, TagError> {
    let info = check_picture(image, "")?;
    let mut out = vec![0u8];
    out.extend_from_slice(info.mime.as_bytes());
    out.extend_from_slice(&[0, FRONT_COVER as u8, 0]);
    out.extend_from_slice(image);
    Ok(out)
}

/// The picture type of an APIC frame (-1 when its body cannot be read).
pub fn apic_type(major: u8, flags: &[u8], body: &[u8]) -> i64 {
    if flags.len() > 1 && flags[1] & (if major == 3 { 0xE0 } else { 0x4F }) != 0 {
        return -1;
    }
    match body.iter().skip(1).position(|b| *b == 0).map(|i| i + 1) {
        Some(i) if i + 1 < body.len() => body[i + 1] as i64,
        _ => -1,
    }
}

/// The MP3 file with `image` as its front cover (APIC), or without its covers
/// when `image` is None; and how many covers were replaced or removed.
pub fn mp3_with_cover(data: &[u8], image: Option<&[u8]>) -> Result<(Vec<u8>, usize), TagError> {
    let new: Option<Frame> = match image {
        Some(img) => Some((*b"APIC", [0, 0], apic_body(img)?)),
        None => None,
    };
    let mut removed = 0;
    let out = embed::mp3_rewrite(
        data,
        |major, frames| {
            let (out, n) = put_picture(
                frames,
                |f| &f.0 == b"APIC",
                |f| COVER_TYPES.contains(&apic_type(major, &f.1, &f.2)),
                new,
            );
            removed = n;
            out
        },
        "The picture is too large for an ID3 tag.",
    )?;
    Ok((out, removed))
}

/// Standard base64 with padding (Python `base64.b64encode`).
pub fn b64encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The picture type of a METADATA_BLOCK_PICTURE comment, from the first eight
/// base64 characters of its value (-1 when they cannot be read).
pub fn mbp_type(comment: &[u8]) -> i64 {
    let value = match comment.iter().position(|b| *b == b'=') {
        Some(i) => &comment[i + 1..],
        None => &[][..],
    };
    if value.len() < 8 {
        return -1;
    }
    let mut n: u64 = 0;
    for c in &value[..8] {
        let Some(v) = B64.iter().position(|x| x == c) else { return -1 };
        n = (n << 6) | v as u64;
    }
    (n >> 16) as i64
}

/// The Ogg Vorbis or Opus file with `image` as its front cover (a
/// METADATA_BLOCK_PICTURE comment), or without its covers when `image` is None.
pub fn ogg_with_cover(data: &[u8], image: Option<&[u8]>) -> Result<(Vec<u8>, usize), TagError> {
    let new = match image {
        Some(img) => Some(format!("{MBP}={}", b64encode(&flac_picture(img)?)).into_bytes()),
        None => None,
    };
    let mut removed = 0;
    let out = ogg_rewrite(data, |comments| {
        let (out, n) = put_picture(comments, |c| comment_key(c) == MBP, |c| COVER_TYPES.contains(&mbp_type(c)), new);
        removed = n;
        out
    })?;
    Ok((out, removed))
}

/// Whether a video stream FFmpeg shows is a cover (Python `cover_stream`).
pub fn cover_stream(attached_pic: bool, comment: &str) -> bool {
    attached_pic && matches!(clean_value(comment).to_lowercase().as_str(), "" | "other" | "cover (front)")
}

/// (index, `cover_stream()`) of every video stream in the file, by ffprobe.
pub fn picture_streams(path: &str) -> Result<Vec<(i64, bool)>, TagError> {
    let failed = || TagError("FFmpeg could not read the file's streams.".into());
    let out = probe::command(probe::tool("ffprobe"))
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=index,codec_type:stream_disposition=attached_pic:stream_tags=comment",
            "-of",
            "json",
            path,
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|_| failed())?;
    if !out.status.success() {
        return Err(failed());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let doc = crate::json::parse(if text.trim().is_empty() { "{}" } else { &text }).map_err(|_| failed())?;
    let mut streams = vec![];
    for st in doc.get("streams").and_then(|s| s.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
        if st.get("codec_type").and_then(|v| v.as_str()) != Some("video") {
            continue;
        }
        let attached = st.get("disposition").and_then(|d| d.get("attached_pic")).and_then(|v| v.as_i64()) == Some(1);
        let comment = st
            .get("tags")
            .and_then(|t| t.as_object())
            .and_then(|o| o.iter().find(|(k, _)| k.to_lowercase() == "comment"))
            .and_then(|(_, v)| v.as_str())
            .unwrap_or("");
        let index = st.get("index").and_then(|v| v.as_i64()).unwrap_or(0);
        streams.push((index, cover_stream(attached, comment)));
    }
    Ok(streams)
}

/// The arguments (after the program) that copy `src` to `dst` with the picture
/// file `image` as its front cover, or without its covers when `image` is None
/// (Python `ffmpeg_cover_args`).
pub fn ffmpeg_cover_args(src: &str, image: Option<&str>, dst: &str, streams: &[(i64, bool)]) -> Vec<String> {
    let mut args: Vec<String> = ["-v", "error", "-nostdin", "-y", "-i", src].iter().map(|s| s.to_string()).collect();
    match image {
        Some(img) => {
            args.extend(["-i", img, "-map", "0", "-map", "-0:v?", "-map", "1"].iter().map(|s| s.to_string()));
            for (i, cover) in streams {
                if !cover {
                    args.extend(["-map".to_string(), format!("0:{i}")]);
                }
            }
        }
        None => {
            args.extend(["-map".to_string(), "0".to_string()]);
            for (i, cover) in streams {
                if *cover {
                    args.extend(["-map".to_string(), format!("-0:{i}")]);
                }
            }
        }
    }
    args.extend(
        ["-c", "copy", "-map_metadata", "0", "-map_chapters", "0", "-fflags", "+bitexact"].iter().map(|s| s.to_string()),
    );
    if image.is_some() {
        args.extend(
            ["-disposition:v:0", "attached_pic", "-metadata:s:v:0", "comment=Cover (front)"].iter().map(|s| s.to_string()),
        );
    }
    if ID3_CHUNK.contains(&ext_of(src).as_str()) {
        args.extend(["-write_id3v2".to_string(), "1".to_string()]);
    }
    args.push(dst.into());
    args
}

/// Why the cover of this file cannot be changed, or "" (Python `cannot_hold_cover`).
pub fn cannot_hold_cover(path: &str) -> String {
    let ext = ext_of(path);
    let name = if ext.len() > 1 { ext[1..].to_uppercase() } else { "These".to_string() };
    let e = ext.as_str();
    if NO_MUXER.contains(&e) {
        format!("The cover of {name} files cannot be changed here, because FFmpeg can read them but not write them.")
    } else if NO_PICTURE.contains(&e) {
        format!("{name} files have no place for a cover picture, so they were left as they are.")
    } else if !NATIVE.contains(&e) && !PICTURE_FFMPEG.contains(&e) {
        format!("The cover of {name} files cannot be changed here, because FFmpeg cannot write pictures into them.")
    } else {
        String::new()
    }
}

fn ffmpeg_cover(path: &str, image: Option<&[u8]>) -> Result<&'static str, TagError> {
    let streams = picture_streams(path)?;
    if image.is_none() && !streams.iter().any(|(_, c)| *c) {
        return Ok("none");
    }
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let picture = image.map(|img| {
        let ext = if crate::covers::image_format(img) == "PNG" { "png" } else { "jpg" };
        std::env::temp_dir()
            .join(format!(
                "realhires-cover-{}-{}.{ext}",
                std::process::id(),
                N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
            .to_string_lossy()
            .into_owned()
    });
    let res = (|| {
        if let (Some(p), Some(img)) = (&picture, image) {
            std::fs::write(p, img).map_err(|e| TagError(e.to_string()))?;
        }
        ffmpeg_replace(path, |tmp| ffmpeg_cover_args(path, picture.as_deref(), tmp, &streams), "cover")
    })();
    if let Some(p) = &picture {
        let _ = std::fs::remove_file(p);
    }
    res.map(|_| "ffmpeg")
}

/// Make `image` the file's front cover, or remove its covers when it is None;
/// "native", "ffmpeg", or "none" when there was no cover to remove (Python
/// `write_cover`).
pub fn write_cover(path: &str, image: Option<&[u8]>) -> Result<&'static str, TagError> {
    let why = cannot_hold_cover(path);
    if !why.is_empty() {
        return Err(TagError(why));
    }
    if let Some(img) = image {
        check_picture(img, "")?;
    }
    let ext = ext_of(path);
    if NATIVE.contains(&ext.as_str()) {
        let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
        let res = match ext.as_str() {
            ".flac" => flac_with_cover(&data, image),
            ".mp3" => mp3_with_cover(&data, image),
            _ => ogg_with_cover(&data, image),
        };
        let (new, n) = match res {
            Ok(r) => r,
            // ID3v2.2 or unsynchronised tags: FFmpeg copies the file
            Err(_) if ext == ".mp3" => return ffmpeg_cover(path, image),
            Err(e) => return Err(e),
        };
        if image.is_none() && n == 0 {
            return Ok("none");
        }
        embed::replace_file(path, &new).map_err(|e| TagError(e.to_string()))?;
        return Ok("native");
    }
    if crate::rgscan::MP4.contains(&ext.as_str()) {
        if let Ok(how) = mp4_cover(path, image) {
            return Ok(how); // 2.38.1: directly, so that every other tag stays
        }
    }
    ffmpeg_cover(path, image)
}

/// The cover of an MP4 file written directly (`tagchunks`); an error, and the file as it was,
/// when that cannot be done.
fn mp4_cover(path: &str, image: Option<&[u8]>) -> Result<&'static str, TagError> {
    let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
    let (new, had) = tagchunks::mp4_with_cover(&data, image)?;
    if image.is_none() && !had {
        // (a cover FFmpeg finds elsewhere in the file is left to it)
        return if picture_streams(path)?.iter().any(|(_, cover)| *cover) { Err(TagError(String::new())) } else { Ok("none") };
    }
    drop(data);
    crate::rgscan::replace_checked(path, &new, |copy| {
        if picture_streams(copy)?.iter().any(|(_, cover)| *cover) != image.is_some() {
            return Err(TagError("The copy does not give the cover back.".into()));
        }
        same_audio(copy, path)
    })?;
    Ok("native")
}

fn cover_files(
    paths: &[String],
    image: Option<&[u8]>,
    cfg: Option<&Settings>,
    mut progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    let verb = if image.is_none() { "remove" } else { "change" };
    let store = cfg.and_then(crate::store::open_store);
    let lib = crate::musiclib::Library::open(None).ok();
    let mut out = vec![];
    for (i, path) in paths.iter().enumerate() {
        progress(i, paths.len(), path);
        let name = file_name(path);
        let fail = |message: String| TagOutcome { path: path.clone(), ok: false, message, tags: vec![] };
        let why = cannot_hold_cover(path);
        if !why.is_empty() {
            out.push(fail(why));
            continue;
        }
        let done = crate::store::stat(path).map_err(|e| TagError(e.to_string())).and_then(|st| Ok((st, write_cover(path, image)?)));
        let ((size, mtime), how) = match done {
            Ok(d) => d,
            Err(e) => {
                out.push(fail(format!("Could not {verb} the cover of {name}: {e}")));
                continue;
            }
        };
        if how == "none" {
            out.push(TagOutcome { path: path.clone(), ok: true, message: format!("{name} had no cover inside."), tags: vec![] });
            continue;
        }
        let tags = probe::probe(path).map(|i| i.tags).unwrap_or_default();
        if let Some(st) = &store {
            st.retag_with(path, size, mtime, Some(&tags));
        }
        if let Some(lib) = &lib {
            lib.retag(path, size, mtime);
            lib.update_file(path);
        }
        out.push(TagOutcome { path: path.clone(), ok: true, message: String::new(), tags });
    }
    progress(paths.len(), paths.len(), "");
    out
}

/// Make the JPEG or PNG `image` the front cover of every file, keep their saved
/// results and update the library (Python `set_cover`).  Never fails; one
/// outcome per file.
pub fn set_cover(
    paths: &[String],
    image: &[u8],
    mime: &str,
    cfg: Option<&Settings>,
    progress: impl FnMut(usize, usize, &str),
) -> Vec<TagOutcome> {
    if let Err(e) = check_picture(image, mime) {
        return paths.iter().map(|p| TagOutcome { path: p.clone(), ok: false, message: e.0.clone(), tags: vec![] }).collect();
    }
    cover_files(paths, Some(image), cfg, progress)
}

/// Remove the covers inside every file (Python `remove_cover`; ok with a
/// message: the file had no cover inside and was not touched).
pub fn remove_cover(paths: &[String], cfg: Option<&Settings>, progress: impl FnMut(usize, usize, &str)) -> Vec<TagOutcome> {
    cover_files(paths, None, cfg, progress)
}

/// (headline, sentences) for the Cover window (Python `cover_summary`).
pub fn cover_summary(outcomes: &[TagOutcome], removing: bool, notes: &[String]) -> (String, Vec<String>) {
    use crate::stats::thousands;
    let changed = outcomes.iter().filter(|o| o.ok && o.message.is_empty()).count();
    let empty: Vec<&TagOutcome> = outcomes.iter().filter(|o| o.ok && !o.message.is_empty()).collect();
    let bad: Vec<&TagOutcome> = outcomes.iter().filter(|o| !o.ok).collect();
    let (n, total) = (changed, outcomes.len());
    let s = if n != 1 { "s" } else { "" };
    let head = if removing {
        if n > 0 && n == total {
            format!("Removed the cover from {} song{s}.", thousands(n as i64))
        } else if n > 0 {
            format!("Removed the cover from {} of {} songs.", thousands(n as i64), thousands(total as i64))
        } else if !empty.is_empty() && bad.is_empty() {
            if total == 1 { "The song had no cover inside.".into() } else { "None of the songs had a cover inside.".into() }
        } else {
            "No cover was removed.".into()
        }
    } else if n > 0 && n == total {
        format!("Changed the cover of {} song{s}.", thousands(n as i64))
    } else if n > 0 {
        format!("Changed the cover of {} of {} songs.", thousands(n as i64), thousands(total as i64))
    } else {
        "No song was changed.".into()
    };
    let mut lines: Vec<String> = vec![];
    if !empty.is_empty() && (n > 0 || !bad.is_empty()) {
        lines.push(if empty.len() == 1 {
            empty[0].message.clone()
        } else {
            format!("{} of the songs had no cover inside.", thousands(empty.len() as i64))
        });
    }
    for o in bad {
        if !lines.contains(&o.message) {
            lines.push(o.message.clone());
        }
    }
    for note in notes {
        if !note.is_empty() && !lines.contains(note) {
            lines.push(note.clone());
        }
    }
    (head, lines)
}

pub fn folder_saved_note(path: &str) -> String {
    format!("The picture was also saved as {} in the album's folder.", file_name(path))
}

pub fn folder_failed_note(path: &str, error: &str) -> String {
    format!("Could not save {} in the album's folder: {error}", file_name(path))
}

pub fn folder_kept_note(path: &str) -> String {
    format!(
        "{} in the album's folder was not deleted; it is shown for the songs that have no cover inside.",
        file_name(path)
    )
}

// ------------------------------------- Properties: searching the web (2.3) ---
// Every field of the Properties window has a Search button: it opens the browser
// at a Google search for the field (`web_search_url()`), and the window then fills
// in the first text copied within `WATCH_SECONDS` (`clipboard_value()`), until Save.

pub const WEB_SEARCH_URL: &str = "https://www.google.com/search";
/// How long the window watches the clipboard after a Search.
pub const WATCH_SECONDS: u64 = 120;
/// How often it looks.
pub const WATCH_POLL_MS: u64 = 500;

/// The field's name in a web search, in lower case ("composer", "release
/// date", "track number"…), or in Japanese (as the window's labels, with 番号
/// for the track and disc numbers) when `language` is Japanese (a code or the
/// setting's value).  Python `search_name`.
pub fn search_name(field: &str, language: &str) -> String {
    let ja = crate::i18n::code_of(language) == "ja";
    let name = match (field, ja) {
        ("title", false) => "title",
        ("artist", false) => "artist",
        ("album", false) => "album",
        ("album_artist", false) => "album artist",
        ("genre", false) => "genre",
        ("date", false) => "release date",
        ("track", false) => "track number",
        ("disc", false) => "disc number",
        ("composer", false) => "composer",
        ("title", true) => "タイトル",
        ("artist", true) => "アーティスト",
        ("album", true) => "アルバム",
        ("album_artist", true) => "アルバムアーティスト",
        ("genre", true) => "ジャンル",
        ("date", true) => "リリース日",
        ("track", true) => "トラック番号",
        ("disc", true) => "ディスク番号",
        ("composer", true) => "作曲者",
        _ => return field.replace('_', " "),
    };
    name.to_string()
}

/// A value to put in double quotes: one line, without double quotes of its own.
fn unquoted(value: &str) -> String {
    clean_value(&clean_value(value).replace('"', ""))
}

/// What the Search button of `field` looks for.  `values` holds the window's
/// title, artist, album and album artist ("" when unknown): with a title (one
/// song) `"<title>" <artist> <field>`, else (several songs, Album Properties)
/// `"<album>" <album artist> <field>`; the artist and the album artist stand in
/// for each other, and unknown parts are left out.  Python `web_search_query`.
pub fn web_search_query(field: &str, values: &[(&str, &str)], language: &str) -> String {
    let get = |key: &str| values.iter().find(|(k, _)| *k == key).map(|(_, v)| *v).unwrap_or("");
    let either = |a: &str, b: &str| {
        let a = clean_value(get(a));
        if a.is_empty() { clean_value(get(b)) } else { a }
    };
    let title = unquoted(get("title"));
    let mut parts = if !title.is_empty() {
        vec![format!("\"{title}\""), either("artist", "album_artist")]
    } else {
        let album = unquoted(get("album"));
        vec![if album.is_empty() { String::new() } else { format!("\"{album}\"") }, either("album_artist", "artist")]
    };
    parts.push(search_name(field, language));
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The Google search the Search button of `field` opens (`web_search_query()`).
pub fn web_search_url(field: &str, values: &[(&str, &str)], language: &str) -> String {
    let q = web_search_query(field, values, language);
    format!("{WEB_SEARCH_URL}?{}", crate::lyrics::urlencode(&[("q".into(), q)]))
}

// ------------------------------------------ Watch Music Video (2.6, 1q) ---
// Now Playing's button beside the title and the song menus' Watch Music Video open
// a YouTube search for the song in the browser (`music_video_url()`), as the
// Search buttons above open Google.  Built in the Rust app only (2026-12-03).

/// YouTube's search page.
pub const VIDEO_SEARCH_URL: &str = "https://www.youtube.com/results";

/// The words Watch Music Video adds at the end of its search (2.6, 1af), so YouTube
/// finds the song's video rather than audio uploads and covers; English in every
/// language, as YouTube's own titles use them.
pub const MUSIC_VIDEO_WORDS: &str = "music video";

/// What Watch Music Video looks for: "<artist> <title> music video" (2.6, 1af), where the artist is the one
/// the app shows for the song (its artist, else its album artist; several artists
/// stored as "A; B" are joined as "A, B", as the lyrics search sends them); the title
/// alone (with "music video") for a song without either; "" for a song without a
/// title (the button and the menu entry are greyed out then).
pub fn music_video_query(artist: &str, album_artist: &str, title: &str) -> String {
    let title = clean_value(title);
    if title.is_empty() {
        return String::new();
    }
    let names = |field: &str| {
        field.split(';').map(clean_value).filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", ")
    };
    let who = names(artist);
    let who = if who.is_empty() { names(album_artist) } else { who };
    if who.is_empty() { format!("{title} {MUSIC_VIDEO_WORDS}") } else { format!("{who} {title} {MUSIC_VIDEO_WORDS}") }
}

/// The YouTube search Watch Music Video opens,
/// `https://www.youtube.com/results?search_query=<artist> <title> music video` with the words
/// URL-encoded as the Search buttons' (`web_search_url()`); None without a title.
pub fn music_video_url(artist: &str, album_artist: &str, title: &str) -> Option<String> {
    let q = music_video_query(artist, album_artist, title);
    (!q.is_empty()).then(|| format!("{VIDEO_SEARCH_URL}?{}", crate::lyrics::urlencode(&[("search_query".into(), q)])))
}

/// The line breaks of Python's `str.splitlines()`.
fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// What a text copied to the clipboard puts into a field: its first line that
/// is not empty, as one line (`clean_value()`), cut to `MAX_VALUE` characters;
/// "" for none.  Python `clipboard_value`.
pub fn clipboard_value(text: &str) -> String {
    for line in text.split(is_line_break) {
        let value = clean_value(line);
        if !value.is_empty() {
            let cut: String = value.chars().take(MAX_VALUE).collect();
            return clean_value(&cut);
        }
    }
    String::new()
}

#[cfg(test)]
mod music_video_tests {
    //! Watch Music Video (2.6, 1q): the YouTube search for a song.
    use super::*;

    const YT: &str = "https://www.youtube.com/results?search_query=";

    #[test]
    fn music_video_26_artist_and_title_url_encoded() {
        assert_eq!(music_video_query("Simon & Garfunkel", "", "The Boxer"), "Simon & Garfunkel The Boxer music video");
        assert_eq!(music_video_url("Simon & Garfunkel", "", "The Boxer").unwrap(), format!("{YT}Simon+%26+Garfunkel+The+Boxer+music+video"));
        // "#", "%" and "+" are encoded, so they stay part of the words
        assert_eq!(music_video_url("Prince", "", "#1 Hit 100%").unwrap(), format!("{YT}Prince+%231+Hit+100%25+music+video"));
        assert_eq!(music_video_url("A+B", "", "C/D?").unwrap(), format!("{YT}A%2BB+C%2FD%3F+music+video"));
        // Japanese: UTF-8, every byte encoded; a space is "+"
        assert_eq!(music_video_url("米津玄師", "", "Lemon").unwrap(), format!("{YT}%E7%B1%B3%E6%B4%A5%E7%8E%84%E5%B8%AB+Lemon+music+video"));
        assert_eq!(
            music_video_url("ヨルシカ", "", "夜行").unwrap(),
            format!("{YT}%E3%83%A8%E3%83%AB%E3%82%B7%E3%82%AB+%E5%A4%9C%E8%A1%8C+music+video")
        );
        // "music video" at the end (2.6, 1af), English in every language
        assert_eq!(MUSIC_VIDEO_WORDS, "music video");
        assert!(music_video_url("a", "", "b").unwrap().ends_with("a+b+music+video"));
        // the address the spec names, and Properties' encoding (`lyrics::urlencode()`)
        assert!(music_video_url("a", "", "b").unwrap().starts_with("https://www.youtube.com/results?search_query="));
    }

    #[test]
    fn music_video_26_without_an_artist_or_a_title() {
        // the artist the app shows: the album artist stands in for a missing artist
        assert_eq!(music_video_query("", "Various Artists", "Theme"), "Various Artists Theme music video");
        assert_eq!(music_video_query("Solo", "Band", "Song"), "Solo Song music video");
        // without either, the title alone
        assert_eq!(music_video_query("", "", "Theme"), "Theme music video");
        assert_eq!(music_video_url("  ", "", "Theme").unwrap(), format!("{YT}Theme+music+video"));
        // without a title: nothing to look for
        assert_eq!(music_video_query("Artist", "Band", ""), "");
        assert_eq!(music_video_url("Artist", "Band", " \t "), None);
        // one line, single spaces; several artists joined as the lyrics search joins them
        assert_eq!(music_video_query(" The  Band\n", "", "  Long\tSong "), "The Band Long Song music video");
        assert_eq!(music_video_query("A; B ;;C", "", "Duet"), "A, B, C Duet music video");
        assert_eq!(music_video_url("Earth, Wind & Fire", "", "September").unwrap(), format!("{YT}Earth%2C+Wind+%26+Fire+September+music+video"));
    }
}

#[cfg(test)]
mod comment_tests {
    use super::*;

    /// APK 1.1: only the plain comment is replaced; COMM frames other programs keep their
    /// data in (iTunNORM, iTunSMPB…) stay.
    #[test]
    fn only_the_plain_comment_frame_is_the_comment() {
        for major in [3u8, 4] {
            let plain = comment_frame("Remastered", major);
            assert!(is_plain_comment(&plain), "ID3v2.{major}");
            assert_eq!(&plain.2[1..4], b"eng");
            let (e, desc, term) = embed::enc("iTunNORM", major);
            let mut body = vec![e];
            body.extend_from_slice(b"eng");
            body.extend_from_slice(&desc);
            body.extend_from_slice(term);
            body.extend_from_slice(&embed::enc(" 0000", major).1);
            assert!(!is_plain_comment(&(*b"COMM", [0, 0], body)), "ID3v2.{major}");
        }
        assert!(is_plain_comment(&(*b"COMM", [0, 0], b"\x00XXX\x00text".to_vec())));
        assert!(is_plain_comment(&(*b"COMM", [0, 0], b"\x01eng\x00\x00\xff\xfet\x00".to_vec())));
        assert!(!is_plain_comment(&(*b"TCOM", [0, 0], b"\x00\x00".to_vec())));
        let checked = check_changes(&vec![(COMMENT.to_string(), "  A   new\nline ".to_string())]).unwrap();
        assert_eq!(checked, vec![(COMMENT.to_string(), "A new line".to_string())]);
        assert_eq!(label(COMMENT), "Comment");
        assert!(is_comment_key("comment") && is_comment_key("COMMENT") && is_comment_key("comment-eng") && is_comment_key(" Comment-jpn "));
        assert!(!is_comment_key("comment-x") && !is_comment_key("comments") && !is_comment_key("iTunNORM") && !is_comment_key("comment-e1g"));
    }
}
