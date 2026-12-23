//! The computer's half of `phoneusb.rs`: MTP through the crate `mtp-rs` (Windows' own driver for
//! phones; the USB device itself on macOS and Linux).  Every call opens the phone and closes it
//! again, so other programs can use it in between.  The calls block: they belong in a thread.

use std::collections::HashMap;
use std::io::Read;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use futures::executor::block_on;
use futures::StreamExt;
use mtp_rs::mtp::{DeviceWatchBuilder, MtpDeviceInfo, NewObjectInfo};
use mtp_rs::{Error, MtpDevice, ObjectHandle, Storage, UploadPacing};

use super::*;
use crate::musiclib::Track;
use crate::transfer::{artist_of, clean_place, pause, place_of, Order, Step, Summary, CHANGED, FULL, KEEP_FREE, MAX_LYRICS, NOT_A_SONG, STOPPED};
use crate::{lyrics, paths};

/// Makers of cameras, and Apple: their devices answer to the same USB class, and none of them
/// runs the app.
const NOT_PHONES: [u16; 14] = [
    0x05ac, 0x04a9, 0x04b0, 0x04cb, 0x04da, 0x054c, 0x07b4, 0x33a2, 0x0a17, 0x25fb, 0x1003, 0x1a98, 0x2672, 0x25a4,
];

fn key_of(d: &MtpDeviceInfo) -> String {
    match d.serial_number.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => format!("port-{:x}", d.location_id),
    }
}

fn plugged(d: &MtpDeviceInfo) -> Option<Plugged> {
    if NOT_PHONES.contains(&d.vendor_id) {
        return None;
    }
    let text = |s: &Option<String>| s.as_deref().unwrap_or("").replace('_', " ").trim().to_string();
    let (product, maker) = (text(&d.product), text(&d.manufacturer));
    let name = if product.is_empty() { maker } else { product };
    Some(Plugged { key: key_of(d), name: if name.is_empty() { "Android".into() } else { name } })
}

/// The phones connected now.
pub fn connected() -> Vec<Plugged> {
    MtpDevice::list_devices().unwrap_or_default().iter().filter_map(plugged).collect()
}

/// Reports the phones connected now and after every change, until `report` says no.
pub fn watch(mut report: impl FnMut(Vec<Plugged>) -> bool) {
    let mut watch = match DeviceWatchBuilder::new().watch() {
        Ok(w) => w,
        Err(e) => {
            crate::applog::warning("Transfer", &format!("Phones connected by USB cannot be watched for: {e}"));
            return;
        }
    };
    block_on(async {
        while watch.next().await.is_some() {
            if !report(connected()) {
                return;
            }
        }
    });
}

// ------------------------------------------------------------------ the phone ---

/// Why something did not work.
enum Failure {
    /// this file only
    Song(String),
    /// everything
    All(String),
    /// the connection: worth another try after opening the phone again
    Connection(String),
}

fn failure(e: &Error) -> Failure {
    match e {
        Error::StorageFull => Failure::All(FULL.into()),
        Error::Disconnected | Error::NoDevice | Error::DeviceReset | Error::Timeout | Error::StaleHandle | Error::NoAnswer | Error::NoAnswerAfterData | Error::Busy => {
            Failure::Connection(e.to_string())
        }
        Error::ExclusiveAccess => Failure::All(IN_USE.into()),
        Error::PermissionDenied => Failure::All(NOT_ALLOWED.into()),
        _ => Failure::Song(format!("{REFUSED} ({e})")),
    }
}

fn sentence(e: &Error) -> String {
    match e {
        Error::NoDevice | Error::Disconnected => NOT_CONNECTED.into(),
        Error::ExclusiveAccess => IN_USE.into(),
        Error::PermissionDenied => NOT_ALLOWED.into(),
        _ => format!("{UNPLUGGED} ({e})"),
    }
}

