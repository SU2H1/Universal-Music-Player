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
    /// where the full-screen page open over everything (Updates, Who's Listening?) drew its
    /// Back and its title (tests): "back", "title"
    pub page_hits: Vec<(&'static str, Rect)>,
    /// Android 1.12: `last_of_albums()` (`phonehome.rs`), made for (the history, the library)
    pub last_of_albums: Option<((u64, u64), std::sync::Arc<Vec<(String, f64)>>)>,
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
    /// APK 1.2: a sideways drag that moves the page with the finger (`Player::page_drag()`)
    pub drag: PageDrag,
    /// APK 1.2: Up Next as a page of its own over the full-screen player (`phonequeue.rs`)
    pub queue: crate::phonequeue::QueueUi,
    /// APK 1.2: the recent searches are shown under the search box (it took the keyboard, or a
    /// finger is still on them: `phonerecent.rs`)
    pub recent_open: bool,
    /// where the recent searches were drawn last (tests): "clear", an opened item ("album:…"),
    /// "words:…", "fill:…"
    pub recent: Vec<(String, Rect)>,
    /// where the Search tab's cards were drawn last (tests), by the page's English name
    /// (`phonebrowse.rs`)
    pub browse: Vec<(String, Rect)>,
    /// Android 1.3.0: the full-screen player's waveform (`phonewave.rs`)
    pub wave: crate::phonewave::Waves,
    /// Android 1.3.0: the setting a stage of Playback info opened Settings at, and when it was
    /// first shown there (scrolled to and lit up for a moment, `phoneinfo::goes()`)
    pub setting_focus: Option<(&'static str, Option<f64>)>,
    /// Android 1.3.0: the motion sensor and the cover's shift (`phonetilt.rs`)
    pub tilt: crate::phonetilt::Tilts,
}

/// APK 1.2: a finger moving the page sideways, to the next or the previous tab on a tab's own
/// page, or Back on a page opened from one (`Player::page_drag()`).
#[derive(Clone, Copy, Default, Debug)]
pub struct PageDrag {
    /// where the finger came down (while it is down)
    start: Option<egui::Pos2>,
    /// whether the drag moves the page (decided once the finger has moved `DRAG_DECIDE`
    /// points), or was left to what is under the finger
    across: Option<bool>,
    /// how far the page is moved, in points
    pub dx: f32,
    /// the page going back into place after a drag that was not enough: when it began, from where
    settle: Option<(Instant, f32)>,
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
    let pass = ui.ctx().cumulative_pass_nr();
    if down {
        if let (Some(o), Some(p)) = (origin, at) {
            if rect.contains(o) && ui.ctx().layer_id_at(o).is_none_or(|l| l == layer) {
                ui.data_mut(|m| m.insert_temp(id, (p - o, pass)));
            }
        }
        return None;
    }
    // (APK 1.2: a finger that was last seen here frames ago was lifted elsewhere: the player
    // was pulled down meanwhile, or this was not drawn)
    let (d, seen): (egui::Vec2, u64) = ui.data_mut(|m| m.remove_temp(id))?;
    if seen + 2 < pass {
        return None;
    }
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

/// APK 1.2: a haptic the app asks for itself (the user's ask of 2026-12-14: "provide haptic
/// feedback when" a song "is reordered"), over the tap's and the hold's that egui's record of the
/// frame gives (`android::haptics()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Haptic {
    /// a row lifted to be moved (Android's long-press buzz)
    #[default]
    Hold,
    /// a row passing a new place, a swipe passing the point where letting go removes the row
    Tick,
    /// a row dropped at its new place, or removed
    Confirm,
}

fn haptic_id() -> egui::Id {
    egui::Id::unique("phone-haptic")
}

/// Asks for `h` in this frame (a later ask in the same frame wins).
pub fn haptic(ctx: &egui::Context, h: Haptic) {
    ctx.data_mut(|d| {
        d.insert_temp(haptic_id(), h);
        // (the tests read what was asked)
        if cfg!(test) {
            d.get_temp_mut_or_default::<Vec<Haptic>>(egui::Id::unique("phone-haptics-asked")).push(h);
        }
    });
}

/// The haptic asked for in this frame, if any (it is then forgotten).
pub fn take_haptic(ctx: &egui::Context) -> Option<Haptic> {
    ctx.data_mut(|d| d.remove_temp::<Haptic>(haptic_id()))
}

/// Tests: every haptic asked for so far (then forgotten).
#[cfg(test)]
pub fn haptics_asked(ctx: &egui::Context) -> Vec<Haptic> {
    ctx.data_mut(|d| d.remove_temp::<Vec<Haptic>>(egui::Id::unique("phone-haptics-asked"))).unwrap_or_default()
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
/// A window as a sheet on a phone: as wide as the screen, standing on its foot, as tall as its
/// content up to `SHEET_TOP` below the screen's top (the rest scrolls), and neither moved nor
/// resized; on a wider window nothing changes. APK 1.0 showed every window so; since 1.2 only
/// the tag sheet (Edit Info, `phonetags.rs`, the user's design of 1.1) is one, every other window
/// is a page (`PhonePage`).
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

/// APK 1.2 (the user's rule of 2026-12-14: on the phone every window opens over the whole screen,
/// "Why is this like a window and not full screen. You have to make things consistent"): a window
/// of the app, which a phone shows as a page of its own (`full_page()`: Back and the title at its
/// top; Back, the back gesture and a swipe to the right close it) and a computer as the window it
/// is. In place of `.open(&mut open)` and the sheet of APK 1.0 (`PhoneSheet`).
pub trait PhonePage<'a> {
    fn phone_page(self, ctx: &egui::Context, open: &'a mut bool, title: impl Into<egui::WidgetText>) -> PageOrWindow<'a>;
}

/// A window as a phone or a computer shows it (`PhonePage`).
pub enum PageOrWindow<'a> {
    Window(egui::Window<'a>),
    Page { open: &'a mut bool, title: String },
}

impl<'a> PhonePage<'a> for egui::Window<'a> {
    fn phone_page(self, ctx: &egui::Context, open: &'a mut bool, title: impl Into<egui::WidgetText>) -> PageOrWindow<'a> {
        if is_phone(ctx) {
            PageOrWindow::Page { open, title: title.into().text().to_string() }
        } else {
            PageOrWindow::Window(self.open(open))
        }
    }
}

impl PageOrWindow<'_> {
    /// As `egui::Window::show()`: nothing while closed.
    pub fn show<R>(self, ctx: &egui::Context, add: impl FnOnce(&mut Ui) -> R) -> Option<egui::InnerResponse<Option<R>>> {
        match self {
            PageOrWindow::Window(w) => w.show(ctx, add),
            PageOrWindow::Page { open, title } => {
                if !*open {
                    return None;
                }
                let pal = crate::look::current(ctx);
                let page = full_page(ctx, &pal, &title, &title, false, add);
                if page.back {
                    *open = false;
                }
                Some(egui::InnerResponse { inner: Some(page.inner), response: page.response })
            }
        }
    }
}

fn pages_id() -> egui::Id {
    egui::Id::NULL.with("phone-full-pages")
}

/// Whether a page of `full_page()` is on top (the back gesture is then its own, not the page's
/// under it: `Player::phone_back()` is left alone).
pub(crate) fn full_page_on_top(ctx: &egui::Context) -> bool {
    let Some(top) = ctx.layer_id_at(ctx.content_rect().center()) else { return false };
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Vec<(u64, egui::LayerId)>>(pages_id())).is_some_and(|v| v.iter().any(|(n, l)| *n + 1 >= now && *l == top))
}

/// What `full_page()` drew and what was tapped on it.
pub struct FullPage<R> {
    /// Back was tapped (or the back gesture was made, or a swipe to the right)
    pub back: bool,
    /// the page's area
    pub response: egui::Response,
    /// where Back and the title were drawn (tests)
    pub back_rect: Rect,
    pub title_rect: Rect,
    pub inner: R,
}

/// APK 1.2 (the user's asks of 2026-12-14, after the Log's page of 1.1: "Make it like full screen
/// not pop up please"): a window shown as a page of its own over the whole screen, from edge to
/// edge, with Back at its top left (the back gesture closes it too, `Player::phone_back()`) and
/// its title below, where the app's other pages have them; `add` fills the rest, which scrolls.
/// `under_dialog`: a dialog opened from it stands over it (Add Profile's name), so a tap on the
/// page must not lift the page over the dialog. A swipe to the right goes Back too (`swipe_back()`).
/// Updates, Who's Listening? and a Quality Check file's details use it.
pub fn full_page<R>(ctx: &egui::Context, pal: &Palette, id: &str, title: &str, under_dialog: bool, add: impl FnOnce(&mut Ui) -> R) -> FullPage<R> {
    let screen = ctx.viewport_rect();
    let safe = ctx.content_rect();
    let area_id = egui::Id::unique(("phone-full-page", id));
    let layer = egui::LayerId::new(egui::Order::Middle, area_id);
    // the back gesture is the page's when it is on top (and not under a dialog)
    let mut back = !under_dialog && ctx.input(|i| i.key_pressed(egui::Key::BrowserBack)) && ctx.layer_id_at(safe.center()) == Some(layer);
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<Vec<(u64, egui::LayerId)>>(pages_id());
        v.retain(|(n, l)| *n + 1 >= now && *l != layer);
        v.push((now, layer));
    });
    let mut back_rect = Rect::NOTHING;
    let mut title_rect = Rect::NOTHING;
    let shown = egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .constrain(false)
        .interactable(!under_dialog)
        .show(ctx, |ui| {
            // (the page under it is neither seen nor tapped)
            let sense = if under_dialog { Sense::hover() } else { Sense::click() };
            let (all, _) = ui.allocate_exact_size(screen.size(), sense);
            ui.painter().rect_filled(all, 0.0, pal.bg);
            // Back 8 points in, in a bar TOP_BAR tall, the rest 12 in (as on the other pages)
            let bar = Rect::from_min_size(pos2(safe.left() + 8.0, safe.top()), vec2(40.0, TOP_BAR));
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)), |ui| {
                let r = icons::button(ui, Icon::Back, 40.0, false, true, tr!("Back"));
                back_rect = r.rect;
                back = r.clicked();
            });
            let inner = Rect::from_min_max(pos2(safe.left() + 12.0, bar.bottom()), pos2(safe.right() - 12.0, safe.bottom() - 10.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
                title_rect = ui.label(RichText::new(title).font(look::title(28.0)).color(pal.text)).rect;
                ui.add_space(10.0);
                egui::ScrollArea::vertical().id_salt((id, "page")).auto_shrink([false, false]).show(ui, add).inner
            })
            .inner
        });
    // (not under a dialog, which the finger is on)
    if !under_dialog && swipe_back(ctx, shown.response.layer_id, screen.width()) {
        back = true;
    }
    FullPage { back, response: shown.response, back_rect, title_rect, inner: shown.inner }
}

