//! 2.27 (issue #13 item 3b): burning audio CDs.  Songs become CD tracks of whole sectors
//! (without gaps the music runs on from track to track, with gaps the silence is in the data
//! for wodim and cdrecord, short songs last 4 seconds), a simulated drive is written and read
//! back with the ripper, and the wodim-like writer gets the right arguments and reports its
//! progress and failures (a script that acts like wodim; skipped on Windows).  Skipped without
//! FFmpeg.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

use realhires::cdburn::{self, Gap, Layout, Media, Song};
use realhires::cdrip::{self, Disc, SECTOR_BYTES};
use realhires::probe;

fn base() -> &'static PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("realhires-cdburn227-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
        std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", dir.join("settings.json"));
        std::env::set_var("REALHIRES_LOGS", dir.join("logs"));
        dir
    })
}

/// The tests that set `$REALHIRES_CD_SIM` or `$REALHIRES_CD_BURN_TOOL` take turns.
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

fn have_ffmpeg() -> bool {
    std::process::Command::new(probe::tool("ffmpeg")).arg("-version").output().is_ok()
}

/// Pseudo-random 16-bit stereo samples as bytes.
fn noise(frames: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..frames)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            // not too loud, so that nothing clips
            let l = ((x & 0xffff) as i16 / 4).to_le_bytes();
            let r = (((x >> 16) & 0xffff) as i16 / 4).to_le_bytes();
            [l[0], l[1], r[0], r[1]]
        })
        .collect()
}

/// A 44.1 kHz 16-bit stereo WAV song of `frames` samples; its samples.
fn song(name: &str, frames: usize, seed: u32) -> (Song, Vec<u8>) {
    let path = base().join(format!("{name}.wav"));
    let pcm = noise(frames, seed);
    let mut data = cdrip::wav_header(frames as u64);
    data.extend_from_slice(&pcm);
    std::fs::write(&path, data).unwrap();
    let s = Song {
        path: path.to_string_lossy().into_owned(),
        title: name.into(),
        artist: "Tester".into(),
        seconds: frames as f64 / 44_100.0,
    };
    (s, pcm)
}

fn data_of(t: &cdburn::Track) -> Vec<u8> {
    let bytes = std::fs::read(&t.file).unwrap();
    let skip = if t.file.extension().is_some_and(|e| e == "wav") { cdburn::HEADER_BYTES as usize } else { 0 };
    assert_eq!((bytes.len() - skip) % SECTOR_BYTES, 0, "{} is not whole sectors", t.file.display());
    assert_eq!((bytes.len() - skip) / SECTOR_BYTES, t.sectors as usize);
    bytes[skip..].to_vec()
}

fn prepare(songs: &[Song], gap: Gap, layout: Layout, name: &str) -> Vec<cdburn::Track> {
    let dir = base().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let stop = AtomicBool::new(false);
    let mut seen = vec![];
    let tracks = cdburn::prepare(songs, gap, layout, &dir, &stop, &mut |k, p| seen.push((k, p))).unwrap();
    assert_eq!(seen.last(), Some(&(songs.len() - 1, 1.0)));
    tracks
}

