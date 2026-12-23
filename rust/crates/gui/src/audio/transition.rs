//! 2.42: a transition to another song, as on a DJ's two decks (the DJ transition add-on asks for
//! it, `Player::set_transition()`): the song playing hands over at the second chosen of it
//! (`out_at`), and the other song comes in at the second chosen of it (`in_at`); over `fade`
//! seconds the one fades out while the other fades in (equal power, so the loudness stays), with
//! 0 it is a cut.
//!
//! `Engine::set_transition()` leaves it in `Shared::transition`.  The decoder thread of the song
//! playing sees it when its samples reach `out_at` (`due()`), starts the other song's FFmpeg at
//! the output's rate, mixes the two (`cross()`) before the VST plugins and the sound add-ons, and
//! goes on with the other song without a gap.  In the buffer that is up to three segments: the
//! song playing while it still leads, the other song from the middle of the fade on (the player
//! hears `Event::Started` with the token `set_transition()` gave), and the other song alone.
//!
//! The transition belongs to the song by its token, so a seek or a restart (a changed sound
//! effect) keeps it; a restart within the first half of the fade goes on in the fade.  The open
//! output stays as it is, so a song of another sample rate is resampled to it (with bit-perfect
//! playback too, whose line then says so).
//!
//! The setting Crossfade (`Player::update_next()`) goes the same way: the song set to follow
//! carries a `Crossfade`, and the decoder makes a transition of it (`auto`) when the song playing
//! reaches its last seconds.

use super::*;

/// The transition asked for.
#[derive(Clone)]
pub(super) struct Transition {
    id: u64,
    /// the song it leaves
    pub(super) token: u64,
    out_at: f64,
    /// the token the other song gets
    to: u64,
    path: String,
    song: Song,
    plan: Option<Plan>,
    native: bool,
    in_at: f64,
    fade: f64,
    /// the decoder has begun it (it is in the buffer, not heard yet)
    taken: bool,
    /// it is the crossfade into the song set to follow (the length of the song playing)
    auto: Option<f64>,
}

/// How the song set to follow is faded into (`Next::crossfade`).
#[derive(Clone)]
pub(super) struct Crossfade {
    /// the token of the song it leaves, and how long that song is
    token: u64,
    length: f64,
    fade: f64,
    plan: Option<Plan>,
    native: bool,
}

/// A crossfade with less than this left of the song playing is not worth it: the next song
/// follows gaplessly.
const SHORTEST: f64 = 0.5;

/// A transition the samples just read reach.
pub(super) struct Due {
    t: Transition,
    /// the frame of the song playing at which it begins (or goes on)
    pub(super) first: usize,
    /// how far into the fade that is, and how long the fade is (frames)
    done: usize,
    total: usize,
}

/// The other song, which the decoder goes on with.
pub(super) struct Crossed<'a> {
    pub(super) job: Job,
    pub(super) source: Source<'a>,
    pub(super) stages: Stages,
}

pub(super) enum Crossing<'a> {
    Crossed(Box<Crossed<'a>>),
    Cancelled,
    /// it was changed meanwhile, or the other song cannot be played: the song goes on
    Left,
}

/// Whether the `frames` frames from frame `at` of the song of `job` reach its transition.
/// `ended`: they are its last ones (a transition after them is made there, as a cut).
pub(super) fn due(shared: &Shared, job: &Job, at: usize, frames: usize, ended: bool) -> Option<Due> {
    let rate = job.seg.rate as f64;
    let frames_of = |t: &Transition| ((t.out_at * rate).round() as usize, (t.fade * rate).round() as usize);
    // (one whose second has passed, the song having been played from a later one, does nothing)
    let passed = |t: &Transition| {
        let (out, total) = frames_of(t);
        at > out && at >= out + total
    };
    let asked = shared.transition.lock().unwrap().as_ref().filter(|t| t.token == job.seg.token && t.auto.is_none() && !passed(t)).cloned();
    let Some(t) = asked else {
        // the setting Crossfade: from here on over what is left of the song, at most the time set
        if ended {
            return None; // (the song was shorter than its length says: gaplessly)
        }
        let next = shared.next.lock().unwrap();
        let (n, c) = next.as_ref().and_then(|n| n.crossfade.as_ref().filter(|c| c.token == job.seg.token).map(|c| (n, c)))?;
        let (out, end) = (((c.length - c.fade) * rate).round() as usize, (c.length * rate).round() as usize);
        let first = out.max(at);
        if out >= at + frames || first as f64 + SHORTEST * rate > end as f64 {
            return None;
        }
        let t = Transition {
            id: shared.new_id(),
            token: c.token,
            out_at: first as f64 / rate,
            to: shared.new_id(),
            path: n.path.clone(),
            song: n.song,
            plan: c.plan.clone(),
            native: c.native,
            in_at: 0.0,
            fade: c.fade,
            taken: false,
            auto: Some(c.length),
        };
        return Some(Due { t, first, done: 0, total: end - first });
    };
    let (out, total) = frames_of(&t);
    if out < at + frames {
        let first = out.max(at);
        return Some(Due { t, first, done: first - out, total });
    }
    ended.then(|| Due { t, first: at + frames, done: 0, total: 0 })
}

