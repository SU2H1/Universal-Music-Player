//! The yearly recap (2.22, issue #13 item 20; `realhires::recap`): on 2 December the year's
//! recap is made and pops up once (`recap_tick()`, at most once an hour; every past year with
//! plays is made too, without a pop-up), and Your Stats' **Yearly Recap…** opens any of them
//! again.  The window shows the recap as a card (a phone story's 9:16): the year's minutes,
//! longest listening streak, top songs, artists, albums and genres and its highlights.  Its
//! colours (background, text, accent) and which sections it shows can be changed, never its
//! numbers; **Save as Image…** writes the card as a PNG picture from a screenshot of the
//! window (`ctx.request_screenshot()`), cut to the card.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, ColorImage, CornerRadius, Rect, RichText, Sense, Ui, Vec2};
use realhires::recap::{self, Recap};
use realhires::{i18n, stats, tr};

use crate::look::{self, Palette};
use crate::pages::elided;
use crate::player::Player;
use crate::phone::PhonePage;

pub const WINDOW_ID: &str = "player-recap";
/// The card at scale 1, in points (9:16).
pub const CARD: Vec2 = vec2(360.0, 640.0);
/// How often the recaps due are looked for.
const CHECK_EVERY: Duration = Duration::from_secs(3600);

/// The recaps and when they were last looked for (`Player::recaps`).
#[derive(Default)]
pub struct Recaps {
    pub list: Vec<Recap>,
    loaded: bool,
    checked: Option<Instant>,
    /// the headless tests of other features run without recaps (their histories would
    /// otherwise pop one up); `recap222.rs` turns them on
    #[cfg(test)]
    pub in_tests: bool,
}

#[cfg(test)]
impl Recaps {
    /// Recaps as at a start, turned on for the tests (`recap222.rs`).
    pub fn testing() -> Self {
        Recaps { in_tests: true, ..Default::default() }
    }
}

/// A section's name on the card and in the window (`recap::SECTIONS`).
pub fn section_label(s: &str) -> String {
    match s {
        "minutes" => tr!("Minutes listened"),
        "streak" => tr!("Longest listening streak"),
        "songs" => tr!("Top songs"),
        "artists" => tr!("Top artists"),
        "albums" => tr!("Top albums"),
        "genres" => tr!("Top genres"),
        "highlights" => tr!("Highlights"),
        _ => s.into(),
    }
    .to_string()
}

fn colour(hex: &str) -> Color32 {
    look::parse_hex(hex)
}

fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// "1 Jun 2025" in the language in use.
fn day(d: &str) -> String {
    i18n::tr_text(&stats::day_label(d))
}

pub struct RecapWin {
    pub year: i32,
    /// where the card was drawn last (for the picture)
    pub card: Option<Rect>,
    /// the picture asked for: where it goes, and the screenshot's answer
    shot: Option<(PathBuf, mpsc::Receiver<Arc<ColorImage>>)>,
    /// the last picture's outcome, shown under the button
    pub saved: Option<Result<PathBuf, String>>,
}

impl RecapWin {
    pub fn new(year: i32) -> Self {
        RecapWin { year, card: None, shot: None, saved: None }
    }

    /// Ask for a screenshot of the next frame; the card is cut out of it and saved at `path`.
    pub fn save_picture_to(&mut self, ctx: &egui::Context, path: &Path) {
        let (tx, rx) = mpsc::channel();
        let ctx2 = ctx.clone();
        ctx.request_screenshot(move |img| {
            let _ = tx.send(img);
            ctx2.request_repaint();
        });
        self.shot = Some((path.to_path_buf(), rx));
        self.saved = None;
    }

    pub fn taking_picture(&self) -> bool {
        self.shot.is_some()
    }