/// A finger on a page of `full_page()`'s moving to the right: (where it went down, whether it
/// moves the page, how far it has; the time and distance a page let go of springs back from).
#[derive(Clone, Copy, Default)]
struct SwipeBack {
    start: Option<egui::Pos2>,
    across: Option<bool>,
    dx: f32,
    settle: Option<(f64, f32)>,
}

/// APK 1.2 (issue #96, the user's ask of 2026-12-14: "swiping left to right should have same
/// function as back button like in browser"): a page of `full_page()` on `layer` follows a
/// finger moving it to the right, as the app's other pages do (`Player::page_drag()`), and goes
/// Back (true) when let go `TAB_SWIPE` of the width away, or thrown; otherwise it springs back.
fn swipe_back(ctx: &egui::Context, layer: egui::LayerId, width: f32) -> bool {
    let id = layer.id.with("swipe-back");
    let mut d: SwipeBack = ctx.data(|m| m.get_temp(id)).unwrap_or_default();
    let (origin, at, down, vel, time) =
        ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity(), i.time));
    let mut back = false;
    if down {
        if let (Some(o), Some(p)) = (origin, at) {
            if d.start.is_none() {
                d.start = Some(o);
                d.across = (ctx.layer_id_at(o) != Some(layer)).then_some(false);
                d.settle = None;
            }
            let moved = p - o;
            if d.across.is_none() && moved.length() > DRAG_DECIDE {
                d.across = Some(moved.x > 0.0 && moved.x > 2.5 * moved.y.abs());
            }
            if d.across == Some(true) {
                d.dx = (moved.x - DRAG_DECIDE).max(0.0);
                ctx.request_repaint();
            }
        }
    } else if d.start.take().is_some() && d.across.take() == Some(true) {
        let thrown = vel.x > FLICK && d.dx > SWIPE * 0.5;
        if d.dx >= (width * TAB_SWIPE).max(SWIPE) || thrown {
            back = true;
        } else if crate::phoneanim::on() && d.dx > 0.0 {
            d.settle = Some((time, d.dx));
        }
        d.dx = 0.0;
    }
    let mut shift = if back { 0.0 } else { d.dx };
    if let Some((since, from)) = d.settle {
        let t = ((time - since) * 1000.0) as f32 / SETTLE_MS;
        if t >= 1.0 {
            d.settle = None;
        } else {
            shift = from * (1.0 - crate::phoneanim::ease_out(t));
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|m| m.insert_temp(id, d));
    ctx.set_transform_layer(layer, egui::emath::TSTransform::from_translation(vec2(shift, 0.0)));
    back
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

/// 2.53: a text box with the keyboard stays in view on a phone: the keyboard takes the lower half
/// of the window, and the page scrolls until the box stands over it (the user's report of
/// 2026-12-25: a search box at the end of a page, "text doesn't work, keyboard just pops up").
/// Called with the box's response each frame, inside the page's scroll area.
pub(crate) fn keep_in_view(r: &egui::Response) {
    let key = r.id.with("keep-in-view");
    if !is_phone(&r.ctx) || !r.has_focus() {
        r.ctx.data_mut(|d| d.remove_temp::<f32>(key));
        return;
    }
    // (the keyboard slides in over several frames: each new height counts)
    let height = r.ctx.content_rect().height();
    let before = r.ctx.data_mut(|d| {
        let before = d.get_temp::<f32>(key);
        d.insert_temp(key, height);
        before
    });
    if before != Some(height) {
        r.scroll_to_me(None);
        r.ctx.request_repaint();
    }
}

/// APK 1.2: a phone's scrolling. A page never stretches past its ends (the user's report of
/// 2026-12-14: holding and pulling down at the top of an artist's page showed an empty band above
/// its picture, "make it stiff"), and its scroll bar is a thin mark a finger cannot grab, so it
/// never takes a tap meant for a button beside it ("Scroll bar reacts when trying to press X
/// button"); the content scrolls under the finger. A computer keeps egui's own (put back when a
/// narrow window grows wide again). Android 1.14: the explanation that a held finger opens fits
/// the screen (egui's is 500 points wide, and a phone is 360 to 430).
pub fn phone_scrolling(ctx: &egui::Context, phone: bool) {
    let id = egui::Id::NULL.with("computer-scroll-style");
    let style = ctx.global_style();
    let is_phone_style = !style.spacing.scroll.kinetic.rubber_band;
    if is_phone_style == phone {
        return;
    }
    if phone {
        ctx.data_mut(|d| d.insert_temp(id, style.spacing.scroll.clone()));
        ctx.all_styles_mut(|s| {
            let scroll = &mut s.spacing.scroll;
            scroll.kinetic.rubber_band = false;
            scroll.floating = true;
            scroll.floating_allocated_width = 0.0;
            scroll.bar_width = 3.0;
            scroll.floating_width = 2.0;
            scroll.bar_inner_margin = 0.0;
            scroll.bar_outer_margin = 2.0;
            s.spacing.tooltip_width = 320.0;
        });
    } else {
        let saved: Option<egui::style::ScrollStyle> = ctx.data(|d| d.get_temp(id));
        ctx.all_styles_mut(|s| {
            s.spacing.scroll = saved.clone().unwrap_or_default();
            s.spacing.scroll.kinetic.rubber_band = true;
            s.spacing.tooltip_width = egui::style::Spacing::default().tooltip_width;
        });
    }
}

/// How far across the page a swipe to the next tab goes at least (a share of its width).
pub const TAB_SWIPE: f32 = 0.25;
/// How far a finger moves before the page knows whether it goes sideways (points).
pub const DRAG_DECIDE: f32 = 12.0;
/// A finger thrown sideways at least this fast (points a second) turns the page after a short way.
pub const FLICK: f32 = 900.0;
/// How long a page (or the full-screen player) takes to go back into place (ms).
pub const SETTLE_MS: f32 = 180.0;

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
        /// APK 1.2: how fast a row let go of still moves (points a second), and towards which
        /// offset a row of pages settles
        vel: f32,
        settle: Option<f32>,
    }
    no_swipe.push(rect);
    let most = (content - rect.width()).max(0.0);
    let mut row: Row = ui.data(|m| m.get_temp(id)).unwrap_or_default();
    let (origin, at, down, vx, dt) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity().x, i.stable_dt.min(0.1)));
    let ours = |o: egui::Pos2| rect.contains(o) && ui.ctx().layer_id_at(o).is_none_or(|l| l == ui.layer_id());
    if down {
        if let (Some(o), Some(p)) = (origin, at) {
            if row.start.is_none() && ours(o) {
                row.start = Some((o, row.offset));
                row.across = None;
                row.vel = 0.0;
                row.settle = None;
            }
            if let Some((o, from)) = row.start {
                let d = p - o;
                // (APK 1.2, the user's report "Made for You is hard to swipe": a row takes a
                // finger going more sideways than up or down, decided sooner)
                if row.across.is_none() && d.length() > DRAG_DECIDE * 0.6 {
                    let across = d.x.abs() > d.y.abs() * 0.8;
                    row.across = Some(across);
                    // (the user's report of 2026-12-14, "Scrolling left/right is hard": the
                    // page's own up-and-down scrolling lets go of the finger, so the page holds
                    // still while the row moves)
                    if across {
                        ui.ctx().set_dragged_id(id);
                    }
                }
                if row.across == Some(true) {
                    row.offset = (from - d.x).clamp(0.0, most);
                    // (the finger's speed, kept: the frame it lifts in may know none)
                    if vx != 0.0 {
                        row.vel = -vx;
                    }
                    ui.ctx().request_repaint();
                }
            }
        }
    } else if let Some((_, from)) = row.start.take() {
        if row.across == Some(true) {
            let vx = if vx != 0.0 { vx } else { -row.vel };
            match page {
                Some(w) => {
                    // a page further on a short way with a flick, else past a fifth of a page.
                    // How far the finger went is how far the row moved: Android lifts a finger
                    // and loses the pointer in one frame, which then has no position (Android
                    // 1.3.0, the user's report of 2026-12-15, "I can't swipe recently played's
                    // 2nd page": that frame read as no move, so the page sprang back)
                    let d = from - row.offset;
                    let now = (from / w).round();
                    let flick = vx.abs() > FLICK * 0.5;
                    let to = if d < -w * 0.2 || (flick && vx < 0.0 && d < 0.0) {
                        now + 1.0
                    } else if d > w * 0.2 || (flick && vx > 0.0 && d > 0.0) {
                        now - 1.0
                    } else {
                        now
                    };
                    row.settle = Some((to * w).clamp(0.0, most));
                    row.vel = 0.0;
                }
                // a row let go of while moving goes on, slowing down (as a list does)
                None => row.vel = -vx,
            }
        }
        row.across = None;
    } else if let Some(to) = row.settle {
        // a row of pages glides into place
        let step = (to - row.offset) * (1.0 - (-dt / 0.06).exp());
        row.offset += step;
        if (to - row.offset).abs() < 0.5 || !crate::phoneanim::on() {
            row.offset = to;
            row.settle = None;
        } else {
            ui.ctx().request_repaint();
        }
    } else if row.vel.abs() > 20.0 && crate::phoneanim::on() {
        row.offset += row.vel * dt;
        row.vel *= (-dt / 0.35).exp();
        if row.offset <= 0.0 || row.offset >= most {
            row.vel = 0.0;
        }
        ui.ctx().request_repaint();
    } else {
        row.vel = 0.0;
    }
    row.offset = row.offset.clamp(0.0, most);
    ui.data_mut(|m| m.insert_temp(id, row));
    row.offset
}

