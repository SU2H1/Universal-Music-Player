//! 2.41 (the user's ask of 2026-12-22, "Allow user to change the app logo to anything they
//! want"): a picture of the user's own instead of the app's logo. Settings → Appearance →
//! App logo chooses it and goes back to the original.
//!
//! * The picture (anything FFmpeg reads) is fitted whole into a square with transparent edges
//!   and kept as `app-logo.png` beside `player.json`; that file being there is the setting, for
//!   every profile. The file chosen is only read.
//! * The window and the taskbar or Dock show it at once and from the next start on (`icon()`,
//!   main.rs). Windows takes it for the title bar and the taskbar separately (`applogo_win`),
//!   macOS as the Dock's picture (`applogo_mac`), X11 with the window.
//! * What starts the app shows it too, where the system lets an app change that: on Windows the
//!   shortcuts to this copy (desktop, Start menu, pinned to the taskbar), on macOS the `.app`,
//!   on Linux the menu entry `install.sh` made, which is also what Wayland shows for the window
//!   (`main.rs` gives the window the entry's name). The start of the app does this again, since
//!   an update makes the entry, the `.app` and the installer's shortcuts anew.
//! * Windows' installer makes shortcuts for every user of the computer, which only an
//!   administrator may change: they are counted, and **Change Them Too…** runs this program
//!   once more with Windows' permission (`SHARED_ARG`). Their icon is a copy in the app's own
//!   folder, which every user can read; `installer.iss` keeps using it.
//! * Android changes an app's icon only to others built into it, so on a phone the logo is the icon
//!   of a shortcut on the home screen (**Add to Home Screen…**, `UmpActivity.homeShortcut()`);
//!   the app list keeps the original.
//! * On Windows the program file itself keeps its icon: it is part of the file.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;

use egui::{vec2, Rect, RichText, Sense, Ui};
use realhires::i18n::tr_text;
use realhires::{n_, tr};

use crate::look::{self, Palette};
use crate::pages::{setting_actions, setting_button};
use crate::player::Player;

/// The app's own logo.
pub const ORIGINAL: &[u8] = include_bytes!("../../../../assets/icon.png");
/// The user's logo, beside `player.json`.
pub const FILE_NAME: &str = "app-logo.png";
/// The size of the user's logo, in pixels (the original's).
pub const PX: u32 = 512;
/// The start of the names of the copies that shortcuts and the menu entry use; the rest is a
/// hash of the picture, so the desktop does not go on showing one it remembers.
pub const COPY_PREFIX: &str = "app-logo-";
/// The name of the window for Linux desktops: that of `realhires.desktop`, whose icon Wayland
/// shows for it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const DESKTOP_ID: &str = "realhires";
/// This program, started by itself with the permission of an administrator: give the
/// shortcuts of every user the .ico that follows, or with "" the program's icon again.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SHARED_ARG: &str = "--logo-shared-shortcuts";

pub const UNREADABLE: &str = n_!("That file is not a picture FFmpeg can read.");
pub const NOT_SAVED: &str = n_!("The picture could not be saved.");
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const MAC_REFUSED: &str = n_!("macOS did not let the app change its icon in Finder. The Dock shows your logo while the app is open.");
#[cfg_attr(not(windows), allow(dead_code))]
pub const SHARED_REFUSED: &str = n_!("Those shortcuts were not changed.");

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const HOME_UPDATED: &str = n_!("The shortcut on the home screen shows this logo now.");
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const HOME_UNSUPPORTED: &str = n_!("This phone's home screen takes no shortcuts from apps.");
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const HOME_FAILED: &str = n_!("The shortcut could not be made. The log says why.");

/// One change at a time to the files and shortcuts.
static WORK: Mutex<()> = Mutex::new(());

fn dir() -> PathBuf {
    realhires::profiles::base_dir()
}

/// Where the user's logo is kept (whether or not there is one).
pub fn file() -> PathBuf {
    dir().join(FILE_NAME)
}

