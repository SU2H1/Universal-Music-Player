//! 2.26 (issue #13 item 3): ripping audio CDs.  The disc ids of known discs (MusicBrainz,
//! AccurateRip, CDDB; audio, CD-Extra and data-first discs), AccurateRip's checksums and
//! files, the drives' read offsets, macOS's `.TOC.plist`, MusicBrainz's answers, and real
//! rips of a simulated disc: the read offset is undone, read errors are tried again or become
//! silence, the checksums agree with a fake AccurateRip, and the track is written with FFmpeg
//! with its tags (skipped without FFmpeg).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

use realhires::cdrip::{self, ArCheck, ArEntry, ArSum, Disc, DiscInfo, SimDisc, Toc, TocTrack};
use realhires::json;
use realhires::{convert, probe};

fn base() -> &'static PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("realhires-cdrip226-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
        std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", dir.join("settings.json"));
        std::env::set_var("REALHIRES_LOGS", dir.join("logs"));
        dir
    })
}

/// The tests that set `$REALHIRES_ACCURATERIP` take turns.
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn disc_ids_of_known_tables_of_contents() {
    // AccurateRip ids of real discs (the values the AccurateRip database files are named by)
    for (toc, id) in [
        ("D+96+3B5D+78E3+B441+EC83+134F4+17225+1A801+1EA5C+23B5B+27CEF+2B58B+2F974+35D56+514C8", "013-001802ed-00f8ee31-b611560e"),
        ("4+96+2D2B+6256+B327+D84A", "004-0002189a-00087f33-1f02e004"),
        ("10+B6+5352+62AC+99D6+E218+12AC0+135E7+142E9+178B0+19D22+1B0D0+1E7FA+22882+247DB+27074+2A1BD+2C0FB", "016-0018be61-012232a8-d6096410"),
        ("15+247E+2BEC+4AF4+7368+9704+B794+E271+110D0+12B7A+145C1+16CAF+195CF+1B40F+1F04A+21380+2362D+2589D+2793D+2A760+2DA32+300E1+32B46", "021-0022250d-020afc1b-100a5515"),
    ] {
        let t = Toc::from_cdtoc(toc).unwrap_or_else(|| panic!("{toc} was not read"));
        assert_eq!(t.accuraterip().text(), id, "{toc}");
        assert_eq!(format!("{:08x}", t.cddb_id()), &id[22..], "{toc}");
        assert_eq!(t.to_cdtoc(), toc);
    }
    let t = Toc::from_cdtoc("4+96+2D2B+6256+B327+D84A").unwrap();
    assert_eq!(t.musicbrainz_id(), "nljDXdC8B_pDwbdY1vZJvdrAZI4-");
    assert_eq!(t.musicbrainz_toc(), "1+4+55370+150+11563+25174+45863");
    assert_eq!(t.span(0), (0, 11413));
    assert_eq!(t.span(3), (45713, 55220));
    assert!((t.seconds(0) - 11413.0 / 75.0).abs() < 1e-9);

    // CD-Extra: the audio ends 11,400 sectors before the data session
    let extra = Toc::from_cdtoc("A+96+3757+696D+C64F+10A13+14DA2+19E88+1DBAA+213A4+2784E+2D7AF+36F11").unwrap();
    assert_eq!(extra.audio_count(), 10);
    assert_eq!(extra.tracks.len(), 11);
    assert!(!extra.tracks[10].audio);
    assert_eq!(extra.tracks[10].start + 150, 186_287);
    assert_eq!(extra.audio_leadout() + 150, 174_887);
    assert_eq!(extra.leadout + 150, 225_041);
    assert_eq!(extra.span(9).1 + 150, 174_887);
    assert_eq!(extra.to_cdtoc(), "A+96+3757+696D+C64F+10A13+14DA2+19E88+1DBAA+213A4+2784E+2D7AF+36F11");
    // MusicBrainz takes the ten audio tracks up to the audio lead-out
    assert!(extra.musicbrainz_toc().starts_with("1+10+174887+150+14167+"), "{}", extra.musicbrainz_toc());

    // a data track first
    let first = Toc::from_cdtoc("A+3757+696D+C64F+10A13+14DA2+19E88+1DBAA+213A4+2784E+2D7AF+36F11+X96").unwrap();
    assert_eq!(first.audio_count(), 10);
    assert!(!first.tracks[0].audio);
    assert_eq!(first.tracks[1].number, 2);
    assert_eq!(first.audio_area(), (14167 - 150, 225_041 - 150));
    assert_eq!(first.to_cdtoc(), "A+3757+696D+C64F+10A13+14DA2+19E88+1DBAA+213A4+2784E+2D7AF+36F11+X96");

    // nonsense is refused
    for bad in ["", "3+96+2D2B", "2+96+50+40", "1+96", "Z+96+100"] {
        assert!(Toc::from_cdtoc(bad).is_none(), "{bad}");
    }
    assert_eq!(Toc::new(vec![TocTrack { number: 1, start: 0, audio: false }], 100), Err(cdrip::NO_AUDIO.to_string()));
}

