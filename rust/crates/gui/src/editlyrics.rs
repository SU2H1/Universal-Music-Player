//! 2.6 (1ap): Edit Lyrics… in a song's menu edits the song's lyrics line by line.  Synced
//! lyrics are a list of lines, each with the time it is sung at (minutes:seconds.hundredths)
//! and its words: lines can be changed, added (+ after a line, Add Line at the end) and
//! removed (×), and while the song plays a line's clock sets its time to the playing
//! position.  Plain lyrics are one text.  The switch at the top turns synced lyrics into
//! plain ones (the times go) or plain ones into synced ones (every line at 00:00.00, to be
//! timed).  Save writes the lyrics back into the file they came from, else as Settings →
//! Lyrics says (`pastelyrics::save_text()`, through a temporary file); the lines are saved in
//! the order of their times, and the file's tags such as `[ar: …]` are kept.  The edited
//! lyrics replace the file's: no copy of LRCLIB's is kept (the issue's reading), nothing is
//! ever deleted, and the audio is never changed.

use egui::{Align2, Rect, RichText};
use realhires::lyrics::{self, Status};
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::look::Palette;
use crate::player::Player;
use crate::phone::PhonePage;

/// The window's notes (translated where they are shown).
pub const SYNCED_NOTE: &str = n_!(
    "Each line has the time it is sung at, as minutes:seconds.hundredths (01:23.45). The lines are saved in the order of their times."
);
pub const PLAIN_NOTE: &str = n_!("Plain lyrics have no times, so Now Playing shows them without following the song.");

/// One synced line: its time as typed, and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub time: String,
    pub text: String,
}

pub struct EditLyrics {
    pub path: String,
    pub heading: String,
    pub subheading: String,
    pub synced: bool,
    pub lines: Vec<Line>,
    pub plain: String,
    /// the file's tags such as `[ar: …]` or `[length: …]`, kept at its top
    pub tags: Vec<String>,
    /// the lyrics file next to the song the lyrics came from (written back on Save)
    pub file: Option<String>,
    pub error: String,
    /// where each line's time, words, +, × and clock were drawn, and Add Line (tests)
    pub rows: Vec<RowHits>,
    pub add_line: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub struct RowHits {
    pub time: Rect,
    pub text: Rect,
    pub insert: Rect,
    pub remove: Rect,
    pub clock: Option<Rect>,
}

/// "mm:ss.xx" (three digits when the time has thousandths).
pub fn fmt_time(ms: u32) -> String {
    let (m, s, r) = (ms / 60_000, (ms / 1000) % 60, ms % 1000);
    if r % 10 == 0 {
        format!("{m:02}:{s:02}.{:02}", r / 10)
    } else {
        format!("{m:02}:{s:02}.{r:03}")
    }
}

/// A time as typed ("1:23", "01:23.45", "01:23.456"), in milliseconds; None when it is not one.
pub fn parse_time(t: &str) -> Option<u32> {
    let t = t.trim();
    if t.is_empty() || t.contains(['[', ']']) {
        return None;
    }
    match realhires::embed::lrc_entries(&format!("[{t}]")).as_slice() {
        [(ms, _)] => Some(*ms),
        _ => None,
    }
}

/// A tag line of an .lrc file such as `[ar: Aurora Fields]` (not a time, not the instrumental mark).
fn tag_line(line: &str) -> bool {
    let l = line.trim();
    let Some(inner) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else { return false };
    let Some((key, _)) = inner.split_once(':') else { return false };
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphabetic() || c == '#') && !lyrics::is_instrumental_lrc(l)
}

