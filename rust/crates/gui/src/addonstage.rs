//! An add-on's stage (`realhires::addonstage`): the picture the Karaoke add-on composes while a
//! song plays, drawn over the whole window, with a bar below it for the music, the add-on's own
//! controls, full screen and Close.  The add-on is asked for one picture at a time (its size, the
//! song and the second that is heard) and the last one stays until the next has come, so a slow
//! add-on never holds up the app.  Behind it lies the picture or video it names, which FFmpeg
//! reads in a thread, or the song's cover, blurred.  At the end of a song a stage that holds the
//! music (`Stage::hold`) stays with the song it shows; the next one plays when the user asks.

use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, ColorImage, CornerRadius, Frame, Galley, Margin, Painter, Pos2, Rect, RichText, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui};
use realhires::addonstage::{self as s, Align, Colour, Run, Shape, Stage, Wish};
use realhires::addonwindow::{self, Control};
use realhires::addons::{self as a, Want};
use realhires::json::Value;
use realhires::tr;

use crate::addonpanel::{control_ui, picker_ui, Bench, Picked, Picker};
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{fmt_time, Player};

/// The size a picture or video behind the stage is read at.
const BACK_W: usize = 1280;
const BACK_H: usize = 720;
/// The size the blurred cover is made at.
const COVER_PX: usize = 96;
/// An add-on that has not answered for this long is asked again.
const PATIENCE: Duration = Duration::from_secs(2);

/// An add-on's open stage.
pub struct StageUi {
    pub addon: String,
    name: String,
    /// the picture drawn (None: the add-on has not given one yet)
    pub shown: Option<Box<Stage>>,
    /// when it was asked for the picture it has not given yet
    asked: Option<Instant>,
    /// the song was played to its end (and nothing followed it)
    pub ended: bool,
    /// the window was made full screen from here (or was when the stage opened)
    full: bool,
    backdrop: Option<Backdrop>,
    /// what the controls keep between frames, and how wide each was drawn last
    bench: Bench,
    /// 2.46: the list of songs to choose from (its search is kept while the stage is open)
    picker: Picker,
    widths: Vec<f32>,
    /// answers whose controls are older than what the user just did
    stale: u8,
    /// (tests) the Close button
    pub close_rect: Option<Rect>,
}

/// What lies behind the stage, read or made in a thread.
struct Backdrop {
    source: Source,
    frames: Arc<Frames>,
    texture: Option<TextureHandle>,
}

#[derive(Clone, PartialEq)]
enum Source {
    File(String),
    /// the cover of this song
    Cover(String),
}

