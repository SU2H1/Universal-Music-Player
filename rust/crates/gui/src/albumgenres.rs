//! 2.65 (the user's asks of 2026-12-28, "is it possible to add genre data for albums from wiki?",
//! "if Album has multiple genre, add them but no duplicates. Add some guardrail for that. Maybe
//! only add genres that are on song map?" and "check for duplicates btw, add option for on or
//! off"): the genres albums have on Wikipedia, in the library shown.
//!
//! `webinfo.rs`'s worker finds them with the albums' descriptions (the pages opened first, then
//! every album in the background) and keeps them in the store.  Here they are given to the
//! songs before the library is grouped (`with_wiki_genres()`: `wikigenres::apply()`, which
//! leaves out what the Song Map does not have and what a song has already), so that every page,
//! the Song Map and the mixes go by them (`Track::genre_field()`).  Those found later are given
//! in `wiki_genres_tick()`: at once on the album's page, and while the background run goes on
//! only now and then, since the library is grouped again for it.  The files are never written:
//! a genre renamed or merged that only Wikipedia names gets its name in the app
//! (`PlayerState::genre_names`).
//!
//! Settings → Library → "Add the genres albums have on Wikipedia" turns it off, as turning off
//! the information from the internet does.  The songs of another computer's library come with
//! the genres that computer gives them.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use realhires::genremap;
use realhires::musiclib::{self, Track};
use realhires::pyunicode::casefold;
use realhires::stats::Play;
use realhires::webinfo::{self as wi, InfoStore};
use realhires::wikigenres::{self, Named, Renamed};

use crate::player::{Page, Player};

/// While albums are looked up in the background, the library is grouped again for the genres
/// found at most this often, and never takes more than this share of the time.
const EVERY: Duration = Duration::from_secs(60);
const SHARE: u32 = 200;
/// ... and otherwise.
const SOON: Duration = Duration::from_secs(1);

/// What albums' articles name as their genres, and how far the library shown has it.
#[derive(Default)]
pub(crate) struct AlbumGenres {
    /// what the articles name, by `webinfo::genres_key()`; None: the store was not asked yet
    known: Option<HashMap<String, Vec<Named>>>,
    /// whether the library shown has them, and the state of the genre map they were taken from
    on: bool,
    map: u64,
    /// the albums whose genres were found since
    new: HashSet<String>,
    /// when the library was grouped again for them last, and how long it took
    last: Option<(Instant, Duration)>,
}

impl AlbumGenres {
    /// The worker found the genres of an album.
    pub(crate) fn found(&mut self, key: String, names: Vec<Named>) {
        if let Some(known) = &mut self.known {
            known.insert(key.clone(), names);
            self.new.insert(key);
        }
    }

    /// Give the songs the genres their albums have on Wikipedia (`on`), or take them away;
    /// `names`: what the user called some of them.  Whether any song's changed.
    pub(crate) fn give(&mut self, tracks: &mut [Track], names: &Renamed, on: bool) -> bool {
        self.on = on;
        self.map = genremap::user_generation();
        self.new.clear();
        let none = HashMap::new();
        let found = if on {
            self.known.get_or_insert_with(|| InfoStore::open(None).map(|s| s.album_genres()).unwrap_or_default())
        } else {
            &none
        };
        wikigenres::apply(tracks, found, names)
    }
}

/// Whether albums get the genres they have on Wikipedia: the setting, with the information
/// from the internet it is looked up with (in the tests only with a fake server).
pub(crate) fn turned_on(cfg: &realhires::settings::Settings) -> bool {
    crate::webinfo::turned_on(cfg) && cfg.wiki_genres
}

impl Player {
    pub(crate) fn wiki_genres_on(&self) -> bool {
        turned_on(&self.scanner.cfg)
    }