#[test]
fn accuraterip_checksums_and_files() {
    // v1 multiplies each sample by its position; v2 adds the high halves too
    let mut s = ArSum::new(3, false, false);
    s.add(&[1, 2, 3]);
    assert_eq!(s.finish(), (14, 14));
    let mut s = ArSum::new(2, false, false);
    s.add(&[0, 0xFFFF_FFFF]);
    assert_eq!(s.finish(), (0xFFFF_FFFE, 0xFFFF_FFFF));
    // the first track leaves out its first 2,939 samples, the last its last 2,940
    let mut s = ArSum::new(3000, true, false);
    s.add(&vec![1; 3000]);
    assert_eq!(s.finish().0, (2940..=3000).sum::<u32>());
    let mut s = ArSum::new(6000, false, true);
    s.add(&vec![1; 6000]);
    assert_eq!(s.finish().0, (1..=3060).sum::<u32>());
    // fed in pieces, or as bytes, it is the same
    let samples: Vec<u32> = (0..10_000u32).map(|i| i.wrapping_mul(2_654_435_761)).collect();
    let mut a = ArSum::new(10_000, true, true);
    a.add(&samples);
    let mut b = ArSum::new(10_000, true, true);
    for c in samples.chunks(777) {
        let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_le_bytes()).collect();
        b.add_bytes(&bytes);
    }
    assert_eq!(a.finish(), b.finish());

    // the database file: two pressings, a checksum in both adds up, another disc is ignored
    let toc = Toc::from_cdtoc("4+96+2D2B+6256+B327+D84A").unwrap();
    let id = toc.accuraterip();
    let entry = |head: [u8; 13], tracks: &[(u8, u32)]| {
        let mut v = head.to_vec();
        for (c, crc) in tracks {
            v.push(*c);
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
        }
        v
    };
    let mut other = id.bytes();
    other[1] ^= 1;
    let mut bin = entry(id.bytes(), &[(10, 111), (10, 222), (0, 333), (5, 444)]);
    bin.extend(entry(other, &[(99, 1), (99, 2), (99, 3), (99, 4)]));
    bin.extend(entry(id.bytes(), &[(3, 111), (2, 999), (7, 0), (5, 445)]));
    let got = cdrip::parse_checksums(&bin, &id).unwrap();
    assert_eq!(got[0], vec![ArEntry { crc: 111, confidence: 13 }]);
    assert_eq!(got[1], vec![ArEntry { crc: 222, confidence: 10 }, ArEntry { crc: 999, confidence: 2 }]);
    assert!(got[2].is_empty());
    assert_eq!(got[3].len(), 2);
    assert!(cdrip::parse_checksums(&entry(other, &[(1, 1), (1, 1), (1, 1), (1, 1)]), &id).is_none());

    assert_eq!(cdrip::check((5, 222), &got[1]), ArCheck::Accurate { confidence: 10, v2: true });
    assert_eq!(cdrip::check((999, 7), &got[1]), ArCheck::Accurate { confidence: 2, v2: false });
    assert_eq!(cdrip::check((1, 2), &got[1]), ArCheck::NotAccurate { best: 10 });
    // 2.30 (issue #13 1bl): a track the database has no checksum of is not in AccurateRip
    assert_eq!(cdrip::check((1, 2), &got[2]), ArCheck::NotInDatabase);
    assert_eq!(cdrip::check((1, 2), &[]), ArCheck::NotInDatabase);
    // ... and the log names the checksums compared
    let line = cdrip::check_log(0, 6, 4, (0x1234, 0xABCDEF01), Some(&got[0]), &cdrip::check((0x1234, 0xABCDEF01), &got[0]));
    assert_eq!(
        line,
        "AccurateRip, track 1 (the first track: its first 2,939 samples are left out): read offset +6, rip v1 00001234 v2 ABCDEF01; \
         AccurateRip has 0000006F (13); not accurate (the best checksum there has 13 rips)."
    );
    let line = cdrip::check_log(1, -12, 4, (0x1234, 222), Some(&got[1]), &cdrip::check((0x1234, 222), &got[1]));
    assert!(line.contains("track 2: read offset -12") && line.ends_with("AccurateRip has 000000DE (10), 000003E7 (2); accurate, v2 matches (10)."), "{line}");
    assert!(cdrip::check_log(3, 0, 4, (1, 2), None, &ArCheck::NotInDatabase).contains("the last track: its last 2,940 samples are left out"));
    assert_eq!(cdrip::check_text(&ArCheck::Accurate { confidence: 10, v2: true }), "Accurately ripped: 10 other rips agree.");
}

