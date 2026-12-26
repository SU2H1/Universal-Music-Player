//! A layout of your own in the egui player (2.5, `docs/player-spec.md` item 11e): the
//! layout of `player.json` (`PlayerState::layout`, `realhires::layout`) applied at once.
//!
//! * The sidebar's entries in the layout's order (`sidebar_entries_ui()`, `sidebar_foot_ui()`),
//!   on the left or the right at its width (`Player::ui()`: the panel is resizable and its
//!   width is kept when the pointer lets go); a right-click on it offers Customize Layout….
//! * The playback bar at the top or the bottom (`Player::ui()`), the Library page's entries
//!   (`arrange_library_entries()`), Now Playing's cover on the left or the right
//!   (`pages.rs`), comfortable or compact rows in song lists (`song_row_h()`), and the page
//!   the app starts on (`start_page()`; the page open last is `PlayerState::last_page`,
//!   followed every frame by `layout_tick()`).
//! * Settings → Appearance → Layout (`layout_settings_ui()`) and the Customize Layout window
//!   (`layout_window()`, one at a time): the choices, and the sidebar's and the Library page's
//!   entries as lists with a box per entry, dragged or moved with Up and Down; Reset layout,
//!   Export layout… and Import layout….

use std::collections::HashMap;
use std::path::Path;

use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout as EguiLayout, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_text};
use realhires::json::Value;
use realhires::layout::{self, Layout, Part};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::player::{NameAction, Page, Player};
use crate::phone::PhonePage;

/// The rows of song lists, in pixels: comfortable and compact.
pub const ROW_COMFORTABLE: f32 = 30.0;
pub const ROW_COMPACT: f32 = 22.0;
/// A row of the Customize Layout lists.
const LIST_ROW: f32 = 26.0;

const HINT: &str = "Drag an entry to move it, or use Up and Down; click its box to show or hide it. Library and Settings always stay in the sidebar.";

/// What the player keeps for the layout besides `PlayerState::layout`.
pub struct LayoutUi {
    /// the Customize Layout window (one at a time)
    pub win: Option<LayoutWin>,
    /// what the last reset, export or import said (Settings and the window show it)
    pub message: String,
    /// the sidebar's width is set from the layout in the next frame (at start, after a
    /// reset or an import), else the panel keeps the width it was dragged to
    pub force_width: bool,
    /// where the sidebar was drawn last (also for the width: see `Player::ui()`)
    pub sidebar_rect: Option<Rect>,
    /// the pointer is down and the sidebar's width changed: its edge is being dragged
    pub edge_dragged: bool,
    /// where each sidebar entry was drawn last (tests)
    pub sidebar_rows: Vec<(String, Rect)>,
}

impl Default for LayoutUi {
    fn default() -> Self {
        LayoutUi { win: None, message: String::new(), force_width: true, sidebar_rect: None, edge_dragged: false, sidebar_rows: vec![] }
    }
}

/// The Customize Layout window.
#[derive(Default)]
pub struct LayoutWin {
    /// the selected entry of each list
    pub selected: HashMap<&'static str, String>,
    /// the entry being dragged
    pub drag: Option<(Part, String)>,
    /// where the rows, their boxes, the buttons and the choices were drawn last (tests)
    pub rows: Vec<(Part, String, Rect)>,
    pub boxes: Vec<(Part, String, Rect)>,
    pub buttons: HashMap<&'static str, Rect>,
    pub combos: HashMap<&'static str, Rect>,
    /// the lists' scroll areas as drawn last
    lists: HashMap<&'static str, Rect>,
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Sidebar => "sidebar",
        Part::Library => "library",
    }
}

/// The entry of a page, as the page open last and the Library page's entries name it
/// (None for Settings, Now Playing and Search, which are never started on).
pub fn page_entry(page: &Page) -> Option<String> {
    let k = match page {
        Page::Library => "library",
        Page::AllSongs => "songs",
        Page::Folders(_) => "folders",
        Page::Albums | Page::Album(_) => "albums",
        Page::Artists => "artists",
        Page::AlbumArtists => "album_artists",
        Page::Genres => "genres",
        Page::Years => "years",
        Page::Composers => "composers",
        Page::Group(kind, _) => kind,
        Page::Playlists => "playlists",
        Page::Playlist(id) => return Some(format!("{}{id}", layout::PLAYLIST_PREFIX)),
        Page::Liked => "liked",
        Page::Disliked => "disliked",
        Page::Audiobooks => "audiobooks", // 2.28
        Page::Instrumental => "instrumental",
        Page::RecentlyPlayed => "played",
        Page::Recent => "recent",
        Page::Place(_) | Page::Stats | Page::StatsDetails | Page::MostPlayed | Page::GenrePlays(_) => "stats",
        Page::Tab(name) => return Some(format!("{}{name}", layout::TAB_PREFIX)),
        Page::Moods | Page::Mood(..) => "moods",
        Page::SongMap => "songmap", // 2.9 (item 11)
        Page::Network(_) => "network", // 2.13 (item 10)
        Page::Addon(id) => return Some(format!("{}{id}", layout::ADDON_PREFIX)), // 2.46
        Page::ForYou | Page::Mix(_) => "foryou",
        Page::Quality => "quality",
        Page::Search | Page::NowPlaying | Page::Settings | Page::Home | Page::Equalizer => return None,
    };
    layout::page_key(k).then(|| k.to_string())
}

/// The page an entry opens (None for headings and New Playlist… / New Tab…).
pub fn entry_page(key: &str) -> Option<Page> {
    Some(match key {
        "library" => Page::Library,
        "songs" => Page::AllSongs,
        "folders" => Page::Folders(None),
        "albums" => Page::Albums,
        "artists" => Page::Artists,
        "album_artists" => Page::AlbumArtists,
        "genres" => Page::Genres,
        "years" => Page::Years,
        "composers" => Page::Composers,
        "moods" => Page::Moods,
        "songmap" => Page::SongMap,
        "network" => Page::Network(String::new()),
        "playlists" => Page::Playlists,
        "foryou" => Page::ForYou,
        "liked" => Page::Liked,
        "disliked" => Page::Disliked,
        "audiobooks" => Page::Audiobooks, // 2.28
        "instrumental" => Page::Instrumental,
        "played" => Page::RecentlyPlayed,
        "recent" => Page::Recent,
        "stats" => Page::Stats,
        "quality" => Page::Quality,
        "settings" => Page::Settings,
        k => {
            if let Some(id) = k.strip_prefix(layout::PLAYLIST_PREFIX).filter(|s| !s.is_empty()) {
                Page::Playlist(id.to_string())
            } else if let Some(name) = k.strip_prefix(layout::TAB_PREFIX).filter(|s| !s.is_empty()) {
                Page::Tab(name.to_string())
            } else if let Some(id) = k.strip_prefix(layout::ADDON_PREFIX).filter(|s| !s.is_empty()) {
                Page::Addon(id.to_string()) // 2.46
            } else {
                return None;
            }
        }
    })
}

