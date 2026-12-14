//! The phone layout (issue #13 item 9, the Android version's "full touch-friendly design").
//!
//! A window narrower or lower than `PHONE_WIDTH` (a phone held upright or sideways) gets this
//! layout instead of the
//! theme's own: a bar at the top with the page's name, Back and Search; the page itself; a small
//! player above a row of four big buttons at the foot (For You, Library, Search and More). More
//! opens the whole sidebar of the theme as a page of its own, so every page, playlist, tab and
//! setting the sidebar reaches stays reachable on a phone; the small player opens the full-screen
//! player with every control of the playback bar. The desktop's window cannot be made this
//! narrow, so it never sees this layout.

use std::time::{Duration, Instant};

use std::collections::HashMap;

use egui::{pos2, vec2, Align, Align2, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Ui};
use realhires::{i18n, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// Windows narrower than this (in points) get the phone layout.
pub const PHONE_WIDTH: f32 = 600.0;
/// The height of the bar at the top, of the small player and of the row of buttons at the foot.
pub const TOP_BAR: f32 = 52.0;
/// The profile picture beside a tab's title (points across).
pub const AVATAR: f32 = 34.0;
pub const MINI_PLAYER: f32 = 72.0;
pub const NAV_BAR: f32 = 62.0;
/// The height of a song's row in a phone's list.
pub const SONG_ROW: f32 = 62.0;

/// The phone layout's state (`Player::phone`).
#[derive(Default)]
pub struct Phone {
    /// More is open: the sidebar fills the page
    pub more: bool,
    /// the search box takes the keyboard when it is drawn next
    pub focus_search: bool,
    /// Android: what the app may do with the music in the phone's storage (None: not asked
    /// yet), and when it was last asked (again every 2 seconds while it may not do everything, so
    /// the card goes away as soon as the switch is turned on in the system's settings)
    pub access: Option<access::Access>,
    pub access_asked: Option<Instant>,
    /// why Android's settings did not open (shown on the card, with the way there by hand)
    pub access_error: Option<String>,
    /// Not Now: the card stays away until the app starts again
    pub access_later: bool,
    /// where the parts were drawn last (tests): "back", "profile", "page_search", "cards_more",
    /// "mini", "mini_play",
    /// "mini_next", and each tab at the foot by its key (`layout::PHONE_TABS`: "home", "eq"…)
    pub hits: Vec<(&'static str, Rect)>,
    /// the songs' rows drawn last in a phone's list (tests): the path, the row, its ⋮ button
    pub rows: Vec<(String, Rect, Rect)>,
    /// Settings: a tab is open over the whole width (false: the list of tabs)
    pub settings_tab: bool,
    /// the rows of Settings' list of tabs drawn last (tests): the tab's English name, the row
    pub setting_rows: Vec<(String, Rect)>,
    /// songs are being chosen (holding a song's row started it): a tap chooses or leaves a song
    /// instead of playing it, and the bar over the list acts on the songs chosen
    pub choosing: bool,
    /// Home's jackets and mixes drawn last (tests): "played:<album key>", "mix:<id>"
    pub home: Vec<(String, Rect)>,
    /// the side drawer is open (☰ of Home: the library's pages)
    pub drawer: bool,
    /// a jacket of Home's grid was held: its sheet (the item, its title)
    pub home_menu: Option<(String, String)>,
    /// Forgotten Favourites, worked out for (the history's, the library's generation)
    pub forgotten: Option<((u64, u64), Vec<String>)>,
    /// the first frame of the phone layout was drawn (the app then opened the first tab)
    pub started: bool,
    /// a pop-out menu shows the rest of its options (its More was tapped; `phonealbum.rs`)
    pub sheet_more: bool,
    /// a song's pop-out menu shows its playlists and moods in place (`phone_song_popup()`)
    pub sheet_add: bool,
    /// where a sideways swipe moves the finger's own control, not to the next tab (the Song Map,
    /// the equalizer's controls), as drawn last
    pub no_swipe: Vec<Rect>,
    /// APK 1.1: the tab chooser's buttons drawn last (tests): "tabs_up:<key>", "tabs_down:<key>",
    /// "tabs_remove:<key>", "tabs_add:<key>", "tabs_default"
    pub tab_rows: Vec<(String, Rect)>,
    /// APK 1.1: the Mainstream layout's own phone pages (`phonemain.rs`)
    pub main: crate::phonemain::MainUi,
    /// APK 1.1: the pages' slides and the full-screen player's (`phoneanim.rs`)
    pub anim: crate::phoneanim::Anim,
}

impl Phone {
    pub fn hit(&self, key: &str) -> Option<Rect> {
        self.hits.iter().find(|(k, _)| *k == key).map(|(_, r)| *r)
    }
}

/// Which way a finger swiped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swipe {
    Left,
    Right,
    Up,
    Down,
}

/// How far a finger must travel for a swipe, in points, mostly in one direction.
pub const SWIPE: f32 = 60.0;

/// The swipe that ended on `resp` (a widget that senses drags) in this frame: its way, once the
/// finger is lifted after moving at least `SWIPE` points, at least 1.5 times as far that way as
/// across it. egui forgets the drag's start when the finger is lifted, so the distance is kept
/// while it moves.
pub fn swipe_of(ui: &Ui, resp: &egui::Response) -> Option<Swipe> {
    let id = resp.id.with("swipe");
    if let Some(d) = resp.total_drag_delta() {
        ui.data_mut(|m| m.insert_temp(id, d));
    }
    if !resp.drag_stopped() {
        return None;
    }
    let d: egui::Vec2 = ui.data_mut(|m| m.remove_temp(id))?;
    swipe_way(d)
}

/// The swipe that ended in this frame after starting inside `rect` on this `ui`'s layer,
/// whichever widget under the finger took the press (a tap on it is still that widget's click,
/// and the back of the jacket still scrolls its songs): like `swipe_of()`, from the pointer
/// itself, remembered under `name` while the finger is down.
pub fn swipe_over(ui: &Ui, rect: egui::Rect, name: &str) -> Option<Swipe> {
    let id = ui.id().with(("swipe-over", name));
    let (origin, at, down) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down()));
    let layer = ui.layer_id();
    if down {
        if let (Some(o), Some(p)) = (origin, at) {
            if rect.contains(o) && ui.ctx().layer_id_at(o).is_none_or(|l| l == layer) {
                ui.data_mut(|m| m.insert_temp(id, p - o));
            }
        }
        return None;
    }
    let d: egui::Vec2 = ui.data_mut(|m| m.remove_temp(id))?;
    swipe_way(d)
}

