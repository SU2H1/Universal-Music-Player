//! A video file that goes along with a song (2.57, the user's ask of 2026-12-26: a song's music video
//! may be a file of one's own, which Karaoke shows behind the notes and the lyrics):
//! `VideoFile::show()` gives the picture that belongs to a second of the song, as a texture to draw
//! wherever it is wanted (behind a stage, `addonstage.rs`; in place of the cover, `videowin.rs`).
//!
//! FFmpeg reads the pictures in a thread (`Reader`), without the sound, no larger than they are shown
//! and with the graphics card's help where the computer has it. A few of them wait in `Ahead`; while
//! these are enough the thread waits, and FFmpeg with it, so a song that is paused costs nothing.
//! `Film` says which of them is due: it follows the song's own clock, and when the song jumps, or
//! the video is shown much larger, another reader begins there and takes over with its first
//! picture. A video shorter than the song goes on from its beginning without a gap (FFmpeg's
//! `-stream_loop`).

use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, TextureHandle, TextureId, TextureOptions, Vec2};
use realhires::json::{self, Value};
use realhires::probe::{command, tool};
use realhires::tr;

/// The pictures that wait take no more memory than this, but there are at least `FEW` of them.
const AHEAD_BYTES: usize = 64 << 20;
const FEW: usize = 3;
const MANY: usize = 12;
/// The song's second and the clock kept here differ by more: the song has jumped.
const JUMP_S: f64 = 0.25;
/// A jump forward by less than this is read through (a new reader would take longer).
const NEAR_S: f64 = 0.8;
/// The pictures are this far behind although the reader never waits: they are too much for it.
const LATE_S: f64 = 1.0;
/// Another size is read once it has been wanted for this long (a window is being resized).
const SETTLED: Duration = Duration::from_millis(400);
/// Up to this many points a second the colours are worked out finely (about 1920 x 1080 at 30).
const FINE: f64 = 65e6;
/// More pictures a second than this are not shown.
const MOST_EACH_S: f64 = 60.0;

/// What ffprobe says about a file.
#[derive(Clone, Debug, PartialEq)]
struct About {
    /// the picture as it is shown: turned and stretched as the file says
    size: [f64; 2],
    /// the pictures in a second, as FFmpeg takes it and as a number
    rate: String,
    each_s: f64,
    /// the video's seconds (None: the file does not say)
    length: Option<f64>,
    /// its lines come in two halves, as television's do
    halves: bool,
    /// a large video that does not say how its colours are written has them as large ones do
    large_colours: bool,
    /// it may be see-through in places, as a GIF
    clear: bool,
}

fn about(path: &str) -> Result<About, String> {
    let shown = "stream=width,height,sample_aspect_ratio,avg_frame_rate,r_frame_rate,duration,field_order,color_space,pix_fmt:stream_side_data=rotation:format=duration";
    let mut cmd = command(tool("ffprobe"));
    cmd.args(["-v", "error", "-select_streams", "V:0", "-show_entries", shown, "-of", "json", path]);
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| tr!("The video file could not be read: {why}", why = e.to_string()))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.trim().lines().last().unwrap_or("").trim_start_matches(path).trim_start_matches([':', ' ']).to_string();
        return Err(tr!("The video file could not be read: {why}", why = why));
    }
    let told = json::parse(&String::from_utf8_lossy(&out.stdout)).map_err(|e| tr!("The video file could not be read: {why}", why = e.to_string()))?;
    read_about(&told).ok_or_else(|| tr!("There is no video in this file.").to_string())
}

/// `a/b` or `a:b` as a number (None: nothing usable).
fn ratio(text: &str) -> Option<f64> {
    let (a, b) = text.split_once(['/', ':'])?;
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    Some(a / b).filter(|r| r.is_finite() && *r > 0.0)
}