/// The user's logo as it is saved (None: the original is used).
fn own() -> Option<Vec<u8>> {
    std::fs::read(file()).ok().filter(|d| image::load_from_memory(d).is_ok())
}

/// The logo in use: the user's, else the original.
fn picture() -> Option<image::RgbaImage> {
    let png = own().unwrap_or_else(|| ORIGINAL.to_vec());
    Some(image::load_from_memory(&png).ok()?.to_rgba8())
}

/// The logo in use, for a window.
pub fn icon() -> Option<egui::IconData> {
    let img = picture()?;
    Some(egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() })
}

/// The picture in `path` as a logo: whole in a square of `PX` pixels, transparent where it does
/// not reach.
fn fitted(path: &Path) -> Option<Vec<u8>> {
    let vf = format!(
        "scale=w={PX}:h={PX}:force_original_aspect_ratio=decrease:flags=lanczos,format=rgba,pad={PX}:{PX}:(ow-iw)/2:(oh-ih)/2:color=black@0"
    );
    let out = realhires::probe::command(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", &vf, "-f", "image2pipe", "-c:v", "png", "-"])
        .output()
        .ok()?;
    image::load_from_memory(&out.stdout).is_ok().then_some(out.stdout)
}

/// Make the picture in `path` the logo. Err: `UNREADABLE` or `NOT_SAVED`.
fn save(path: &Path) -> Result<(), String> {
    let png = fitted(path).ok_or(UNREADABLE)?;
    let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir()).map_err(|_| NOT_SAVED)?;
    let tmp = dir().join(format!(".{FILE_NAME}.tmp"));
    std::fs::write(&tmp, &png).and_then(|_| std::fs::rename(&tmp, file())).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        NOT_SAVED.to_string()
    })
}

/// The name of the copy of `png` for shortcuts and menu entries.
#[cfg_attr(not(any(windows, target_os = "linux", test)), allow(dead_code))]
fn copy_name(png: &[u8], ext: &str) -> String {
    format!("{COPY_PREFIX}{:08x}.{ext}", crc32(png))
}

/// CRC-32 (IEEE): enough to tell one logo from the last.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut c, b| {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
        }
        c
    })
}

