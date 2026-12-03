//! Moving files to the system's Recycle Bin or Trash (2.6, item 1ab: Delete Song…, Delete
//! Album…; Python `realhires/trash.py`, which describes each system's way).
//!
//! Windows: `SHFileOperationW` (`FO_DELETE`, `FOF_ALLOWUNDO`, silent, with
//! `FOF_WANTNUKEWARNING` so Windows asks before it would delete a file for good), declared
//! here against shell32 (no new dependency). macOS: `-[NSFileManager
//! trashItemAtURL:resultingItemURL:error:]` through the Objective-C runtime. Linux and other
//! systems: the freedesktop.org Trash specification 1.0 (the home trash, else the top
//! directory's `.Trash/$uid` or `.Trash-$uid`; a file whose file system has neither is
//! refused). `$REALHIRES_TRASH` (tests) is used as the home trash for every file on every
//! system. The pure parts are checked against Python's answers (`python_delete.json`).
//!
//! Delete Song…'s "Delete the files permanently" (2.6, Rust app only: `How::Permanent`)
//! removes the same files and folders for good instead (`remove_for_good()`), never
//! touching any Trash or `$REALHIRES_TRASH`.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::{abspath, extension, file_name, parent};

pub const TRASH_ENV: &str = "REALHIRES_TRASH";
pub const INFO_SUFFIX: &str = ".trashinfo";
pub const SIDECAR_EXTS: [&str; 2] = [".lrc", ".txt"];
pub const JUNK_NAMES: [&str; 4] = [".ds_store", "thumbs.db", "desktop.ini", ".directory"];
pub const MAX_NAMES: usize = 10000;

pub const RECYCLE_BIN: &str = "Recycle Bin";
pub const TRASH: &str = "Trash";

pub const NO_TRASH: &str = "Its drive has no Trash folder that it could be moved to, so it was left where it is.";
pub const CANCELLED: &str = "Moving it was cancelled, so it was left where it is.";
pub const NO_NAME: &str = "The Trash has no free name for it.";
pub const NOT_MOVED: &str = "The system did not move it.";
pub const MESSAGES: [&str; 4] = [NO_TRASH, CANCELLED, NO_NAME, NOT_MOVED];

/// A refusal of ours: a full sentence (Python `TrashError`).
#[derive(Debug)]
pub struct TrashError(pub &'static str);

impl std::fmt::Display for TrashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for TrashError {}

fn trash_error(message: &'static str) -> io::Error {
    io::Error::other(TrashError(message))
}

/// What the system calls the place: "Recycle Bin" on Windows, else "Trash".
pub fn bin_name() -> &'static str {
    if cfg!(windows) {
        RECYCLE_BIN
    } else {
        TRASH
    }
}

// ----------------------------------------------------------------- pure parts ---