#[test]
fn drive_offsets_from_the_accuraterip_list() {
    // two blocks of AccurateRip's DriveOffsets.bin (offset, "VENDOR - MODEL", the rest)
    let block = |offset: i16, name: &str| {
        let mut b = offset.to_le_bytes().to_vec();
        let mut n = name.as_bytes().to_vec();
        n.resize(32, 0);
        b.extend(n);
        b.resize(69, 0);
        b
    };
    let mut bin = block(667, "PIONEER  - BD-RW   BDR-X12");
    bin.extend(block(6, "HL-DT-ST - DVDRAM GH24NSD1"));
    bin.extend(block(-472, "- MODEL WITHOUT VENDOR"));
    bin.extend(block(30, "NO MODEL - "));
    let list = cdrip::parse_offsets(&bin);
    assert_eq!(list.len(), 3);
    assert_eq!(cdrip::offset_of(&list, "PIONEER", "BD-RW BDR-X12"), Some(667));
    assert_eq!(cdrip::offset_of(&list, "hl-dt-st", "  DVDRAM   GH24NSD1 "), Some(6));
    assert_eq!(cdrip::offset_of(&list, "ANYONE", "MODEL WITHOUT VENDOR"), Some(-472));
    assert_eq!(cdrip::offset_of(&list, "HL-DT-ST", "DVDRAM GH24NSD2"), None);
    assert_eq!(cdrip::offset_of(&list, "HL-DT-ST", ""), None);
}

#[test]
fn macos_table_of_contents() {
    let track = |n: u32, block: u32, data: bool| {
        format!(
            "<dict><key>Data</key><{}/><key>Point</key><integer>{n}</integer><key>Session Number</key><integer>1</integer><key>Start Block</key><integer>{block}</integer></dict>",
            if data { "true" } else { "false" }
        )
    };
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Format 0x02 TOC Data</key><data>AAAA</data>
<key>Sessions</key><array>
<dict><key>First Track</key><integer>1</integer><key>Last Track</key><integer>4</integer>
<key>Leadout Block</key><integer>55370</integer><key>Session Number</key><integer>1</integer>
<key>Track Array</key><array>{}{}{}{}</array></dict>
</array></dict></plist>"#,
        track(1, 150, false),
        track(2, 11563, false),
        track(3, 25174, false),
        track(4, 45863, false)
    );
    let toc = cdrip::toc_of_plist(&plist).unwrap();
    assert_eq!(toc, Toc::from_cdtoc("4+96+2D2B+6256+B327+D84A").unwrap());
    assert_eq!(toc.musicbrainz_id(), "nljDXdC8B_pDwbdY1vZJvdrAZI4-");
    assert_eq!(cdrip::toc_of_plist("<plist><dict></dict></plist>"), Err(cdrip::BAD_TOC.to_string()));
}

