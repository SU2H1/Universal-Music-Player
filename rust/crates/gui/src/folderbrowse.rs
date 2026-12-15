//! Choose a Folder (issue #13 item 9): the Android version's own folder browser.
//!
//! Android has no folder dialog that gives an app a path it can read, so every button that
//! chooses a folder (Settings' folder lists, the Quality Check's Add Folder…, the Convert, Fix
//! and Rip destinations) opens this window there instead of the system's dialog: the phone's
//! storage and any memory card as buttons, the folder's subfolders as rows a finger can hit, Up,
//! and Use This Folder. The desktop keeps its system dialog (`filepick.rs`): `folder()` picks.
//! Files to import (a theme, a tab, a preset, a picture, your data…) are chosen in the same
//! window, which then also lists the folder's files of the right kinds (`file()`).

use std::path::{Path, PathBuf};

use egui::{vec2, Align2, RichText, Sense};
use realhires::tr;

use crate::look::{self, Palette};
use crate::player::Player;
use crate::phone::PhonePage;

/// What the chosen folder (or file) is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// a folder of the library (the Library page's Choose a music folder…)
    LibraryFolder,
    /// the button of `folder()` or `file()` with this key, which takes the choice in a later frame
    For(&'static str),
    /// a file to import, handed to the player's own import (`Player::open_file_browser()`)
    Import(Import),
}

/// The imports the player starts from menus and pages (`Purpose::Import`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Import {
    Tab,
    Layout,
    MyData,
    GenreMap,
    Addon,
    Component,
    Chain,
    /// an artist's photo (2.32's Choose Photo…, for `WebInfo::photo_for`)
    ArtistPhoto,
}

/// A button's request for the window (`folder()`, `file()`), taken by `folder_browser_window()`.
#[derive(Clone, Default)]
struct Request {
    key: &'static str,
    title: String,
    /// a file is chosen: the extensions listed (lower case, without the dot; "*" lists every file)
    files: Option<Vec<String>>,
}

/// Whether folders are chosen in this window rather than the system's dialog: on Android, and
/// on the desktop in tests that set `REALHIRES_FOLDER_ROOTS`.
pub fn in_app() -> bool {
    cfg!(target_os = "android") || std::env::var_os("REALHIRES_FOLDER_ROOTS").is_some()
}

fn request_id() -> egui::Id {
    egui::Id::new("folder-browser-request")
}

fn picked_id(key: &'static str) -> egui::Id {
    egui::Id::new(("folder-browser-picked", key))
}

/// The folder a "choose a folder" button chose, for the code that draws the button in each
/// frame. `clicked`: the button was clicked in this frame. On the desktop the system's dialog
/// opens then and its answer is returned at once; in the app's own window (Android) the window
/// opens with `title`, and the folder chosen there is returned in a later frame by this same
/// call (`key` tells the buttons apart).
pub fn folder(ctx: &egui::Context, clicked: bool, key: &'static str, title: &str) -> Option<PathBuf> {
    if clicked {
        if in_app() {
            ctx.data_mut(|d| d.insert_temp(request_id(), Request { key, title: title.to_string(), files: None }));
        } else {
            let mut dialog = crate::filepick::FileDialog::new();
            if !title.is_empty() {
                dialog = dialog.set_title(title);
            }
            return dialog.pick_folder();
        }
    }
    ctx.data_mut(|d| d.remove_temp::<PathBuf>(picked_id(key)))
}

/// The file an "import" button chose, as `folder()` does for folders: on the desktop `desktop`
/// (the button's own system dialog) runs when `clicked`; in the app's own window (Android) the
/// window opens with `title` and lists the folders and the files whose extension is in `exts`
/// ("*" for every file), and the file tapped there is returned in a later frame by this same call.
pub fn file(
    ctx: &egui::Context,
    clicked: bool,
    key: &'static str,
    title: &str,
    exts: &[&str],
    desktop: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if clicked {
        if in_app() {
            let files = exts.iter().map(|e| e.trim_start_matches('.').to_lowercase()).collect();
            ctx.data_mut(|d| d.insert_temp(request_id(), Request { key, title: title.to_string(), files: Some(files) }));
        } else {
            return desktop();
        }
    }
    ctx.data_mut(|d| d.remove_temp::<PathBuf>(picked_id(key)))
}

/// The window's state (`Player::folder_browser`).
pub struct FolderBrowser {
    pub purpose: Purpose,
    /// the window's title ("Choose a Folder" when the button gave none)
    pub title: String,
    pub dir: PathBuf,
    /// the subfolders of `dir`, read when it changes
    pub subfolders: Vec<String>,
    /// a file is chosen: the extensions listed, and the files of `dir` with one of them
    pub kinds: Option<Vec<String>>,
    pub files: Vec<String>,
    /// where the parts were drawn last (tests): "up", "use", "cancel", and "dir:<name>",
    /// "file:<name>", "root:<path>"
    pub hits: Vec<(String, egui::Rect)>,
}