fn safe(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// The `Path=` value's escaping: every byte but ASCII letters, digits, `-._~` and `/` as
/// `%XX` (Python `encode_path`).
pub fn encode_bytes(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len());
    for &b in data {
        if safe(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn encode_path(path: &str) -> String {
    encode_bytes(path.as_bytes())
}

/// `DeletionDate=`'s value, local time: YYYY-MM-DDThh:mm:ss.
pub fn deletion_date(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> String {
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

/// The text of a `.trashinfo` file.
pub fn info_text(path_value: &str, date: &str) -> String {
    format!("[Trash Info]\nPath={path_value}\nDeletionDate={date}\n")
}

/// The name in the trash's `files/` at the n-th try: the name, then `name.2`, `name.3`…
pub fn trash_name(name: &str, n: usize) -> String {
    if n <= 1 {
        name.to_string()
    } else {
        format!("{name}.{n}")
    }
}

/// `Path=` for `path` (absolute, with "/"): the path itself in the home trash, the path
/// relative to `topdir` in a top directory's trash.
pub fn info_path_value(path: &str, topdir: Option<&str>) -> String {
    if let Some(top) = topdir.filter(|t| !t.is_empty()) {
        let top = top.trim_end_matches('/');
        if let Some(rest) = path.strip_prefix(&format!("{top}/")) {
            return encode_path(rest);
        }
    }
    encode_path(path)
}

fn stem_of(name: &str) -> &str {
    &name[..name.len() - extension(name).len()]
}

/// The lyrics files that belong to the song `name` alone among the file names `names` of
/// its folder (Python `own_sidecars`): `<stem>.lrc` and `<stem>.txt`, unless another file
/// with the same stem stays (`going`: the songs deleted with it).
pub fn own_sidecars(name: &str, names: &[String], going: &[String]) -> Vec<String> {
    let stem = stem_of(name);
    let mut out = vec![];
    for ext in SIDECAR_EXTS {
        let side = format!("{stem}{ext}");
        if side == name || !names.contains(&side) {
            continue;
        }
        let shared = names.iter().any(|n| {
            *n != side
                && n != name
                && !going.contains(n)
                && stem_of(n) == stem
                && !SIDECAR_EXTS.contains(&extension(n).to_ascii_lowercase().as_str())
        });
        if !shared {
            out.push(side);
        }
    }
    out
}

/// Whether a folder holding the files `names` counts as empty: nothing, or only what a
/// system leaves by itself.
pub fn left_empty(names: &[String]) -> bool {
    names.iter().all(|n| JUNK_NAMES.contains(&n.to_ascii_lowercase().as_str()))
}

// ------------------------------------------------------------ moving one file ---

/// The test trash folder (`$REALHIRES_TRASH`), or None.
pub fn test_trash() -> Option<PathBuf> {
    std::env::var_os(TRASH_ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Move the file or folder `path` to the Recycle Bin or Trash; where it went when that is
/// known (the freedesktop layout). An error leaves it where it is (a `TrashError` with a
/// full sentence, or the system's own).
pub fn move_to_trash(path: &str) -> io::Result<Option<PathBuf>> {
    let path = abspath(path);
    std::fs::symlink_metadata(&path)?;
    if let Some(test) = test_trash() {
        return put(&path, &test, None, true).map(Some);
    }
    #[cfg(windows)]
    return win::delete(&path).map(|_| None);
    #[cfg(target_os = "macos")]
    return mac::trash(&path).map(|_| None);
    #[cfg(all(unix, not(target_os = "macos")))]
    return freedesktop(&path).map(Some);
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: *mut c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 0x0003;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;
    const FOF_WANTNUKEWARNING: u16 = 0x4000;

    pub fn delete(path: &str) -> io::Result<()> {
        // a list of paths: each ends with a NUL, the list with another
        let mut from: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().collect();
        from.push(0);
        from.push(0);
        let mut op = ShFileOpStructW {
            hwnd: std::ptr::null_mut(),
            w_func: FO_DELETE,
            p_from: from.as_ptr(),
            p_to: std::ptr::null(),
            f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING,
            f_any_operations_aborted: 0,
            h_name_mappings: std::ptr::null_mut(),
            lpsz_progress_title: std::ptr::null(),
        };
        // SAFETY: `op` and the NUL-terminated list it points at live until the call returns
        let code = unsafe { SHFileOperationW(&mut op) };
        match code {
            0 => {}
            // access denied, sharing or lock violation, DE_ACCESSDENIEDSRC: in use (embed::in_use)
            5 | 0x78 => return Err(io::Error::from_raw_os_error(5)),
            // a sharing or lock violation: "in use" (embed::in_use() knows 32)
            32 | 33 => return Err(io::Error::from_raw_os_error(32)),
            _ => return Err(io::Error::other(format!("{} ({code:#x})", io::Error::from_raw_os_error(code)))),
        }
        if op.f_any_operations_aborted != 0 {
            return Err(super::trash_error(super::CANCELLED));
        }
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(super::trash_error(super::NOT_MOVED));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::io;

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[link(name = "Foundation", kind = "framework")]
    extern "C" {}

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }

    fn class(name: &str) -> Id {
        let c = CString::new(name).unwrap();
        // SAFETY: a NUL-terminated name
        unsafe { objc_getClass(c.as_ptr()) }
    }

    fn sel(name: &str) -> Sel {
        let c = CString::new(name).unwrap();
        // SAFETY: a NUL-terminated name
        unsafe { sel_registerName(c.as_ptr()) }
    }

    pub fn trash(path: &str) -> io::Result<()> {
        // objc_msgSend called through the exact prototype of each message (required on arm64)
        // SAFETY: each transmute gives objc_msgSend the signature of the method it sends
        unsafe {
            let send0: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_str: extern "C" fn(Id, Sel, *const c_char) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_id: extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_trash: extern "C" fn(Id, Sel, Id, *mut Id, *mut Id) -> bool =
                std::mem::transmute(objc_msgSend as *const ());
            let send_text: extern "C" fn(Id, Sel) -> *const c_char = std::mem::transmute(objc_msgSend as *const ());
            let send_void: extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
            let pool = send0(class("NSAutoreleasePool"), sel("new"));
            let c = CString::new(path).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            let text = send_str(class("NSString"), sel("stringWithUTF8String:"), c.as_ptr());
            let url = send_id(class("NSURL"), sel("fileURLWithPath:"), text);
            let manager = send0(class("NSFileManager"), sel("defaultManager"));
            let mut error: Id = std::ptr::null_mut();
            let ok = send_trash(manager, sel("trashItemAtURL:resultingItemURL:error:"), url, std::ptr::null_mut(), &mut error);
            let mut why = String::new();
            if !ok && !error.is_null() {
                let desc = send0(error, sel("localizedDescription"));
                if !desc.is_null() {
                    let raw = send_text(desc, sel("UTF8String"));
                    if !raw.is_null() {
                        why = CStr::from_ptr(raw).to_string_lossy().into_owned();
                    }
                }
            }
            send_void(pool, sel("drain"));
            if !ok {
                return Err(if why.is_empty() { super::trash_error(super::NOT_MOVED) } else { io::Error::other(why) });
            }
        }
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(super::trash_error(super::NOT_MOVED));
        }
        Ok(())
    }
}

#[cfg(unix)]
extern "C" {
    fn getuid() -> u32;
}

#[cfg(all(unix, not(target_os = "macos")))]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let mut p = PathBuf::from(abspath(&path.to_string_lossy()));
    loop {
        if let Ok(m) = std::fs::symlink_metadata(&p) {
            return Some(m.dev());
        }
        if !p.pop() {
            return None;
        }
    }
}

/// `$XDG_DATA_HOME/Trash` (default `~/.local/share/Trash`).
pub fn home_trash() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        home.join(".local").join("share")
    });
    data.join("Trash")
}

/// The top directory (mount point) of the file system holding `path`.
#[cfg(unix)]
pub fn topdir(path: &str) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let dev = std::fs::symlink_metadata(path)?.dev();
    let mut cur = parent(&abspath(path));
    loop {
        let up = parent(&cur);
        if up.is_empty() || up == cur {
            return Ok(cur);
        }
        match std::fs::symlink_metadata(&up) {
            Ok(m) if m.dev() == dev => cur = up,
            _ => return Ok(cur),
        }
    }
}

/// The trash folder of the top directory `top` (Python `top_trash`).
#[cfg(unix)]
pub fn top_trash(top: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    // SAFETY: getuid never fails
    let uid = unsafe { getuid() };
    let make = |p: &Path| std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p);
    let admin = Path::new(top).join(".Trash");
    if let Ok(m) = std::fs::symlink_metadata(&admin) {
        if m.is_dir() && m.permissions().mode() & 0o1000 != 0 {
            let mine = admin.join(uid.to_string());
            if make(&mine).is_ok() {
                if let Ok(m) = std::fs::symlink_metadata(&mine) {
                    if m.is_dir() && m.uid() == uid {
                        return Ok(mine);
                    }
                }
            }
        }
    }
    let own = Path::new(top).join(format!(".Trash-{uid}"));
    if make(&own).is_ok() {
        if let Ok(m) = std::fs::symlink_metadata(&own) {
            if m.is_dir() && m.uid() == uid {
                return Ok(own);
            }
        }
    }
    Err(trash_error(NO_TRASH))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn freedesktop(path: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let dev = std::fs::symlink_metadata(path)?.dev();
    let home = home_trash();
    if device(&home) == Some(dev) {
        return put(path, &home, None, false);
    }
    let top = topdir(path)?;
    let trash = top_trash(&top)?;
    put(path, &trash, Some(&top), false)
}

#[cfg(unix)]
fn path_bytes(path: &str) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::new(path).as_bytes().to_vec()
}