#[test]
fn musicbrainz_answers_for_a_disc() {
    let toc = Toc::from_cdtoc("3+96+2D2B+6256+B327").unwrap();
    let id = toc.musicbrainz_id();
    let answer = format!(
        r#"{{"id": "{id}", "releases": [
          {{"id": "r1", "title": "Night Songs", "date": "2001-05-02", "country": "JP",
            "artist-credit": [{{"name": "The Band"}}],
            "label-info": [{{"label": {{"name": "Some Label"}}}}],
            "release-group": {{"first-release-date": "2000"}},
            "media": [
              {{"position": 1, "format": "CD", "track-count": 3, "discs": [{{"id": "other"}}],
                "tracks": [{{"position": 1, "title": "A1"}}, {{"position": 2, "title": "A2"}}, {{"position": 3, "title": "A3"}}]}},
              {{"position": 2, "format": "CD", "track-count": 3, "discs": [{{"id": "{id}"}}],
                "tracks": [{{"position": 1, "title": "Morning"}},
                           {{"position": 2, "title": "Noon", "artist-credit": [{{"name": "Guest", "joinphrase": ""}}]}},
                           {{"position": 3, "title": "Night"}}]}}]}},
          {{"id": "r2", "title": "Night Songs", "artist-credit": [{{"name": "The Band"}}],
            "media": [{{"format": "CD", "track-count": 3, "tracks": [{{"position": 1, "title": "x"}}]}}]}}
        ]}}"#
    );
    let v = json::parse(&answer).unwrap();
    let rels = cdrip::disc_releases(&v, &id, 3);
    assert_eq!(rels.len(), 2);
    assert_eq!(rels[0].disc, 2);
    assert_eq!(rels[0].describe(), "Night Songs — The Band (2001, JP, Some Label, 2×CD)");
    assert_eq!(rels[1].disc, 1);
    let info = DiscInfo::of(&rels[0], 3);
    assert_eq!(info.album, "Night Songs");
    assert_eq!(info.date, "2000");
    assert_eq!((info.disc, info.discs), (2, 2));
    assert_eq!(info.tracks, vec![("Morning".into(), String::new()), ("Noon".into(), "Guest".into()), ("Night".into(), String::new())]);
    let tags = info.tags(1);
    let get = |f: &str| tags.iter().find(|(k, _)| k == f).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!(get("artist"), "Guest");
    assert_eq!(get("album_artist"), "The Band");
    assert_eq!(get("track"), "2/3");
    assert_eq!(get("disc"), "2/2");
    let mut taken = vec![];
    let p = info.path("/music", 0, ".flac", &mut taken);
    assert_eq!(p, Path::new("/music").join("The Band").join("Night Songs").join("2-01 Morning.flac"));
    assert_eq!(info.path("/music", 0, ".flac", &mut taken).file_name().unwrap(), "2-01 Morning (2).flac");
    let blank = DiscInfo::blank(2);
    assert_eq!(blank.tracks[1].0, "Track 2");
    assert_eq!(blank.path("/m", 1, ".wav", &mut vec![]), Path::new("/m").join("Unknown Artist").join("Audio CD").join("02 Track 2.wav"));
    let odd = DiscInfo { album: "A/B: C?".into(), album_artist: "CON".into(), tracks: vec![("..".into(), String::new())], disc: 1, discs: 1, ..Default::default() };
    assert_eq!(odd.path("/m", 0, ".flac", &mut vec![]), Path::new("/m").join("CON_").join("A_B_ C_").join("01 Track 1.flac"));

    // the lookup sends the disc id and its table of contents, and nothing else
    let urls = std::sync::Arc::new(Mutex::new(vec![]));
    let seen = urls.clone();
    let body = answer.clone();
    let mut client = realhires::musicbrainz::MusicBrainzClient::new("https://mb.example").with_min_interval(0.0).with_transport(Box::new(
        move |url: &str, _h: &[(&str, &str)], _t| {
            seen.lock().unwrap().push(url.to_string());
            Ok((200, vec![], body.clone().into_bytes()))
        },
    ));
    let got = cdrip::lookup(&mut client, &toc).unwrap();
    assert_eq!(got.len(), 2);
    let url = urls.lock().unwrap()[0].clone();
    assert!(url.starts_with(&format!("https://mb.example/ws/2/discid/{id}?toc=1%2B3%2B")), "{url}");
    assert!(url.contains("inc=recordings%2Bartist-credits"), "{url}");
}

/// A fake AccurateRip on 127.0.0.1: serves `files` by path, 404 for the rest; records paths.
fn fake_accuraterip(files: Vec<(String, Vec<u8>)>) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = std::sync::Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let mut s = s;
            let mut req = vec![0u8; 8192];
            let n = s.read(&mut req).unwrap_or(0);
            let text = String::from_utf8_lossy(&req[..n]).into_owned();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            let ua = text.lines().find(|l| l.to_lowercase().starts_with("user-agent:")).unwrap_or("").to_string();
            log.lock().unwrap().push(format!("{path} {ua}"));
            let (status, body) = match files.iter().find(|(p, _)| *p == path) {
                Some((_, b)) => ("200 OK", b.clone()),
                None => ("404 Not Found", b"not here".to_vec()),
            };
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    (format!("http://{addr}"), asked)
}