/// Keeps the sum of two loud songs from clipping: the level drops at once when a sample is
/// over full scale, and comes back within about a tenth of a second.
struct Limiter {
    gain: f32,
    back: f32,
}

impl Limiter {
    fn new(rate: u32) -> Limiter {
        Limiter { gain: 1.0, back: 1.0 - (-1.0 / (0.04 * rate.max(1) as f32)).exp() }
    }

    fn frame(&mut self, frame: &mut [f32]) {
        self.gain += (1.0 - self.gain) * self.back;
        let peak = frame.iter().fold(0f32, |m, x| m.max(x.abs()));
        if peak * self.gain > 1.0 {
            self.gain = 1.0 / peak;
        }
        frame.iter_mut().for_each(|x| *x *= self.gain);
    }
}

/// How loud the two songs are `t` (0 to 1) into the fade.
fn levels(t: f32) -> (f32, f32) {
    let (b, a) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
    (a, b)
}

/// The other song's FFmpeg with its first samples read; Err(None): no longer wanted,
/// Err(Some(what FFmpeg said)): it gives none.
fn begin<'a>(shared: &'a Shared, path: &str, stages: &Stages, gen: u64, start: f64) -> Result<Source<'a>, Option<String>> {
    // (FFmpeg cannot seek in some short files: then from the start, as `decode_loop()` does)
    let mut said = String::new();
    for (from, skip) in [(start, 0), (0.0, (start * stages.out_rate as f64).round() as usize)] {
        let mut source = match Source::open(shared, path, stages, gen, from, skip) {
            Opening::Running(s) => s,
            Opening::Cancelled => return Err(None),
            Opening::Failed(why) => return Err(Some(why)),
        };
        let first = source.read(BLOCK_FRAMES);
        if !first.is_empty() {
            source.unread(first);
            return Ok(source);
        }
        let (ok, errors) = source.finish();
        said = errors;
        if shared.buf.lock().unwrap().gen != gen {
            return Err(None);
        }
        if !ok || start <= 0.0 {
            break;
        }
    }
    Err(Some(said))
}