fn read_about(told: &Value) -> Option<About> {
    let stream = told.get("streams").and_then(Value::as_array)?.first()?;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let number = |key: &str| stream.get(key).and_then(Value::as_f64).filter(|n| *n >= 1.0);
    let (w, h) = (number("width")?, number("height")?);
    let mut size = [w * ratio(&text(stream, "sample_aspect_ratio")).unwrap_or(1.0), h];
    let turned = stream.get("side_data_list").and_then(Value::as_array).into_iter().flatten().filter_map(|d| d.get("rotation").and_then(Value::as_f64)).next();
    if turned.is_some_and(|r| (r.abs() / 90.0).round() as i64 % 2 == 1) {
        size.swap(0, 1);
    }
    let rates = [text(stream, "avg_frame_rate"), text(stream, "r_frame_rate")];
    let known = rates.into_iter().find_map(|r| ratio(&r).filter(|n| *n >= 1.0).map(|n| (r, n)));
    let (rate, each_s) = match known {
        Some((rate, n)) if n <= MOST_EACH_S => (rate, n),
        Some(_) => (format!("{MOST_EACH_S}"), MOST_EACH_S),
        None => ("30".to_string(), 30.0),
    };
    let seconds = |v: Option<&Value>| v.and_then(|v| text(v, "duration").parse::<f64>().ok()).filter(|s| s.is_finite() && *s > 0.0);
    Some(About {
        size,
        rate,
        each_s,
        length: seconds(Some(stream)).or_else(|| seconds(told.get("format"))),
        halves: matches!(text(stream, "field_order").as_str(), "tt" | "bb" | "tb" | "bt"),
        large_colours: h >= 700.0 && matches!(text(stream, "color_space").as_str(), "" | "unknown"),
        clear: ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya", "pal8"].iter().any(|f| text(stream, "pix_fmt").starts_with(f)),
    })
}

/// The points to read a video of `own` points at when it is shown in `room`: enough to fill it, never
/// more than there are, and at most `most` in all.
fn fitting(own: [f64; 2], room: [u32; 2], most: f64) -> [usize; 2] {
    let fill = (room[0] as f64 / own[0]).max(room[1] as f64 / own[1]).min(1.0);
    let all = own[0] * own[1] * fill * fill;
    let by = fill * if all > most { (most / all).sqrt() } else { 1.0 };
    own.map(|n| ((n * by / 2.0).round() as usize * 2).max(2))
}

/// The pictures a reader has ready, and what it is told.
#[derive(Default)]
struct Ahead {
    now: Mutex<Waiting>,
    /// there is room again, or the reader is no longer needed
    room: Condvar,
}

#[derive(Default)]
struct Waiting {
    /// each with its second (of the song, going on after the video's end)
    pictures: VecDeque<(f64, ColorImage)>,
    child: Option<Child>,
    /// nobody wants more
    stop: bool,
    /// how long the first one took
    took: Option<f64>,
    /// it had to wait since the last look: it is fast enough
    waited: bool,
    /// no more come, and why
    over: Option<String>,
}

impl Ahead {
    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A thread with FFmpeg that reads the file from a second on.
struct Reader {
    ahead: Arc<Ahead>,
    from: f64,
    size: [usize; 2],
    begun: Instant,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut w = self.ahead.lock();
        w.stop = true;
        w.pictures.clear();
        if let Some(c) = w.child.as_mut() {
            let _ = c.kill();
        }
        self.ahead.room.notify_all();
    }
}

impl Reader {
    /// `ready` is called when a picture is there after none was, and when no more come.
    fn new(path: &str, about: &About, from: f64, size: [usize; 2], ready: impl Fn() + Send + 'static) -> Reader {
        let ahead = Arc::new(Ahead::default());
        let (a, path, about) = (ahead.clone(), path.to_string(), about.clone());
        let begun = Instant::now();
        let started = std::thread::Builder::new().name("video-file".into()).spawn(move || {
            // (a graphics card that cannot read it, or loses it, leaves it to the processor)
            let mut second = from;
            let mut why = "FFmpeg has stopped.".to_string();
            for help in [true, false] {
                match read(&path, &about, second, size, help, &a, begun, &ready) {
                    Ok(next) => second = next,
                    Err(e) => why = e,
                }
                if a.lock().stop {
                    return;
                }
            }
            a.lock().over = Some(why);
            ready();
        });
        if let Err(e) = started {
            ahead.lock().over = Some(e.to_string());
        }
        Reader { ahead, from, size, begun }
    }

    /// The newest picture that is due at `second` (the ones before it are let go).
    fn take(&self, second: f64) -> Option<(f64, ColorImage)> {
        let mut w = self.ahead.lock();
        let due = w.pictures.iter().take_while(|p| p.0 <= second + 0.002).count();
        let last = w.pictures.drain(..due).last();
        if last.is_some() {
            self.ahead.room.notify_all();
        }
        last
    }