/// Pseudo-random stereo samples (a sample is a little-endian u32: left in the low half).
fn noise(n: usize, seed: u32) -> Vec<u32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        })
        .collect()
}

/// A simulated disc of `sectors` per track whose drive reads `offset` samples early.
fn sim_disc(name: &str, sectors: &[u32], offset: i32, bad: &str) -> (PathBuf, Toc, Vec<u32>) {
    let dir = base().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut starts = vec![0u32];
    for s in sectors {
        starts.push(starts.last().unwrap() + s);
    }
    let leadout = starts.pop().unwrap();
    let toc = Toc::new(starts.iter().enumerate().map(|(i, s)| TocTrack { number: i as u32 + 1, start: *s, audio: true }).collect(), leadout).unwrap();
    std::fs::write(dir.join("disc.toc"), toc.to_cdtoc()).unwrap();
    let truth = noise(leadout as usize * 588, 0x1234_5678 ^ sectors.len() as u32);
    // what the drive gives: raw[j] = truth[j - offset]
    let raw: Vec<u32> = (0..truth.len() as i64).map(|j| truth.get((j - offset as i64) as usize).copied().filter(|_| j >= offset as i64).unwrap_or(0)).collect();
    let bytes: Vec<u8> = raw.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(dir.join("disc.pcm"), bytes).unwrap();
    std::fs::write(dir.join("drive.txt"), "SIMDRIVE\nCD-RW SIM-1\n").unwrap();
    std::fs::write(dir.join("bad.txt"), bad).unwrap();
    (dir, toc, truth)
}

fn read_all(disc: &mut dyn Disc, toc: &Toc, k: usize, offset: i32) -> (Vec<u32>, cdrip::ReadStats) {
    let mut got = vec![];
    let stop = AtomicBool::new(false);
    let index = toc.audio_indexes()[k];
    let stats = cdrip::read_track(disc, toc, index, offset, &stop, &mut |_| {}, &mut |pcm| {
        got.extend(pcm.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])));
        Ok(())
    })
    .unwrap();
    (got, stats)
}

#[test]
fn reading_a_simulated_disc_undoes_the_drives_offset() {
    for offset in [6, -30, 0, 667] {
        let (dir, toc, truth) = sim_disc(&format!("offset{offset}"), &[41, 17, 33], offset, "");
        let mut disc = SimDisc::open(&dir).unwrap();
        assert_eq!(disc.toc().unwrap(), toc);
        let total = truth.len();
        for k in 0..3 {
            let (s, e) = toc.span(k);
            let (s, e) = (s as usize * 588, e as usize * 588);
            let (got, stats) = read_all(&mut disc, &toc, k, offset);
            assert_eq!(got.len(), e - s);
            assert_eq!(stats.bad_sectors, 0);
            // every sample the drive could give is back in its place; beyond the disc is silence
            for (i, v) in got.iter().enumerate() {
                let t = s + i;
                let j = t as i64 + offset as i64;
                let readable = j >= 0 && (j as usize) < total;
                if readable {
                    assert_eq!(*v, truth[t], "offset {offset}, track {k}, sample {i}");
                } else {
                    assert_eq!(*v, 0, "offset {offset}, track {k}, sample {i}");
                }
            }
            // the checksums are those of the true audio (the parts AccurateRip skips aside)
            let mut want = ArSum::new((e - s) as u32, k == 0, k == 2);
            want.add(&truth[s..e]);
            assert_eq!(stats.sums, want.finish(), "offset {offset}, track {k}");
        }
    }
}

#[test]
fn read_errors_are_tried_again_or_become_silence() {
    let (dir, toc, truth) = sim_disc("bad", &[20, 30], 0, "25 3\n27 never\n");
    let mut disc = SimDisc::open(&dir).unwrap();
    let (got, stats) = read_all(&mut disc, &toc, 1, 0);
    // sector 25 failed three times and was read; sector 27 never was
    assert_eq!(stats.bad_sectors, 1);
    let s = 20 * 588;
    for (i, v) in got.iter().enumerate() {
        let sector = (s + i) / 588;
        if sector == 27 {
            assert_eq!(*v, 0);
        } else {
            assert_eq!(*v, truth[s + i], "sample {i}");
        }
    }
    // Stop ends the read
    let stop = AtomicBool::new(true);
    let r = cdrip::read_track(&mut disc, &toc, 0, 0, &stop, &mut |_| {}, &mut |_| Ok(()));
    assert_eq!(r, Err(cdrip::STOPPED.to_string()));
}

