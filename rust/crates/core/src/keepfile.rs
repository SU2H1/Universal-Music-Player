//! The files the app keeps for the user (2.38.1): player.json, settings.json, the profiles,
//! the listening services, the add-ons' list, the genre map, the recaps and the themes.
//!
//! * [`load()`] never takes a damaged file for an empty one.  A file that is not JSON is moved
//!   aside as `<name>.damaged-<time>` (nothing the user had is deleted), and the copy made at
//!   the last good start (`<name>.bak`) takes its place.  A file that cannot be opened (another
//!   program holds it, the drive has an error) is tried again for half a second, then the copy
//!   is used and the file stays; [`save()`] moves it aside before it writes, instead of
//!   writing over it.  What happened is told once through [`take_notices()`].
//! * [`write()`] writes through a temporary file which has reached the disk before it takes the
//!   old one's place, so a crash or a power cut leaves the old file or the new one, never half
//!   of one.  [`create()`] and [`sync()`] do the same for the writers of songs.

use std::collections::HashSet;
use std::io::{Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::json::{self, Value};

/// How often and how far apart a file that cannot be opened is tried again.
const TRIES: u32 = 10;
const TRY_GAP: Duration = Duration::from_millis(50);

/// What `load()` found.
#[derive(Clone, Debug, PartialEq)]
pub enum Loaded {
    /// there is no such file
    Missing,
    Read(Value),
    /// the file was damaged or could not be opened: the copy of the last good start
    Restored(Value),
    /// the file was damaged or could not be opened, and there is no copy
    Lost,
}

impl Loaded {
    pub fn value(self) -> Option<Value> {
        match self {
            Loaded::Read(v) | Loaded::Restored(v) => Some(v),
            Loaded::Missing | Loaded::Lost => None,
        }
    }
}

/// A file that could not be used, for the app to tell the user about once.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub file: PathBuf,
    /// where the damaged file is kept now (None: it stays where it is until the next save)
    pub kept_as: Option<PathBuf>,
    /// the copy of the last good start is used
    pub restored: bool,
}