    /// The screenshot came: cut the card out and write the PNG.
    fn poll_picture(&mut self, ctx: &egui::Context) {
        let Some((path, rx)) = &self.shot else { return };
        let img = match rx.try_recv() {
            Ok(img) => img,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.saved = Some(Err(tr!("The picture could not be taken.").to_string()));
                self.shot = None;
                return;
            }
        };
        let path = path.clone();
        self.shot = None;
        let Some(card) = self.card else { return };
        self.saved = Some(write_card(&img, card, ctx.pixels_per_point(), &path).map(|_| path));
    }

    /// Draw the window.  Returns (keep it open, recaps.json must be saved).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, list: &mut [Recap], keys: bool) -> (bool, bool) {
        self.poll_picture(ctx);
        if !list.iter().any(|r| r.year == self.year) {
            match list.last() {
                Some(r) => self.year = r.year,
                None => return (false, false),
            }
        }
        let screen = ctx.content_rect();
        // the card as large as fits (scale 1 at most), the controls beside it
        let scale = ((screen.height() - 150.0) / CARD.y).min((screen.width() - 360.0) / CARD.x).clamp(0.45, 1.0);
        let card_size = CARD * scale;
        let mut open = true;
        let mut save = false;
        let mut pick: Option<PathBuf> = None;
        let years: Vec<i32> = list.iter().map(|r| r.year).rev().collect();
        egui::Window::new(tr!("Yearly Recap"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable(false)
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("Yearly Recap"))
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(card_size, Sense::hover());
                    if let Some(r) = list.iter().find(|r| r.year == self.year) {
                        paint_card(ui, rect, r);
                    }
                    self.card = Some(rect);
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        // (Android 1.6.0: no wider than a phone has room for; the note under the
                        // sections ran past its edge)
                        let room = if crate::phone::is_phone(ctx) { screen.right() - 12.0 - ui.cursor().left() } else { 230.0 };
                        ui.set_width(room.min(230.0));
                        if years.len() > 1 {
                            egui::ComboBox::from_id_salt("recap-year").selected_text(self.year.to_string()).show_ui(ui, |ui| {
                                for y in &years {
                                    ui.selectable_value(&mut self.year, *y, y.to_string());
                                }
                            });
                            ui.add_space(8.0);
                        }
                        let Some(r) = list.iter_mut().find(|r| r.year == self.year) else { return };
                        ui.label(RichText::new(tr!("Colours")).font(look::title(14.0)).color(pal.text));
                        egui::Grid::new("recap-colours").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                            for (name, hex) in [(tr!("Background"), &mut r.look.background), (tr!("Text"), &mut r.look.text), (tr!("Accent"), &mut r.look.accent)] {
                                ui.label(RichText::new(name).color(pal.text));
                                let mut c = rgb(colour(hex));
                                if ui.color_edit_button_srgb(&mut c).changed() {
                                    *hex = look::to_hex(Color32::from_rgb(c[0], c[1], c[2]));
                                    save = true;
                                }
                                ui.end_row();
                            }
                        });
                        if r.look != recap::Look::default() && ui.button(tr!("Reset Colours")).clicked() {
                            r.look = recap::Look::default();
                            save = true;
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new(tr!("Sections")).font(look::title(14.0)).color(pal.text));
                        for s in recap::SECTIONS {
                            let mut on = r.shows(s);
                            if ui.checkbox(&mut on, section_label(s)).changed() {
                                r.set_shown(s, on);
                                save = true;
                            }
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr!("The numbers and rankings are kept as they were on the day the recap came out."))
                                .size(11.5)
                                .color(pal.secondary),
                        );
                        ui.add_space(12.0);
                        if ui.add_enabled(self.shot.is_none(), egui::Button::new(tr!("Save as Image…"))).clicked() {
                            let name = format!("{} {}.png", tr!("Recap"), self.year);
                            pick = crate::filepick::FileDialog::new().set_title(tr!("Save the recap as")).set_file_name(name).add_filter("PNG", &["png"]).save_file();
                        }
                        match &self.saved {
                            Some(Ok(p)) => {
                                ui.label(RichText::new(tr!("Saved as {name}.", name = realhires::paths::file_name(&p.to_string_lossy()))).size(12.0).color(pal.secondary));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(e).size(12.0).color(pal.verdict_error));
                            }
                            None => {}
                        }
                    });
                });
            });
        if let Some(p) = pick {
            let p = if p.extension().is_none() { p.with_extension("png") } else { p };
            self.save_picture_to(ctx, &p);
        }
        let esc = keys && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        (open && !esc, save)
    }
}

/// Cut `card` (points) out of the screenshot and write it as a PNG at `path` (through a
/// temporary file, never over another file half-written).
pub fn write_card(img: &ColorImage, card: Rect, ppp: f32, path: &Path) -> Result<(), String> {
    let [w, h] = img.size;
    let x0 = ((card.left() * ppp).round().max(0.0) as usize).min(w);
    let y0 = ((card.top() * ppp).round().max(0.0) as usize).min(h);
    let x1 = ((card.right() * ppp).round().max(0.0) as usize).min(w);
    let y1 = ((card.bottom() * ppp).round().max(0.0) as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return Err(tr!("The picture could not be taken.").to_string());
    }
    let mut buf = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        for p in &img.pixels[y * w + x0..y * w + x1] {
            buf.extend_from_slice(&p.to_srgba_unmultiplied());
        }
    }
    let tmp = path.with_extension("png.tmp");
    let fail = |e: String| tr!("The picture could not be saved: {error}", error = e).to_string();
    image::save_buffer_with_format(&tmp, &buf, (x1 - x0) as u32, (y1 - y0) as u32, image::ColorType::Rgba8, image::ImageFormat::Png).map_err(|e| fail(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(e.to_string())
    })
}