/// APK 1.2 (the user's report of 2026-12-14, "Scrolling left/right is hard"): a row in an
/// egui `ScrollArea` that moves sideways (the Search page's Albums, Artists, Genres and
/// Composers, the Library's Recently Added). On a phone a finger moves it as `sideways()` moves
/// the app's own rows: going up or down over it scrolls the page (a plain horizontal
/// `ScrollArea` took that finger and held the page still), going sideways moves the row while
/// the page holds still, and a row thrown goes on; elsewhere a plain horizontal `ScrollArea`.
/// The caller puts the row's `inner_rect` into `Phone::no_swipe`.
pub fn row<R>(ui: &mut Ui, id: egui::Id, add: impl FnOnce(&mut Ui) -> R) -> egui::scroll_area::ScrollAreaOutput<R> {
    let area = egui::ScrollArea::horizontal().id_salt(id);
    if !is_phone(ui.ctx()) {
        return area.show(ui, add);
    }
    // (where the row was in the last frame and how wide its content was)
    let geom = id.with("phone-row-geom");
    let (rect, content): (Rect, f32) = ui.data(|m| m.get_temp(geom)).unwrap_or((Rect::ZERO, 0.0));
    let off = sideways(ui, id.with("phone-row"), rect, content, None, &mut Vec::new());
    let out = area
        .scroll_source(egui::scroll_area::ScrollSource::NONE)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(off)
        .show(ui, add);
    ui.data_mut(|m| m.insert_temp(geom, (out.inner_rect, out.content_size.x)));
    out
}

