//! 2.32: artist photos and album and artist descriptions on the album and artist pages (the
//! user's asks of 2026-12-13: the album page "like this" reference, the artist page "the same
//! but the picture should be the latest album photo for now", then "use Wikipedia API or
//! MusicBrainz to have artist photo … also … concise info regarding album", "Add concise
//! description for artist as well" and "Allow user to choose artist photo").
//!
//! `realhires::webinfo` finds them; here one worker thread (started at the first page that
//! asks) answers the pages' asks newest first: from the store in library.sqlite when the page
//! was looked up before, else from MusicBrainz and Wikipedia, and posts the answers, which
//! `webinfo_tick()` takes every frame (a photo becomes a texture).  A failed lookup (no
//! network) is asked again after `RETRY_AFTER`.  Nothing is asked while Settings → Library →
//! "Artist photos and album information from the internet" is off, and in the tests only of
//! the fake server in `$REALHIRES_WEBINFO`.
//!
//! The pages: the header of an album or artist page stands on the colour of its picture,
//! fading into the page's background (`paint_backdrop()`, `jacketcolour::backdrop()`); the
//! album and artist pages show the description under their buttons, `ABOUT_ROWS` lines with
//! Read more, and a link to the article; the artist page shows the photo, round, with its
//! credit on hover and its page on Commons on a click, else the cover of the artist's latest
//! album, which opens that album.  A photo the user chose (the picture's right-click menu or
//! the page's "…") comes before both, also while the lookups are off.
//!
//! 2.33 (the user's ask of 2026-12-14, "Can't do it in parallel when scanning library?", then
//! "Yes please" to looking them up in the background): after each library update
//! (`webinfo_background()`, from `after_library_update()`) every album and artist (and album
//! artist) is queued for the same worker, behind the pages' asks: those the store knows are
//! passed over (`Queue::unchecked`), the others are looked up one at a time and kept
//! (`Queue::todo`), so their pages are ready when they are opened.  Nothing of it is drawn
//! or turned into textures; the run is a row of the background jobs area (`JobKind::WebInfo`),
//! whose × stops it until the next update, as turning the setting off does.  `MAX_FAILS`
//! failures in a row (no network) end the run, and the next update tries the rest again.
//!
//! 2.61 (the user's asks of 2026-12-27, "you should be able to pick whether jacket image or wiki
//! image", "default should be wiki image, no wiki image fall back is jacket image" and
//! "Composer page should also be like artist page"): the cards of Artists, Album Artists and
//! Composers show the photos too, and `person_picture()` decides for every place that shows an
//! artist or composer, whose key `person()` makes.  What it shows is chosen per page
//! (`page_picture_button()`, beside Select) and per artist (`picture_menu()`).  A composer who
//! is an artist of the library is looked up, and kept, as that artist; the others through their
//! songs (`webinfo::composer_info()`).  Because a page of cards asks for dozens at once, the
//! store is read by a thread of its own (`read_store()`), so no card waits behind a lookup, and
//! the photos least recently shown leave the memory (`MAX_PHOTOS`).
//!
//! 2.65.2 (the user's question of 2026-12-28, "The wiki genre thing, will it automatically run
//! after update?", with a log of nothing but composers): the background run looks the albums up
//! first, then the artists, then the composers, who are many and take several requests each.
//! Before all of them come the albums whose article is known from an earlier version and only
//! lack its genres (`Queue::quick`): Wikipedia alone is asked for those, which takes a moment.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Ui};
use realhires::musicbrainz::MusicBrainzClient;
use realhires::musiclib::Album;
use realhires::playerstate::{artist_name_key, PICTURE_COVER, PICTURE_PHOTO};
use realhires::samename;
use realhires::tr;
use realhires::webinfo::{self as wi, Entry, InfoStore, Sources, WebError};
use realhires::wikigenres::Named;

use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::{cover, is_folder_group, Page, Player};

/// A lookup that failed (no network, a busy service) is asked again after this long.
pub const RETRY_AFTER: Duration = Duration::from_secs(600);
/// The asks waiting at most; the oldest are dropped (and asked again when their page is shown).
/// (2.61: more than the cards of any screen, 32 before)
const MAX_JOBS: usize = 256;
/// 2.61: the photos kept as textures (0.9 MB each); those shown now stay in any case.
const MAX_PHOTOS: usize = 160;
/// The widest an album's description is drawn.
pub const ABOUT_W: f32 = 640.0;
/// The lines of a description shown before More.
pub const ABOUT_ROWS: usize = 3;
/// The picture of an album or artist page (points).
pub const PICTURE: f32 = 220.0;
/// 2.33: the background run ends after this many failed lookups in a row (no network, a
/// service that is down); the next library update tries the rest again.
pub const MAX_FAILS: usize = 3;

#[derive(Clone, Debug)]
enum Job {
    /// (`genres`, 2.65: what its genres are kept as, `webinfo::genres_key()`; None: not asked for)
    Album { key: String, title: String, artist: String, langs: Vec<&'static str>, server: String, genres: Option<String> },
    /// An artist, found through the titles of its albums, or (2.61) a composer, through those of
    /// its songs (`titles`); `kind`: `webinfo::ARTIST` or `COMPOSER`.
    /// (`again`, 2.42: looked up although the store knows it, `artist_again()`; `namesake`, 2.62:
    /// one of two artists with the same name, `samename.rs`, whom the name alone would not find,
    /// and `songs`, (title, album), what finds that artist beside the albums, `wi::find_artist()`)
    Person {
        kind: &'static str,
        key: String,
        name: String,
        titles: Vec<String>,
        namesake: bool,
        songs: Vec<(String, String)>,
        langs: Vec<&'static str>,
        server: String,
        again: bool,
    },
}

/// What was asked: its kind (`webinfo::ALBUM`, `ARTIST`, `COMPOSER`) and its key.
type Id = (&'static str, String);

impl Job {
    fn id(&self) -> Id {
        match self {
            Job::Album { key, .. } => (wi::ALBUM, key.clone()),
            Job::Person { kind, key, .. } => (*kind, key.clone()),
        }
    }

    fn is(&self, id: &Id) -> bool {
        match self {
            Job::Album { key, .. } => id.0 == wi::ALBUM && *key == id.1,
            Job::Person { kind, key, .. } => id.0 == *kind && *key == id.1,
        }
    }
}

/// A photo as a texture is made of it, and its colour.
type Decoded = (egui::ColorImage, Option<[u8; 3]>);

/// 2.65: what an album's genres are kept as, and the genres.
type Genres = (String, Vec<Named>);

enum Answer {
    Album(String, Option<Entry>),
    Person(Id, Option<(Entry, Option<Decoded>)>),
    /// 2.65: the genres an album's article names (`wikigenres.rs`), by `webinfo::genres_key()`
    Genres(Genres),
    /// 2.61: not in the store: it is looked up next
    Looking(Id),
    Failed(Id),
    /// Android 1.3.0: not in the store, and the internet may not be used now (`netpolicy.rs`)
    Waiting(Id),
}

/// What an artist page shows of what was found: the photo's texture and colour (when there is
/// a photo) and the entry (the description, the photo's credit).
pub(crate) struct ArtistShown {
    pub tex: Option<egui::TextureHandle>,
    pub colour: Option<[u8; 3]>,
    pub entry: Entry,
    /// 2.61: what it was asked as, and the frame it was last shown in
    kind: &'static str,
    used: u64,
}

/// 2.61: the picture of an artist or composer (`person_picture()`).
pub(crate) enum Picture {
    /// the photo the user chose for them, and its colour
    Chosen(egui::TextureHandle, Option<[u8; 3]>),
    /// their photo from the internet, its colour, its page on Commons and its credit
    Photo { tex: egui::TextureHandle, colour: Option<[u8; 3]>, page: String, credit: String },
    /// the store is being asked for the photo (a moment)
    Wait,
    /// their album covers: chosen, or there is no photo (yet)
    Covers,
}

/// 2.61: whether a group is a person with a picture of its own: an artist, an album artist or a
/// composer (not the songs without one).
pub(crate) fn is_person(kind: &str, name: &str) -> bool {
    has_pictures(kind) && !is_folder_group(kind, name)
}

/// 2.61: whether a page's cards are of people, so that its title row has the button that chooses
/// their pictures (`page_picture_button()`).
pub(crate) fn has_pictures(kind: &str) -> bool {
    matches!(kind, "artists" | "album_artists" | "composers")
}

/// 2.61: the page whose choice of pictures a group follows (`playerstate::PICTURE_PAGES`): the
/// album artists follow the artists, who are mostly the same people.
fn picture_page(kind: &str) -> &'static str {
    if kind == "composers" {
        "composers"
    } else {
        "artists"
    }
}

/// 2.61: the composers of the library, worked out once per library (`gen`), by
/// `artist_name_key()`: their groups on the Composers page, and for those who are artists (album
/// artists) of the library the page and the group of the artist.
#[derive(Default)]
struct Composers {
    gen: u64,
    groups: HashMap<String, usize>,
    artists: HashMap<String, (&'static str, usize)>,
}

/// What the worker has to do: the pages' asks, and (2.33) the background run's.
#[derive(Default)]
struct Queue {
    /// the pages' asks to answer from the store, newest first (the page shown now)
    page: Vec<Job>,
    /// 2.61: ... and those it does not know, to look up, newest first
    look: Vec<Job>,
    /// the background run's albums and artists not checked against the store yet
    unchecked: VecDeque<Job>,
    /// ... and those the store does not know, to look up, in order
    todo: VecDeque<Job>,
    /// 2.65.2: ... after the albums whose article it knows, which only lack its genres
    quick: VecDeque<Job>,
    /// the background run's lookups done, and in all (0: no run, or nothing to look up)
    done: usize,
    total: usize,
    /// the background run (a new one or a stop counts on, so what was running then is not
    /// counted in the next)
    run: u64,
    quit: bool,
    /// Android 1.3.0: the internet may not be used now (Settings → Library → Download from the
    /// internet): the store still answers, lookups wait
    offline: bool,
}

impl Queue {
    fn background_idle(&self) -> bool {
        self.unchecked.is_empty() && self.quick.is_empty() && self.todo.is_empty()
    }