/// One phone is used by one thread at a time (a second opening would take it from the first).
static OPEN: Mutex<()> = Mutex::new(());

/// macOS' own photo import takes every phone the moment it is connected and keeps it; it starts
/// again by itself when a camera needs it.
#[cfg(target_os = "macos")]
fn let_go() {
    let _ = crate::probe::command("/usr/bin/killall").arg("ptpcamerad").output();
}
#[cfg(not(target_os = "macos"))]
fn let_go() {}

async fn open(key: &str) -> Result<MtpDevice, Error> {
    let mut last = Error::NoDevice;
    for n in 0..12 {
        // (by its place, not its serial number: Windows' driver may know the phone by another one)
        let place = MtpDevice::list_devices().unwrap_or_default().iter().find(|d| key_of(d) == key).map(|d| d.location_id);
        let opened = match place {
            Some(p) => MtpDevice::open_by_location(p).await,
            None => MtpDevice::open_by_serial(key).await.map_err(|_| Error::NoDevice),
        };
        match opened {
            Ok(d) => return Ok(d),
            Err(e @ (Error::ExclusiveAccess | Error::Busy | Error::Timeout)) => {
                // (elsewhere a second look is enough: nothing here can make the other one let go)
                if n >= 2 && !cfg!(target_os = "macos") {
                    return Err(e);
                }
                if matches!(e, Error::ExclusiveAccess) {
                    let_go();
                }
                last = e;
                std::thread::sleep(Duration::from_millis(400));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// A name as folders and files are looked up: Android's storage ignores the case, and a Mac may
/// write the same accented letter in two parts.
fn same(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    crate::pyunicode::casefold(&name.nfc().collect::<String>())
}

#[derive(Clone)]
struct Entry {
    name: String,
    handle: ObjectHandle,
    size: u64,
    folder: bool,
}

/// One storage of the phone, its folders read once.
struct Disk {
    storage: Storage,
    folders: HashMap<Option<ObjectHandle>, HashMap<String, Entry>>,
}

impl Disk {
    async fn folder(&mut self, h: Option<ObjectHandle>) -> Result<&mut HashMap<String, Entry>, Error> {
        if !self.folders.contains_key(&h) {
            let list = self.storage.list_objects(h).await?;
            let map = list.into_iter().map(|o| (same(&o.filename), Entry { folder: o.is_folder(), name: o.filename, handle: o.handle, size: o.size })).collect();
            self.folders.insert(h, map);
        }
        Ok(self.folders.get_mut(&h).expect("just read"))
    }

    async fn find(&mut self, dir: Option<ObjectHandle>, name: &str) -> Result<Option<Entry>, Error> {
        Ok(self.folder(dir).await?.get(&same(name)).cloned())
    }

    /// The folder at `parts`, None when one of them is missing.
    async fn at(&mut self, parts: &[impl AsRef<str>]) -> Result<Option<ObjectHandle>, Error> {
        let mut dir = None;
        for p in parts {
            match self.find(dir, p.as_ref()).await? {
                Some(e) if e.folder => dir = Some(e.handle),
                _ => return Ok(None),
            }
        }
        Ok(dir)
    }

    /// The folder at `parts`, made where it is missing, and the names its parts have there.
    async fn made(&mut self, parts: &[String]) -> Result<(Option<ObjectHandle>, Vec<String>), Error> {
        let (mut dir, mut names) = (None, vec![]);
        for p in parts {
            let e = match self.find(dir, p).await? {
                Some(e) if e.folder => e,
                Some(_) => return Err(Error::AlreadyExists), // (a file has this name)
                None => {
                    let handle = self.storage.create_folder(dir, p).await?;
                    let e = Entry { name: p.clone(), handle, size: 0, folder: true };
                    self.folder(dir).await?.insert(same(p), e.clone());
                    self.folders.insert(Some(handle), HashMap::new()); // (new: nothing to read)
                    e
                }
            };
            dir = Some(e.handle);
            names.push(e.name);
        }
        Ok((dir, names))
    }

    /// Writes a file.  Nothing of it stays on the phone when it does not arrive whole.
    async fn write<R: Read + Send>(&mut self, dir: Option<ObjectHandle>, name: &str, size: u64, data: R, stop: &AtomicBool, sent: &mut (dyn FnMut(u64) + Send)) -> Result<(), Error> {
        let mut left = size;
        let mut data = data;
        let stream = futures::stream::iter(std::iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            let mut buf = vec![0u8; left.min(256 * 1024) as usize];
            Some(data.read_exact(&mut buf).map(|_| {
                left -= buf.len() as u64;
                bytes::Bytes::from(buf)
            }))
        }));
        let progress = |p: mtp_rs::Progress| {
            sent(p.bytes_transferred.min(size));
            if stop.load(Ordering::Relaxed) { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        };
        // (held open, not in windows: Android then drops a file that was cut off by itself)
        match self.storage.upload_with_pacing(dir, NewObjectInfo::file(name, size), stream, UploadPacing::HeldOpen, progress).await {
            Ok(handle) => {
                self.folder(dir).await?.insert(same(name), Entry { name: name.to_string(), handle, size, folder: false });
                Ok(())
            }
            Err(e) => {
                if let Some(part) = e.partial {
                    let _ = self.storage.delete(part).await; // (the unfinished file just made here)
                }
                Err(e.source)
            }
        }
    }
}

/// The phone, opened, with the list its app keeps.
struct Phone {
    device: MtpDevice,
    disk: Disk,
    /// the folder of the lists and notes, and the newest number in it
    tray: ObjectHandle,
    newest: i64,
    shelf: Shelf,
}

impl Phone {
    async fn open(key: &str) -> Result<Phone, String> {
        let device = open(key).await.map_err(|e| sentence(&e))?;
        let storages = device.storages().await.map_err(|e| sentence(&e))?;
        if storages.is_empty() {
            return Err(LOCKED.into());
        }
        for storage in storages {
            let mut disk = Disk { storage, folders: HashMap::new() };
            let Some(tray) = disk.at(&FOLDER).await.map_err(|e| sentence(&e))? else { continue };
            let files: Vec<Entry> = disk.folder(Some(tray)).await.map_err(|e| sentence(&e))?.values().filter(|e| !e.folder && e.size <= MAX_FILE).cloned().collect();
            let numbered = |start: &str| {
                let mut v: Vec<(i64, ObjectHandle)> = files.iter().filter_map(|e| Some((stamp_of(&e.name, start)?, e.handle))).collect();
                v.sort_by_key(|e| e.0);
                v
            };
            let (lists, notes) = (numbered(SHELF_NAME), numbered(GIFT_NAME));
            let newest = lists.iter().chain(&notes).map(|e| e.0).max().unwrap_or(0);
            let mut shelf = None;
            for (_, h) in lists.iter().rev() {
                // (the app may just have written a newer one and removed this)
                let Ok(data) = disk.storage.download_to_vec(*h).await else { continue };
                shelf = String::from_utf8(data).ok().and_then(|t| Shelf::from_json(&t));
                if shelf.is_some() {
                    break;
                }
            }
            let Some(mut shelf) = shelf else { continue };
            for (_, h) in notes {
                let Ok(data) = disk.storage.download_to_vec(h).await else { continue };
                if let Some(g) = String::from_utf8(data).ok().and_then(|t| Gift::from_json(&t)) {
                    shelf.with_gift(&g);
                }
            }
            if shelf.folder.is_empty() || shelf.below.is_empty() {
                return Err(NO_MUSIC_FOLDER.into());
            }
            shelf.inv.free = Some(disk.storage.info().free_space);
            return Ok(Phone { device, disk, tray, newest, shelf });
        }
        Err(NO_LIST.into())
    }

    async fn close(self) {
        let _ = self.device.close().await;
    }
}

/// What the phone `key` has.
pub fn inventory(key: &str) -> Result<Inventory, String> {
    let _one = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    block_on(async {
        let p = Phone::open(key).await?;
        let inv = p.shelf.inv.clone();
        p.close().await;
        Ok(inv)
    })
}

// ------------------------------------------------------------------- sending ---

/// `transfer::send()` over the cable, to the phone `key`; `from`: this computer's name.
pub fn send(key: &str, from: &str, order: &Order, stop: &AtomicBool, report: &mut (dyn FnMut(Step) + Send)) -> (Summary, Result<(), String>) {
    let _one = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut run = Run { key, order, stop, phone: None, new: HashMap::new(), gift: Gift { from: from.to_string(), ..Default::default() }, done: Summary::default() };
    let result = block_on(async {
        let mut result = run.songs(report).await;
        if result.is_ok() || result.as_ref().is_err_and(|e| e == STOPPED) {
            // (what was copied is told to the phone's app also when the user stopped)
            let told = run.tell(result.is_ok()).await;
            result = result.and(told);
        }
        if let Some(p) = run.phone.take() {
            p.close().await;
        }
        result
    });
    (run.done, result)
}

struct Run<'a> {
    key: &'a str,
    order: &'a Order,
    stop: &'a AtomicBool,
    phone: Option<Phone>,
    gift: Gift,
    /// the songs copied: path here → code there
    new: HashMap<String, String>,
    done: Summary,
}

impl Run<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The phone, opened again after its connection was lost (the cable was moved, or the phone
    /// asked for its USB mode again): tried for about half a minute.
    async fn phone(&mut self, again: bool) -> Result<&mut Phone, String> {
        if self.phone.is_none() {
            let mut waits = if again { vec![2, 3, 5, 10, 10] } else { vec![] }.into_iter();
            self.phone = Some(loop {
                match Phone::open(self.key).await {
                    Ok(p) => break p,
                    Err(why) => match waits.next() {
                        // (the user's stop still wants its note written, but does not wait)
                        Some(s) if !self.stopped() && pause(s, self.stop) => {}
                        _ if self.stopped() => return Err(STOPPED.into()),
                        _ if again && why == NOT_CONNECTED => return Err(UNPLUGGED.into()),
                        _ => return Err(why),
                    },
                }
            });
        }
        Ok(self.phone.as_mut().expect("opened"))
    }

    /// The phone's answer is lost: it is opened again before the next try.
    fn lost(&mut self, why: &str) {
        crate::applog::warning("Transfer", &format!("The phone did not answer over USB: {why}"));
        self.phone = None;
    }

    async fn songs(&mut self, report: &mut (dyn FnMut(Step) + Send)) -> Result<(), String> {
        let order = self.order;
        let mut bytes = 0u64;
        self.phone(false).await?;
        for (i, t) in order.songs.iter().enumerate() {
            report(Step::Song(i));
            let mut tries = 0;
            let sent = loop {
                if self.stopped() {
                    return Err(STOPPED.into());
                }
                let stop = self.stop;
                let phone = self.phone(tries > 0).await?;
                match song(phone, t, order, stop, &mut |n| report(Step::Bytes(bytes + n))).await {
                    Ok(have) => break Ok(have),
                    Err(_) if self.stopped() => return Err(STOPPED.into()),
                    Err(Failure::Song(why)) => break Err(why),
                    Err(Failure::All(why)) => return Err(why),
                    Err(Failure::Connection(why)) => {
                        self.lost(&why);
                        tries += 1;
                        if tries > 2 {
                            return Err(UNPLUGGED.into());
                        }
                    }
                }
            };
            bytes += t.size.max(0) as u64;
            report(Step::Bytes(bytes));
            match sent {
                Ok(mut have) => {
                    self.done.songs += 1;
                    let n = if order.songs_only { 0 } else { self.lyrics(&t.path, &have.path).await? };
                    self.done.lyrics += n;
                    have.lyrics = n > 0;
                    let code = have.code.clone();
                    self.new.insert(t.path.clone(), code.clone());
                    self.gift.songs.push(have);
                    report(Step::Sent(t.path.clone(), code));
                }
                Err(why) => {
                    crate::applog::warning("Transfer", &format!("{:?} was not copied: {why}", t.path));
                    self.done.failed.push((t.path.clone(), why.clone()));
                    report(Step::Failed(t.path.clone(), why));
                }
            }
        }
        report(Step::Rest);
        // lyrics files of songs that were there
        let lies: HashMap<String, String> = self.phone(true).await?.shelf.inv.songs.iter().map(|h| (h.code.clone(), h.path.clone())).collect();
        for (path, code) in order.missing_lyrics() {
            if let Some(there) = lies.get(&code) {
                let n = self.lyrics(&path, there).await?;
                self.done.lyrics += n;
                if n > 0 {
                    self.gift.lyrics.push(code);
                }
            }
        }
        Ok(())
    }

    /// Writes the lyrics files of the song at `path` beside the phone's song at `there`; how many.
    async fn lyrics(&mut self, path: &str, there: &str) -> Result<usize, String> {
        let (lrc, txt) = lyrics::existing_lyrics(path);
        let mut n = 0;
        for (file, ext) in [(lrc, ".lrc"), (txt, ".txt")] {
            let Some(data) = file.and_then(|f| std::fs::read(f).ok()).filter(|d| !d.is_empty() && d.len() as u64 <= MAX_LYRICS) else { continue };
            for again in [false, true] {
                if self.stopped() {
                    return Err(STOPPED.into());
                }
                let phone = self.phone(true).await?;
                match beside(phone, there, ext, &data).await {
                    Ok(wrote) => n += wrote as usize,
                    Err(e) => match failure(&e) {
                        Failure::Connection(why) => {
                            self.lost(&why);
                            if again {
                                return Err(UNPLUGGED.into());
                            }
                            continue;
                        }
                        Failure::All(why) => return Err(why),
                        Failure::Song(why) => {
                            crate::applog::warning("Transfer", &format!("The lyrics of {path:?} were not copied: {why}"));
                        }
                    },
                }
                break;
            }
        }
        Ok(n)
    }

    /// Leaves the note for the phone's app: the new songs and, when `all`, the playlists, likes
    /// and dislikes.
    async fn tell(&mut self, all: bool) -> Result<(), String> {
        let order = self.order;
        let mut left_out = 0;
        if all {
            let codes = |v: &[String]| v.iter().filter_map(|p| self.new.get(p).or_else(|| order.there.get(p)).cloned()).collect::<Vec<_>>();
            for (name, songs) in &order.playlists {
                let known = codes(songs);
                left_out += songs.len() - known.len();
                self.gift.playlists.push((name.clone(), known));
            }
            (self.gift.liked, self.gift.disliked) = (codes(&order.liked), codes(&order.disliked));
        }
        if self.gift.is_empty() {
            return Ok(());
        }
        let text = self.gift.to_json();
        for again in [false, true] {
            let phone = self.phone(true).await?;
            let (name, n) = name_of(GIFT_NAME, phone.newest);
            phone.newest = n;
            let tray = Some(phone.tray);
            // (never cut off by the user's stop: it is what makes the copied songs show there)
            match phone.disk.write(tray, &name, text.len() as u64, text.as_bytes(), &AtomicBool::new(false), &mut |_| {}).await {
                Ok(()) => break,
                Err(e) => match failure(&e) {
                    Failure::Connection(why) if !again => self.lost(&why),
                    Failure::Connection(_) => return Err(UNPLUGGED.into()),
                    Failure::All(why) | Failure::Song(why) => return Err(why),
                },
            }
        }
        self.done.playlists = self.gift.playlists.len();
        self.done.left_out = left_out;
        (self.done.likes, self.done.dislikes) = (self.gift.liked.len(), self.gift.disliked.len());
        Ok(())
    }
}

/// Copies one song; the same file already there (an answer that was lost on its way) is kept.
async fn song(phone: &mut Phone, t: &Track, order: &Order, stop: &AtomicBool, sent: &mut (dyn FnMut(u64) + Send)) -> Result<Have, Failure> {
    let of = |e: Error| failure(&e);
    let place = clean_place(&place_of(t, &order.folders), &phone.shelf.extensions).ok_or_else(|| Failure::Song(NOT_A_SONG.into()))?;
    let mut parts: Vec<String> = place.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let wanted = parts.pop().unwrap_or_default();
    let mut file = std::fs::File::open(&t.path).map_err(|e| Failure::Song(format!("{CHANGED} ({e})")))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err(Failure::Song(CHANGED.into()));
    }
    let music: Vec<String> = phone.shelf.below.split('/').map(str::to_string).collect();
    let depth = music.len();
    let (dir, names) = phone.disk.made(&[music, parts].concat()).await.map_err(of)?;
    let ext = paths::extension(&wanted);
    let stem = &wanted[..wanted.len() - ext.len()];
    let mut n = 1;
    let (name, there) = loop {
        let name = if n == 1 { wanted.clone() } else { format!("{stem} ({n}){ext}") };
        match phone.disk.find(dir, &name).await.map_err(of)? {
            None => break (name, false),
            Some(e) if !e.folder && e.size == size => break (e.name, true),
            Some(_) => n += 1,
        }
    };
    if !there {
        if phone.shelf.inv.free.is_some_and(|f| f < size + KEEP_FREE) {
            return Err(Failure::All(FULL.into()));
        }
        let broken = AtomicBool::new(false);
        let source = Checked { file: &mut file, broken: &broken };
        let wrote = phone.disk.write(dir, &name, size, source, stop, sent).await;
        if broken.load(Ordering::Relaxed) {
            // (this computer's file, not the phone)
            return Err(Failure::Song(CHANGED.into()));
        }
        wrote.map_err(of)?;
        phone.shelf.inv.free = phone.shelf.inv.free.map(|f| f.saturating_sub(size));
    }
    let path = [&[phone.shelf.folder.clone()][..], &names[depth..], &[name.clone()]].concat().join("/");
    Ok(Have {
        code: song_hash(&path),
        title: t.title.clone(),
        artist: artist_of(t).to_string(),
        album: t.album.clone(),
        disc: t.disc,
        track: t.track,
        duration: t.duration,
        size: size as i64,
        file: name,
        lyrics: false,
        path,
    })
}

/// A file of this computer; `broken` says that it was this side that could not be read.
struct Checked<'a> {
    file: &'a mut std::fs::File,
    broken: &'a AtomicBool,
}

impl Read for Checked<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.file.read(buf) {
            Ok(n) if n > 0 || buf.is_empty() => Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Err(e),
            r => {
                self.broken.store(true, Ordering::Relaxed);
                r
            }
        }
    }
}

/// Writes a lyrics file beside the phone's song at `there`, unless there is one.
async fn beside(phone: &mut Phone, there: &str, ext: &str, data: &[u8]) -> Result<bool, Error> {
    let Some(mut parts) = phone.shelf.place(there) else { return Ok(false) };
    let song = parts.pop().unwrap_or_default();
    let name = format!("{}{ext}", &song[..song.len() - paths::extension(&song).len()]);
    if parts.is_empty() {
        return Ok(false); // (Android takes no files at the top of a storage)
    }
    let Some(dir) = phone.disk.at(&parts).await? else { return Ok(false) };
    if phone.disk.find(Some(dir), &name).await?.is_some() {
        return Ok(false);
    }
    phone.disk.write(Some(dir), &name, data.len() as u64, data, &AtomicBool::new(false), &mut |_| {}).await.map(|_| true)
}
