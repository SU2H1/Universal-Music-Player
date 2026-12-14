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

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Ui};
use realhires::musicbrainz::MusicBrainzClient;
use realhires::musiclib::Album;
use realhires::tr;
use realhires::webinfo::{self as wi, Entry, InfoStore, Sources, WebError};

use crate::look::{self, Palette};
use crate::player::{cover, Page, Player};

/// A lookup that failed (no network, a busy service) is asked again after this long.
pub const RETRY_AFTER: Duration = Duration::from_secs(600);
/// The asks waiting at most; the oldest are dropped (and asked again when their page is shown).
const MAX_JOBS: usize = 32;
/// The widest an album's description is drawn.
pub const ABOUT_W: f32 = 640.0;
/// The lines of a description shown before More.
pub const ABOUT_ROWS: usize = 3;
/// The picture of an album or artist page (points).
pub const PICTURE: f32 = 220.0;

#[derive(Clone, Debug)]
enum Job {
    Album { key: String, title: String, artist: String, langs: Vec<&'static str>, server: String },
    Artist { key: String, name: String, albums: Vec<String>, langs: Vec<&'static str>, server: String },
}

impl Job {
    fn id(&self) -> (&'static str, String) {
        match self {
            Job::Album { key, .. } => (wi::ALBUM, key.clone()),
            Job::Artist { key, .. } => (wi::ARTIST, key.clone()),
        }
    }
}

enum Answer {
    Album(String, Option<Entry>),
    Artist(String, Option<(Entry, Option<(egui::ColorImage, Option<[u8; 3]>)>)>),
    Failed(&'static str, String),
}

/// What an artist page shows of what was found: the photo's texture and colour (when there is
/// a photo) and the entry (the description, the photo's credit).
pub(crate) struct ArtistShown {
    pub tex: Option<egui::TextureHandle>,
    pub colour: Option<[u8; 3]>,
    pub entry: Entry,
}

type Shared = Arc<(Mutex<(Vec<Job>, bool)>, Condvar)>;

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
    asked: HashSet<(&'static str, String)>,
    failed: HashMap<(&'static str, String), Instant>,
    /// the albums and artists whose whole description is shown (Read more)
    pub expanded: HashSet<String>,
    /// where the last page drew its description, More, the article's link and the picture (tests)
    pub about_rect: Option<Rect>,
    pub more_rect: Option<Rect>,
    pub source_rect: Option<Rect>,
    pub picture_rect: Option<Rect>,
    pub menu_rect: Option<Rect>,
    /// the requests sent (tests)
    pub answers: usize,
    /// the artist whose photo is being chosen in the app's own file window (Android)
    pub photo_for: Option<String>,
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
            lock.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
            cv.notify_all();
        }
    }
}

/// The picture of a PNG as an egui image and the colour of its pixels.
fn decode(png: &[u8]) -> Option<(egui::ColorImage, Option<[u8; 3]>)> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let colour = realhires::jacketcolour::jacket_colour(rgba.as_raw(), w, h);
    Some((egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()), colour))
}

