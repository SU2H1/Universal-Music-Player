//! 2.45: songs, playlists, lyrics files, likes and dislikes copied to a phone over a plain USB
//! cable.  The phone is `mtp-rs`'s virtual one, a folder that answers as Android does; the
//! phone's app is the `Tray` half of `phoneusb.rs`.  Its paths are written as a phone writes them
//! ("/a/b.flac") also on Windows, where they mean the drive the tests run on.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use mtp_rs::virtual_device::{register_virtual_device, unregister_virtual_device, VirtualDeviceConfig, VirtualStorageConfig};
use realhires::musiclib::Track;
use realhires::netshare::song_hash;
use realhires::phoneusb::{self, cable, Tray, PACKAGE};
use realhires::transfer::{Arrival, Have, Inventory, Order, Step};

struct Fake {
    serial: String,
    location: u64,
    /// the phone's storage, as the phone names it
    root: String,
    top: PathBuf,
}

impl Drop for Fake {
    fn drop(&mut self) {
        unregister_virtual_device(self.location);
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

fn fake(name: &str) -> Fake {
    let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ump-usb245-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    let root = top.join("phone");
    std::fs::create_dir_all(root.join("Music")).unwrap();
    std::fs::create_dir_all(top.join("pc")).unwrap();
    let serial = format!("usb245-{name}");
    let info = register_virtual_device(&VirtualDeviceConfig {
        model: "Pixel_Test".into(),
        serial: serial.clone(),
        storages: vec![VirtualStorageConfig { description: "Internal shared storage".into(), capacity: 8 << 30, backing_dir: root, read_only: false }],
        ..Default::default()
    });
    let named = top.join("phone").to_string_lossy().into_owned();
    let named = if cfg!(windows) { named.split_once(':').unwrap().1.replace('\\', "/") } else { named };
    Fake { serial, location: info.location_id, root: named, top }
}

impl Fake {
    fn tray(&self) -> Tray {
        Tray::of(Path::new(&self.at(&format!("Android/media/{PACKAGE}")))).unwrap()
    }

    /// `place` on the phone, as the phone names it.
    fn at(&self, place: &str) -> String {
        format!("{}/{place}", self.root)
    }

    fn on_phone(&self, place: &str, title: &str, data: &[u8]) -> Track {
        song(&self.at(place), title, data)
    }

    /// A song of the computer, its path as this system writes it.
    fn on_pc(&self, place: &str, title: &str, data: &[u8]) -> Track {
        song(&place.split('/').fold(self.pc(), |d, n| d.join(n)).to_string_lossy(), title, data)
    }

    fn pc(&self) -> PathBuf {
        self.top.join("pc")
    }

    /// The phone's app writes its list: `songs` lie below Music.
    fn list(&self, songs: &[Track], playlists: Vec<(String, Vec<String>)>, liked: &[&str], disliked: &[&str]) {
        let music = self.at("Music");
        let inv = Inventory {
            name: "My phone".into(),
            free: None,
            songs: songs.iter().map(|t| Have { path: t.path.clone(), ..Have::of(t) }).collect(),
            playlists: playlists.into_iter().map(|(n, p)| (n, p.iter().map(|p| song_hash(p)).collect())).collect(),
            liked: liked.iter().map(|p| song_hash(p)).collect(),
            disliked: disliked.iter().map(|p| song_hash(p)).collect(),
        };
        let shelf = self.tray().shelf(inv, &music, [".flac".to_string(), ".mp3".into()].into()).unwrap();
        self.tray().write(&shelf).unwrap();
    }
}

fn song(path: &str, title: &str, data: &[u8]) -> Track {
    std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
    Track {
        path: path.to_string(),
        title: title.into(),
        artist: "Band".into(),
        album: "Album".into(),
        duration: 200.0,
        size: data.len() as i64,
        ..Default::default()
    }
}

#[test]
fn songs_playlists_and_marks_go_over_the_cable() {
    let f = fake("all");
    assert_eq!(cable::inventory(&f.serial).unwrap_err(), phoneusb::NO_LIST);
    // on the phone: one song in a folder named in another case, without lyrics
    let old = f.on_phone("Music/band/Album/01 One.flac", "One", b"one");
    let own = f.on_phone("Music/own.mp3", "Own", b"own");
    f.list(&[old.clone(), own.clone()], vec![("Mix".into(), vec![own.path.clone()])], &[], &[&old.path]);

    // (a container without a USB bus lists nothing at all)
    if !cfg!(target_os = "linux") || Path::new("/sys/bus/usb/devices").exists() {
        assert_eq!(cable::connected().iter().find(|p| p.key == f.serial).map(|p| p.name.as_str()), Some("Pixel Test"));
    }
    let inv = cable::inventory(&f.serial).unwrap();
    assert_eq!((inv.name.as_str(), inv.songs.len()), ("My phone", 2));
    assert!(inv.free.is_some_and(|b| b > 1 << 30));

    // the computer: One with lyrics, and three songs that are not there
    let pc = f.pc();
    let one = f.on_pc("Band/Album/01 One.flac", "One", b"one");
    std::fs::write(pc.join("Band/Album/01 One.lrc"), "[00:01.00]one").unwrap();
    let two = f.on_pc("Band/Album/02 Two.flac", "Two", &vec![7u8; 700_000]);
    std::fs::write(pc.join("Band/Album/02 Two.txt"), "two").unwrap();
    let three = f.on_pc("歌手/アルバム/03 三.mp3", "三", b"three");
    let odd = f.on_pc("Band/Album/x.wma", "Odd", b"odd");
    let there = realhires::transfer::compare(&[one.clone(), two.clone(), three.clone()], &inv.songs);
    assert_eq!(there, HashMap::from([(one.path.clone(), song_hash(&old.path))]));
    let order = Order {
        songs: vec![two.clone(), odd.clone(), three.clone()],
        playlists: vec![("mix".into(), vec![one.path.clone(), odd.path.clone(), three.path.clone()])],
        liked: vec![one.path.clone(), two.path.clone()],
        disliked: vec![three.path.clone()],
        no_lyrics: inv.songs.iter().filter(|h| !h.lyrics).map(|h| h.code.clone()).collect::<HashSet<_>>(),
        songs_only: false,
        there,
        folders: vec![pc.to_string_lossy().into_owned()],
    };
    let mut steps = vec![];
    let (sum, result) = cable::send(&f.serial, "PC", &order, &AtomicBool::new(false), &mut |s| steps.push(s));
    assert_eq!(result, Ok(()));
    assert_eq!((sum.songs, sum.lyrics, sum.playlists, sum.left_out, sum.likes, sum.dislikes), (2, 2, 1, 1, 2, 1));
    assert_eq!(sum.failed, [(odd.path.clone(), realhires::transfer::NOT_A_SONG.to_string())]);
    assert!(steps.contains(&Step::Bytes(two.size as u64)) && steps.contains(&Step::Rest));

    // the files, in the folder that was there
    assert_eq!(std::fs::read(f.at("Music/band/Album/02 Two.flac")).unwrap(), vec![7u8; 700_000]);
    assert_eq!(std::fs::read_to_string(f.at("Music/band/Album/02 Two.txt")).unwrap(), "two");
    assert_eq!(std::fs::read_to_string(f.at("Music/band/Album/01 One.lrc")).unwrap(), "[00:01.00]one");
    assert_eq!(std::fs::read(f.at("Music/歌手/アルバム/03 三.mp3")).unwrap(), b"three");
    let (made, there) = (f.at("Music/Band"), f.at("Music/band"));
    assert!(!Path::new(&made).exists() || same_folder(Path::new(&made), Path::new(&there)));

    // before the phone's app has read the note, the songs count as there, and nothing is sent twice
    let inv = cable::inventory(&f.serial).unwrap();
    assert_eq!(inv.songs.len(), 4);
    assert_eq!(realhires::transfer::compare(&[two.clone(), three.clone()], &inv.songs).len(), 2);
    assert_eq!(inv.playlists, [("Mix".to_string(), vec![song_hash(&own.path), song_hash(&old.path), inv.songs[3].code.clone()])]);

    // the phone's app
    let gifts = f.tray().gifts();
    assert_eq!(gifts.len(), 1);
    let two_there = f.at("Music/band/Album/02 Two.flac");
    let three_there = f.at("Music/歌手/アルバム/03 三.mp3");
    let mut got = gifts[0].1.arrivals([old.path.as_str(), own.path.as_str()].into_iter());
    if let Some(Arrival::Marks(l, _)) = got.last_mut() {
        l.sort();
    }
    let mut liked = vec![old.path.clone(), two_there];
    liked.sort();
    assert_eq!(got, [Arrival::Playlist("mix".into(), vec![old.path.clone(), three_there.clone()]), Arrival::Marks(liked, vec![three_there])]);
}

fn same_folder(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok()
}

#[test]
fn another_file_of_the_name_stays_and_a_stop_is_told() {
    let f = fake("stop");
    let mine = f.on_phone("Music/A/1.flac", "Mine", b"the phone's own");
    f.list(std::slice::from_ref(&mine), vec![], &[], &[]);
    let pc = f.pc();
    let first = f.on_pc("A/1.flac", "First", b"another song");
    let second = f.on_pc("A/2.flac", "Second", &vec![1u8; 3_000_000]);
    let order = Order {
        songs: vec![first.clone(), second.clone()],
        playlists: vec![("P".into(), vec![first.path.clone()])],
        folders: vec![pc.to_string_lossy().into_owned()],
        ..Default::default()
    };
    let stop = AtomicBool::new(false);
    let size = first.size as u64;
    let (sum, result) = cable::send(&f.serial, "PC", &order, &stop, &mut |s| {
        if matches!(s, Step::Bytes(n) if n > size) {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(result.unwrap_err(), realhires::transfer::STOPPED);
    assert_eq!((sum.songs, sum.playlists), (1, 0));
    assert_eq!(std::fs::read(&mine.path).unwrap(), b"the phone's own");
    assert_eq!(std::fs::read(f.at("Music/A/1 (2).flac")).unwrap(), b"another song");
    assert!(!Path::new(&f.at("Music/A/2.flac")).exists(), "nothing of a song that was cut off stays");
    let gifts = f.tray().gifts();
    assert_eq!(gifts.iter().map(|g| (g.1.songs.len(), g.1.playlists.len())).collect::<Vec<_>>(), [(1, 0)]);

    // again: the first is there already (the phone's list does not know it yet, the note does)
    let (sum, result) = cable::send(&f.serial, "PC", &order, &AtomicBool::new(false), &mut |_| {});
    assert_eq!((sum.songs, result), (2, Ok(())));
    assert!(!Path::new(&f.at("Music/A/1 (3).flac")).exists());
    assert_eq!(std::fs::metadata(f.at("Music/A/2.flac")).unwrap().len(), 3_000_000);
    // 2.48: the songs only, without the lyrics file beside them
    let third = f.on_pc("A/3.flac", "Third", b"third");
    std::fs::write(pc.join("A/3.lrc"), "[00:01.00]three").unwrap();
    let bare = Order { songs: vec![third], folders: order.folders.clone(), songs_only: true, ..Default::default() };
    let (sum, result) = cable::send(&f.serial, "PC", &bare, &AtomicBool::new(false), &mut |_| {});
    assert_eq!((sum.songs, sum.lyrics, result), (1, 0, Ok(())));
    assert!(Path::new(&f.at("Music/A/3.flac")).exists() && !Path::new(&f.at("Music/A/3.lrc")).exists());
    // the app writes a new list: only that one is left
    f.list(&[], vec![], &[], &[]);
    f.list(std::slice::from_ref(&mine), vec![], &[], &[]);
    let lists = std::fs::read_dir(f.tray().dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("library-")).count();
    assert_eq!(lists, 1);
}

#[test]
fn a_phone_that_is_not_there_says_so() {
    assert_eq!(cable::inventory("no such phone").unwrap_err(), phoneusb::NOT_CONNECTED);
    let (sum, result) = cable::send("no such phone", "PC", &Order::default(), &AtomicBool::new(false), &mut |_| {});
    assert_eq!((sum.songs, result.unwrap_err().as_str()), (0, phoneusb::NOT_CONNECTED));
}