/// The right margin a phone's search field keeps for `clear_button()` (points).
pub const CLEAR_ROOM: i8 = 40;

/// APK 1.2 (the user's ask of 2026-12-14: "There should be a X in right of search bar to clear
/// search bar"): an ✕ at the right end of the search field `field` while `text` holds anything
/// (the field keeps `CLEAR_ROOM` free there); a tap empties it and leaves the field with the
/// keyboard. True when it was tapped.
pub fn clear_button(ui: &mut Ui, field: &egui::Response, text: &mut String) -> bool {
    if text.is_empty() {
        return false;
    }
    let at = Rect::from_center_size(pos2(field.rect.right() - 20.0, field.rect.center().y), vec2(36.0, 36.0));
    let resp = ui.interact(at, field.id.with("clear"), Sense::click());
    let pal = crate::look::current(ui.ctx());
    let p = ui.painter();
    p.circle_filled(at.center(), 11.0, if resp.is_pointer_button_down_on() { pal.hover } else { pal.secondary.gamma_multiply(0.3) });
    crate::icons::paint(p, Rect::from_center_size(at.center(), vec2(16.0, 16.0)), crate::icons::Icon::Close, pal.text);
    if resp.clicked() {
        text.clear();
        field.request_focus();
        return true;
    }
    false
}