/// Mix the song playing (`source`, whose next sample is at frame `at`; `last` holds the samples
/// before) into the other song, and hand the other song over to the decoder.
pub(super) fn cross<'a>(shared: &'a Shared, job: &Job, gen: u64, source: &mut Source<'a>, at: usize, last: &[f32], due: Due) -> Crossing<'a> {
    let Due { t, done, total, .. } = due;
    {
        let mut slot = shared.transition.lock().unwrap();
        match slot.as_mut() {
            Some(now) if now.id == t.id => now.taken = true,
            // (one asked for meanwhile, for this song, comes before the crossfade)
            Some(now) if t.auto.is_some() && now.auto.is_none() && now.token == t.token => return Crossing::Left,
            _ if t.auto.is_some() => *slot = Some(Transition { taken: true, ..t.clone() }),
            _ => return Crossing::Left,
        }
    }
    let rate = job.seg.rate;
    let secs = |frames: usize| frames as f64 / rate.max(1) as f64;
    let mono = if t.song.channels > 0 { t.song.channels == 1 } else { song_channels(&t.path) == 1 };
    let seg = Segment {
        id: shared.new_id(),
        token: t.to,
        path: t.path.clone(),
        start: t.in_at + secs(total),
        song: t.song,
        plan: t.plan.clone(),
        native: t.native,
        announce: total == 0,
        gain: None,
        changed: false,
        rg_version: None,
        eq_ffmpeg: false,
        ..job.seg.clone()
    };
    let mut other = Job { seg, gen, mono, key: job.key };
    let mut stages = other.stages(shared);
    // one of the songs has an equalizer of its own, which FFmpeg runs, and the other the player's,
    // which the callback runs: the callback cannot run it on a mix, so it runs before the mix
    let mut own_eq = None;
    if job.seg.eq_ffmpeg != other.seg.eq_ffmpeg {
        let state = shared.eq.lock().unwrap().1.clone();
        if job.seg.eq_ffmpeg {
            stages.eq = dspchain::eq_filter(&state, rate as f64);
            other.seg.eq_ffmpeg = true;
            other.seg.changed |= stages.eq.is_some();
        } else {
            let mut eq = EqProcessor::new(&state, rate as f64, CHANNELS);
            eq.process(&mut last.to_vec());
            own_eq = Some(eq);
        }
    }
    let mut coming = match begin(shared, &t.path, &stages, gen, t.in_at + secs(done)) {
        Ok(s) => s,
        Err(None) => return Crossing::Cancelled,
        Err(Some(said)) => {
            if t.auto.is_some() {
                // it follows as without crossfade, which tells that it cannot be played
                *shared.transition.lock().unwrap() = None;
                if let Some(n) = shared.next.lock().unwrap().as_mut() {
                    n.crossfade = None;
                }
                return Crossing::Left;
            }
            let (message, entry) = failure(&t.path, &said, playerror::DECODE);
            let mut slot = shared.transition.lock().unwrap();
            if slot.as_ref().is_some_and(|now| now.id == t.id) {
                *slot = None;
                shared.events.lock().unwrap().push(Event::TransitionFailed { token: t.to, message, entry });
            }
            return Crossing::Left;
        }
    };
    let middle = total / 2;
    let leads = Segment { id: shared.new_id(), start: secs(at), announce: false, changed: true, eq_ffmpeg: other.seg.eq_ffmpeg, ..job.seg.clone() };
    let mixed = Segment { id: shared.new_id(), start: t.in_at + secs(done.max(middle)), announce: true, changed: true, ..other.seg.clone() };
    shared.segments.lock().unwrap().extend([leads.clone(), mixed.clone(), other.seg.clone()]);
    let push = |items: Vec<Item>, over: bool| {
        let mut buf = shared.buf.lock().unwrap();
        if buf.gen != gen {
            return false;
        }
        buf.items.extend(items);
        if over {
            *shared.next.lock().unwrap() = None; // it was the song after the one left
        }
        true
    };
    let end = || Item::Finish(job.seg.id, true, End::default());
    if done < middle && !push(vec![Item::Begin(leads.id)], false) {
        return Crossing::Cancelled;
    }
    let mut limiter = Limiter::new(rate);
    let mut p = done;
    let mut over = false;
    while p < total {
        if p >= middle && !over {
            over = true;
            if !push(vec![end(), Item::Begin(mixed.id)], true) {
                return Crossing::Cancelled;
            }
        }
        if !wait_room(shared, gen, rate) {
            return Crossing::Cancelled;
        }
        let n = (if over { total } else { middle } - p).min(BLOCK_FRAMES);
        // (a song that ends within the fade is silent from there)
        let (mut a, mut b) = (source.read(n), coming.read(n));
        a.resize(n * CHANNELS, 0.0);
        b.resize(n * CHANNELS, 0.0);
        if let Some(eq) = own_eq.as_mut() {
            eq.process(&mut a);
        }
        for (i, (x, y)) in a.chunks_exact_mut(CHANNELS).zip(b.chunks_exact(CHANNELS)).enumerate() {
            let (la, lb) = levels((p + i) as f32 / total as f32);
            for (x, y) in x.iter_mut().zip(y) {
                *x = *x * la + *y * lb;
            }
            limiter.frame(x);
        }
        let heard = if over { (t.path.as_str(), t.in_at + secs(p)) } else { (job.seg.path.as_str(), secs(at + p)) };
        if !emit(shared, gen, rate, heard, a) {
            return Crossing::Cancelled;
        }
        p += n;
    }
    let last = if over { vec![Item::Begin(other.seg.id)] } else { vec![end(), Item::Begin(other.seg.id)] };
    if !push(last, !over) {
        return Crossing::Cancelled;
    }
    Crossing::Crossed(Box::new(Crossed { job: other, source: coming, stages }))
}

