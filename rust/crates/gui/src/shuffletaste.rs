//! What shuffle knows about the listener (2.39, the user's ask of 2026-12-22 to make it like
//! YouTube Music's algorithm): `Player::weigher()` gathers it for `realhires::taste` when a list
//! is played or shuffle is turned on (the songs' traits, the ranks the Moods pages use, when
//! each song was played last and this sitting's songs), and `shuffle_adapts()` weighs the songs
//! to come again after each song heard or skipped, and after a like or a dislike.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use realhires::playqueue::RECENT_MAX;
use realhires::recommend::{self, Known};
use realhires::stats::Play;
use realhires::taste::{self, Session, Together, Traits, Weigher};

use crate::player::Player;

/// The ranks are worked out from the whole history at most this often while songs are played;
/// what was heard since then counts through the sitting.
const RANKS_LAST: Duration = Duration::from_secs(15 * 60);
/// how far back the plays of the sitting are looked for
const SITTING_SECONDS: f64 = 12.0 * 3600.0;

/// What does not change from song to song.
pub struct Ranks {
    /// (library, moods, genre map, likes) it was made for, and when
    key: (u64, u64, u64, u64),
    made: Instant,
    traits: Arc<Traits>,
    together: Arc<Together>,
    taste: Arc<HashMap<String, f64>>,
    last_played: Arc<HashMap<String, f64>>,
}

impl Player {
    fn all_plays(&self, since: f64) -> Vec<Play> {
        self.history.as_ref().map(|h| h.plays(since, None)).unwrap_or_default()
    }

    fn ranks(&mut self, now: f64) {
        let key = (self.lib.gen, self.moods_key(), realhires::genremap::generation(), self.likes_gen);
        let old = self.shuffle_ranks.take();
        if let Some(r) = old {
            if r.key == key && r.made.elapsed() < RANKS_LAST {
                self.shuffle_ranks = Some(r);
                return;
            }
            // the traits stay while only the likes or the history changed
            if (r.key.0, r.key.1, r.key.2) == (key.0, key.1, key.2) {
                self.shuffle_ranks = Some(self.ranks_with(key, now, r.traits));
                return;
            }
        }
        let traits = Arc::new(Traits::new(&self.lib.tracks, &self.moods.map, &self.lib.known_genres));
        self.shuffle_ranks = Some(self.ranks_with(key, now, traits));
    }

    fn ranks_with(&self, key: (u64, u64, u64, u64), now: f64, traits: Arc<Traits>) -> Ranks {
        let plays = self.all_plays(0.0);
        let known = Known {
            tracks: &self.lib.tracks,
            plays: &plays,
            liked: &self.state.liked,
            disliked: &self.state.disliked,
            moods: &self.moods.map,
        };
        let taste = Arc::new(recommend::taste_scores(&known, now));
        let last_played = Arc::new(plays.iter().map(|p| (p.path.clone(), p.started)).collect());
        let together = Arc::new(Together::new(&traits, &plays));
        Ranks { key, made: Instant::now(), traits, together, taste, last_played }
    }

    /// What shuffle draws its order with now; `said`: a song the user said something about just
    /// now, and what (`taste::reaction()`'s -1..1): started the shuffle from it, liked it, ...
    pub(crate) fn weigher(&mut self, said: Option<(&str, f64)>) -> Arc<Weigher> {
        let now = crate::foryou::now();
        self.ranks(now);
        let plays = self.all_plays(now - SITTING_SECONDS);
        let mut heard: Vec<(String, f64)> = taste::sitting(&plays, now)
            .iter()
            .map(|p| (p.path.clone(), taste::reaction(p, self.state.is_liked(&p.path), self.state.is_disliked(&p.path))))
            .collect();
        heard.extend(said.map(|(p, r)| (p.to_string(), r)));
        let r = self.shuffle_ranks.as_ref().unwrap();
        // the songs played since the ranks were made
        let mut last_played = r.last_played.clone();
        if plays.iter().any(|p| last_played.get(&p.path) != Some(&p.started)) {
            let m = Arc::make_mut(&mut last_played);
            m.extend(plays.iter().map(|p| (p.path.clone(), p.started)));
        }
        Arc::new(Weigher {
            traits: r.traits.clone(),
            taste: r.taste.clone(),
            last_played,
            session: Session::new(&r.traits, &r.together, &heard),
            now,
        })
    }

    /// A song was heard or skipped, liked or disliked: the songs shuffle still has to play
    /// follow (not the ones the user queued or arranged).
    pub(crate) fn shuffle_adapts(&mut self, said: Option<(&str, f64)>) {
        if self.state.shuffle == "off" || self.queue.is_none() {
            return;
        }
        let w = self.weigher(said);
        if self.queue.as_mut().is_some_and(|q| q.adapt(w)) {
            self.update_next();
        }
    }

    /// The songs played last, newest last, for No repeats within N songs after a start of the
    /// app (the queue remembers them while it runs).
    pub(crate) fn recent_from_history(&self) -> Vec<String> {
        self.history.as_ref().map(|h| h.last_plays(RECENT_MAX)).unwrap_or_default()
    }
}
