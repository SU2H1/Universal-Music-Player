//! 2.11 (issue #13 item 16, "create jacket"; the user confirmed on 2026-12-03 that it is a
//! playlist with a cover of its own): a playlist's own picture, in every layout.
//!
//! * The Mainstream rail's + opens **New Playlist** with a cover: a name, and either the
//!   covers of its songs (as every playlist shows them) or a picture chosen with Choose
//!   Picture… (made square, `realhires::plcover`).
//! * **Playlist Cover…** in every playlist's menu opens the same window for that playlist:
//!   choose another picture, or go back to its songs' covers.
//! * The pictures are textures kept for the session (`PlCovers`), read again only when the
//!   app changes one; a playlist without one shows its songs' covers (`playlist_cover()`).

use std::collections::HashMap;

use egui::{vec2, Align2, Rect, RichText};
use realhires::i18n::tr_text;
use realhires::plcover;
use realhires::tr;

use crate::look::Palette;
use crate::player::{Page, Player};
use crate::phone::PhonePage;

/// The playlists' own covers as textures, and the window.
#[derive(Default)]
pub struct PlCovers {
    /// playlist id -> its own cover (None: it has none), read once per change
    tex: HashMap<String, Option<egui::TextureHandle>>,
    /// the New Playlist / Playlist Cover window (one at a time)
    pub win: Option<PlCoverWin>,
}

/// The New Playlist (with a cover) and Playlist Cover window.
pub struct PlCoverWin {
    /// None: a new playlist (the rail's +); Some(id): that playlist's cover
    pub playlist: Option<String>,
    pub name: String,
    /// "songs" (its songs' covers) or "picture" (a picture of its own)
    pub choice: &'static str,
    /// the picture chosen, made square (PNG), not saved yet
    pub picture: Option<Vec<u8>>,
    preview: Option<egui::TextureHandle>,
    /// what went wrong (shown in the window)
    pub message: String,
    focus: bool,
    /// where the buttons were drawn last (tests): "choose", "ok", "cancel", "songs", "picture"
    pub buttons: HashMap<&'static str, Rect>,
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let img = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
}

impl Player {
    /// A playlist's own cover, read from disk the first time it is asked for.
    pub fn playlist_own_cover(&mut self, id: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.pl_covers.tex.get(id) {
            return t.clone();
        }
        let file = plcover::cover_file(id);
        let tex = std::fs::read(&file).ok().and_then(|d| texture(&self.ctx, &format!("playlist-cover-{id}"), &d));
        self.pl_covers.tex.insert(id.to_string(), tex.clone());
        tex
    }

    /// A playlist's cover in `rect`: its own picture, else its songs' album covers (as before).
    pub fn playlist_cover(&mut self, p: &egui::Painter, rect: Rect, id: &str, songs: &[String], name: &str, radius: u8) {
        match self.playlist_own_cover(id) {
            Some(t) => crate::player::cover(p, rect, Some(&t), name, radius),
            None => self.mosaic(p, rect, songs, name),
        }
    }

    /// A deleted playlist's own cover goes too.
    pub fn forget_playlist_cover(&mut self, id: &str) {
        plcover::remove_cover(id);
        self.pl_covers.tex.remove(id);
    }

    /// The rail's + (None) or Playlist Cover… (a playlist's id).
    pub fn open_playlist_cover(&mut self, id: Option<&str>) {
        let (name, choice) = match id {
            Some(id) => (
                self.state.playlist(id).map(|p| p.name.clone()).unwrap_or_default(),
                if plcover::has_cover(id) { "picture" } else { "songs" },
            ),
            None => (tr!("New Playlist").to_string(), "songs"),
        };
        self.pl_covers.win = Some(PlCoverWin {
            playlist: id.map(str::to_string),
            name,
            choice,
            picture: None,
            preview: None,
            message: String::new(),
            focus: id.is_none(),
            buttons: HashMap::new(),
        });
    }

    /// The window's Choose Picture… with a file (the file dialog's answer; tests call it).
    pub fn choose_playlist_picture(&mut self, path: &std::path::Path) {
        let Some(w) = self.pl_covers.win.as_mut() else { return };
        let square = std::fs::read(path).ok().and_then(|d| realhires::covers::square_png(&d, plcover::COVER_PX));
        match square {
            Some(png) => {
                w.preview = texture(&self.ctx, "playlist-cover-preview", &png);
                w.picture = Some(png);
                w.choice = "picture";
                w.message.clear();
            }
            None => w.message = tr_text(plcover::UNREADABLE_PICTURE).to_string(),
        }
    }