impl Engine {
    /// 2.42: go over from the song playing, at its second `out_at`, to `path`, from its second
    /// `in_at`, over `fade` seconds (0: a cut).  Returns the token the other song will have
    /// (None: nothing plays here, or it plays on a network player).  It replaces a transition
    /// set before; playing another song or stopping drops it.
    pub fn set_transition(&mut self, path: &str, song: Song, out_at: f64, in_at: f64, fade: f64) -> Option<u64> {
        if self.remote.is_some() {
            return None;
        }
        let seg = self.live_segment().filter(|s| s.rate > 0)?;
        let song = if song.rate == 0 { song_of_file(path) } else { song };
        let (plan, native) = self.plan_at(&song, seg.rate);
        let to = self.shared.new_id();
        let t = Transition {
            id: self.shared.new_id(),
            token: seg.token,
            out_at: out_at.max(0.0),
            to,
            path: path.to_string(),
            song,
            plan,
            native,
            in_at: in_at.max(0.0),
            fade: fade.max(0.0),
            taken: false,
            auto: None,
        };
        let before = self.shared.transition.lock().unwrap().replace(t);
        // the decoder is up to two seconds ahead of what is heard: past the second already (or
        // about to be), it decodes again from here
        let decoded = self.position().unwrap_or(0.0) + self.buffered() + 2.0 * BLOCK_FRAMES as f64 / seg.rate as f64;
        if before.is_some_and(|b| b.taken && b.token == seg.token) || out_at < decoded {
            self.replay_here();
        }
        Some(to)
    }

    /// Drop the transition set (the song playing goes on to its end).
    pub fn cancel_transition(&mut self) {
        let Some(t) = self.shared.transition.lock().unwrap().take_if(|t| t.auto.is_none()) else { return };
        if t.taken && self.live_segment().is_some_and(|s| s.token == t.token) {
            self.replay_here();
        }
    }

    /// How the setting Crossfade goes over from the song playing, `length` seconds long, to `song`.
    pub(super) fn crossfade_plan(&self, song: &Song, (fade, length): (f64, f64)) -> Option<Crossfade> {
        let seg = self.live_segment().filter(|s| s.rate > 0 && fade > 0.0 && length > fade)?;
        let (plan, native) = self.plan_at(song, seg.rate);
        Some(Crossfade { token: seg.token, length, fade, plan, native })
    }

    /// The song set to follow the one with this token (also when the decoder has begun the
    /// crossfade into it already), to set it again after the song is decoded again.
    pub(super) fn following(&self, token: u64) -> Option<(String, Song, Option<(f64, f64)>)> {
        if let Some(n) = self.shared.next.lock().unwrap().as_ref() {
            return Some((n.path.clone(), n.song, n.crossfade.as_ref().map(|c| (c.fade, c.length))));
        }
        let mut slot = self.shared.transition.lock().unwrap();
        slot.take_if(|t| t.auto.is_some() && t.token == token).map(|t| (t.path, t.song, t.auto.map(|length| (t.fade, length))))
    }

    /// Another song is set to follow while the decoder has begun the crossfade into the one
    /// before, and that is not heard yet: the song playing is decoded again from here.
    pub(super) fn next_replaced(&mut self, next: Option<&Next>) {
        let begun = {
            let mut slot = self.shared.transition.lock().unwrap();
            slot.take_if(|t| t.auto.is_some() && t.taken && next.is_none_or(|n| n.path != t.path || n.crossfade.is_none()))
        };
        if begun.is_some_and(|t| self.live_segment().is_some_and(|s| s.token == t.token)) {
            self.replay_here();
        }
    }