    /// The first and the last second that is there.
    fn there(&self) -> Option<(f64, f64)> {
        let w = self.ahead.lock();
        Some((w.pictures.front()?.0, w.pictures.back()?.0))
    }
}

/// FFmpeg, from `second` of the song on: the pictures go to `ahead` until nobody wants them. The
/// second to go on from when FFmpeg ends by itself (its reader never does), or why it gave none.
#[allow(clippy::too_many_arguments)]
fn read(path: &str, about: &About, second: f64, size: [usize; 2], help: bool, ahead: &Ahead, begun: Instant, ready: &impl Fn()) -> Result<f64, String> {
    let mut child = ffmpeg(path, about, second, size, help).spawn().map_err(|e| e.to_string())?;
    let (out, errors) = (child.stdout.take(), child.stderr.take());
    {
        let mut w = ahead.lock();
        if w.stop {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(second);
        }
        w.child = Some(child);
    }
    // (read all the while, or FFmpeg would wait with a full pipe)
    let said = std::thread::spawn(move || {
        let (mut said, mut bytes) = (String::new(), [0u8; 1024]);
        let mut errors = errors;
        while let Some(n) = errors.as_mut().and_then(|e| e.read(&mut bytes).ok()).filter(|n| *n > 0) {
            if said.len() < 4096 {
                said.push_str(&String::from_utf8_lossy(&bytes[..n]));
            }
        }
        said
    });
    let most = (AHEAD_BYTES / (size[0] * size[1] * 4)).clamp(FEW, MANY);
    let mut n = 0u64;
    if let Some(mut out) = out {
        loop {
            let mut image = ColorImage::filled(size, Color32::BLACK);
            if out.read_exact(image.as_raw_mut()).is_err() {
                break;
            }
            let mut w = ahead.lock();
            while w.pictures.len() >= most && !w.stop {
                w.waited = true;
                w = ahead.room.wait(w).unwrap_or_else(|e| e.into_inner());
            }
            if w.stop {
                break;
            }
            let awaited = w.pictures.is_empty();
            w.pictures.push_back((second + n as f64 / about.each_s, image));
            if n == 0 {
                w.took = Some(begun.elapsed().as_secs_f64());
            }
            drop(w);
            n += 1;
            if awaited {
                ready();
            }
        }
    }
    let child = ahead.lock().child.take();
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    let said = said.join().unwrap_or_default();
    if n == 0 {
        let line = said.trim().lines().last().unwrap_or("").to_string();
        return Err(if line.is_empty() { "FFmpeg gave no picture.".to_string() } else { line });
    }
    Ok(second + n as f64 / about.each_s)
}

