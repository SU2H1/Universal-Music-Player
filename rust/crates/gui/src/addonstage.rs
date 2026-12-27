//! An add-on's stage (`realhires::addonstage`): the picture the Karaoke add-on composes while a
//! song plays, drawn over the whole window, with a bar below it for the music, the add-on's own
//! controls, full screen and Close.  The add-on is asked for one picture at a time (its size, the
//! song and the second that is heard) and the last one stays until the next has come, so a slow
//! add-on never holds up the app.  Behind it lies the picture or video it names, which FFmpeg
//! reads in a thread, or the song's cover, blurred.  At the end of a song a stage that holds the
//! music (`Stage::hold`) stays with the song it shows; the next one plays when the user asks.
//! 2.47: a stage that is the whole screen (`Stage::bare`) has no bar: the add-on's own buttons,
//! sliders, text field and scrolling parts are placed in the picture (`place()`), and Esc still
//! closes it, as does a Close button when the add-on stops answering.
//! 2.56: the same shapes are drawn on an add-on's page (`addonpage.rs`), with pictures, colours that
//! fade, texts over several lines and parts where the add-on follows the pointer itself.
//! 2.52: a stage may come by itself when nobody uses the player (`addonidle.rs`), and says how
//! often it needs a new picture, so that one that stands for hours costs next to nothing.
//! 2.57: a video that goes along with the song (`Background::follow`; `videofile.rs`) fills it
//! behind the shapes, and the blurred cover until its first picture is there.
//! 2.60: the remote of an add-on of another player (`addonremote.rs`) is drawn with them too.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, ColorImage, CornerRadius, Frame, Galley, Margin, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui};
use realhires::addonstage::{self as s, Align, Colour, Run, Shape, Stage, Wish};
use realhires::addonwindow;
use realhires::addons::{self as a, Want};
use realhires::json::Value;
use realhires::tr;

use crate::addonpanel::{control_ui, picker_ui, value_of, Bench, Picked, Picker};
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{cover, fmt_time, Player};
use crate::videofile::VideoFile;

/// The size a video behind the stage is read at, and on a stage wider than `LARGE_PX` pixels
/// (2.52).  A picture is read once, so it has more.
const BACK: (usize, usize) = (1280, 720);
const BACK_LARGE: (usize, usize) = (1920, 1080);
const BACK_STILL: (usize, usize) = (2560, 1440);
const LARGE_PX: f32 = 1400.0;
/// The size the blurred cover is made at.
const COVER_PX: usize = 96;
/// An add-on that has not answered for this long is asked again.
const PATIENCE: Duration = Duration::from_secs(2);
/// 2.47: a stage without a bar whose add-on has not answered for this long gets a Close button.
const SILENT: Duration = Duration::from_secs(5);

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
    /// 2.52: it was full screen before the stage opened, and stays so after it
    was_full: bool,
    /// 2.52: it came by itself, and any touch puts the player back (`addonidle.rs`)
    pub by_idle: bool,
    /// 2.52: what the last picture asked for was of (its size, the song and its state); another
    /// one is asked for at once, else after `Stage::every`
    of: (egui::Vec2, String, &'static str, bool),
    /// 2.52: the user did something in the picture: the next one is asked for at once
    soon: bool,
    backdrop: Option<Backdrop>,
    /// 2.57: the video behind it that goes along with the song
    pub film: Option<VideoFile>,
    /// what the controls keep between frames, and how wide each was drawn last
    bench: Bench,
    /// 2.46: the list of songs to choose from (its search is kept while the stage is open)
    picker: Picker,
    widths: Vec<f32>,
    /// answers whose controls are older than what the user just did
    stale: u8,
    /// (tests) the Close button
    pub close_rect: Option<Rect>,
    /// 2.47: when the add-on gave its last picture (or the stage opened)
    heard: Instant,
    /// 2.47: the songs a picture asked for
    finder: Picker,
    pub(crate) hands: Hands,
}

/// 2.47: what the user does with the buttons, sliders, fields and scrolling parts of a picture.
#[derive(Default)]
pub(crate) struct Hands {
    /// 2.56: the add-on whose picture it is, and which of its pictures ("": the stage)
    pub addon: String,
    pub salt: String,
    /// 2.60: the picture is of an add-on of another player, which has the covers too
    pub away: Option<crate::addonremote::Covers>,
    /// the slider the user moves or just moved, where to, and whether it is still held
    pub slider: Option<(String, f32, bool)>,
    /// what is typed in each field shown
    fields: HashMap<String, String>,
    /// how far each part shown was scrolled
    pub scroll: Vec<(String, f32)>,
    /// messages for the add-on
    pub told: Vec<Value>,
    /// (tests) where each was drawn last, by key
    pub rects: HashMap<String, Rect>,
    /// 2.56: the areas the pointer is over
    areas: HashMap<String, Pointer>,
}

