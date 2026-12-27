//! 2.38.1: the tags and the cover of MP4 files (M4A, M4B, ALAC) and the tags of WAV files,
//! written directly.  FFmpeg's copy, used before, keeps only the tags FFmpeg knows, so editing
//! a title took the ReplayGain values and every other tag of the file's own away.  Here only
//! the items of the changed fields are replaced: in MP4 the iTunes items of
//! `moov/udta/meta/ilst` (`rgscan`'s atoms), in WAV the entries of the LIST INFO chunk and, in
//! a file that has one, the ID3v2 tag of its "id3 " chunk.  Everything else stays byte for
//! byte, the copy must decode to the same samples and give the new values back
//! (`tagedit::write_tags()`), and a file these functions cannot read is left to FFmpeg.

use crate::rgscan::{self, Item};
use crate::tagedit::{self, get, Changes, TagError, COMMENT, WRITABLE};

/// WAV files written directly.
pub const WAV: [&str; 2] = [".wav", ".wave"];

// -------------------------------------------------------------------- MP4 ---

/// The iTunes items of a field: the one written first, then others that hold the same.
fn mp4_kinds(field: &str) -> &'static [&'static [u8; 4]] {
    match field {
        "title" => &[b"\xA9nam"],
        "artist" => &[b"\xA9ART"],
        "album" => &[b"\xA9alb"],
        "album_artist" => &[b"aART"],
        "genre" => &[b"\xA9gen", b"gnre"], // "gnre": a number of ID3v1's list
        "date" => &[b"\xA9day"],
        "track" => &[b"trkn"],
        "disc" => &[b"disk"],
        COMMENT => &[b"\xA9cmt"],
        _ => &[b"\xA9wrt"],
    }
}

/// A "data" atom: the kind of its value (1 text, 0 numbers, 13 JPEG, 14 PNG), no language.
fn data_atom(kind: u32, value: &[u8]) -> Result<Vec<u8>, TagError> {
    let mut b = kind.to_be_bytes().to_vec();
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(value);
    rgscan::atom(b"data", &b)
}

/// The item of a (checked) value that is not empty.
fn mp4_item(field: &str, value: &str) -> Result<Item, TagError> {
    let kind = mp4_kinds(field)[0];
    let data = if field == "track" || field == "disc" {
        let (number, total) = tagedit::split_number(value);
        let n = |s: &str| if s.is_empty() { Ok(0u16) } else { s.parse().map_err(|_| TagError("The number is too large.".into())) };
        let mut b = vec![0, 0];
        b.extend_from_slice(&n(&number)?.to_be_bytes());
        b.extend_from_slice(&n(&total)?.to_be_bytes());
        if field == "track" {
            b.extend_from_slice(&[0, 0]);
        }
        data_atom(0, &b)?
    } else {
        data_atom(1, value.as_bytes())?
    };
    Ok((*kind, rgscan::atom(kind, &data)?))
}

/// The MP4 file with the (checked) changes in its iTunes items.
pub fn mp4_with_tags(data: &[u8], changes: &Changes) -> Result<Vec<u8>, TagError> {
    rgscan::mp4_edit(data, true, |mut items| {
        for f in WRITABLE {
            let Some(value) = get(changes, f) else { continue };
            let new = if value.is_empty() { vec![] } else { vec![mp4_item(f, value)?] };
            items = tagedit::put(items, |i| mp4_kinds(f).contains(&&i.0), new);
        }
        Ok(items)
    })
}

/// A new MP4 file without tags given all of a song's: the (checked) fields, its lyrics, and
/// `others`, which iTunes has no item for, under their own names (2.61.0).
pub fn mp4_with_all(
    data: &[u8],
    changes: &Changes,
    lyrics: Option<&str>,
    others: &[(String, String)],
) -> Result<Vec<u8>, TagError> {
    rgscan::mp4_edit(data, true, |mut items| {
        for f in WRITABLE {
            if let Some(value) = get(changes, f).filter(|v| !v.is_empty()) {
                items.push(mp4_item(f, value)?);
            }
        }
        if let Some(text) = lyrics {
            items.push((*b"\xA9lyr", rgscan::atom(b"\xA9lyr", &data_atom(1, text.as_bytes())?)?));
        }
        for (name, value) in others {
            items.push((*b"----", rgscan::freeform(name, value)?));
        }
        Ok(items)
    })
}

/// The MP4 file with `image` (JPEG or PNG) as its cover, or without a cover when `image` is
/// None; and whether it had one.
pub fn mp4_with_cover(data: &[u8], image: Option<&[u8]>) -> Result<(Vec<u8>, bool), TagError> {
    let mut had = false;
    let out = rgscan::mp4_edit(data, true, |items| {
        had = items.iter().any(|i| &i.0 == b"covr");
        let new = match image {
            Some(img) => {
                let kind = if crate::covers::image_format(img) == "PNG" { 14 } else { 13 };
                vec![(*b"covr", rgscan::atom(b"covr", &data_atom(kind, img)?)?)]
            }
            None => vec![],
        };
        Ok(tagedit::put(items, |i| &i.0 == b"covr", new))
    })?;
    Ok((out, had))
}