/// The icon of an entry (the sidebar's own).
pub fn entry_icon(key: &str) -> Icon {
    match key {
        "library" => Icon::Library,
        "songs" => Icon::Note,
        "folders" => Icon::Folder,
        "albums" | "recent" => Icon::Albums,
        "artists" => Icon::Person,
        "album_artists" => Icon::People,
        "genres" => Icon::Genres,
        "years" => Icon::Calendar,
        "composers" => Icon::Composer,
        "moods" => Icon::Mood,
        "songmap" => Icon::Map,
        "network" => Icon::Network,
        "playlists" | "new_playlist" => Icon::Playlist,
        "foryou" => Icon::Sparkle,
        "liked" => Icon::Heart,
        "disliked" => Icon::ThumbDown,
        "audiobooks" => Icon::Book, // 2.28
        "instrumental" => Icon::Keys,
        "played" => Icon::Clock,
        "stats" => Icon::Chart,
        "quality" => Icon::Check,
        "settings" => Icon::Gear,
        "new_tab" => Icon::Filter,
        k if k.starts_with(layout::TAB_PREFIX) => Icon::Filter,
        _ => Icon::Note,
    }
}

impl Player {
    /// The icon of an entry, an add-on's own included (2.46; 2.52: the one it names).
    pub(crate) fn icon_of(&self, key: &str) -> Icon {
        match key.strip_prefix(layout::ADDON_PREFIX) {
            Some(id) => {
                let of = self.addons.list.entry(id).map(|e| &e.manifest);
                // (the microphone is Karaoke's, which names none)
                let other = if of.is_none_or(|m| m.stage) { Icon::Microphone } else { Icon::Note };
                of.and_then(|m| icons::named(&m.icon)).unwrap_or(other)
            }
            None => entry_icon(key),
        }
    }

    // ---- what there is -------------------------------------------------------------
    pub fn sidebar_available(&self) -> Vec<String> {
        let ids: Vec<&str> = self.state.playlists.iter().map(|p| p.id.as_str()).collect();
        layout::with_addons(layout::sidebar_entries(&ids, &self.tab_names()), &self.entry_addons())
    }

    pub fn library_available(&self) -> Vec<String> {
        layout::with_addons(layout::library_entries(&self.tab_names()), &self.entry_addons())
    }

    /// The rows of song lists: comfortable or compact (Settings → Appearance → Layout).
    pub fn song_row_h(&self) -> f32 {
        if self.state.layout.compact() {
            ROW_COMPACT
        } else {
            ROW_COMFORTABLE
        }
    }

    pub fn cover_right(&self) -> bool {
        self.state.layout.cover_right()
    }

    /// An entry's name as the lists show it (translated; a playlist's or a tab's own name).
    pub fn entry_label(&self, key: &str) -> String {
        if let Some(id) = key.strip_prefix(layout::PLAYLIST_PREFIX) {
            return self.state.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_else(|| key.to_string());
        }
        if let Some(name) = key.strip_prefix(layout::TAB_PREFIX) {
            return name.to_string();
        }
        if let Some(id) = key.strip_prefix(layout::ADDON_PREFIX) {
            return self.addons.list.entry(id).map(|e| e.manifest.name.clone()).unwrap_or_else(|| id.to_string());
        }
        match layout::entry_name(key) {
            "" => key.to_string(),
            n => i18n::tr(n).to_string(),
        }
    }

    /// Whether the sidebar's entry is the one of the page shown (an album page belongs to Albums…).
    pub(crate) fn sidebar_selected(&self, key: &str) -> bool {
        match (key, &self.page) {
            ("albums", Page::Album(_)) | ("folders", Page::Folders(_)) | ("moods", Page::Mood(..)) => true,
            ("foryou", Page::Mix(_)) | ("stats", Page::StatsDetails) => true,
            _ => entry_page(key).is_some_and(|p| p == self.page),
        }
    }

    // ---- the start page and the page open last ---------------------------------------
    /// The page to start on (Library when the chosen entry or the page open last is gone).
    pub fn start_page(&self) -> Page {
        let key = layout::start_page(&self.state.layout, &self.state.last_page, &self.sidebar_available());
        entry_page(&key).unwrap_or(Page::Library)
    }

    /// Every frame: the page shown is kept as the page open last (saved with the player state).
    pub fn layout_tick(&mut self) {
        if let Some(k) = page_entry(&self.page) {
            if k != self.state.last_page {
                self.state.last_page = k;
                self.state_dirty = true;
            }
        }
    }

    // ---- changes -------------------------------------------------------------------
    /// A new layout, applied at once (egui draws every frame) and saved.
    pub fn set_layout(&mut self, new: Layout) {
        let new = new.cleaned();
        if new == self.state.layout {
            return;
        }
        if new.sidebar_width != self.state.layout.sidebar_width {
            self.layout_ui.force_width = true;
        }
        self.state.layout = new;
        self.save_state();
    }

    /// 2.11: another built-in style (Settings → Appearance → Layout → Style, Customize Layout):
    /// the layout's other choices are kept, and the style's own theme is chosen (it stays
    /// interchangeable: any theme can be chosen afterwards and is kept).
    pub fn set_style(&mut self, style: &str) {
        if style == self.state.layout.style || !layout::STYLES.contains(&style) {
            return;
        }
        self.layout_ui.force_width = true;
        self.set_layout(layout::with_style(&self.state.layout, style));
        if let Some(theme) = layout::style_theme(style) {
            self.set_theme(theme);
        }
        let shown = layout::STYLE_LABELS.iter().find(|(k, _)| *k == style).map(|(_, n)| i18n::tr(n)).unwrap_or(style);
        self.layout_ui.message = tr!("The {style} layout is used now.", style = shown);
    }

    pub fn change_layout(&mut self, name: &str, value: Value) {
        if let Some(new) = layout::set_value(&self.state.layout, name, &value) {
            self.set_layout(new);
        }
    }

    /// The Library page's entries as the layout shows them (in its order).
    pub fn arrange_library_entries(&self, out: Vec<crate::library_pages::LibraryEntry>) -> Vec<crate::library_pages::LibraryEntry> {
        let keyed: Vec<(String, crate::library_pages::LibraryEntry)> =
            out.into_iter().filter_map(|e| page_entry(&e.page).map(|k| (k, e))).collect();
        let keys: Vec<String> = keyed.iter().map(|(k, _)| k.clone()).collect();
        let mut by_key: HashMap<String, crate::library_pages::LibraryEntry> = keyed.into_iter().collect();
        layout::shown_library(&self.state.layout, &keys).into_iter().filter_map(|k| by_key.remove(&k)).collect()
    }

