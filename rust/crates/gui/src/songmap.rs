//! 2.9 (issue #13 item 11, the user's ask of 2026-12-08): the Song Map page, the genre map of
//! Every Noise at Once (`genremap.rs`) to explore.  Every genre's name stands where the map
//! puts it (up more mechanical and electric, down more organic; left denser and more
//! atmospheric, right spikier and bouncier).  The genres the library has are in their map
//! colour and open their genre page with a click; the others are grey, or left out with
//! "Only genres in my library" (the setting `song_map_mine_only`).  The search box finds a
//! genre on the map with the map's suggestions and "Did you mean" (`genretyping.rs`): the
//! map scrolls to it and rings it.
//!
//! The user's own map (`genremap::UserMap`, `genremap.json`): a right-click on a genre
//! renames it on the map (to fit the library's own names: the dialog lists the library's
//! genres without an exact match), gives it the map's name again, or removes a genre the
//! user added; a right-click elsewhere adds a genre of the user's own at that place.  The
//! page's ⋯ menu exports these changes to a file and imports such a file, as layouts are.
//!
//! Properties… (the user's ask of 2026-12-08 16:11 UTC; a genre's right-click here or on the
//! Genres page) shows the jackets of the library's genres that count as the map genre: the
//! one of its exact name and those the user included (rap: Rap and Hip-Hop/Rap).  Its +
//! includes another of the library's genres (`UserMap::include()`), each included jacket's
//! × takes it out again, and a click on a jacket opens that genre's page.  2.9.1: a genre
//! whose name is made of map genres (Hip Hop/Rap: hip hop and rap) counts as each of them,
//! its jacket marked "By its parts" and without an ×.  A map genre that
//! several of the library's genres count as opens Properties with a click.
//!
//! The user's asks of 2026-12-23: a genre of the library that the map does not have stands
//! where its songs sound like it belongs (core `genreplace.rs`, `place_genres()`), with the
//! warning sign of the Genres page before its name (the setting `genre_map_warning`, also in
//! ⋯) and what it is about on hover; adding it at another place, or counting it as a genre of
//! the map, wins.  "Only the map's own genres" (`song_map_original`) shows the map as it came:
//! no genres added or placed, and the map's own names for those the user renamed.
//!
//! No name covers another (the user's report of 2026-12-25, "bug where genres overlap each
//! other"): a genre renamed, added or placed stands at the nearest place where its name has
//! room (core `genreplace::free_places()`), measured with the fonts it is written in.
//!
//! Only the names in view are drawn: the map's genres are kept in order of their place from
//! the top (`SongMapState::laid`, made again only when the map or its fonts change), and the
//! library's genres on the map are worked out only when the library or the map changes.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use egui::{pos2, vec2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use realhires::genremap::{self, GenreMap};
use realhires::i18n::{self, tr_text};
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::library_pages::LibraryEntry;
use crate::look::{self, Palette};
use crate::player::{NameAction, Page, Player};
use crate::phone::PhonePage;

/// The zoom steps of − and +; the page starts at 100 %. Two fingers zoom anywhere between the
/// first and the last (APK 1.2).
pub const ZOOMS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
/// The names' size at 100 %.
const NAME_PX: f32 = 13.0;
/// Room right of the map's last places for their names, and around the map.
const NAME_ROOM: f32 = genremap::NAME_ROOM as f32;
const MARGIN: f32 = 16.0;
/// The warning sign's room before a name, and the sign's middle, in heights of the name.
const MARK: f32 = 1.3;
const MARK_MIDDLE: f32 = 0.65;
/// How much wider a name can be than its letters measured one by one at 100 %.
const SPARE: f64 = 1.03;

pub const NOTE: &str = n_!("Every genre of the Every Noise at Once genre map, where the map puts it: up is more mechanical and electric, down more organic; left is denser and more atmospheric, right spikier and bouncier. The genres of your library are in colour: click one to open it. Right-click a genre to rename it on the map, or an empty place to add a genre of your own there.");

/// The room left of the map when it is narrower than its view (it stands in the middle).
fn map_pad(view: Vec2, zoom: f32) -> f32 {
    let width = (genremap::WIDTH as f32 + NAME_ROOM) * zoom + 2.0 * MARGIN;
    ((view.x - width) / 2.0).max(0.0).floor()
}

/// The map as it is drawn.
struct Laid {
    /// the map's generation, how wide the bold font writes a text, and whether only the map's
    /// own genres are shown
    key: (u64, u32, bool),
    map: Arc<GenreMap>,
    /// the genres in order of their place from the top
    order: Vec<usize>,
    /// the genres whose names stand elsewhere, because they would cover others at their place
    moved: HashMap<usize, (i64, i64)>,
}

impl Laid {
    /// Where the name of the genre `i` is written, in the map's pixels.
    fn place(&self, i: usize) -> (i64, i64) {
        self.moved.get(&i).copied().unwrap_or((self.map.genres[i].left, self.map.genres[i].top))
    }
}

