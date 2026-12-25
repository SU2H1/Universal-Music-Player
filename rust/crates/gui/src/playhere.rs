//! 2.53: songs a paired copy (the phone) plays on this computer (Play On, core `playthere.rs`):
//! this computer's side of it.
//!
//! The paired server keeps the orders until the window takes them (`play_here_tick()`, every
//! frame and while the window is hidden).  A Load makes a queue of the songs sent (shuffle and
//! repeat are the phone's, which has worked out what follows) and plays it with this computer's
//! own equalizer, DSP chain and ReplayGain; a Next replaces what follows the song that plays.
//! The report says which of the songs plays, so pausing, seeking or skipping here is seen on
//! the phone.  Once something else is played here, the session is over, and the phone plays its
//! songs itself again.
//!
//! The plays are the phone's (it keeps them in its history, or in this library's while it uses
//! that, `connlib`): they are counted here only while the phone is not heard from
//! (`counted_there()`).

use std::time::Duration;

use realhires::playqueue::PlayQueue;
use realhires::playthere::{Doing, Order, Received, Report};
use realhires::upnp;

use crate::player::Player;

/// How long after its last question the phone still counts the plays.
const HEARD: Duration = Duration::from_secs(30);

/// The songs of a paired copy that play here.
pub struct Here {
    session: String,
    /// the last order carried out
    seq: u64,
    /// the songs sent, in order (their numbers and paths), and which of them plays
    list: Vec<(u64, String)>,
    at: usize,
    /// the engine's token of the song that plays
    token: u64,
    /// which queue holds them (`Player::queue_gen`)
    queue: u64,
    /// why the song that plays now could not be played
    trouble: String,
}

impl Player {
    pub(crate) fn play_here_tick(&mut self) {
        let Some(hub) = self.remote.hub.clone() else { return };
        for r in hub.take_play_on() {
            self.play_here_order(r);
        }
        self.play_here_follow();
        if self.play_here.is_some() || hub.report() != Report::default() {
            hub.set_report(self.play_here_report());
        }
    }

    /// The songs that play here are a paired copy's, which counts the plays itself.
    pub(crate) fn counted_there(&self) -> bool {
        self.play_here.is_some() && self.remote.hub.as_ref().and_then(|h| h.heard()).is_some_and(|t| t < HEARD)
    }

    /// The song that plays could not be played: the phone hears why.
    pub(crate) fn play_here_trouble(&mut self, sentence: &str) {
        if let Some(h) = self.play_here.as_mut() {
            h.trouble = sentence.to_string();
        }
    }

    fn play_here_order(&mut self, r: Received) {
        let (session, seq) = (r.request.session.clone(), r.request.seq);
        let load = matches!(r.request.order, Order::Load { .. });
        if !load && self.play_here.as_ref().is_none_or(|h| h.session != session) {
            // (an order of a session that is over; only the volume needs none)
            if let Order::Volume(v) = r.request.order {
                self.volume_from_there(v);
            }
            return;
        }
        let list: Vec<(u64, String)> = r
            .songs
            .into_iter()
            .map(|(id, path, foreign)| {
                if let Some((track, art)) = foreign {
                    upnp::remember_art(&path, &art);
                    self.lib.remote.insert(path.clone(), track);
                }
                (id, path)
            })
            .collect();
        match r.request.order {
            Order::Load { at, paused, .. } => {
                if list.is_empty() {
                    return;
                }
                self.queue_sent(&list, &r.from);
                let first = list[0].1.clone();
                self.fail_streak = 0;
                self.play_path_at(&first, at, paused);
                if self.play_here.as_ref().is_none_or(|h| h.session != session) {
                    realhires::applog::info("Play On", &format!("{} plays its songs on this computer.", r.from));
                }
                let token = self.now.as_ref().map(|n| n.token).unwrap_or(0);
                self.play_here = Some(Here { session, seq, list, at: 0, token, queue: self.queue_gen, trouble: String::new() });
            }
            order => {
                self.play_here_follow(); // (which of its songs plays now)
                let active = self.now.as_ref().is_some_and(|n| n.active);
                let Some(h) = self.play_here.as_mut() else { return };
                h.seq = seq;
                match order {
                    Order::Next { after, .. } if active && h.list[h.at].0 == after => {
                        h.list.truncate(h.at + 1);
                        h.list.extend(list.iter().cloned());
                        if let Some(q) = self.queue.as_mut() {
                            q.clear_upcoming();
                            q.add_to_queue(&list.into_iter().map(|s| s.1).collect::<Vec<_>>());
                        }
                        self.update_next();
                    }
                    Order::Pause if active && !self.engine.is_paused() => self.toggle_play(),
                    Order::Resume if active && self.engine.is_paused() => self.toggle_play(),
                    Order::Seek(s) if active => self.engine.seek(s),
                    Order::Volume(v) => self.volume_from_there(v),
                    Order::Stop => {
                        self.stop_at_end();
                        self.play_here = None;
                    }
                    _ => {}
                }
            }
        }
    }

    /// The phone moved the slider of this computer's volume: a muted one is heard again.
    fn volume_from_there(&mut self, v: f64) {
        self.set_volume(v);
        if self.state.muted && v > 0.0 {
            self.toggle_mute();
        }
    }

    /// A queue of the songs sent: the first is its list, the others follow in their order.
    fn queue_sent(&mut self, list: &[(u64, String)], from: &str) {
        let mut q = PlayQueue::new(self.lib.songs.clone(), vec![list[0].1.clone()], "off", "off", 1);
        q.recent = self.queue.take().map(|old| old.recent).unwrap_or_default();
        q.start(&list[0].1);
        q.add_to_queue(&list[1..].iter().map(|s| s.1.clone()).collect::<Vec<_>>());
        self.queue = Some(q);
        self.queue_gen += 1;
        self.queue_name = from.to_string();
        self.queue_page = None;
    }

    /// Which of the songs sent plays now; the session is over when it is none of them.
    fn play_here_follow(&mut self) {
        let Some(h) = self.play_here.as_mut() else { return };
        let now = self.now.as_ref().filter(|_| self.queue.is_some() && self.queue_gen == h.queue);
        let Some(n) = now else {
            self.play_here = None;
            return;
        };
        if n.token == h.token {
            return;
        }
        let is = |i: usize| h.list.get(i).is_some_and(|s| s.1 == n.path);
        // the next one, this one again, one later on, or one before
        let found = [h.at + 1, h.at].into_iter().chain(h.at + 2..h.list.len()).chain((0..h.at).rev()).find(|i| is(*i));
        match found {
            Some(i) => {
                h.at = i;
                h.token = n.token;
                h.trouble.clear();
            }
            None => self.play_here = None,
        }
    }

    fn play_here_report(&self) -> Report {
        let volume = if self.state.muted { 0.0 } else { self.state.volume };
        let volume_fixed = self.scanner.cfg.bit_perfect;
        let Some(h) = &self.play_here else { return Report { volume, volume_fixed, ..Default::default() } };
        let doing = match &self.now {
            Some(n) if !n.active => Doing::Ended,
            _ if self.engine.is_paused() => Doing::Paused,
            _ => Doing::Playing,
        };
        Report {
            session: h.session.clone(),
            seq: h.seq,
            doing,
            id: h.list[h.at].0,
            position: self.engine.position().unwrap_or(0.0),
            trouble: h.trouble.clone(),
            volume,
            volume_fixed,
        }
    }
}