    /// The songs of this computer's library with the genres their albums have on Wikipedia,
    /// before they are grouped.
    pub(crate) fn with_wiki_genres(&mut self, mut tracks: Vec<Track>) -> Vec<Track> {
        if !self.connlib.is_connected() {
            let on = self.wiki_genres_on();
            self.album_genres.give(&mut tracks, &self.state.genre_names, on);
        }
        tracks
    }

    /// Every frame: genres found, the setting turned on or off, or the genre map changed: the
    /// library shown follows.
    pub(crate) fn wiki_genres_tick(&mut self) {
        let on = self.wiki_genres_on();
        let turned = on != self.album_genres.on;
        if !turned && self.album_genres.new.is_empty() && !(on && self.album_genres.map != genremap::user_generation()) {
            return;
        }
        // (an update that runs gives them itself; a drag goes by the lists as they are)
        if self.connlib.is_connected() || self.reading_library() || self.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if !turned && !self.album_shown_is_new() {
            if let Some((at, took)) = self.album_genres.last {
                let wait = if self.webinfo_progress().is_some() { EVERY.max(took * SHARE) } else { SOON };
                if at.elapsed() < wait {
                    self.ctx.request_repaint_after(wait - at.elapsed());
                    return;
                }
            }
        }
        let start = Instant::now();
        let mut tracks = self.lib.tracks.clone();
        if self.album_genres.give(&mut tracks, &self.state.genre_names, on) {
            self.regroup_with(tracks);
            self.history_gen += 1; // (Your Stats counts the plays' genres again)
        }
        self.album_genres.last = Some((Instant::now(), start.elapsed()));
    }

    /// Whether the genres of the album whose page is shown were just found.
    fn album_shown_is_new(&self) -> bool {
        let Page::Album(key) = &self.page else { return false };
        let first = self.lib.albums.iter().find(|a| a.key == *key).and_then(|a| a.tracks.first());
        first.is_some_and(|t| self.album_genres.new.contains(&wi::genres_key(&t.album_by(), &t.album)))
    }

    /// The plays of a time, each with the genres its song has now: a play is kept with those of
    /// the file.
    pub(crate) fn plays_with_genres(&self, since: f64, until: Option<f64>) -> Vec<Play> {
        let mut plays = self.history.as_ref().map(|h| h.plays(since, until)).unwrap_or_default();
        for p in &mut plays {
            if let Some(t) = self.lib.track(&p.path).filter(|t| !t.wiki_genre.is_empty() && (p.genre.trim().is_empty() || p.genre == t.genre)) {
                p.genre = t.genre_field().into_owned();
            }
        }
        plays
    }

    /// Genres (`from`, as the pages show them) are called `to` from now on: those that only
    /// Wikipedia names follow in the app, as the songs' tags do in their files.  Whether any
    /// song shown has one of them from Wikipedia.
    pub(crate) fn wiki_genres_renamed(&mut self, from: &[String], to: &str) -> bool {
        if self.connlib.is_connected() {
            return false;
        }
        let before = self.state.genre_names.clone();
        for name in from {
            wikigenres::rename(&mut self.state.genre_names, name, to);
        }
        if self.state.genre_names != before {
            self.save_state();
        }
        let old: HashSet<String> = from.iter().map(|n| wikigenres::loose(n)).collect();
        let has = |t: &Track| musiclib::split_genres(&t.wiki_genre, &self.lib.known_genres).iter().any(|g| old.contains(&wikigenres::loose(g)));
        self.lib.tracks.iter().any(|t| !t.wiki_genre.is_empty() && has(t))
    }

    /// Rename… and Merge… of genres no file has to be written for: Wikipedia's alone.
    pub(crate) fn wiki_genres_only(&mut self, from: &[String], to: &str) -> bool {
        if !self.wiki_genres_renamed(from, to) {
            return false;
        }
        self.regroup_library();
        self.history_gen += 1;
        let named = |n: &str| from.iter().any(|f| casefold(f.trim()) == casefold(n.trim()));
        for page in std::iter::once(&mut self.page).chain(&mut self.back).chain(&mut self.forward) {
            if matches!(page, Page::Group("genres", n) if named(n)) {
                *page = Page::Group("genres", to.to_string());
            }
        }
        self.done_selecting();
        true
    }
}