pub struct SongMapState {
    /// the search box's text and the map's help for it
    pub search: String,
    pub help: crate::genretyping::GenreHelp,
    /// the zoom (1.0 = 100 %): a step of `ZOOMS`, or anything between the first and the last
    /// after two fingers pinched the map (APK 1.2, the user's ask of 2026-12-14: "Song map should
    /// be pinchable to zoom in or out")
    pub scale: f32,
    /// the map's scroll offset and view last drawn, and the offset to put it at next (to keep the
    /// place under the fingers, or the view's middle, where it was when the zoom changes); how
    /// far the map last drawn could be scrolled
    offset: Vec2,
    pub(crate) rect: Rect,
    jump: Option<Vec2>,
    end: Vec2,
    /// the genre found by the search (its name on the map): ringed, and scrolled to once
    pub found: Option<String>,
    pub scroll_to: bool,
    /// the map was shown once: the first time it opens at the library's biggest genre on it
    /// (the map's top is nearly empty)
    placed: bool,
    /// the map as it was drawn last (`laid_map()`)
    laid: Option<Arc<Laid>>,
    /// for (library, map) generations: the map's genres the library has, by their index on
    /// the map, each with the library's genres that count as it
    mine: Option<((u64, u64), Arc<HashMap<usize, Vec<String>>>)>,
    /// for (library, moods, the user's map): the library's genres were placed by their sound
    auto_key: Option<(u64, u64, u64)>,
    /// the size of the map's view last drawn (to put a found genre in its middle)
    pub view: Vec2,
    /// the names drawn last, where, and whether the library has them (the tests)
    pub drawn: Vec<(String, Rect, bool)>,
    /// where the search box was drawn last (the tests)
    pub search_rect: Option<Rect>,
    /// where a right-click on the map was, in the map's pixels (Add a Genre Here…)
    pub menu_at: Option<(i64, i64)>,
    /// what Export and Import did
    pub message: String,
    /// the map genre whose Properties window is open (by its name on the map)
    pub props: Option<String>,
    /// where each jacket of the Properties window was drawn last, and its × (the tests)
    pub props_jackets: Vec<(String, Rect, Option<Rect>)>,
    pub props_plus: Option<Rect>,
}

impl Default for SongMapState {
    fn default() -> Self {
        SongMapState {
            search: String::new(),
            help: Default::default(),
            scale: 1.0,
            offset: Vec2::ZERO,
            rect: Rect::NOTHING,
            jump: None,
            end: Vec2::ZERO,
            found: None,
            scroll_to: false,
            placed: false,
            laid: None,
            mine: None,
            auto_key: None,
            view: vec2(800.0, 600.0),
            drawn: vec![],
            search_rect: None,
            menu_at: None,
            message: String::new(),
            props: None,
            props_jackets: vec![],
            props_plus: None,
        }
    }
}

/// A map colour that reads on the theme's background: lighter on a dark one, darker on a
/// light one.
fn readable(c: Color32, dark: bool) -> Color32 {
    if dark {
        look::mix(c, Color32::WHITE, 0.3)
    } else {
        look::mix(c, Color32::BLACK, 0.15)
    }
}

impl Player {
    /// The map with a free place for every name, made again only when the map, its fonts or
    /// "Only the map's own genres" change.
    fn laid_map(&mut self, ctx: &egui::Context) -> Arc<Laid> {
        let original = self.scanner.cfg.song_map_original;
        // (in bold, the wider one: which genres the library has changes more often than the map)
        let font = look::title(NAME_PX);
        let sample = ctx.fonts_mut(|f| "Every Noise at Once".chars().map(|c| f.glyph_width(&font, c)).sum::<f32>());
        let key = (genremap::generation(), sample.to_bits(), original);
        if let Some(l) = self.song_map.laid.as_ref().filter(|l| l.key == key) {
            return l.clone();
        }
        let map = genremap::map();
        let mut moved = HashMap::new();
        if !original {
            let mut widths: HashMap<char, f32> = HashMap::new();
            moved = ctx.fonts_mut(|f| {
                // (the sign keeps its room when it is hidden, so the names stay where they are)
                let mark = (MARK * f.row_height(&font)) as f64;
                realhires::genreplace::free_places(&map, |g| {
                    let width: f32 = g.name.chars().map(|c| *widths.entry(c).or_insert_with(|| f.glyph_width(&font, c))).sum();
                    (if g.auto { mark * SPARE } else { 0.0 }, width as f64 * SPARE)
                })
            });
        }
        let mut laid = Laid { key, order: (0..map.genres.len()).collect(), map, moved };
        let mut order = std::mem::take(&mut laid.order);
        order.sort_by_key(|&i| (laid.place(i).1, laid.place(i).0));
        laid.order = order;
        let laid = Arc::new(laid);
        self.song_map.laid = Some(laid.clone());
        laid
    }

    /// The map's genres the library has, by their index on the map, each with the library's
    /// genres that count as it (worked out only when the library or the map changes).
    pub fn mine_on_map(&mut self) -> Arc<HashMap<usize, Vec<String>>> {
        let key = (self.lib.gen, genremap::generation());
        if let Some((k, m)) = &self.song_map.mine {
            if *k == key {
                return m.clone();
            }
        }
        let map = genremap::map();
        let mut out: HashMap<usize, Vec<String>> = HashMap::new();
        for g in &self.lib.genres {
            if crate::player::is_folder_group("genres", &g.name) {
                continue;
            }
            for i in map.shown_at(&g.name) {
                out.entry(i).or_default().push(g.name.clone());
            }
        }
        let out = Arc::new(out);
        self.song_map.mine = Some((key, out.clone()));
        out
    }