/// 2.56: the pointer over an area, as the add-on was told of it last.
#[derive(Clone, Copy)]
struct Pointer {
    at: Pos2,
    down: bool,
    told: Instant,
}

/// 2.56: the add-on is told of the pointer's movements at most this often.
const MOVES: Duration = Duration::from_millis(30);

impl Hands {
    pub fn of(addon: &str) -> Hands {
        Hands { addon: addon.to_string(), ..Default::default() }
    }

    /// 2.56: before a page's pictures are drawn, and after.
    pub fn begin(&mut self) {
        self.rects.clear();
        self.scroll.clear();
    }

    /// (a field that is gone begins anew when it comes back)
    pub fn end(&mut self) {
        let rects = &self.rects;
        self.fields.retain(|k, _| rects.contains_key(k));
    }
}

/// What lies behind the stage, read or made in a thread.
struct Backdrop {
    source: Source,
    /// 2.52: a video read at `BACK_LARGE`
    large: bool,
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
    fn new(source: Source, large: bool, ctx: &egui::Context, texture: Option<TextureHandle>) -> Backdrop {
        let frames = Arc::new(Frames::default());
        let (f, from, ctx) = (frames.clone(), source.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("addon-stage-back".into()).spawn(move || {
            let shown = match &from {
                Source::File(path) => play_back(path, large, &f, &ctx),
                Source::Cover(song) => cover_back(song).map(|i| show(&f, &ctx, i)).is_some(),
            };
            if !shown {
                f.failed.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
        Backdrop { source, large, frames, texture }
    }
}

fn show(f: &Frames, ctx: &egui::Context, image: ColorImage) {
    *f.next.lock().unwrap() = Some(image);
    ctx.request_repaint();
}

/// Reads a picture, or a video over and over at its own speed and without its sound (false: it
/// gave no picture at all).
fn play_back(path: &str, large: bool, f: &Frames, ctx: &egui::Context) -> bool {
    let still = matches!(realhires::paths::extension(path).to_ascii_lowercase().trim_start_matches('.'), "jpg" | "jpeg" | "png" | "webp" | "bmp");
    let (w, h) = match (still, large) {
        (true, _) => BACK_STILL,
        (_, true) => BACK_LARGE,
        _ => BACK,
    };
    let fill = format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}");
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
        let mut bytes = vec![0u8; w * h * 4];
        while !f.stop.load(Ordering::Relaxed) && out.read_exact(&mut bytes).is_ok() {
            any = true;
            show(f, ctx, ColorImage::from_rgba_unmultiplied([w, h], &bytes));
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
            Some(Wish::Open) if !mine && self.addons.list.entry(addon).is_some_and(|e| self.addon_fits(&e.manifest)) => self.start_stage(addon, name, false),
            Some(Wish::Close) if mine => self.close_addon_stage(),
            Some(Wish::Show(stage)) if mine => {
                let st = self.addons.stage.as_mut().unwrap();
                let held = st.shown.as_ref().is_some_and(|s| s.hold);
                let mut stage = stage;
                // (a control being moved, or just moved, is newer than what the add-on knew)
                let moving = st.bench.changed.is_some() || self.ctx.input(|i| i.pointer.any_down());
                if st.stale == 0 && st.hands.slider.as_ref().is_some_and(|s| !s.2) {
                    st.hands.slider = None;
                }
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
                st.heard = Instant::now();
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

    /// 2.52: an add-on's answer now that nobody uses the player: its stage comes, unless
    /// somebody has touched the player since, or the music has stopped.
    pub(crate) fn idle_stage_says(&mut self, addon: &str, name: &str, answer: &Value) {
        let asked = self.addons.idle.told.as_deref() == Some(addon);
        if asked && s::wish(answer) == Some(Wish::Open) && self.addons.stage.is_none() && self.is_playing() {
            self.start_stage(addon, name, true);
        }
    }

    fn start_stage(&mut self, addon: &str, name: &str, by_idle: bool) {
        self.close_addon_stage(); // (another add-on's)
        // (the system's own full screen too, such as macOS's green button)
        let full = self.full_screen.is_some() || self.ctx.input(|i| i.viewport().fullscreen) == Some(true);
        self.addons.stage = Some(StageUi {
            addon: addon.to_string(),
            name: name.to_string(),
            shown: None,
            asked: None,
            ended: false,
            full,
            was_full: full,
            by_idle,
            of: Default::default(),
            soon: true,
            backdrop: None,
            film: None,
            bench: Bench::of(addon, "stage"),
            picker: Picker::default(),
            widths: vec![],
            stale: 0,
            close_rect: None,
            heard: Instant::now(),
            finder: Picker::default(),
            hands: Hands::of(addon),
        });
    }

    /// Open its screen in Settings → Add-ons, or its entry in the sidebar and on the Library
    /// page (2.46): no song has to play.
    pub fn open_addon_stage(&mut self, addon: &str) {
        if !self.stage_addons().iter().any(|a| a == addon) {
            return;
        }
        let name = self.addons.list.entry(addon).map(|e| e.manifest.name.clone()).unwrap_or_default();
        self.start_stage(addon, &name, false);
    }

    /// 2.46: the ids of the running add-ons with a screen of their own (on a phone: made for one).
    pub(crate) fn stage_addons(&self) -> Vec<String> {
        let runs = |id: &str| matches!(self.addons.list.status(id), a::Status::Running | a::Status::Starting);
        let opens = |m: &a::Manifest| m.stage && self.addon_fits(m) && runs(&m.id);
        self.addons.list.entries.iter().filter(|e| opens(&e.manifest)).map(|e| e.manifest.id.clone()).collect()
    }

    /// The user closed the stage: the add-on is told, and the next song follows again.
    pub fn close_addon_stage(&mut self) {
        let Some(st) = self.addons.stage.take() else { return };
        self.addons.list.send(&st.addon, &s::closed_json(), Want::Nothing);
        self.stage_video_over();
        if st.full && !st.was_full {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.addons.idle.window_moves();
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

    /// 2.47: an add-on's `seek`: the song goes on from second `position`.
    pub(crate) fn addon_seeks(&mut self, data: &Value) {
        let to = data.get("position").and_then(Value::as_f64).filter(|s| s.is_finite() && *s >= 0.0);
        if let Some(to) = to.filter(|_| self.now.as_ref().is_some_and(|n| n.active)) {
            self.engine.seek(to);
        }
    }

    /// 2.47: an add-on's `full_screen`, for its open stage.
    pub(crate) fn stage_full_screen(&mut self, addon: &str, data: &Value) {
        let on = data.get("on").and_then(Value::as_bool).unwrap_or(true);
        if let Some(st) = self.addons.stage.as_mut().filter(|s| s.addon == addon && s.full != on) {
            st.full = on;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
            self.addons.idle.window_moves();
        }
    }

    /// 2.47: the songs the last picture asked for, from the player's list.
    fn found(&self, st: &mut StageUi) -> Value {
        let Some(find) = st.shown.as_ref().and_then(|s| s.find.clone()) else { return Value::Null };
        if st.finder.query != find.query {
            st.finder.query = find.query.clone();
        }
        let songs = self.picker_songs(&mut st.finder);
        let list = songs.iter().skip(find.from).take(find.count).filter_map(|p| self.lib.track(p)).map(a::song_json).collect();
        s::found_json(&find, songs.len(), list)
    }

    /// The second of the song on the stage: the one heard, or its end once it was played.
    fn stage_second(&self, ended: bool) -> f64 {
        match &self.now {
            Some(n) if n.active => self.engine.position().unwrap_or(0.0),
            Some(n) if ended => self.lib.track(&n.path).map_or(0.0, |t| t.duration),
            _ => 0.0,
        }
    }

    /// Asks the add-on for the next picture, once it has given the last one and that one is no
    /// longer right (`Stage::every`, or something has changed).
    fn ask_for_picture(&mut self, st: &mut StageUi, size: egui::Vec2) {
        if st.asked.is_some_and(|t| t.elapsed() < PATIENCE) {
            return;
        }
        let path = self.now.as_ref().map(|n| n.path.clone());
        let active = self.now.as_ref().is_some_and(|n| n.active);
        st.ended &= !active;
        let state = match active {
            true if self.engine.is_paused() => "paused",
            true => "playing",
            false => "stopped",
        };
        let of = (size, path.clone().unwrap_or_default(), state, st.full);
        let every = st.shown.as_ref().map_or(0.0, |s| s.every);
        let untouched = self.addons.idle.touched.elapsed().as_secs_f64();
        if every > 0.0 && !st.soon && of == st.of && untouched > 0.1 && st.heard.elapsed().as_secs_f32() < every {
            return;
        }
        let duration = path.as_ref().and_then(|p| self.lib.track(p)).map_or(0.0, |t| t.duration);
        let moment = s::Moment {
            width: size.x,
            height: size.y,
            song: path.as_ref().map_or(Value::Null, |p| self.lib.track(p).map(a::song_json).unwrap_or_else(|| a::path_json(p))),
            state,
            position: self.stage_second(st.ended),
            duration,
            ended: st.ended,
            full_screen: st.full,
            scroll: st.hands.scroll.clone(),
            songs: self.found(st),
            by_idle: st.by_idle,
            untouched,
            in_front: self.ctx.input(|i| i.focused),
            video: self.stage_video_state(),
            video_file: path.as_ref().and_then(|p| self.video_file(p)),
        };
        if self.addons.list.send(&st.addon, &s::frame_json(&moment), Want::Everything) {
            st.asked = Some(Instant::now());
            (st.of, st.soon) = (of, false);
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
    p.phone.no_swipe.clear();
    // (none before the first picture says so: a stage that is the whole screen never shows one)
    if st.shown.as_ref().is_some_and(|s| !s.bare) {
        egui::Panel::bottom("player-addon-stage-bar")
            .resizable(false)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin { left: 14, right: 14, top: 8, bottom: 8 }))
            .show(ui, |ui| bar_ui(p, ui, pal, &mut st, &mut open));
    }
    egui::CentralPanel::default().frame(Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
        let r = ui.max_rect();
        p.ask_for_picture(&mut st, r.size());
        // Android 1.17: the picture's place leaves out the phone's status bar and its own buttons;
        // what lies behind it, and what the add-on draws beyond its edges, goes on under them
        let whole = to_the_edges(&ctx, r);
        let painter = crate::phone::painter_in(ui, whole);
        painter.rect_filled(whole, CornerRadius::ZERO, Color32::BLACK);
        backdrop(p, &painter, whole, &mut st);
        match st.shown.take() {
            Some(stage) => {
                let before = std::mem::take(&mut st.hands.scroll);
                st.hands.rects.clear();
                ui.set_clip_rect(whole);
                for shape in &stage.shapes {
                    place(p, ui, r.min, shape, &mut st.hands);
                }
                st.hands.end();
                if st.hands.scroll != before {
                    ctx.request_repaint();
                }
                st.shown = Some(stage);
            }
            None => {
                painter.text(r.center(), egui::Align2::CENTER_CENTER, &st.name, look::title(28.0), Color32::WHITE);
            }
        }
        for message in std::mem::take(&mut st.hands.told) {
            if message.get("key").and_then(Value::as_str) == Some("background") {
                st.bench.unreadable = None;
            }
            p.addons.list.send(&st.addon, &message, Want::Everything);
            st.stale = u8::from(st.asked.is_some());
            st.soon = true;
        }
        songs_ui(p, ui, pal, &mut st, r);
        let every = Duration::from_secs_f32(st.shown.as_ref().map_or(0.0, |s| s.every));
        if st.heard.elapsed() > SILENT + every && bare(&st) {
            let at = Rect::from_min_size(pos2(r.right() - 44.0, r.top() + 12.0), vec2(32.0, 32.0));
            ui.painter().rect_filled(at, CornerRadius::same(16), pal.sidebar);
            let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(at.shrink(2.0)));
            let close = icons::button(&mut corner, Icon::Close, 28.0, false, true, tr!("Close"));
            st.close_rect = Some(close.rect);
            open &= !close.clicked();
        }
    });
    let esc = p.confirm.is_none() && !p.page_search.popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    open &= !(p.addons.phone && went_back(p, &ctx, &mut st));
    // (a new picture whenever the last one was drawn: the add-on follows the voice)
    let soon = if p.is_playing() { Duration::from_millis(8) } else { Duration::from_millis(60) };
    let every = Duration::from_secs_f32(st.shown.as_ref().map_or(0.0, |s| s.every));
    ctx.request_repaint_after(if st.soon { soon } else { every.saturating_sub(st.heard.elapsed()).max(soon) });
    if st.shown.as_ref().is_some_and(|s| s.no_pointer) {
        ctx.set_cursor_icon(egui::CursorIcon::None);
    }
    p.addons.stage = Some(st);
    if esc || !open {
        p.close_addon_stage();
    }
}

/// `r`, which leaves out what the phone keeps for itself (its status bar, its own buttons), taken
/// on to the window's edges where it reaches theirs; on a desktop the two are the same.
fn to_the_edges(ctx: &egui::Context, r: Rect) -> Rect {
    let (free, all) = (ctx.content_rect(), ctx.viewport_rect());
    let edge = |at: f32, free: f32, all: f32| if (at - free).abs() < 1.0 { all } else { at };
    Rect::from_min_max(
        pos2(edge(r.left(), free.left(), all.left()), edge(r.top(), free.top(), all.top())),
        pos2(edge(r.right(), free.right(), all.right()), edge(r.bottom(), free.bottom(), all.bottom())),
    )
}

/// Whether the stage is the whole screen, without the player's bar.
fn bare(st: &StageUi) -> bool {
    st.shown.as_ref().is_none_or(|s| s.bare)
}

/// Android 1.17: the back gesture, which the add-on is told of while its picture says so
/// (`Stage::back`: something of its own is open) and which else leaves the stage (true).
fn went_back(p: &mut Player, ctx: &egui::Context, st: &mut StageUi) -> bool {
    let others = p.confirm.is_some() || p.folder_browser.is_some() || crate::phone::full_page_on_top(ctx);
    if others || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack)) {
        return false;
    }
    let every = Duration::from_secs_f32(st.shown.as_ref().map_or(0.0, |s| s.every));
    // (an add-on that answers no more keeps nobody on its stage)
    match st.shown.as_ref().map(|s| s.back.clone()).filter(|key| !key.is_empty() && st.heard.elapsed() < SILENT + every) {
        Some(key) => {
            p.addons.list.send(&st.addon, &addonwindow::input_json(&key, true.into()), Want::Everything);
            st.soon = true;
            false
        }
        None => true,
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
        st.soon = true;
        // (gone at once: the add-on's next picture says what comes)
        if let Some(stage) = &mut st.shown {
            stage.songs = None;
        }
    }
}

/// What lies behind the shapes, darker as the add-on asks for: the video that goes along with the
/// song, once its first picture is there, else `still_back()`.
fn backdrop(p: &Player, painter: &Painter, r: Rect, st: &mut StageUi) {
    let (file, follow, dim) = st.shown.as_ref().map_or((None, false, 0.3), |s| (s.background.file.clone(), s.background.follow, s.background.dim));
    match file.as_ref().filter(|_| follow).and_then(|f| film(p, painter, r, st, f)) {
        Some((picture, size)) => fill(painter, r, picture, size.x / size.y),
        None => still_back(p, painter, r, st, file.filter(|_| !follow)),
    }
    if !follow {
        st.film = None;
    }
    painter.rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((dim * 255.0) as u8));
}

/// 2.57: the picture of the video `file` for the second of the song that is heard, and its shape.
fn film(p: &Player, painter: &Painter, r: Rect, st: &mut StageUi, file: &str) -> Option<(TextureId, egui::Vec2)> {
    if st.bench.unreadable.as_deref() == Some(file) {
        return None;
    }
    if st.film.as_ref().is_none_or(|f| f.path() != file) {
        st.film = Some(VideoFile::open(painter.ctx(), file));
    }
    let film = st.film.as_mut()?;
    if let Some(why) = film.failed() {
        realhires::applog::warning("addon", &format!("{} shows the cover instead of the video {file}: {why}", st.name));
        (st.film, st.bench.unreadable) = (None, Some(file.to_string()));
        return None;
    }
    let room = r.size() * painter.ctx().pixels_per_point();
    film.show(p.stage_second(st.ended), p.is_playing(), [room.x.min(BACK_STILL.0 as f32) as u32, room.y.min(BACK_STILL.1 as f32) as u32])
}

/// The middle of a picture fills the stage (`have`: how much wider than high it is).
fn fill(painter: &Painter, r: Rect, picture: TextureId, have: f32) {
    let need = r.width() / r.height().max(1.0);
    let part = if have > need { vec2(need / have, 1.0) } else { vec2(1.0, have / need) };
    painter.image(picture, r, Rect::from_center_size(pos2(0.5, 0.5), part), Color32::WHITE);
}

/// The picture or video the add-on names, else the song's cover out of focus.
fn still_back(p: &Player, painter: &Painter, r: Rect, st: &mut StageUi, file: Option<String>) {
    let song = p.now.as_ref().map(|n| Source::Cover(n.path.clone()));
    let file = file.map(Source::File);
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
    // (2.52: once large it stays so, since a video begins anew when it is read at another size)
    let wide = r.width() * painter.ctx().pixels_per_point() > LARGE_PX;
    let small = matches!(want, Some(Source::File(_))) && wide && st.backdrop.as_ref().is_some_and(|b| !b.large);
    if st.backdrop.as_ref().map(|b| &b.source) != want.as_ref() || small {
        // (the last picture stays until the new one is there)
        let large = wide || st.backdrop.as_ref().is_some_and(|b| b.large);
        let last = st.backdrop.take().and_then(|b| b.texture.clone());
        st.backdrop = want.map(|w| Backdrop::new(w, large, painter.ctx(), last));
    }
    let Some(b) = &mut st.backdrop else { return };
    if let Some(image) = b.frames.next.lock().unwrap().take() {
        match &mut b.texture {
            Some(t) if t.size() == image.size => t.set(image, TextureOptions::LINEAR),
            t => *t = Some(painter.ctx().load_texture("addon-stage-back", image, TextureOptions::LINEAR)),
        }
    }
    if let Some(t) = &b.texture {
        fill(painter, r, t.id(), t.aspect_ratio());
    }
}

pub(crate) fn colour(c: &Colour) -> Color32 {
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
        Shape::Path { points, fill, line, thick } => {
            let points: Vec<Pos2> = points.iter().map(|(x, y)| o + vec2(*x, *y)).collect();
            p.add(match fill {
                Some(fill) => egui::Shape::convex_polygon(points, colour(fill), stroke(line, *thick)),
                None => egui::Shape::line(points, stroke(line, *thick)),
            });
        }
        Shape::Text { x, y, w, size, align, fill, cut, text } => {
            let lay = |size: f32| p.layout_no_wrap(text.clone(), look::title(size), Color32::PLACEHOLDER);
            let mut g = lay(*size);
            if *w > 0.0 && g.size().x > *w {
                g = if *cut {
                    let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), look::title(*size), Color32::PLACEHOLDER);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(*w);
                    p.layout_job(job)
                } else {
                    lay(size * w / g.size().x)
                };
            }
            let left = start(*x, g.size().x, *align);
            p.galley_with_override_text_color(o + vec2(left, y - g.size().y / 2.0), g, colour(fill));
        }
        Shape::Lyric { x, y, w, size, align, from, to, edge, runs } => lyric(p, o + vec2(*x, *y), *w, *size, *align, [from, to, edge], runs),
        // 2.56
        Shape::Words { x, y, w, size, align, fill, bold, lines, turn, text } => {
            let font = if *bold { look::title(*size) } else { look::text(*size) };
            let mut job = egui::text::LayoutJob::simple(text.clone(), font, colour(fill), if *w > 0.0 { *w } else { f32::INFINITY });
            job.wrap.max_rows = *lines;
            job.halign = match align {
                Align::Left => egui::Align::LEFT,
                Align::Centre => egui::Align::Center,
                Align::Right => egui::Align::RIGHT,
            };
            // (egui lays the lines out around the place given, or up to it, as `align` says)
            let text = egui::epaint::TextShape::new(o + vec2(*x, *y), p.layout_job(job), colour(fill));
            p.add(text.with_angle_and_anchor(turn.to_radians(), egui::Align2::CENTER_CENTER));
        }
        Shape::Icon { x, y, size, fill, name } => {
            if let Some(icon) = icons::named(name) {
                icons::paint(p, Rect::from_center_size(o + vec2(*x, *y), egui::Vec2::splat(*size)), icon, colour(fill));
            }
        }
        // (`place()` draws these)
        Shape::Cover { .. } | Shape::Button { .. } | Shape::Slider { .. } | Shape::Field { .. } | Shape::Scroll { .. } => {}
        Shape::Fade { .. } | Shape::Image { .. } | Shape::Area { .. } | Shape::Video { .. } => {}
    }
}