/// Remove the copies in `dir` other than `keep`.
#[cfg_attr(not(any(windows, target_os = "linux", test)), allow(dead_code))]
pub(crate) fn remove_copies(dir: &Path, keep: Option<&Path>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(COPY_PREFIX) && (name.ends_with(".ico") || name.ends_with(".png")) && Some(e.path().as_path()) != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A Windows .ico of a picture, in the sizes Explorer asks for (PNG images, which Windows
/// reads since Vista).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn ico(img: &image::RgbaImage) -> Option<Vec<u8>> {
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut images = vec![];
    for s in sizes {
        let small = image::imageops::resize(img, s, s, image::imageops::FilterType::Lanczos3);
        let mut png = std::io::Cursor::new(vec![]);
        small.write_to(&mut png, image::ImageFormat::Png).ok()?;
        images.push(png.into_inner());
    }
    let mut out = vec![0u8, 0, 1, 0, sizes.len() as u8, 0];
    let mut at = 6 + 16 * sizes.len() as u32;
    for (s, d) in sizes.iter().zip(&images) {
        let side = if *s >= 256 { 0 } else { *s as u8 };
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((d.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        at += d.len() as u32;
    }
    out.extend(images.concat());
    Some(out)
}

/// A Linux menu entry with another icon; None when it is not this program's (`exe`) or shows
/// that icon already.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn entry_with_icon(entry: &str, exe: &str, icon: &str) -> Option<String> {
    let mine = entry.lines().any(|l| l.starts_with("Exec=") && l.contains(exe));
    let line = entry.lines().find(|l| l.starts_with("Icon="))?;
    let want = format!("Icon={icon}");
    (mine && line != want).then(|| entry.replacen(line, &want, 1))
}

/// The size of an Android adaptive icon's layer; the home screen shows the middle two thirds, cut
/// to its own shape.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
const LAYER: u32 = 432;

/// The logo as such a layer: a picture without gaps fills the shape, and one with transparent parts
/// stands whole on white (Android draws what is transparent there black).
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
fn home_layer(img: &image::RgbaImage) -> image::RgbaImage {
    use image::imageops::{overlay, resize, FilterType::Lanczos3};
    let shown = LAYER * 2 / 3;
    let full = img.pixels().all(|p| p.0[3] == 255);
    let (mut out, side) = if full {
        (resize(img, LAYER, LAYER, Lanczos3), shown) // what lies outside the shape, for a home screen that moves it
    } else {
        (image::RgbaImage::from_pixel(LAYER, LAYER, image::Rgba([255; 4])), shown * 3 / 4)
    };
    let at = i64::from((LAYER - side) / 2);
    overlay(&mut out, &resize(img, side, side, Lanczos3), at, at);
    out.pixels_mut().for_each(|p| p.0[3] = 255); // blending rounds some down to 254
    out
}

/// What changing the icons outside the window came to.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outcome {
    /// Windows: shortcuts of every user of the computer that still show another icon
    pub shared: usize,
    /// a sentence for the user (a constant above)
    pub message: Option<&'static str>,
}

/// Linux: the menu entry `install.sh` made shows the logo in use.
#[cfg(target_os = "linux")]
fn outside() -> Outcome {
    let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
    let data = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = data.unwrap_or_else(|| realhires::settings::home().join(".local").join("share"));
    let entry = data.join("applications").join(format!("{DESKTOP_ID}.desktop"));
    let copy = own().map(|png| (dir().join(copy_name(&png, "png")), png));
    let (Ok(text), Ok(exe)) = (std::fs::read_to_string(&entry), std::env::current_exe()) else { return Outcome::default() };
    let icon = copy.as_ref().map_or(DESKTOP_ID.to_string(), |(p, _)| p.to_string_lossy().into_owned());
    if let Some(new) = entry_with_icon(&text, &exe.to_string_lossy(), &icon) {
        let copied = copy.as_ref().map_or(Ok(()), |(p, png)| std::fs::write(p, png));
        if let Err(e) = copied.and_then(|_| std::fs::write(&entry, new)) {
            realhires::applog::warning("app", &format!("The menu entry's icon could not be changed: {e}"));
            return Outcome::default();
        }
    }
    remove_copies(&dir(), copy.as_ref().map(|(p, _)| p.as_path()));
    Outcome::default()
}

/// The user's logo as an .ico, for the shortcuts.
#[cfg(windows)]
fn own_ico() -> Option<PathBuf> {
    let png = own()?;
    let to = dir().join(copy_name(&png, "ico"));
    if !to.exists() {
        std::fs::write(&to, ico(&image::load_from_memory(&png).ok()?.to_rgba8())?).ok()?;
    }
    Some(to)
}

/// Windows: whether the shortcuts of every user still show a logo that is no longer in use,
/// because the permission to change them back was not given.
fn left_beside_program() -> bool {
    let home = std::env::current_exe().ok().filter(|_| cfg!(windows)).and_then(|e| Some(e.parent()?.to_path_buf()));
    let names = home.and_then(|h| std::fs::read_dir(h).ok()).into_iter().flatten().flatten().map(|e| e.file_name());
    names.into_iter().any(|n| n.to_string_lossy().starts_with(COPY_PREFIX))
}

/// Windows: the shortcuts to this program show the logo in use.
#[cfg(windows)]
fn outside() -> Outcome {
    let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(exe) = std::env::current_exe() else { return Outcome::default() };
    let copy = own_ico();
    let shared = crate::applogo_win::shortcuts(&exe, copy.as_deref());
    remove_copies(&dir(), copy.as_deref());
    Outcome { shared, message: None }
}

/// macOS: the `.app` shows the logo in use, in Finder and Launchpad. It is tried once for a
/// logo and version, since macOS may tell the user each time it refuses.
#[cfg(target_os = "macos")]
fn outside() -> Outcome {
    let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(app) = std::env::current_exe().ok().and_then(|e| crate::applogo_mac::bundle_of(&e)) else { return Outcome::default() };
    let own = own();
    let mark = dir().join("app-logo-tried.txt");
    let want = own.as_ref().map(|png| format!("{:08x} {}", crc32(png), realhires::VERSION));
    let tried = std::fs::read_to_string(&mark).ok();
    if want == tried {
        return Outcome::default();
    }
    let img = own.and_then(|png| image::load_from_memory(&png).ok()).map(|i| i.to_rgba8());
    let done = crate::applogo_mac::set_file_icon(&app, img.as_ref());
    match &want {
        Some(w) => drop(std::fs::write(&mark, w)),
        None => drop(std::fs::remove_file(&mark)),
    }
    if !done {
        realhires::applog::warning("app", "macOS did not let the app change its icon in Finder.");
    }
    Outcome { shared: 0, message: (!done && want.is_some()).then_some(MAC_REFUSED) }
}

/// Android: the shortcut on the home screen, if there is one, shows the logo in use.
#[cfg(target_os = "android")]
fn outside() -> Outcome {
    home_shortcut(false)
}

/// Android: ask for the shortcut (`ask`), or give the one that is there the logo in use.
#[cfg(target_os = "android")]
fn home_shortcut(ask: bool) -> Outcome {
    let layer = dir().join("app-logo-home.png");
    let answer = match picture().map(|img| home_layer(&img).save(&layer)) {
        Some(Ok(())) => crate::android::home_shortcut(&layer, ask),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("the logo could not be read".into()),
    };
    let answer = answer.unwrap_or_else(|e| e);
    let message = match answer.as_str() {
        "asked" | "none" => None, // Android's own question is on the screen, or there is nothing to do
        "updated" => Some(HOME_UPDATED),
        "unsupported" => Some(HOME_UNSUPPORTED),
        e => {
            realhires::applog::warning("android", &format!("The home screen shortcut could not be made: {e}"));
            Some(HOME_FAILED)
        }
    };
    Outcome { shared: 0, message }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "android")))]