    fn end_background(&mut self) {
        self.unchecked.clear();
        self.quick.clear();
        self.todo.clear();
        self.done = 0;
        self.total = 0;
        self.run += 1;
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

#[derive(Default)]
pub(crate) struct WebInfo {
    jobs: Option<Shared>,
    rx: Option<Receiver<Answer>>,
    stop: Arc<AtomicBool>,
    /// album key (`webinfo::album_key()`) -> its description, None when there is none
    pub albums: HashMap<String, Option<Entry>>,
    /// artist key (`webinfo::artist_key()`) -> what was found, None when nothing was
    pub artists: HashMap<String, Option<ArtistShown>>,
    /// the photos the user chose (`webinfo::chosen_path()`), None when there is none
    pub chosen: HashMap<PathBuf, Option<(egui::TextureHandle, Option<[u8; 3]>)>>,
    /// the folder of the photos
    dir: Option<PathBuf>,
    asked: HashSet<Id>,
    failed: HashMap<Id, Instant>,
    /// 2.61: the asks the store could not answer, which are being looked up
    looking: HashSet<Id>,
    /// the albums and artists whose whole description is shown (Read more)
    pub expanded: HashSet<String>,
    /// where the last page drew its description, More, the article's link and the picture (tests)
    pub about_rect: Option<Rect>,
    pub more_rect: Option<Rect>,
    pub source_rect: Option<Rect>,
    pub picture_rect: Option<Rect>,
    pub menu_rect: Option<Rect>,
    /// 2.61: where the page of cards drew the button that chooses its pictures (tests)
    pub page_button: Option<Rect>,
    /// the requests sent (tests)
    pub answers: usize,
    /// the artist whose photo is being chosen in the app's own file window (Android)
    pub photo_for: Option<String>,
    /// 2.33: a background run was started (and not stopped)
    background: bool,
    /// 2.33: the asks put first last (the page shown, or its cards), and those of this frame
    front: Vec<Id>,
    wanted: Vec<Id>,
    /// 2.61: the frames counted, for the photos shown last
    frame: u64,
    /// 2.61: the library's composers by name (`webinfo_composers()`)
    composers: Composers,
    /// Android 1.3.0: whether the internet may be used (as the worker was told last), and the
    /// asks that wait for it
    online: Option<bool>,
    waiting: HashSet<Id>,
    /// 2.42: the artists (their keys) to look up again although the store knows them
    again: HashSet<String>,
}

impl WebInfo {
    /// Forget where the last page drew its parts (a page drawing them sets them again).
    pub(crate) fn clear_rects(&mut self) {
        self.about_rect = None;
        self.more_rect = None;
        self.source_rect = None;
        self.picture_rect = None;
        self.menu_rect = None;
    }
}

impl Drop for WebInfo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(jobs) = &self.jobs {
            let (lock, cv) = &**jobs;
            lock.lock().unwrap_or_else(|e| e.into_inner()).quit = true;
            cv.notify_all();
        }
    }
}

/// The picture of a PNG as an egui image and the colour of its pixels.
fn decode(png: &[u8]) -> Option<Decoded> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let colour = realhires::jacketcolour::jacket_colour(rgba.as_raw(), w, h);
    Some((egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()), colour))
}

/// What the worker does next.
enum Next {
    /// a page's ask that the store could not answer, and whether the internet may be used for it
    Page(Job, bool),
    /// 2.33: a background ask to check against the store, and one to look up (of run `u64`)
    Check(Job, u64),
    Look(Job, u64),
}