    /// A tab was renamed: its place in the lists, whether it is shown, the start page and the
    /// page open last follow it.
    pub fn layout_tab_renamed(&mut self, old: &str, new: &str) {
        let lay = layout::rename_tab(&self.state.layout, old, new);
        let last = self.state.last_page.clone();
        if old != new && last == format!("{}{old}", layout::TAB_PREFIX) {
            self.state.last_page = format!("{}{new}", layout::TAB_PREFIX);
        }
        if lay != self.state.layout || last != self.state.last_page {
            self.state.layout = lay;
            self.save_state();
        }
    }

    // ---- Reset, Export, Import -----------------------------------------------------------
    pub fn reset_layout(&mut self) {
        self.layout_ui.message = tr!("The layout is the default one again.").to_string();
        self.layout_ui.force_width = true;
        self.set_layout(Layout::default());
    }

    pub fn export_layout_path(&mut self, path: &Path) -> bool {
        match layout::export_layout(&self.state.layout, path) {
            Ok(_) => {
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                self.layout_ui.message = tr!("The layout was exported to {file}.", file = file);
                true
            }
            Err(e) => {
                self.layout_ui.message = tr_text(&e.0);
                false
            }
        }
    }

    /// A layout file's layout, applied at once.
    pub fn import_layout_path(&mut self, path: &Path) -> bool {
        match layout::import_layout(path) {
            Ok(new) => {
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                self.layout_ui.message = tr!("The layout of {file} is used now.", file = file);
                self.layout_ui.force_width = true;
                // 2.11: a layout of another style brings that style's theme (as choosing it does)
                let theme = (new.style != self.state.layout.style).then(|| layout::style_theme(&new.style)).flatten();
                self.set_layout(new);
                if let Some(theme) = theme {
                    self.set_theme(theme);
                }
                true
            }
            Err(e) => {
                self.layout_ui.message = tr_text(&e.0);
                false
            }
        }
    }

    fn export_layout_dialog(&mut self) {
        let name = format!("{}.json", tr!("Layout"));
        if let Some(path) = crate::filepick::FileDialog::new()
            .set_title(tr!("Export the layout"))
            .set_file_name(&name)
            .add_filter(tr!("{app} layout", app = realhires::APP_NAME), &["json"])
            .save_file()
        {
            self.export_layout_path(&path);
        }
    }

    fn import_layout_dialog(&mut self) {
        if crate::folderbrowse::in_app() {
            self.open_file_browser(crate::folderbrowse::Import::Layout, tr!("Import a layout"), &["json"]);
            return;
        }
        if let Some(path) = crate::filepick::FileDialog::new()
            .set_title(tr!("Import a layout"))
            .add_filter(tr!("{app} layout", app = realhires::APP_NAME), &["json"])
            .pick_file()
        {
            self.import_layout_path(&path);
        }
    }

    /// Customize Layout (Settings → Appearance → Layout, a right-click on the sidebar); one at a time.
    pub fn customize_layout(&mut self) {
        if self.layout_ui.win.is_none() {
            self.layout_ui.win = Some(LayoutWin::default());
        }
    }

    /// Customize Layout… in a menu (the sidebar's right-click).
    pub fn layout_menu_item(&mut self, ui: &mut Ui) {
        if ui.button(tr!("Customize Layout…")).clicked() {
            self.customize_layout();
            ui.close();
        }
    }