    /// Create or Save: the playlist (new) and its cover; Err keeps the window open with the reason.
    pub fn apply_playlist_cover(&mut self) -> Result<(), String> {
        let Some(w) = self.pl_covers.win.as_ref() else { return Ok(()) };
        let (playlist, name, choice, picture) = (w.playlist.clone(), w.name.clone(), w.choice, w.picture.clone());
        let id = match playlist {
            Some(id) => id,
            None => {
                if realhires::playerstate::clean_name(&name).is_empty() {
                    return Err(tr!("Give the playlist a name.").into());
                }
                self.new_playlist(&name, &[])
            }
        };
        if choice == "songs" {
            plcover::remove_cover(&id);
        } else if let Some(png) = picture {
            plcover::save_cover(&id, &png).map_err(|e| tr_text(&e).to_string())?;
        } else if !plcover::has_cover(&id) {
            return Err(tr!("Choose a picture, or use the covers of its songs.").into());
        }
        self.pl_covers.tex.remove(&id);
        self.pl_covers.win = None;
        self.go(Page::Playlist(id));
        Ok(())
    }
}

/// Draw the window, if open; true when it was open this frame (Esc belonged to it).
pub fn plcover_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(mut w) = p.pl_covers.win.take() else { return false };
    let mut open = true;
    let (mut ok, mut cancel, mut choose) = (false, false, false);
    let screen = ctx.content_rect();
    let title = if w.playlist.is_some() { tr!("Playlist Cover") } else { tr!("New Playlist") };
    let songs: Vec<String> = w.playlist.as_ref().map(|id| p.playlist_songs(id)).unwrap_or_default();
    let own = w.playlist.as_ref().and_then(|id| if w.picture.is_none() { p.playlist_own_cover(id) } else { None });
    egui::Window::new(title.clone())
        .id(egui::Id::new("player-playlist-cover"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, title)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().id_salt("playlist-cover-body").max_height(screen.height() - 140.0).show(ui, |ui| {
                ui.set_width(360.0f32.min(screen.width() - 80.0));
                if w.playlist.is_none() {
                    ui.label(RichText::new(tr!("Name")).color(pal.secondary));
                    let r = ui.add(egui::TextEdit::singleline(&mut w.name).id(egui::Id::new("playlist-cover-name")).desired_width(f32::INFINITY));
                    if std::mem::take(&mut w.focus) {
                        r.request_focus();
                    }
                    ui.add_space(8.0);
                } else {
                    ui.label(RichText::new(&w.name).font(crate::look::title(16.0)).color(pal.text));
                    ui.add_space(6.0);
                }
                // the cover as it will be
                let side = 160.0;
                let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                let painter = ui.painter().clone();
                match (w.choice, &w.preview, &own) {
                    ("picture", Some(t), _) | ("picture", None, Some(t)) => crate::player::cover(&painter, rect, Some(t), &w.name, 8),
                    _ => p.mosaic(&painter, rect, &songs, &w.name),
                }
                ui.add_space(8.0);
                let r = ui.radio(w.choice == "songs", tr!("The covers of its songs"));
                w.buttons.insert("songs", r.rect);
                if r.clicked() {
                    w.choice = "songs";
                }
                ui.horizontal(|ui| {
                    let r = ui.radio(w.choice == "picture", tr!("A picture of its own"));
                    w.buttons.insert("picture", r.rect);
                    if r.clicked() && (w.picture.is_some() || own.is_some()) {
                        w.choice = "picture";
                    }
                    let c = ui.button(tr!("Choose Picture…"));
                    w.buttons.insert("choose", c.rect);
                    if c.clicked() || (r.clicked() && w.picture.is_none() && own.is_none()) {
                        choose = true;
                    }
                });
                ui.label(RichText::new(tr!("The picture is made square from its middle.")).small().color(pal.secondary));
                if !w.message.is_empty() {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(&w.message).color(egui::Color32::from_rgb(0xe0, 0x30, 0x30))).wrap());
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if w.playlist.is_some() { tr!("Save") } else { tr!("Create") };
                    let b = ui.button(RichText::new(label).strong());
                    w.buttons.insert("ok", b.rect);
                    if b.clicked() || (w.playlist.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        ok = true;
                    }
                    let c = ui.button(tr!("Cancel"));
                    w.buttons.insert("cancel", c.rect);
                    if c.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                });
            });
        });
    if !open || cancel {
        return true;
    }
    p.pl_covers.win = Some(w);
    let pictures = ["jpg", "jpeg", "png", "webp", "bmp", "gif"];
    let file = crate::folderbrowse::file(ctx, choose, "playlist-picture", tr!("Choose a picture"), &pictures, || {
        crate::filepick::FileDialog::new().set_title(tr!("Choose a picture")).add_filter(tr!("Pictures"), &pictures).pick_file()
    });
    if let Some(path) = file {
        p.choose_playlist_picture(&path);
    }
    if ok {
        if let Err(e) = p.apply_playlist_cover() {
            if let Some(w) = p.pl_covers.win.as_mut() {
                w.message = e;
            }
        }
    }
    true
}
