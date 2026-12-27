//! Android 1.15: a song of a phone's Home (the 3 × 3 jackets, and the songs played last in the
//! other layouts) plays, and then songs of the whole library that go with it, chosen at that
//! moment (`realhires::songslike`).  The user's ask of 2026-12-27: "When pressing 3x3, it should
//! not only play songs on 3x3, it should play songs based on what user clicked on 3x3, like a
//! sudo playlist if you will, curated when pressed".  Up Next shows them, and "Playing from" says
//! "Songs like" and the song's title (`QUEUE`).

use realhires::musiclib::Track;
use realhires::songslike::songs_like;

use crate::player::Player;

/// The queue's name before the song's title, as it is kept; `shown_queue_name()` translates it.
pub(crate) const QUEUE: &str = "Songs like: ";

impl Player {
    pub(crate) fn play_songs_like(&mut self, path: &str) {
        let Some(song) = self.lib.track(path).cloned() else { return };
        if self.is_audiobook(&song) {
            // (what goes with a chapter is the rest of its book)
            let (list, name) = match self.lib.album_of(path) {
                Some(a) => (a.tracks.iter().map(|t| t.path.clone()).collect(), a.title.clone()),
                None => (vec![path.to_string()], song.display_title()),
            };
            return self.play_list(list, Some(path), &name);
        }
        let w = self.weigher_of(path);
        // (never an audiobook, nor what Leave out instrumental songs leaves out)
        let music = self.mix_tracks();
        let tracks = music.as_deref().map(Vec::as_slice).unwrap_or(&self.lib.tracks);
        let songs: Vec<&Track> = tracks.iter().filter(|t| !self.state.is_disliked(&t.path)).collect();
        let mut list = vec![path.to_string()];
        list.extend(songs_like(&song, &songs, &w, &self.moods.map, self.seed));
        if self.state.shuffle == "library" {
            // it would play the whole library in place of this list; the other modes are about the
            // song as well (the same genre, artist or album), and stay
            self.state.shuffle = "songs".into();
            self.state_dirty = true;
        }
        self.play_list(list, Some(path), &format!("{QUEUE}{}", song.display_title()));
    }
}