/// The widest a phone held sideways is (points; the largest phones are about 930 across).
pub const PHONE_SIDEWAYS: f32 = 960.0;

/// Where a phone's list of songs stands (`phone_song_rows_under()`): scrolling by itself, under a
/// head that scrolls away with it, or in a page that scrolls as a whole.
pub(crate) enum Rows<'a> {
    Scrolling,
    Under(&'a dyn Fn(&mut Player, &mut Ui)),
    InPage,
}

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
        // Android 1.6.0: the Skin Head layout has a bar at the top instead of the tabs at the foot
        // (`phonethemes.rs`); its Home is the phone's, and More is the side drawer
        let skinhead = self.state.layout.skinhead();
        if skinhead {
            if self.page == Page::Library {
                self.page = Page::Home;
            }
            if std::mem::take(&mut self.phone.more) {
                self.phone.drawer = true;
            }
        }
        // a Settings tab opened earlier is closed when Settings is left
        if self.page != Page::Settings {
            self.phone.settings_tab = false;
        }
        // (a window open over the page takes the back gesture itself)
        let back_key = ui.ctx().input(|i| i.key_pressed(egui::Key::BrowserBack));
        if back_key && self.folder_browser.is_none() {
            // an open pop-out menu first (and only it: a page over the screen keeps its place)
            if egui::Popup::is_any_open(ui.ctx()) {
                egui::Popup::close_all(ui.ctx());
                ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack));
            } else if !full_page_on_top(ui.ctx()) {
                // (a page of `full_page()` on top takes the gesture itself, APK 1.2)
                self.phone_back();
            }
        }
        // the user's word of 2026-12-13 on the first phone layout, "There's so much clutter": the
        // tabs' own pages have no bar at the top, only the profile picture beside their title (a
        // tap opens Settings); a page opened from them only its Back; the small player only while
        // a song is loaded
        let root = self.phone_root();
        // an album's or an artist's page has its Back over the cover at its top, and (2.60) the
        // remote of an add-on in a bar of its picture's colour
        let hero = self.phone_hero() || self.on_addon_remote();
        if (!root || skinhead) && !hero {
            egui::Panel::top("phone-top")
                .exact_size(TOP_BAR)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::symmetric(8, 4)))
                .show(ui, |ui| if skinhead { self.skinhead_phone_bar(ui, pal) } else { self.phone_top_bar(ui, pal) });
        }
        if !skinhead {
            egui::Panel::bottom("phone-nav")
                .exact_size(NAV_BAR)
                .resizable(false)
                .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(4, 4)))
                .show(ui, |ui| self.phone_nav(ui, pal));
        }
        if self.now.is_some() {
            egui::Panel::bottom("phone-mini")
                .exact_size(MINI_PLAYER)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::symmetric(10, 8)))
                .show(ui, |ui| self.phone_mini(ui, pal));
        }
        // 2.16: another computer's library in use: its name and Disconnect, above the page
        let above = ui.available_rect_before_wrap().top();
        self.connected_panel(ui, pal);
        self.download_panel(ui, pal); // Android 1.10: songs of its library on their way to the phone
        let under_line = ui.available_rect_before_wrap().top() > above;
        egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
            let panel = ui.max_rect();
            // APK 1.2: a finger moving the page sideways (with the controls that take sideways
            // drags as they were drawn in the last frame)
            let drag = if self.phone.drawer { 0.0 } else { self.page_drag(ui, panel) };
            self.phone.no_swipe.clear();
            // APK 1.1 (the user's report on 1.0: "No animations"): a page opened from this one
            // slides in from the right, Back from the left, and a tab fades in (`phoneanim.rs`)
            let (dx, alpha) = self.page_shift(ui.ctx(), panel.width());
            let (dx, alpha) = (dx + drag, alpha * (1.0 - 0.35 * (drag.abs() / panel.width()).min(1.0)));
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
                let top = if root || under_line { 8 } else { 0 };
                let margin = if hero { Margin::ZERO } else { Margin { left: 12, right: 12, top, bottom: 10 } };
                Frame::new().inner_margin(margin).show(ui, |ui| {
                    if self.page == Page::Search && !self.main_phone() {
                        self.phone_search_box(ui, pal);
                        ui.add_space(8.0);
                    }
                    self.content(ui, pal)
                });
            }
            });
            // the profile picture at the right of a tab's title (drawn last, so it is on top)
            // (the Mainstream and the Ethical layout have it at their left, Skin Head in its bar)
            if root && !skinhead && !self.phone_left_avatar() {
                let at = Rect::from_min_size(pos2(panel.right() - 12.0 - AVATAR + drag, panel.top() + 8.0), vec2(AVATAR, AVATAR));
                ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| self.phone_avatar(ui, pal));
            }
        });
        self.home_menu(ui.ctx(), pal);
        if self.main_phone() {
            self.main_create_card(ui.ctx(), pal);
        }
        if self.phone.drawer {
            self.phone_drawer(ui.ctx(), pal);
        }
    }

    /// Android 1.11: what a computer's playback bar says for a few seconds (`show_note()`), on a
    /// card over the page: a phone showed none of it. A tap takes it away before its time.
    pub(crate) fn phone_note(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some((text, until, _)) = &self.lcd_note else { return };
        if Instant::now() >= *until {
            self.lcd_note = None;
            return;
        }
        let text = i18n::tr_text(text).to_string();
        let screen = ctx.content_rect();
        let font = look::text(13.5);
        let galley = ctx.fonts_mut(|f| f.layout(text, font, pal.text, screen.width() - 56.0));
        let size = vec2(screen.width() - 24.0, galley.size().y + 24.0);
        // above the small player and the tabs, or under the top of the full-screen player
        let top = if self.full_screen.is_some() { screen.top() + TOP_BAR + 8.0 } else { screen.bottom() - NAV_BAR - MINI_PLAYER - 8.0 - size.y };
        let mut seen = false;
        egui::Area::new(egui::Id::new("phone-note")).order(egui::Order::Foreground).fixed_pos(pos2(screen.left() + 12.0, top)).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::same(12), pal.sidebar);
            ui.painter().rect_stroke(rect, CornerRadius::same(12), egui::Stroke::new(1.0, pal.separator), egui::StrokeKind::Inside);
            ui.painter().galley(pos2(rect.left() + 16.0, rect.top() + 12.0), galley, pal.text);
            seen = resp.clicked();
        });
        if seen {
            self.lcd_note = None;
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
        } else if self.updates.window && self.confirm.is_none() {
            self.updates.window = false; // the Updates page (APK 1.2)
        } else if self.connlib.picker {
            self.keep_connected_profile(); // 2.58: the same page, of the computer whose library is in use
        } else if self.profiles.picker && self.name_dialog.is_none() {
            self.profiles.picker = false; // Who's Listening? (APK 1.2): the profile in use goes on
        } else if self.page == Page::Quality && self.scanner.phone_file {
            self.scanner.phone_file = false; // a Quality Check file's page (APK 1.2)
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
            // APK 1.2: the cards for every page first (`phonebrowse.rs`, the user's ask of
            // 2026-12-14); a tap on the box takes the keyboard, and so does the tab tapped again
            return;
        }
        self.phone.focus_search = true;
    }

    /// The search box above the search page (the sidebar's, as the desktop has it), under the
    /// page's title.
    fn phone_search_box(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone_title(ui, pal, tr!("Search"));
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
            .margin(Margin { left: 10, right: CLEAR_ROOM, top: 9, bottom: 9 });
        let r = ui.add(search);
        if std::mem::take(&mut self.phone.focus_search) {
            r.request_focus();
        }
        self.phone.hits.push(("search_box", r.rect));
        let cleared = clear_button(ui, &r, &mut self.search);
        if r.changed() || cleared {
            self.search_due = Some(Instant::now() + Duration::from_millis(if cleared { 0 } else { 200 }));
        }
        // APK 1.2: the words go among the recent searches once the box lets go of the keyboard
        // (Enter, a tap on a result, the back gesture; `phonerecent.rs`)
        if r.lost_focus() && self.state.note_search(&self.search) {
            self.state_dirty = true;
        }
        // the recent searches show while the box has the keyboard, and stay while a finger is on
        // them (the box lets go of it when the tap on one ends)
        let held = ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) || egui::Popup::is_any_open(ui.ctx());
        self.phone.recent_open = self.search.trim().is_empty() && (r.has_focus() || (self.phone.recent_open && held));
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
            let name = self.phone_tab_name(key);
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

    /// The page's sideways move in this frame (points): a finger dragging the page sideways
    /// moves it along (the user's report of 2026-12-14: swiping "feels sluggish/laggy aka not
    /// responsive"). Let go a quarter of the page across (`TAB_SWIPE`), or thrown (`FLICK`), and a
    /// tab's own page shows the next or the previous tab (the user's ask of 2026-12-13, "Be able to
    /// swipe between tabs"), a page opened from a tab goes Back when the finger went right (the
    /// user's ask of 2026-12-14, "swiping left to right should have same function as back button
    /// like in browser"); otherwise the page goes back into place. Not from a control that a finger
    /// drags sideways (`Phone::no_swipe`), over a window, while songs are chosen, or for a drag
    /// mostly up or down (the user's word of 2026-12-13: "make swipe detection proper so user
    /// isn't accidently swiped to different tab"), which scrolls the page.
    pub(crate) fn page_drag(&mut self, ui: &Ui, page: Rect) -> f32 {
        let (origin, at, down, vel) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity()));
        let root = self.phone_root();
        // (Create's card is no page to swipe to)
        let tabs: Vec<String> = if root { self.phone_tabs().into_iter().filter(|k| k != "create").collect() } else { vec![] };
        let tab_at = tabs.iter().position(|k| self.phone_tab_on(k));
        // where the page may go: to the left (the next tab), to the right (the previous tab, or Back)
        let (can_left, can_right) = match tab_at {
            Some(i) => (i + 1 < tabs.len(), i > 0),
            None if root => (false, false),
            None => (false, true),
        };
        let mut d = self.phone.drag;
        if down {
            if let (Some(o), Some(p)) = (origin, at) {
                if d.start.is_none() {
                    let ours = !self.phone_choosing()
                        && page.contains(o)
                        && !self.phone.no_swipe.iter().any(|r| r.contains(o))
                        && ui.ctx().layer_id_at(o).is_none_or(|l| l == ui.layer_id());
                    d.start = Some(o);
                    d.across = (!ours).then_some(false);
                    d.settle = None;
                }
                let moved = p - o;
                if d.across.is_none() && moved.length() > DRAG_DECIDE {
                    let way_ok = if moved.x < 0.0 { can_left } else { can_right };
                    d.across = Some(moved.x.abs() > 2.5 * moved.y.abs() && way_ok);
                }
                if d.across == Some(true) {
                    // (from where the page was decided to move, so it does not jump)
                    let x = moved.x - DRAG_DECIDE * moved.x.signum();
                    let free = if x < 0.0 { can_left } else { can_right };
                    d.dx = if free { x } else { x * 0.25 };
                    ui.ctx().request_repaint();
                }
            }
        } else if d.start.take().is_some() {
            if d.across.take() == Some(true) {
                let thrown = vel.x.abs() > FLICK && vel.x.signum() == d.dx.signum() && d.dx.abs() > SWIPE * 0.5;
                let far = d.dx.abs() >= (page.width() * TAB_SWIPE).max(SWIPE);
                let way_ok = if d.dx < 0.0 { can_left } else { can_right };
                if (far || thrown) && way_ok {
                    let left = d.dx < 0.0;
                    d.dx = 0.0;
                    self.phone.drag = d;
                    match tab_at {
                        Some(i) => {
                            let to = if left { i + 1 } else { i - 1 };
                            if tabs[i] == "more" {
                                self.phone.more = false;
                            }
                            // the next tab comes in from the right, the previous one from the left
                            self.phone.anim.next_dir = Some(if left { 1.0 } else { -1.0 });
                            self.phone_open_tab(&tabs[to]);
                        }
                        None => self.phone_back(),
                    }
                    return 0.0;
                }
                if crate::phoneanim::on() && d.dx != 0.0 {
                    d.settle = Some((Instant::now(), d.dx));
                }
                d.dx = 0.0;
            }
        }
        if let Some((since, from)) = d.settle {
            let t = since.elapsed().as_secs_f32() * 1000.0 / SETTLE_MS;
            if t >= 1.0 {
                d.settle = None;
            } else {
                ui.ctx().request_repaint();
                self.phone.drag = d;
                return from * (1.0 - crate::phoneanim::ease_out(t));
            }
        }
        self.phone.drag = d;
        d.dx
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
        self.phone_song_rows_under(ui, pal, list, name, folders, played, Rows::Scrolling);
    }

    /// Android 1.18.0: `phone_song_rows()` as a part of a page that scrolls as a whole (a
    /// composer's page, under the albums).
    pub(crate) fn phone_song_rows_in_page(&mut self, ui: &mut Ui, pal: &Palette, list: &[String], name: &str) {
        self.phone_song_rows_under(ui, pal, list, name, &[], None, Rows::InPage);
    }

    /// `phone_song_rows()` where `place` says: with a head drawn over the first row, scrolling
    /// with the list (the Skin Head layout's Recents), or inside a page.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn phone_song_rows_under(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        list: &[String],
        name: &str,
        folders: &[(String, String, usize)],
        played: Option<&HashMap<String, f64>>,
        place: Rows,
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
        let area = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("songs", name));
        let rows = nf + list.len();
        let mut draw = |me: &mut Self, ui: &mut Ui, range: std::ops::Range<usize>| {
            me.rows_on_screen = crate::pages::songs_on_screen(&range, nf, rows);
            for i in range {
                if i < nf {
                    if let Some(p) = me.folder_row(ui, pal, &folders[i], i, w) {
                        open = Some(p);
                    }
                    continue;
                }
                let path = &list[i - nf];
                let (rect, resp) = ui.allocate_exact_size(vec2(w, rh), Sense::click());
                let p = ui.painter_at(rect);
                let more_rect = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(40.0, 44.0));
                let more = ui.interact(more_rect, ui.id().with(("phone-song-more", name, i)), Sense::click());
                if resp.is_pointer_button_down_on() || me.song_chosen(path) {
                    p.rect_filled(rect, CornerRadius::same(8), pal.selection);
                }
                icons::paint(&p, Rect::from_center_size(more_rect.center(), vec2(22.0, 22.0)), Icon::More, pal.secondary);
                let p2 = path.clone();
                // ⋮ on one of several chosen songs: their menu, as a right click does on a desktop
                let several = me.chosen_in(list);
                if several.len() > 1 && several.contains(&p2) {
                    me.phone_songs_popup(&more, pal, &several);
                } else {
                    me.phone_song_popup(&more, pal, &p2, list, false);
                }
                // holding a row chooses it (the user's report of 2026-12-11: choosing several
                // songs by holding one); its menu is the ⋮
                if resp.long_touched() {
                    held = Some(path.clone());
                }
                me.phone.rows.push((path.clone(), rect, more_rect));
                let Some(t) = me.lib.track(path).cloned() else {
                    // a playlist's song whose file is gone
                    let g = crate::pages::elided(ui, &realhires::paths::file_name(path), look::text(15.0), pal.secondary, more_rect.left() - rect.left() - 16.0);
                    p.galley(pos2(rect.left() + 8.0, rect.top() + 10.0), g, pal.secondary);
                    p.text(pos2(rect.left() + 8.0, rect.bottom() - 16.0), Align2::LEFT_CENTER, tr!("Not in the library"), look::text(13.0), pal.secondary);
                    continue;
                };
                let side = rh - 14.0;
                let cover_rect = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - side / 2.0), vec2(side, side));
                let album = me.lib.album_index.get(&t.song().album_key()).copied();
                let tex = album.and_then(|a| me.covers.get(&me.lib.albums[a].key, &me.lib.album_paths[a]));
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
        };
        // the rows of a list that scrolls with what is over it: only those on the screen are drawn
        let mut in_page = |me: &mut Self, ui: &mut Ui| {
            let step = rh + ui.spacing().item_spacing.y;
            let top = ui.cursor().top();
            let clip = ui.clip_rect();
            let at = |y: f32| ((y - top) / step).max(0.0) as usize;
            let (first, last) = (at(clip.top()).min(rows), (at(clip.bottom()) + 1).min(rows));
            let (rect, _) = ui.allocate_exact_size(vec2(w, (rows as f32 * step - ui.spacing().item_spacing.y).max(0.0)), Sense::hover());
            let shown = Rect::from_min_max(pos2(rect.left(), rect.top() + first as f32 * step), rect.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(shown).id_salt("rows"), |ui| {
                ui.skip_ahead_auto_ids(first); // (a row keeps its id while the list scrolls)
                draw(me, ui, first..last);
            });
        };
        match place {
            Rows::Scrolling => {
                area.show_rows(ui, rh, rows, |ui, range| draw(self, ui, range));
            }
            Rows::Under(head) => {
                area.show(ui, |ui| {
                    head(self, ui);
                    in_page(self, ui);
                });
            }
            Rows::InPage => in_page(self, ui),
        }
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