#[cfg(not(unix))]
fn path_bytes(path: &str) -> Vec<u8> {
    path.replace('\\', "/").into_bytes()
}

fn local_date() -> String {
    use chrono::{Datelike, Timelike};
    let t = chrono::Local::now();
    deletion_date(t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second())
}

/// Write the `.trashinfo` first (create_new, so two programs never take one name), then
/// move the file into `files/` under the same name; the info file goes again when the move
/// fails.
fn put(path: &str, trash: &Path, top: Option<&str>, test: bool) -> io::Result<PathBuf> {
    let files = trash.join("files");
    let info = trash.join("info");
    for dir in [&files, &info] {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(dir)?;
    }
    let bytes = path_bytes(path);
    let value = match top {
        Some(t) => {
            let prefix = format!("{}/", t.trim_end_matches('/'));
            match bytes.strip_prefix(prefix.as_bytes()) {
                Some(rest) => encode_bytes(rest),
                None => encode_bytes(&bytes),
            }
        }
        None => encode_bytes(&bytes),
    };
    let text = info_text(&value, &local_date());
    let base = file_name(path);
    for n in 1..=MAX_NAMES {
        let name = trash_name(&base, n);
        let target = files.join(&name);
        if std::fs::symlink_metadata(&target).is_ok() {
            continue;
        }
        let info_file = info.join(format!("{name}{INFO_SUFFIX}"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut fh = match opts.open(&info_file) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        use std::io::Write;
        let written = fh.write_all(text.as_bytes());
        drop(fh);
        let moved = written.and_then(|_| match std::fs::rename(path, &target) {
            Err(e) if test && e.kind() == io::ErrorKind::CrossesDevices => copy_away(Path::new(path), &target),
            other => other,
        });
        if let Err(e) = moved {
            let _ = std::fs::remove_file(&info_file);
            return Err(e);
        }
        return Ok(target);
    }
    Err(trash_error(NO_NAME))
}

/// Only the test folder may sit on another file system: copy, then remove.
fn copy_away(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(from)?.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_away(&e.path(), &to.join(e.file_name()))?;
        }
        std::fs::remove_dir(from)
    } else {
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)
    }
}