/// Which way a finger that travelled `d` swiped, if it was a swipe at all.
fn swipe_way(d: egui::Vec2) -> Option<Swipe> {
    let (ax, ay) = (d.x.abs(), d.y.abs());
    if ax >= SWIPE && ax >= 1.5 * ay {
        Some(if d.x < 0.0 { Swipe::Left } else { Swipe::Right })
    } else if ay >= SWIPE && ay >= 1.5 * ax {
        Some(if d.y < 0.0 { Swipe::Up } else { Swipe::Down })
    } else {
        None
    }
}

/// A touch that is already over, from a device that is never used: egui lets a finger drag a
/// scrolled list only once it has seen a touch screen, so Android gives it this in the first
/// frame (`android::touch_screen_known()`), and so do the tests.
pub fn touch_screen_event() -> egui::Event {
    egui::Event::Touch { device_id: egui::TouchDeviceId(u64::MAX), id: egui::TouchId(0), phase: egui::TouchPhase::Cancel, pos: egui::Pos2::ZERO, force: None }
}

/// The room a sheet leaves at the top of a phone's screen, so the page behind it still shows.
pub const SHEET_TOP: f32 = 24.0;

/// The user's report of 2026-12-11: windows such as Playback info and the Equalizer ran off a
/// phone's left edge, cutting off labels and values, and the Equalizer opened over Playback info.
/// On a phone every window of the app is a sheet: as wide as the screen, standing on its foot,
/// as tall as its content up to `SHEET_TOP` below the screen's top (the rest scrolls), and
/// neither moved nor resized. Every `egui::Window` calls this just before `show()`; on a wider
/// window nothing changes.
pub trait PhoneSheet {
    fn phone_sheet(self, ctx: &egui::Context) -> Self;
}

impl PhoneSheet for egui::Window<'_> {
    fn phone_sheet(self, ctx: &egui::Context) -> Self {
        if !is_phone(ctx) {
            return self;
        }
        let area = ctx.content_rect();
        // (egui's window sizes are its outer ones, frame and title bar included)
        let width = area.width().max(100.0);
        let height = (area.height() - SHEET_TOP).max(100.0);
        // anchored (which also wins over a window's own anchor or position) to the foot
        self.constrain_to(area)
            .anchor(Align2::LEFT_BOTTOM, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .min_width(width)
            .max_width(width)
            .default_width(width)
            .min_height(0.0)
            .max_height(height)
            .vscroll(true)
    }
}

/// A painter of `ui`'s layer that may paint anywhere in `rect`, also outside `ui`'s own clip
/// (the safe area): the full-screen player's cover under the status bar. (`Painter::
/// with_clip_rect()` only narrows the clip, so the cover stopped at the safe area's top, under
/// an empty band: the user's report on 1.0 of 2026-12-14.)
pub fn painter_in(ui: &Ui, rect: Rect) -> egui::Painter {
    let mut p = ui.painter().clone();
    p.set_clip_rect(rect);
    p
}

/// A window's content at most `w` points wide; on a phone no wider than the sheet either (the
/// user's report on 1.0 of 2026-12-14: About's texts and OK ran off the right edge, because
/// `set_max_width(460)` widened the content past the sheet).
pub fn max_width(ui: &mut Ui, w: f32) {
    let w = if is_phone(ui.ctx()) { w.min(ui.available_width()) } else { w };
    ui.set_max_width(w);
}

/// True when the window is narrow enough for the phone layout: under `PHONE_WIDTH` across, or,
/// held sideways (the user's ask of 2026-12-13: portrait and landscape), under it from top to
/// bottom while under `PHONE_SIDEWAYS` across.  A desktop window is at least 980 points wide, so
/// a low one (a small screen's, 1024 × 560) keeps the desktop layout.
pub fn is_phone(ctx: &egui::Context) -> bool {
    let r = ctx.content_rect();
    r.width() < PHONE_WIDTH || (r.height() < PHONE_WIDTH && r.width() < PHONE_SIDEWAYS)
}

/// How far across the page a swipe to the next tab goes at least (a share of its width).
pub const TAB_SWIPE: f32 = 0.25;