    /// Places the library's genres that the map does not have by how their songs sound
    /// (`genreplace::place()`), again only when the library, the analysis of its songs or the
    /// user's map changed, and not while songs are being analysed.
    pub fn place_genres(&mut self) {
        let key = (self.lib.gen, self.moods_key(), genremap::user_generation());
        if self.song_map.auto_key == Some(key) || self.moods.progress.is_some() {
            return;
        }
        self.song_map.auto_key = Some(key);
        let genres: Vec<realhires::genreplace::Songs> = self
            .lib
            .genres
            .iter()
            .filter(|g| !crate::player::is_folder_group("genres", &g.name))
            .map(|g| (g.name.as_str(), g.tracks.iter().filter_map(|t| self.moods.map.get(&t.path)).map(|m| m.sound.as_slice()).filter(|s| !s.is_empty()).collect()))
            .collect();
        genremap::set_auto(realhires::genreplace::place(&genres));
    }

    /// How many of the library's genres are genres of the map, and how many the app placed.
    fn on_map_and_placed(&self, mine: &HashMap<usize, Vec<String>>) -> (usize, usize) {
        let map = genremap::map();
        let placed = mine.keys().filter(|&&i| map.genres[i].auto).count();
        (mine.len() - placed, placed)
    }

    /// The library's genres without an exact match on the map (the names the Genres page
    /// marks), with their numbers of songs.
    fn genres_off_map(&self) -> Vec<(String, usize)> {
        let map = genremap::map();
        self.lib
            .genres
            .iter()
            .filter(|g| !crate::player::is_folder_group("genres", &g.name) && !map.counts(&g.name))
            .map(|g| (g.name.clone(), g.tracks.len()))
            .collect()
    }

    /// The Library page's Song Map entry.
    pub fn songmap_library_entry(&mut self) -> LibraryEntry {
        let map = genremap::map();
        let mine = self.mine_on_map().iter().filter(|(&i, _)| !map.genres[i].auto).map(|(_, names)| names.len()).sum::<usize>();
        let count = match mine {
            1 => tr!("1 of your genres on the map").to_string(),
            n => tr!("{n} of your genres on the map", n = realhires::stats::thousands(n as i64)),
        };
        LibraryEntry { icon: Icon::Map, name: tr!("Song Map").to_string(), count, page: Page::SongMap }
    }

    /// Finds a genre on the map (as typed, case ignored): rings it and scrolls to it; false
    /// when the map has no genre of that name.
    pub fn find_on_map(&mut self, name: &str) -> bool {
        let Some(g) = genremap::map().find(name).map(|g| g.name.clone()) else { return false };
        self.song_map.search = g.clone();
        self.song_map.found = Some(g);
        self.song_map.scroll_to = true;
        true
    }

    /// The search box's Enter: the genre typed, else the first suggestion, else Did you mean.
    fn search_map(&mut self) {
        let text = self.song_map.search.clone();
        self.song_map.help.refresh(&text);
        let first = self.song_map.help.suggestions.first().cloned().or_else(|| self.song_map.help.did_you_mean.clone());
        if !self.find_on_map(&text) {
            if let Some(f) = first {
                self.find_on_map(&f);
            }
        }
    }

    /// Rename on the Map… (the dialog's OK): the map's genre `name` is called `text` from now on.
    pub fn rename_map_genre(&mut self, name: &str, text: &str) -> Result<(), String> {
        let mut user = genremap::user_map();
        user.rename(name, text)?;
        self.save_user_map(user)?;
        let renamed = |f: &Option<String>| f.as_deref().is_some_and(|f| realhires::musiclib::genre_key(f) == realhires::musiclib::genre_key(name));
        let new = genremap::map().find(text).map(|g| g.name.clone());
        if renamed(&self.song_map.found) {
            self.song_map.found = new.clone();
        }
        if renamed(&self.song_map.props) {
            self.song_map.props = new;
        }
        Ok(())
    }

    /// Properties' + (the dialog's OK): the library's genre `text` counts as the map genre
    /// `genre` too.
    pub fn include_in_map_genre(&mut self, genre: &str, text: &str) -> Result<(), String> {
        let Some(i) = self.lib.find_group("genres", text.trim()) else {
            return Err(tr!("Your library has no genre of that name.").to_string());
        };
        let name = self.lib.genres[i].name.clone();
        let mut user = genremap::user_map();
        user.include(genre, &name)?;
        self.save_user_map(user)
    }

    /// Properties' × on a jacket: `library` no longer counts as the map genre `genre`.
    pub fn exclude_from_map_genre(&mut self, genre: &str, library: &str) {
        let mut user = genremap::user_map();
        let r = user.exclude(genre, library).and_then(|_| self.save_user_map(user));
        if let Err(e) = r {
            self.song_map.message = tr_text(&e);
        }
    }

    /// Opens the Properties window of the map genre `genre` (by its name on the map).
    pub fn open_map_genre_properties(&mut self, genre: &str) {
        self.song_map.props = genremap::map().find(genre).map(|g| g.name.clone());
    }

    /// Properties' +: the dialog lists the library's genres that do not count as `genre`
    /// yet (by number of songs, as the dialog lists names; typing narrows it).
    pub fn ask_include_in_map_genre(&mut self, genre: &str) {
        let map = genremap::map();
        let Some(at) = map.position(genre) else { return };
        let choices: Vec<(String, usize)> = self
            .lib
            .genres
            .iter()
            .filter(|g| !crate::player::is_folder_group("genres", &g.name) && !map.positions_of(&g.name).contains(&at))
            .map(|g| (g.name.clone(), g.tracks.len()))
            .collect();
        let name = map.genres[at].name.clone();
        let prompt = tr!("Which of your genres should count as “{name}” too?", name = name);
        self.ask_name_choosing(tr!("Include a Genre"), &prompt, "", NameAction::IncludeInMapGenre(name), choices);
    }