    // ---- the sidebar ---------------------------------------------------------------
    /// The sidebar's list (in its scroll area): the entries the layout shows, in its order.
    pub fn sidebar_entries_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        self.tab_hits.sidebar.clear();
        self.layout_ui.sidebar_rows.clear();
        let keys = layout::shown_sidebar(&self.state.layout, &self.sidebar_available());
        for key in keys {
            if layout::is_heading(&key) {
                ui.add_space(8.0);
                ui.label(RichText::new(i18n::tr(layout::entry_name(&key))).font(look::title(11.5)).color(pal.secondary));
                ui.add_space(2.0);
                continue;
            }
            let label = self.entry_label(&key);
            self.sidebar_entry(ui, pal, &key, &label);
        }
    }

    /// One entry of the sidebar, named `label`: a playlist or a tab with its colour label and
    /// its menu, or a page; a right click offers Customize Layout… (2.11: the Ethical
    /// sidebar draws its entries with this too).
    pub(crate) fn sidebar_entry(&mut self, ui: &mut Ui, pal: &Palette, key: &str, label: &str) {
        let key = key.to_string();
        let label = label.to_string();
        let selected = self.sidebar_selected(&key);
        if let Some(id) = key.strip_prefix(layout::PLAYLIST_PREFIX).map(str::to_string) {
            // 2.3: its colour label after the name, and its menu on a right click
            let resp = crate::player::sidebar_item_dot(ui, pal, Icon::Note, &label, selected, self.label_of("playlist", &id));
            self.layout_ui.sidebar_rows.push((key.clone(), resp.rect));
            if resp.clicked() {
                self.go(Page::Playlist(id.clone()));
            }
            resp.context_menu(|ui| {
                self.playlist_menu(ui, &id);
                ui.separator();
                self.layout_menu_item(ui);
            });
            return;
        }
        if let Some(name) = key.strip_prefix(layout::TAB_PREFIX).map(str::to_string) {
            // 2.3: the custom tabs, with their menu on a right click
            let r = crate::player::sidebar_item_dot(ui, pal, Icon::Filter, &name, selected, self.label_of("tab", &name));
            self.tab_hits.sidebar.push((name.clone(), r.rect));
            self.layout_ui.sidebar_rows.push((key.clone(), r.rect));
            if r.clicked() {
                self.go(Page::Tab(name.clone()));
            }
            r.context_menu(|ui| {
                self.tab_menu(ui, &name);
                ui.separator();
                self.layout_menu_item(ui);
            });
            return;
        }
        let resp = crate::player::sidebar_item_dot(ui, pal, self.icon_of(&key), &label, selected, None);
        self.layout_ui.sidebar_rows.push((key.clone(), resp.rect));
        if key == "new_tab" {
            self.tab_hits.new_tab = Some(resp.rect);
        }
        if resp.clicked() {
            self.open_entry(&key);
        }
        resp.context_menu(|ui| self.layout_menu_item(ui));
    }

    /// What a click on a sidebar entry does (2.11: the Skin Head layout's More menu too):
    /// New Playlist… and New Tab… ask for a name, any other entry opens its page.
    pub(crate) fn open_entry(&mut self, key: &str) {
        match key {
            "new_playlist" => self.ask_name(tr!("New Playlist"), tr!("New Playlist"), NameAction::NewPlaylist(vec![])),
            "new_tab" => self.new_tab(),
            k => {
                if let Some(page) = entry_page(k) {
                    // the library's own pages (the sidebar's entries before Playlists) start a new way back
                    if k == "library" || layout::SIDEBAR.iter().take_while(|(x, _)| *x != "head:playlists").any(|(x, _)| *x == k) {
                        self.back.clear();
                    }
                    self.go(page);
                }
            }
        }
    }

    /// The bottom of the sidebar (in a bottom-up layout): Settings, and above it Quality Check
    /// unless the layout hides it.
    pub fn sidebar_foot_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let foot = layout::shown_foot(&self.state.layout);
        for key in foot.iter().rev() {
            let resp = crate::player::sidebar_item_dot(ui, pal, entry_icon(key), &self.entry_label(key), self.sidebar_selected(key), None);
            self.layout_ui.sidebar_rows.push((key.to_string(), resp.rect));
            if resp.clicked() {
                if let Some(page) = entry_page(key) {
                    self.go(page);
                }
            }
            resp.context_menu(|ui| self.layout_menu_item(ui));
        }
    }

    // ---- Settings → Appearance → Layout -----------------------------------------------
    pub fn layout_settings_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Layout")).font(look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr!("The style (Standard; Mainstream: an icon rail, chips on the Library page and its own theme; Ethical: a sidebar in sections, a Home of rows, full screen in the jacket's colour and its own theme; Skin Head: a top bar of Home, Library and More instead of the sidebar, and its own theme), where the sidebar, the playback bar and Now Playing's cover are, how tall the rows of song lists are, which entries the sidebar and the Library page show, and the page the app starts on."))
                    .color(pal.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let mut combos = HashMap::new();
        egui::Grid::new("layout-settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            for row in 0..CHOICES {
                self.choice_cell(ui, pal, row, &mut combos);
                ui.end_row();
            }
        });
        // APK 1.1: a phone's tabs at the foot (`phonetabs.rs`)
        if crate::phone::is_phone(ui.ctx()) {
            self.phone_tabs_chooser(ui, pal);
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!("The sidebar is {n} pixels wide; drag its edge to change it.", n = self.state.layout.sidebar_width))
                .small()
                .color(pal.secondary),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(RichText::new(tr!("Customize Layout…")).strong()).clicked() {
                self.customize_layout();
            }
            if ui.button(tr!("Reset layout")).clicked() {
                self.reset_layout();
            }
            if ui.button(tr!("Export layout…")).clicked() {
                self.export_layout_dialog();
            }
            if ui.button(tr!("Import layout…")).clicked() {
                self.import_layout_dialog();
            }
        });
        if !self.layout_ui.message.is_empty() {
            ui.label(RichText::new(&self.layout_ui.message).small().color(pal.accent));
        }
    }

    /// One choice: its label and its menu (row 0..CHOICES: 2.11's style, sidebar, playback bar,
    /// cover, rows, start page, a phone's full-screen cover and its seek bar).
    fn choice_cell(&mut self, ui: &mut Ui, pal: &Palette, row: usize, combos: &mut HashMap<&'static str, Rect>) {
        let lay = self.state.layout.clone();
        let (name, label, options): (&'static str, &str, Vec<(String, String)>) = match row {
            0 => ("style", tr!("Style"), pairs(&layout::STYLE_LABELS)),
            1 => ("sidebar_side", tr!("Sidebar"), pairs(&layout::SIDE_LABELS)),
            2 => ("bar", tr!("Playback bar"), pairs(&layout::BAR_LABELS)),
            3 => ("cover", tr!("Now Playing cover"), pairs(&layout::COVER_LABELS)),
            4 => ("rows", tr!("Song lists"), pairs(&layout::ROW_LABELS)),
            6 => ("phone_cover", tr!("Full-screen cover on a phone"), pairs(&layout::PHONE_COVER_LABELS)),
            // (Android 1.3.0: the waveform with Play in its middle, or the thin bar of before)
            7 => ("phone_seek", tr!("Full-screen seek bar on a phone"), pairs(&layout::PHONE_SEEK_LABELS)),
            _ => {
                let opts = layout::start_choices(&self.sidebar_available())
                    .into_iter()
                    .map(|k| {
                        let shown = match k.as_str() {
                            "library" => tr!("Library").to_string(),
                            "last" => i18n::tr(layout::START_LAST_LABEL).to_string(),
                            _ => self.entry_label(&k),
                        };
                        (k, shown)
                    })
                    .collect();
                ("start", tr!("Start page"), opts)
            }
        };
        let current = match name {
            "style" => lay.style.clone(),
            "sidebar_side" => lay.sidebar_side.clone(),
            "bar" => lay.bar.clone(),
            "cover" => lay.cover.clone(),
            "rows" => lay.rows.clone(),
            "phone_cover" => lay.phone_cover.clone(),
            "phone_seek" => lay.phone_seek.clone(),
            _ => lay.start.clone(),
        };
        ui.label(RichText::new(label).color(pal.secondary));
        let shown = options.iter().find(|(v, _)| *v == current).map(|(_, s)| s.clone()).unwrap_or_default();
        let mut chosen = None;
        let r = egui::ComboBox::from_id_salt(("layout-choice", name)).selected_text(shown).width(200.0).show_ui(ui, |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (v, s) in &options {
                    if ui.selectable_label(*v == current, s).clicked() {
                        chosen = Some(v.clone());
                    }
                }
            });
        });
        combos.insert(name, r.response.rect);
        if let Some(v) = chosen {
            if name == "style" {
                self.set_style(&v);
            } else {
                self.change_layout(name, Value::Str(v));
            }
        }
    }
}

/// The rows of choices in Settings → Appearance → Layout and in Customize Layout.
const CHOICES: usize = 8;

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(v, s)| (v.to_string(), i18n::tr(s).to_string())).collect()
}

/// A box (shown or hidden) at `rect`.
fn paint_box(ui: &Ui, pal: &Palette, rect: Rect, on: bool, fixed: bool) {
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(4), if fixed { pal.disabled } else { pal.accent });
        // the check mark: two strokes (egui's miter joins spike at a sharp corner)
        let pts = [pos2(rect.left() + 4.0, rect.center().y), pos2(rect.left() + 7.0, rect.bottom() - 4.5), pos2(rect.right() - 3.5, rect.top() + 4.0)];
        let stroke = Stroke::new(2.0, pal.on_accent);
        p.line_segment([pts[0], pts[1]], stroke);
        p.line_segment([pts[1], pts[2]], stroke);
    } else {
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, pal.secondary), egui::StrokeKind::Inside);
    }
}