#[derive(Default)]
struct Frames {
    /// the newest picture not shown yet
    next: Mutex<Option<ColorImage>>,
    child: Mutex<Option<Child>>,
    stop: AtomicBool,
    /// the file gave no picture
    failed: AtomicBool,
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.frames.stop.store(true, Ordering::Relaxed);
        if let Some(c) = self.frames.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

impl Backdrop {
    fn new(source: Source, ctx: &egui::Context, texture: Option<TextureHandle>) -> Backdrop {
        let frames = Arc::new(Frames::default());
        let (f, from, ctx) = (frames.clone(), source.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("addon-stage-back".into()).spawn(move || {
            let shown = match &from {
                Source::File(path) => play_back(path, &f, &ctx),
                Source::Cover(song) => cover_back(song).map(|i| show(&f, &ctx, i)).is_some(),
            };
            if !shown {
                f.failed.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
        Backdrop { source, frames, texture }
    }
}

fn show(f: &Frames, ctx: &egui::Context, image: ColorImage) {
    *f.next.lock().unwrap() = Some(image);
    ctx.request_repaint();
}

/// Reads a picture, or a video over and over at its own speed and without its sound (false: it
/// gave no picture at all).
fn play_back(path: &str, f: &Frames, ctx: &egui::Context) -> bool {
    let still = matches!(realhires::paths::extension(path).to_ascii_lowercase().trim_start_matches('.'), "jpg" | "jpeg" | "png" | "webp" | "bmp");
    let fill = format!("scale={BACK_W}:{BACK_H}:force_original_aspect_ratio=increase,crop={BACK_W}:{BACK_H}");
    let mut cmd = realhires::probe::command(realhires::probe::tool("ffmpeg"));
    cmd.args(["-v", "error", "-nostdin"]);
    if !still {
        cmd.args(["-re", "-stream_loop", "-1"]);
    }
    cmd.args(["-i", path, "-map", "0:v:0", "-an", "-sn"]);
    if still {
        cmd.args(["-frames:v", "1", "-vf", &fill]);
    } else {
        cmd.args(["-vf", &format!("fps=24,{fill}")]);
    }
    cmd.args(["-pix_fmt", "rgba", "-f", "rawvideo", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return false };
    let out = child.stdout.take();
    *f.child.lock().unwrap() = Some(child);
    let mut any = false;
    if let Some(mut out) = out {
        let mut bytes = vec![0u8; BACK_W * BACK_H * 4];
        while !f.stop.load(Ordering::Relaxed) && out.read_exact(&mut bytes).is_ok() {
            any = true;
            show(f, ctx, ColorImage::from_rgba_unmultiplied([BACK_W, BACK_H], &bytes));
        }
    }
    if let Some(mut c) = f.child.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    any || f.stop.load(Ordering::Relaxed)
}

/// A song's cover, small and blurred, for a background out of focus.
fn cover_back(song: &str) -> Option<ColorImage> {
    let png = realhires::covers::cover_png(&[song.to_string()], COVER_PX as u32)?;
    let rgba = image::load_from_memory(&png).ok()?.to_rgba8();
    let small = image::imageops::resize(&rgba, COVER_PX as u32, COVER_PX as u32, image::imageops::FilterType::Triangle);
    let soft = image::imageops::blur(&small, 5.0);
    Some(ColorImage::from_rgba_unmultiplied([COVER_PX, COVER_PX], soft.as_raw()))
}

impl Player {
    /// What an answer of the add-on says about its stage and the songs to play.
    pub(crate) fn addon_stage_says(&mut self, addon: &str, name: &str, answer: &Value) {
        let mine = self.addons.stage.as_ref().is_some_and(|s| s.addon == addon);
        match s::wish(answer) {
            Some(Wish::Open) if !mine && !cfg!(target_os = "android") => self.start_stage(addon, name),
            Some(Wish::Close) if mine => self.close_addon_stage(),
            Some(Wish::Show(stage)) if mine => {
                let st = self.addons.stage.as_mut().unwrap();
                let held = st.shown.as_ref().is_some_and(|s| s.hold);
                let mut stage = stage;
                // (a control being moved, or just moved, is newer than what the add-on knew)
                let moving = st.bench.changed.is_some() || self.ctx.input(|i| i.pointer.any_down());
                if moving || st.stale > 0 {
                    st.stale = st.stale.saturating_sub(1);
                    if let Some(old) = &mut st.shown {
                        stage.controls = std::mem::take(&mut old.controls);
                        stage.songs = old.songs.take();
                    }
                }
                let holds = stage.hold;
                st.shown = Some(stage);
                st.asked = None;
                if holds != held {
                    self.update_next();
                }
            }
            _ => {}
        }
        let songs = s::songs_to_play(answer);
        if !songs.is_empty() {
            self.play_list(songs, None, name);
        }
    }

    fn start_stage(&mut self, addon: &str, name: &str) {
        self.close_addon_stage(); // (another add-on's)
        self.addons.stage = Some(StageUi {
            addon: addon.to_string(),
            name: name.to_string(),
            shown: None,
            asked: None,
            ended: false,
            full: self.full_screen.is_some(),
            backdrop: None,
            bench: Bench::default(),
            picker: Picker::default(),
            widths: vec![],
            stale: 0,
            close_rect: None,
        });
    }

    /// Open its screen in Settings → Add-ons, or its entry in the sidebar and on the Library
    /// page (2.46): no song has to play.
    pub fn open_addon_stage(&mut self, addon: &str) {
        if !self.stage_addons().iter().any(|a| a == addon) {
            return;
        }
        let name = self.addons.list.entry(addon).map(|e| e.manifest.name.clone()).unwrap_or_default();
        self.start_stage(addon, &name);
    }

    /// 2.46: the ids of the running add-ons with a screen of their own (the desktop's only).
    pub(crate) fn stage_addons(&self) -> Vec<String> {
        if cfg!(target_os = "android") {
            return vec![];
        }
        let runs = |id: &str| matches!(self.addons.list.status(id), a::Status::Running | a::Status::Starting);
        self.addons.list.entries.iter().filter(|e| e.manifest.stage && runs(&e.manifest.id)).map(|e| e.manifest.id.clone()).collect()
    }

    /// The user closed the stage: the add-on is told, and the next song follows again.
    pub fn close_addon_stage(&mut self) {
        let Some(st) = self.addons.stage.take() else { return };
        self.addons.list.send(&st.addon, &s::closed_json(), Want::Nothing);
        if st.full && self.full_screen.is_none() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        self.update_next();
    }

    /// An open stage keeps the next song from following by itself.
    pub(crate) fn stage_holds(&self) -> bool {
        self.addons.stage.as_ref().and_then(|s| s.shown.as_ref()).is_some_and(|s| s.hold)
    }

    pub(crate) fn stage_song_ended(&mut self) {
        if let Some(st) = &mut self.addons.stage {
            st.ended = true;
        }
    }

    /// An add-on's `play_song`: a song of the library (`path`), from second `position` on.
    pub(crate) fn addon_plays(&mut self, name: &str, data: &Value) {
        let Some(path) = data.get("path").and_then(Value::as_str).filter(|p| self.lib.has(p)).map(str::to_string) else { return };
        if self.now.as_ref().is_some_and(|n| n.path == path) {
            self.play_path(&path);
        } else {
            self.play_list(vec![path], None, name);
        }
        let position = data.get("position").and_then(Value::as_f64).unwrap_or(0.0);
        if position > 0.0 {
            self.engine.seek(position);
        }
    }

    /// Asks the add-on for the next picture, once it has given the last one.
    fn ask_for_picture(&mut self, st: &mut StageUi, size: egui::Vec2) {
        if st.asked.is_some_and(|t| t.elapsed() < PATIENCE) {
            return;
        }
        let path = self.now.as_ref().map(|n| n.path.clone());
        let active = self.now.as_ref().is_some_and(|n| n.active);
        st.ended &= !active;
        let duration = path.as_ref().and_then(|p| self.lib.track(p)).map_or(0.0, |t| t.duration);
        let moment = s::Moment {
            width: size.x,
            height: size.y,
            song: path.as_ref().map_or(Value::Null, |p| self.lib.track(p).map(a::song_json).unwrap_or_else(|| a::path_json(p))),
            state: match active {
                true if self.engine.is_paused() => "paused",
                true => "playing",
                false => "stopped",
            },
            position: if active { self.engine.position().unwrap_or(0.0) } else if st.ended { duration } else { 0.0 },
            duration,
            ended: st.ended,
        };
        if self.addons.list.send(&st.addon, &s::frame_json(&moment), Want::Everything) {
            st.asked = Some(Instant::now());
        }
    }
}

/// The stage over the whole window, and the bar below it.
pub fn stage_ui(p: &mut Player, ui: &mut Ui, pal: &Palette) {
    let Some(mut st) = p.addons.stage.take() else { return };
    let ctx = ui.ctx().clone();
    if !matches!(p.addons.list.status(&st.addon), a::Status::Running | a::Status::Starting) {
        p.addons.stage = Some(st); // switched off or removed
        p.close_addon_stage();
        return;
    }
    let mut open = true;
    egui::Panel::bottom("player-addon-stage-bar")
        .resizable(false)
        .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin { left: 14, right: 14, top: 8, bottom: 8 }))
        .show(ui, |ui| bar_ui(p, ui, pal, &mut st, &mut open));
    egui::CentralPanel::default().frame(Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
        let r = ui.max_rect();
        p.ask_for_picture(&mut st, r.size());
        let painter = ui.painter().with_clip_rect(r);
        backdrop(p, &painter, r, &mut st);
        match &st.shown {
            Some(stage) => stage.shapes.iter().for_each(|shape| paint(&painter, r.min, shape)),
            None => {
                painter.text(r.center(), egui::Align2::CENTER_CENTER, &st.name, look::title(28.0), Color32::WHITE);
            }
        }
        songs_ui(p, ui, pal, &mut st, r);
    });
    let esc = p.confirm.is_none() && !p.page_search.popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    // (a new picture whenever the last one was drawn: the add-on follows the voice)
    ctx.request_repaint_after(if p.is_playing() { Duration::from_millis(8) } else { Duration::from_millis(60) });
    p.addons.stage = Some(st);
    if esc || !open {
        p.close_addon_stage();
    }
}

/// 2.46: the player's songs over the stage, when the add-on asks for one to be chosen.
fn songs_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, st: &mut StageUi, r: Rect) {
    let Some(songs) = st.shown.as_ref().and_then(|s| s.songs.clone()) else {
        // (the next list begins anew, with the search box ready to type in)
        if st.picker.shown.is_some() {
            st.picker = Picker::default();
        }
        return;
    };
    let area = Rect::from_center_size(r.center(), vec2((r.width() - 48.0).min(820.0), r.height() - 48.0));
    ui.painter().rect_filled(area, CornerRadius::same(12), pal.bg);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(18.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    let ui = &mut inner;
    ui.set_clip_rect(area);
    ui.add(egui::Label::new(RichText::new(songs.title.as_str()).font(look::title(22.0)).color(pal.text)).truncate());
    ui.add_space(8.0);
    let height = area.bottom() - 18.0 - ui.cursor().top() - 40.0;
    if let Picked::Song(path) = picker_ui(p, ui, pal, &mut st.picker, height, false) {
        let song = p.lib.track(&path).map(a::song_json).unwrap_or_else(|| a::path_json(&path));
        p.addons.list.send(&st.addon, &addonwindow::input_json(&songs.key, song), Want::Everything);
        st.stale = u8::from(st.asked.is_some());
        // (gone at once: the add-on's next picture says what comes)
        if let Some(stage) = &mut st.shown {
            stage.songs = None;
        }
    }
}

/// The picture or video the add-on names, else the song's cover out of focus.
fn backdrop(p: &Player, painter: &Painter, r: Rect, st: &mut StageUi) {
    let song = p.now.as_ref().map(|n| Source::Cover(n.path.clone()));
    let file = st.shown.as_ref().and_then(|s| s.background.file.clone()).map(Source::File);
    let failed = |b: &Option<Backdrop>, s: &Source| b.as_ref().is_some_and(|b| b.source == *s && b.frames.failed.load(Ordering::Relaxed));
    let unreadable = st.bench.unreadable.as_ref();
    let want = match file {
        Some(Source::File(f)) if unreadable == Some(&f) => song,
        Some(f) if failed(&st.backdrop, &f) => {
            if let Source::File(f) = f {
                st.bench.unreadable = Some(f);
            }
            song
        }
        Some(f) => Some(f),
        None => song,
    };
    if st.backdrop.as_ref().map(|b| &b.source) != want.as_ref() {
        // (the last picture stays until the new one is there)
        let last = st.backdrop.take().and_then(|b| b.texture.clone());
        st.backdrop = want.map(|w| Backdrop::new(w, painter.ctx(), last));
    }
    let Some(b) = &mut st.backdrop else { return };
    if let Some(image) = b.frames.next.lock().unwrap().take() {
        match &mut b.texture {
            Some(t) if t.size() == image.size => t.set(image, TextureOptions::LINEAR),
            t => *t = Some(painter.ctx().load_texture("addon-stage-back", image, TextureOptions::LINEAR)),
        }
    }
    if let Some(t) = &b.texture {
        // the middle of the picture fills the stage
        let (have, need) = (t.aspect_ratio(), r.width() / r.height().max(1.0));
        let part = if have > need { vec2(need / have, 1.0) } else { vec2(1.0, have / need) };
        painter.image(t.id(), r, Rect::from_center_size(pos2(0.5, 0.5), part), Color32::WHITE);
    }
    let dim = st.shown.as_ref().map_or(0.3, |s| s.background.dim);
    painter.rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((dim * 255.0) as u8));
}

fn colour(c: &Colour) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn stroke(line: &Option<Colour>, thick: f32) -> Stroke {
    line.as_ref().map_or(Stroke::NONE, |c| Stroke::new(thick.max(0.5), colour(c)))
}

fn paint(p: &Painter, o: Pos2, shape: &Shape) {
    let clear = |c: &Option<Colour>| c.as_ref().map_or(Color32::TRANSPARENT, colour);
    match shape {
        Shape::Rect { x, y, w, h, round, fill, line, thick } => {
            let r = Rect::from_min_size(o + vec2(*x, *y), vec2(*w, *h));
            p.rect(r, CornerRadius::same(round.min(255.0) as u8), clear(fill), stroke(line, *thick), StrokeKind::Middle);
        }
        Shape::Circle { x, y, r, fill, line, thick } => {
            p.circle(o + vec2(*x, *y), *r, clear(fill), stroke(line, *thick));
        }
        Shape::Path { points, line, thick } => {
            p.add(egui::Shape::line(points.iter().map(|(x, y)| o + vec2(*x, *y)).collect(), Stroke::new(*thick, colour(line))));
        }
        Shape::Text { x, y, w, size, align, fill, text } => {
            let lay = |size: f32| p.layout_no_wrap(text.clone(), look::title(size), Color32::PLACEHOLDER);
            let mut g = lay(*size);
            if *w > 0.0 && g.size().x > *w {
                g = lay(size * w / g.size().x);
            }
            let left = start(*x, g.size().x, *align);
            p.galley_with_override_text_color(o + vec2(left, y - g.size().y / 2.0), g, colour(fill));
        }
        Shape::Lyric { x, y, w, size, align, from, to, edge, runs } => lyric(p, o + vec2(*x, *y), *w, *size, *align, [from, to, edge], runs),
    }
}

/// Where a line `long` points wide begins that starts at `x`, has its middle or its end there.
fn start(x: f32, long: f32, align: Align) -> f32 {
    match align {
        Align::Left => x,
        Align::Centre => x - long / 2.0,
        Align::Right => x - long,
    }
}

/// How large a reading is beside its letters.
const RUBY: f32 = 0.42;

/// The runs of a line of lyrics: letters and readings laid out, and how wide each run is.
fn runs_laid(p: &Painter, runs: &[Run], size: f32) -> Vec<(Arc<Galley>, Option<Arc<Galley>>, f32)> {
    runs.iter()
        .map(|r| {
            let text = p.layout_no_wrap(r.text.clone(), look::title(size), Color32::PLACEHOLDER);
            let ruby = (!r.ruby.is_empty()).then(|| p.layout_no_wrap(r.ruby.clone(), look::title(size * RUBY), Color32::PLACEHOLDER));
            let wide = text.size().x.max(ruby.as_ref().map_or(0.0, |g| g.size().x));
            (text, ruby, wide)
        })
        .collect()
}

/// A line of lyrics: outlined letters with their readings above, filled from the left.
fn lyric(p: &Painter, at: Pos2, w: f32, size: f32, align: Align, [from, to, edge]: [&Colour; 3], runs: &[Run]) {
    let mut size = size;
    let mut laid = runs_laid(p, runs, size);
    let mut long: f32 = laid.iter().map(|l| l.2).sum();
    if w > 0.0 && long > w {
        size *= w / long;
        laid = runs_laid(p, runs, size);
        long = laid.iter().map(|l| l.2).sum();
    }
    let mut x = start(at.x, long, align);
    // each piece of text with its place, the left end and width of its run and how much is filled
    let mut pieces: Vec<(Pos2, Arc<Galley>, f32, f32, f32, f32)> = vec![];
    for (run, (text, ruby, wide)) in runs.iter().zip(laid) {
        let top = at.y - text.size().y / 2.0;
        let thick = (size * 0.07).max(1.5);
        if let Some(g) = ruby {
            pieces.push((pos2(x + (wide - g.size().x) / 2.0, top - g.size().y * 0.72), g, x, wide, run.fill, (thick * 0.6).max(1.2)));
        }
        pieces.push((pos2(x + (wide - text.size().x) / 2.0, top), text, x, wide, run.fill, thick));
        x += wide;
    }
    let d = std::f32::consts::FRAC_1_SQRT_2;
    let around = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (d, d), (d, -d), (-d, d), (-d, -d)];
    for (pos, g, _, _, _, thick) in &pieces {
        for (dx, dy) in around {
            p.galley_with_override_text_color(*pos + vec2(dx, dy) * *thick, g.clone(), colour(edge));
        }
    }
    for (pos, g, left, wide, fill, _) in pieces {
        let split = left + wide * fill;
        let all = p.clip_rect();
        for (part, c) in [(all.with_min_x(all.left().max(split)), from), (all.with_max_x(all.right().min(split)), to)] {
            if part.width() > 0.0 && (fill > 0.0 || part.left() > all.left() - 1.0) {
                p.with_clip_rect(part).galley_with_override_text_color(pos, g.clone(), colour(c));
            }
        }
    }
}

/// The bar below the stage: the music, the window, and the add-on's controls.
fn bar_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, st: &mut StageUi, open: &mut bool) {
    ui.horizontal(|ui| {
        let playing = p.is_playing();
        let (icon, tip) = if playing { (Icon::Pause, tr!("Pause")) } else { (Icon::Play, tr!("Play")) };
        if icons::button(ui, icon, 30.0, false, true, tip).clicked() {
            p.toggle_play();
        }
        let at = p.now.as_ref().filter(|n| n.active).and_then(|_| p.engine.position()).unwrap_or(0.0);
        let track = p.now.as_ref().and_then(|n| p.lib.track(&n.path));
        let duration = track.map_or(0.0, |t| t.duration);
        let title = track.map(|t| [t.display_title().to_string(), t.artist.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ")).unwrap_or_default();
        ui.label(RichText::new(fmt_time(at)).color(pal.secondary));
        let mut second = at;
        ui.spacing_mut().slider_width = (ui.available_width() * 0.4).clamp(120.0, 420.0);
        let slider = ui.add_enabled(duration > 0.0 && p.now.as_ref().is_some_and(|n| n.active), egui::Slider::new(&mut second, 0.0..=duration.max(1.0)).show_value(false));
        // (a click or the end of a drag: each jump begins the song's sound anew)
        let id = slider.id.with("to");
        if slider.dragged() || slider.changed() {
            ui.data_mut(|d| d.insert_temp(id, second));
        }
        if !slider.is_pointer_button_down_on() {
            if let Some(to) = ui.data_mut(|d| d.remove_temp::<f64>(id)) {
                p.engine.seek(to);
            }
        }
        ui.label(RichText::new(fmt_time(duration)).color(pal.secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = icons::button(ui, Icon::Close, 28.0, false, true, tr!("Close"));
            st.close_rect = Some(close.rect);
            if close.clicked() {
                *open = false;
            }
            let (icon, tip) = if st.full { (Icon::ExitFullScreen, tr!("Leave full screen")) } else { (Icon::FullScreen, tr!("Full screen")) };
            if icons::button(ui, icon, 28.0, false, true, tip).clicked() {
                st.full = !st.full;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(st.full));
            }
            ui.add(egui::Label::new(RichText::new(title).color(pal.text)).truncate());
        });
    });
    let Some(stage) = &mut st.shown else { return };
    if stage.controls.is_empty() {
        return;
    }
    ui.add_space(4.0);
    // the controls side by side, in as many rows as they need (as wide as they were drawn last)
    st.widths.resize(stage.controls.len(), 0.0);
    let mut told: Option<(String, Value)> = None;
    let (gap, room) = (18.0, ui.available_width());
    let mut k = 0;
    ui.spacing_mut().slider_width = 90.0;
    while k < stage.controls.len() {
        let mut end = k + 1;
        let mut used = st.widths[k];
        while end < stage.controls.len() && used + gap + st.widths[end] <= room {
            used += gap + st.widths[end];
            end += 1;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for i in k..end {
                // (never squeezed: one that does not fit any more is in the next row a frame later)
                let c = &mut stage.controls[i];
                let r = ui.allocate_ui(vec2(room, ui.available_height()), |ui| control_ui(p, ui, pal, c, &mut st.bench, &mut told)).response.rect;
                if (r.width() - st.widths[i]).abs() > 0.5 {
                    st.widths[i] = r.width();
                    ui.ctx().request_repaint();
                }
                ui.add_space(gap - 6.0);
            }
        });
        k = end;
    }
    if told.is_none() && !ui.ctx().input(|i| i.pointer.any_down()) {
        if let Some(key) = st.bench.changed.take() {
            told = stage.controls.iter().find_map(|c| match c {
                Control::Number { key: k, value, .. } if *k == key => Some((k.clone(), Value::Float(*value))),
                _ => None,
            });
        }
    }
    if let Some((key, value)) = told {
        if key == "background" {
            st.bench.unreadable = None;
        }
        p.addons.list.send(&st.addon, &addonwindow::input_json(&key, value), Want::Everything);
        // the picture asked for before this knows nothing of it
        st.stale = u8::from(st.asked.is_some());
    }
}

#[cfg(test)]
impl StageUi {
    /// Where the controls were drawn last, by key.
    pub fn rects(&self) -> &std::collections::HashMap<String, Rect> {
        &self.bench.rects
    }
}