/// 2.47: draws a shape, and lets the user work with those that are made for it.
pub(crate) fn place(player: &mut Player, ui: &mut Ui, o: Pos2, shape: &Shape, hands: &mut Hands) {
    let area = |x: &f32, y: &f32, w: &f32, h: &f32| Rect::from_min_size(o + vec2(*x, *y), vec2(*w, *h));
    let salt = hands.salt.clone();
    let id = |key: &str| egui::Id::unique(("addon-stage", &salt, key));
    let named = |r: &egui::Response, kind: egui::Role, tip: &str| r.widget_info(|| egui::WidgetInfo::labeled(kind, true, tip));
    match shape {
        // (2.57: on a stage only, `salt`)
        Shape::Video { x, y, w, h } if salt.is_empty() => player.stage_video(ui, area(x, y, w, h)),
        Shape::Cover { x, y, w, h, round, song } => {
            let r = area(x, y, w, h);
            if ui.clip_rect().intersects(r) {
                let tex = match &mut hands.away {
                    Some(covers) => covers.of(song, r.size().max_elem() * ui.ctx().pixels_per_point()),
                    None => player.song_cover(song),
                };
                cover(ui.painter(), r, tex.as_ref(), "", round.min(255.0) as u8);
            }
        }
        Shape::Button { x, y, w, h, round, fill, over, key, tip, files } => {
            let r = area(x, y, w, h);
            let mut resp = ui.interact(r, id(key), Sense::click());
            named(&resp, egui::Role::Button, tip);
            hands.rects.insert(key.clone(), r);
            let round = CornerRadius::same(round.min(255.0) as u8);
            if let Some(fill) = fill {
                ui.painter().rect_filled(r, round, colour(fill));
            }
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(r, round, colour(over));
            }
            if !tip.is_empty() {
                resp = resp.on_hover_text(tip.as_str());
            }
            if resp.clicked() {
                // (Space plays and pauses again, not this button)
                resp.surrender_focus();
                let value = match files {
                    None => Some(Value::Bool(true)),
                    Some(types) => {
                        let types: Vec<&str> = types.iter().map(String::as_str).collect();
                        let mut dialog = crate::filepick::FileDialog::new().set_title(tip.as_str());
                        if !types.is_empty() {
                            dialog = dialog.add_filter(tip.as_str(), &types);
                        }
                        dialog.pick_file().map(|f| Value::Str(f.to_string_lossy().into_owned()))
                    }
                };
                hands.told.extend(value.map(|v| addonwindow::input_json(key, v)));
            }
        }
        Shape::Slider { x, y, w, h, fill, back, key, tip, value } => {
            let r = area(x, y, w, h);
            // (easier to hit than the line is thick)
            let resp = ui.interact(r.expand2(vec2(6.0, ((26.0 - h) / 2.0).max(0.0))), id(key), Sense::click_and_drag());
            hands.rects.insert(key.clone(), r);
            if crate::phone::is_phone(ui.ctx()) {
                player.phone.no_swipe.push(r.expand2(vec2(12.0, 16.0))); // (a finger on it moves it, not the page)
            }
            named(&resp, egui::Role::Slider, tip);
            let mine = hands.slider.as_ref().filter(|s| s.0 == *key).cloned();
            let mut at = mine.as_ref().map_or(*value, |s| s.1);
            if resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() {
                if let Some(to) = resp.interact_pointer_pos() {
                    let to = ((to.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0);
                    if mine.as_ref().is_none_or(|s| s.1 != to || !s.2) {
                        hands.told.push(s::moved_json(key, to as f64, true));
                    }
                    at = to;
                    hands.slider = Some((key.clone(), to, true));
                }
            }
            if mine.is_some_and(|s| s.2) && !resp.is_pointer_button_down_on() {
                hands.told.push(s::moved_json(key, at as f64, false));
                hands.slider = Some((key.clone(), at, false));
            }
            let round = CornerRadius::same((h / 2.0).min(255.0) as u8);
            let p = ui.painter();
            p.rect_filled(r, round, colour(back));
            let knob = pos2(r.left() + r.width() * at, r.center().y);
            p.rect_filled(r.with_max_x(knob.x), round, colour(fill));
            let big = if resp.hovered() || resp.dragged() { 1.6 } else { 1.25 };
            p.circle_filled(knob, (h * big).clamp(5.0, 12.0), colour(fill));
            if !tip.is_empty() {
                resp.on_hover_text(tip.as_str());
            }
        }
        Shape::Field { x, y, w, h, size, fill, key, value, hint, focus } => {
            let r = area(x, y, w, h);
            hands.rects.insert(key.clone(), r);
            let new = !hands.fields.contains_key(key);
            let text = hands.fields.entry(key.clone()).or_insert_with(|| value.clone());
            let font = look::title(*size);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            // (a field takes its hint's colour from the theme, and that is dark in a light window)
            inner.visuals_mut().weak_text_color = Some(colour(fill).gamma_multiply(0.55));
            let weak = RichText::new(hint.as_str()).font(font.clone());
            let edit = egui::TextEdit::singleline(text).id(id(key)).frame(Frame::NONE).font(font).text_color(colour(fill)).hint_text(weak).desired_width(*w);
            let resp = inner.add(edit);
            crate::phone::keep_in_view(&resp);
            if new && *focus {
                resp.request_focus();
            }
            if resp.changed() {
                hands.told.push(addonwindow::input_json(key, Value::Str(text.clone())));
            }
        }
        Shape::Scroll { x, y, w, h, key, long, shapes } => {
            let r = area(x, y, w, h);
            hands.rects.insert(key.clone(), r);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
            inner.set_clip_rect(r.intersect(ui.clip_rect()));
            let out = egui::ScrollArea::vertical().id_salt(id(key)).auto_shrink([false, false]).max_height(*h).show(&mut inner, |ui| {
                let top = ui.max_rect().min;
                ui.allocate_space(vec2(1.0, *long));
                for shape in shapes {
                    place(player, ui, top, shape, hands);
                }
            });
            hands.scroll.push((key.clone(), out.state.clamped_offset().y));
        }
        // 2.56
        Shape::Fade { x, y, w, h, round, from, to, across } => {
            let r = area(x, y, w, h);
            if ui.clip_rect().intersects(r) {
                let texture = player.addons.pictures.fade(ui.ctx(), *from, *to, *across);
                // (from the middle of the first of its two pixels to the middle of the second)
                let uv = Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75));
                let shape = egui::epaint::RectShape::filled(r, CornerRadius::same(round.min(255.0) as u8), Color32::WHITE);
                ui.painter().add(shape.with_texture(texture.id(), uv));
            }
        }
        Shape::Image { x, y, w, h, round, fit, alpha, turn, file, pixels } => {
            let r = area(x, y, w, h);
            // (a turned one reaches further than its rectangle)
            if !ui.clip_rect().intersects(Rect::from_center_size(r.center(), egui::Vec2::splat(r.size().length()))) {
                return;
            }
            let pictures = &mut player.addons.pictures;
            let texture = match file.is_empty() {
                true => pictures.pixels(ui.ctx(), &player.addons.list.bridge.pictures, &hands.addon, pixels),
                false => pictures.file(ui.ctx(), file, r.size().max_elem() * ui.ctx().pixels_per_point() > 360.0),
            };
            let Some(texture) = texture else { return };
            let (have, need) = (texture.aspect_ratio(), r.width() / r.height().max(1.0));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let (r, uv) = match fit {
                s::Fit::Stretch => (r, whole),
                s::Fit::Contain if have > need => (Rect::from_center_size(r.center(), vec2(r.width(), r.width() / have)), whole),
                s::Fit::Contain => (Rect::from_center_size(r.center(), vec2(r.height() * have, r.height())), whole),
                s::Fit::Cover => {
                    let part = if have > need { vec2(need / have, 1.0) } else { vec2(1.0, have / need) };
                    (r, Rect::from_center_size(pos2(0.5, 0.5), part))
                }
            };
            let tint = Color32::from_white_alpha((alpha * 255.0) as u8);
            let shape = egui::epaint::RectShape::filled(r, CornerRadius::same(round.min(255.0) as u8), tint);
            ui.painter().add(shape.with_texture(texture.id(), uv).with_angle(turn.to_radians()));
        }
        Shape::Area { x, y, w, h, key, hand, wheel } => {
            let r = area(x, y, w, h);
            let resp = ui.interact(r, id(key), Sense::click_and_drag());
            hands.rects.insert(key.clone(), r);
            named(&resp, egui::Role::Button, key);
            follow_pointer(ui, r, &resp, key, *wheel, hands);
            if resp.clicked() {
                resp.surrender_focus(); // (Space plays and pauses again)
            }
            if *hand && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        _ => paint(ui.painter(), o, shape),
    }
}