/// One of the Customize Layout lists.
fn entry_list(ui: &mut Ui, p: &mut Player, pal: &Palette, w: &mut LayoutWin, part: Part, height: f32) {
    let name = part_name(part);
    let available = match part {
        Part::Sidebar => p.sidebar_available(),
        Part::Library => p.library_available(),
    };
    let mut rows = layout::rows(&p.state.layout, part, &available);
    let movable = rows.len();
    if part == Part::Sidebar {
        // Quality Check and Settings, at the bottom (they are not moved)
        let foot = layout::shown_foot(&p.state.layout);
        rows.extend(layout::FOOT.iter().map(|(k, _)| (k.to_string(), foot.contains(k))));
    }
    let mut toggle: Option<(String, bool)> = None;
    let mut select: Option<String> = None;
    let mut moved: Option<(String, usize)> = None;
    let dragging = w.drag.as_ref().filter(|(dp, _)| *dp == part).map(|(_, k)| k.clone());
    let out = egui::ScrollArea::vertical().id_salt(("layout-list", name)).min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        for (i, (key, on)) in rows.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, LIST_ROW), if i < movable { Sense::click_and_drag() } else { Sense::click() });
            let boxr = Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(16.0, 16.0));
            let box_resp = ui.interact(boxr.expand(3.0), ui.scope_id().with(("layout-box", name, key.as_str())), Sense::click());
            let sel = w.selected.get(name) == Some(key) || dragging.as_deref() == Some(key.as_str());
            if sel {
                ui.painter().rect_filled(rect, CornerRadius::same(5), pal.selection);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(5), pal.row_hover);
            }
            if part == Part::Sidebar && i == movable {
                ui.painter().line_segment([rect.left_top() + vec2(6.0, 0.0), rect.right_top() - vec2(6.0, 0.0)], Stroke::new(0.5, pal.separator));
            }
            let fixed = layout::ALWAYS.contains(&key.as_str());
            paint_box(ui, pal, boxr, *on, fixed);
            let color = if *on { pal.text } else { pal.secondary };
            if layout::is_heading(key) {
                let text = tr!("Heading: {name}", name = i18n::tr(layout::entry_name(key)));
                let g = elided(ui, &text, look::title(11.5), pal.secondary, width - 40.0);
                ui.painter().galley(pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0), g, pal.secondary);
            } else {
                let mut text = p.entry_label(key);
                if i >= movable {
                    text = tr!("{name} (at the bottom)", name = text);
                }
                icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 40.0, rect.center().y), vec2(15.0, 15.0)), p.icon_of(key), if *on { pal.accent } else { pal.secondary });
                let g = elided(ui, &text, look::text(13.0), color, width - 62.0);
                ui.painter().galley(pos2(rect.left() + 54.0, rect.center().y - g.size().y / 2.0), g, color);
            }
            w.rows.push((part, key.clone(), rect));
            w.boxes.push((part, key.clone(), boxr));
            if box_resp.clicked() {
                if !fixed {
                    toggle = Some((key.clone(), !*on));
                }
            } else if resp.clicked() {
                select = Some(key.clone());
            }
            if resp.drag_started() && i < movable {
                w.drag = Some((part, key.clone()));
                select = Some(key.clone());
            }
            // dragging: the entry moves to the row under the pointer
            if let (Some(d), Some(pos)) = (dragging.as_deref(), ui.ctx().pointer_latest_pos()) {
                if i < movable && d != key && rect.contains(pos) {
                    moved = Some((d.to_string(), i));
                }
            }
        }
        // near the list's top or bottom edge a drag scrolls it
        if let (Some(_), Some(pos)) = (dragging.as_ref(), ui.ctx().pointer_latest_pos()) {
            let clip = ui.clip_rect();
            if pos.y < clip.top() + 16.0 && pos.y > clip.top() - 40.0 {
                ui.scroll_with_delta(vec2(0.0, 6.0));
                ui.ctx().request_repaint();
            } else if pos.y > clip.bottom() - 16.0 && pos.y < clip.bottom() + 40.0 {
                ui.scroll_with_delta(vec2(0.0, -6.0));
                ui.ctx().request_repaint();
            }
        }
    });
    w.lists.insert(name, out.inner_rect);
    if let Some((key, on)) = toggle {
        p.set_layout(layout::set_shown(&p.state.layout, part, &key, on));
    }
    if let Some(key) = select {
        w.selected.insert(name, key);
    }
    if let Some((key, to)) = moved {
        // while dragging the order changes in the window at once; it is saved when the drag ends
        p.state.layout = layout::move_to(&p.state.layout, part, &available, &key, to as i64);
    }
    // Up and Down for the selected entry
    let keys: Vec<String> = rows[..movable].iter().map(|(k, _)| k.clone()).collect();
    let at = w.selected.get(name).and_then(|k| keys.iter().position(|x| x == k));
    ui.horizontal(|ui| {
        let up = ui.add_enabled(at.is_some_and(|i| i > 0), egui::Button::new(tr!("Up")));
        let down = ui.add_enabled(at.is_some_and(|i| i + 1 < keys.len()), egui::Button::new(tr!("Down")));
        w.buttons.insert(if part == Part::Sidebar { "sidebar-up" } else { "library-up" }, up.rect);
        w.buttons.insert(if part == Part::Sidebar { "sidebar-down" } else { "library-down" }, down.rect);
        let delta = if up.clicked() { -1 } else if down.clicked() { 1 } else { 0 };
        if let (Some(i), true) = (at, delta != 0) {
            p.set_layout(layout::move_entry(&p.state.layout, part, &available, &keys[i], delta));
        }
    });
}