fn work(jobs: Shared, tx: Sender<Answer>, stop: Arc<AtomicBool>, ctx: egui::Context) {
    let store = InfoStore::open(None).ok();
    let mut wiki = wi::WikiClient::new().with_stop(stop.clone());
    loop {
        let job = {
            let (lock, cv) = &*jobs;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            while q.0.is_empty() && !q.1 {
                q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            if q.1 {
                return;
            }
            q.0.pop() // newest first: the page shown now
        };
        let Some(job) = job else { continue };
        let answer = match answer(&job, store.as_ref(), &mut wiki, &stop) {
            Ok(a) => a,
            Err(WebError::Stopped) => return,
            Err(WebError::Failed(_)) => {
                let (kind, key) = job.id();
                Answer::Failed(kind, key)
            }
        };
        if tx.send(answer).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// One ask answered: from the store, else looked up (and kept).
fn answer(
    job: &Job,
    store: Option<&InfoStore>,
    wiki: &mut wi::WikiClient,
    stop: &Arc<AtomicBool>,
) -> Result<Answer, WebError> {
    let now = wi::now();
    match job {
        Job::Album { key, title, artist, langs, server } => {
            if let Some(e) = store.and_then(|s| s.get(wi::ALBUM, key, now)) {
                return Ok(Answer::Album(key.clone(), e.found.then_some(e)));
            }
            let src = Sources::new(server);
            let mut mb = MusicBrainzClient::new(&src.musicbrainz).with_stop(stop.clone());
            let found = wi::album_info(&mut mb, wiki, &src, title, artist, langs)?;
            let e = match &found {
                Some(info) => Entry::about(info, now),
                None => Entry::none(now),
            };
            if let Some(s) = store {
                s.put(wi::ALBUM, key, &e);
            }
            Ok(Answer::Album(key.clone(), found.map(|_| e)))
        }
        Job::Artist { key, name, albums, langs, server } => {
            if let Some(s) = store {
                if let Some(e) = s.get(wi::ARTIST, key, now) {
                    if !e.found {
                        return Ok(Answer::Artist(key.clone(), None));
                    }
                    let png = s.photo_path(&e).and_then(|p| std::fs::read(p).ok());
                    let picture = png.as_deref().and_then(decode);
                    if png.is_none() || picture.is_some() {
                        return Ok(Answer::Artist(key.clone(), Some((e, picture))));
                    }
                    // a photo file that cannot be read: looked up again
                }
            }
            let src = Sources::new(server);
            let mut mb = MusicBrainzClient::new(&src.musicbrainz).with_stop(stop.clone());
            let Some(info) = wi::artist_info(&mut mb, wiki, &src, name, albums, langs)? else {
                if let Some(s) = store {
                    s.put(wi::ARTIST, key, &Entry::none(now));
                }
                return Ok(Answer::Artist(key.clone(), None));
            };
            let picture = info.photo.as_ref().and_then(|p| decode(&p.png));
            let e = match store {
                Some(s) => s.put_artist(key, &info, now),
                None => wi::artist_entry(&info, now),
            };
            Ok(Answer::Artist(key.clone(), Some((e, picture))))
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

impl Player {
    /// Whether the pages show (and look up) photos and descriptions: the setting, and in the
    /// tests only with a fake server, so they never contact the real services.
    pub(crate) fn online_info_on(&self) -> bool {
        #[cfg(test)]
        if wi::test_server().is_none() {
            return false;
        }
        self.scanner.cfg.online_info
    }

    fn webinfo_ask(&mut self, job: Job) {
        let id = job.id();
        if self.webinfo.asked.contains(&id) || self.webinfo.failed.get(&id).is_some_and(|t| t.elapsed() < RETRY_AFTER) {
            return;
        }
        self.webinfo.failed.remove(&id);
        self.webinfo.asked.insert(id);
        if self.webinfo.jobs.is_none() {
            let jobs: Shared = Arc::new((Mutex::new((vec![], false)), Condvar::new()));
            let (tx, rx) = mpsc::channel();
            let (j, stop, ctx) = (jobs.clone(), self.webinfo.stop.clone(), self.ctx.clone());
            let started = std::thread::Builder::new().name("webinfo".into()).spawn(move || work(j, tx, stop, ctx));
            if started.is_err() {
                return;
            }
            self.webinfo.jobs = Some(jobs);
            self.webinfo.rx = Some(rx);
        }
        let Some(jobs) = &self.webinfo.jobs else { return };
        let (lock, cv) = &**jobs;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.0.push(job);
        if q.0.len() > MAX_JOBS {
            let old = q.0.remove(0);
            self.webinfo.asked.remove(&old.id());
        }
        cv.notify_all();
    }

    /// Every frame: the answers of the worker.
    pub(crate) fn webinfo_tick(&mut self) {
        let Some(rx) = &self.webinfo.rx else { return };
        let answers: Vec<Answer> = rx.try_iter().collect();
        for a in answers {
            self.webinfo.answers += 1;
            match a {
                Answer::Album(key, e) => {
                    self.webinfo.albums.insert(key, e);
                }
                Answer::Artist(key, found) => {
                    let shown = found.map(|(entry, picture)| {
                        let (tex, colour) = match picture {
                            Some((img, colour)) => {
                                let name = format!("artist-photo:{key}");
                                (Some(self.ctx.load_texture(name, img, egui::TextureOptions::LINEAR)), colour)
                            }
                            None => (None, None),
                        };
                        ArtistShown { tex, colour, entry }
                    });
                    self.webinfo.artists.insert(key, shown);
                }
                Answer::Failed(kind, key) => {
                    self.webinfo.asked.remove(&(kind, key.clone()));
                    self.webinfo.failed.insert((kind, key), Instant::now());
                }
            }
        }
    }

    /// The description of album `a` when it is known, asking for it the first time.
    pub(crate) fn album_about(&mut self, a: &Album) -> Option<Entry> {
        let first = a.tracks.first()?;
        if !self.online_info_on() || !looked_up(&first.album) || !looked_up(&a.artist) {
            return None;
        }
        let langs = wi::languages(&self.scanner.cfg.language);
        let key = wi::album_key(&a.artist, &first.album, &langs);
        if let Some(e) = self.webinfo.albums.get(&key) {
            return e.clone();
        }
        let server = self.scanner.cfg.musicbrainz_server.clone();
        self.webinfo_ask(Job::Album { key, title: first.album.clone(), artist: a.artist.clone(), langs, server });
        None
    }

    /// What was found about the artist `name` (its photo, its description) when it is known,
    /// asking for it the first time; `albums`: the artist's albums (indexes of `lib.albums`),
    /// whose titles find the artist.
    pub(crate) fn artist_known(&mut self, name: &str, albums: &[usize]) -> Option<&ArtistShown> {
        if !self.online_info_on() || !looked_up(name) {
            return None;
        }
        let langs = wi::languages(&self.scanner.cfg.language);
        let key = wi::artist_key(name, &langs);
        if !self.webinfo.artists.contains_key(&key) {
            let mut list: Vec<&Album> = albums.iter().filter_map(|i| self.lib.albums.get(*i)).collect();
            list.sort_by_key(|a| std::cmp::Reverse(year_of(a)));
            let titles: Vec<String> = list
                .iter()
                .filter_map(|a| a.tracks.first().map(|t| t.album.clone()))
                .filter(|t| looked_up(t))
                .take(wi::ARTIST_ALBUMS)
                .collect();
            let server = self.scanner.cfg.musicbrainz_server.clone();
            let name = name.to_string();
            self.webinfo_ask(Job::Artist { key: key.clone(), name, albums: titles, langs, server });
            return None;
        }
        self.webinfo.artists.get(&key).and_then(Option::as_ref)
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
            (self.ctx.load_texture(id, img, egui::TextureOptions::LINEAR), colour)
        });
        self.webinfo.chosen.insert(path, found.clone());
        found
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
            }
            Err(why) => self.message = Some((why, None)),
        }
    }

    /// Go back to the automatic photo of the artist `name` (or the latest album's cover).
    pub(crate) fn reset_artist_photo(&mut self, name: &str) {
        let dir = self.photos_dir();
        wi::forget_chosen(&dir, name);
        self.webinfo.chosen.remove(&wi::chosen_path(&dir, name));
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

    /// The artist photo's entries of a menu: Choose Photo… and, for a chosen one, Use the
    /// Automatic Photo.
    pub(crate) fn photo_menu(&mut self, ui: &mut Ui, name: &str) {
        if ui.button(tr!("Choose Photo…")).clicked() {
            ui.close();
            self.choose_artist_photo(name);
        }
        if self.artist_chosen(name).is_some() && ui.button(tr!("Use the Automatic Photo")).clicked() {
            self.reset_artist_photo(name);
            ui.close();
        }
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
    fn open_link(&mut self, url: &str) {
        if let Err(why) = crate::web::open_url(url) {
            self.message = Some((tr!("The browser could not be opened: {error}", error = why), None));
        }
    }

    /// An artist page's picture (2.32): the photo the user chose; else the artist's photo,
    /// round, with its credit on hover and its page on a click; else the cover of the artist's
    /// latest album, which opens it.  Its right-click menu chooses the photo.  Returns the
    /// colour of the picture, for the backdrop.
    pub(crate) fn artist_picture(&mut self, ui: &mut Ui, name: &str, albums: &[usize]) -> Option<[u8; 3]> {
        let (rect, resp) = ui.allocate_exact_size(vec2(PICTURE, PICTURE), Sense::click());
        self.webinfo.picture_rect = Some(rect);
        let radius = (PICTURE / 2.0) as u8;
        resp.context_menu(|ui| self.photo_menu(ui, name));
        if let Some((tex, colour)) = self.artist_chosen(name) {
            cover(ui.painter(), rect, Some(&tex), name, radius);
            resp.on_hover_text(tr!("The photo you chose. Right-click it to choose another."));
            return colour;
        }
        let photo = self.artist_known(name, albums).and_then(|k| {
            let credit = wi::photo_credit(&k.entry.author, &k.entry.licence);
            k.tex.clone().map(|tex| (tex, k.colour, k.entry.page.clone(), credit))
        });
        if let Some((tex, colour, url, credit)) = photo {
            cover(ui.painter(), rect, Some(&tex), name, radius);
            let resp = resp.on_hover_text(tr!("Photo: {credit}", credit = credit));
            if resp.hovered() && !url.is_empty() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() && !url.is_empty() {
                self.open_link(&url);
            }
            return colour;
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

    /// An artist (album artist) page's header (2.32), as the album page's: the picture at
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
        let about = self.artist_known(name, albums).map(|k| k.entry.clone()).filter(|e| !e.text.is_empty());
        ui.horizontal(|ui| {
            colour = self.artist_picture(ui, name, albums);
            ui.add_space(22.0);
            ui.vertical(|ui| {
                ui.add_space(if about.is_some() { 10.0 } else { 70.0 });
                let t =
                    ui.add(egui::Label::new(RichText::new(title).font(look::title(28.0)).color(pal.text)).truncate());
                self.group_title_rect = Some(t.rect);
                ui.add(egui::Label::new(RichText::new(sub).color(pal.secondary)).truncate());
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
                    // the artist's menu, and its photo's
                    let menu = ui.menu_button("…", |ui| {
                        self.group_menu(ui, kind, name, true);
                        ui.separator();
                        self.photo_menu(ui, name);
                    });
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