// ------------------------------------------------------------ deleting for good ---

/// Remove the file, or the folder left empty, `path` for good (Delete Song… with "Delete
/// the files permanently", 2.6): a file (or a link) with `remove_file`; a folder only when
/// it holds nothing but what `left_empty()` allows, which goes first, then the folder with
/// `remove_dir` (never `remove_dir_all`). Nothing goes to any Trash. An error leaves it
/// where it is (a folder holding anything else: `DirectoryNotEmpty`, before anything in it
/// is removed).
pub fn remove_for_good(path: &str) -> io::Result<()> {
    let path = abspath(path);
    if !std::fs::symlink_metadata(&path)?.is_dir() {
        return std::fs::remove_file(&path);
    }
    let names = list(&path)?;
    if !left_empty(&names) {
        return Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty));
    }
    for name in names {
        std::fs::remove_file(Path::new(&path).join(name))?;
    }
    std::fs::remove_dir(&path)
}

// --------------------------------------------------------------- Delete Song… ---

/// Where Delete Song… sends the files: the Recycle Bin or Trash (the default), or nowhere
/// ("Delete the files permanently", 2.6, Rust app only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Trash,
    Permanent,
}

/// What Delete Song… did (Python `DeleteOutcome`; `how` is the Rust app's alone).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeleteOutcome {
    /// songs that went (or were gone already)
    pub moved: Vec<String>,
    /// (song, why) left where they are
    pub refused: Vec<(String, String)>,
    /// their own lyrics files, gone with them
    pub sidecars: Vec<String>,
    /// song folders left empty, gone too
    pub folders: Vec<String>,
    /// to the Trash, or deleted for good
    pub how: How,
}