/// The Customize Layout window (drawn every frame while it is open); returns whether it is open.
pub fn layout_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(mut w) = p.layout_ui.win.take() else { return false };
    let mut open = true;
    let mut done = false;
    let screen = ctx.content_rect();
    // never wider or taller than the screen (the CI runners' are 1024 x 768): the lists shrink and scroll
    let width = (screen.width() - 40.0).clamp(320.0, 860.0);
    let max_height = (screen.height() - 40.0).max(300.0);
    let list_h = (screen.height() - 360.0).clamp(110.0, 440.0);
    w.rows.clear();
    w.boxes.clear();
    w.buttons.clear();
    egui::Window::new(tr!("Customize Layout"))
        .id(egui::Id::unique("player-layout-window"))
        
        .collapsible(false)
        .resizable(false)
        .min_width(width)
        .max_width(width)
        .max_height(max_height)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, tr!("Customize Layout"))
        .show(ctx, |ui| {
            ui.set_width(width - 20.0);
            let mut combos = HashMap::new();
            egui::Grid::new("layout-window-choices").num_columns(4).spacing([12.0, 8.0]).show(ui, |ui| {
                for row in 0..CHOICES {
                    p.choice_cell(ui, pal, row, &mut combos);
                    if row % 2 == 1 || row >= 4 {
                        ui.end_row();
                    }
                }
            });
            w.combos = combos;
            ui.label(
                RichText::new(tr!("The sidebar is {n} pixels wide; drag its edge to change it.", n = p.state.layout.sidebar_width))
                    .small()
                    .color(pal.secondary),
            );
            ui.add_space(8.0);
            ui.columns(2, |cols| {
                for (col, (part, title)) in cols.iter_mut().zip([(Part::Sidebar, tr!("Sidebar entries")), (Part::Library, tr!("Library page entries"))]) {
                    col.label(RichText::new(title).strong());
                    entry_list(col, p, pal, &mut w, part, list_h);
                }
            });
            ui.add(egui::Label::new(RichText::new(i18n::tr(HINT)).small().color(pal.secondary)).wrap());
            if !p.layout_ui.message.is_empty() {
                ui.add(egui::Label::new(RichText::new(&p.layout_ui.message).small().color(pal.accent)).wrap());
            }
            ui.separator();
            ui.horizontal(|ui| {
                let r = ui.button(tr!("Reset layout"));
                w.buttons.insert("Reset layout", r.rect);
                if r.clicked() {
                    p.reset_layout();
                }
                let r = ui.button(tr!("Export layout…"));
                w.buttons.insert("Export layout…", r.rect);
                if r.clicked() {
                    p.export_layout_dialog();
                }
                let r = ui.button(tr!("Import layout…"));
                w.buttons.insert("Import layout…", r.rect);
                if r.clicked() {
                    p.import_layout_dialog();
                }
                ui.with_layout(EguiLayout::right_to_left(Align::Center), |ui| {
                    let r = ui.button(RichText::new(tr!("Done")).strong());
                    w.buttons.insert("Done", r.rect);
                    if r.clicked() {
                        done = true;
                    }
                });
            });
        });
    // a drag ends with the pointer's release: the order it made is saved
    if w.drag.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
        w.drag = None;
        p.save_state();
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.egui_wants_keyboard_input() {
        done = true;
    }
    if done {
        open = false;
    }
    if open {
        p.layout_ui.win = Some(w);
    } else {
        if w.drag.is_some() {
            p.save_state();
        }
        p.layout_ui.win = None;
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2};
    use realhires::settings::Settings;
    use realhires::{musiclib, playerstate};
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    type Texts = Vec<(String, Rect)>;

    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
        fn walk(shape: &egui::Shape, out: &mut Texts) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
        let output = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
        for _ in 0..4 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![])
    }

    fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(W / 2.0, 6.0))]);
        settle(ctx, p);
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        press(ctx, p, at, PointerButton::Primary);
    }

    /// A drag with the primary button from `a` to `b`.
    fn drag(ctx: &egui::Context, p: &mut Player, a: Pos2, b: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(a)]);
        run(ctx, p, vec![Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        for k in 1..=8 {
            run(ctx, p, vec![Event::PointerMoved(a.lerp(b, k as f32 / 8.0))]);
        }
        run(ctx, p, vec![Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        run(ctx, p, vec![Event::PointerMoved(pos2(W / 2.0, 6.0))]);
        settle(ctx, p);
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn find(texts: &Texts, text: &str) -> Option<Rect> {
        texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// The window titled `title`: its rectangle (the area of the layer its title is on).
    fn window(ctx: &egui::Context, texts: &Texts, title: &str) -> Option<Rect> {
        texts.iter().filter(|(t, _)| t == title).find_map(|(_, r)| {
            let layer = ctx.layer_id_at(r.center())?;
            let area = ctx.memory(|m| m.area_rect(layer.id))?;
            (layer.order == egui::Order::Middle && r.top() - area.top() < 30.0).then_some(area)
        })
    }

    fn song(dir: &Path, album: &str, title: &str, n: u32) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=44100:duration=2", 300 + 40 * n);
        let meta = [format!("title={title}"), "artist=Ada Quill".to_string(), format!("album={album}"), format!("track={n}"), "genre=Jazz".to_string()];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    fn sidebar_keys(p: &Player) -> Vec<String> {
        p.layout_ui.sidebar_rows.iter().map(|(k, _)| k.clone()).collect()
    }

    fn sidebar_row(p: &Player, key: &str) -> Rect {
        p.layout_ui.sidebar_rows.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no sidebar row {key}")).1
    }

    fn list_row(p: &Player, part: Part, key: &str) -> Rect {
        let w = p.layout_ui.win.as_ref().expect("the window is open");
        let r = w.rows.iter().find(|(pt, k, _)| *pt == part && k == key).unwrap_or_else(|| panic!("no row {key}")).2;
        let list = w.lists[part_name(part)];
        assert!(list.contains(r.center()), "the row {key} is in view: {r:?} in {list:?}");
        r
    }

    fn list_box(p: &Player, part: Part, key: &str) -> Rect {
        list_row(p, part, key);
        p.layout_ui.win.as_ref().unwrap().boxes.iter().find(|(pt, k, _)| *pt == part && k == key).unwrap().2
    }

    fn saved() -> Layout {
        playerstate::load(None).layout
    }

    #[test]
    fn a_layout_of_your_own_applied_at_once_kept_and_shared() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-layoutwin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let songs: Vec<String> = (1..=4).map(|n| song(&music, "Blue Rooms", &format!("Song {n}"), n)).collect();
        let tabs = tmp.join("tabs");
        std::fs::create_dir_all(&tabs).unwrap();
        std::fs::write(tabs.join("hires.json"), r#"{"format": "universal-music-player-tab", "version": 1, "name": "Hi-Res", "match": "all", "rules": [{"field": "genre", "op": "is", "value": "Jazz"}]}"#).unwrap();
        std::fs::write(tmp.join("player.json"), r#"{"playlists": [{"id": "18c0a", "name": "Road Trip", "created": 1.0, "songs": []}]}"#).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, &tabs);
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::dspchain::COMPONENTS_ENV, tmp.join("components"));
        let mut cfg = Settings::default();
        cfg.theme = "Light".into();
        cfg.analyse_moods = false;
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == songs.len() && p.library_status().is_none());
        settle(&ctx, &mut p);

        // ---- the default: the sidebar on the left, 220 pixels, the bar at the top
        let side = p.layout_ui.sidebar_rect.unwrap();
        assert!(side.left() < 1.0 && (side.width() - 220.0).abs() < 1.0, "{side:?}");
        assert!(p.eq_button.unwrap().top() < 80.0, "the playback bar is at the top");
        assert_eq!(p.page, Page::Library);
        let keys = sidebar_keys(&p);
        assert_eq!(&keys[..3], &["library", "songs", "folders"]);
        assert!(keys.contains(&"playlist:18c0a".to_string()) && keys.contains(&"tab:Hi-Res".to_string()));
        assert_eq!(&keys[keys.len() - 2..], &["settings", "quality"], "the foot, drawn bottom up");
        assert_eq!(p.library_entries().len(), 21); // 20 entries (2.9: Song Map, 2.13: Network, 2.28: Audiobooks, Instrumental) and the tab

        // ---- a right click on the sidebar: Customize Layout…
        let albums = sidebar_row(&p, "albums");
        press(&ctx, &mut p, albums.center(), PointerButton::Secondary);
        let texts = settle(&ctx, &mut p);
        let item = find(&texts, "Customize Layout…").expect("the menu has Customize Layout…");
        click(&ctx, &mut p, item.center());
        assert!(p.layout_ui.win.is_some(), "the window opened");
        let texts = settle(&ctx, &mut p);
        let win = window(&ctx, &texts, "Customize Layout").expect("Customize Layout is on the screen");
        assert!(win.left() >= -0.5 && win.right() <= W + 0.5 && win.top() >= -0.5 && win.bottom() <= H + 0.5, "{win:?} is on the 1024 x 768 screen");
        for t in ["Sidebar entries", "Library page entries", "Heading: Playlists", "Road Trip", "Settings (at the bottom)", "Start page", "On the left"] {
            assert!(find(&texts, t).is_some(), "{t} is shown");
        }
        p.customize_layout();
        assert!(p.layout_ui.win.is_some(), "one window at a time");

        // ---- a click on a box hides an entry at once; Library and Settings stay
        let b = list_box(&p, Part::Sidebar, "moods");
        click(&ctx, &mut p, b.center());
        assert!(!sidebar_keys(&p).contains(&"moods".to_string()));
        assert_eq!(saved().sidebar_hidden, ["moods"]);
        let b = list_box(&p, Part::Sidebar, "library");
        click(&ctx, &mut p, b.center());
        assert!(sidebar_keys(&p).contains(&"library".to_string()) && saved().sidebar_hidden == ["moods"]);

        // ---- Up: the selected entry one place up (2.13: Composers, since Network pushed
        // Liked Songs below the list's view)
        let r = list_row(&p, Part::Sidebar, "composers");
        click(&ctx, &mut p, pos2(r.center().x + 40.0, r.center().y));
        assert_eq!(p.layout_ui.win.as_ref().unwrap().selected.get("sidebar").map(String::as_str), Some("composers"));
        let up = p.layout_ui.win.as_ref().unwrap().buttons["sidebar-up"];
        click(&ctx, &mut p, up.center());
        let keys = sidebar_keys(&p);
        let at = |k: &str| keys.iter().position(|x| x == k).unwrap();
        assert!(at("composers") + 1 == at("years"), "{keys:?}");

        // ---- a drag: Albums to the top of the list
        let from = list_row(&p, Part::Sidebar, "albums");
        let to = list_row(&p, Part::Sidebar, "library");
        drag(&ctx, &mut p, pos2(from.center().x + 40.0, from.center().y), pos2(to.center().x + 40.0, to.top() + 4.0));
        assert_eq!(sidebar_keys(&p)[0], "albums");
        assert_eq!(saved().sidebar_order[0], "albums", "saved when the drag ends");

        // ---- the Library page: Folders hidden, Liked Songs first
        let b = list_box(&p, Part::Library, "folders");
        click(&ctx, &mut p, b.center());
        let r = list_row(&p, Part::Library, "liked");
        click(&ctx, &mut p, pos2(r.center().x + 40.0, r.center().y));
        for _ in 0..14 {
            let up = p.layout_ui.win.as_ref().unwrap().buttons["library-up"];
            click(&ctx, &mut p, up.center());
        }
        let entries = p.library_entries();
        assert_eq!(entries[0].page, Page::Liked);
        // (2.28: Audiobooks and Instrumental too)
        assert!(!entries.iter().any(|e| e.page == Page::Folders(None)) && entries.len() == 20);

        // ---- the sidebar on the right, from its menu
        let combo = p.layout_ui.win.as_ref().unwrap().combos["sidebar_side"];
        click(&ctx, &mut p, combo.center());
        let texts = settle(&ctx, &mut p);
        let right = find(&texts, "On the right").expect("the menu of sides");
        click(&ctx, &mut p, right.center());
        assert!(p.state.layout.sidebar_right());
        let side = p.layout_ui.sidebar_rect.unwrap();
        assert!(side.right() > W - 1.0 && (side.width() - 220.0).abs() < 1.0, "{side:?}");
        // ---- its edge dragged 40 pixels to the left: 40 wider (kept when the pointer lets go)
        p.layout_ui.win = None;
        settle(&ctx, &mut p);
        let edge = pos2(side.left() + 0.5, 400.0);
        drag(&ctx, &mut p, edge, pos2(edge.x - 40.0, 400.0));
        assert!((p.state.layout.sidebar_width - 260).abs() <= 1, "{}", p.state.layout.sidebar_width);
        assert_eq!(saved().sidebar_width, p.state.layout.sidebar_width);
        let side = p.layout_ui.sidebar_rect.unwrap();
        assert!((side.width() - p.state.layout.sidebar_width as f32).abs() < 1.0 && side.right() > W - 1.0, "{side:?}");
        // a window too narrow for the sidebar never changes the width that is kept
        let kept_w = p.state.layout.sidebar_width;
        for _ in 0..4 {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, H))), ..Default::default() };
            ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
        }
        assert_eq!(p.state.layout.sidebar_width, kept_w);
        settle(&ctx, &mut p);
        assert!((p.layout_ui.sidebar_rect.unwrap().width() - kept_w as f32).abs() < 1.0, "the width again");

        // ---- the playback bar at the bottom
        p.change_layout("bar", Value::Str("bottom".into()));
        settle(&ctx, &mut p);
        assert!(p.eq_button.unwrap().top() > H - 80.0, "the playback bar is at the bottom: {:?}", p.eq_button);

        // ---- compact rows: the song list's rows are closer together
        p.go(Page::AllSongs);
        let gap = |texts: &Texts| {
            let ys: Vec<f32> = (1..=4).filter_map(|n| find(texts, &format!("Song {n}")).map(|r| r.center().y)).collect();
            assert_eq!(ys.len(), 4, "every song is shown");
            (ys[1] - ys[0]).abs()
        };
        let comfortable = gap(&settle(&ctx, &mut p));
        p.change_layout("rows", Value::Str("compact".into()));
        let compact = gap(&settle(&ctx, &mut p));
        assert!(compact < comfortable - 6.0, "{compact} < {comfortable}");

        // ---- Now Playing's cover on the right
        p.play_list(songs.clone(), Some(&songs[0]), "Songs");
        p.engine.pause();
        p.set_np_tab(crate::player::NpTab::Details);
        p.go(Page::NowPlaying);
        settle(&ctx, &mut p);
        let content_mid = (side.left()) / 2.0;
        let cover = p.np_hits.cover.expect("the cover is drawn");
        assert!(cover.center().x < content_mid, "the cover on the left first: {cover:?}");
        p.change_layout("cover", Value::Str("right".into()));
        settle(&ctx, &mut p);
        let cover = p.np_hits.cover.unwrap();
        assert!(cover.center().x > content_mid, "the cover on the right: {cover:?}");
        let back = p.np_hits.back_page.as_ref().map(|b| b.0).expect("the back link");
        assert!(back.left() > content_mid - 40.0, "the back link is over the cover's half: {back:?}");

        // ---- the start page: the page open last
        p.change_layout("start", Value::Str("last".into()));
        p.go(Page::Genres);
        settle(&ctx, &mut p);
        assert_eq!(p.state.last_page, "genres");

        // ---- Export layout…, Reset layout, Import layout…
        let mine = tmp.join("mine.json");
        assert!(p.export_layout_path(&mine));
        assert_eq!(p.layout_ui.message, "The layout was exported to mine.json.");
        let kept = p.state.layout.clone();
        p.reset_layout();
        settle(&ctx, &mut p);
        assert_eq!(p.state.layout, Layout::default());
        assert_eq!(saved(), Layout::default());
        let side = p.layout_ui.sidebar_rect.unwrap();
        assert!(side.left() < 1.0 && (side.width() - 220.0).abs() < 1.0, "back on the left: {side:?}");
        assert!(p.eq_button.unwrap().top() < 80.0);
        let bad = tmp.join("bad.json");
        std::fs::write(&bad, r#"{"format": "universal-music-player-layout", "version": 7, "layout": {}}"#).unwrap();
        assert!(!p.import_layout_path(&bad));
        assert_eq!(p.layout_ui.message, layout::NEWER_VERSION);
        assert!(p.import_layout_path(&mine));
        settle(&ctx, &mut p);
        assert_eq!(p.state.layout, kept);
        let side = p.layout_ui.sidebar_rect.unwrap();
        assert!(side.right() > W - 1.0 && (side.width() - kept.sidebar_width as f32).abs() < 1.0, "{side:?}");

        // ---- entries the layout does not know: a new playlist after the one before it, a new tab after its own
        let id = p.state.create_playlist("Later", &[], 2.0);
        std::fs::write(tabs.join("jazz.json"), r#"{"format": "universal-music-player-tab", "version": 1, "name": "Jazz", "match": "all", "rules": [{"field": "genre", "op": "is", "value": "Jazz"}]}"#).unwrap();
        p.reload_tabs();
        p.save_state();
        p.go(Page::Albums);
        settle(&ctx, &mut p);
        let keys = sidebar_keys(&p);
        let at = |k: &str| keys.iter().position(|x| x == k).unwrap_or_else(|| panic!("{k} in {keys:?}"));
        assert_eq!(at(&format!("playlist:{id}")), at("playlist:18c0a") + 1, "{keys:?}");
        assert_eq!(at("tab:Jazz"), at("tab:Hi-Res") + 1, "{keys:?}");
        let entries = p.library_entries();
        assert_eq!(entries.last().map(|e| e.page.clone()), Some(Page::Tab("Jazz".into())));

        // ---- Settings → Appearance → Layout
        p.settings_group = crate::pages::settings_tab_of("Appearance");
        p.go(Page::Settings);
        let mut texts = settle(&ctx, &mut p);
        assert!(find(&texts, "Layout").is_some());
        // (its buttons come after the layout's choices: scrolled to on a 1024 x 768 screen,
        // since Android 1.3.0 added the phone's seek bar to them)
        for _ in 0..20 {
            if find(&texts, "Customize Layout…").is_some() {
                break;
            }
            run(&ctx, &mut p, vec![Event::PointerMoved(pos2(600.0, 400.0))]);
            let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -120.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() };
            run(&ctx, &mut p, vec![wheel]);
            texts = settle(&ctx, &mut p);
        }
        assert!(find(&texts, "Customize Layout…").is_some(), "Customize Layout… under the layout's choices");

        // ---- started again: everything as it was left, on the page open last
        p.go(Page::Genres);
        settle(&ctx, &mut p);
        p.on_exit();
        drop(p);
        let ctx = egui::Context::default();
        let mut q = Player::new(&ctx, cfg.clone(), vec![]);
        assert_eq!(q.page, Page::Genres, "the page open last");
        settle(&ctx, &mut q);
        let side = q.layout_ui.sidebar_rect.unwrap();
        assert!(side.right() > W - 1.0 && (side.width() - kept.sidebar_width as f32).abs() < 1.0, "{side:?}");
        assert!(q.eq_button.unwrap().top() > H - 80.0 && q.state.layout.compact() && q.cover_right());
        assert_eq!(sidebar_keys(&q)[0], "albums");
        assert_eq!(q.library_entries()[0].page, Page::Liked);
        // a chosen entry: the playlist
        q.change_layout("start", Value::Str("playlist:18c0a".into()));
        q.on_exit();
        drop(q);
        let ctx = egui::Context::default();
        let mut r = Player::new(&ctx, cfg.clone(), vec![]);
        assert_eq!(r.page, Page::Playlist("18c0a".into()));

        // ---- in Japanese
        i18n::set_thread_language("ja");
        r.customize_layout();
        let texts = settle(&ctx, &mut r);
        assert!(window(&ctx, &texts, "レイアウトのカスタマイズ").is_some(), "the title in Japanese");
        for t in ["見出し: ライブラリ", "サイドバーの項目", "ライブラリのページの項目", "起動時のページ", "右側", "下部", "コンパクト"] {
            assert!(find(&texts, t).is_some(), "{t} is shown");
        }
        i18n::set_thread_language("en");
        r.on_exit();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
