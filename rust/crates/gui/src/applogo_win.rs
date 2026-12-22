//! The app's logo on Windows (`applogo`): the window's icons (title bar and taskbar) and the
//! icon of the shortcuts to this program.

use std::path::{Path, PathBuf};

use realhires::taskbar as tb;
use windows::core::{w, Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop, FOLDERID_UserPinned, IShellLinkW, SHChangeNotify,
    SHGetKnownFolderPath, ShellExecuteExW, ShellLink, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHCNE_ASSOCCHANGED,
    SHCNE_UPDATEITEM, SHCNF_IDLIST, SHCNF_PATHW, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, GetSystemMetrics, SendMessageW, HICON, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SW_HIDE, WM_SETICON,
};

/// The window's icons.
pub struct Icons {
    hwnd: HWND,
    /// those set here (eframe sets the first ones)
    set: Vec<HICON>,
}

impl Icons {
    pub fn of(window: &impl winit::raw_window_handle::HasWindowHandle) -> Option<Icons> {
        match window.window_handle().ok()?.as_raw() {
            winit::raw_window_handle::RawWindowHandle::Win32(h) => Some(Icons { hwnd: HWND(h.hwnd.get() as *mut core::ffi::c_void), set: vec![] }),
            _ => None,
        }
    }

    /// Show `img` in the taskbar (the big icon) and the title bar (the small one).
    pub fn set(&mut self, img: &image::RgbaImage) {
        let before = std::mem::take(&mut self.set);
        for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            // SAFETY: the pixels are size * size * 4 bytes and the mask as many rows as CreateIcon reads
            unsafe {
                let size = GetSystemMetrics(metric).max(16) as u32;
                let rgba = image::imageops::resize(img, size, size, image::imageops::FilterType::Lanczos3).into_raw();
                let (and, bgra) = (tb::and_mask(&rgba, size), tb::icon_bgra(&rgba));
                if let Ok(icon) = CreateIcon(None, size as i32, size as i32, 1, 32, and.as_ptr(), bgra.as_ptr()) {
                    SendMessageW(self.hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
                    self.set.push(icon);
                }
            }
        }
        if self.set.len() == 2 {
            for icon in before {
                // SAFETY: made here, and the window shows the new ones
                let _ = unsafe { DestroyIcon(icon) };
            }
        } else {
            self.set.extend(before);
        }
    }
}

fn folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the string is freed after it is copied
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        path
    }
}

/// The .lnk files in `dir`, and in its folders `depth` levels down.
fn links(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => links(&path, depth - 1, out),
            Ok(t) if t.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) => out.push(path),
            _ => {}
        }
    }
}

fn same(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase();
    full(a) == full(b)
}

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

/// COM on this thread, while it is needed.
struct Com(bool);

impl Com {
    fn new() -> Com {
        // SAFETY: undone in drop(), on the same thread (it is not Send in use: a local variable)
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: as in new()
            unsafe { CoUninitialize() };
        }
    }
}

/// The shortcut `link`, read.
fn read(link: &Path) -> windows::core::Result<(IShellLinkW, IPersistFile)> {
    // SAFETY: the shell's own object
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shell.cast()?;
        file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)?;
        Ok((shell, file))
    }
}

/// The shortcuts in `folders` (and so many levels down) that start `exe`.
fn ours(folders: &[(PathBuf, usize)], exe: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for (dir, depth) in folders {
        links(dir, *depth, &mut all);
    }
    all.retain(|l| {
        let mut buf = [0u16; 1024];
        // SAFETY: a buffer of the length given
        read(l).and_then(|(shell, _)| unsafe { shell.GetPath(&mut buf, std::ptr::null_mut(), 0) }).is_ok() && same(Path::new(&text(&buf)), exe)
    });
    all
}

/// The icon a shortcut shows: its file ("" for that of the program it starts).
fn icon_of(shell: &IShellLinkW) -> String {
    let (mut buf, mut index) = ([0u16; 1024], 0i32);
    // SAFETY: a buffer of the length given
    let _ = unsafe { shell.GetIconLocation(&mut buf, &mut index) };
    text(&buf)
}

/// Give a shortcut to `exe` the icon in `icon` (None: the program's own); whether it changed.
fn relink(link: &Path, exe: &Path, icon: Option<&Path>) -> windows::core::Result<bool> {
    let (shell, file) = read(link)?;
    let now = icon_of(&shell);
    let right = match icon {
        Some(i) => same(Path::new(&now), i),
        None => now.is_empty() || same(Path::new(&now), exe),
    };
    if right {
        return Ok(false);
    }
    let name = HSTRING::from(link.as_os_str());
    // SAFETY: strings that live as long as the calls
    unsafe {
        shell.SetIconLocation(&HSTRING::from(icon.unwrap_or(exe).as_os_str()), 0)?;
        file.Save(&name, true)?;
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(name.as_ptr() as *const core::ffi::c_void), None);
    }
    Ok(true)
}