static NOTICES: Mutex<Vec<Notice>> = Mutex::new(Vec::new());
/// Files that could not be opened or moved aside: `save()` moves them aside first.
static UNREAD: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The notices since the last call.
pub fn take_notices() -> Vec<Notice> {
    std::mem::take(&mut *NOTICES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn mark_unread(path: &Path, on: bool) {
    let mut set = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        set.get_or_insert_with(HashSet::new).insert(path.to_path_buf());
    } else if let Some(s) = set.as_mut() {
        s.remove(path);
    }
}

fn is_unread(path: &Path) -> bool {
    UNREAD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(path))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

/// The copy of `path` made at the last good start.
pub fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

/// Forget the copy of `path` (it holds something the user has just taken away, such as a
/// listening service's sign-in).
pub fn forget_backup(path: &Path) {
    let _ = std::fs::remove_file(backup_path(path));
}

enum Text {
    Missing,
    Text(String),
    Damaged,
    Unreadable(Error),
}

fn read(path: &Path, tries: u32) -> Text {
    let mut left = tries.max(1);
    loop {
        let mut bytes = vec![];
        match std::fs::File::open(path).and_then(|mut f| f.read_to_end(&mut bytes)) {
            Ok(_) => return String::from_utf8(bytes).map_or(Text::Damaged, Text::Text),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Text::Missing,
            Err(e) => {
                left -= 1;
                if left == 0 {
                    return Text::Unreadable(e);
                }
                std::thread::sleep(TRY_GAP);
            }
        }
    }
}

/// The JSON object in `text` (every file this module keeps is one).
fn object(text: &str) -> Option<Value> {
    json::parse(text).ok().filter(|v| v.as_object().is_some())
}

/// The file as it is now, changing and telling nothing: Ok(None) without one, Err when it is
/// damaged or cannot be opened.
pub fn peek(path: &Path) -> Result<Option<Value>, ()> {
    match read(path, 3) {
        Text::Missing => Ok(None),
        Text::Text(t) => object(&t).map(Some).ok_or(()),
        Text::Damaged | Text::Unreadable(_) => Err(()),
    }
}

/// Move a file that cannot be used beside its place, under a name nothing has yet.
fn set_aside(path: &Path) -> std::io::Result<PathBuf> {
    let now = crate::store::now() as i64;
    let mut aside = with_suffix(path, &format!(".damaged-{now}"));
    let mut n = 2;
    while aside.exists() {
        aside = with_suffix(path, &format!(".damaged-{now}-{n}"));
        n += 1;
    }
    std::fs::rename(path, &aside)?;
    Ok(aside)
}

/// Read a file the app keeps (see the module's text).
pub fn load(path: &Path) -> Loaded {
    let kept_as = match read(path, TRIES) {
        Text::Missing => {
            mark_unread(path, false);
            return Loaded::Missing;
        }
        Text::Text(text) => {
            if let Some(v) = object(&text) {
                mark_unread(path, false);
                let bak = backup_path(path);
                if std::fs::read(&bak).ok().as_deref() != Some(text.as_bytes()) {
                    let _ = write(&bak, &text);
                }
                return Loaded::Read(v);
            }
            set_aside(path).ok()
        }
        Text::Damaged => set_aside(path).ok(),
        Text::Unreadable(e) => {
            crate::applog::warning("files", &format!("{} could not be opened: {e}", path.display()));
            None
        }
    };
    mark_unread(path, kept_as.is_none());
    let bak = match read(&backup_path(path), TRIES) {
        Text::Text(t) => object(&t).map(|v| (t, v)),
        _ => None,
    };
    if let (Some(_), Some((text, _))) = (&kept_as, &bak) {
        let _ = write(path, text);
    }
    let notice = Notice { file: path.to_path_buf(), kept_as, restored: bak.is_some() };
    crate::applog::warning(
        "files",
        &format!(
            "{} could not be read; {}; {}",
            path.display(),
            match &notice.kept_as {
                Some(p) => format!("it is kept as {}", p.display()),
                None => "it stays where it is until the next save".into(),
            },
            if notice.restored { "the copy of the last start is used" } else { "there is no copy" }
        ),
    );
    NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push(notice);
    match bak {
        Some((_, v)) => Loaded::Restored(v),
        None => Loaded::Lost,
    }
}

/// Write a file the app keeps; one that `load()` could not open is moved aside first.
pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
    if is_unread(path) {
        match set_aside(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => mark_unread(path, false),
        }
    }
    write(path, text)
}

/// Whether an error of `sync()` means that the data did not reach the disk.  Some file systems
/// (network shares on macOS among them) cannot be asked at all, which is no reason to refuse
/// the file.
fn is_lost(e: &Error) -> bool {
    matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
        || e.raw_os_error() == Some(if cfg!(windows) { 1117 } else { 5 }) // an I/O error
}

/// Wait until what was written to `f` is on the disk.
pub fn sync(f: &std::fs::File) -> std::io::Result<()> {
    match f.sync_all() {
        Err(e) if is_lost(&e) => Err(e),
        _ => Ok(()),
    }
}

/// `sync()` for a file another program (FFmpeg) wrote.
pub fn sync_path(path: &Path) -> std::io::Result<()> {
    match std::fs::OpenOptions::new().append(true).open(path) {
        Ok(f) => sync(&f),
        Err(_) => Ok(()), // the rename that follows tells what is wrong
    }
}

/// Make the file `path`, which must not exist, with `data`, on the disk when this returns.
pub fn create(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(data)?;
    sync(&f)
}

/// Put `tmp` in the place of `path`.  On Windows a file another program has open for a moment
/// (an antivirus scanner, the search indexer) refuses that, so it is tried a few times; some
/// network and FAT drives cannot rename over a file, so there the old one moves away first and
/// comes back when the new one cannot take its place.
fn put_in_place(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut res = std::fs::rename(tmp, path);
    for _ in 0..if cfg!(windows) { 6 } else { 0 } {
        match &res {
            Err(e) if e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => {
                std::thread::sleep(TRY_GAP);
                res = std::fs::rename(tmp, path);
            }
            _ => break,
        }
    }
    let Err(e) = res else { return Ok(()) };
    if !path.is_file() {
        return Err(e);
    }
    let old = with_suffix(path, &format!(".{}.old", std::process::id()));
    std::fs::rename(path, &old)?;
    if let Err(e) = std::fs::rename(tmp, path) {
        let _ = std::fs::rename(&old, path);
        return Err(e);
    }
    let _ = std::fs::remove_file(&old);
    Ok(())
}