fn outside() -> Outcome {
    Outcome::default()
}

/// The logo in the player.
#[derive(Default)]
pub struct Logo {
    /// the logo in use as a texture, read once per change
    texture: Option<egui::TextureHandle>,
    /// whether it is the user's
    pub own: bool,
    /// the last `outside()`, and one that is still running
    pub outcome: Outcome,
    work: Option<Receiver<Outcome>>,
    /// why the picture chosen was not used
    pub message: String,
    /// where the buttons were drawn last (tests): "choose", "original", "shared", "home"
    pub hits: Vec<(&'static str, Rect)>,
    #[cfg(windows)]
    window: Option<crate::applogo_win::Icons>,
}

impl Logo {
    /// The window is there (main.rs): what is outside it gets the user's logo again.
    #[allow(unused_variables)]
    pub fn attach(&mut self, window: &impl winit::raw_window_handle::HasWindowHandle, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            self.window = crate::applogo_win::Icons::of(window);
        }
        if own().is_some() || left_beside_program() {
            self.change_outside(ctx, outside);
        }
    }

    /// Run `f` (AppKit and Android's activity want this thread; the shortcuts may take a moment).
    fn change_outside(&mut self, ctx: &egui::Context, f: fn() -> Outcome) {
        if cfg!(any(target_os = "macos", target_os = "android")) {
            self.outcome = f();
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
        self.work = Some(rx);
    }

    /// Show the logo in use on the window and outside it.
    fn show(&mut self, ctx: &egui::Context) {
        self.texture = None;
        self.outcome = Outcome::default();
        #[cfg(windows)]
        if let (Some(w), Some(img)) = (self.window.as_mut(), picture()) {
            w.set(&img);
        }
        #[cfg(target_os = "macos")]
        if let Some(img) = picture() {
            crate::applogo_mac::set_dock_icon(&img);
        }
        #[cfg(target_os = "linux")]
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(icon().map(std::sync::Arc::new)));
        self.change_outside(ctx, outside);
    }