#[test]
fn songs_become_cd_tracks() {
    if !have_ffmpeg() {
        eprintln!("no FFmpeg: skipped");
        return;
    }
    // lengths that do not end on a sector; the second is shorter than 4 seconds
    let (a, pa) = song("a", 5 * 44_100 + 101, 1);
    let (b, pb) = song("b", 2 * 44_100 + 7, 2);
    let (c, pc) = song("c", 6 * 44_100 + 300, 3);
    let wav = Layout { header: true, silence_in_data: true };

    // without gaps: a's last part sector goes on into b; b is padded to 4 seconds (its rest
    // is not carried on), c ends with silence
    let t = prepare(&[a.clone(), b.clone(), c.clone()], Gap::None, wav, "gapless");
    let sb = SECTOR_BYTES;
    assert_eq!(t[0].sectors as usize, pa.len() / sb);
    let d0 = data_of(&t[0]);
    let d1 = data_of(&t[1]);
    let d2 = data_of(&t[2]);
    assert_eq!(d0[..], pa[..d0.len()]);
    let carried = pa.len() - d0.len();
    assert_eq!(d1[..carried], pa[d0.len()..]);
    assert_eq!(d1[carried..carried + pb.len()], pb[..]);
    assert_eq!(t[1].sectors, cdburn::MIN_SECTORS);
    assert!(d1[carried + pb.len()..].iter().all(|b| *b == 0));
    assert_eq!(d2[..pc.len()], pc[..]);
    assert_eq!(t[2].sectors as usize, pc.len().div_ceil(sb));

    // two long songs without gaps are one unbroken stream
    let (d, pd) = song("d", 5 * 44_100 + 333, 4);
    let t = prepare(&[a.clone(), d.clone()], Gap::None, wav, "stream");
    let joined: Vec<u8> = t.iter().flat_map(data_of).collect();
    assert_eq!(joined[..pa.len()], pa[..]);
    assert_eq!(joined[pa.len()..pa.len() + pd.len()], pd[..]);

    // with gaps: each song padded to a sector, then 2 seconds of silence (not after the last)
    let t = prepare(&[a.clone(), c.clone()], Gap::TwoSeconds, wav, "gaps");
    let s0 = pa.len().div_ceil(sb) as u32;
    assert_eq!(t[0].sectors, s0 + cdburn::GAP_SECTORS);
    let d0 = data_of(&t[0]);
    assert_eq!(d0[..pa.len()], pa[..]);
    assert!(d0[pa.len()..].iter().all(|b| *b == 0));
    assert_eq!(t[1].sectors as usize, pc.len().div_ceil(sb));
    assert_eq!(cdburn::disc_sectors(&t, Gap::TwoSeconds, wav), t[0].sectors + t[1].sectors);

    // IMAPI2 wants raw PCM and puts the gaps in itself
    let raw = Layout { header: false, silence_in_data: false };
    let t = prepare(&[a.clone(), c.clone()], Gap::TwoSeconds, raw, "raw");
    assert_eq!(t[0].file.extension().unwrap(), "pcm");
    assert_eq!(t[0].sectors, s0);
    assert_eq!(data_of(&t[0])[..pa.len()], pa[..]);
    assert_eq!(cdburn::disc_sectors(&t, Gap::TwoSeconds, raw), t[0].sectors + t[1].sectors + cdburn::GAP_SECTORS);

    // a hi-res song is made 44.1 kHz 16-bit stereo, of the same length
    let hires = base().join("hires.flac");
    let out = std::process::Command::new(probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=1000:sample_rate=96000:duration=4.5"])
        .args(["-ac", "1", "-sample_fmt", "s32", "-c:a", "flac"])
        .arg(&hires)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let h = Song { path: hires.to_string_lossy().into_owned(), title: "Hi".into(), seconds: 4.5, ..Default::default() };
    let t = prepare(&[h], Gap::None, wav, "hires");
    let frames: f64 = 4.5 * 44_100.0;
    assert_eq!(t[0].sectors, (frames / 588.0).ceil() as u32);
    let d = data_of(&t[0]);
    let left: Vec<i16> = d.chunks_exact(4).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    let right: Vec<i16> = d.chunks_exact(4).map(|c| i16::from_le_bytes([c[2], c[3]])).collect();
    // mono is put on both channels (each dithered on its own)
    let most = left.iter().zip(&right).map(|(l, r)| (*l as i32 - *r as i32).abs()).max().unwrap();
    assert!(most <= 2, "the channels differ by {most}");
    assert!(left.iter().map(|v| v.unsigned_abs()).max().unwrap() > 1000);

    // a file that is not audio names the problem; Stop stops
    let bad = base().join("bad.flac");
    std::fs::write(&bad, b"not audio at all").unwrap();
    let s = Song { path: bad.to_string_lossy().into_owned(), seconds: 3.0, ..Default::default() };
    let dir = base().join("bad");
    std::fs::create_dir_all(&dir).unwrap();
    let (k, why) = cdburn::prepare(&[a.clone(), s], Gap::None, wav, &dir, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
    assert_eq!(k, 1);
    assert!(why.starts_with("FFmpeg could not decode the song"), "{why}");
    let (_, why) = cdburn::prepare(&[a], Gap::None, wav, &dir, &AtomicBool::new(true), &mut |_, _| {}).unwrap_err();
    assert_eq!(why, cdburn::STOPPED);
}

#[test]
fn a_simulated_disc_is_written_and_read_back() {
    if !have_ffmpeg() {
        eprintln!("no FFmpeg: skipped");
        return;
    }
    let _g = env_lock();
    let (a, pa) = song("sa", 5 * 44_100 + 11, 5);
    let (b, pb) = song("sb", 4 * 44_100 + 999, 6);
    let dir = base().join("simdrive");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("drive.txt"), "SIMDRIVE\nCD-RW SIM-2\n").unwrap();
    std::env::set_var(cdrip::SIM_ENV, &dir);
    let drives = cdburn::burners();
    assert_eq!(drives.len(), 1);
    assert_eq!(cdburn::media(&drives[0]), Err(cdburn::NO_DISC.to_string()));
    // a disc too small for the songs
    std::fs::write(dir.join("blank.txt"), "500").unwrap();
    assert_eq!(cdburn::media(&drives[0]), Ok(Media::Recordable(Some(500))));
    assert!(cdburn::gapless_available());
    let layout = cdburn::layout();
    assert_eq!(layout, Layout { header: true, silence_in_data: true });
    let tmp = cdburn::TempFolder::new().unwrap();
    let stop = AtomicBool::new(false);
    let tracks = cdburn::prepare(&[a.clone(), b.clone()], Gap::TwoSeconds, layout, &tmp.0, &stop, &mut |_, _| {}).unwrap();
    assert_eq!(cdburn::burn(&drives[0], &tracks, Gap::TwoSeconds, &stop, &mut |_| {}), Err(cdburn::TOO_LONG.to_string()));
    // an 80-minute one
    std::fs::write(dir.join("blank.txt"), "").unwrap();
    assert_eq!(cdburn::media(&drives[0]), Ok(Media::Recordable(None)));
    let mut seen = vec![];
    cdburn::burn(&drives[0], &tracks, Gap::TwoSeconds, &stop, &mut |p| seen.push(p)).unwrap();
    assert_eq!(seen.last(), Some(&Some(1.0)));
    assert_eq!(cdburn::media(&drives[0]), Ok(Media::NotBlank));
    // the ripper reads the songs back, the gap after the first
    let mut disc = cdrip::open(&drives[0]).unwrap();
    let toc = disc.toc().unwrap();
    assert_eq!(toc.audio_count(), 2);
    assert_eq!(toc.tracks[1].start, tracks[0].sectors);
    let read = |disc: &mut Box<dyn Disc>, k: usize| {
        let mut got = vec![];
        cdrip::read_track(disc.as_mut(), &toc, toc.audio_indexes()[k], 0, &stop, &mut |_| {}, &mut |pcm| {
            got.extend_from_slice(pcm);
            Ok(())
        })
        .unwrap();
        got
    };
    let r0 = read(&mut disc, 0);
    assert_eq!(r0[..pa.len()], pa[..]);
    assert_eq!(r0.len(), (tracks[0].sectors as usize) * SECTOR_BYTES);
    assert!(r0[pa.len()..].iter().all(|b| *b == 0));
    let r1 = read(&mut disc, 1);
    assert_eq!(r1[..pb.len()], pb[..]);
    drop(disc);
    // a written disc is not blank any more
    assert_eq!(cdburn::burn(&drives[0], &tracks, Gap::TwoSeconds, &stop, &mut |_| {}), Err(cdburn::NOT_BLANK.to_string()));
    std::env::remove_var(cdrip::SIM_ENV);
    drop(tmp);
}

/// A script that acts like wodim: `-atip` answers from `atip.txt`, writing records its
/// arguments in `args.txt`, prints wodim's progress and ends with `exit.txt`'s code.
#[cfg(unix)]
fn fake_wodim(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("wodim");
    std::fs::write(
        &script,
        format!(
            r#"#!/bin/sh
D="{}"
for a in "$@"; do
  if [ "$a" = "-atip" ]; then cat "$D/atip.txt"; exit 0; fi
done
printf '%s\n' "$@" > "$D/args.txt"
printf 'Starting to write CD/DVD at speed 16.0 in real TAO mode for single session.\n'
printf 'Track 01:    1 of    2 MB written.\rTrack 01:    2 of    2 MB written.\r'
printf 'Track 02:    1 of    1 MB written.\n'
code=$(cat "$D/exit.txt")
if [ "$code" != "0" ]; then echo "wodim: Cannot open SCSI driver!" >&2; fi
printf 'Fixating...\n'
exit $code
"#,
            dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn wodim_writes_the_tracks() {
    let _g = env_lock();
    let dir = base().join("tool");
    std::fs::create_dir_all(&dir).unwrap();
    let script = fake_wodim(&dir);
    std::env::set_var(cdburn::TOOL_ENV, &script);
    let drive = cdrip::Drive { path: "/dev/sr7".into(), vendor: "TEST".into(), model: "WRITER".into() };
    std::fs::write(dir.join("atip.txt"), "ATIP info from disk:\n  ATIP start of lead out: 359849 (79:59/74)\n").unwrap();
    assert_eq!(cdburn::media(&drive), Ok(Media::Recordable(Some(359_849))));
    std::fs::write(dir.join("atip.txt"), "wodim: No disk / Wrong disk!\n").unwrap();
    assert_eq!(cdburn::media(&drive), Err(cdburn::NO_DISC.to_string()));
    assert_eq!(cdburn::layout(), Layout { header: true, silence_in_data: true });

    let tracks = vec![
        cdburn::Track { file: dir.join("01.wav"), sectors: 900 },
        cdburn::Track { file: dir.join("02.wav"), sectors: 300 },
    ];
    std::fs::write(dir.join("exit.txt"), "0").unwrap();
    let mut seen = vec![];
    cdburn::burn(&drive, &tracks, Gap::None, &AtomicBool::new(false), &mut |p| seen.push(p)).unwrap();
    let args = std::fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let f0 = dir.join("01.wav").to_string_lossy().into_owned();
    let f1 = dir.join("02.wav").to_string_lossy().into_owned();
    assert_eq!(args, ["-v", "dev=/dev/sr7", "gracetime=2", "-dao", "-eject", "defpregap=0", "-audio", "-pad", &f0, &f1]);
    assert!(seen.contains(&Some(0.375)) && seen.contains(&Some(0.75)), "{seen:?}");
    assert_eq!(seen.last(), Some(&Some(1.0)));

    std::fs::write(dir.join("exit.txt"), "1").unwrap();
    let why = cdburn::burn(&drive, &tracks, Gap::TwoSeconds, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert_eq!(why, "The disc could not be written: wodim: Cannot open SCSI driver!");
    let args = std::fs::read_to_string(dir.join("args.txt")).unwrap();
    assert!(!args.contains("defpregap"));
    // nothing is written once Stop was pressed
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    assert_eq!(cdburn::burn(&drive, &tracks, Gap::None, &AtomicBool::new(true), &mut |_| {}), Err(cdburn::STOPPED.to_string()));
    assert!(!dir.join("args.txt").exists());
    std::env::remove_var(cdburn::TOOL_ENV);
}