/// Write `text` as the file `path`, making its folder, through a temporary file beside it that
/// is on the disk before it takes the old one's place.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = with_suffix(path, &format!(".{}-{n}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp); // one a crash left, from a process of the same number
    let res = create(&tmp, text.as_bytes()).and_then(|_| put_in_place(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rhr-keepfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    fn mine(dir: &Path) -> Vec<Notice> {
        // other tests of this program may have notices of their own
        let mut all = NOTICES.lock().unwrap();
        let (got, rest) = std::mem::take(&mut *all).into_iter().partition(|n| n.file.starts_with(dir));
        *all = rest;
        got
    }

    #[test]
    fn a_damaged_file_is_kept_and_the_last_good_copy_takes_its_place() {
        let dir = folder("damaged");
        let file = dir.join("player.json");
        assert_eq!(load(&file), Loaded::Missing);
        assert_eq!(names(&dir), Vec::<String>::new());
        save(&file, "{\"a\": 1}\n").unwrap();
        assert_eq!(load(&file).value().unwrap().get("a").and_then(Value::as_i64), Some(1));
        assert_eq!(names(&dir), ["player.json", "player.json.bak"]);
        assert!(mine(&dir).is_empty());
        // the power went while it was written: half a file, zeros, nothing at all, other bytes
        for broken in [&b"{\"a\": 2, \"b"[..], &[0u8; 40], b"", b"[1]", &[0xFF, 0xFE, 0x41]] {
            std::fs::write(&file, broken).unwrap();
            let got = load(&file);
            assert!(matches!(got, Loaded::Restored(_)), "{broken:?}: {got:?}");
            assert_eq!(std::fs::read(&file).unwrap(), b"{\"a\": 1}\n", "the copy is the file again");
            let notice = mine(&dir).pop().expect("a notice");
            assert!(notice.restored && notice.file == file);
            assert_eq!(std::fs::read(notice.kept_as.unwrap()).unwrap(), broken, "what was there is kept");
        }
        // without a copy nothing is lost either
        forget_backup(&file);
        std::fs::write(&file, b"half").unwrap();
        assert_eq!(load(&file), Loaded::Lost);
        let notice = mine(&dir).pop().unwrap();
        assert!(!notice.restored);
        save(&file, "{}").unwrap();
        assert_eq!(std::fs::read(notice.kept_as.unwrap()).unwrap(), b"half");
        assert_eq!(std::fs::read(&file).unwrap(), b"{}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_not_written_over() {
        // (a folder of the file's name stands for a file no program can read: the tests run as
        // root in containers, whom permissions do not stop)
        let dir = folder("unread");
        let file = dir.join("player.json");
        save(&file, "{\"a\": 1}").unwrap();
        load(&file);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("inside"), b"theirs").unwrap();
        assert!(peek(&file).is_err());
        assert!(matches!(load(&file), Loaded::Restored(_)));
        let notice = mine(&dir).pop().unwrap();
        assert_eq!((notice.kept_as, notice.restored), (None, true));
        assert!(file.join("inside").exists(), "it stays where it is");
        save(&file, "{\"a\": 2}").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"{\"a\": 2}");
        let aside: Vec<String> = names(&dir).into_iter().filter(|n| n.contains(".damaged-")).collect();
        assert_eq!(aside.len(), 1, "moved aside by the save: {aside:?}");
        assert!(dir.join(&aside[0]).join("inside").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writing_leaves_only_the_file_and_a_failure_leaves_the_old_one() {
        let dir = folder("write");
        let file = dir.join("deep").join("a.json");
        write(&file, "1").unwrap();
        write(&file, "2").unwrap();
        assert_eq!(names(file.parent().unwrap()), ["a.json"]);
        assert_eq!(std::fs::read(&file).unwrap(), b"2");
        // a folder with files in it cannot be replaced by a file
        let taken = dir.join("taken");
        std::fs::create_dir(&taken).unwrap();
        std::fs::write(taken.join("x"), b"x").unwrap();
        assert!(write(&taken, "3").is_err());
        assert!(taken.join("x").exists());
        assert_eq!(names(&dir), ["deep", "taken"]);
        assert!(create(&file, b"4").is_err(), "create() never writes over a file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