/// `help`: the graphics card decodes, where it can.
fn ffmpeg(path: &str, about: &About, second: f64, [w, h]: [usize; 2], help: bool) -> Command {
    let mut cmd = command(tool("ffmpeg"));
    cmd.args(["-v", "error", "-nostdin"]);
    if help {
        cmd.args(["-hwaccel", "auto"]);
    }
    let within = about.length.map_or(second, |l| second.rem_euclid(l));
    if within > 0.0 {
        cmd.args(["-ss", &format!("{within:.3}")]);
    }
    cmd.args(["-stream_loop", "-1", "-i", path, "-map", "0:V:0", "-an", "-sn", "-dn"]);
    let mut filters = vec![];
    if about.halves {
        filters.push("yadif=deint=interlaced".to_string());
    }
    // (the first picture stands from the beginning on, also where the video begins after the sound)
    filters.push(format!("fps={}:start_time=0", about.rate));
    let mut scale = format!("scale={w}:{h}");
    if (w * h) as f64 * about.each_s <= FINE {
        scale.push_str(":flags=bicubic+accurate_rnd+full_chroma_int");
    }
    if about.large_colours {
        scale.push_str(":in_color_matrix=bt709");
    }
    filters.push(scale);
    if about.clear {
        // (egui's colours are already multiplied by how much is seen of them)
        filters.push("format=gbrap,premultiply=inplace=1".to_string());
    }
    cmd.args(["-vf", &filters.join(","), "-pix_fmt", "rgba", "-f", "rawvideo", "-"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

/// The song's second between two looks at it, which come in steps as the sound card asks for more:
/// the pictures go on evenly.
struct Clock {
    second: f64,
    told: Instant,
    playing: bool,
}

impl Clock {
    /// The second now, and whether the song has jumped there.
    fn go(&mut self, at: f64, playing: bool) -> (f64, bool) {
        let passed = self.told.elapsed().as_secs_f64();
        let here = self.second + if self.playing { passed } else { 0.0 };
        let off = at - here;
        let jumped = off.abs() > JUMP_S;
        self.second = if jumped || !playing || !self.playing { at } else { here + off * (passed * 2.0).min(1.0) };
        (self.told, self.playing) = (Instant::now(), playing);
        (self.second, jumped)
    }
}

/// The video without a screen: which of its pictures is due.
struct Film {
    path: String,
    about: About,
    clock: Clock,
    /// what is shown, and what takes over once its first picture is due
    now: Option<Reader>,
    next: Option<Reader>,
    /// how long a reader takes to its first picture
    lead: f64,
    /// the most points a picture may have (less on a computer that is too slow)
    most: f64,
    /// since when the pictures are late, or another size is wanted
    late: Option<Instant>,
    resized: Option<Instant>,
    ready: Arc<dyn Fn() + Send + Sync>,
}

impl Film {
    fn new(path: &str, about: About, ready: Arc<dyn Fn() + Send + Sync>) -> Film {
        let clock = Clock { second: f64::NEG_INFINITY, told: Instant::now(), playing: false };
        Film { path: path.to_string(), about, clock, now: None, next: None, lead: 0.3, most: f64::MAX, late: None, resized: None, ready }
    }

    /// The picture that becomes due with this look, if there is one, with its second, and the
    /// seconds until the next.
    fn picture(&mut self, at: f64, playing: bool, room: [u32; 2]) -> (Option<(f64, ColorImage)>, Option<f64>) {
        // (longer than that without a look: it was out of sight, and its pictures are old)
        let away = self.clock.told.elapsed().as_secs_f64() > JUMP_S;
        let (second, jumped) = self.clock.go(at.max(0.0), playing);
        self.steer(second, playing, jumped, away, room);
        if self.next.as_ref().is_some_and(|n| n.there().is_some_and(|t| t.0 <= second + 0.002)) {
            self.now = self.next.take();
        }
        let Some(r) = &self.now else { return (None, None) };
        let due = r.take(second);
        if let Some(took) = r.ahead.lock().took.take() {
            self.lead = (self.lead * 0.5 + took * 0.5).clamp(0.05, 2.0);
        }
        let wait = r.there().map(|t| (t.0 - second).max(0.0)).filter(|_| playing);
        (due, wait)
    }

    /// Begins another reader where the one there is does not lead to `second`.
    fn steer(&mut self, second: f64, playing: bool, jumped: bool, away: bool, room: [u32; 2]) {
        let size = fitting(self.about.size, room, self.most);
        let Some(last) = self.next.as_ref().or(self.now.as_ref()) else {
            self.now = Some(self.reader(second, playing, size));
            return;
        };
        let there = last.there();
        if jumped || away {
            // (while the song plays it may reach the first of them a moment later: a reader begins
            // ahead of it)
            let early = if playing { self.lead + JUMP_S } else { 1.0 / self.about.each_s };
            let (first, end) = there.unwrap_or((last.from, last.from));
            if second < first - early || second > end + NEAR_S {
                self.next = None;
                self.now = Some(self.reader(second, playing, size));
                (self.late, self.resized) = (None, None);
            }
            return;
        }
        // too slow for the song: fewer points
        let waited = std::mem::take(&mut last.ahead.lock().waited);
        let behind = playing && !waited && last.begun.elapsed().as_secs_f64() > LATE_S && there.map_or(last.from, |t| t.1) < second - LATE_S;
        if !behind {
            self.late = None;
        } else if self.late.get_or_insert_with(Instant::now).elapsed().as_secs_f64() > LATE_S {
            self.late = None;
            let points = (last.size[0] * last.size[1]) as f64;
            if points > 100_000.0 {
                self.most = points / 2.0;
            }
            self.next = Some(self.reader(second, playing, fitting(self.about.size, room, self.most)));
            return;
        }
        // shown much larger than it is read, or a great deal smaller
        let (have, want) = ((last.size[0] * last.size[1]) as f64, (size[0] * size[1]) as f64);
        if have > want * 0.8 && have < want * 3.0 {
            self.resized = None;
        } else if self.resized.get_or_insert_with(Instant::now).elapsed() > SETTLED {
            self.resized = None;
            self.next = Some(self.reader(second, playing, size));
        } else {
            (self.ready)();
        }
    }

    /// (while the song plays, a reader begins where the song will be when it is ready)
    fn reader(&self, second: f64, playing: bool, size: [usize; 2]) -> Reader {
        let ready = self.ready.clone();
        Reader::new(&self.path, &self.about, second + if playing { self.lead } else { 0.0 }, size, move || ready())
    }

    /// Why there are no more pictures.
    fn over(&self) -> Option<String> {
        self.next.is_none().then_some(self.now.as_ref()?.ahead.lock().over.clone()).flatten()
    }
}

/// A video file on the screen.
pub struct VideoFile {
    ctx: egui::Context,
    path: String,
    about: Arc<OnceLock<Result<About, String>>>,
    film: Option<Film>,
    texture: Option<TextureHandle>,
    /// (tests) the song's second that the picture shown belongs to
    #[cfg(test)]
    pub second: Option<f64>,
}

impl VideoFile {
    /// The file is looked at in a thread; nothing is read before the first `show()`.
    pub fn open(ctx: &egui::Context, path: &str) -> VideoFile {
        let told: Arc<OnceLock<_>> = Arc::default();
        let (t, p, c) = (told.clone(), path.to_string(), ctx.clone());
        let started = std::thread::Builder::new().name("video-about".into()).spawn(move || {
            let _ = t.set(about(&p));
            c.request_repaint();
        });
        if let Err(e) = started {
            let _ = told.set(Err(tr!("The video file could not be read: {why}", why = e.to_string())));
        }
        VideoFile {
            ctx: ctx.clone(),
            path: path.to_string(),
            about: told,
            film: None,
            texture: None,
            #[cfg(test)]
            second: None,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    fn known(&self) -> Option<&About> {
        self.about.get()?.as_ref().ok()
    }

    /// The picture's own size, once the file was looked at (before the first picture is there).
    pub fn shape(&self) -> Option<Vec2> {
        self.known().map(|a| Vec2::new(a.size[0] as f32, a.size[1] as f32))
    }

    /// The video's seconds, where the file says them.
    pub fn length(&self) -> Option<f64> {
        self.known()?.length
    }

    /// Why nothing can be shown: a sentence for the user.
    pub fn failed(&self) -> Option<String> {
        if let Some(Err(why)) = self.about.get() {
            return Some(why.clone());
        }
        let why = self.film.as_ref()?.over()?;
        Some(tr!("The video file could not be read: {why}", why = why))
    }

    /// The picture for second `at` of the song (a video that is shorter goes on from its beginning), and
    /// its own size: None until the first one is there. `room`: the pixels of the place it is drawn in.
    /// Asks for another look when the next picture is due.
    pub fn show(&mut self, at: f64, playing: bool, room: [u32; 2]) -> Option<(TextureId, Vec2)> {
        let about = self.known()?.clone();
        let size = Vec2::new(about.size[0] as f32, about.size[1] as f32);
        let film = self.film.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            Film::new(&self.path, about, Arc::new(move || ctx.request_repaint()))
        });
        let (picture, wait) = film.picture(at, playing, room);
        if let Some((_second, image)) = picture {
            #[cfg(test)]
            {
                self.second = Some(_second);
            }
            match &mut self.texture {
                Some(t) if t.size() == image.size => t.set(image, TextureOptions::LINEAR),
                t => *t = Some(self.ctx.load_texture("video-file", image, TextureOptions::LINEAR)),
            }
        }
        if let Some(wait) = wait {
            self.ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
        self.texture.as_ref().map(|t| (t.id(), size))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A video of `seconds` at 25 pictures a second whose brightness is its picture's number, for
    /// five seconds at most (`-g`: a picture that stands alone only every two seconds).
    pub fn film(name: &str, seconds: f64, more: &[&str]) -> std::path::PathBuf {
        let file = std::env::temp_dir().join(format!("ump-videofile-{}-{name}", std::process::id()));
        let light = "color=c=black:s=64x36:r=25,format=yuv420p,geq=lum='16+mod(N,200)':cb=128:cr=128";
        let mut cmd = command(tool("ffmpeg"));
        cmd.args(["-v", "error", "-y", "-f", "lavfi", "-t", &seconds.to_string(), "-i", light, "-c:v", "mpeg4", "-qscale:v", "1", "-g", "50"]).args(more).arg(&file);
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        file
    }

    /// Removes a film once nothing reads it (Windows refuses a file that FFmpeg, just ended, still has).
    pub fn remove(film: &std::path::Path) {
        realhires::embed::retrying(&[film.to_str().unwrap()], None, || std::fs::remove_file(film)).unwrap();
    }

    /// The number of the picture in the film (the brightness that `film()` gave it).
    fn number(image: &ColorImage) -> i32 {
        let all: f64 = image.pixels.iter().map(|p| p.g() as f64).sum::<f64>() / image.pixels.len() as f64;
        (all * 219.0 / 255.0).round() as i32
    }

    fn watched(file: &std::path::Path) -> Film {
        let path = file.to_str().unwrap();
        Film::new(path, about(path).unwrap(), Arc::new(|| {}))
    }

    /// Looks at the film as the app does, `for_s` long, while the song goes on from `at`: the
    /// pictures shown, each with the song's second at which it came.
    fn look(f: &mut Film, at: f64, playing: bool, for_s: f64) -> Vec<(f64, i32)> {
        let begun = Instant::now();
        let mut shown = vec![];
        while begun.elapsed().as_secs_f64() < for_s {
            let second = at + if playing { begun.elapsed().as_secs_f64() } else { 0.0 };
            if let (Some((_, image)), _) = f.picture(second, playing, [64, 36]) {
                shown.push((second, number(&image)));
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        shown
    }

    #[test]
    fn what_a_file_says_of_its_video() {
        let read = |stream: &str| read_about(&json::parse(&format!(r#"{{"streams": [{{{stream}}}], "format": {{"duration": "61.5"}}}}"#)).unwrap());
        let a = read(r#""width": 1920, "height": 1080, "avg_frame_rate": "24000/1001", "duration": "60.06", "color_space": "bt709""#).unwrap();
        assert_eq!((a.size, a.rate.as_str(), a.length, a.halves, a.large_colours), ([1920.0, 1080.0], "24000/1001", Some(60.06), false, false));
        assert!((a.each_s - 23.976).abs() < 0.001);
        // stood on its side by a phone, and stretched points on a DVD
        let a = read(r#""width": 1920, "height": 1080, "avg_frame_rate": "0/0", "r_frame_rate": "120/1", "side_data_list": [{"side_data_type": "x"}, {"rotation": -90}]"#).unwrap();
        assert_eq!((a.size, a.rate.as_str(), a.length, a.large_colours), ([1080.0, 1920.0], "60", Some(61.5), true));
        let a = read(r#""width": 720, "height": 480, "sample_aspect_ratio": "32:27", "avg_frame_rate": "30000/1001", "field_order": "tt""#).unwrap();
        assert!((a.size[0] - 853.33).abs() < 0.01 && a.halves && !a.large_colours);
        assert_eq!(read(r#""width": 0, "height": 0"#), None);
        assert_eq!(read_about(&json::parse(r#"{"streams": []}"#).unwrap()), None);
    }

    #[test]
    fn a_video_is_read_as_large_as_it_is_shown() {
        assert_eq!(fitting([1920.0, 1080.0], [1280, 720], f64::MAX), [1280, 720]);
        // it fills a place of another shape, is never made larger, and has whole pairs of points
        assert_eq!(fitting([1920.0, 1080.0], [1280, 800], f64::MAX), [1422, 800]);
        assert_eq!(fitting([640.0, 360.0], [3840, 2160], f64::MAX), [640, 360]);
        assert_eq!(fitting([853.33, 480.0], [900, 900], f64::MAX), [854, 480]);
        let half = fitting([3840.0, 2160.0], [3840, 2160], 3840.0 * 2160.0 / 2.0);
        assert!((half[0] as f64 / half[1] as f64 - 16.0 / 9.0).abs() < 0.01 && half[0] * half[1] <= 3840 * 2160 / 2 + 4000);
    }

    #[test]
    fn the_clock_goes_evenly_and_sees_a_jump() {
        let mut c = Clock { second: 10.0, told: Instant::now() - Duration::from_millis(16), playing: true };
        // (the sound card counts in steps)
        let (second, jumped) = c.go(10.06, true);
        assert!(!jumped && (10.015..10.03).contains(&second), "{second}");
        assert_eq!((c.go(42.0, true), c.go(42.0, false).0), ((42.0, true), 42.0));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(c.go(42.0, false), (42.0, false));
    }

    #[test]
    fn the_picture_is_the_one_of_the_songs_second() {
        let file = film("plays.mkv", 6.0, &[]);
        let mut f = watched(&file);
        let near = |shown: &[(f64, i32)], from: f64| {
            assert!(shown.len() > 10, "{shown:?}");
            for (second, n) in shown.iter().filter(|s| s.0 > from) {
                assert!((n - (second * 25.0) as i32).abs() <= 2, "picture {n} at {second}: {shown:?}");
            }
        };
        near(&look(&mut f, 0.0, true, 1.6), 0.6);
        // it stands while the song does, on its own picture, also after a jump there
        let still = look(&mut f, 1.6, false, 0.4);
        assert!(still.len() <= 1 && still.iter().all(|s| (s.1 - 40).abs() <= 2), "{still:?}");
        let still = look(&mut f, 3.3, false, 1.0);
        assert_eq!(still.len(), 1, "{still:?}");
        assert!((still[0].1 - 82).abs() <= 1, "{still:?}");
        // forward and back again
        near(&look(&mut f, 4.2, true, 1.2), 4.8);
        near(&look(&mut f, 0.5, true, 1.2), 1.1);
        drop(f);
        remove(&file);
    }

    #[test]
    fn a_shorter_video_goes_on_from_its_beginning() {
        let file = film("short.mkv", 1.6, &[]);
        let mut f = watched(&file);
        assert!((f.about.length.unwrap() - 1.6).abs() < 0.05, "{:?}", f.about);
        // (forty pictures: the third time round, and on into the fourth)
        let shown = look(&mut f, 4.0, true, 1.6);
        for (second, n) in shown.iter().filter(|s| s.0 > 4.6) {
            let off = (n - (second * 25.0) as i32 % 40).rem_euclid(40);
            assert!(off.min(40 - off) <= 2, "picture {n} at {second}: {shown:?}");
        }
        assert!(shown.iter().any(|s| s.0 > 4.85 && s.1 < 10), "{shown:?}");
        // no gap where it begins again
        let gap = shown.windows(2).filter(|w| w[0].0 > 4.6).map(|w| w[1].0 - w[0].0).fold(0.0, f64::max);
        assert!(gap < 0.3, "{gap}: {shown:?}");
        drop(f);
        remove(&file);
    }

    #[test]
    fn a_file_without_a_video_says_so() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("ump-videofile-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sound, text) = (dir.join("a.wav"), dir.join("b.mp4"));
        assert!(command(tool("ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=1"]).arg(&sound).status().unwrap().success());
        std::fs::write(&text, "no video").unwrap();
        for (file, says) in [(&sound, "There is no video in this file."), (&text, "The video file could not be read"), (&dir.join("gone.mp4"), "The video file could not be read")] {
            let mut v = VideoFile::open(&ctx, file.to_str().unwrap());
            let begun = Instant::now();
            while v.failed().is_none() && begun.elapsed().as_secs() < 20 {
                assert!(v.show(0.0, true, [64, 36]).is_none());
                std::thread::sleep(Duration::from_millis(10));
            }
            let why = v.failed().unwrap_or_default();
            assert!(why.starts_with(says) && v.shape().is_none(), "{file:?}: {why}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_texture_has_the_picture() {
        let file = film("texture.mp4", 2.0, &["-vf", "scale=160:90"]);
        let ctx = egui::Context::default();
        let mut v = VideoFile::open(&ctx, file.to_str().unwrap());
        let begun = Instant::now();
        let shown = loop {
            if let Some(shown) = v.show(0.4, false, [80, 45]) {
                break shown;
            }
            assert!(begun.elapsed().as_secs() < 20 && v.failed().is_none(), "{:?}", v.failed());
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!((shown.1, v.shape(), v.path()), (Vec2::new(160.0, 90.0), Some(Vec2::new(160.0, 90.0)), file.to_str().unwrap()));
        assert_eq!(v.texture.as_ref().unwrap().size(), [80, 46]);
        assert!((v.length().unwrap() - 2.0).abs() < 0.05);
        drop(v);
        remove(&file);
    }
}