/// A row that a finger moves sideways (Home's pages of jackets, its rows of mixes and songs; the
/// user's ask of 2026-12-13): `content` points wide in `rect`, it follows a sideways drag that
/// started in it, and with `page` it settles on a whole page when the finger lifts (a fifth of a
/// page is enough to turn it). A drag up or down is left to the page, which scrolls; the row
/// goes into `no_swipe`, so no drag in it changes the tab. Returns how far the row is moved.
pub fn sideways(ui: &Ui, id: egui::Id, rect: Rect, content: f32, page: Option<f32>, no_swipe: &mut Vec<Rect>) -> f32 {
    #[derive(Clone, Copy, Default)]
    struct Row {
        offset: f32,
        /// where the finger came down and the offset then; whether the drag goes sideways
        start: Option<(egui::Pos2, f32)>,
        across: Option<bool>,
    }
    no_swipe.push(rect);
    let most = (content - rect.width()).max(0.0);
    let mut row: Row = ui.data(|m| m.get_temp(id)).unwrap_or_default();
    let (origin, at, down) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down()));
    let ours = |o: egui::Pos2| rect.contains(o) && ui.ctx().layer_id_at(o).is_none_or(|l| l == ui.layer_id());
    if down {
        if let (Some(o), Some(p)) = (origin, at) {
            if row.start.is_none() && ours(o) {
                row.start = Some((o, row.offset));
                row.across = None;
            }
            if let Some((o, from)) = row.start {
                let d = p - o;
                if row.across.is_none() && d.length() > 8.0 {
                    row.across = Some(d.x.abs() > d.y.abs());
                }
                if row.across == Some(true) {
                    row.offset = (from - d.x).clamp(0.0, most);
                    ui.ctx().request_repaint();
                }
            }
        }
    } else if let Some((o, from)) = row.start.take() {
        if let (Some(w), Some(true)) = (page, row.across) {
            let d = at.map(|p| p.x - o.x).unwrap_or(0.0);
            let now = (from / w).round();
            let to = if d < -w * 0.2 { now + 1.0 } else if d > w * 0.2 { now - 1.0 } else { now };
            row.offset = (to * w).clamp(0.0, most);
        }
        row.across = None;
    }
    row.offset = row.offset.clamp(0.0, most);
    ui.data_mut(|m| m.insert_temp(id, row));
    row.offset
}

/// The widest a phone held sideways is (points; the largest phones are about 930 across).
pub const PHONE_SIDEWAYS: f32 = 960.0;