    fn texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.texture.is_none() {
            self.own = own().is_some();
            // smaller: the preview is small, and egui makes no mipmaps
            let img = image::imageops::resize(&picture()?, PX / 4, PX / 4, image::imageops::FilterType::Lanczos3);
            let img = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.texture = Some(ctx.load_texture("app-logo", img, egui::TextureOptions::LINEAR));
        }
        self.texture.clone()
    }
}

/// Where the logo shows on this system.
fn where_shown() -> &'static str {
    if cfg!(windows) {
        tr!("Your logo shows on the window, in the taskbar and on the app's shortcuts. The program file in Explorer keeps the original icon.")
    } else if cfg!(target_os = "macos") {
        tr!("Your logo shows in the Dock, Finder and Launchpad.")
    } else if cfg!(target_os = "android") {
        tr!("Android keeps the app's own icon in the list of apps. A shortcut on the home screen can show your logo.")
    } else {
        tr!("Your logo shows on the window, in the taskbar and in the applications menu, if install.sh added the app there.")
    }
}

impl Player {
    /// Choose a Picture… with a file (the file dialog's answer; tests call it).
    pub fn choose_logo(&mut self, path: &Path) {
        match save(path) {
            Ok(()) => {
                self.logo.message.clear();
                realhires::applog::info("app", "The app has a logo of the user's own.");
                let ctx = self.ctx.clone();
                self.logo.show(&ctx);
            }
            Err(e) => {
                realhires::applog::warning("app", &format!("A picture could not be used as the logo: {e}"));
                self.logo.message = tr_text(&e).to_string();
            }
        }
    }