/// Give `links` the icon; how many Windows refused.
fn relink_all(links: &[PathBuf], exe: &Path, icon: Option<&Path>) -> usize {
    let done: Vec<_> = links.iter().map(|l| relink(l, exe, icon)).collect();
    if done.iter().any(|d| matches!(d, Ok(true))) {
        // SAFETY: Explorer draws its icons again
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
    done.iter().filter(|d| d.is_err()).count()
}

fn known(folders: &[(&GUID, usize)]) -> Vec<(PathBuf, usize)> {
    folders.iter().filter_map(|(id, depth)| Some((folder(id)?, *depth))).collect()
}

/// The user's own shortcuts to `exe` (desktop, Start menu, pinned to the taskbar) show `icon`
/// (None: the program's own), and so do those of every user where Windows allows it; how many
/// of those it did not.
pub fn shortcuts(exe: &Path, icon: Option<&Path>) -> usize {
    let _com = Com::new();
    let mine = ours(&known(&[(&FOLDERID_Desktop, 0), (&FOLDERID_Programs, 2), (&FOLDERID_UserPinned, 2)]), exe);
    let refused = relink_all(&mine, exe, icon);
    if refused > 0 {
        realhires::applog::warning("app", &format!("{refused} shortcuts could not be given the logo."));
    }
    shared(&ours(&known(&[(&FOLDERID_PublicDesktop, 0), (&FOLDERID_CommonPrograms, 2)]), exe), exe, icon)
}

/// The shortcuts of every user of the computer: their icon is a copy beside the program, which
/// every user can read. How many were refused.
fn shared(links: &[PathBuf], exe: &Path, icon: Option<&Path>) -> usize {
    let Some(home) = exe.parent().filter(|_| !links.is_empty()) else { return 0 };
    let copy = icon.and_then(|i| Some(home.join(i.file_name()?)));
    if let (Some(from), Some(to)) = (icon, &copy) {
        if !to.exists() && std::fs::copy(from, to).is_err() {
            return links.len();
        }
    }
    let refused = relink_all(links, exe, copy.as_deref());
    if refused == 0 {
        crate::applogo::remove_copies(home, copy.as_deref());
    }
    refused
}

/// Change Them Too…: this program once more, with the permission Windows asks the user for;
/// false when it was not given.
pub fn shared_as_administrator(icon: Option<&Path>) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let _com = Com::new();
    let file = HSTRING::from(exe.as_os_str());
    let icon = icon.map(|i| i.to_string_lossy().into_owned()).unwrap_or_default();
    let args = HSTRING::from(format!("{} \"{icon}\"", crate::applogo::SHARED_ARG));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings live until the call has returned; the handle is closed here
    unsafe {
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            return false;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1;
        let ran = GetExitCodeProcess(info.hProcess, &mut code).is_ok();
        let _ = CloseHandle(info.hProcess);
        ran && code == 0
    }
}

/// What that second program does (`SHARED_ARG`, main.rs): its exit code. It only takes an icon
/// file with a name this app gives, and only touches shortcuts to itself.
pub fn shared_main(icon: &str) -> i32 {
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let icon = Some(PathBuf::from(icon)).filter(|i| !i.as_os_str().is_empty());
    if let Some(i) = &icon {
        let name = i.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ours = name.starts_with(crate::applogo::COPY_PREFIX) && name.ends_with(".ico");
        if !ours || !std::fs::read(i).is_ok_and(|d| d.starts_with(&[0, 0, 1, 0])) {
            return 1;
        }
    }
    let _com = Com::new();
    let links = ours(&known(&[(&FOLDERID_PublicDesktop, 0), (&FOLDERID_CommonPrograms, 2)]), &exe);
    i32::from(shared(&links, &exe, icon.as_deref()) > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_get_the_logo_and_the_programs_icon_back() {
        let tmp = std::env::temp_dir().join(format!("rhr-logo-win-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let menu = tmp.join("menu").join("Music");
        std::fs::create_dir_all(&menu).unwrap();
        let _com = Com::new();
        let (exe, other) = (tmp.join("player.exe"), tmp.join("other.exe"));
        let icon = tmp.join("data").join("app-logo-1.ico");
        std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
        for f in [&exe, &other, &icon] {
            std::fs::write(f, "x").unwrap();
        }
        let link = |name: &str, to: &Path| unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shell.SetPath(&HSTRING::from(to.as_os_str())).unwrap();
            let at = menu.join(name);
            shell.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(at.as_os_str()), true).unwrap();
            at
        };
        let (mine, not_mine) = (link("プレーヤー.lnk", &exe), link("other.lnk", &other));
        let folders = [(tmp.join("menu"), 2)];
        assert_eq!(ours(&folders, &exe), std::slice::from_ref(&mine));
        assert!(ours(&[(tmp.join("menu"), 0)], &exe).is_empty(), "no deeper than asked");
        let shown = |l: &Path| icon_of(&read(l).unwrap().0);

        assert_eq!(relink_all(std::slice::from_ref(&mine), &exe, Some(&icon)), 0);
        assert!(same(Path::new(&shown(&mine)), &icon));
        assert_eq!(shown(&not_mine), "");
        assert!(!relink(&mine, &exe, Some(&icon)).unwrap(), "as it is");

        // the shortcuts of every user take a copy beside the program
        assert_eq!(shared(std::slice::from_ref(&mine), &exe, Some(&icon)), 0);
        assert!(same(Path::new(&shown(&mine)), &tmp.join("app-logo-1.ico")) && tmp.join("app-logo-1.ico").exists());
        assert_eq!(shared(std::slice::from_ref(&mine), &exe, None), 0);
        assert!(same(Path::new(&shown(&mine)), &exe));
        assert!(!tmp.join("app-logo-1.ico").exists() && icon.exists());
        assert_eq!(shared_main(&tmp.join("notes.ico").to_string_lossy()), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