impl Player {
    /// The whole window in the phone layout (`Player::ui()` calls it instead of the theme's panels).
    pub(crate) fn phone_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.hits.clear();
        // the app starts on the first tab (the user's tabs of 2026-12-13: Home first)
        if !std::mem::replace(&mut self.phone.started, true) {
            if let Some(first) = self.phone_tabs().first().cloned() {
                self.phone_open_tab(&first);
                self.back.clear();
            }
        }
        // a Settings tab opened earlier is closed when Settings is left
        if self.page != Page::Settings {
            self.phone.settings_tab = false;
        }
        // (a window open over the page takes the back gesture itself)
        let back_key = ui.ctx().input(|i| i.key_pressed(egui::Key::BrowserBack));
        if back_key && self.folder_browser.is_none() {
            // an open pop-out menu first
            if egui::Popup::is_any_open(ui.ctx()) {
                egui::Popup::close_all(ui.ctx());
            } else {
                self.phone_back();
            }
        }
        // the user's word of 2026-12-13 on the first phone layout, "There's so much clutter": the
        // tabs' own pages have no bar at the top, only the profile picture beside their title (a
        // tap opens Settings); a page opened from them only its Back; the small player only while
        // a song is loaded
        let root = self.phone_root();
        // an album's or an artist's page has its Back over the cover at its top
        let hero = self.phone_hero();
        if !root && !hero {
            egui::Panel::top("phone-top")
                .exact_size(TOP_BAR)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::symmetric(8, 4)))
                .show(ui, |ui| self.phone_top_bar(ui, pal));
        }
        egui::Panel::bottom("phone-nav")
            .exact_size(NAV_BAR)
            .resizable(false)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(4, 4)))
            .show(ui, |ui| self.phone_nav(ui, pal));
        if self.now.is_some() {
            egui::Panel::bottom("phone-mini")
                .exact_size(MINI_PLAYER)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::symmetric(10, 8)))
                .show(ui, |ui| self.phone_mini(ui, pal));
        }
        // 2.16: another computer's library in use: its name and Disconnect, above the page
        self.connected_panel(ui, pal);
        self.phone.no_swipe.clear();
        let central = egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
            let panel = ui.max_rect();
            // APK 1.1 (the user's report on 1.0: "No animations"): a page opened from this one
            // slides in from the right, Back from the left, and a tab fades in (`phoneanim.rs`)
            let (dx, alpha) = self.page_shift(ui.ctx(), panel.width());
            ui.scope_builder(egui::UiBuilder::new().max_rect(panel.translate(vec2(dx, 0.0))).id_salt("phone-page"), |ui| {
            ui.set_clip_rect(panel.intersect(ui.clip_rect()));
            if alpha < 1.0 {
                ui.multiply_opacity(alpha);
            }
            if self.phone.more {
                // what the sidebar has and the Library page has not (so every page stays reachable)
                let before = self.page.clone();
                Frame::new().inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 10 }).show(ui, |ui| self.phone_more(ui, pal));
                // a page chosen there closes More
                if self.page != before {
                    self.phone.more = false;
                }
            } else if self.page == Page::Quality {
                self.scanner.page(ui);
            } else {
                // (not over an album's or an artist's cover: the page's colour covered the card,
                // leaving an empty band above the cover, the user's report on 1.0 of 2026-12-14)
                if !hero {
                    self.phone_access_card(ui, pal);
                }
                let top = if root { 8 } else { 0 };
                let margin = if hero { Margin::ZERO } else { Margin { left: 12, right: 12, top, bottom: 10 } };
                Frame::new().inner_margin(margin).show(ui, |ui| {
                    if self.page == Page::Search && !self.main_phone() {
                        self.phone_search_box(ui);
                        ui.add_space(8.0);
                    }
                    self.content(ui, pal)
                });
            }
            });
            // the profile picture at the right of a tab's title (drawn last, so it is on top)
            // (the Mainstream layout's Home, Search and My Library have it at their left)
            let main_page = self.main_phone() && matches!(self.page, Page::Home | Page::Search | Page::Library) && !self.phone.more;
            if root && !main_page {
                let at = Rect::from_min_size(pos2(panel.right() - 12.0 - AVATAR, panel.top() + 8.0), vec2(AVATAR, AVATAR));
                ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| self.phone_avatar(ui, pal));
            }
        });
        self.home_menu(ui.ctx(), pal);
        if self.main_phone() {
            self.main_create_card(ui.ctx(), pal);
        }
        if self.phone.drawer {
            self.phone_drawer(ui.ctx(), pal);
        } else {
            self.phone_tab_swipe(ui, central.response.rect);
        }
    }

    /// Android: a card above the page while the app may not reach the music, or may play it but
    /// not save beside it, with the button that asks Android for it (`androidstorage::ask()`);
    /// once the songs can be read, the library is read again. Not Now hides it until the next start.
    fn phone_access_card(&mut self, ui: &mut Ui, pal: &Palette) {
        let full = |a: Option<access::Access>| a.is_some_and(|a| a.read && a.write);
        if self.phone.access_later || full(self.phone.access) {
            return;
        }
        if self.phone.access_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            let had = self.phone.access;
            let now = access::access().unwrap_or_default();
            self.phone.access = Some(now);
            self.phone.access_asked = Some(Instant::now());
            if now.read && had.is_some_and(|a| !a.read) {
                self.update_library();
            }
            if had.is_some_and(|a| a != now) {
                self.phone.access_error = None;
            }
            if full(Some(now)) {
                self.phone.access_error = None;
                return;
            }
        }
        let Some(now) = self.phone.access else { return };
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        Frame::new().fill(pal.sidebar).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(14)).outer_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            let (title, text) = if now.read {
                (
                    tr!("Let the app save beside your songs"),
                    tr!("The songs play, but saving their tags and lyrics beside them needs \"All files access\" for Universal Music Player."),
                )
            } else {
                (
                    tr!("Let the app reach your music"),
                    tr!("To play the songs on this phone and save their tags and lyrics beside them, turn on \"All files access\" for Universal Music Player."),
                )
            };
            ui.label(RichText::new(title).font(look::title(16.0)).color(pal.text));
            ui.add_space(4.0);
            ui.label(RichText::new(text).color(pal.secondary));
            if let Some(e) = &self.phone.access_error {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!(
                        "Android did not open its settings ({error}). Open Settings → Apps → Universal Music Player and allow its access to files there.",
                        error = e
                    ))
                    .color(pal.text),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = ui.add(egui::Button::new(RichText::new(tr!("Allow Access…")).size(15.0).strong()).min_size(vec2(0.0, 40.0)));
                self.phone.hits.push(("allow_access", r.rect));
                if r.clicked() {
                    self.phone.access_error = access::ask().err();
                    // asked again soon after the system's page or dialog closes
                    self.phone.access_asked = Some(Instant::now());
                }
                let r = ui.add(egui::Button::new(RichText::new(tr!("Not Now")).size(15.0)).frame(false).min_size(vec2(0.0, 40.0)));
                self.phone.hits.push(("access_later", r.rect));
                if r.clicked() {
                    self.phone.access_later = true;
                }
            });
        });
    }

    /// Back (the bar's button, Android's back gesture): closes More, else the page goes back.
    pub(crate) fn phone_back(&mut self) {
        if self.log_win.is_some() {
            self.log_win = None; // the Log's page (APK 1.1)
        } else if self.info.is_some() {
            self.info = None; // Playback info (its card, or all of it)
        } else if self.phone.main.create {
            self.phone.main.create = false;
        } else if self.phone.drawer {
            self.phone.drawer = false;
        } else if self.phone_choosing() {
            self.stop_choosing();
        } else if self.phone.more {
            self.phone.more = false;
        } else if self.page == Page::Settings && self.phone.settings_tab {
            self.phone.settings_tab = false;
        } else if self.page == Page::NowPlaying {
            self.cover_clicked();
        } else {
            self.go_back();
        }
    }

    /// Whether the page is a tab's own page (More included), which has no Back.
    pub(crate) fn phone_root(&self) -> bool {
        self.phone.more || self.phone_tabs().iter().any(|k| phone_tab_page(k).is_some_and(|p| p == self.page))
    }

    /// The bar at the top of a page opened from a tab: only Back (the page shows its own name).
    fn phone_top_bar(&mut self, ui: &mut Ui, _pal: &Palette) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_ui_with_layout(full.size(), Layout::left_to_right(Align::Center), |ui| {
            let r = icons::button(ui, Icon::Back, 40.0, false, true, tr!("Back"));
            self.phone.hits.push(("back", r.rect));
            if r.clicked() {
                self.phone_back();
            }
        });
    }

    /// More on a phone: what the theme's sidebar has and the Library page has not (the
    /// playlists one by one, New Playlist…, New Tab…, Quality Check, Settings…), so every page
    /// stays reachable without listing the library's pages twice; the jobs running at its foot.
    fn phone_more(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.label(RichText::new(tr!("More")).font(look::title(28.0)).color(pal.text));
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("phone-more").auto_shrink([false, false]).show(ui, |ui| {
            self.phone_more_rows(ui, pal);
            ui.add_space(12.0);
            self.jobs_area(ui, pal);
        });
    }

    /// More's rows (Home ends with them too): the sidebar's entries that the Library page lacks,
    /// under the headings they stand under, and the sidebar's foot.
    pub(crate) fn phone_more_rows(&mut self, ui: &mut Ui, pal: &Palette) {
        let on_library: Vec<Page> = self.library_entries().into_iter().map(|e| e.page).collect();
        let keys = realhires::layout::shown_sidebar(&self.state.layout, &self.sidebar_available());
        let wanted = |k: &str| k != "library" && crate::layoutwin::entry_page(k).is_none_or(|p| !on_library.contains(&p));
        let mut shown: Vec<String> = vec![];
        for (i, k) in keys.iter().enumerate() {
            if realhires::layout::is_heading(k) {
                // a heading only over entries that are shown
                let next = keys[i + 1..].iter().take_while(|x| !realhires::layout::is_heading(x)).any(|x| wanted(x));
                if next {
                    shown.push(k.clone());
                }
            } else if wanted(k) {
                shown.push(k.clone());
            }
        }
        shown.extend(realhires::layout::shown_foot(&self.state.layout).into_iter().map(str::to_string));
        self.layout_ui.sidebar_rows.clear();
        for key in &shown {
            if realhires::layout::is_heading(key) {
                ui.add_space(12.0);
                ui.label(RichText::new(i18n::tr(realhires::layout::entry_name(key))).font(look::title(12.0)).color(pal.secondary));
                ui.add_space(2.0);
                continue;
            }
            let label = self.entry_label(key);
            self.sidebar_entry(ui, pal, key, &label);
        }
    }

    /// Search: the search page with its box, which takes the keyboard (the sidebar's box, in More,
    /// is the same box).
    fn phone_search(&mut self) {
        self.phone.more = false;
        if self.page != Page::Search {
            self.search_from = Some(self.page.clone());
            self.go(Page::Search);
        }
        self.phone.focus_search = true;
    }

    /// The search box above the search page (the sidebar's, as the desktop has it), under the
    /// page's title.
    fn phone_search_box(&mut self, ui: &mut Ui) {
        let text = ui.visuals().strong_text_color();
        ui.label(RichText::new(tr!("Search")).font(look::title(28.0)).color(text));
        ui.add_space(8.0);
        self.phone_search_field(ui);
    }

    /// The search box itself (the sidebar's), which takes the keyboard when Search was asked for.
    pub(crate) fn phone_search_field(&mut self, ui: &mut Ui) {
        let search = egui::TextEdit::singleline(&mut self.search)
            .id(egui::Id::new("player-search"))
            .hint_text(tr!("Search"))
            .desired_width(f32::INFINITY)
            .font(look::text(16.0))
            .margin(Margin::symmetric(10, 9));
        let r = ui.add(search);
        if std::mem::take(&mut self.phone.focus_search) {
            r.request_focus();
        }
        if r.changed() {
            self.search_due = Some(Instant::now() + Duration::from_millis(200));
        }
    }

    /// The small player: the cover, the song and its artist, Play/Pause and Next; a tap on the song
    /// opens the full-screen player.
    fn phone_mini(&mut self, ui: &mut Ui, pal: &Palette) {
        let rect = ui.available_rect_before_wrap();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(16), pal.lcd);
        let Some(path) = self.now.as_ref().map(|n| n.path.clone()) else { return };
        let track = self.lib.track(&path).cloned().unwrap_or_default();
        // the user's mini player of 2026-12-13: the cover, the title over "artist - album",
        // Previous, Play / Pause and Next, and a thin line of how far the song is
        let line_h = 3.0;
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - line_h - 6.0));
        let side = body.height() - 12.0;
        let cover_rect = Rect::from_min_size(pos2(body.left() + 8.0, body.center().y - side / 2.0), vec2(side, side));
        let key = track.song().album_key();
        let paths: Vec<String> =
            self.lib.album_of(&path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
        let tex = self.covers.get(&key, &paths);
        crate::player::cover(&painter, cover_rect, tex.as_ref(), &track.display_album(), 8);
        // the buttons from the right
        let size = 40.0;
        let next_rect = Rect::from_center_size(pos2(body.right() - 6.0 - size / 2.0, body.center().y), vec2(size, size));
        let play_rect = next_rect.translate(vec2(-size, 0.0));
        let prev_rect = play_rect.translate(vec2(-size, 0.0));
        let text_rect = Rect::from_min_max(pos2(cover_rect.right() + 10.0, body.top()), pos2(prev_rect.left() - 4.0, body.bottom()));
        // a tap opens the full-screen player, and so does a swipe up; a swipe left or right plays
        // the next or the previous song (the user's report of 2026-12-11: swiping did nothing)
        let open = ui.interact(Rect::from_min_max(rect.min, text_rect.max), ui.id().with("phone-mini"), Sense::click_and_drag());
        match swipe_of(ui, &open) {
            Some(Swipe::Left) => self.next(),
            Some(Swipe::Right) => self.previous(),
            Some(Swipe::Up) => self.toggle_full_screen(),
            _ => {}
        }
        self.phone.hits.push(("mini", open.rect));
        let under = if track.album.is_empty() { track.display_artist() } else { format!("{} - {}", track.display_artist(), track.display_album()) };
        let title = crate::pages::elided(ui, &track.display_title(), look::title(15.0), pal.text, text_rect.width());
        let artist = crate::pages::elided(ui, &under, look::text(13.0), pal.secondary, text_rect.width());
        let th = title.size().y;
        let top = text_rect.center().y - (th + artist.size().y + 2.0) / 2.0;
        painter.galley(pos2(text_rect.left(), top), title, pal.text);
        painter.galley(pos2(text_rect.left(), top + th + 2.0), artist, pal.secondary);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(prev_rect.union(next_rect)).layout(Layout::left_to_right(Align::Center)));
        child.spacing_mut().item_spacing.x = 0.0;
        let r = icons::button(&mut child, Icon::Previous, size, false, true, tr!("Previous"));
        self.phone.hits.push(("mini_previous", r.rect));
        if r.clicked() {
            self.previous();
        }
        let playing = self.is_playing();
        let r = icons::button(&mut child, if playing { Icon::Pause } else { Icon::Play }, size, false, true, if playing { tr!("Pause") } else { tr!("Play") });
        self.phone.hits.push(("mini_play", r.rect));
        if r.clicked() {
            self.toggle_play();
        }
        let r = icons::button(&mut child, Icon::Next, size, false, true, tr!("Next"));
        self.phone.hits.push(("mini_next", r.rect));
        if r.clicked() {
            self.next();
        }
        // how far the song is
        let line = Rect::from_min_max(pos2(rect.left() + 14.0, rect.bottom() - line_h - 6.0), pos2(rect.right() - 14.0, rect.bottom() - 6.0));
        painter.rect_filled(line, CornerRadius::same(2), pal.separator);
        let dur = track.duration;
        if dur > 0.0 {
            let pos = self.engine.position().unwrap_or(0.0).clamp(0.0, dur);
            let done = Rect::from_min_max(line.min, pos2(line.left() + line.width() * (pos / dur) as f32, line.bottom()));
            painter.rect_filled(done, CornerRadius::same(2), pal.text);
            if playing {
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
        }
        if open.clicked() {
            self.toggle_full_screen();
        }
    }

    /// The tabs at the foot, as the layout has them (Settings → Appearance; Home, Song Map, EQ and
    /// Search unless chosen otherwise).
    fn phone_nav(&mut self, ui: &mut Ui, pal: &Palette) {
        let rect = ui.available_rect_before_wrap();
        let tabs = self.phone_tabs();
        let main = self.main_phone();
        let w = rect.width() / tabs.len().max(1) as f32;
        for (i, key) in tabs.iter().enumerate() {
            let known = realhires::layout::PHONE_TABS.iter().map(|(k, _)| *k).chain(crate::phonemain::MAIN_TABS);
            let Some(hit) = known.into_iter().find(|k| k == key) else { continue };
            let r = Rect::from_min_size(pos2(rect.left() + w * i as f32, rect.top()), vec2(w, rect.height()));
            let resp = ui.interact(r, ui.id().with(("phone-nav", hit)), Sense::click());
            let on = self.phone_tab_on(key);
            let colour = if on { pal.accent } else if resp.hovered() { pal.text } else { pal.secondary };
            let icon_rect = Rect::from_center_size(pos2(r.center().x, r.top() + 20.0), vec2(26.0, 26.0));
            icons::paint(ui.painter(), icon_rect, phone_tab_icon(key), colour);
            let name = if main { crate::phonemain::main_tab_label(key) } else { phone_tab_label(key) };
            let label = crate::pages::elided(ui, &name, look::text(12.0), colour, w - 4.0);
            ui.painter().galley(pos2(r.center().x - label.size().x / 2.0, r.bottom() - 12.0 - label.size().y / 2.0), label, colour);
            self.phone.hits.push((hit, r));
            if resp.clicked() {
                self.phone_open_tab(key);
            }
        }
    }

    /// Whether the tab `key` is the one shown.
    pub(crate) fn phone_tab_on(&self, key: &str) -> bool {
        if key == "more" {
            return self.phone.more;
        }
        if key == "create" {
            return self.phone.main.create;
        }
        !self.phone.more && phone_tab_page(key).is_some_and(|p| p == self.page)
    }

    /// Opens the tab `key`: its page (Search with the keyboard), or More.
    pub(crate) fn phone_open_tab(&mut self, key: &str) {
        if key != "create" {
            self.phone.main.create = false;
        }
        match key {
            "more" => self.phone.more = !self.phone.more,
            // the Mainstream layout's Create: its card (`phonemain.rs`)
            "create" => self.phone.main.create = !self.phone.main.create,
            // (the Mainstream layout's Search shows its buttons first, the keyboard on a tap)
            "search" if self.main_phone() => {
                self.phone.more = false;
                if self.page != Page::Search {
                    self.search_from = Some(self.page.clone());
                    self.go(Page::Search);
                }
            }
            "search" => self.phone_search(),
            k => {
                self.phone.more = false;
                if let Some(page) = phone_tab_page(k) {
                    if page != self.page {
                        self.go(page);
                    }
                }
            }
        }
    }

    /// A sideways swipe over a tab's page shows the next or the previous tab (the user's ask of
    /// 2026-12-13, "Be able to swipe between tabs"), unless it started on a control that a finger
    /// drags sideways (`Phone::no_swipe`) or over a window.
    fn phone_tab_swipe(&mut self, ui: &Ui, page: Rect) {
        if !self.phone_root() || self.phone_choosing() {
            return;
        }
        let id = ui.id().with("phone-tab-swipe");
        let (origin, at, down) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down()));
        if down {
            if let (Some(o), Some(p)) = (origin, at) {
                let ours = page.contains(o) && !self.phone.no_swipe.iter().any(|r| r.contains(o)) && ui.ctx().layer_id_at(o).is_none_or(|l| l == ui.layer_id());
                if ours {
                    ui.data_mut(|m| m.insert_temp(id, p - o));
                }
            }
            return;
        }
        let Some(d) = ui.data_mut(|m| m.remove_temp::<egui::Vec2>(id)) else { return };
        // (the user's word of 2026-12-13: "make swipe detection proper so user isn't accidently
        // swiped to different tab": a quarter of the page across, and far more across than down)
        if d.x.abs() < (page.width() * TAB_SWIPE).max(SWIPE) || d.x.abs() < 2.5 * d.y.abs() {
            return;
        }
        // (Create's card is no page to swipe to)
        let tabs: Vec<String> = self.phone_tabs().into_iter().filter(|k| k != "create").collect();
        let Some(at) = tabs.iter().position(|k| self.phone_tab_on(k)) else { return };
        let to = match swipe_way(d) {
            Some(Swipe::Left) if at + 1 < tabs.len() => at + 1,
            Some(Swipe::Right) if at > 0 => at - 1,
            _ => return,
        };
        if tabs[at] == "more" {
            self.phone.more = false;
        }
        self.phone_open_tab(&tabs[to]);
    }

    /// A list of songs on a phone, instead of the desktop's table of columns: per song its
    /// album's cover, the title over "artist · album", the time and a ⋮ button with the song's
    /// menu (a long press on the row opens it too). A tap plays the list from that song; the
    /// Folders page's subfolders come first, as on the desktop.
    pub(crate) fn phone_song_rows(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        list: &[String],
        name: &str,
        folders: &[(String, String, usize)],
        played: Option<&HashMap<String, f64>>,
    ) {
        if self.phone_choosing() {
            self.choosing_bar(ui, pal, list);
        }
        let w = ui.available_width();
        let rh = SONG_ROW;
        let now = self.now.as_ref().map(|n| n.path.clone());
        let nf = folders.len();
        let mut play = None;
        let mut open = None;
        let mut held = None;
        self.phone.rows.clear();
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("songs", name)).show_rows(ui, rh, nf + list.len(), |ui, range| {
            for i in range {
                if i < nf {
                    if let Some(p) = self.folder_row(ui, pal, &folders[i], i, w) {
                        open = Some(p);
                    }
                    continue;
                }
                let path = &list[i - nf];
                let (rect, resp) = ui.allocate_exact_size(vec2(w, rh), Sense::click());
                let p = ui.painter_at(rect);
                let more_rect = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(40.0, 44.0));
                let more = ui.interact(more_rect, ui.id().with(("phone-song-more", name, i)), Sense::click());
                if resp.is_pointer_button_down_on() || self.song_chosen(path) {
                    p.rect_filled(rect, CornerRadius::same(8), pal.selection);
                }
                icons::paint(&p, Rect::from_center_size(more_rect.center(), vec2(22.0, 22.0)), Icon::More, pal.secondary);
                let p2 = path.clone();
                // ⋮ on one of several chosen songs: their menu, as a right click does on a desktop
                let several = self.chosen_in(list);
                if several.len() > 1 && several.contains(&p2) {
                    self.phone_songs_popup(&more, pal, &several);
                } else {
                    self.phone_song_popup(&more, pal, &p2, list, false);
                }
                // holding a row chooses it (the user's report of 2026-12-11: choosing several
                // songs by holding one); its menu is the ⋮
                if resp.long_touched() {
                    held = Some(path.clone());
                }
                self.phone.rows.push((path.clone(), rect, more_rect));
                let Some(t) = self.lib.track(path).cloned() else {
                    // a playlist's song whose file is gone
                    let g = crate::pages::elided(ui, &realhires::paths::file_name(path), look::text(15.0), pal.secondary, more_rect.left() - rect.left() - 16.0);
                    p.galley(pos2(rect.left() + 8.0, rect.top() + 10.0), g, pal.secondary);
                    p.text(pos2(rect.left() + 8.0, rect.bottom() - 16.0), Align2::LEFT_CENTER, tr!("Not in the library"), look::text(13.0), pal.secondary);
                    continue;
                };
                let side = rh - 14.0;
                let cover_rect = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - side / 2.0), vec2(side, side));
                let album = self.lib.album_index.get(&t.song().album_key()).copied();
                let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
                crate::player::cover(&p, cover_rect, tex.as_ref(), &t.display_album(), 5);
                // the time (or, on Recently Played, when it was played) left of ⋮
                let right_text = match played {
                    Some(m) => crate::pages::played_label(m.get(path).copied().unwrap_or(0.0)),
                    None => crate::player::fmt_time(t.duration),
                };
                let tr_ = p.text(pos2(more_rect.left() - 4.0, rect.center().y), Align2::RIGHT_CENTER, right_text, look::text(13.0), pal.secondary);
                let left = cover_rect.right() + 12.0;
                let room = (tr_.left() - 10.0 - left).max(20.0);
                let playing = now.as_deref() == Some(path.as_str());
                let title_colour = if playing { pal.accent } else { pal.text };
                let title = crate::pages::elided(ui, &t.display_title(), look::title(15.0), title_colour, room);
                let sub = format!("{} · {}", t.display_artist(), t.display_album());
                let sub = crate::pages::elided(ui, &sub, look::text(13.0), pal.secondary, room);
                let th = title.size().y;
                let top = rect.center().y - (th + sub.size().y + 3.0) / 2.0;
                p.galley(pos2(left, top), title, title_colour);
                p.galley(pos2(left, top + th + 3.0), sub, pal.secondary);
                if resp.clicked() && !more.clicked() {
                    play = Some(path.clone());
                }
            }
        });
        if let Some(p) = open {
            self.open_folder_row(p);
        }
        self.phone_row_taps(list, name, held, play);
    }

    /// What a phone's song row was held (`held`) or tapped for (`play`): holding chooses the
    /// song (and starts choosing); a tap while choosing chooses or leaves it, else plays `list`
    /// (the queue `name`) from it.
    pub(crate) fn phone_row_taps(&mut self, list: &[String], name: &str, held: Option<String>, play: Option<String>) {
        let choosing = self.phone_choosing();
        if let Some(p) = held {
            if !choosing {
                self.selected_songs.clear();
                self.phone.choosing = true;
            }
            if !self.selected_songs.contains(&p) {
                if self.selected_songs.is_empty() {
                    // the song tapped (played) last is not chosen with it: `click_song()` would
                    // take it in, and holding that same song would leave it out again
                    self.selected_song = None;
                }
                self.click_song(&p, list, true, false);
            }
        } else if let Some(p) = play {
            if choosing {
                self.click_song(&p, list, true, false);
                if self.selected_songs.is_empty() {
                    self.stop_choosing();
                }
            } else {
                self.selected_song = Some(p.clone());
                self.play_list(list.to_vec(), Some(&p), name);
            }
        }
    }

    /// Songs are being chosen on a phone (and some are).
    pub(crate) fn phone_choosing(&self) -> bool {
        self.phone.choosing && !self.selected_songs.is_empty()
    }

    /// Done: no song is chosen any more.
    pub(crate) fn stop_choosing(&mut self) {
        self.phone.choosing = false;
        self.forget_chosen_songs();
    }

    /// The bar over a song list while songs are chosen: how many, All, the menu of the songs
    /// chosen (⋮) and Done.
    pub(crate) fn choosing_bar(&mut self, ui: &mut Ui, pal: &Palette, list: &[String]) {
        let chosen = self.chosen_in(list);
        let n = self.selected_songs.len();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let text = tr!("{songs} chosen", songs = crate::player::plural(n, "song"));
            ui.label(RichText::new(text).font(look::title(15.0)).color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done = ui.add(egui::Button::new(tr!("Done")).min_size(vec2(56.0, 36.0)));
                self.phone.hits.push(("choose_done", done.rect));
                let more = icons::button(ui, Icon::More, 40.0, false, true, tr!("More"));
                self.phone.hits.push(("choose_more", more.rect));
                let all = ui.add(egui::Button::new(tr!("All")).min_size(vec2(48.0, 36.0)));
                self.phone.hits.push(("choose_all", all.rect));
                if chosen.len() > 1 {
                    self.phone_songs_popup(&more, pal, &chosen);
                } else if let Some(one) = chosen.first().cloned() {
                    self.phone_song_popup(&more, pal, &one, list, false);
                }
                if all.clicked() {
                    self.choose_all_songs(list);
                }
                if done.clicked() {
                    self.stop_choosing();
                }
            });
        });
        ui.add_space(4.0);
    }
}