    /// Use the Original Logo.
    pub fn original_logo(&mut self) {
        self.logo.message.clear();
        {
            let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = std::fs::remove_file(file()) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    realhires::applog::warning("app", &format!("The logo could not be removed: {e}"));
                }
            }
        }
        let ctx = self.ctx.clone();
        self.logo.show(&ctx);
    }

    /// Settings → Appearance → App logo.
    pub(crate) fn logo_settings_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        if let Some(o) = self.logo.work.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.logo.outcome = o;
            self.logo.work = None;
        }
        let ctx = ui.ctx().clone();
        let phone = crate::phone::is_phone(&ctx);
        let texture = self.logo.texture(&ctx);
        self.logo.hits.clear();
        let mut clicked = None;
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("App logo")).font(look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        let logo = &mut self.logo;
        let mut button = |ui: &mut Ui, logo: &mut Logo, key: &'static str, label: &str, enabled: bool| {
            let r = setting_button(ui, label, enabled);
            logo.hits.push((key, r.rect));
            if r.clicked() {
                clicked = Some(key);
            }
        };
        let preview = |ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            if let Some(t) = &texture {
                egui::Image::new(t).paint_at(ui, rect);
            }
        };
        let mut rest = |ui: &mut Ui| {
            setting_actions(ui, |ui| {
                button(ui, logo, "choose", tr!("Choose a Picture…"), true);
                button(ui, logo, "original", tr!("Use the Original Logo"), logo.own);
                if cfg!(target_os = "android") {
                    button(ui, logo, "home", tr!("Add to Home Screen…"), logo.own);
                }
            });
            ui.add(egui::Label::new(RichText::new(where_shown()).color(pal.secondary)).wrap());
            if logo.outcome.shared > 0 {
                let n = crate::style::count(logo.outcome.shared, n_!("1 shortcut"), n_!("{n} shortcuts"));
                let text = tr!("Not changed yet: {shortcuts} for every user of this computer. Windows asks for permission first.", shortcuts = n);
                ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
                button(ui, logo, "shared", tr!("Change Them Too…"), logo.work.is_none());
            }
            let good = logo.outcome.message == Some(HOME_UPDATED);
            let message = logo.outcome.message.map(|m| tr_text(m).to_string()).unwrap_or_else(|| logo.message.clone());
            if !message.is_empty() {
                let color = if good { pal.secondary } else { crate::style::error_color(pal) };
                ui.add(egui::Label::new(RichText::new(message).color(color)).wrap());
            }
        };
        if phone {
            preview(ui);
            rest(ui);
        } else {
            ui.horizontal(|ui| {
                preview(ui);
                ui.add_space(6.0);
                ui.vertical(|ui| rest(ui));
            });
        }
        let pictures = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "ico", "tif", "tiff"];
        let file = crate::folderbrowse::file(&ctx, clicked == Some("choose"), "app-logo", tr!("Choose a picture"), &pictures, || {
            crate::filepick::FileDialog::new().set_title(tr!("Choose a picture")).add_filter(tr!("Pictures"), &pictures).pick_file()
        });
        if let Some(path) = file {
            self.choose_logo(&path);
        }
        match clicked {
            Some("original") => self.original_logo(),
            #[cfg(target_os = "android")]
            Some("home") => self.logo.change_outside(&ctx, || home_shortcut(true)),
            #[cfg(windows)]
            Some("shared") => self.logo.change_outside(&ctx, || {
                let allowed = {
                    let _one = WORK.lock().unwrap_or_else(|e| e.into_inner());
                    crate::applogo_win::shared_as_administrator(own_ico().as_deref())
                };
                let mut o = outside();
                if !allowed && o.shared > 0 {
                    o.message = Some(SHARED_REFUSED);
                }
                o
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_entry_gets_the_logo_and_the_original_back() {
        let entry = "[Desktop Entry]\nName=Universal Music Player\nExec=\"/opt/ump/universal-music-player\" %F\nIcon=realhires\nTerminal=false\n";
        let exe = "/opt/ump/universal-music-player";
        let own = entry_with_icon(entry, exe, "/home/me/app-logo-1.png").unwrap();
        assert_eq!(own, entry.replace("Icon=realhires", "Icon=/home/me/app-logo-1.png"));
        assert_eq!(entry_with_icon(&own, exe, "realhires").unwrap(), entry);
        assert_eq!(entry_with_icon(entry, exe, "realhires"), None, "as it is");
        assert_eq!(entry_with_icon(entry, "/home/me/other/universal-music-player", "x"), None, "another copy's entry");
    }

    #[test]
    fn a_home_screen_layer_has_no_transparent_part() {
        let red = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 0, 0, 255]));
        let l = home_layer(&red);
        assert_eq!((l.dimensions(), l.get_pixel(0, 0).0, l.get_pixel(216, 216).0), ((LAYER, LAYER), [200, 0, 0, 255], [200, 0, 0, 255]));
        let l = home_layer(&image::load_from_memory(ORIGINAL).unwrap().to_rgba8());
        assert!(l.pixels().all(|p| p.0[3] == 255));
        assert_eq!(l.get_pixel(80, 80).0, [255; 4], "room around it");
    }

    #[test]
    fn an_ico_holds_every_size() {
        let img = image::load_from_memory(ORIGINAL).unwrap().to_rgba8();
        let d = ico(&img).unwrap();
        assert_eq!(&d[..6], [0, 0, 1, 0, 7, 0]);
        for (k, s) in [16u32, 24, 32, 48, 64, 128, 256].into_iter().enumerate() {
            let e = &d[6 + 16 * k..][..16];
            let (len, at) = (u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize, u32::from_le_bytes(e[12..].try_into().unwrap()) as usize);
            let one = image::load_from_memory(&d[at..at + len]).unwrap();
            assert_eq!((one.width(), one.height(), e[0] as u32), (s, s, s % 256));
        }
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(copy_name(b"123456789", "ico"), "app-logo-cbf43926.ico");
    }
}
