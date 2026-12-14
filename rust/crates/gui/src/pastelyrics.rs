//! 2.6 (1g): Paste Lyrics… in a song's menu opens a window to paste or type the song's
//! lyrics.  The text starts as the lyrics the song already has (so they can be corrected),
//! and Save keeps them as downloaded lyrics are kept: synced when the text has LRC time
//! stamps, plain otherwise.  Lyrics already in a file next to the song are written back
//! into that file (through a temporary file, `lyrics::write_text()`); a song without such a
//! file gets them as Settings → Lyrics says (`lyrics::save_lyrics()`: an .lrc or .txt, or
//! inside the song).  Nothing is ever deleted, and the audio is never changed.

use egui::{Align2, RichText};
use realhires::i18n::{self, tr_text};
use realhires::lyrics::{self, Lyrics, Status};
use realhires::{n_, tr};

use crate::look::Palette;
use crate::player::Player;
use crate::phone::PhonePage;

/// The window's note (translated where it is shown).
pub const NOTE: &str = n_!(
    "Paste or type the lyrics. Lines with time stamps such as [01:23.45] are saved as synced lyrics, any other text as plain lyrics."
);

pub struct PasteLyrics {
    pub path: String,
    /// the song's title, and "artist · album"
    pub heading: String,
    pub subheading: String,
    pub text: String,
    /// the lyrics file next to the song that the text came from (written back on Save)
    pub file: Option<String>,
    pub error: String,
    focus: bool,
}

impl PasteLyrics {
    /// The window for `path`, starting with the lyrics it has (an instrumental mark: none).
    pub fn new(path: &str, heading: String, subheading: String) -> PasteLyrics {
        let (text, file) = match lyrics::read_lyrics_file(path) {
            Some((Status::Instrumental, _, f)) => (String::new(), Some(f)),
            Some((_, text, f)) => (text, Some(f)),
            None => (String::new(), None),
        };
        // (lyrics inside the song are saved again through `save_lyrics()`)
        let file = file.filter(|f| f != path);
        PasteLyrics { path: path.to_string(), heading, subheading, text, file, error: String::new(), focus: true }
    }

    /// Save the text; the sentence of what went wrong otherwise.
    pub fn save(&self, cfg: &realhires::settings::Settings) -> Result<(), String> {
        save_text(&self.path, self.file.as_deref(), &self.text, cfg)
    }
}

/// Save a song's lyrics typed or edited by the user (1g, and 1ap's Edit Lyrics): back into
/// `file`, the lyrics file next to the song they came from, else as Settings → Lyrics says;
/// synced when the text has LRC time stamps, plain otherwise.  The sentence of what went
/// wrong otherwise.
pub fn save_text(path: &str, file: Option<&str>, text: &str, cfg: &realhires::settings::Settings) -> Result<(), String> {
    {
        let text = text.trim_matches(|c| c == '\n' || c == '\r');
        if text.trim().is_empty() {
            return Err(tr!("There are no lyrics to save.").to_string());
        }
        if let Some(file) = file {
            return lyrics::write_text(file, text).map_err(|e| tr!("The lyrics could not be saved: {error}", error = e));
        }
        let synced = realhires::embed::looks_synced(text);
        let lyr = if synced {
            Lyrics { synced: text.to_string(), plain: lyrics::strip_timestamps(text), ..Default::default() }
        } else {
            Lyrics { plain: text.to_string(), ..Default::default() }
        };
        let mut cfg = cfg.clone();
        cfg.lyrics_plain = true; // (the user's own plain lyrics are always kept)
        cfg.lyrics_existing = lyrics::EXISTING_CHOICES[2].to_string();
        let o = lyrics::save_lyrics(path, &lyr, &cfg, None, false);
        if o.saved() {
            Ok(())
        } else {
            Err(tr_text(&o.message))
        }
    }
}

impl Player {
    /// Paste Lyrics… in a song's menu (2.6, 1g).
    pub fn paste_lyrics(&mut self, path: &str) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let (heading, sub) = match self.lib.track(path) {
            Some(t) => (
                t.display_title(),
                [t.artist.as_str(), t.album.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · "),
            ),
            None => (realhires::paths::file_name(path), String::new()),
        };
        self.paste_win = Some(PasteLyrics::new(path, heading, sub));
    }
}

/// Draw the window; true while it is open (Esc and Enter belong to it then).
pub fn paste_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(mut w) = p.paste_win.take() else { return false };
    let mut open = true;
    let (mut save, mut cancel) = (false, false);
    let screen = ctx.content_rect();
    egui::Window::new(tr!("Paste Lyrics"))
        .id(egui::Id::unique("player-paste-lyrics"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Paste Lyrics"))
        .show(ctx, |ui| {
            ui.label(RichText::new(&w.heading).font(crate::look::title(18.0)).color(pal.text));
            if !w.subheading.is_empty() {
                ui.label(RichText::new(&w.subheading).color(pal.secondary));
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(i18n::tr(NOTE)).small().color(pal.secondary)).wrap());
            ui.add_space(6.0);
            let rows = ((screen.height() - 300.0) / 18.0).clamp(4.0, 16.0) as usize;
            egui::ScrollArea::vertical().id_salt("paste-lyrics-text").max_height(rows as f32 * 18.0 + 12.0).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut w.text)
                        .id(egui::Id::unique("paste-lyrics-text-edit"))
                        .desired_width(480.0f32.min(screen.width() - 80.0))
                        .desired_rows(rows)
                        .font(egui::TextStyle::Monospace),
                );
                if std::mem::take(&mut w.focus) {
                    r.request_focus();
                }
            });
            if !w.error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&w.error).color(egui::Color32::from_rgb(0xe0, 0x30, 0x30)));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!w.text.trim().is_empty(), egui::Button::new(RichText::new(tr!("Save")).strong())).clicked() {
                        save = true;
                    }
                    if ui.button(tr!("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                });
            });
        });
    if save {
        match w.save(&p.scanner.cfg) {
            Ok(()) => {
                p.scanner.lyrics_saved(&w.path);
                return true;
            }
            Err(e) => w.error = e,
        }
    }
    if open && !cancel {
        p.paste_win = Some(w);
    }
    true
}