#[cfg(test)]
mod tests {
    //! The genres of an album's article, against the fake services of `webinfo232.rs`: added to
    //! those of its songs' files, each once however it is written and only those of the Song Map;
    //! on every page, in Your Stats, after a restart; the setting; renaming and merging.
    use realhires::i18n;
    use realhires::musiclib::Track;

    use crate::player::{ConfirmAction, Page, Player};
    use crate::webinfo232::*;

    fn fields(p: &Player) -> Vec<(String, String)> {
        let mut v: Vec<_> = p.lib.tracks.iter().map(|t| (t.title.clone(), t.genre_field().into_owned())).collect();
        v.sort();
        v
    }

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn genres(p: &Player) -> Vec<(String, usize)> {
        p.lib.groups("genres").iter().map(|g| (g.name.clone(), g.tracks.len())).collect()
    }

    fn counted(v: &[(&str, usize)]) -> Vec<(String, usize)> {
        v.iter().map(|(a, n)| (a.to_string(), *n)).collect()
    }

    #[test]
    fn albums_have_the_genres_of_their_articles_265() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-albumgenres-{}", std::process::id()));
        isolate(&tmp);
        let fake = fake_services();
        let _server = Server;
        std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
        // hip hop is in a song's file, jazz rap is named twice, "electronic" is not on the Song Map
        let infobox = "{{Infobox album\n| name = Night Drive\n| genre = {{hlist|[[Hip-hop music|Hip-hop]]|[[Jazz rap]]|\
                       [[Electronic music|electronic]]|[[Soul music|soul]]<ref>{{cite web|title=x}}</ref>|[[jazz-rap]]}}\n}}";
        fake.wikitext.lock().unwrap().insert("Night Drive (album)", infobox.into());
        let seen = |fake: &crate::webinfo232::Fake| fake.seen.lock().unwrap().iter().map(|(x, _)| x.clone()).collect::<Vec<_>>();
        let ctx = egui::Context::default();
        let songs = [
            ("Neon", "The Example Band", "Night Drive", "2024"),
            ("Rain", "The Example Band", "Night Drive", "2024"),
            ("Hornpipe", "Lone Fiddler", "Quiet Hours", "2010"),
        ];
        let own = pairs(&[("Hornpipe", "Folk"), ("Neon", "hip hop"), ("Rain", "")]);
        let own_genres = counted(&[("Folk", 1), ("hip hop", 1), ("Unknown Genre", 1)]);
        let set = |p: &mut Player, change: &dyn Fn(&mut realhires::settings::Settings)| {
            change(p.settings_draft());
            p.settings_changed();
            let want = p.settings_draft().clone();
            run_until(&ctx, p, "the setting", |p| p.scanner.cfg == want);
        };