/// The card: the year's title, then each section shown, with the app's name at the foot.
pub fn paint_card(ui: &Ui, rect: Rect, r: &Recap) {
    let s = rect.width() / CARD.x;
    let p = ui.painter_at(rect);
    let (bg, text, accent) = (colour(&r.look.background), colour(&r.look.text), colour(&r.look.accent));
    let soft = text.gamma_multiply(0.72);
    p.rect_filled(rect, CornerRadius::same((18.0 * s) as u8), bg);
    // a soft glow of the accent at the top right
    p.circle_filled(rect.right_top() + vec2(-40.0, 50.0) * s, 120.0 * s, accent.gamma_multiply(0.18));
    let pad = 24.0 * s;
    let inner = rect.width() - 2.0 * pad;
    let mut y = rect.top() + 26.0 * s;
    let line = |y: &mut f32, t: &str, font: egui::FontId, c: Color32, x: f32, w: f32| {
        let g = elided(ui, t, font, c, w);
        let h = g.size().y;
        p.galley(pos2(x, *y), g, c);
        *y += h;
    };
    let x = rect.left() + pad;
    line(&mut y, &tr!("Your {year} in music", year = r.year), look::title(25.0 * s), text, x, inner);
    line(&mut y, &tr!("From 1 January to 1 December"), look::text(12.0 * s), soft, x, inner);
    y += 16.0 * s;
    let label = |y: &mut f32, t: &str, x: f32, w: f32| line(y, &t.to_uppercase(), look::title(11.0 * s), accent, x, w);
    let shown = |k: &str| r.shows(k);
    if shown("minutes") {
        label(&mut y, &section_label("minutes"), x, inner);
        line(&mut y, &stats::thousands(r.minutes), look::title(40.0 * s), text, x, inner);
        line(&mut y, &crate::player::plural(r.plays.max(0) as usize, "play"), look::text(12.0 * s), soft, x, inner);
        y += 14.0 * s;
    }
    if shown("streak") && r.streak > 0 {
        label(&mut y, &section_label("streak"), x, inner);
        let days = if r.streak == 1 { tr!("One day").to_string() } else { tr!("{n} days in a row", n = stats::thousands(r.streak)).to_string() };
        line(&mut y, &days, look::title(22.0 * s), text, x, inner);
        if !r.streak_from.is_empty() {
            line(&mut y, &tr!("{from} to {to}", from = day(&r.streak_from), to = day(&r.streak_to)), look::text(12.0 * s), soft, x, inner);
        }
        y += 14.0 * s;
    }
    // the top lists two by two, side by side (one alone takes the whole width)
    let lists: [(&str, &[recap::Ranked]); 4] = [("songs", &r.top_songs), ("artists", &r.top_artists), ("albums", &r.top_albums), ("genres", &r.top_genres)];
    for pair in lists.chunks(2) {
        let pair: Vec<&(&str, &[recap::Ranked])> = pair.iter().filter(|(k, rows)| shown(k) && !rows.is_empty()).collect();
        if pair.is_empty() {
            continue;
        }
        let gap = 14.0 * s;
        let w = (inner - gap * (pair.len() - 1) as f32) / pair.len() as f32;
        let mut bottom = y;
        for (i, (k, rows)) in pair.iter().enumerate() {
            let cx = x + i as f32 * (w + gap);
            let mut cy = y;
            label(&mut cy, &section_label(k), cx, w);
            cy += 3.0 * s;
            for (n, row) in rows.iter().enumerate() {
                let name = realhires::i18n::tr_name(&row.name);
                let t = if row.artist.is_empty() || *k == "artists" { format!("{}. {name}", n + 1) } else { format!("{}. {name} · {}", n + 1, realhires::i18n::tr_name(&row.artist)) };
                line(&mut cy, &t, look::text(12.5 * s), if n == 0 { text } else { soft }, cx, w);
                cy += 2.0 * s;
            }
            bottom = bottom.max(cy);
        }
        y = bottom + 12.0 * s;
    }
    if shown("highlights") {
        label(&mut y, &section_label("highlights"), x, inner);
        y += 3.0 * s;
        let mut facts: Vec<(String, String, String)> = vec![
            (tr!("Days with music").to_string(), stats::thousands(r.days), String::new()),
            (tr!("Songs played").to_string(), stats::thousands(r.songs), tr!("by {artists}", artists = crate::player::plural(r.artists.max(0) as usize, "artist")).to_string()),
        ];
        if !r.busiest_day.is_empty() {
            facts.push((tr!("Biggest day").to_string(), day(&r.busiest_day), crate::player::plural(r.busiest_minutes.max(0) as usize, "minute")));
        }
        if (1..=12).contains(&r.top_month) {
            let month = i18n::tr(stats::FULL_MONTHS[r.top_month as usize - 1]).to_string();
            facts.push((tr!("Top month").to_string(), month, crate::player::plural(r.top_month_minutes.max(0) as usize, "minute")));
        }
        let w = (inner - 14.0 * s) / 2.0;
        for row in facts.chunks(2) {
            let mut bottom = y;
            for (i, (name, big, small)) in row.iter().enumerate() {
                let cx = x + i as f32 * (w + 14.0 * s);
                let mut cy = y;
                line(&mut cy, name, look::text(11.0 * s), soft, cx, w);
                line(&mut cy, big, look::title(17.0 * s), text, cx, w);
                if !small.is_empty() {
                    line(&mut cy, small, look::text(11.0 * s), soft, cx, w);
                }
                bottom = bottom.max(cy);
            }
            y = bottom + 8.0 * s;
        }
    }
    // the foot
    p.text(pos2(rect.center().x, rect.bottom() - 16.0 * s), Align2::CENTER_CENTER, realhires::APP_NAME, look::title(11.0 * s), soft);
}