/// The places a phone keeps files: its own storage and each memory card or USB drive under
/// /storage (on the desktop, for the tests: `REALHIRES_FOLDER_ROOTS`, separated by ':').
pub fn roots() -> Vec<(String, PathBuf)> {
    if let Some(v) = std::env::var_os("REALHIRES_FOLDER_ROOTS") {
        return std::env::split_paths(&v).map(|p| (realhires::paths::file_name(&p.to_string_lossy()), p)).collect();
    }
    let mut out = vec![(tr!("Phone").to_string(), PathBuf::from(crate::androidpaths::SHARED_STORAGE))];
    if let Ok(rd) = std::fs::read_dir("/storage") {
        let mut cards: Vec<PathBuf> =
            rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !matches!(p.file_name().and_then(|n| n.to_str()), Some("self" | "emulated"))).collect();
        cards.sort();
        for c in cards {
            out.push((tr!("Memory card {name}", name = realhires::paths::file_name(&c.to_string_lossy())).to_string(), c));
        }
    }
    out
}

/// The folders in `dir`, sorted, without hidden ones.
fn read_subfolders(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// The files in `dir` with one of the extensions `kinds` ("*": every file), sorted, without hidden ones.
fn read_files(dir: &Path, kinds: &[String]) -> Vec<String> {
    let all = kinds.iter().any(|k| k == "*");
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| !n.starts_with('.'))
                .filter(|n| {
                    all || Path::new(n).extension().and_then(|x| x.to_str()).is_some_and(|x| kinds.iter().any(|k| k.eq_ignore_ascii_case(x)))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

impl FolderBrowser {
    pub fn new(purpose: Purpose, title: &str) -> Self {
        let start = roots().into_iter().map(|(_, p)| p).find(|p| p.is_dir()).unwrap_or_else(|| realhires::settings::home());
        let title = if title.is_empty() { tr!("Choose a Folder").to_string() } else { title.to_string() };
        let mut b = FolderBrowser { purpose, title, dir: PathBuf::new(), subfolders: vec![], kinds: None, files: vec![], hits: vec![] };
        b.open(start);
        b
    }

    fn open(&mut self, dir: PathBuf) {
        self.subfolders = read_subfolders(&dir);
        self.files = self.kinds.as_ref().map(|k| read_files(&dir, k)).unwrap_or_default();
        self.dir = dir;
    }
}

impl Player {
    /// Opens Choose a Folder for `purpose`.
    pub fn open_folder_browser(&mut self, purpose: Purpose) {
        self.folder_browser = Some(FolderBrowser::new(purpose, ""));
    }

    /// Opens the window to choose a file of the kinds `exts` for `import`.
    pub fn open_file_browser(&mut self, import: Import, title: &str, exts: &[&str]) {
        let mut b = FolderBrowser::new(Purpose::Import(import), title);
        b.kinds = Some(exts.iter().map(|e| e.trim_start_matches('.').to_lowercase()).collect());
        let dir = b.dir.clone();
        b.open(dir);
        self.folder_browser = Some(b);
    }

    /// The folder chosen in the window, used for what it was opened for.
    fn folder_chosen(&mut self, ctx: &egui::Context, purpose: Purpose, dir: PathBuf) {
        match purpose {
            Purpose::LibraryFolder => self.add_library_folder_path(dir.to_string_lossy().into_owned()),
            Purpose::For(key) => {
                ctx.data_mut(|d| d.insert_temp(picked_id(key), dir));
            }
            Purpose::Import(Import::Tab) => {
                self.import_tab_path(&dir);
            }
            Purpose::Import(Import::Layout) => {
                self.import_layout_path(&dir);
            }
            Purpose::Import(Import::MyData) => {
                self.import_my_data_from(dir);
            }
            Purpose::Import(Import::GenreMap) => {
                self.import_genre_map_path(&dir);
            }
            Purpose::Import(Import::Component) => {
                self.import_component_path(&dir);
            }
            Purpose::Import(Import::Chain) => {
                self.import_chain_path(&dir);
            }
            Purpose::Import(Import::ArtistPhoto) => {
                if let Some(name) = self.webinfo.photo_for.take() {
                    self.set_artist_photo(&name, &dir);
                }
            }
            Purpose::Import(Import::Addon) => {
                self.confirm = Some(crate::player::ConfirmAction::InstallAddon(dir.to_string_lossy().into_owned()));
            }
        }
    }
}

/// Draws Choose a Folder while it is open; true while it is (Esc is its own then).
pub fn folder_browser_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    // a button of `folder()` or `file()` asked for the window
    if let Some(r) = ctx.data_mut(|d| d.remove_temp::<Request>(request_id())) {
        let mut b = FolderBrowser::new(Purpose::For(r.key), &r.title);
        b.kinds = r.files;
        let dir = b.dir.clone();
        b.open(dir);
        p.folder_browser = Some(b);
    }
    let Some(b) = p.folder_browser.as_mut() else { return false };
    let screen = ctx.content_rect();
    let phone = crate::phone::is_phone(ctx);
    let size = if phone { screen.size() - vec2(16.0, 40.0) } else { vec2(520.0, 560.0f32.min(screen.height() - 60.0)) };
    let mut open = true;
    let mut go: Option<PathBuf> = None;
    let mut chosen = false;
    let mut picked_file: Option<PathBuf> = None;
    let mut cancel = false;
    b.hits.clear();
    egui::Window::new(b.title.clone())
        .id(egui::Id::new("folder-browser"))
        
        .collapsible(false)
        .resizable(false)
        .fixed_size(size)
        .constrain_to(screen)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, b.title.clone())
        .show(ctx, |ui| {
            // the places: the phone's storage, memory cards
            ui.horizontal_wrapped(|ui| {
                for (name, path) in roots() {
                    let on = b.dir.starts_with(&path);
                    let r = ui.add(egui::Button::selectable(on, RichText::new(name).size(15.0)).min_size(vec2(0.0, 40.0)));
                    b.hits.push((format!("root:{}", path.display()), r.rect));
                    if r.clicked() {
                        go = Some(path.clone());
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let parent = b.dir.parent().map(Path::to_path_buf).filter(|_| !roots().iter().any(|(_, r)| *r == b.dir));
                let r = ui.add_enabled(parent.is_some(), egui::Button::new(RichText::new(tr!("Up")).size(15.0)).min_size(vec2(64.0, 40.0)));
                b.hits.push(("up".into(), r.rect));
                if r.clicked() {
                    go = parent;
                }
                ui.add(egui::Label::new(RichText::new(b.dir.to_string_lossy()).color(pal.secondary)).truncate());
            });
            ui.separator();
            let list_h = (ui.available_height() - 60.0).max(120.0);
            egui::ScrollArea::vertical().id_salt("folder-browser-list").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                if b.subfolders.is_empty() && b.files.is_empty() {
                    let none = if b.kinds.is_some() { tr!("No folders or files of this kind in here.") } else { tr!("No folders in here.") };
                    ui.label(RichText::new(none).color(pal.secondary));
                }
                for name in b.subfolders.clone() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                    if resp.hovered() || resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.row_hover);
                    }
                    crate::icons::paint(ui.painter(), egui::Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(20.0, 20.0)), crate::icons::Icon::Folder, pal.accent);
                    let g = crate::pages::elided(ui, &name, look::text(15.0), pal.text, rect.width() - 50.0);
                    ui.painter().galley(rect.left_center() + vec2(38.0, -g.size().y / 2.0), g, pal.text);
                    b.hits.push((format!("dir:{name}"), rect));
                    if resp.clicked() {
                        go = Some(b.dir.join(&name));
                    }
                }
                // choosing a file: its files of the right kinds; a tap takes one
                for name in b.files.clone() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                    if resp.hovered() || resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.row_hover);
                    }
                    crate::icons::paint(ui.painter(), egui::Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(20.0, 20.0)), crate::icons::Icon::Note, pal.secondary);
                    let g = crate::pages::elided(ui, &name, look::text(15.0), pal.text, rect.width() - 50.0);
                    ui.painter().galley(rect.left_center() + vec2(38.0, -g.size().y / 2.0), g, pal.text);
                    b.hits.push((format!("file:{name}"), rect));
                    if resp.clicked() {
                        picked_file = Some(b.dir.join(&name));
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                // (a file is chosen by tapping it)
                if b.kinds.is_none() {
                    let r = ui.add(egui::Button::new(RichText::new(tr!("Use This Folder")).size(15.0).strong()).min_size(vec2(0.0, 40.0)));
                    b.hits.push(("use".into(), r.rect));
                    if r.clicked() {
                        chosen = true;
                    }
                }
                let r = ui.add(egui::Button::new(RichText::new(tr!("Cancel")).size(15.0)).min_size(vec2(0.0, 40.0)));
                b.hits.push(("cancel".into(), r.rect));
                if r.clicked() {
                    cancel = true;
                }
            });
        });
    if let Some(dir) = go {
        b.open(dir);
    }
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack));
    if let Some(f) = picked_file {
        let b = p.folder_browser.take().unwrap();
        p.folder_chosen(ctx, b.purpose, f);
    } else if chosen {
        let b = p.folder_browser.take().unwrap();
        p.folder_chosen(ctx, b.purpose, b.dir);
    } else if cancel || !open || esc {
        p.folder_browser = None;
    }
    true
}