/// The access to the phone's storage: Android's own answer (`androidstorage.rs`); the desktop
/// always has it, and the tests set it with `REALHIRES_PHONE_ACCESS` (a file path: none yet; a
/// file `<value>-read` that appears gives reading, a file `<value>` everything, and a file
/// `<value>-fails` makes `ask()` fail).
pub mod access {
    #[cfg(target_os = "android")]
    pub use crate::androidstorage::{access, ask, Access};

    #[cfg(not(target_os = "android"))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Access {
        pub read: bool,
        pub write: bool,
    }

    #[cfg(not(target_os = "android"))]
    fn gate() -> Option<String> {
        std::env::var("REALHIRES_PHONE_ACCESS").ok()
    }

    #[cfg(not(target_os = "android"))]
    pub fn access() -> Result<Access, String> {
        let exists = |p: String| std::path::Path::new(&p).exists();
        Ok(match gate() {
            Some(g) => {
                let write = exists(g.clone());
                Access { read: write || exists(format!("{g}-read")), write }
            }
            None => Access { read: true, write: true },
        })
    }

    #[cfg(not(target_os = "android"))]
    pub fn ask() -> Result<(), String> {
        match gate() {
            Some(g) if std::path::Path::new(&format!("{g}-fails")).exists() => Err("no settings page".into()),
            _ => Ok(()),
        }
    }
}

/// The page a phone's tab opens (`layout::PHONE_TABS`; None for More, which is no page).
pub fn phone_tab_page(key: &str) -> Option<Page> {
    match key {
        "home" => Some(Page::Home),
        "eq" => Some(Page::Equalizer),
        "search" => Some(Page::Search),
        "more" => None,
        k => crate::layoutwin::entry_page(k),
    }
}

/// A phone tab's icon.
pub fn phone_tab_icon(key: &str) -> Icon {
    match key {
        "home" => Icon::Home,
        "eq" => Icon::Equalizer,
        "search" => Icon::Search,
        "more" => Icon::More,
        "create" => Icon::Plus,
        "library" => Icon::Library,
        "foryou" => Icon::Sparkle,
        "songmap" => Icon::Map,
        k => crate::layoutwin::entry_icon(k),
    }
}

/// A phone tab's name under its icon (short: "EQ" for the Equalizer, as the user named it).
pub fn phone_tab_label(key: &str) -> String {
    match key {
        "eq" => tr!("EQ").to_string(),
        k => realhires::layout::PHONE_TABS.iter().find(|(x, _)| *x == k).map(|(_, n)| i18n::tr(n).to_string()).unwrap_or_default(),
    }
}