impl EditLyrics {
    /// The window for `path`, starting with the lyrics it has: synced ones as lines, plain
    /// ones as text, an instrumental mark or none as one empty synced line.
    pub fn new(path: &str, heading: String, subheading: String) -> EditLyrics {
        let read = lyrics::read_lyrics_file(path);
        let file = read.as_ref().map(|r| r.2.clone()).filter(|f| f != path); // (inside the song: `save_lyrics()`)
        let mut w = EditLyrics {
            path: path.to_string(),
            heading,
            subheading,
            synced: true,
            lines: vec![],
            plain: String::new(),
            tags: vec![],
            file,
            error: String::new(),
            rows: vec![],
            add_line: None,
        };
        match read {
            Some((Status::Instrumental, ..)) | None => {}
            Some((_, text, _)) if realhires::embed::looks_synced(&text) => {
                w.tags = text.lines().filter(|l| tag_line(l)).map(|l| l.trim().to_string()).collect();
                w.lines = realhires::embed::lrc_entries(&text).into_iter().map(|(ms, text)| Line { time: fmt_time(ms), text }).collect();
            }
            Some((_, text, _)) => {
                w.synced = false;
                w.plain = text.trim_end().to_string();
            }
        }
        if w.synced && w.lines.is_empty() {
            w.lines.push(Line { time: fmt_time(0), text: String::new() });
        }
        w
    }

    /// The switch: synced lines become plain text (the times go), plain text becomes lines
    /// at 00:00.00.
    pub fn set_synced(&mut self, synced: bool) {
        if synced == self.synced {
            return;
        }
        if synced {
            self.lines = self.plain.lines().map(|l| Line { time: fmt_time(0), text: l.trim().to_string() }).collect();
            if self.lines.is_empty() {
                self.lines.push(Line { time: fmt_time(0), text: String::new() });
            }
        } else {
            self.plain = self.lines.iter().map(|l| l.text.trim()).collect::<Vec<_>>().join("\n");
        }
        self.synced = synced;
        self.error.clear();
    }

    /// A new line after line `i` (at its time), or at the end after the last one.
    pub fn insert_after(&mut self, i: Option<usize>) {
        let at = i.map(|i| i + 1).unwrap_or(self.lines.len()).min(self.lines.len());
        let time = at.checked_sub(1).and_then(|j| self.lines.get(j)).map(|l| l.time.clone()).unwrap_or_else(|| fmt_time(0));
        self.lines.insert(at, Line { time, text: String::new() });
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.lines.len() {
            self.lines.remove(i);
        }
    }

    /// The text to save: the tags, then each line as `[mm:ss.xx] words` in the order of their
    /// times (lines of the same time keep their order); or the plain text.  The sentence of
    /// what is wrong otherwise.
    pub fn text(&self) -> Result<String, String> {
        if !self.synced {
            return Ok(self.plain.trim().to_string());
        }
        let mut timed = vec![];
        for (n, l) in self.lines.iter().enumerate() {
            let Some(ms) = parse_time(&l.time) else {
                return Err(tr!(
                    "Line {n} has no time that can be read: write it as minutes:seconds.hundredths, such as 01:23.45.",
                    n = n + 1
                ));
            };
            timed.push((ms, l.text.trim()));
        }
        if timed.iter().all(|(_, t)| t.is_empty()) {
            return Err(tr!("There are no lyrics to save.").to_string());
        }
        timed.sort_by_key(|(ms, _)| *ms);
        let mut out: Vec<String> = self.tags.clone();
        out.extend(timed.into_iter().map(|(ms, t)| if t.is_empty() { format!("[{}]", fmt_time(ms)) } else { format!("[{}] {t}", fmt_time(ms)) }));
        Ok(out.join("\n"))
    }

    pub fn save(&self, cfg: &realhires::settings::Settings) -> Result<(), String> {
        let text = self.text()?;
        crate::pastelyrics::save_text(&self.path, self.file.as_deref(), &text, cfg)
    }
}

impl Player {
    /// Edit Lyrics… in a song's menu (2.6, 1ap).
    pub fn edit_lyrics(&mut self, path: &str) {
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
        self.edit_lyrics_win = Some(EditLyrics::new(path, heading, sub));
    }
}