/// 2.56: tells the add-on what the pointer does in the area `r`.
fn follow_pointer(ui: &Ui, r: Rect, resp: &egui::Response, key: &str, wheel: bool, hands: &mut Hands) {
    let was = hands.areas.get(key).copied();
    let held = resp.is_pointer_button_down_on();
    let at = resp.interact_pointer_pos().or(resp.hover_pos()).or(was.map(|w| w.at));
    let Some(at) = at else { return };
    let mut tell = |what: &str, by: f32| hands.told.push(s::pointer_json(key, what, at.x - r.left(), at.y - r.top(), by));
    let down = was.is_some_and(|w| w.down);
    if (held || resp.clicked()) && !down {
        tell("down", 0.0);
    }
    if !held && (down || resp.clicked()) {
        tell("up", 0.0);
    }
    let mut now = Pointer { at, down: held, told: Instant::now() };
    if let Some(was) = was.filter(|w| w.down == held) {
        if was.at != at && was.told.elapsed() >= MOVES {
            tell("move", 0.0);
        } else {
            // (what was not told yet is told a moment later)
            if was.at != at {
                ui.ctx().request_repaint_after(MOVES);
            }
            now = was;
        }
    } else if was.is_none() && !held {
        tell("move", 0.0);
    }
    if !held && !resp.contains_pointer() {
        if was.is_some() || resp.clicked() {
            tell("leave", 0.0);
        }
        hands.areas.remove(key);
        return;
    }
    if wheel && resp.contains_pointer() {
        let by = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta)).y;
        if by != 0.0 {
            tell("wheel", by);
        }
    }
    hands.areas.insert(key.to_string(), now);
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
                p.addons.idle.window_moves();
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
    let mut told: Vec<Value> = vec![];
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
    if told.is_empty() && !ui.ctx().input(|i| i.pointer.any_down()) {
        if let Some(key) = st.bench.changed.take() {
            told.extend(value_of(&stage.controls, &key).map(|v| addonwindow::input_json(&key, v)));
        }
    }
    told.append(&mut st.bench.hands.told);
    for message in told {
        if message.get("key").and_then(Value::as_str) == Some("background") {
            st.bench.unreadable = None;
        }
        p.addons.list.send(&st.addon, &message, Want::Everything);
        // the picture asked for before this knows nothing of it
        st.stale = u8::from(st.asked.is_some());
        st.soon = true;
    }
}

#[cfg(test)]
impl StageUi {
    /// 2.47: where the add-on's own buttons, sliders and the like were drawn last, by key.
    pub fn placed(&self) -> &HashMap<String, Rect> {
        &self.hands.rects
    }

    /// Where the controls were drawn last, by key.
    pub fn rects(&self) -> &HashMap<String, Rect> {
        &self.bench.rects
    }
}
