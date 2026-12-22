//! 2.38.1: editing one tag keeps every other: ID3v2 tags with ids or sizes that are not quite
//! by the book, and M4A and WAV files, which FFmpeg's copy used to strip of the tags it does
//! not know (ReplayGain among them).  The files are made with FFmpeg (skipped without it).

use std::path::{Path, PathBuf};
use std::process::Command;

use realhires::rgscan::{self, Gains};
use realhires::tagedit::{self, Changes};
use realhires::{probe, replaygain, tagformat};

fn changes(items: &[(&str, &str)]) -> Changes {
    tagedit::check_changes(&items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap()
}

// -------------------------------------------------------------------- ID3 ---

const AUDIO: &[u8] = b"\xFF\xFBthe audio frames";

fn syncsafe(n: usize) -> [u8; 4] {
    [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127]
}

fn plain(n: usize) -> [u8; 4] {
    (n as u32).to_be_bytes()
}

fn frame(id: &[u8; 4], body: &[u8], size: fn(usize) -> [u8; 4]) -> Vec<u8> {
    [&id[..], &size(body.len()), &[0, 0], body].concat()
}

fn mp3(major: u8, body: &[u8]) -> Vec<u8> {
    [b"ID3", &[major, 0, 0][..], &syncsafe(body.len()), body, AUDIO].concat()
}

/// The frames of a tag written by the app, by the book, and that the audio follows it.
fn frames(file: &[u8]) -> Vec<(String, Vec<u8>)> {
    let safe = |b: &[u8]| b.iter().fold(0usize, |n, x| (n << 7) | *x as usize);
    assert!(file.ends_with(AUDIO));
    let end = 10 + safe(&file[6..10]);
    assert_eq!(&file[end..], AUDIO, "the audio follows the tag");
    let (mut pos, mut out) = (10, vec![]);
    while pos + 10 <= end && file[pos] != 0 {
        let size = &file[pos + 4..pos + 8];
        let n = if file[3] == 4 { safe(size) } else { u32::from_be_bytes(size.try_into().unwrap()) as usize };
        out.push((String::from_utf8_lossy(&file[pos..pos + 4]).into_owned(), file[pos + 10..pos + 10 + n].to_vec()));
        pos += 10 + n;
    }
    out
}

fn ids(file: &[u8]) -> Vec<String> {
    frames(file).into_iter().map(|f| f.0).collect()
}

#[test]
fn an_mp3_tag_with_odd_ids_keeps_every_frame() {
    // iTunes writes ID3v2.2's "TCP" (part of a compilation) and "TS2" into ID3v2.3 tags
    let body = [
        frame(b"TIT2", b"\0Old", plain),
        frame(b"TCP ", b"\x001", plain),
        frame(b"TS2\0", b"\0Sort", plain),
        frame(b"Txyz", b"\0small letters", plain),
        frame(b"TPE1", b"\0Artist", plain),
        frame(b"TALB", b"\0Album", plain),
        vec![0; 64],
    ]
    .concat();
    let out = tagedit::mp3_with_tags(&mp3(3, &body), &changes(&[("genre", "Jazz")])).unwrap();
    assert_eq!(ids(&out), ["TIT2", "TCP ", "TS2\0", "Txyz", "TPE1", "TALB", "TCON"]);
    assert_eq!(frames(&out)[4].1, b"\0Artist");
    let again = tagedit::mp3_with_tags(&out, &changes(&[("artist", "New")])).unwrap();
    assert_eq!(ids(&again), ["TIT2", "TCP ", "TS2\0", "Txyz", "TPE1", "TALB", "TCON"], "the artist is replaced in its place");
}

#[test]
fn what_cannot_be_read_as_a_frame_is_written_back() {
    // bytes no program should write, and a frame that claims more than the tag holds
    let odd = b"\x01\x02\x03\x04odd bytes that are not a frame".to_vec();
    let too_long = [b"TPE1", &plain(4000)[..], b"\0\0\0Artist"].concat();
    for (major, rest) in [(3, &odd), (4, &odd), (3, &too_long), (4, &too_long)] {
        let size = if major == 4 { syncsafe } else { plain };
        let body = [frame(b"TIT2", b"\0Old", size), rest.clone(), vec![0; 40]].concat();
        let out = tagedit::mp3_with_tags(&mp3(major, &body), &changes(&[("genre", "Jazz")])).unwrap();
        assert!(out.windows(rest.len()).any(|w| w == &rest[..]), "kept");
        assert!(out.windows(4).any(|w| w == b"TCON"));
        assert!(out.ends_with(AUDIO));
    }
}

#[test]
fn id3v24_with_plain_sizes_keeps_every_frame() {
    // old versions of iTunes wrote ID3v2.4 sizes as plain numbers: a cover of 300 bytes ends
    // elsewhere when it is read by the book, and what followed it was lost
    let cover = [b"\0image/jpeg\0\x03\0".to_vec(), vec![0xAB; 300]].concat();
    for size in [plain as fn(usize) -> [u8; 4], syncsafe] {
        for padding in [0, 200] {
            let body = [
                frame(b"TIT2", b"\x03Old", size),
                frame(b"APIC", &cover, size),
                frame(b"TPE1", b"\x03Artist", size),
                frame(b"TALB", b"\x03Album", size),
                vec![0; padding],
            ]
            .concat();
            let out = tagedit::mp3_with_tags(&mp3(4, &body), &changes(&[("genre", "Jazz")])).unwrap();
            assert_eq!(ids(&out), ["TIT2", "APIC", "TPE1", "TALB", "TCON"]);
            assert_eq!(frames(&out)[1].1, cover);
        }
    }
}

// --------------------------------------------------------- M4A and WAV files ---

fn ffmpeg() -> Command {
    Command::new(probe::tool("ffmpeg"))
}

fn have_ffmpeg() -> bool {
    let ok = ffmpeg().arg("-version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("ffmpeg not installed; skipped");
    }
    ok
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("realhires-keeptags-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
    std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
    dir
}

fn make(dir: &Path, name: &str, args: &[&str]) -> String {
    let song = dir.join(name).to_string_lossy().into_owned();
    let ok = ffmpeg()
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-ac", "2"])
        .args(["-metadata", "title=Old", "-metadata", "artist=Art", "-metadata", "comment=Mine"])
        .args(args)
        .arg(&song)
        .status()
        .unwrap()
        .success();
    assert!(ok, "{name}");
    song
}

fn pcm(path: &str) -> Vec<u8> {
    ffmpeg().args(["-v", "error", "-i", path, "-map", "0:a:0", "-f", "s32le", "-"]).output().unwrap().stdout
}

fn tag(path: &str, field: &str) -> String {
    probe::tag(&probe::probe(path).unwrap().tags, field).unwrap_or("").to_string()
}

fn raw(path: &str, name: &str) -> Option<String> {
    tagformat::raw_tags(path).unwrap_or_default().into_iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

const GAINS: Gains = Gains { track_gain: -6.48, track_peak: Some(0.988553), album_gain: Some(-7.1), album_peak: Some(1.0) };

fn has_gains(path: &str) -> bool {
    rgscan::same_gains(&replaygain::read_tags(path), &rgscan::expected(path, Some(&GAINS)))
}

const EVERY: [(&str, &str); 9] = [
    ("title", "Neue 日本"),
    ("artist", "Ann & Ben"),
    ("album", "The Album"),
    ("album_artist", "Ann"),
    ("genre", "Jazz"),
    ("date", "2020-05-28"),
    ("track", "4/12"),
    ("disc", "1/2"),
    ("composer", "Cleo"),
];

#[test]
fn m4a_edits_keep_replaygain_and_every_other_tag() {
    if !have_ffmpeg() {
        return;
    }
    let dir = folder("m4a");
    for (name, args) in [
        ("a.m4a", &["-c:a", "aac"][..]),
        ("b.m4a", &["-c:a", "alac", "-movflags", "+faststart"]),
        ("c.m4a", &["-c:a", "aac", "-map_metadata", "-1", "-fflags", "+bitexact"]),
    ] {
        let song = make(&dir, name, args);
        let with_mood = rgscan::mp4_with_tags(&std::fs::read(&song).unwrap(), &[("MOOD", "Calm".into())]).unwrap();
        std::fs::write(&song, with_mood).unwrap();
        rgscan::write_gains(&song, Some(&GAINS)).unwrap();
        let before = pcm(&song);
        assert!(!before.is_empty() && has_gains(&song));

        assert_eq!(tagedit::write_tags(&song, &changes(&EVERY)).unwrap(), "native", "{name}");
        for (field, value) in EVERY {
            assert_eq!(tag(&song, field), value, "{name}: {field}");
        }
        assert!(has_gains(&song), "{name}: ReplayGain is kept");
        assert_eq!(raw(&song, "mood").as_deref(), Some("Calm"), "{name}: a tag of the user's own is kept");
        if name != "c.m4a" {
            assert_eq!(tagedit::read_comment(&song), "Mine", "{name}: a field that was not changed is kept");
        }

        // the cover: set, replaced by another, taken out
        let picture = |file: &str, colour: &str| {
            let p = dir.join(file);
            let ok = ffmpeg()
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=c={colour}:s=64x64"), "-frames:v", "1"])
                .arg(&p)
                .status()
                .unwrap()
                .success();
            assert!(ok);
            std::fs::read(p).unwrap()
        };
        for (file, colour) in [("p.jpg", "red"), ("p.png", "blue")] {
            let image = picture(file, colour);
            assert_eq!(tagedit::write_cover(&song, Some(&image)).unwrap(), "native", "{name}");
            let data = std::fs::read(&song).unwrap();
            assert_eq!(data.windows(image.len()).filter(|w| *w == &image[..]).count(), 1, "{name}: the picture is inside once");
            assert_eq!(tagedit::picture_streams(&song).unwrap().len(), 1, "{name}: and is the only one");
        }
        assert_eq!(tagedit::write_cover(&song, None).unwrap(), "native");
        assert_eq!(tagedit::write_cover(&song, None).unwrap(), "none");
        assert!(tagedit::picture_streams(&song).unwrap().is_empty());

        // emptied fields go, the others stay
        tagedit::write_tags(&song, &changes(&[("album_artist", ""), ("track", ""), ("genre", "")])).unwrap();
        assert_eq!((tag(&song, "album_artist"), tag(&song, "track"), tag(&song, "genre")), Default::default());
        assert_eq!((tag(&song, "title"), tag(&song, "disc")), ("Neue 日本".into(), "1/2".into()));
        assert!(has_gains(&song) && raw(&song, "mood").is_some());
        assert_eq!(pcm(&song), before, "{name}: the audio is the same");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wav_edits_keep_replaygain_and_every_other_chunk() {
    if !have_ffmpeg() {
        return;
    }
    let dir = folder("wav");
    // a chunk of another program (odd in length, so padded) before the end
    let add_chunk = |song: &str| {
        let mut d = std::fs::read(song).unwrap();
        d.extend_from_slice(b"LGWV\x05\0\0\0dance\0");
        let n = (d.len() - 8) as u32;
        d[4..8].copy_from_slice(&n.to_le_bytes());
        std::fs::write(song, d).unwrap();
    };
    let holds = |song: &str, part: &[u8]| std::fs::read(song).unwrap().windows(part.len()).any(|w| w == part);

    // with an ID3v2 tag (the ReplayGain scanner makes one): every field has a place
    let song = make(&dir, "a.wav", &["-c:a", "pcm_s24le"]);
    add_chunk(&song);
    rgscan::write_gains(&song, Some(&GAINS)).unwrap();
    let before = pcm(&song);
    assert_eq!(tagedit::write_tags(&song, &changes(&EVERY)).unwrap(), "native");
    for (field, value) in EVERY {
        assert_eq!(tag(&song, field), value, "{field}");
    }
    assert!(has_gains(&song), "ReplayGain is kept");
    assert!(holds(&song, b"LGWV\x05\0\0\0dance\0"), "the other chunk is kept");
    assert_eq!(tagedit::read_comment(&song), "Mine");
    assert_eq!(pcm(&song), before, "the audio is the same");

    // without one, and without LIST INFO: INFO's fields are written, the others are told
    let bare = make(&dir, "b.wav", &["-map_metadata", "-1", "-fflags", "+bitexact"]);
    add_chunk(&bare);
    let before = pcm(&bare);
    let edits: Changes = vec![("title".into(), "Odd".into()), ("album_artist".into(), "Ann".into()), ("track".into(), "3".into())];
    let out = tagedit::save_tags(std::slice::from_ref(&bare), &edits, None, |_, _, _| {});
    assert!(out[0].ok);
    assert_eq!(out[0].message, "b.wav was saved, but its format has no place for the album artist.");
    assert_eq!((tag(&bare, "title"), tag(&bare, "track")), ("Odd".into(), "3".into()));
    assert!(holds(&bare, b"LGWV\x05\0\0\0dance\0"));
    assert_eq!(pcm(&bare), before);
    // emptied again: the entries go
    tagedit::write_tags(&bare, &changes(&[("title", ""), ("track", "")])).unwrap();
    assert_eq!((tag(&bare, "title"), tag(&bare, "track")), Default::default());
    assert!(!holds(&bare, b"INAM") && holds(&bare, b"LGWV\x05\0\0\0dance\0"));

    // a file whose chunks cannot be read is left to FFmpeg, as before
    let odd = make(&dir, "c.wav", &[]);
    let mut d = std::fs::read(&odd).unwrap();
    let at = d.windows(4).position(|w| w == b"data").unwrap();
    d[at + 4..at + 8].copy_from_slice(&[0xFF; 4]); // a length no program knew yet
    std::fs::write(&odd, d).unwrap();
    assert_eq!(tagedit::write_tags(&odd, &changes(&[("title", "Fixed")])).unwrap(), "ffmpeg");
    assert_eq!(tag(&odd, "title"), "Fixed");
    let _ = std::fs::remove_dir_all(&dir);
}