impl Player {
    /// Make the recaps that are due (at most once an hour) and pop up a new one.
    pub fn recap_tick(&mut self, ctx: &egui::Context) {
        #[cfg(test)]
        if !self.recaps.in_tests {
            return;
        }
        // 2.16: not while another computer's library (and its history) is in use
        if self.connlib.is_connected() || self.history.is_none() {
            return;
        }
        if !self.recaps.loaded {
            self.recaps.list = recap::load(None);
            self.recaps.loaded = true;
        }
        if self.recaps.checked.is_some_and(|t| t.elapsed() < CHECK_EVERY) {
            return;
        }
        self.recaps.checked = Some(Instant::now());
        let plays = self.history.as_ref().map(|h| h.plays(0.0, None)).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let new = recap::due(&self.recaps.list, &plays, &stats::local_parts, now);
        if !new.is_empty() {
            self.recaps.list.extend(new);
            self.recaps.list.sort_by_key(|r| r.year);
            self.save_recaps();
        }
        if self.recap_win.is_none() {
            if let Some(year) = recap::unseen(&self.recaps.list) {
                self.open_recap(Some(year));
                ctx.request_repaint();
            }
        }
    }

    pub fn save_recaps(&mut self) {
        if let Err(e) = recap::save(&self.recaps.list, None) {
            realhires::applog::warning("recap", &format!("The yearly recaps could not be saved: {e}"));
        }
    }

    /// Open the recap of `year` (None: the newest); it counts as seen.
    pub fn open_recap(&mut self, year: Option<i32>) {
        if !self.recaps.loaded {
            self.recaps.list = recap::load(None);
            self.recaps.loaded = true;
        }
        let Some(year) = year.or_else(|| self.recaps.list.last().map(|r| r.year)) else { return };
        if let Some(r) = self.recaps.list.iter_mut().find(|r| r.year == year) {
            if !r.seen {
                r.seen = true;
                self.save_recaps();
            }
            self.recap_win = Some(RecapWin::new(year));
        }
    }

    /// Your Stats' button: Yearly Recap… (greyed out until the first one comes out).
    pub fn recap_button(&mut self, ui: &mut Ui) {
        if !self.recaps.loaded {
            self.recaps.list = recap::load(None);
            self.recaps.loaded = true;
        }
        let any = !self.recaps.list.is_empty();
        let r = ui.add_enabled(any, egui::Button::new(tr!("Yearly Recap…")));
        let r = if any { r } else { r.on_disabled_hover_text(tr!("Your recap of the year comes out on 2 December.")) };
        if r.clicked() {
            self.open_recap(None);
        }
    }
}

/// The window, when open; true when it is.
pub fn recap_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
    let Some(mut w) = p.recap_win.take() else { return false };
    let (keep, save) = w.show(ctx, pal, &mut p.recaps.list, keys);
    if save {
        p.save_recaps();
    }
    // a picture being taken keeps the window until it is saved
    if keep || w.taking_picture() {
        p.recap_win = Some(w);
    }
    true
}