    /// Add a Genre Here… (the dialog's OK): a genre of the user's own at this place.
    pub fn add_map_genre(&mut self, text: &str, left: i64, top: i64) -> Result<(), String> {
        let mut user = genremap::user_map();
        user.add(text, left, top)?;
        self.save_user_map(user)
    }

    fn save_user_map(&mut self, user: genremap::UserMap) -> Result<(), String> {
        // (For You, the Moods pages and the Genres page's marks follow the map's generation)
        let r = genremap::set_user_map(user);
        r.map_err(|e| tr!("The genre map could not be saved: {error}", error = e.to_string()))
    }

    pub fn export_genre_map_path(&mut self, path: &Path) -> bool {
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        match genremap::user_map().save(path) {
            Ok(()) => {
                self.song_map.message = tr!("Your changes to the genre map were exported to {file}.", file = file);
                true
            }
            Err(e) => {
                self.song_map.message = tr!("The genre map could not be saved: {error}", error = e.to_string());
                false
            }
        }
    }

    /// A genre map file's changes replace the user's own.
    pub fn import_genre_map_path(&mut self, path: &Path) -> bool {
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let read = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| realhires::json::parse(&t).ok())
            .ok_or_else(|| genremap::NOT_A_MAP.to_string())
            .and_then(|v| genremap::UserMap::from_json(&v));
        match read {
            Ok(user) => match self.save_user_map(user) {
                Ok(()) => {
                    self.song_map.message = tr!("The genre map changes of {file} are used now.", file = file);
                    true
                }
                Err(e) => {
                    self.song_map.message = e;
                    false
                }
            },
            Err(e) => {
                self.song_map.message = tr_text(&e);
                false
            }
        }
    }

    fn export_genre_map_dialog(&mut self) {
        let name = format!("{}.json", tr!("Genre Map"));
        if let Some(path) = crate::filepick::FileDialog::new()
            .set_title(tr!("Export your changes to the genre map"))
            .set_file_name(&name)
            .add_filter(tr!("{app} genre map", app = realhires::APP_NAME), &["json"])
            .save_file()
        {
            self.export_genre_map_path(&path);
        }
    }

    fn import_genre_map_dialog(&mut self) {
        if crate::folderbrowse::in_app() {
            self.open_file_browser(crate::folderbrowse::Import::GenreMap, tr!("Import a genre map"), &["json"]);
            return;
        }
        if let Some(path) = crate::filepick::FileDialog::new()
            .set_title(tr!("Import a genre map"))
            .add_filter(tr!("{app} genre map", app = realhires::APP_NAME), &["json"])
            .pick_file()
        {
            self.import_genre_map_path(&path);
        }
    }

    /// Rename on the Map…: the dialog lists the library's genres the map lacks.
    pub fn ask_rename_map_genre(&mut self, name: &str) {
        let prompt = tr!("A new name on the map for “{name}”, such as the name your library uses:", name = name);
        let others = self.genres_off_map();
        self.ask_name_choosing(tr!("Rename on the Genre Map"), &prompt, name, NameAction::RenameMapGenre(name.to_string()), others);
    }

    /// Add a Genre Here…: the dialog lists the library's genres the map lacks.
    pub fn ask_add_map_genre(&mut self, left: i64, top: i64) {
        let others = self.genres_off_map();
        self.ask_name_choosing(tr!("Add a Genre to the Map"), tr!("The genre's name:"), "", NameAction::AddMapGenre(left, top), others);
    }

    /// The Song Map page.
    pub fn songmap_page(&mut self, ui: &mut Ui, pal: &Palette) {
        let only_mine = self.scanner.cfg.song_map_mine_only;
        let mine = self.mine_on_map();
        let (on_map, placed) = self.on_map_and_placed(&mine);
        let total = self.lib.genres.iter().filter(|g| !crate::player::is_folder_group("genres", &g.name)).count();
        // a phone (issue #13 item 9): the note goes into ⋯, the controls wrap under the box
        let phone = crate::phone::is_phone(ui.ctx());
        if phone {
            // (Explore in the Ethical layout, with the profile picture before it)
            let title = if self.state.layout.ethical() { tr!("Explore") } else { tr!("Song Map") };
            self.phone_title(ui, pal, title);
        } else {
            ui.label(RichText::new(tr!("Song Map")).font(look::title(28.0)).color(pal.text));
        }
        ui.add_space(4.0);
        if !phone {
            ui.label(RichText::new(i18n::tr(NOTE)).color(pal.secondary));
        }
        ui.add_space(8.0);
        // the search box with the map's suggestions, the library-only switch, the zoom, ⋯
        let mut search_now = false;
        let box_width = if phone { ui.available_width() } else { 260.0 };
        ui.horizontal_wrapped(|ui| {
            let mut edit = egui::TextEdit::singleline(&mut self.song_map.search)
                .hint_text(tr!("Find a genre on the map"))
                .desired_width(box_width)
                .id_salt("song-map-search");
            if phone {
                edit = edit.margin(egui::Margin { left: 10, right: crate::phone::CLEAR_ROOM, top: 9, bottom: 9 });
            }
            let r = ui.add(edit);
            if phone {
                crate::phone::clear_button(ui, &r, &mut self.song_map.search);
            }
            self.song_map.search_rect = Some(r.rect);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                search_now = true;
            }
            let mut on = only_mine;
            // (a phone's switch, not a computer's checkbox, APK 1.2)
            let changed = if phone { crate::style::switch(ui, &mut on, tr!("Only genres in my library")) } else { ui.checkbox(&mut on, tr!("Only genres in my library")).changed() };
            if changed {
                self.change_settings(|c| c.song_map_mine_only = on);
            }
            let mut on = self.scanner.cfg.song_map_original;
            let changed = if phone { crate::style::switch(ui, &mut on, tr!("Only the map’s own genres")) } else { ui.checkbox(&mut on, tr!("Only the map’s own genres")).changed() };
            if changed {
                self.change_settings(|c| c.song_map_original = on);
            }
            ui.add_space(12.0);
            if crate::style::flat_button(ui, "−", self.song_map.scale > ZOOMS[0] + 0.001).on_hover_text(tr!("Zoom out")).clicked() {
                self.zoom_map(-1);
            }
            ui.label(RichText::new(format!("{} %", (self.song_map.scale * 100.0).round())).color(pal.secondary));
            if crate::style::flat_button(ui, "+", self.song_map.scale < ZOOMS[ZOOMS.len() - 1] - 0.001).on_hover_text(tr!("Zoom in")).clicked() {
                self.zoom_map(1);
            }
            let more = icons::button(ui, Icon::More, 26.0, false, true, tr!("More"));
            // (on a phone popping out as its other menus do, APK 1.2)
            crate::popmenu::menu(&more, false, |ui| {
                if phone {
                    crate::popmenu::note(ui, i18n::tr(NOTE));
                    crate::popmenu::sep(ui);
                }
                let mut marks = self.scanner.cfg.genre_map_warning;
                if crate::popmenu::tick(ui, Icon::Map, tr!("Mark Genres Not on the Map"), &mut marks, true) {
                    self.change_settings(|c| c.genre_map_warning = marks);
                }
                crate::popmenu::sep(ui);
                if crate::popmenu::item(ui, Icon::Folder, tr!("Export My Genre Map…"), true) {
                    self.export_genre_map_dialog();
                    ui.close();
                }
                if crate::popmenu::item(ui, Icon::Folder, tr!("Import a Genre Map…"), true) {
                    self.import_genre_map_dialog();
                    ui.close();
                }
            });
            // the suggestions under the box (a click finds the genre at once)
            let text = self.song_map.search.clone();
            let pos = r.rect.left_bottom() + vec2(0.0, 2.0);
            let picked = egui::Area::new(egui::Id::new("song-map-help"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| self.song_map.help.ui(ui, pal, &text, &r))
                .inner;
            if let Some(name) = picked {
                self.find_on_map(&name);
            }
        });
        if search_now {
            self.search_map();
        }
        let line = if total == 0 {
            String::new()
        } else if !self.scanner.cfg.genre_map_warning {
            // 2.9.1: the warning signs are hidden, so the line does not mention them
            if total == 1 {
                tr!("{n} of your 1 genre is on the map.", n = on_map)
            } else {
                tr!(
                    "{n} of your {total} genres are on the map.",
                    n = realhires::stats::thousands(on_map as i64),
                    total = realhires::stats::thousands(total as i64)
                )
            }
        } else if total == 1 {
            tr!("{n} of your 1 genre is on the map; the Genres page marks the others with a warning sign.", n = on_map)
        } else {
            tr!(
                "{n} of your {total} genres are on the map; the Genres page marks the others with a warning sign.",
                n = realhires::stats::thousands(on_map as i64),
                total = realhires::stats::thousands(total as i64)
            )
        };
        if !line.is_empty() {
            ui.label(RichText::new(line).color(pal.secondary));
        }
        if placed > 0 && !self.scanner.cfg.song_map_original {
            let line = if placed == 1 {
                tr!("1 genre the map does not have is placed by how its songs sound.").to_string()
            } else {
                tr!("{n} genres the map does not have are placed by how their songs sound.", n = realhires::stats::thousands(placed as i64))
            };
            ui.label(RichText::new(line).color(pal.secondary));
        }
        if !self.song_map.message.is_empty() {
            ui.label(RichText::new(&self.song_map.message).color(pal.accent));
        }
        ui.label(RichText::new(tr_text(genremap::CREDIT)).small().color(pal.secondary));
        ui.add_space(6.0);
        self.map_view(ui, pal, &mine, only_mine);
    }

    /// − and +: the next step of `ZOOMS` below or above the zoom, around the view's middle (or
    /// on the genre found, if any).
    fn zoom_map(&mut self, by: i32) {
        let now = self.song_map.scale;
        let z = if by > 0 { ZOOMS.iter().copied().find(|&z| z > now + 0.001) } else { ZOOMS.iter().rev().copied().find(|&z| z < now - 0.001) };
        if let Some(z) = z {
            let middle = if self.song_map.rect.is_positive() { self.song_map.rect.center() } else { pos2(self.song_map.view.x / 2.0, self.song_map.view.y / 2.0) };
            self.zoom_map_about(z, middle, Vec2::ZERO);
            // stay on the genre found, if any
            self.song_map.scroll_to = self.song_map.found.is_some();
        }
    }

    /// Zoom the map to `to`, keeping the place at `at` (on the screen) under it, moved by `pan`.
    fn zoom_map_about(&mut self, to: f32, at: Pos2, pan: Vec2) {
        let sm = &mut self.song_map;
        let (from, view) = (sm.scale, sm.view);
        let to = to.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
        let corner = if sm.rect.is_positive() { sm.rect.min } else { Pos2::ZERO };
        // the map's own pixels under `at`, then where they are at the new zoom
        let edge = |z: f32| vec2(map_pad(view, z) + MARGIN, MARGIN);
        let place = (at - corner + sm.offset - edge(from)) / from;
        let offset = place * to + edge(to) - (at - corner) - pan;
        sm.scale = to;
        sm.jump = Some(offset.max(Vec2::ZERO));
    }

    /// The map itself: the names in view, a click opens a genre of the library, a right-click
    /// the genre's menu or (elsewhere) Add a Genre Here….
    fn map_view(&mut self, ui: &mut Ui, pal: &Palette, mine: &HashMap<usize, Vec<String>>, only_mine: bool) {
        // APK 1.2: two fingers zoom the map around the place between them and move it with them
        let pinch = ui.input(|i| i.multi_touch()).filter(|m| self.song_map.rect.contains(m.center_pos));
        if let Some(m) = pinch {
            if m.zoom_delta != 1.0 || m.translation_delta != Vec2::ZERO {
                self.zoom_map_about(self.song_map.scale * m.zoom_delta, m.center_pos, m.translation_delta);
            }
        }
        let zoom = self.song_map.scale;
        let laid = self.laid_map(ui.ctx());
        let (map, order) = (&laid.map, &laid.order);
        let found = self.song_map.found.as_ref().and_then(|f| map.position(f));
        // the first time: the library's genre on the map with the most songs in the middle
        let mut target = found.filter(|_| self.song_map.scroll_to);
        if !self.song_map.placed && target.is_none() {
            let songs = |names: &Vec<String>| names.iter().filter_map(|n| self.lib.find_group("genres", n)).map(|i| self.lib.genres[i].tracks.len()).sum::<usize>();
            target = mine.iter().max_by_key(|(i, names)| (songs(names), std::cmp::Reverse(**i))).map(|(i, _)| *i);
        }
        self.song_map.placed = true;
        let size = vec2((genremap::WIDTH as f32 + NAME_ROOM) * zoom + 2.0 * MARGIN, genremap::HEIGHT as f32 * zoom + 2.0 * MARGIN + 24.0);
        // 2.9.1 (the user: "center the song map properly"): the view's size is known before
        // the first frame (the map fills the rest of the page), so the genre to show is put
        // in its middle the first time too, and a map narrower than the view (zoomed out)
        // stands in the middle instead of at the left
        let avail = ui.available_size();
        let view = if self.song_map.view.x > 1.0 { self.song_map.view } else { avail };
        let pad_x = map_pad(view, zoom);
        let mut jump = self.song_map.jump.take();
        if let Some((left, top)) = target.map(|i| laid.place(i)) {
            let x = pad_x + MARGIN + left as f32 * zoom + 60.0 * zoom - view.x / 2.0;
            let y = MARGIN + top as f32 * zoom - view.y / 2.0;
            jump = Some(vec2(x.max(0.0), y.max(0.0)));
        }
        let mut area = egui::ScrollArea::both().id_salt("song-map").auto_shrink([false, false]);
        // (egui springs back from an offset beyond the end of the map as it was drawn last, and
        // zooming in makes the map bigger: go as far as that now, and the rest of the way below)
        let first = jump.map(|offset| offset.min(self.song_map.end));
        if let Some(offset) = first {
            area = area.scroll_offset(offset);
        }
        self.song_map.scroll_to = false;
        let dark = ui.visuals().dark_mode;
        let (original, marks) = (self.scanner.cfg.song_map_original, self.scanner.cfg.genre_map_warning);
        let mut open: Option<String> = None;
        let mut props: Option<String> = None;
        let mut drawn = vec![];
        let out = area.show_viewport(ui, |ui, viewport| {
            let (rect, bg) = ui.allocate_exact_size(size + vec2(2.0 * pad_x, 0.0), Sense::click_and_drag());
            let origin = rect.min + vec2(MARGIN + pad_x, MARGIN);
            // drag the map to move around it: at once, without the scroll animation (2.9.1,
            // the user: dragging was sluggish, the map trailed behind the pointer)
            // (not while two fingers pinch it: they move it themselves)
            if bg.dragged() && pinch.is_none() {
                ui.scroll_with_delta_animation(bg.drag_delta(), egui::style::ScrollAnimation::none());
            }
            let view = viewport.translate(rect.min.to_vec2());
            let top = ((viewport.top() - MARGIN) / zoom - 24.0) as i64;
            let bottom = ((viewport.bottom() - MARGIN) / zoom + 2.0) as i64;
            let from = order.partition_point(|&i| laid.place(i).1 < top);
            // (in half points, so a pinch does not lay the letters out at every size between, and
            // never bigger than the zoom asks for: names kept at 8 points at 50 % covered each
            // other)
            let font_px = (NAME_PX * zoom * 2.0).floor() / 2.0;
            let (font, bold) = (look::text(font_px), look::title(font_px));
            let painter = ui.painter().clone();
            for i in order[from..].iter().copied().take_while(|&i| laid.place(i).1 <= bottom) {
                let g = &map.genres[i];
                let (left, top) = laid.place(i);
                let x = origin.x + left as f32 * zoom;
                if x > view.right() || x + NAME_ROOM * zoom < view.left() {
                    continue;
                }
                let have = mine.contains_key(&i);
                if (only_mine && !have || original && (g.added || g.auto)) && found != Some(i) {
                    continue;
                }
                let shown = if original { g.own_name() } else { &g.name };
                let colour = if have { readable(look::parse_hex(&g.colour), dark) } else { pal.secondary.gamma_multiply(0.55) };
                let galley = painter.layout_no_wrap(shown.to_string(), if have { bold.clone() } else { font.clone() }, colour);
                let pos = pos2(x, origin.y + top as f32 * zoom);
                let r = Rect::from_min_size(pos, galley.size());
                let resp = ui.interact(r, ui.id().with(("song-map-genre", i)), Sense::click());
                let mark = if g.auto && marks { MARK * r.height() } else { 0.0 };
                if g.auto && marks {
                    icons::paint_warning(&painter, pos2(r.left() - MARK_MIDDLE * r.height(), r.center().y), r.height(), pal.bg);
                }
                painter.galley(pos, galley, colour);
                if found == Some(i) {
                    let ring = Rect::from_min_max(r.min - vec2(mark, 0.0), r.max).expand(4.0);
                    painter.rect_stroke(ring, CornerRadius::same(6), Stroke::new(2.0, pal.accent), egui::StrokeKind::Outside);
                }
                let resp = if have {
                    if resp.hovered() {
                        painter.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, colour));
                    }
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if g.auto {
                        resp.on_hover_text(tr!("The genre map does not have this genre, so it is placed by how its songs sound. To put it somewhere else, right-click an empty place there and choose Add a Genre Here…"))
                    } else {
                        resp
                    }
                } else {
                    resp.on_hover_text(tr!("Your library has no songs of this genre."))
                };
                // one genre of the library: its page; several: Properties, which shows them all
                if resp.clicked() && have {
                    match mine.get(&i).map(Vec::as_slice) {
                        Some([one]) => open = Some(one.clone()),
                        _ => props = Some(g.name.clone()),
                    }
                }
                crate::popmenu::menu(&resp, true, |ui| self.map_genre_menu(ui, map, i, mine.get(&i).map(Vec::as_slice).unwrap_or(&[])));
                drawn.push((shown.to_string(), r, have));
            }
            if bg.secondary_clicked() || bg.long_touched() {
                if let Some(p) = bg.interact_pointer_pos() {
                    let at = (p - origin) / zoom;
                    self.song_map.menu_at = Some((at.x.round() as i64, at.y.round() as i64));
                }
            }
            crate::popmenu::menu(&bg, true, |ui| {
                if crate::popmenu::item(ui, Icon::Plus, tr!("Add a Genre Here…"), true) {
                    if let Some((left, top)) = self.song_map.menu_at {
                        self.ask_add_map_genre(left, top);
                    }
                    ui.close();
                }
            });
        });
        self.song_map.view = out.inner_rect.size();
        self.song_map.rect = out.inner_rect;
        self.song_map.offset = out.state.offset();
        self.song_map.end = (out.content_size - out.inner_rect.size()).max(Vec2::ZERO);
        self.song_map.jump = jump.map(|offset| offset.min(self.song_map.end)).filter(|&offset| first.is_some_and(|f| (offset - f).max_elem() > 0.5));
        if self.song_map.jump.is_some() {
            // (in the next frame: `request_discard()` would handle the click on + twice)
            ui.ctx().request_repaint();
        }
        // APK 1.2: a finger moving the map sideways moves around the map, never to another tab
        self.phone.no_swipe.push(out.inner_rect);
        self.song_map.drawn = drawn;
        if let Some(name) = open {
            self.go(Page::Group("genres", name));
        }
        if let Some(name) = props {
            self.open_map_genre_properties(&name);
        }
    }

    /// A genre's right-click menu on the map.
    fn map_genre_menu(&mut self, ui: &mut Ui, map: &GenreMap, i: usize, mine: &[String]) {
        let g = &map.genres[i];
        use crate::popmenu::{item, sep};
        if let [name] = mine {
            if item(ui, Icon::Genres, tr!("Open"), true) {
                self.go(Page::Group("genres", name.clone()));
                ui.close();
            }
        }
        if g.auto {
            return; // no genre of the map: nothing to rename or to count as it
        }
        if item(ui, Icon::Info, tr!("Properties…"), true) {
            self.open_map_genre_properties(&g.name);
            ui.close();
        }
        sep(ui);
        if item(ui, Icon::Note, tr!("Rename on the Map…"), true) {
            self.ask_rename_map_genre(&g.name);
            ui.close();
        }
        if let Some(own) = &g.original {
            if item(ui, Icon::Map, &tr!("Use the Map’s Name “{name}”", name = own), true) {
                let mut user = genremap::user_map();
                let r = user.rename(&g.name, own).and_then(|_| self.save_user_map(user));
                if let Err(e) = r {
                    self.song_map.message = tr_text(&e);
                }
                ui.close();
            }
        }
        if g.added && item(ui, Icon::Close, tr!("Remove from the Map"), true) {
            let mut user = genremap::user_map();
            let r = user.remove(&g.name).and_then(|_| self.save_user_map(user));
            if let Err(e) = r {
                self.song_map.message = tr_text(&e);
            }
            ui.close();
        }
    }
}