/// Why a file was not moved, in a few words (our sentence, else the system's).
pub fn reason(e: &io::Error) -> String {
    if let Some(inner) = e.get_ref() {
        if let Some(t) = inner.downcast_ref::<TrashError>() {
            return t.0.to_string();
        }
        return inner.to_string();
    }
    let text = e.to_string();
    // "Permission denied (os error 13)": the words without the number, as Python's strerror
    match text.rfind(" (os error ") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}

fn norm(path: &str) -> String {
    let p = abspath(path);
    let p = p.trim_end_matches(['/', '\\']).to_string();
    if cfg!(windows) {
        p.to_lowercase()
    } else {
        p
    }
}

/// Whether `folder` lies strictly inside one of the library folders `roots`.
fn inside(folder: &str, roots: &[String]) -> bool {
    let f = norm(folder);
    roots.iter().map(|r| norm(r)).any(|r| !r.is_empty() && f != r && f.starts_with(&format!("{r}{}", std::path::MAIN_SEPARATOR)))
}

fn list(folder: &str) -> io::Result<Vec<String>> {
    Ok(std::fs::read_dir(folder)?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
}

/// Delete Song… (Python `delete_songs`): each song to the Trash with its own lyrics files,
/// through `embed::retrying()` (a song the player holds is let go of); then each song
/// folder inside the library folders `roots` that is left empty. With `How::Permanent` the
/// same files and folders are removed for good (`remove_for_good()`) instead. Never fails:
/// a song the system refuses stays and is named in `refused`.
pub fn delete_songs(paths: &[String], roots: &[String], how: How) -> DeleteOutcome {
    match how {
        How::Trash => delete_songs_with(paths, roots, how, &mut |p| move_to_trash(p).map(|_| ())),
        How::Permanent => delete_songs_with(paths, roots, how, &mut |p| remove_for_good(p)),
    }
}

/// `delete_songs()` with `mover` doing each file and folder (`how` only names the way in
/// the outcome and the log).
pub fn delete_songs_with(
    paths: &[String],
    roots: &[String],
    how: How,
    mover: &mut dyn FnMut(&str) -> io::Result<()>,
) -> DeleteOutcome {
    let mut out = DeleteOutcome { how, ..Default::default() };
    let mut seen = HashSet::new();
    // by folder, in the order of the first song of each
    let mut by_folder: BTreeMap<usize, (String, Vec<String>)> = BTreeMap::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for p in paths.iter().filter(|p| !p.is_empty()).map(|p| abspath(p)) {
        if !seen.insert(p.clone()) {
            continue;
        }
        let folder = parent(&p);
        let k = *index.entry(folder.clone()).or_insert_with(|| by_folder.len());
        by_folder.entry(k).or_insert_with(|| (folder, vec![])).1.push(p);
    }
    let bin = bin_name();
    // the log says which way the files went
    let not_done = match how {
        How::Trash => format!("not moved to the {bin}"),
        How::Permanent => "not deleted permanently".to_string(),
    };
    for (_, (folder, songs)) in by_folder {
        let names = list(&folder).unwrap_or_default();
        let going: Vec<String> = songs.iter().map(|s| file_name(s)).collect();
        let mut went = false;
        for song in &songs {
            if std::fs::symlink_metadata(song).is_ok() {
                if let Err(e) = crate::embed::retrying(&[song.as_str()], None, || mover(song)) {
                    let why = reason(&e);
                    crate::applog::warning("delete", &format!("{song}: {not_done}: {why}"));
                    out.refused.push((song.clone(), why));
                    continue;
                }
            }
            out.moved.push(song.clone());
            went = true;
            for side in own_sidecars(&file_name(song), &names, &going) {
                let side_path = Path::new(&folder).join(&side).to_string_lossy().into_owned();
                match crate::embed::retrying(&[side_path.as_str()], None, || mover(&side_path)) {
                    Ok(()) => out.sidecars.push(side_path),
                    Err(e) => {
                        crate::applog::warning("delete", &format!("{side_path}: {not_done}: {}", reason(&e)));
                    }
                }
            }
        }
        if went && inside(&folder, roots) {
            let Ok(left) = list(&folder) else { continue };
            if left_empty(&left) {
                // (on Windows an indexer may hold the folder for a moment)
                match crate::embed::retrying(&[folder.as_str()], None, || mover(&folder)) {
                    Ok(()) => out.folders.push(folder.clone()),
                    Err(e) => {
                        crate::applog::warning(
                            "delete",
                            &format!("{folder}: the empty folder was {not_done}: {}", reason(&e)),
                        );
                    }
                }
            }
        }
    }
    if !out.moved.is_empty() {
        let all: Vec<String> = out.moved.iter().chain(&out.sidecars).chain(&out.folders).cloned().collect();
        let done = match how {
            How::Trash => format!("Moved to the {bin}"),
            How::Permanent => format!("Deleted permanently, not moved to the {bin}"),
        };
        crate::applog::info("delete", &format!("{done}: {}", all.join("\n")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests set $REALHIRES_TRASH, which the process shares.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_pure_parts() {
        assert_eq!(encode_path("/home/a b/Ünï 日本.flac"), "/home/a%20b/%C3%9Cn%C3%AF%20%E6%97%A5%E6%9C%AC.flac");
        assert_eq!(encode_path("/m/100% #1?;+&=~_-.!*'()"), "/m/100%25%20%231%3F%3B%2B%26%3D~_-.%21%2A%27%28%29");
        assert_eq!(info_text("/x", &deletion_date(2026, 12, 3, 4, 5, 6)), "[Trash Info]\nPath=/x\nDeletionDate=2026-12-03T04:05:06\n");
        assert_eq!(trash_name("a.flac", 1), "a.flac");
        assert_eq!(trash_name("a.flac", 3), "a.flac.3");
        assert_eq!(info_path_value("/media/usb/Music/a b.flac", Some("/media/usb")), "Music/a%20b.flac");
        assert_eq!(info_path_value("/media/usb/Music/a.flac", Some("/media/other")), "/media/usb/Music/a.flac");
        let names = s(&["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "cover.jpg"]);
        assert_eq!(own_sidecars("01 A.flac", &names, &s(&["01 A.flac"])), s(&["01 A.lrc", "01 A.txt"]));
        assert!(own_sidecars("02 B.flac", &names, &s(&["02 B.flac"])).is_empty(), "the MP3 shares the lyrics");
        assert_eq!(own_sidecars("02 B.flac", &names, &s(&["02 B.flac", "02 B.mp3"])), s(&["02 B.lrc"]));
        assert!(left_empty(&[]) && left_empty(&s(&[".DS_Store", "Thumbs.db"])) && !left_empty(&s(&["cover.jpg"])));
    }

    /// The freedesktop layout in a test folder: the info file names the original place and
    /// the time, a second file of the same name takes `name.2`, a folder moves too, and a
    /// file that is not there is an error that leaves no info file behind.
    #[test]
    fn moving_into_a_test_trash() {
        let _env = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music").join("Album");
        std::fs::create_dir_all(&music).unwrap();
        let trash = tmp.join("Trash");
        std::env::set_var(TRASH_ENV, &trash);
        let song = music.join("01 Song.flac");
        std::fs::write(&song, b"one").unwrap();
        let first = move_to_trash(&song.to_string_lossy()).unwrap().unwrap();
        assert_eq!(first, trash.join("files").join("01 Song.flac"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert!(!song.exists());
        let info = std::fs::read_to_string(trash.join("info").join("01 Song.flac.trashinfo")).unwrap();
        let want = format!("Path={}\n", encode_bytes(&path_bytes(&song.to_string_lossy())));
        assert!(info.starts_with("[Trash Info]\n") && info.contains(&want), "{info}");
        let date = info.lines().nth(2).unwrap().strip_prefix("DeletionDate=").unwrap();
        assert_eq!(date.len(), 19, "{date}");
        std::fs::write(&song, b"two").unwrap();
        let second = move_to_trash(&song.to_string_lossy()).unwrap().unwrap();
        assert_eq!(second, trash.join("files").join("01 Song.flac.2"));
        assert!(trash.join("info").join("01 Song.flac.2.trashinfo").is_file());
        assert!(move_to_trash(&song.to_string_lossy()).is_err());
        assert!(!trash.join("info").join("01 Song.flac.3.trashinfo").exists());
        let folder = move_to_trash(&music.to_string_lossy()).unwrap().unwrap();
        assert_eq!(folder, trash.join("files").join("Album"));
        assert!(!music.exists());
        std::env::remove_var(TRASH_ENV);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Delete Song… on a folder: the song and its own lyrics go, the lyrics another song
    /// shares and the cover stay; deleting the last song moves the folder left empty, but
    /// never a library folder itself; a refused song is named and the others still go.
    #[test]
    fn deleting_songs_with_their_lyrics_and_empty_folders() {
        let _env = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-trash-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("Music");
        let album = root.join("Artist").join("Album");
        let single = root.join("Single");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::create_dir_all(&single).unwrap();
        for n in ["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "cover.jpg"] {
            std::fs::write(album.join(n), n).unwrap();
        }
        std::fs::write(single.join("Only.flac"), b"x").unwrap();
        std::fs::write(single.join(".DS_Store"), b"x").unwrap();
        std::fs::write(root.join("Loose.flac"), b"x").unwrap();
        let trash = tmp.join("Trash");
        std::env::set_var(TRASH_ENV, &trash);
        let p = |d: &Path, n: &str| d.join(n).to_string_lossy().into_owned();
        let roots = vec![root.to_string_lossy().into_owned()];
        let songs = vec![p(&album, "01 A.flac"), p(&album, "02 B.flac"), p(&single, "Only.flac"), p(&root, "Loose.flac")];
        let mut refuse = |path: &str| -> io::Result<()> {
            if path.ends_with("02 B.flac") {
                return Err(io::Error::other("read-only")); // (PermissionDenied would be "in use" on Windows)
            }
            move_to_trash(path).map(|_| ())
        };
        let out = delete_songs_with(&songs, &roots, How::Trash, &mut refuse);
        assert_eq!(out.how, How::Trash);
        assert_eq!(out.moved, vec![songs[0].clone(), songs[2].clone(), songs[3].clone()]);
        assert_eq!(out.refused, vec![(songs[1].clone(), "read-only".to_string())]);
        assert_eq!(out.sidecars, vec![p(&album, "01 A.lrc"), p(&album, "01 A.txt")]);
        assert_eq!(out.folders, vec![single.to_string_lossy().into_owned()], "the root itself stays");
        let mut left = list(&album.to_string_lossy()).unwrap();
        left.sort();
        assert_eq!(left, s(&["02 B.flac", "02 B.lrc", "02 B.mp3", "cover.jpg"]));
        assert!(root.is_dir() && !single.exists());
        assert!(trash.join("files").join("Single").join(".DS_Store").is_file());
        std::env::remove_var(TRASH_ENV);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Delete Song… with "Delete the files permanently" (2.6, Rust app only): the same
    /// songs, own lyrics files and emptied folders as the Trash way go, but for good; the
    /// lyrics another song shares, the cover and the library folder stay; the test trash
    /// folder is never made; a refused song stays and is named.
    #[test]
    fn deleting_songs_permanently_skips_the_trash() {
        let _env = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-trash-perm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("Music");
        let album = root.join("Artist").join("Album");
        let single = root.join("Single");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::create_dir_all(&single).unwrap();
        for n in ["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "03 C.flac", "cover.jpg"] {
            std::fs::write(album.join(n), n).unwrap();
        }
        std::fs::write(single.join("Only.flac"), b"x").unwrap();
        std::fs::write(single.join("Only.lrc"), b"x").unwrap();
        std::fs::write(single.join("Thumbs.db"), b"x").unwrap();
        std::fs::write(root.join("Loose.flac"), b"x").unwrap();
        let trash = tmp.join("Trash");
        std::env::set_var(TRASH_ENV, &trash);
        let p = |d: &Path, n: &str| d.join(n).to_string_lossy().into_owned();
        let roots = vec![root.to_string_lossy().into_owned()];
        let songs = vec![p(&album, "01 A.flac"), p(&album, "02 B.flac"), p(&single, "Only.flac"), p(&root, "Loose.flac")];
        let out = delete_songs(&songs, &roots, How::Permanent);
        assert_eq!(out.how, How::Permanent);
        assert_eq!(out.moved, songs, "{out:?}");
        assert!(out.refused.is_empty(), "{out:?}");
        assert_eq!(out.sidecars, vec![p(&album, "01 A.lrc"), p(&album, "01 A.txt"), p(&single, "Only.lrc")]);
        assert_eq!(out.folders, vec![single.to_string_lossy().into_owned()], "the root itself stays");
        let mut left = list(&album.to_string_lossy()).unwrap();
        left.sort();
        assert_eq!(left, s(&["02 B.lrc", "02 B.mp3", "03 C.flac", "cover.jpg"]), "the MP3 keeps its lyrics");
        assert!(root.is_dir() && !single.exists() && !root.join("Loose.flac").exists());
        assert!(!trash.exists(), "nothing went to the test trash");

        // a refused song stays and is named; the other one still goes
        let mut refuse = |path: &str| -> io::Result<()> {
            if path.ends_with("02 B.mp3") {
                return Err(io::Error::other("read-only"));
            }
            remove_for_good(path)
        };
        let two = vec![p(&album, "02 B.mp3"), p(&album, "03 C.flac")];
        let out = delete_songs_with(&two, &roots, How::Permanent, &mut refuse);
        assert_eq!(out.moved, vec![two[1].clone()]);
        assert_eq!(out.refused, vec![(two[0].clone(), "read-only".to_string())]);
        assert!(album.join("02 B.mp3").is_file() && album.join("02 B.lrc").is_file() && !album.join("03 C.flac").exists());

        // one file or folder: a missing file is refused with the system's sentence, a
        // folder holding anything but what a system leaves is not touched at all
        let missing = p(&album, "04 Gone.flac");
        let e = remove_for_good(&missing).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        let why = reason(&e);
        assert!(!why.is_empty() && !why.contains("os error"), "{why}");
        #[cfg(unix)]
        assert_eq!(why, "No such file or directory");
        std::fs::write(album.join("Desktop.ini"), b"x").unwrap();
        let e = remove_for_good(&album.to_string_lossy()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::DirectoryNotEmpty);
        assert!(album.join("Desktop.ini").is_file() && album.join("cover.jpg").is_file());
        std::fs::remove_file(album.join("02 B.mp3")).unwrap();
        std::fs::remove_file(album.join("02 B.lrc")).unwrap();
        std::fs::remove_file(album.join("cover.jpg")).unwrap();
        remove_for_good(&album.to_string_lossy()).unwrap();
        assert!(!album.exists() && album.parent().unwrap().is_dir());
        assert!(!trash.exists(), "nothing went to the test trash");
        std::env::remove_var(TRASH_ENV);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