/// 2.61: the thread that answers the pages' asks from the store, newest first, so that they never
/// wait behind a lookup; what the store does not know goes to the worker (`work()`).
fn read_store(jobs: Shared, tx: Sender<Answer>, ctx: egui::Context) {
    let store = InfoStore::open(None).ok();
    let (lock, cv) = &*jobs;
    loop {
        let job = {
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if q.quit {
                    return;
                }
                match q.page.pop() {
                    Some(job) => break job,
                    None => q = cv.wait(q).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        let answer = match stored(&job, store.as_ref(), true) {
            Some(a) => {
                // 2.65: its description is known, its genres not yet: looked up behind the answer
                if genres_missing(&job, store.as_ref()) {
                    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if !q.offline {
                        q.look.push(job);
                        cv.notify_all();
                    }
                }
                a
            }
            None => {
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                if q.offline {
                    Answer::Waiting(job.id())
                } else {
                    let id = job.id();
                    q.look.push(job);
                    cv.notify_all();
                    Answer::Looking(id)
                }
            }
        };
        if tx.send(answer).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn work(jobs: Shared, tx: Sender<Answer>, stop: Arc<AtomicBool>, ctx: egui::Context) {
    let store = InfoStore::open(None).ok();
    let mut wiki = wi::WikiClient::new().with_stop(stop.clone());
    let mut fails = 0;
    loop {
        let next = {
            let (lock, cv) = &*jobs;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            // (Android 1.3.0: offline, the background run's lookups wait; the store is still asked)
            while q.look.is_empty() && (q.background_idle() || (q.offline && q.unchecked.is_empty())) && !q.quit {
                q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            if q.quit {
                return;
            }
            if store.is_none() && q.look.is_empty() {
                q.end_background(); // nothing could be kept
                continue;
            }
            let run = q.run;
            match q.look.pop() {
                Some(job) => Next::Page(job, !q.offline),
                None => match q.unchecked.pop_front() {
                    Some(job) => Next::Check(job, run),
                    None if q.offline => continue,
                    None => match q.quick.pop_front().or_else(|| q.todo.pop_front()) {
                        Some(job) => Next::Look(job, run),
                        None => continue,
                    },
                },
            }
        };
        match next {
            Next::Page(job, online) => {
                // (the background run may have found it since the store was asked)
                let answer = match stored(&job, store.as_ref(), true) {
                    Some(a) if !online || !genres_missing(&job, store.as_ref()) => a,
                    None if !online => Answer::Waiting(job.id()),
                    _ => match look_up(&job, store.as_ref(), &mut wiki, &stop, true) {
                        Ok((a, genres)) => {
                            if genres.is_some_and(|g| tx.send(Answer::Genres(g)).is_err()) {
                                return;
                            }
                            a
                        }
                        Err(WebError::Stopped) => return,
                        Err(WebError::Failed(_)) => Answer::Failed(job.id()),
                    },
                };
                if tx.send(answer).is_err() {
                    return;
                }
            }
            Next::Check(job, run) => {
                let (kind, key) = job.id();
                let entry = store.as_ref().and_then(|s| s.get(kind, &key, wi::now()));
                let genres = genres_missing(&job, store.as_ref());
                let (lock, _) = &*jobs;
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                if q.run == run && (entry.is_none() || genres) {
                    // (an article found before: only that is asked for the genres, `look_up()`)
                    let list = if entry.is_some_and(|e| e.found) { &mut q.quick } else { &mut q.todo };
                    list.push_back(job);
                    q.total += 1;
                }
                if q.run == run && q.background_idle() && q.total == 0 {
                    q.end_background(); // everything was known
                }
                continue; // no repaint for the store's answers
            }
            Next::Look(job, run) => {
                // the store is asked first again: a page may have looked it up meanwhile
                let done = match stored(&job, store.as_ref(), false) {
                    Some(_) if !genres_missing(&job, store.as_ref()) => Ok(None),
                    _ => look_up(&job, store.as_ref(), &mut wiki, &stop, false).map(|(_, genres)| genres),
                };
                match done {
                    Ok(genres) => {
                        fails = 0;
                        if genres.is_some_and(|g| tx.send(Answer::Genres(g)).is_err()) {
                            return;
                        }
                    }
                    Err(WebError::Stopped) => return,
                    Err(WebError::Failed(_)) => fails += 1,
                }
                let (lock, _) = &*jobs;
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                if q.run != run {
                    fails = 0; // a lookup of a run that was stopped or replaced
                } else {
                    q.done += 1;
                    if fails >= MAX_FAILS || q.background_idle() {
                        fails = 0;
                        q.end_background();
                    }
                }
            }
        }
        ctx.request_repaint();
    }
}

/// One ask answered from the store; None when it does not know the answer.  `pictures`: the
/// photo is decoded for the page (not for the background run, which only keeps it).
fn stored(job: &Job, store: Option<&InfoStore>, pictures: bool) -> Option<Answer> {
    let (kind, key) = job.id();
    let s = store?;
    match job {
        Job::Person { again: true, .. } => None,
        Job::Album { .. } => {
            let e = s.get(kind, &key, wi::now())?;
            Some(Answer::Album(key, e.found.then_some(e)))
        }
        Job::Person { .. } => {
            let e = s.get(kind, &key, wi::now())?;
            if !e.found || !pictures {
                return Some(Answer::Person((kind, key), None));
            }
            let png = s.photo_path(&e).and_then(|p| std::fs::read(p).ok());
            let picture = png.as_deref().and_then(decode);
            // (a photo file that cannot be read: looked up again)
            (png.is_none() || picture.is_some()).then(|| Answer::Person((kind, key), Some((e, picture))))
        }
    }
}

/// 2.65: whether an album's genres are asked for and the store does not know them.
fn genres_missing(job: &Job, store: Option<&InfoStore>) -> bool {
    match (job, store) {
        (Job::Album { genres: Some(key), .. }, Some(s)) => s.get(wi::GENRES, key, wi::now()).is_none(),
        _ => false,
    }
}

/// One ask looked up on the internet, and what was found kept (2.65: with an album's genres,
/// when they were asked for, not known yet and there are any).
fn look_up(
    job: &Job,
    store: Option<&InfoStore>,
    wiki: &mut wi::WikiClient,
    stop: &Arc<AtomicBool>,
    pictures: bool,
) -> Result<(Answer, Option<Genres>), WebError> {
    let now = wi::now();
    match job {
        Job::Album { key, title, artist, langs, server, genres } => {
            let src = Sources::new(server);
            let known = store.and_then(|s| s.get(wi::ALBUM, key, now));
            let wanted = genres.as_ref().filter(|_| store.is_none() || genres_missing(job, store));
            let keep = |named: Option<wi::AlbumGenres>| -> Option<Genres> {
                let e = named.as_ref().map_or_else(|| Entry::none(now), |g| Entry::genres(g, now));
                if let (Some(s), Some(k)) = (store, wanted) {
                    s.put(wi::GENRES, k, &e);
                }
                Some((wanted?.clone(), named?.names))
            };
            if let (Some(e), Some(_)) = (known.as_ref().filter(|e| e.found), wanted) {
                // its article is known: only that is asked for the genres
                if let Some(g) = wi::article_genres(wiki, &src, &e.lang, &e.title)? {
                    return Ok((Answer::Album(key.clone(), known), keep(Some(g))));
                }
            }
            let mut mb = MusicBrainzClient::new(&src.musicbrainz).with_stop(stop.clone());
            let (found, named) = wi::album_info(&mut mb, wiki, &src, title, artist, langs, wanted.is_some())?;
            let e = match (&found, known) {
                (Some(info), _) => Entry::about(info, now),
                (None, Some(known)) => known,
                (None, None) => Entry::none(now),
            };
            if let Some(s) = store {
                s.put(wi::ALBUM, key, &e);
            }
            Ok((Answer::Album(key.clone(), e.found.then_some(e)), keep(named)))
        }
        Job::Person { kind, key, name, titles, namesake, songs, langs, server, .. } => {
            let src = Sources::new(server);
            let mut mb = MusicBrainzClient::new(&src.musicbrainz).with_stop(stop.clone());
            let found = if *kind == wi::COMPOSER {
                wi::composer_info(&mut mb, wiki, &src, name, titles, *namesake, langs)?
            } else {
                wi::artist_info(&mut mb, wiki, &src, name, titles, songs, langs)?
            };
            let Some(info) = found else {
                if let Some(s) = store {
                    s.put(kind, key, &Entry::none(now));
                }
                return Ok((Answer::Person((*kind, key.clone()), None), None));
            };
            let picture = info.photo.as_ref().filter(|_| pictures).and_then(|p| decode(&p.png));
            let e = match store {
                Some(s) => s.put_person(kind, key, &info, now),
                None => wi::artist_entry(&info, now),
            };
            Ok((Answer::Person((*kind, key.clone()), Some((e, picture))), None))
        }
    }
}

/// An album or artist that is worth looking up: one with a name of its own.
fn looked_up(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && !n.eq_ignore_ascii_case("Unknown Artist") && !n.eq_ignore_ascii_case("Unknown Album")
}

/// The year of an album as a number (0: none), for its artist's latest album.
fn year_of(a: &Album) -> i64 {
    a.year.chars().take(4).collect::<String>().parse().unwrap_or(0)
}

/// 2.61: said where photos are chosen but the setting that gets them is off.
fn photos_off() -> String {
    tr!("Photos from the internet are turned off in Settings → Library, so album covers are shown.").to_string()
}

/// A photo is drawn at any size from a card's to a page's (as the covers are, `cover_cache.rs`).
fn photo_options() -> egui::TextureOptions {
    egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR }
}

/// A link in a row of text: the accent colour, underlined with the hand pointer under it.
fn text_link(ui: &mut Ui, pal: &Palette, text: &str) -> egui::Response {
    let r = ui.add(egui::Label::new(RichText::new(text).color(pal.accent)).sense(Sense::click()));
    if r.hovered() {
        crate::pages::link_hover(ui, ui.painter(), r.rect, pal.accent);
    }
    r
}

/// Paint the backdrop of a page's header into `slot` (added before the header was drawn):
/// the colour of its picture, made dark enough for a dark theme's text or light enough for a
/// light theme's (`jacketcolour::backdrop()`), from the top of the page fading into the
/// page's background at `bottom`.
pub(crate) fn paint_backdrop(
    ui: &Ui,
    pal: &Palette,
    slot: egui::layers::ShapeIdx,
    colour: Option<[u8; 3]>,
    bottom: f32,
) {
    let Some(c) = colour else { return };
    let (top, _) = realhires::jacketcolour::backdrop(c, pal.dark);
    let top = Color32::from_rgb(top[0], top[1], top[2]);
    let clip = ui.clip_rect();
    if bottom <= clip.top() {
        return;
    }
    let r = Rect::from_min_max(clip.left_top(), pos2(clip.right(), bottom));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), pal.bg);
    mesh.colored_vertex(r.left_bottom(), pal.bg);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().set(slot, egui::Shape::mesh(mesh));
}

/// `Player::online_info_on()` with these settings.
pub(crate) fn turned_on(cfg: &realhires::settings::Settings) -> bool {
    #[cfg(test)]
    if wi::test_server().is_none() {
        return false;
    }
    cfg.online_info
}

impl Player {
    /// Whether the pages show (and look up) photos and descriptions: the setting, and in the
    /// tests only with a fake server, so they never contact the real services.
    pub(crate) fn online_info_on(&self) -> bool {
        turned_on(&self.scanner.cfg)
    }

    /// The worker's queue, starting the worker the first time.
    fn webinfo_queue(&mut self) -> Option<Shared> {
        if self.webinfo.jobs.is_none() {
            let jobs: Shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
            let (tx, rx) = mpsc::channel();
            let (j, t, ctx) = (jobs.clone(), tx.clone(), self.ctx.clone());
            let reads = std::thread::Builder::new().name("webinfo-store".into()).spawn(move || read_store(j, t, ctx));
            let (j, stop, ctx) = (jobs.clone(), self.webinfo.stop.clone(), self.ctx.clone());
            let works = std::thread::Builder::new().name("webinfo".into()).spawn(move || work(j, tx, stop, ctx));
            if reads.is_err() || works.is_err() {
                jobs.0.lock().unwrap_or_else(|e| e.into_inner()).quit = true;
                jobs.1.notify_all();
                return None;
            }
            jobs.0.lock().unwrap_or_else(|e| e.into_inner()).offline = !crate::netpolicy::allowed(&self.scanner.cfg);
            self.webinfo.jobs = Some(jobs);
            self.webinfo.rx = Some(rx);
        }
        self.webinfo.jobs.clone()
    }

    /// Whether an ask needs no job now: it waits already (then it goes next, once a frame), it
    /// failed a while ago, or it waits for the internet.
    fn webinfo_waits(&mut self, id: &Id) -> bool {
        if self.webinfo.failed.get(id).is_some_and(|t| t.elapsed() < RETRY_AFTER) || self.webinfo.waiting.contains(id) {
            return true;
        }
        let asked = self.webinfo.asked.contains(id);
        if asked {
            self.webinfo.wanted.push(id.clone());
        }
        asked
    }

    fn webinfo_ask(&mut self, job: Job) {
        let id = job.id();
        if self.webinfo_waits(&id) {
            return;
        }
        self.webinfo.failed.remove(&id);
        let Some(jobs) = self.webinfo_queue() else {
            self.webinfo.failed.insert(id, Instant::now());
            return;
        };
        self.webinfo.asked.insert(id.clone());
        self.webinfo.wanted.push(id);
        let (lock, cv) = &*jobs;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.page.push(job);
        if q.page.len() + q.look.len() > MAX_JOBS {
            let old = if q.look.is_empty() { q.page.remove(0) } else { q.look.remove(0) }.id();
            self.webinfo.asked.remove(&old);
            self.webinfo.looking.remove(&old);
        }
        cv.notify_all();
    }

    /// 2.33: a page shown again whose asks still wait goes next (2.61: with all of its cards);
    /// only when what is shown changed, not every frame.
    fn webinfo_shown_next(&mut self) {
        let wanted = std::mem::take(&mut self.webinfo.wanted);
        if wanted.is_empty() || wanted == self.webinfo.front {
            return;
        }
        if let Some(jobs) = &self.webinfo.jobs {
            let mut q = jobs.0.lock().unwrap_or_else(|e| e.into_inner());
            let q = &mut *q;
            for list in [&mut q.page, &mut q.look] {
                // (the last goes next: the others keep their order, then those shown, the page's first last)
                list.sort_by_key(|j| wanted.iter().position(|id| j.is(id)).map_or(0, |i| wanted.len() - i));
            }
        }
        self.webinfo.front = wanted;
    }

    /// 2.33: after a library update, look every album and artist (and album artist, and 2.61
    /// composer) of the library up in the background, behind the pages' asks, unless the store knows it; a run
    /// that was going on starts again with the library as it is now.  2.65.2: the albums first,
    /// whose genres the pages and mixes go by, and the composers last.
    pub(crate) fn webinfo_background(&mut self) {
        if !self.online_info_on() {
            return;
        }
        let langs = wi::languages(&self.scanner.cfg.language);
        let mut seen = HashSet::new();
        let mut jobs = vec![];
        for a in &self.lib.albums {
            if let Some(job) = self.album_job(a, &langs) {
                if seen.insert(job.id()) {
                    jobs.push(job);
                }
            }
        }
        for kind in ["artists", "album_artists", "composers"] {
            for gi in 0..self.lib.groups(kind).len() {
                let name = self.lib.groups(kind)[gi].name.clone();
                if !is_person(kind, &name) {
                    continue;
                }
                let id = self.person(kind, &name, &langs);
                if seen.contains(&id) {
                    continue; // (a composer who is an artist, an artist on both pages)
                }
                let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
                if let Some(job) = self.person_job(kind, &name, &albums, &langs) {
                    seen.insert(id);
                    jobs.push(job);
                }
            }
        }
        if jobs.is_empty() {
            return self.webinfo_stop_background();
        }
        let Some(queue) = self.webinfo_queue() else { return };
        let (lock, cv) = &*queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.end_background();
        q.unchecked = jobs.into();
        self.webinfo.background = true;
        cv.notify_all();
    }

    /// 2.33: × on the background run's row, or the setting turned off: the run stops (what
    /// was found is kept); the next library update starts it again.
    pub(crate) fn webinfo_stop_background(&mut self) {
        self.webinfo.background = false;
        if let Some(jobs) = &self.webinfo.jobs {
            jobs.0.lock().unwrap_or_else(|e| e.into_inner()).end_background();
        }
    }

    /// 2.33: the setting, the app's language or the MusicBrainz server changed: the background
    /// run stops, and starts again (in the new language) when the setting is on.
    pub(crate) fn webinfo_setting_changed(&mut self) {
        self.webinfo_stop_background();
        self.webinfo_background();
    }

    /// 2.33: the background run's lookups (done, in all), while it looks albums or artists up.
    pub(crate) fn webinfo_progress(&self) -> Option<(usize, usize)> {
        // (Android 1.3.0: not while its lookups wait for the internet)
        if !self.webinfo.background || self.webinfo.online == Some(false) {
            return None;
        }
        let q = self.webinfo.jobs.as_ref()?.0.lock().unwrap_or_else(|e| e.into_inner());
        (q.total > 0).then_some((q.done.min(q.total), q.total))
    }

    /// 2.33 (tests): the worker stops, and the asks wait in a queue no worker takes from.
    #[cfg(test)]
    pub(crate) fn webinfo_hold(&mut self) {
        if let Some(old) = self.webinfo.jobs.take() {
            old.0.lock().unwrap_or_else(|e| e.into_inner()).quit = true;
            old.1.notify_all();
        }
        self.webinfo.jobs = Some(Arc::new((Mutex::new(Queue::default()), Condvar::new())));
    }

    /// 2.33 (tests): the keys of the pages' asks waiting, the next last.
    #[cfg(test)]
    pub(crate) fn webinfo_pages(&self) -> Vec<String> {
        let q = self.webinfo.jobs.as_ref().map(|j| j.0.lock().unwrap_or_else(|e| e.into_inner()).page.clone());
        q.unwrap_or_default().iter().map(|j| j.id().1).collect()
    }

    /// 2.33 (tests): a background run was started and has nothing left to check or look up.
    #[cfg(test)]
    pub(crate) fn webinfo_idle(&self) -> bool {
        self.webinfo.jobs.as_ref().is_some_and(|j| j.0.lock().unwrap_or_else(|e| e.into_inner()).background_idle())
    }

    /// The ask about album `a` (None: it has no names worth looking up).
    fn album_job(&self, a: &Album, langs: &[&'static str]) -> Option<Job> {
        let first = a.tracks.first()?;
        if !looked_up(&first.album) || !looked_up(&a.artist) {
            return None;
        }
        Some(Job::Album {
            key: wi::album_key(&a.artist, &first.album, langs),
            title: first.album.clone(),
            artist: a.artist.clone(),
            langs: langs.to_vec(),
            server: self.scanner.cfg.musicbrainz_server.clone(),
            genres: (self.wiki_genres_on() && !self.connlib.is_connected()).then(|| wi::genres_key(&a.artist, &first.album)),
        })
    }

    /// 2.61: what a page's artist, album artist or composer (`kind`: the page) is looked up and
    /// kept as: the one function that makes their keys.  A composer who is an artist (album
    /// artist) of the library is that artist.
    fn person(&mut self, kind: &str, name: &str, langs: &[&'static str]) -> Id {
        if kind != "composers" || self.composer_artist(name).is_some() {
            (wi::ARTIST, wi::artist_key(name, langs))
        } else {
            (wi::COMPOSER, wi::composer_key(name, langs))
        }
    }

    /// 2.61: the artist (album artist) of the library with a composer's name: its page and the
    /// group on it.  The names are compared once per library.
    fn composer_artist(&mut self, name: &str) -> Option<(&'static str, usize)> {
        self.webinfo_composers();
        self.webinfo.composers.artists.get(&artist_name_key(name)).copied()
    }

    /// ... and that memo, worked out for the library as it is.
    fn webinfo_composers(&mut self) {
        if self.webinfo.composers.gen != self.lib.gen {
            let composers: HashMap<String, usize> = self.lib.composers.iter().enumerate().map(|(i, g)| (artist_name_key(&g.name), i)).collect();
            let mut found = HashMap::new();
            for kind in ["artists", "album_artists"] {
                for (i, g) in self.lib.groups(kind).iter().enumerate() {
                    let key = artist_name_key(&g.name);
                    if composers.contains_key(&key) {
                        found.entry(key).or_insert((kind, i));
                    }
                }
            }
            self.webinfo.composers = Composers { gen: self.lib.gen, groups: composers, artists: found };
        }
    }

    /// The ask about the artist, album artist or composer `name` of the page `kind`: an artist
    /// is found through the titles of its latest albums (`albums`: indexes of `lib.albums`), a
    /// composer who is no artist of the library through those of its songs.
    fn person_job(&mut self, kind: &str, name: &str, albums: &[usize], langs: &[&'static str]) -> Option<Job> {
        if !looked_up(name) {
            return None;
        }
        let id = self.person(kind, name, langs);
        // one of two artists with the same name is asked for by the name in the tags, and found
        // through their songs too: the albums may be another artist's
        let tag = samename::tag_name(name);
        let mut songs = vec![];
        let titles = if id.0 == wi::COMPOSER {
            self.composer_songs(name)
        } else {
            // (a composer's page has every album with a song of theirs, the artist's page theirs)
            let own = if kind == "composers" { self.composer_artist(name) } else { None };
            let own = own.and_then(|(k, i)| self.lib.group_albums.get(k)?.get(i));
            let albums = own.map(Vec::as_slice).unwrap_or(albums);
            if tag.is_some() {
                songs = self.artist_songs(name, albums);
            }
            self.artist_titles(albums)
        };
        Some(Job::Person {
            again: self.webinfo.again.contains(&id.1),
            kind: id.0,
            key: id.1,
            namesake: tag.is_some(),
            name: tag.unwrap_or_else(|| name.to_string()),
            titles,
            songs,
            langs: langs.to_vec(),
            server: self.scanner.cfg.musicbrainz_server.clone(),
        })
    }

    /// The titles of an artist's albums (indexes of `lib.albums`) that find the artist on
    /// MusicBrainz: the latest.
    pub(crate) fn artist_titles(&self, albums: &[usize]) -> Vec<String> {
        let mut list: Vec<&Album> = albums.iter().filter_map(|i| self.lib.albums.get(*i)).collect();
        list.sort_by_key(|a| std::cmp::Reverse(year_of(a)));
        list.iter()
            .filter_map(|a| a.tracks.first().map(|t| t.album.clone()))
            .filter(|t| looked_up(t))
            .take(wi::ARTIST_ALBUMS)
            .collect()
    }

    /// 2.62: the songs (title, album) that find one of two artists with the same name, on the
    /// latest albums first: those that name the artist, else any of the albums' (an album artist
    /// may be in no song's artist field).
    fn artist_songs(&self, name: &str, albums: &[usize]) -> Vec<(String, String)> {
        let mut list: Vec<&Album> = albums.iter().filter_map(|i| self.lib.albums.get(*i)).collect();
        list.sort_by_key(|a| std::cmp::Reverse(year_of(a)));
        let found = |named: bool| -> Vec<(String, String)> {
            list.iter()
                .flat_map(|a| a.tracks.iter())
                .filter(|t| !t.title.trim().is_empty() && (!named || self.lib.artists_of(t).iter().any(|n| n == name)))
                .take(wi::ARTIST_ALBUMS)
                .map(|t| (t.title.clone(), t.album.clone()))
                .collect()
        };
        let songs = found(true);
        if songs.is_empty() { found(false) } else { songs }
    }

    /// 2.61: the titles of a composer's songs that find the composer on MusicBrainz: plain ones
    /// first, since "Song (Live)" or "Song - 2010 Remaster" is no work's title.
    fn composer_songs(&self, name: &str) -> Vec<String> {
        let Some(&gi) = self.webinfo.composers.groups.get(&artist_name_key(name)) else { return vec![] };
        let mut titles: Vec<String> = vec![];
        let tracks = &self.lib.composers[gi].tracks;
        let plain = |t: &str| !t.contains(['(', '[', '（', '［', '~', '～']) && !t.contains(" - ");
        for of in [true, false] {
            for t in tracks.iter().map(|t| t.title.trim()).filter(|t| !t.is_empty() && plain(t) == of) {
                if titles.len() < wi::COMPOSER_SONGS && !titles.iter().any(|x| wi::same_name(x, t)) {
                    titles.push(t.to_string());
                }
            }
        }
        titles
    }

    /// Every frame: the answers of the worker.
    pub(crate) fn webinfo_tick(&mut self) {
        if self.webinfo.background && !self.online_info_on() {
            self.webinfo_stop_background(); // 2.33: turned off (in Settings, or by another profile)
        }
        // Android 1.3.0: the worker is told when the internet may be used and when not (on
        // mobile data with "On Wi-Fi only", or "Never"); the asks that waited are asked again
        let online = crate::netpolicy::allowed(&self.scanner.cfg);
        if self.webinfo.online != Some(online) {
            self.webinfo.online = Some(online);
            if online {
                self.webinfo.waiting.clear();
            }
            if let Some(jobs) = &self.webinfo.jobs {
                jobs.0.lock().unwrap_or_else(|e| e.into_inner()).offline = !online;
                jobs.1.notify_all();
            }
        }
        self.webinfo_shown_next();
        self.webinfo.frame += 1;
        let Some(rx) = &self.webinfo.rx else { return };
        let answers: Vec<Answer> = rx.try_iter().collect();
        let any = !answers.is_empty();
        for a in answers {
            self.webinfo.answers += 1;
            match a {
                Answer::Album(key, e) => {
                    self.webinfo.albums.insert(key, e);
                }
                Answer::Genres((key, names)) => self.album_genres.found(key, names),
                Answer::Person(id, found) => {
                    let shown = found.map(|(entry, picture)| {
                        let (tex, colour) = match picture {
                            Some((img, colour)) => {
                                let name = format!("artist-photo:{}", id.1);
                                (Some(self.ctx.load_texture(name, img, photo_options())), colour)
                            }
                            None => (None, None),
                        };
                        ArtistShown { tex, colour, entry, kind: id.0, used: self.webinfo.frame }
                    });
                    self.webinfo.looking.remove(&id);
                    self.webinfo.again.remove(&id.1);
                    self.webinfo.artists.insert(id.1, shown);
                }
                Answer::Looking(id) => {
                    if self.webinfo.asked.contains(&id) {
                        self.webinfo.looking.insert(id);
                    }
                }
                Answer::Failed(id) => {
                    self.webinfo.asked.remove(&id);
                    self.webinfo.looking.remove(&id);
                    self.webinfo.failed.insert(id, Instant::now());
                }
                Answer::Waiting(id) => {
                    self.webinfo.asked.remove(&id);
                    self.webinfo.looking.remove(&id);
                    if self.webinfo.online == Some(false) {
                        self.webinfo.waiting.insert(id);
                    }
                }
            }
        }
        if any {
            self.webinfo_let_photos_go(MAX_PHOTOS);
        }
    }

    /// 2.61: the photos beyond `keep` least recently shown leave the memory (never one shown in
    /// the last frame); they are read from the store again when they are next shown.
    pub(crate) fn webinfo_let_photos_go(&mut self, keep: usize) {
        let w = &mut self.webinfo;
        let mut held: Vec<(u64, Id)> =
            w.artists.iter().filter_map(|(key, a)| a.as_ref().filter(|a| a.tex.is_some()).map(|a| (a.used, (a.kind, key.clone())))).collect();
        if held.len() <= keep {
            return;
        }
        held.sort();
        let extra = held.len() - keep;
        for (_, id) in held.into_iter().take(extra).filter(|(used, _)| used + 1 < w.frame) {
            w.artists.remove(&id.1);
            w.asked.remove(&id);
        }
    }

    /// The description of album `a` when it is known, asking for it the first time.
    pub(crate) fn album_about(&mut self, a: &Album) -> Option<Entry> {
        if !self.online_info_on() {
            return None;
        }
        let job = self.album_job(a, &wi::languages(&self.scanner.cfg.language))?;
        if let Some(e) = self.webinfo.albums.get(&job.id().1) {
            return e.clone();
        }
        self.webinfo_ask(job);
        None
    }

    /// What was found about the artist, album artist or composer `name` of the page `kind` (the
    /// photo, the description) when it is known, asking for it the first time; `albums`: its
    /// albums (indexes of `lib.albums`), whose titles find an artist.
    pub(crate) fn artist_known(&mut self, kind: &str, name: &str, albums: &[usize]) -> Option<&ArtistShown> {
        if !self.online_info_on() || !looked_up(name) || !is_person(kind, name) {
            return None;
        }
        let langs = wi::languages(&self.scanner.cfg.language);
        let id = self.person(kind, name, &langs);
        if !self.webinfo.artists.contains_key(&id.1) {
            if !self.webinfo_waits(&id) {
                let job = self.person_job(kind, name, albums, &langs)?;
                self.webinfo_ask(job);
            }
            return None;
        }
        let frame = self.webinfo.frame;
        let shown = self.webinfo.artists.get_mut(&id.1).and_then(Option::as_mut)?;
        shown.used = frame;
        Some(shown)
    }

    /// 2.61: whether the store is being asked about this artist (a moment: a photo it has is
    /// not preceded by an album's cover then).
    fn artist_being_read(&mut self, kind: &str, name: &str) -> bool {
        let id = self.person(kind, name, &wi::languages(&self.scanner.cfg.language));
        let w = &self.webinfo;
        w.asked.contains(&id) && !w.looking.contains(&id) && !w.artists.contains_key(&id.1)
    }

    /// 2.42: the albums that find the artist `name` changed (one was hidden from their page, or
    /// is shown again): what was found may be another artist of that name, so it goes and is
    /// looked up again when it is next asked for.  `before`, `after`: the artist's albums.
    pub(crate) fn artist_again(&mut self, name: &str, before: &[String], after: &[String]) {
        if !self.online_info_on() || !looked_up(name) || before == after {
            return;
        }
        let id = self.person("artists", name, &wi::languages(&self.scanner.cfg.language));
        if let Some(jobs) = &self.webinfo.jobs {
            // asked with the albums before
            let mut q = jobs.0.lock().unwrap_or_else(|e| e.into_inner());
            q.page.retain(|j| !j.is(&id));
            q.look.retain(|j| !j.is(&id));
        }
        self.webinfo.artists.remove(&id.1);
        self.webinfo.asked.remove(&id);
        self.webinfo.looking.remove(&id);
        self.webinfo.failed.remove(&id);
        self.webinfo.again.insert(id.1);
    }

    /// The folder of the artists' photos (beside library.sqlite).
    fn photos_dir(&mut self) -> PathBuf {
        self.webinfo.dir.get_or_insert_with(|| wi::photos_dir(None)).clone()
    }

    /// The photo the user chose for the artist `name` (its texture and colour), read the first
    /// time it is asked for.
    pub(crate) fn artist_chosen(&mut self, name: &str) -> Option<(egui::TextureHandle, Option<[u8; 3]>)> {
        let path = wi::chosen_path(&self.photos_dir(), name);
        if let Some(c) = self.webinfo.chosen.get(&path) {
            return c.clone();
        }
        let found = std::fs::read(&path).ok().and_then(|png| decode(&png)).map(|(img, colour)| {
            let id = format!("artist-chosen:{}", path.display());
            (self.ctx.load_texture(id, img, photo_options()), colour)
        });
        self.webinfo.chosen.insert(path, found.clone());
        found
    }

    /// Where the photo the user chose for the artist `name` is kept.
    pub(crate) fn chosen_photo_path(&mut self, name: &str) -> PathBuf {
        wi::chosen_path(&self.photos_dir(), name)
    }

    /// 2.62: the artist whose chosen photo is `old` is called `name` now: it goes with them.
    pub(crate) fn chosen_photo_moved(&mut self, old: &Path, name: &str) {
        let new = self.chosen_photo_path(name);
        if old != new && old.is_file() {
            if let Err(e) = std::fs::rename(old, &new) {
                realhires::applog::warning("webinfo", &format!("The photo of an artist could not be moved: {e}"));
            }
        }
        self.webinfo.chosen.remove(old);
        self.webinfo.chosen.remove(&new);
    }

    /// Make the picture in `file` the photo of the artist `name` (2.32, "Allow user to choose
    /// artist photo"); says why on the LCD when it cannot.
    pub(crate) fn set_artist_photo(&mut self, name: &str, file: &Path) {
        let dir = self.photos_dir();
        let done = match std::fs::read(file) {
            Err(e) => Err(tr!("The picture could not be opened: {error}", error = e.to_string())),
            Ok(data) => wi::choose_photo(&dir, name, &data).map_err(|e| match e {
                wi::ChooseError::NotAPicture => tr!("This file is not a picture the app can read.").to_string(),
                wi::ChooseError::Write(why) => tr!("The photo could not be saved: {error}", error = why),
            }),
        };
        match done {
            Ok(()) => {
                self.webinfo.chosen.remove(&wi::chosen_path(&dir, name));
                self.set_own_picture(name, None); // 2.61: it is shown, whatever was chosen before
            }
            Err(why) => self.message = Some((why, None)),
        }
    }

    /// Go back to the automatic picture of the artist `name`: the photo chosen for it goes, and
    /// (2.61) it shows what its page shows.
    pub(crate) fn reset_artist_photo(&mut self, name: &str) {
        let dir = self.photos_dir();
        wi::forget_chosen(&dir, name);
        self.webinfo.chosen.remove(&wi::chosen_path(&dir, name));
        self.set_own_picture(name, None);
    }

    /// 2.61: choose the picture of one artist or composer (None: as its page shows, or the photo
    /// chosen for it); saved at once.
    fn set_own_picture(&mut self, name: &str, picture: Option<&str>) {
        if self.state.set_own_picture(name, picture) {
            self.save_state();
        }
    }

    /// Choose Photo…: a JPEG or PNG for the artist `name`.  Android has no file dialog: the
    /// app's own window lists the pictures there (issue #13 item 9, `folderbrowse.rs`).
    fn choose_artist_photo(&mut self, name: &str) {
        if crate::folderbrowse::in_app() {
            self.webinfo.photo_for = Some(name.to_string());
            let title = tr!("Choose a photo of {artist}", artist = realhires::i18n::tr_name(name));
            self.open_file_browser(crate::folderbrowse::Import::ArtistPhoto, &title, &["jpg", "jpeg", "png"]);
            return;
        }
        let file = crate::filepick::FileDialog::new()
            .set_title(tr!("Choose a photo of {artist}", artist = realhires::i18n::tr_name(name)))
            .add_filter(tr!("JPEG or PNG images"), &["jpg", "jpeg", "png", "JPG", "JPEG", "PNG"])
            .pick_file();
        if let Some(f) = file {
            self.set_artist_photo(name, &f);
        }
    }

    /// 2.61 (the user's ask of 2026-12-27, "you should be able to pick whether jacket image or
    /// wiki image"): the choices of one artist's, album artist's or composer's picture, in the
    /// menu of its card, its page and its picture: Wikipedia Photo, Album Covers and, once one was
    /// chosen (2.32), Your Photo; then Choose Photo… and, for a chosen one, Use the Automatic
    /// Photo.  A choice that is the page's own is kept as none, so it follows the page.
    pub(crate) fn picture_menu(&mut self, ui: &mut Ui, kind: &str, name: &str) {
        use crate::popmenu::{choice, item, note, sep};
        let has = self.artist_chosen(name).is_some();
        let page = self.state.page_picture(picture_page(kind));
        let own = self.state.own_picture(name);
        let yours = has && own.is_none();
        let shows = own.unwrap_or(page);
        let mut pick = None;
        for (label, icon, picture) in [(tr!("Wikipedia Photo"), Icon::Person, PICTURE_PHOTO), (tr!("Album Covers"), Icon::Albums, PICTURE_COVER)] {
            if choice(ui, icon, label, !yours && shows == picture, true) {
                pick = Some((has || picture != page).then_some(picture));
            }
        }
        if has && choice(ui, Icon::Heart, tr!("Your Photo"), yours, true) {
            pick = Some(None);
        }
        if let Some(pick) = pick {
            self.set_own_picture(name, pick);
            ui.close();
        }
        if !yours && shows == PICTURE_PHOTO {
            if let Some(why) = self.no_photo_note(kind, name) {
                note(ui, &why);
            }
        }
        sep(ui);
        if item(ui, Icon::Plus, tr!("Choose Photo…"), true) {
            ui.close();
            self.choose_artist_photo(name);
        }
        if has && item(ui, Icon::Refresh, tr!("Use the Automatic Photo"), true) {
            self.reset_artist_photo(name);
            ui.close();
        }
    }

    /// 2.61: why the photo that is chosen for a picture is not shown (None: it is, or it is
    /// still looked for).
    fn no_photo_note(&mut self, kind: &str, name: &str) -> Option<String> {
        if !self.scanner.cfg.online_info {
            return Some(photos_off());
        }
        let id = self.person(kind, name, &wi::languages(&self.scanner.cfg.language));
        let known = self.webinfo.artists.get(&id.1)?;
        let none = known.as_ref().is_none_or(|a| a.tex.is_none());
        none.then(|| tr!("No photo was found, so an album cover is shown.").to_string())
    }

    /// 2.61: the button beside Select on Artists, Album Artists and Composers that chooses what
    /// their pictures show: the photos from Wikipedia (an album cover where there is none), which
    /// is the default, or the album covers.  `small`: only its icon (a phone, a narrow window).
    pub(crate) fn page_picture_button(&mut self, ui: &mut Ui, pal: &Palette, kind: &str, small: bool) {
        use crate::popmenu::{caption, choice, note};
        let page = picture_page(kind);
        let shows = self.state.page_picture(page);
        let kinds = [(tr!("Wikipedia Photos"), Icon::Person, PICTURE_PHOTO), (tr!("Album Covers"), Icon::Albums, PICTURE_COVER)];
        let (now, icon, _) = kinds[(shows == PICTURE_COVER) as usize];
        let tip = tr!("Choose the pictures of this page: photos from Wikipedia, or album covers");
        let r = if small {
            crate::icons::button(ui, icon, if crate::phone::is_phone(ui.ctx()) { 36.0 } else { 30.0 }, false, true, tip)
        } else {
            crate::pages::pill_button(ui, pal, Some(icon), &format!("{} {now}", tr!("Pictures:")), false, true).on_hover_text(tip)
        };
        self.webinfo.page_button = Some(r.rect);
        let mut chosen = None;
        crate::popmenu::menu(&r, false, |ui| {
            caption(ui, tr!("Pictures"));
            for (label, icon, picture) in kinds {
                if choice(ui, icon, label, shows == picture, true) {
                    chosen = Some(picture);
                    ui.close();
                }
            }
            if shows == PICTURE_PHOTO {
                let off = !self.scanner.cfg.online_info;
                note(ui, &if off { photos_off() } else { tr!("Without a photo, an album cover is shown.").to_string() });
            }
        });
        if chosen.is_some_and(|c| self.state.set_page_picture(page, c)) {
            self.save_state();
        }
    }

    /// 2.61: the picture of an artist, album artist or composer (`kind`: its page), wherever it
    /// is shown: the photo the user chose for it; else what was chosen for it, or for its page:
    /// its photo from the internet (asked for the first time it is shown), as long as there is
    /// one, or its album covers.
    pub(crate) fn person_picture(&mut self, kind: &str, name: &str, albums: &[usize]) -> Picture {
        let own = self.state.own_picture(name);
        if own.is_none() {
            if let Some((tex, colour)) = self.artist_chosen(name) {
                return Picture::Chosen(tex, colour);
            }
        }
        if own.unwrap_or_else(|| self.state.page_picture(picture_page(kind))) == PICTURE_COVER {
            return Picture::Covers;
        }
        if let Some(k) = self.artist_known(kind, name, albums) {
            return match k.tex.clone() {
                Some(tex) => {
                    let credit = wi::photo_credit(&k.entry.author, &k.entry.licence);
                    Picture::Photo { tex, colour: k.colour, page: k.entry.page.clone(), credit }
                }
                None => Picture::Covers,
            };
        }
        if self.artist_being_read(kind, name) {
            Picture::Wait
        } else {
            Picture::Covers
        }
    }

    /// The picture of an artist (2.61: or composer) in a list, a card or a menu, as one texture
    /// (Android 1.3.1, the user's report of 2026-12-15, "Artist icon still uses latest album
    /// jacket"): `person_picture()`, whose album covers are here the cover of the latest album,
    /// as on the artist's own page.
    pub(crate) fn artist_icon(&mut self, kind: &str, name: &str, albums: &[usize]) -> Option<egui::TextureHandle> {
        match self.person_picture(kind, name, albums) {
            Picture::Chosen(tex, _) | Picture::Photo { tex, .. } => return Some(tex),
            Picture::Wait => return None,
            Picture::Covers => {}
        }
        let a = self.latest_album(albums)?;
        self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a])
    }

    /// The artist's latest album (the latest year, else the last of the list): its index.
    pub(crate) fn latest_album(&self, albums: &[usize]) -> Option<usize> {
        albums
            .iter()
            .copied()
            .filter(|i| *i < self.lib.albums.len())
            .max_by_key(|i| (year_of(&self.lib.albums[*i]), *i))
    }

    /// An album's or artist's description (2.32): `ABOUT_ROWS` lines (Read more shows the rest)
    /// and the article it comes from, as a link.  `id`: what Read more remembers it by.
    pub(crate) fn about_ui(&mut self, ui: &mut Ui, pal: &Palette, id: &str, e: &Entry) {
        ui.add_space(12.0);
        let width = ui.available_width().min(ABOUT_W).max(120.0);
        let open = self.webinfo.expanded.contains(id);
        let font = egui::TextStyle::Body.resolve(ui.style());
        let mut job = egui::text::LayoutJob::single_section(e.text.clone(), egui::TextFormat::simple(font, pal.text));
        job.wrap.max_width = width;
        if !open {
            job.wrap.max_rows = ABOUT_ROWS;
            job.wrap.overflow_character = Some('…');
        }
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let cut = galley.elided;
        let r = ui.add(egui::Label::new(galley).selectable(false));
        self.webinfo.about_rect = Some(r.rect);
        self.webinfo.more_rect = None;
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            if cut || open {
                let m = text_link(ui, pal, &if open { tr!("Show less") } else { tr!("Read more") });
                self.webinfo.more_rect = Some(m.rect);
                if m.clicked() {
                    if open {
                        self.webinfo.expanded.remove(id);
                    } else {
                        self.webinfo.expanded.insert(id.to_string());
                    }
                }
                ui.label(RichText::new("·").color(pal.secondary));
            }
            let w = text_link(ui, pal, "Wikipedia").on_hover_text(&e.url);
            self.webinfo.source_rect = Some(w.rect);
            if w.clicked() {
                self.open_link(&e.url);
            }
        });
    }

    /// Open an address in the browser, saying so on the LCD when that fails.
    pub(crate) fn open_link(&mut self, url: &str) {
        if let Err(why) = crate::web::open_url(url) {
            self.message = Some((tr!("The browser could not be opened: {error}", error = why), None));
        }
    }

    /// The picture of an artist's page (2.32; 2.61: a composer's too), round: the photo the user
    /// chose; else the artist's photo, with its credit on hover and its page on a click; else, or
    /// when album covers were chosen, the cover of the artist's latest album, which opens it.  Its
    /// right-click menu chooses which.  Returns the colour of the picture, for the backdrop.
    pub(crate) fn artist_picture(&mut self, ui: &mut Ui, kind: &str, name: &str, albums: &[usize]) -> Option<[u8; 3]> {
        let (rect, resp) = ui.allocate_exact_size(vec2(PICTURE, PICTURE), Sense::click());
        self.webinfo.picture_rect = Some(rect);
        let radius = (PICTURE / 2.0) as u8;
        resp.context_menu(|ui| self.picture_menu(ui, kind, name));
        match self.person_picture(kind, name, albums) {
            Picture::Chosen(tex, colour) => {
                cover(ui.painter(), rect, Some(&tex), name, radius);
                resp.on_hover_text(tr!("The photo you chose. Right-click it to choose another."));
                return colour;
            }
            Picture::Photo { tex, colour, page, credit } => {
                cover(ui.painter(), rect, Some(&tex), name, radius);
                let resp = resp.on_hover_text(tr!("Photo: {credit}", credit = credit));
                if resp.hovered() && !page.is_empty() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && !page.is_empty() {
                    self.open_link(&page);
                }
                return colour;
            }
            Picture::Wait => {
                cover(ui.painter(), rect, None, name, radius);
                return None;
            }
            Picture::Covers => {}
        }
        let Some(idx) = self.latest_album(albums) else {
            cover(ui.painter(), rect, None, name, radius);
            return None;
        };
        let (key, title) = (self.lib.albums[idx].key.clone(), self.lib.albums[idx].title.clone());
        let tex = self.covers.get(&key, &self.lib.album_paths[idx]);
        cover(ui.painter(), rect, tex.as_ref(), name, radius);
        let resp = resp.on_hover_text(tr!("Latest album: {album}", album = realhires::i18n::tr_name(&title)));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.go(Page::Album(key.clone()));
        }
        self.covers.colour(&key)
    }

    /// An artist (album artist, 2.61: composer) page's header (2.32), as the album page's: the picture at
    /// the left, then the name, the counts, Play and Shuffle and the artist's description.
    /// `play`: the songs Play and Shuffle play (worked out on the click).
    pub(crate) fn artist_header(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        kind: &'static str,
        name: &str,
        albums: &[usize],
        title: &str,
        sub: &str,
        qname: &str,
        play: &dyn Fn(&Player) -> Vec<String>,
    ) -> Option<[u8; 3]> {
        let mut colour = None;
        let about = self.artist_known(kind, name, albums).map(|k| k.entry.clone()).filter(|e| !e.text.is_empty());
        ui.horizontal(|ui| {
            colour = self.artist_picture(ui, kind, name, albums);
            ui.add_space(22.0);
            ui.vertical(|ui| {
                ui.add_space(if about.is_some() { 10.0 } else { 70.0 });
                let t =
                    ui.add(egui::Label::new(RichText::new(title).font(look::title(28.0)).color(pal.text)).truncate());
                self.group_title_rect = Some(t.rect);
                ui.add(egui::Label::new(RichText::new(sub).color(pal.secondary)).truncate());
                self.hidden_albums_link(ui, pal, kind, name); // 2.42
                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    let play_btn = crate::pages::pill(ui, pal, crate::icons::Icon::Play, &tr!("Play"));
                    self.group_play_rect = Some(play_btn.rect);
                    if play_btn.clicked() {
                        let songs = play(self);
                        self.play_in_order(songs, qname);
                    }
                    if crate::pages::pill(ui, pal, crate::icons::Icon::Shuffle, &tr!("Shuffle")).clicked() {
                        let songs = play(self);
                        if !songs.is_empty() {
                            self.shuffle_list(songs, qname);
                        }
                    }
                    // the artist's menu (with its picture's)
                    let menu = ui.menu_button("…", |ui| self.group_menu(ui, kind, name, true));
                    self.webinfo.menu_rect = Some(menu.response.rect);
                });
                if let Some(e) = &about {
                    self.about_ui(ui, pal, &format!("artist:{name}"), e);
                }
            });
        });
        colour
    }
}