        // the setting off: the albums are looked up, but not their genres
        let mut p = player_with(&ctx, &tmp, &songs, "", |cfg| cfg.wiki_genres = false);
        run_until(&ctx, &mut p, "the background run", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
        assert!(seen(&fake).iter().any(|x| x.starts_with("/enwiki/")) && !seen(&fake).iter().any(|x| x.contains("revisions")));
        assert_eq!((fields(&p), genres(&p)), (own.clone(), own_genres.clone()));
        assert!(p.history.as_ref().unwrap().add_play(&p.lib.tracks.iter().find(|t| t.title == "Neon").unwrap().clone(), 1_700_000_000.0, 20.0));

        // on: every song of the album gets those it lacks, each once, as the library writes them
        let before = seen(&fake).len();
        set(&mut p, &|cfg| cfg.wiki_genres = true);
        let all = pairs(&[("Hornpipe", "Folk"), ("Neon", "hip hop, Jazz Rap, Soul"), ("Rain", "hip hop, Jazz Rap, Soul")]);
        run_until(&ctx, &mut p, "the genres", |p| fields(p) == all);
        run_until(&ctx, &mut p, "the end of the run", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
        let asked = seen(&fake)[before..].to_vec();
        assert_eq!(asked.iter().filter(|x| x.contains("Night+Drive")).count(), 1, "only its article, known already: {asked:?}");
        assert_eq!(genres(&p), counted(&[("Folk", 1), ("hip hop", 2), ("Jazz Rap", 2), ("Soul", 2)]));
        let tags = |p: &Player| p.lib.tracks.iter().map(|t| (t.title.clone(), t.genre.clone())).collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(tags(&p).into_iter().collect::<Vec<_>>(), own, "what the files say stays apart");
        assert_eq!(p.plays_with_genres(0.0, None)[0].genre, "hip hop, Jazz Rap, Soul", "a play kept before");

        // on the album's page each is a link to its page, once
        let night = album_key(&p, "Night Drive");
        p.go(Page::Album(night));
        let (texts, _) = settle(&ctx, &mut p, 3);
        for (genre, n) in [("hip hop", 1), ("Jazz Rap", 1), ("Soul", 1), ("Electronic", 0)] {
            assert_eq!(texts.iter().filter(|(t, _)| t.eq_ignore_ascii_case(genre)).count(), n, "{genre}: {texts:?}");
        }
        p.go(Page::Group("genres", "Jazz Rap".into()));
        let (texts, _) = settle(&ctx, &mut p, 3);
        assert!(["Neon", "Rain"].iter().all(|s| texts.iter().any(|(t, _)| t == s)), "{texts:?}");

        // after a restart they are there from the start, and nothing is asked
        let (cfg, asked) = (p.scanner.cfg.clone(), seen(&fake).len());
        drop(p);
        assert_eq!(fields(&Player::new(&ctx, cfg.clone(), vec![])), all, "before the first frame");
        let mut p = restart(&ctx, songs.len(), cfg);
        run_until(&ctx, &mut p, "the store's answers", |p| p.webinfo_idle());
        assert_eq!((fields(&p), seen(&fake).len()), (all.clone(), asked));

        // off and on again, and with the information from the internet off
        set(&mut p, &|cfg| cfg.wiki_genres = false);
        run_until(&ctx, &mut p, "off", |p| fields(p) == own);
        assert_eq!(genres(&p), own_genres);
        set(&mut p, &|cfg| cfg.wiki_genres = true);
        run_until(&ctx, &mut p, "on", |p| fields(p) == all);
        set(&mut p, &|cfg| cfg.online_info = false);
        run_until(&ctx, &mut p, "the internet off", |p| fields(p) == own);
        set(&mut p, &|cfg| cfg.online_info = true);
        run_until(&ctx, &mut p, "the internet on", |p| fields(p) == all);
        assert_eq!(seen(&fake).len(), asked, "kept");

        // a genre only Wikipedia names is renamed in the app: no file is asked about
        let stamp = |p: &Player| p.lib.tracks.iter().map(|t: &Track| (t.path.clone(), t.mtime_ns)).collect::<Vec<_>>();
        let files = stamp(&p);
        p.go(Page::Group("genres", "Soul".into()));
        p.retag_group("genres", &["Soul".into()], "Warm", false).unwrap();
        assert!(p.confirm.is_none() && p.page == Page::Group("genres", "Warm".into()));
        assert_eq!(p.retag_group("genres", &["Warm".into()], "Warm", false).is_err(), true, "the name it has");
        p.retag_group("genres", &["Jazz Rap".into()], "hip hop", true).unwrap();
        assert!(p.confirm.is_none());
        assert_eq!(genres(&p), counted(&[("Folk", 1), ("hip hop", 2), ("Warm", 2)]));
        settle(&ctx, &mut p, 3);

        // one that is in a file too: the file is asked about, and the other song follows
        p.retag_group("genres", &["hip hop".into()], "Rap Mix", false).unwrap();
        match &p.confirm {
            Some(ConfirmAction::RetagGroup { paths, .. }) => assert_eq!(paths.len(), 1, "{paths:?}"),
            other => panic!("{:?}", other.is_some()),
        }
        let yes = p.confirm.take().unwrap();
        p.confirmed(yes);
        let renamed = pairs(&[("Hornpipe", "Folk"), ("Neon", "Rap Mix, Warm"), ("Rain", "Rap Mix, Warm")]);
        run_until(&ctx, &mut p, "the file written", |p| p.tag_job.as_ref().is_some_and(|j| j.done()) && !p.library_updating() && fields(p) == renamed);
        assert_eq!(tags(&p)["Neon"], "Rap Mix");
        assert_eq!(tags(&p)["Rain"], "", "nothing from Wikipedia is written");
        assert_eq!(stamp(&p).iter().filter(|x| !files.contains(x)).count(), 1, "one file");

        // the names are kept
        p.save_state();
        let cfg = p.scanner.cfg.clone();
        drop(p);
        assert_eq!(fields(&Player::new(&ctx, cfg, vec![])), renamed);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.65.2 (the user's question of 2026-12-28, "will it automatically run after update?", with a
    /// log of nothing but composers): after the update the albums whose article is known get their
    /// genres first, from Wikipedia alone; then the other albums, the artists, and the composers.
    #[test]
    fn albums_are_looked_up_before_artists_and_composers_2652() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-albumsfirst-{}", std::process::id()));
        isolate(&tmp);
        let fake = fake_services();
        let _server = Server;
        std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
        fake.wikitext.lock().unwrap().insert("Night Drive (album)", "{{Infobox album\n| genre = [[Soul music|Soul]]\n}}".into());
        let ctx = egui::Context::default();
        // the version before: the album is described, its genres were not asked for
        let songs = [
            ("Neon", "The Example Band", "Night Drive", "2024"),
            ("Hornpipe", "Lone Fiddler", "Quiet Hours", "2010"),
            ("Lanterns", "Lone Fiddler", "Quiet Hours", "2010"),
        ];
        let mut p = player_with(&ctx, &tmp, &songs[..1], "", |cfg| cfg.wiki_genres = false);
        run_until(&ctx, &mut p, "the run of the version before", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
        drop(p);

        // the update, with more songs in the library
        let before = fake.seen.lock().unwrap().len();
        let mut p = player_with(&ctx, &tmp, &songs, "", |_| {});
        run_until(&ctx, &mut p, "the run", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
        run_until(&ctx, &mut p, "the genres", |p| fields(p).contains(&("Neon".into(), "hip hop, Soul".into())));
        let seen: Vec<String> = fake.seen.lock().unwrap()[before..].iter().map(|(x, _)| x.clone()).collect();
        let at = |what: &str| seen.iter().position(|x| x.contains(what)).unwrap_or_else(|| panic!("{what}: {seen:?}"));
        assert_eq!(at("revisions"), 0, "the known article first: {seen:?}");
        assert!(at("/ws/2/release-group/rg2?") < at("/ws/2/artist/a2?"), "the album before its artist: {seen:?}");
        assert!(at("/ws/2/artist/a2?") < at("/ws/2/work?"), "the composers last: {seen:?}");
        // each composer of a list on their own
        assert!(!seen.iter().any(|x| x.contains("Cleo+Marsh%2C")) && at("Cleo+Marsh") != at("Dan+Field"), "{seen:?}");
        assert_eq!(p.lib.composers.iter().filter(|g| ["Cleo Marsh", "Dan Field"].contains(&g.name.as_str())).count(), 2);
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