/// 2.38.1: a disc taken out in the middle of a track is no scratched disc: the track fails,
/// and no silent file is made of it or of the tracks after it.
#[test]
fn a_disc_taken_out_makes_no_silent_files_2381() {
    let (dir, toc, _) = sim_disc("out", &[60, 30, 30], 0, "5 never\n");
    std::fs::write(dir.join("out.txt"), "40").unwrap();
    let mut disc = SimDisc::open(&dir).unwrap();
    let flac = convert::builtin(convert::ffmpeg_encoders()).into_iter().find(|e| e.name == "FLAC");
    let Some(flac) = flac.filter(|_| probe::find_tool("ffmpeg").is_some()) else {
        eprintln!("no FFmpeg: skipped");
        return;
    };
    let out = dir.join("ripped");
    let stop = AtomicBool::new(false);
    for k in 0..3 {
        let dst = out.join(format!("{k}.flac"));
        let r = cdrip::rip_track(&mut disc, &toc, k, 0, &flac, &vec![], None, &dst, &Ok(None), &stop, &mut |_| {});
        assert_eq!((r.message.as_str(), r.dst.as_str()), (cdrip::NO_DISC, ""), "track {k}");
        assert_eq!(cdrip::still_there(&mut disc, &toc, &AtomicBool::new(true)), Err(cdrip::STOPPED.to_string()));
    }
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "nothing is left behind");
}

#[test]
fn accuraterip_server_gives_checksums_and_offsets() {
    let _l = env_lock();
    base();
    let (dir, toc, truth) = sim_disc("server", &[12, 9, 15], 6, "");
    let id = toc.accuraterip();
    // the right v2 checksums of tracks 1 and 3, a wrong one for track 2
    let mut want = vec![];
    for k in 0..3 {
        let (s, e) = toc.span(k);
        let mut a = ArSum::new((e - s) * 588, k == 0, k == 2);
        a.add(&truth[s as usize * 588..e as usize * 588]);
        want.push(a.finish());
    }
    let mut bin = id.bytes().to_vec();
    for (k, (_, v2)) in want.iter().enumerate() {
        bin.push(if k == 1 { 3 } else { 42 });
        bin.extend_from_slice(&(if k == 1 { v2 ^ 1 } else { *v2 }).to_le_bytes());
        bin.extend_from_slice(&[0; 4]);
    }
    let mut offsets = 6i16.to_le_bytes().to_vec();
    let mut name = b"SIMDRIVE - CD-RW SIM-1".to_vec();
    name.resize(32, 0);
    offsets.extend(name);
    offsets.resize(69, 0);
    let url_path = id.url("").trim_start_matches('/').to_string();
    let (server, asked) = fake_accuraterip(vec![(format!("/{url_path}"), bin), ("/accuraterip/DriveOffsets.bin".into(), offsets)]);
    std::env::set_var(cdrip::AR_SERVER_ENV, &server);
    let db = cdrip::fetch_checksums(&id).unwrap().unwrap();
    assert_eq!(db.len(), 3);
    assert_eq!(cdrip::fetch_offset("SIMDRIVE", "CD-RW SIM-1"), Ok(Some(6)));
    assert_eq!(cdrip::fetch_offset("SIMDRIVE", "OTHER"), Ok(None));
    // a disc AccurateRip does not know
    let unknown = Toc::from_cdtoc("2+96+500+900").unwrap();
    assert_eq!(cdrip::fetch_checksums(&unknown.accuraterip()), Ok(None));
    let log = asked.lock().unwrap().clone();
    assert!(log.iter().all(|l| l.contains("UniversalMusicPlayer/")), "{log:?}");
    assert!(log[0].starts_with(&format!("/accuraterip/{:x}/", id.id1 & 15)), "{log:?}");

    let mut disc = SimDisc::open(&dir).unwrap();
    for (k, want) in [ArCheck::Accurate { confidence: 42, v2: true }, ArCheck::NotAccurate { best: 3 }, ArCheck::Accurate { confidence: 42, v2: true }].iter().enumerate() {
        let (_, stats) = read_all(&mut disc, &toc, k, 6);
        assert_eq!(&cdrip::check(stats.sums, &db[k]), want, "track {k}");
    }
    // read with a wrong offset, the first track no longer matches
    let (_, stats) = read_all(&mut disc, &toc, 0, 0);
    assert!(matches!(cdrip::check(stats.sums, &db[0]), ArCheck::NotAccurate { .. }));
    std::env::remove_var(cdrip::AR_SERVER_ENV);
}