// -------------------------------------------------------------------- WAV ---

/// The LIST INFO entries of a field: the one written when the file has none of them, then
/// others that hold the same.  Empty: INFO has no place for it.
fn info_ids(field: &str) -> &'static [&'static [u8; 4]] {
    match field {
        "title" => &[b"INAM"],
        "artist" => &[b"IART"],
        "album" => &[b"IPRD"],
        "genre" => &[b"IGNR"],
        "date" => &[b"ICRD"],
        "track" => &[b"IPRT", b"ITRK"],
        COMMENT => &[b"ICMT"],
        _ => &[],
    }
}

fn bad_wav() -> TagError {
    TagError(rgscan::BAD_WAV.into())
}

fn le32(b: &[u8]) -> usize {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
}

/// A RIFF chunk (or an INFO entry): id, size, bytes, and a zero after an odd number of them.
fn chunk(id: &[u8], body: &[u8]) -> Result<Vec<u8>, TagError> {
    let size = u32::try_from(body.len()).map_err(|_| TagError(rgscan::LONG_WAV.into()))?;
    let mut out = id.to_vec();
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    Ok(out)
}

/// The entries of a LIST INFO chunk's body (after "INFO"): (id, bytes).
fn info_entries(b: &[u8]) -> Result<Vec<([u8; 4], Vec<u8>)>, TagError> {
    let mut out = vec![];
    let mut pos = 0;
    while pos + 8 <= b.len() {
        let id = [b[pos], b[pos + 1], b[pos + 2], b[pos + 3]];
        if id == [0; 4] {
            break; // padding
        }
        let n = le32(&b[pos + 4..pos + 8]);
        let body = b.get(pos + 8..pos + 8 + n).filter(|_| id.iter().all(|c| (0x20..0x7F).contains(c))).ok_or_else(bad_wav)?;
        out.push((id, body.to_vec()));
        pos += 8 + n + n % 2;
    }
    Ok(out)
}

/// The INFO entries with the (checked) changes.
fn put_info(mut entries: Vec<([u8; 4], Vec<u8>)>, changes: &Changes) -> Vec<([u8; 4], Vec<u8>)> {
    for f in WRITABLE {
        let ids = info_ids(f);
        let Some(value) = get(changes, f).filter(|_| !ids.is_empty()) else { continue };
        let id = entries.iter().map(|e| e.0).find(|id| ids.contains(&id)).unwrap_or(*ids[0]);
        let new = if value.is_empty() { vec![] } else { vec![(id, [value.as_bytes(), b"\0"].concat())] };
        entries = tagedit::put(entries, |e| ids.contains(&&e.0), new);
    }
    entries
}

/// The WAV file with the (checked) changes in its LIST INFO chunk (made at the end when there
/// is none and a value needs it) and in the ID3v2 tag of its "id3 " chunk, if it has one; and
/// whether it has one (a WAV file without it has no place for the album artist, the disc and
/// the composer).  Every other chunk stays as it is.
pub fn wav_with_tags(data: &[u8], changes: &Changes) -> Result<(Vec<u8>, bool), TagError> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(bad_wav());
    }
    let mut out = data[..12].to_vec();
    let (mut pos, mut info, mut id3) = (12usize, false, false);
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        if !id.iter().all(|b| (0x20..0x7F).contains(b)) {
            break; // bytes after the chunks
        }
        let end = pos + 8 + le32(&data[pos + 4..pos + 8]);
        let body = data.get(pos + 8..end).ok_or_else(bad_wav)?;
        let next = (end + (end - pos) % 2).min(data.len());
        if id == b"LIST" && body.starts_with(b"INFO") && !info {
            info = true;
            let entries = put_info(info_entries(&body[4..])?, changes);
            if !entries.is_empty() {
                out.extend(info_chunk(&entries)?);
            }
        } else if id.eq_ignore_ascii_case(b"id3 ") && !id3 {
            id3 = true;
            out.extend(chunk(id, &tagedit::mp3_with_tags(body, changes)?)?);
        } else {
            out.extend_from_slice(&data[pos..next]);
            if out.len() % 2 == 1 {
                out.push(0); // the last chunk, whose padding was left out
            }
        }
        pos = next;
    }
    if !info {
        let entries = put_info(vec![], changes);
        if !entries.is_empty() {
            out.extend(info_chunk(&entries)?);
        }
    }
    let size = u32::try_from(out.len() - 8).map_err(|_| TagError(rgscan::LONG_WAV.into()))?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&data[pos.min(data.len())..]);
    Ok((out, id3))
}

fn info_chunk(entries: &[([u8; 4], Vec<u8>)]) -> Result<Vec<u8>, TagError> {
    let mut b = b"INFO".to_vec();
    for (id, body) in entries {
        b.extend(chunk(id, body)?);
    }
    chunk(b"LIST", &b)
}

/// Whether a WAV file can hold a field: every one in an ID3v2 tag, some in LIST INFO.
pub fn wav_holds(field: &str, id3: bool) -> bool {
    id3 || !info_ids(field).is_empty()
}