/// The size of a jacket in the Properties window.
const JACKET: f32 = 120.0;

/// The Properties window of a map genre (one at a time, `SongMapState::props`).
pub fn props_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(name) = p.song_map.props.clone() else { return };
    let map = genremap::map();
    let Some(at) = map.position(&name) else {
        p.song_map.props = None; // renamed elsewhere or removed
        return;
    };
    let g = map.genres[at].clone();
    let mine = p.mine_on_map().get(&at).cloned().unwrap_or_default();
    let mut open = true;
    let mut close = false;
    let mut go: Option<String> = None;
    let mut take_out: Option<String> = None;
    let mut plus = false;
    let mut jackets = vec![];
    let body_max = (ctx.content_rect().height() - 220.0).max(160.0);
    egui::Window::new(tr!("Genre Properties"))
        .id(egui::Id::new("song-map-properties"))
        
        .collapsible(false)
        .resizable(false)
        .default_width(4.0 * (JACKET + 12.0) + 20.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .phone_page(ctx, &mut open, tr!("Genre Properties"))
        .show(ctx, |ui| {
            ui.set_width(4.0 * (JACKET + 12.0));
            ui.label(RichText::new(&g.name).font(look::title(20.0)).color(pal.text));
            let what = if g.added {
                tr!("A genre you added to the Every Noise at Once genre map.").to_string()
            } else if let Some(own) = &g.original {
                tr!("A genre of the Every Noise at Once genre map, which calls it “{name}”.", name = own)
            } else {
                tr!("A genre of the Every Noise at Once genre map.").to_string()
            };
            ui.label(RichText::new(what).color(pal.secondary));
            ui.add_space(10.0);
            ui.label(RichText::new(tr!("Your genres that count as “{name}”:", name = g.name)).strong().color(pal.text));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(body_max).auto_shrink([false, true]).show(ui, |ui| {
                if mine.is_empty() {
                    ui.label(RichText::new(tr!("None of your genres counts as this one yet. Click + to include one.")).color(pal.secondary));
                }
                for row in mine.chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for lib in row {
                            let key = realhires::musiclib::genre_key(lib);
                            let exact = key == realhires::musiclib::genre_key(&g.name);
                            // 2.9.1: a name made of map genres (Hip Hop/Rap) counts here by its
                            // parts, not because it was included, so it has no ×
                            let by_parts = !exact && !g.included.iter().any(|n| realhires::musiclib::genre_key(n) == key);
                            let (rect, resp) = ui.allocate_exact_size(vec2(JACKET, JACKET + 40.0), Sense::click());
                            let crect = Rect::from_min_size(rect.min, vec2(JACKET, JACKET));
                            let idx = p.lib.find_group("genres", lib);
                            let albums = idx.and_then(|i| p.lib.group_albums.get("genres").and_then(|v| v.get(i)).cloned()).unwrap_or_default();
                            let songs = idx.map(|i| p.lib.genres[i].tracks.len()).unwrap_or(0);
                            let painter = ui.painter().clone();
                            p.group_mosaic(&painter, crect, &albums, lib);
                            if resp.hovered() {
                                painter.rect_filled(crect, CornerRadius::same(8), Color32::from_black_alpha(30));
                            }
                            let name_g = crate::pages::elided(ui, lib, look::title(12.5), pal.text, JACKET);
                            painter.galley(pos2(rect.left(), crect.bottom() + 5.0), name_g, pal.text);
                            let sub = crate::player::plural(songs, "song");
                            let sub = if exact {
                                format!("{} · {}", sub, tr!("Same name"))
                            } else if by_parts {
                                format!("{} · {}", sub, tr!("By its parts"))
                            } else {
                                sub
                            };
                            let sub_g = crate::pages::elided(ui, &sub, look::text(11.5), pal.secondary, JACKET);
                            painter.galley(pos2(rect.left(), crect.bottom() + 22.0), sub_g, pal.secondary);
                            // an included genre's × takes it out (the one of the same name stays)
                            let mut x_rect = None;
                            if !exact && !by_parts {
                                let c = crect.right_top() + vec2(-15.0, 15.0);
                                let xr = Rect::from_center_size(c, vec2(22.0, 22.0));
                                let x = ui.interact(xr, ui.id().with(("props-x", lib)), Sense::click());
                                painter.circle_filled(c, 11.0, if x.hovered() { pal.accent } else { Color32::from_black_alpha(150) });
                                icons::paint(&painter, Rect::from_center_size(c, vec2(14.0, 14.0)), Icon::Close, Color32::WHITE);
                                if x.on_hover_text(tr!("Take “{genre}” out of “{name}”", genre = lib, name = g.name)).clicked() {
                                    take_out = Some(lib.clone());
                                }
                                x_rect = Some(xr);
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && take_out.is_none() {
                                go = Some(lib.clone());
                            }
                            jackets.push((lib.clone(), rect, x_rect));
                        }
                    });
                    ui.add_space(8.0);
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let b = crate::pages::pill_button(ui, pal, None, tr!("+ Include a Genre…"), true, true)
                    .on_hover_text(tr!("Count another of your genres as this genre of the map: its songs are placed here, and it loses its warning sign."));
                p.song_map.props_plus = Some(b.rect);
                plus = b.clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::style::flat_button(ui, tr!("Close"), true).clicked() {
                        close = true;
                    }
                });
            });
        });
    p.song_map.props_jackets = jackets;
    if let Some(lib) = take_out {
        p.exclude_from_map_genre(&g.name, &lib);
    }
    if plus {
        p.ask_include_in_map_genre(&g.name);
    }
    if let Some(lib) = go {
        p.song_map.props = None;
        p.go(Page::Group("genres", lib));
        return;
    }
    if !open || close {
        p.song_map.props = None;
    }
}
