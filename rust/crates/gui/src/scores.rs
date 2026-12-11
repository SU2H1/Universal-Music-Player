//! 2.15 (issue #13 item 14) in the player: the DSP score of Playback info, measured (the
//! user's choice of 2026-12-09, "Whatever makes it accurate").  While Playback info is open,
//! `dsp_score_tick()` asks the engine what processes the song playing's sound
//! (`Engine::processing()`), and whenever that changes it runs the core's test sound
//! (`fidelity::test_sound()`) through the same stages in a thread of its own, in the order
//! the engine runs them: the equalizer heard (`EqProcessor`, the same filters FFmpeg gets),
//! the DSP chain's filter in FFmpeg, then fresh copies of the VST plugins with the same
//! settings (loaded under the load guard, so a plugin that crashes is turned off at the next
//! start, as at every load).  The song's own path is never touched: nothing of the test sound
//! is heard.  `fidelity::measure()` compares the result with the original, and
//! `fidelity::dsp_score()` turns it into points and sentences; the add-ons that process the
//! sound run only in the song's path, so they are named unmeasured.

use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use realhires::eq::EqProcessor;
use realhires::fidelity::{self, Measured};
use realhires::i18n::{self, tr_text};
use realhires::probe::{command, tool};
use realhires::tr;

use crate::audio::Processing;
use crate::player::Player;

/// The frames given to the VST plugins at a time (as the decoder gives them).
const BLOCK: usize = 4096;

#[derive(Default)]
pub struct DspScore {
    /// what the result is for, and the result (Err: why it could not be measured)
    done: Option<(Processing, Result<Measured, String>)>,
    /// the measurement running, and what for
    running: Option<(Processing, Receiver<Result<Measured, String>>)>,
    /// what processes the sound now (None: nothing plays here)
    now: Option<Processing>,
}

impl DspScore {
    /// Whether a measurement runs (for the tests).
    #[cfg(test)]
    pub fn measuring(&self) -> bool {
        self.running.is_some()
    }
}

impl Player {
    /// Every frame while Playback info is open: a measurement of the processing in use when it
    /// changed, and its result when it is ready.
    pub(crate) fn dsp_score_tick(&mut self) {
        if let Some((_, rx)) = &self.dsp_score.running {
            match rx.try_recv() {
                Ok(result) => {
                    let (what, _) = self.dsp_score.running.take().unwrap();
                    self.dsp_score.done = Some((what, result));
                }
                Err(TryRecvError::Disconnected) => {
                    let (what, _) = self.dsp_score.running.take().unwrap();
                    self.dsp_score.done = Some((what, Err("the measurement stopped".into())));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.info.is_none() {
            return;
        }
        let now = self.engine.processing();
        self.dsp_score.now = now.clone();
        let Some(now) = now.filter(|p| p.measurable()) else { return };
        let known = self.dsp_score.done.as_ref().is_some_and(|(w, _)| *w == now);
        let busy = self.dsp_score.running.is_some();
        if known || busy {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let job = now.clone();
        let spawned = std::thread::Builder::new().name("dsp-score".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| measure(&job)))
                .unwrap_or_else(|_| Err("the measurement failed".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.dsp_score.running = Some((now, rx));
        }
    }

    /// The DSP score of the processing in use (None while nothing plays here; Err: measuring,
    /// or why it could not be measured).
    pub fn dsp_score(&self) -> Option<Result<fidelity::Score, String>> {
        let now = self.dsp_score.now.as_ref()?;
        if !now.measurable() {
            return Some(Ok(fidelity::dsp_score(None, &now.addons)));
        }
        match &self.dsp_score.done {
            Some((what, Ok(m))) if what == now => Some(Ok(fidelity::dsp_score(Some(m), &now.addons))),
            Some((what, Err(why))) if what == now => Some(Err(why.clone())),
            _ => Some(Err(fidelity::MEASURING.into())),
        }
    }

    /// 2.28: the measurement of the processing in use, once it is done (the fidelity score
    /// takes the equalizer, the DSP chain and the VST plugins off by it).
    pub fn measured_processing(&self) -> Option<Measured> {
        let now = self.dsp_score.now.as_ref().filter(|p| p.measurable())?;
        match &self.dsp_score.done {
            Some((what, Ok(m))) if what == now => Some(m.clone()),
            _ => None,
        }
    }

    /// The Fidelity row's text of the open Playback info window (what Copy copies; for the
    /// tests).
    #[cfg(test)]
    pub fn fidelity_text_now(&self) -> String {
        let Some(info) = &self.info else { return String::new() };
        let t = self.lib.track(&info.path).cloned().unwrap_or_default();
        let measured = self.measured_processing();
        let verdict = info.verdict.as_ref().map(|v| v.0);
        crate::audioinfo::fidelity_text(self.engine.info().as_ref(), &t, &self.state, &self.scanner.cfg, verdict, measured.as_ref())
    }

    /// The DSP score row's text (what Copy copies, translated).
    pub fn dsp_score_text(&self) -> String {
        if self.engine.remote().is_some() {
            return i18n::tr(fidelity::NETWORK).to_string();
        }
        match self.dsp_score() {
            None => i18n::tr(fidelity::NOT_PLAYING).to_string(),
            Some(Ok(s)) => {
                let mut text = s.headline(i18n::tr(s.word));
                for line in &s.lines {
                    text.push('\n');
                    text.push_str(&tr_text(line));
                }
                text
            }
            Some(Err(why)) if why == fidelity::MEASURING => i18n::tr(fidelity::MEASURING).to_string(),
            Some(Err(why)) => tr!("Could not be measured: {why}", why = tr_text(&why)),
        }
    }
}

/// The test sound through `p`'s stages (in this thread), compared with the original.
fn measure(p: &Processing) -> Result<Measured, String> {
    let x = fidelity::test_sound(p.rate);
    let mut y = x.clone();
    if let Some(eq) = &p.eq {
        EqProcessor::new(eq, p.rate as f64, 2).process(&mut y);
    }
    if let Some(filter) = &p.dsp {
        y = through_ffmpeg(&y, p.rate, filter)?;
    }
    if let Some((rack, _)) = &p.vst {
        let entries = rack.active_entries();
        if !entries.is_empty() {
            let copy = crate::vstwin::new_rack();
            crate::vstwin::guard().during(|| copy.load(&entries, true));
            for block in y.chunks_mut(BLOCK * 2) {
                copy.process(block, p.rate as f64);
            }
        }
    }
    Ok(fidelity::measure(&x, &y, p.rate))
}

/// `samples` (interleaved stereo float at `rate`) through FFmpeg's `filter`, as the engine runs
/// the DSP chain.
fn through_ffmpeg(samples: &[f32], rate: u32, filter: &str) -> Result<Vec<f32>, String> {
    let rate_s = rate.to_string();
    let mut child = command(tool("ffmpeg"))
        .args(["-nostdin", "-hide_banner", "-v", "error", "-f", "f32le", "-ar", &rate_s, "-ac", "2", "-i", "pipe:0"])
        .args(["-af", filter, "-ac", "2", "-ar", &rate_s, "-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg could not start ({e})"))?;
    let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut stdin = child.stdin.take().ok_or("FFmpeg could not start")?;
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
    let mut out = vec![];
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_end(&mut out);
    }
    let mut err = String::new();
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_string(&mut err);
    }
    let _ = writer.join();
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() || out.len() < 8 {
        let why = err.lines().next().unwrap_or("").trim().to_string();
        return Err(if why.is_empty() { "FFmpeg refused the DSP chain".into() } else { format!("FFmpeg refused the DSP chain ({why})") });
    }
    Ok(out.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}