    /// How the open output plays `song` at `rate`, the rate it runs at now.
    fn plan_at(&self, song: &Song, rate: u32) -> (Option<Plan>, bool) {
        let natural = self.plan_on_open_output(song);
        let Some(key) = self.output.key().filter(|k| natural.key != *k) else { return (natural.plan, natural.native) };
        if !self.bit_perfect {
            return (None, false);
        }
        let bp = self.output.bp().cloned().unwrap_or_default();
        if !key.3 {
            return (Some(bitperfect::plan(song, &[Mode::new(Format::F32, rate, rate, 2)], &bp.failure)), false);
        }
        let mode = Mode::new(key.1, rate, rate, key.2 as u32);
        (Some(bitperfect::plan(&Song { rate, ..*song }, &[mode], "")), rate == song.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44_100;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rhr-transition-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A FLAC of FFmpeg's expression `wave` (of the second `t`).
    fn song(dir: &std::path::Path, name: &str, wave: &str, seconds: f64, rate: usize) -> String {
        let p = dir.join(name);
        let src = format!("aevalsrc='{wave}':s={rate}:d={seconds}");
        let st = command(tool("ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", &src]).arg(&p).status().unwrap();
        assert!(st.success());
        p.to_string_lossy().into_owned()
    }

    fn info(rate: usize) -> Song {
        Song { rate: rate as u32, channels: 1, bits: 16, ..Default::default() }
    }

    /// Everything played up to the end of the last song (its left channel), and the events.
    fn play_out(e: &mut Engine) -> (Vec<f32>, Vec<Event>) {
        let (mut all, mut events) = (vec![], vec![]);
        let t0 = Instant::now();
        while !events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. } | Event::Failed { .. })) {
            assert!(t0.elapsed() < Duration::from_secs(30), "{events:?}");
            all.extend(pull(e, 441));
            events.extend(e.take_events());
        }
        (all, events)
    }

    fn pull(e: &mut Engine, frames: usize) -> Vec<f32> {
        let t0 = Instant::now();
        while !e.ready(frames) && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        e.pull(frames).into_iter().step_by(2).collect()
    }

    /// Until the decoder is as far ahead as it goes, as it is while the player plays.
    fn wait_for_buffer(e: &Engine) {
        let t0 = Instant::now();
        while e.buffered() < AHEAD_SECONDS && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// How loud the tone of `hz` is in the 50 ms around second `at`.
    fn tone(samples: &[f32], at: f64, hz: f64) -> f64 {
        let n = RATE / 20;
        let from = (at * RATE as f64) as usize - n / 2;
        let (mut re, mut im) = (0f64, 0f64);
        for (i, x) in samples[from..from + n].iter().enumerate() {
            let w = std::f64::consts::TAU * hz * i as f64 / RATE as f64;
            re += *x as f64 * w.cos();
            im += *x as f64 * w.sin();
        }
        2.0 * (re * re + im * im).sqrt() / n as f64
    }

    /// The second the sound ends at.
    fn length(samples: &[f32]) -> f64 {
        (samples.iter().rposition(|x| x.abs() > 1e-4).unwrap() + 1) as f64 / RATE as f64
    }

    fn started(events: &[Event]) -> Vec<u64> {
        events.iter().filter_map(|e| if let Event::Started { token, .. } = e { Some(*token) } else { None }).collect()
    }

    #[test]
    fn a_song_goes_over_to_another_at_the_seconds_chosen() {
        let dir = dir("seconds");
        let a = song(&dir, "a.flac", "0.8*sin(2*PI*440*t)", 5.0, RATE);
        // (the other song changes its tone at its second 3.5, to see which second plays when)
        let b = song(&dir, "b.flac", "0.8*sin(2*PI*if(lt(t,3.5),1000,2000)*t)", 5.0, RATE);
        let mut e = Engine::manual();
        assert_eq!(e.set_transition(&b, info(RATE), 1.5, 2.0, 1.0), None, "nothing plays");
        let ta = e.play(&a, 0.0, info(RATE));
        e.set_next(Some((&a, info(RATE)))); // the queue's next song: not what follows now
        let tb = e.set_transition(&b, info(RATE), 1.5, 2.0, 1.0).unwrap();
        let mut all = pull(&mut e, 441);
        let mut events = e.take_events();
        while started(&events).len() < 2 {
            all.extend(pull(&mut e, 441));
            events.extend(e.take_events());
        }
        // the player hears of it in the middle of the fade, at the second of the other song
        let (at, pos) = (all.len() as f64 / RATE as f64, e.position().unwrap());
        assert!((at - 2.0).abs() < 0.02 && (pos - 2.5).abs() < 0.02, "{at} {pos}");
        assert_eq!(e.now().unwrap(), (tb, b.clone()));
        let (rest, more) = play_out(&mut e);
        all.extend(rest);
        events.extend(more);
        assert_eq!(started(&events), [ta, tb]);
        assert!(matches!(&events[1], Event::Ended { token, chained: true, .. } if *token == ta), "{events:?}");
        assert_eq!(events.len(), 4, "{events:?}");
        assert!((length(&all) - 4.5).abs() < 0.01, "{}", length(&all));
        let near = |x: f64, want: f64| assert!((x - want).abs() < 0.04, "{x} is not {want}");
        near(tone(&all, 1.4, 440.0), 0.8);
        near(tone(&all, 1.4, 1000.0), 0.0);
        assert!(tone(&all, 1.7, 440.0) > 1.5 * tone(&all, 1.7, 1000.0) && tone(&all, 1.7, 1000.0) > 0.1);
        assert!(tone(&all, 2.3, 1000.0) > 1.5 * tone(&all, 2.3, 440.0) && tone(&all, 2.3, 440.0) > 0.1);
        near(tone(&all, 2.6, 440.0), 0.0);
        near(tone(&all, 2.95, 1000.0), 0.8);
        near(tone(&all, 3.05, 2000.0), 0.8);
        assert!(all.iter().all(|x| x.abs() <= 1.0) && all.iter().any(|x| x.abs() > 0.9), "two loud songs do not clip");
        // no gap and no click: nowhere silence, nowhere a jump a 2 kHz tone would not make
        let end = (4.4 * RATE as f64) as usize;
        assert!(all[..end].windows(40).all(|w| w.iter().any(|x| x.abs() > 0.02)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_transition_set_late_changed_and_dropped() {
        let dir = dir("late");
        let a = song(&dir, "a.flac", "0.5*sin(2*PI*440*t)", 4.0, RATE);
        let b = song(&dir, "b.flac", "0.5*sin(2*PI*1000*t)", 3.0, 48_000);
        let mut e = Engine::manual();
        // set when its second is decoded already; a cut, and a song of another rate
        let ta = e.play(&a, 0.0, info(RATE));
        let mut all = pull(&mut e, RATE / 2);
        while e.buffered() < 1.5 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let tb = e.set_transition(&b, info(48_000), 1.0, 1.0, 0.0).unwrap();
        let (rest, events) = play_out(&mut e);
        all.extend(rest);
        assert_eq!(started(&events), [ta, tb]);
        assert!((length(&all) - 3.0).abs() < 0.01, "{}", length(&all));
        assert!(tone(&all, 0.96, 440.0) > 0.45 && tone(&all, 0.96, 1000.0) < 0.05);
        assert!(tone(&all, 1.04, 1000.0) > 0.45 && tone(&all, 1.04, 440.0) < 0.05);

        // dropped after the decoder has begun it: the song plays to its end
        let ta = e.play(&a, 0.0, info(RATE));
        e.set_transition(&b, info(48_000), 1.0, 0.0, 0.5).unwrap();
        let mut all = pull(&mut e, RATE / 2);
        while e.buffered() < 1.5 {
            std::thread::sleep(Duration::from_millis(5));
        }
        e.cancel_transition();
        let (rest, events) = play_out(&mut e);
        all.extend(rest);
        assert_eq!(started(&events), [ta]);
        assert!((length(&all) - 4.0).abs() < 0.02 && tone(&all, 1.5, 1000.0) < 0.01, "{}", length(&all));

        // a seek keeps it: into the fade it goes on there, past it the song just goes on
        let ta = e.play(&a, 0.0, info(RATE));
        let tb = e.set_transition(&b, info(48_000), 1.0, 0.0, 1.0).unwrap();
        e.seek(1.25);
        let (all, events) = play_out(&mut e);
        assert_eq!(started(&events), [tb], "(the seek came before the first sample)");
        assert!((length(&all) - 2.75).abs() < 0.02, "{}", length(&all));
        assert!(tone(&all, 0.1, 440.0) > tone(&all, 0.1, 1000.0) && tone(&all, 0.6, 440.0) < tone(&all, 0.6, 1000.0));
        assert_ne!(ta, tb);
        e.play(&a, 0.0, info(RATE));
        e.set_transition(&b, info(48_000), 1.0, 0.0, 0.5).unwrap();
        e.seek(3.0);
        let (all, events) = play_out(&mut e);
        assert!(started(&events).is_empty() && (length(&all) - 1.0).abs() < 0.02, "{events:?} {}", length(&all));

        // a second after the song's end: it goes over at the end
        let ta = e.play(&a, 3.0, info(RATE));
        let tb = e.set_transition(&b, info(48_000), 9.0, 2.0, 1.0).unwrap();
        let (all, events) = play_out(&mut e);
        assert_eq!(started(&events), [ta, tb]);
        assert!((length(&all) - 2.0).abs() < 0.02, "{}", length(&all));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The setting Crossfade: every song's end is blended into the next song.
    #[test]
    fn the_end_of_a_song_fades_into_the_next_one() {
        let dir = dir("crossfade");
        let a = song(&dir, "a.flac", "0.5*sin(2*PI*440*t)", 3.0, RATE);
        let b = song(&dir, "b.flac", "0.5*sin(2*PI*1000*t)", 4.0, 48_000);
        let c = song(&dir, "c.flac", "0.5*sin(2*PI*2000*t)", 3.0, RATE);
        let blend = Some((1.0, 3.0));
        let mut e = Engine::manual();
        let ta = e.play(&a, 0.0, info(RATE));
        e.set_next_blended(Some((&b, info(48_000))), blend);
        let (mut all, mut events) = (vec![], vec![]);
        while started(&events).len() < 2 {
            all.extend(pull(&mut e, 441));
            events.extend(e.take_events());
        }
        // the third song, blended into the second as the player sets it when it hears of the second
        assert!(e.next_path().is_none() && e.now().unwrap().1 == b);
        // (the decoder may be two seconds ahead by then, which is still before that crossfade)
        wait_for_buffer(&e);
        e.set_next_blended(Some((&c, info(RATE))), Some((1.0, 4.0)));
        let (rest, more) = play_out(&mut e);
        all.extend(rest);
        events.extend(more);
        assert_eq!((started(&events).len(), started(&events)[0]), (3, ta));
        assert!((length(&all) - 8.0).abs() < 0.02, "3 + 3 + 2 seconds: {}", length(&all));
        for (at, on, off) in [(1.9, 440.0, 1000.0), (3.1, 1000.0, 440.0), (4.9, 1000.0, 2000.0), (6.1, 2000.0, 1000.0)] {
            assert!(tone(&all, at, on) > 0.45 && tone(&all, at, off) < 0.01, "{at}");
        }
        for (at, x, y) in [(2.5, 440.0, 1000.0), (5.5, 1000.0, 2000.0)] {
            assert!((tone(&all, at, x) - 0.35).abs() < 0.03 && (tone(&all, at, y) - 0.35).abs() < 0.03, "{at}");
        }

        // a seek keeps the song to follow and its crossfade; another song set to follow while the
        // decoder has begun the crossfade takes its place
        e.play(&a, 0.0, info(RATE));
        e.set_next_blended(Some((&b, info(48_000))), blend);
        e.seek(1.5);
        assert_eq!(e.next_path(), Some(b.clone()));
        let mut all = pull(&mut e, 441);
        while e.buffered() < 1.4 {
            std::thread::sleep(Duration::from_millis(5));
        }
        e.set_next_blended(Some((&c, info(RATE))), blend);
        let (rest, events) = play_out(&mut e);
        all.extend(rest);
        assert!(events.iter().any(|x| matches!(x, Event::Started { path, .. } if *path == c)), "{events:?}");
        assert!((length(&all) - 3.5).abs() < 0.02 && tone(&all, 1.2, 1000.0) < 0.01 && tone(&all, 3.0, 2000.0) > 0.45);

        // played from its last second on, only what is left is blended; nothing left: gaplessly
        for (from, long) in [(2.2, 3.0), (2.8, 3.2)] {
            e.play(&a, from, info(RATE));
            e.set_next_blended(Some((&c, info(RATE))), blend);
            let (all, events) = play_out(&mut e);
            assert!(started(&events).len() == 2 && (length(&all) - long).abs() < 0.02, "{from}: {}", length(&all));
        }
        // a transition asked for comes before it
        e.play(&a, 0.0, info(RATE));
        e.set_next_blended(Some((&b, info(48_000))), blend);
        e.set_transition(&c, info(RATE), 1.0, 1.0, 0.5).unwrap();
        let (all, events) = play_out(&mut e);
        assert!(matches!(&events[2], Event::Started { path, .. } if *path == c) && (length(&all) - 3.0).abs() < 0.02, "{events:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_song_that_cannot_be_played_leaves_the_one_playing() {
        let dir = dir("failed");
        let a = song(&dir, "a.flac", "0.5*sin(2*PI*440*t)", 2.0, RATE);
        let bad = dir.join("bad.flac");
        std::fs::write(&bad, b"not audio at all").unwrap();
        let mut e = Engine::manual();
        let ta = e.play(&a, 0.0, info(RATE));
        let tb = e.set_transition(&bad.to_string_lossy(), info(RATE), 1.0, 0.0, 0.5).unwrap();
        let (all, events) = play_out(&mut e);
        assert_eq!(started(&events), [ta]);
        assert!(
            events.iter().any(|x| matches!(x, Event::TransitionFailed { token, message, .. }
                if *token == tb && message == playerror::sentence(playerror::DAMAGED))),
            "{events:?}"
        );
        assert!((length(&all) - 2.0).abs() < 0.01, "{}", length(&all));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_song_keeps_its_own_equalizer() {
        let dir = dir("eq");
        let a = song(&dir, "a.flac", "0.5*sin(2*PI*440*t)", 3.0, RATE);
        let b = song(&dir, "b.flac", "0.5*sin(2*PI*1000*t)", 3.0, RATE);
        let eq = EqState { enabled: true, prevent_clipping: false, graphic_enabled: true, gains: [-12.0; 10], ..Default::default() };
        for own in [&b, &a] {
            // the player's equalizer lowers the songs; one of them has its own: Off
            let mut e = Engine::manual();
            e.set_eq(&eq);
            e.set_song_eq(HashMap::from([(own.clone(), None)]));
            e.play(&a, 0.0, info(RATE));
            e.set_transition(&b, info(RATE), 1.0, 0.0, 1.0).unwrap();
            let (all, _) = play_out(&mut e);
            let (before, after) = (tone(&all, 0.9, 440.0), tone(&all, 2.5, 1000.0));
            let (lowered, full) = if own == &b { (before, after) } else { (after, before) };
            assert!((full - 0.5).abs() < 0.02 && lowered < 0.25, "{before} {after}");
            // in the middle of the fade each at 0.71 of its own level
            let (x, y) = (tone(&all, 1.5, 440.0), tone(&all, 1.5, 1000.0));
            assert!((x / before - 0.71).abs() < 0.05 && (y / after - 0.71).abs() < 0.05, "{x} {before} {y} {after}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bit_perfect_playback_keeps_the_open_output() {
        let dir = dir("exact");
        let a = song(&dir, "a.flac", "0.5*sin(2*PI*440*t)", 2.0, RATE);
        let b = song(&dir, "b.flac", "0.5*sin(2*PI*1000*t)", 2.0, 48_000);
        let mut e = Engine::manual_device(TestDevice { formats: vec![Format::I16], ..Default::default() });
        e.set_bit_perfect(true);
        e.play(&a, 0.0, info(RATE));
        let tb = e.set_transition(&b, info(48_000), 1.0, 0.0, 0.5).unwrap();
        let (mut all, mut events) = (vec![], vec![]);
        let t0 = Instant::now();
        while !events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })) {
            assert!(t0.elapsed() < Duration::from_secs(30), "{events:?}");
            while !e.ready(441) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(2));
            }
            all.extend(e.pull_ints(441).into_iter().step_by(2).map(|x| x as f32 / 32768.0));
            events.extend(e.take_events());
            if e.now().is_some_and(|n| n.0 == tb) {
                assert_eq!(e.info().unwrap().rate, RATE as u32, "the output stays open as it is");
            }
        }
        assert!((length(&all) - 3.0).abs() < 0.02, "{}", length(&all));
        assert!(tone(&all, 0.9, 440.0) > 0.45 && tone(&all, 2.0, 1000.0) > 0.45);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