/// Draw the window; true while it is open (Esc belongs to it then).
pub fn edit_lyrics_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(mut w) = p.edit_lyrics_win.take() else { return false };
    let mut open = true;
    let (mut save, mut cancel) = (false, false);
    let screen = ctx.content_rect();
    // the playing position, for a line's clock while this song plays
    let playing = p.now.as_ref().is_some_and(|n| n.path == w.path).then(|| p.engine.position()).flatten();
    let width = 560.0f32.min(screen.width() - 60.0);
    egui::Window::new(tr!("Edit Lyrics"))
        .id(egui::Id::unique("player-edit-lyrics"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Edit Lyrics"))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(&w.heading).font(crate::look::title(18.0)).color(pal.text));
            if !w.subheading.is_empty() {
                ui.label(RichText::new(&w.subheading).color(pal.secondary));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut synced = w.synced;
                ui.selectable_value(&mut synced, true, tr!("Synced (with times)"));
                ui.selectable_value(&mut synced, false, tr!("Plain text"));
                w.set_synced(synced);
            });
            let note = if w.synced { SYNCED_NOTE } else { PLAIN_NOTE };
            ui.add(egui::Label::new(RichText::new(realhires::i18n::tr(note)).small().color(pal.secondary)).wrap());
            ui.add_space(6.0);
            let height = (screen.height() - 300.0).clamp(120.0, 420.0);
            w.rows.clear();
            w.add_line = None;
            if w.synced {
                let mut insert = None;
                let mut remove = None;
                let mut stamp = None;
                egui::ScrollArea::vertical().id_salt("edit-lyrics-lines").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, line) in w.lines.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let bad = parse_time(&line.time).is_none();
                            let color = if bad { crate::style::error_color(pal) } else { pal.text };
                            let time = ui.add(
                                egui::TextEdit::singleline(&mut line.time)
                                    .id(egui::Id::unique(("edit-lyrics-time", i)))
                                    .desired_width(74.0)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(color),
                            );
                            let clock = playing.map(|_| {
                                let r = icons::button(ui, Icon::Clock, 22.0, false, true, &tr!("Set to the playing position"));
                                if r.clicked() {
                                    stamp = Some(i);
                                }
                                r.rect
                            });
                            let text = ui.add(
                                egui::TextEdit::singleline(&mut line.text)
                                    .id(egui::Id::unique(("edit-lyrics-text", i)))
                                    .desired_width((width - 74.0 - 3.0 * 30.0 - 30.0).max(160.0)),
                            );
                            let plus = ui.add(egui::Button::new("+").min_size(egui::vec2(24.0, 22.0))).on_hover_text(tr!("Add a line after this one"));
                            if plus.clicked() {
                                insert = Some(i);
                            }
                            let x = icons::button(ui, Icon::Close, 20.0, false, true, &tr!("Remove this line"));
                            if x.clicked() {
                                remove = Some(i);
                            }
                            w.rows.push(RowHits { time: time.rect, text: text.rect, insert: plus.rect, remove: x.rect, clock });
                        });
                    }
                });
                if let (Some(i), Some(pos)) = (stamp, playing) {
                    w.lines[i].time = fmt_time((pos.max(0.0) * 1000.0).round() as u32);
                }
                if let Some(i) = insert {
                    w.insert_after(Some(i));
                }
                if let Some(i) = remove {
                    w.remove(i);
                }
                ui.add_space(4.0);
                let add = ui.button(tr!("Add Line"));
                w.add_line = Some(add.rect);
                if add.clicked() {
                    w.insert_after(None);
                }
            } else {
                egui::ScrollArea::vertical().id_salt("edit-lyrics-plain").max_height(height).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut w.plain)
                            .id(egui::Id::unique("edit-lyrics-plain-text"))
                            .desired_width(width)
                            .desired_rows(((height - 12.0) / 18.0) as usize),
                    );
                });
            }
            if !w.error.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&w.error).color(crate::style::error_color(pal))).wrap());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new(tr!("Save")).strong()).clicked() {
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
        p.edit_lyrics_win = Some(w);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_and_written() {
        assert_eq!(fmt_time(0), "00:00.00");
        assert_eq!(fmt_time(83_450), "01:23.45");
        assert_eq!(fmt_time(83_456), "01:23.456");
        assert_eq!(fmt_time(3_600_000), "60:00.00");
        assert_eq!(parse_time("01:23.45"), Some(83_450));
        assert_eq!(parse_time(" 1:23 "), Some(83_000));
        assert_eq!(parse_time("01:23.456"), Some(83_456));
        for bad in ["", "1.23", "ab:cd", "[01:23.45]", "01:23.45x"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert!(tag_line("[ar: Aurora Fields]") && tag_line("[length: 03:12]"));
        assert!(!tag_line("[00:01.00] words") && !tag_line("[au: instrumental]") && !tag_line("words"));
    }
}