#[test]
fn ripping_a_track_writes_it_with_its_tags() {
    if !probe::tool("ffmpeg").exists() && std::process::Command::new(probe::tool("ffmpeg")).arg("-version").output().is_err() {
        eprintln!("no FFmpeg: skipped");
        return;
    }
    let (dir, toc, truth) = sim_disc("rip", &[30, 25], 6, "");
    std::env::set_var(cdrip::SIM_ENV, &dir);
    let drives = cdrip::drives();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].label(), format!("SIMDRIVE CD-RW SIM-1 ({})", dir.display()));
    assert_eq!(drives[0].key(), "SIMDRIVE - CD-RW SIM-1");
    let mut disc = cdrip::open(&drives[0]).unwrap();
    std::env::remove_var(cdrip::SIM_ENV);
    let flac = convert::builtin(convert::ffmpeg_encoders()).into_iter().find(|e| e.name == "FLAC").expect("FLAC");
    let mut info = DiscInfo::blank(2);
    info.album = "Ripped Album".into();
    info.album_artist = "The Band".into();
    info.date = "1999".into();
    info.tracks[0].0 = "First Light".into();
    info.tracks[1] = ("Second".into(), "Guest".into());
    let out = base().join("ripped");
    let mut taken = vec![];
    let stop = AtomicBool::new(false);
    let mut seen = vec![];
    for k in 0..2 {
        let dst = info.path(&out.to_string_lossy(), k, ".flac", &mut taken);
        let r = cdrip::rip_track(
            disc.as_mut(),
            &toc,
            k,
            6,
            &flac,
            &info.tags(k),
            None,
            &dst,
            &Ok(None),
            &stop,
            &mut |p| seen.push(p),
        );
        assert_eq!(r.message, "", "track {k}");
        assert_eq!(r.check, ArCheck::NotInDatabase);
        assert_eq!(r.dst, dst.to_string_lossy());
        let i = probe::probe(&r.dst).unwrap();
        assert_eq!((i.sample_rate, i.channels), (44_100, 2));
        assert_eq!(probe::tag(&i.tags, "album"), Some("Ripped Album"));
        assert_eq!(probe::tag(&i.tags, "title").unwrap(), if k == 0 { "First Light" } else { "Second" });
        assert_eq!(probe::tag(&i.tags, "artist").unwrap(), if k == 0 { "The Band" } else { "Guest" });
        // the audio is the disc's, sample for sample
        let pcm = std::process::Command::new(probe::tool("ffmpeg"))
            .args(["-v", "error", "-i", &r.dst, "-f", "s16le", "-acodec", "pcm_s16le", "-"])
            .output()
            .unwrap()
            .stdout;
        let (s, e) = toc.span(k);
        let want: Vec<u8> = truth[s as usize * 588..e as usize * 588].iter().flat_map(|v| v.to_le_bytes()).collect();
        let n = want.len() - if k == 1 { 6 * 4 } else { 0 };
        assert_eq!(pcm.len(), want.len(), "track {k}");
        assert!(pcm[..n] == want[..n], "track {k}");
    }
    assert!(seen.last().is_some_and(|p| (*p - 1.0).abs() < 1e-6));
    // no WAV is left behind
    let folder = out.join("The Band").join("Ripped Album");
    let names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let mut names = names;
    names.sort();
    assert_eq!(names, vec!["01 First Light.flac".to_string(), "02 Second.flac".to_string()]);
    // a stopped rip leaves nothing
    let stop = AtomicBool::new(true);
    let dst = info.path(&out.to_string_lossy(), 0, ".flac", &mut taken);
    let r = cdrip::rip_track(disc.as_mut(), &toc, 0, 6, &flac, &info.tags(0), None, &dst, &Err("offline".into()), &stop, &mut |_| {});
    assert_eq!(r.message, cdrip::STOPPED);
    assert!(!dst.exists());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
}
