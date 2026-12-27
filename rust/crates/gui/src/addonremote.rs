//! 2.60 (issue #140): the remote of an add-on of a paired player (core `addonremote.rs`): a screen
//! the add-on draws for this device, with which the user works it on the other one (Karaoke: the
//! next songs, the key, the parts without words).
//!
//! * It is a page of the Network page (`addon_key()`), on a phone and on a computer, reached from
//!   that player's page (`addon_rows()`), from its ⋯ on a phone's Network page and, while its
//!   library is in use, from the Library page (`far_addon_entries()`). Which add-ons a player has
//!   is kept with its pairing (`Link::addons`) and asked again while one of those pages is shown
//!   (`far_addons_tick()`).
//! * The picture fills the page under a bar of its own colour with Back. One request at a time
//!   fetches it and tells what the user did since the last (`AddonRemote::due()`): at once when
//!   there is something to tell and again a moment later, when it has taken effect there, else as
//!   often as the add-on says.
//! * The covers come from the other player, small, and only those in sight (`Covers`).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, CornerRadius, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use realhires::addonremote::{Ask, Offered, Picture, Reply, MAX_INPUTS};
use realhires::json::Value;
use realhires::remote::{self, Link};
use realhires::{i18n, netshare, tr, upnp};

use crate::addonstage::{place, Hands};
use crate::icons::{self, Icon};
use crate::library_pages::LibraryEntry;
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::phonelibrary::End;
use crate::player::{Page, Player};
use crate::remotectl::Job;

/// The start of a Network page key that is the remote of an add-on.
const PREFIX: &str = "addon\u{1f}";
/// The height of the bar with Back, as a phone's own.
const BAR: f32 = crate::phone::TOP_BAR;
/// What the user does is told at most this often (a slider that is moved).
const TELLS: Duration = Duration::from_millis(50);
/// The rows a part was scrolled to are asked for this long after the last request.
const SCROLLED: Duration = Duration::from_millis(150);
/// When what the user did has taken effect in the other player, soon and at the latest.
const EFFECTS: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(1000)];
/// A slider stays where the user put it for so long.
const PUT: Duration = Duration::from_millis(700);
/// A player that did not answer is asked again after this.
const RETRY: Duration = Duration::from_secs(2);
/// The add-ons of a player are asked for again after this, while a page that lists them is shown.
const ADDONS: Duration = Duration::from_secs(20);

/// The Network page key of the remote of the add-on `addon` of the player at `location`.
pub fn addon_key(addon: &str, location: &str) -> String {
    format!("{PREFIX}{addon}\u{1f}{location}")
}

/// The add-on and the player of such a key.
pub fn is_addon_key(key: &str) -> Option<(&str, &str)> {
    let (addon, location) = key.strip_prefix(PREFIX)?.split_once('\u{1f}')?;
    (realhires::addons::valid_id(addon) && upnp::is_local_url(location)).then_some((addon, location))
}

/// The remote shown, or shown last: coming back to it shows its last picture at once.
pub struct AddonRemote {
    pub location: String,
    pub addon: String,
    /// None: it has not answered yet
    pub picture: Option<Picture>,
    /// what the answers call that picture
    mark: String,
    /// for how long a picture is good
    every: Duration,
    size: Vec2,
    /// the size and how far each part was scrolled, as the last request told
    told: (Vec2, Vec<(String, f32)>),
    asking: bool,
    asked: Option<Instant>,
    heard: Option<Instant>,
    /// when to ask again because of what the user did
    again: Vec<Instant>,
    /// what the user did that no request has told yet
    done: Vec<Value>,
    /// when the slider the user has put somewhere shows the add-on's value again
    put: Option<Instant>,
    pub(crate) hands: Hands,
    /// why the last request failed ("": it answered), and how many did in a row
    pub error: String,
    misses: u32,
    asks: Sender<(String, Ask)>,
    replies: Receiver<Result<Reply, String>>,
}

impl AddonRemote {
    fn open(addon: &str, location: &str, token: &str, ctx: &egui::Context) -> AddonRemote {
        let base = Link { location: location.to_string(), ..Default::default() }.base();
        let (asks, jobs) = channel::<(String, Ask)>();
        let (tx, replies) = channel();
        let (at, id, wake) = (base.clone(), addon.to_string(), ctx.clone());
        let _ = std::thread::Builder::new().name("addon-remote".into()).spawn(move || {
            while let Ok((token, ask)) = jobs.recv() {
                if tx.send(remote::addon(&at, &token, &id, &ask)).is_err() {
                    return;
                }
                wake.request_repaint();
            }
        });
        let mut hands = Hands::of(addon);
        hands.salt = format!("{location}\u{1f}{addon}");
        hands.away = Some(Covers::new(base, token.to_string(), ctx));
        AddonRemote {
            location: location.to_string(),
            addon: addon.to_string(),
            picture: None,
            mark: String::new(),
            every: RETRY,
            size: Vec2::ZERO,
            told: Default::default(),
            asking: false,
            asked: None,
            heard: None,
            again: vec![],
            done: vec![],
            put: None,
            hands,
            error: String::new(),
            misses: 0,
            asks,
            replies,
        }
    }

    /// The answers that came; the text one of them wants to be shown for a moment.
    fn hear(&mut self) -> Option<String> {
        let mut notice = None;
        while let Ok(reply) = self.replies.try_recv() {
            self.asking = false;
            self.heard = Some(Instant::now());
            match reply {
                Ok(r) => {
                    self.error.clear();
                    self.misses = 0;
                    self.every = Duration::from_secs_f32(r.every);
                    self.mark = r.mark;
                    self.picture = r.picture.or(self.picture.take());
                    notice = Some(r.notice).filter(|n| !n.is_empty()).or(notice);
                }
                Err(e) => {
                    self.misses += 1;
                    self.error = e;
                }
            }
        }
        notice
    }

    /// What the user did, for the next request.  Where a slider passed and what a field held
    /// before is not worth telling any more.
    fn note(&mut self, did: Vec<Value>) {
        if did.is_empty() {
            return;
        }
        let now = Instant::now();
        self.again = EFFECTS.iter().map(|e| now + *e).collect();
        for v in did {
            let passed = |o: &Value| o.get("key") == v.get("key") && (o.get("moving").is_some() || o.get("value").and_then(Value::as_str).is_some());
            self.done.retain(|o| !passed(o));
            self.done.push(v);
        }
        let over = self.done.len().saturating_sub(MAX_INPUTS);
        self.done.drain(..over);
    }

    /// When the add-on is asked next (None: it is being asked).
    fn due(&self) -> Option<Instant> {
        if self.asking {
            return None;
        }
        let Some(asked) = self.asked else { return Some(Instant::now()) };
        if !self.done.is_empty() {
            return Some(asked + TELLS);
        }
        let every = if self.error.is_empty() { self.every } else { RETRY };
        let mut next = self.heard.unwrap_or(asked) + every;
        if self.error.is_empty() && (self.told.0 != self.size || self.told.1 != self.hands.scroll) {
            next = next.min(asked + SCROLLED);
        }
        Some(self.again.iter().copied().fold(next, Instant::min))
    }

    fn ask(&mut self, token: &str) {
        let now = Instant::now();
        self.told = (self.size, self.hands.scroll.clone());
        let ask = Ask {
            width: self.size.x,
            height: self.size.y,
            scroll: self.hands.scroll.clone(),
            input: std::mem::take(&mut self.done),
            language: i18n::language().to_string(),
            have: if self.picture.is_some() { self.mark.clone() } else { String::new() },
        };
        self.asking = self.asks.send((token.to_string(), ask)).is_ok();
        self.asked = Some(now);
        self.again.retain(|t| *t > now);
    }

    /// The slider the user has let go of shows the add-on's value once that knows of it.
    fn let_go(&mut self) {
        let put = self.hands.slider.as_ref().is_some_and(|s| !s.2);
        if !put {
            self.put = None;
        } else if self.put.get_or_insert_with(|| Instant::now() + PUT) <= &mut Instant::now() {
            (self.hands.slider, self.put) = (None, None);
        }
    }
}

// ------------------------------------------------------------------------- the covers ---

/// A song's code, and whether its cover is the large one.
type Cover = (String, bool);
/// A cover wider than so many pixels on the screen is asked for in its full size.
const SMALL: f32 = remote::SMALL_COVER as f32 * 1.4;
/// At most so many covers are kept, and so many threads fetch them.
const KEPT: usize = 200;
const FETCHERS: usize = 3;

#[derive(Default)]
struct Wanted {
    /// those in sight that are not there yet, and those being fetched
    list: Vec<Cover>,
    busy: HashSet<Cover>,
    closed: bool,
}

/// The covers of another player's songs, for the pictures of its add-on.
pub(crate) struct Covers {
    /// (None: the song has none), and in which frame each was shown last
    have: HashMap<Cover, (Option<TextureHandle>, u64)>,
    frame: u64,
    missing: Vec<Cover>,
    wanted: Arc<(Mutex<Wanted>, Condvar)>,
    /// None: it could not be fetched
    rx: Receiver<(Cover, Option<Option<egui::ColorImage>>)>,
    /// none is asked for until then: the last could not be fetched
    rest: Option<Instant>,
}

impl Drop for Covers {
    fn drop(&mut self) {
        self.wanted.0.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.wanted.1.notify_all();
    }
}

impl Covers {
    fn new(base: String, token: String, ctx: &egui::Context) -> Covers {
        let wanted: Arc<(Mutex<Wanted>, Condvar)> = Default::default();
        let (tx, rx) = channel();
        for _ in 0..FETCHERS {
            let (wanted, base, token, tx, ctx) = (wanted.clone(), base.clone(), token.clone(), tx.clone(), ctx.clone());
            let _ = std::thread::Builder::new().name("addon-remote-covers".into()).spawn(move || {
                while let Some(cover) = Self::next(&wanted) {
                    let png = if cover.1 { remote::cover(&base, &token, &cover.0) } else { remote::small_cover(&base, &token, &cover.0) };
                    if tx.send((cover, png.ok().map(|png| crate::remotectl::decode(&png)))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Covers { have: HashMap::new(), frame: 0, missing: vec![], wanted, rx, rest: None }
    }

    fn next(wanted: &(Mutex<Wanted>, Condvar)) -> Option<Cover> {
        let mut w = wanted.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if w.closed {
                return None;
            }
            if !w.list.is_empty() {
                let cover = w.list.remove(0);
                w.busy.insert(cover.clone());
                return Some(cover);
            }
            w = wanted.1.wait(w).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The cover of the song with this code, drawn `pixels` wide; one that is not there yet is
    /// fetched.
    pub fn of(&mut self, song: &str, pixels: f32) -> Option<TextureHandle> {
        if song.is_empty() {
            return None;
        }
        let mut cover = (song.to_string(), pixels > SMALL);
        if let Some((texture, seen)) = self.have.get_mut(&cover) {
            *seen = self.frame;
            return texture.clone();
        }
        self.missing.push(cover.clone());
        // (the small one until then)
        cover.1 = false;
        self.have.get(&cover).and_then(|c| c.0.clone())
    }

    /// Before a picture is drawn.
    fn begin(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        self.missing.clear();
        while let Ok((cover, picture)) = self.rx.try_recv() {
            self.wanted.0.lock().unwrap_or_else(|e| e.into_inner()).busy.remove(&cover);
            match picture {
                Some(p) => {
                    let texture = p.map(|p| ctx.load_texture(format!("addon-remote-{}", cover.0), p, TextureOptions::LINEAR));
                    self.have.insert(cover, (texture, self.frame));
                }
                None => self.rest = Some(Instant::now() + RETRY),
            }
        }
        if self.have.len() > KEPT {
            let mut seen: Vec<u64> = self.have.values().map(|c| c.1).collect();
            seen.sort_unstable();
            let oldest = seen[self.have.len() - KEPT * 3 / 4];
            self.have.retain(|_, c| c.1 >= oldest);
        }
    }

    /// After it was drawn: those in sight that are missing are fetched.
    fn end(&mut self) {
        if self.rest.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.rest = None;
        let mut w = self.wanted.0.lock().unwrap_or_else(|e| e.into_inner());
        w.list = std::mem::take(&mut self.missing).into_iter().filter(|c| !w.busy.contains(c)).collect();
        if !w.list.is_empty() {
            self.wanted.1.notify_all();
        }
    }
}

// --------------------------------------------------------------------------- the page ---

/// White or black, whichever can be read on `back`.
fn ink_on(back: Color32) -> Color32 {
    let light = 0.299 * back.r() as f32 + 0.587 * back.g() as f32 + 0.114 * back.b() as f32;
    if light > 140.0 { Color32::BLACK } else { Color32::WHITE }
}

impl Player {
    /// Whether the page shown is the remote of an add-on: its picture fills the page to its edges.
    pub(crate) fn on_addon_remote(&self) -> bool {
        matches!(&self.page, Page::Network(k) if is_addon_key(k).is_some())
    }

    /// The remote of the add-on `addon` of the player at `location`.
    pub(crate) fn addon_remote_page(&mut self, ui: &mut Ui, pal: &Palette, addon: &str, location: &str) {
        let Some(token) = self.remote_link(location).map(|l| l.token.clone()) else {
            return self.go(Page::Network(crate::remotectl::remote_key(location))); // (not paired any more)
        };
        let ctx = ui.ctx().clone();
        let mut far = match self.remote.addon.take() {
            Some(f) if f.addon == addon && f.location == location => f,
            _ => AddonRemote::open(addon, location, &token, &ctx),
        };
        if let Some(text) = far.hear() {
            self.show_note(text, String::new());
        }
        if far.error == remote::NOT_PAIRED {
            return self.remote_failed(location, far.error);
        }
        if far.error == realhires::addonremote::NOT_THERE || far.error == remote::NOT_CONTROLLED {
            far.picture = None; // (nothing there can be worked now)
        }
        let page = ui.max_rect();
        let own = far.picture.as_ref().and_then(|p| p.background).map(|c| crate::addonstage::colour(&c));
        let (back, ink) = own.map_or((pal.bg, pal.text), |c| (c, ink_on(c)));
        ui.painter().rect_filled(page, CornerRadius::ZERO, back);
        let bar = page.with_max_y(page.top() + BAR);
        let away = self.addon_remote_bar(ui, bar, ink, addon, location);
        let area = page.with_min_y(bar.bottom());
        far.size = area.size();
        let phone = crate::phone::is_phone(&ctx);
        let name = netshare::short_name(&self.remote_name(location)).to_string();
        // (one answer that was missed is not worth a word: a phone's Wi-Fi waking up)
        let trouble = !far.error.is_empty() && (far.misses > 1 || far.picture.is_none());
        let why = match trouble {
            true if far.error == remote::NOT_CONTROLLED => crate::remotepage::not_controlled(&name, phone),
            true => self.reach_error(&name, &far.error),
            false => String::new(),
        };
        if let Some(picture) = far.picture.take() {
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
            inner.set_clip_rect(area.intersect(ui.clip_rect()));
            let before = far.hands.scroll.clone();
            far.hands.begin();
            if let Some(c) = &mut far.hands.away {
                c.begin(&ctx);
            }
            for shape in &picture.shapes {
                place(self, &mut inner, area.min, shape, &mut far.hands);
            }
            if let Some(c) = &mut far.hands.away {
                c.end();
            }
            far.hands.end();
            if far.hands.scroll != before {
                ctx.request_repaint();
            }
            far.picture = Some(picture);
            if trouble {
                Self::over_picture(ui, pal, area, &why);
            }
        } else {
            let text = if trouble { why } else { tr!("Connecting to {name}…", name = name).to_string() };
            let mut middle = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink2(vec2(24.0, 0.0))));
            middle.add_space(area.height() * 0.3);
            middle.vertical_centered(|ui| ui.label(RichText::new(text).font(look::text(14.0)).color(pal.secondary)));
        }
        let did = std::mem::take(&mut far.hands.told);
        far.note(did);
        far.let_go();
        if far.due().is_some_and(|t| t <= Instant::now()) {
            far.ask(&token);
        }
        let next = far.due().into_iter().chain(far.put).min();
        if let Some(t) = next {
            ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
        }
        self.remote.addon = Some(far);
        if away {
            if phone {
                self.phone_back();
            } else if self.back.is_empty() {
                self.go(Page::Network(crate::remotectl::remote_key(location)));
            } else {
                self.go_back();
            }
        }
    }

    /// The bar over the picture: Back, the add-on and its player; whether Back was chosen.
    fn addon_remote_bar(&mut self, ui: &mut Ui, bar: Rect, ink: Color32, addon: &str, location: &str) -> bool {
        let at = Rect::from_center_size(pos2(bar.left() + 28.0, bar.center().y), Vec2::splat(40.0));
        let resp = ui.interact(at, ui.scope_id().with("addon-remote-back"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().circle_filled(at.center(), 20.0, ink.gamma_multiply(0.15));
        }
        icons::paint(ui.painter(), at.shrink(5.0), Icon::Back, ink);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Back")));
        self.phone.hits.push(("back", at));
        let room = bar.width() - 2.0 * (at.right() - bar.left() + 8.0);
        let title = elided(ui, &self.far_addon_name(addon, location), look::title(17.0), ink, room);
        let under = elided(ui, netshare::short_name(&self.remote_name(location)), look::text(12.0), ink.gamma_multiply(0.65), room);
        let top = bar.center().y - (title.size().y + under.size().y) / 2.0;
        for (g, y) in [(title.clone(), top), (under, top + title.size().y)] {
            ui.painter().galley(pos2(bar.center().x - g.size().x / 2.0, y), g, ink);
        }
        resp.on_hover_text(tr!("Back")).clicked()
    }

    /// `text` on a card over the foot of the picture.
    fn over_picture(ui: &Ui, pal: &Palette, area: Rect, text: &str) {
        let g = ui.painter().layout(text.to_string(), look::text(13.5), pal.text, (area.width() - 56.0).min(640.0));
        let card = Rect::from_center_size(pos2(area.center().x, area.bottom() - 20.0 - g.size().y / 2.0 - 12.0), g.size() + vec2(32.0, 24.0));
        ui.painter().rect_filled(card, CornerRadius::same(12), pal.sidebar);
        ui.painter().rect_stroke(card, CornerRadius::same(12), egui::Stroke::new(1.0, pal.separator), egui::StrokeKind::Inside);
        ui.painter().galley(card.min + vec2(16.0, 12.0), g, pal.text);
    }

    // ------------------------------------------------------------------- what there is ---

    /// The add-ons with a remote of the player at `location`, as it named them last.
    pub(crate) fn far_addons(&self, location: &str) -> Vec<Offered> {
        self.remote_link(location).map(|l| l.addons.clone()).unwrap_or_default()
    }

    /// The name of one of them.
    pub(crate) fn far_addon_name(&self, addon: &str, location: &str) -> String {
        self.far_addons(location).into_iter().find(|a| a.id == addon).map_or_else(|| addon.to_string(), |a| a.name)
    }

    /// What the paired player at `location` said of its add-ons.
    pub(crate) fn far_addons_heard(&mut self, location: &str, now: Vec<Offered>) {
        let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == location) else { return };
        let kept = |a: &[Offered]| a.iter().map(|a| Offered { open: false, ..a.clone() }).collect::<Vec<_>>();
        self.state_dirty |= kept(&l.addons) != kept(&now);
        l.addons = now;
    }

    /// Every frame: which add-ons the paired players have, while a page that lists them is shown,
    /// and once when a player's library comes into use.
    pub(crate) fn far_addons_tick(&mut self) {
        let network = matches!(&self.page, Page::Network(k) if k.is_empty()) && crate::phone::is_phone(&self.ctx);
        let used = self.connlib.connected.as_ref().filter(|c| c.error.is_empty()).map(|c| c.location.clone());
        let listed = network || matches!(self.page, Page::Library | Page::Home | Page::Search);
        let mut of: Vec<String> = used.into_iter().collect();
        if network {
            of.extend(self.library_computers().into_iter().map(|(location, _)| location));
        }
        for location in of {
            let asked = self.remote.addons_asked.get(&location);
            if asked.is_some_and(|t| !listed || t.elapsed() < ADDONS) {
                continue;
            }
            let Some(token) = self.remote_link(&location).map(|l| l.token.clone()) else { continue };
            self.remote.addons_asked.insert(location.clone(), Instant::now());
            let _ = self.remote_view(&location).jobs.send(Job::AddOns(token));
        }
    }

    pub(crate) fn far_icon(a: &Offered) -> Icon {
        icons::named(&a.icon).unwrap_or(Icon::Microphone)
    }

    /// On the page of the player at `location`: a row for each of its remotes.
    pub(crate) fn addon_rows(&mut self, ui: &mut Ui, pal: &Palette, location: &str) {
        let addons = self.far_addons(location);
        if addons.is_empty() {
            return;
        }
        let phone = crate::phone::is_phone(ui.ctx());
        ui.label(RichText::new(tr!("Add-ons")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        let under = if phone { tr!("Use this phone as its remote") } else { tr!("Use this computer as its remote") };
        for (i, a) in addons.iter().enumerate() {
            let icon = Self::far_icon(a);
            let row = if phone {
                self.net_row(ui, pal, &format!("addon:{}", a.id), icon, &a.name, under, End::default()).0
            } else {
                let row = crate::networkpage::device_row(ui, pal, i, icon, &a.name, under);
                self.remote.addon_rows.push((a.id.clone(), row.rect));
                row
            };
            if row.clicked() {
                self.go(Page::Network(addon_key(&a.id, location)));
            }
        }
        ui.add_space(14.0);
    }

    /// On the Library page, while the library of another player is in use: its remotes.
    pub(crate) fn far_addon_entries(&self) -> Vec<LibraryEntry> {
        let Some(c) = &self.connlib.connected else { return vec![] };
        let name = netshare::short_name(&c.name);
        let entry = |a: Offered| LibraryEntry {
            icon: Self::far_icon(&a),
            name: tr!("{addon} on {name}", addon = a.name, name = name).to_string(),
            count: tr!("Remote").to_string(),
            page: Page::Network(addon_key(&a.id, &c.location)),
        };
        self.far_addons(&c.location).into_iter().map(entry).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realhires::addonstage::moved_json;
    use realhires::addonwindow::input_json;

    fn far() -> AddonRemote {
        AddonRemote::open("test.one", "http://127.0.0.1:9/d.xml", &"a".repeat(64), &egui::Context::default())
    }

    #[test]
    fn a_key_names_an_add_on_and_a_player_of_the_local_network() {
        let key = addon_key("ump.karaoke", "http://127.0.0.1:52101/d.xml");
        assert_eq!(is_addon_key(&key), Some(("ump.karaoke", "http://127.0.0.1:52101/d.xml")));
        assert_eq!(is_addon_key(&addon_key("ump.karaoke", "http://example.com/d.xml")), None);
        assert_eq!(is_addon_key(&addon_key("../x", "http://127.0.0.1:1/d.xml")), None);
        assert!(is_addon_key("").is_none() && is_addon_key(&crate::remotectl::remote_key("http://127.0.0.1:1/d.xml")).is_none());
        assert_eq!((ink_on(Color32::from_rgb(16, 24, 48)), ink_on(Color32::from_rgb(240, 240, 220))), (Color32::WHITE, Color32::BLACK));
    }

    #[test]
    fn what_a_control_passed_through_is_not_told() {
        let mut f = far();
        f.note(vec![moved_json("level", 0.1, true), input_json("up", true.into()), moved_json("level", 0.2, true)]);
        f.note(vec![input_json("words", "se".into()), input_json("up", true.into()), moved_json("level", 0.3, false), input_json("words", "sea".into())]);
        let told: Vec<String> = f.done.iter().map(|v| realhires::json::dumps(v, realhires::json::Style::COMPACT)).collect();
        let is = |i: usize, part: &str| assert!(told[i].contains(part), "{told:?}");
        assert_eq!(told.len(), 4, "{told:?}");
        // (each tap of a button counts)
        is(0, "\"up\"");
        is(1, "\"up\"");
        is(2, "0.3");
        is(3, "\"sea\"");
    }

    #[test]
    fn it_is_asked_at_once_then_as_often_as_it_says() {
        let mut f = far();
        assert!(f.due().unwrap() <= Instant::now(), "at once");
        f.ask("t");
        assert!(f.asking && f.due().is_none(), "one request at a time");
        (f.asking, f.heard, f.every) = (false, Some(Instant::now()), Duration::from_secs(5));
        let left = |f: &AddonRemote| f.due().unwrap().saturating_duration_since(Instant::now()).as_secs_f32();
        assert!((4.5..=5.0).contains(&left(&f)), "{}", left(&f));
        f.size = vec2(400.0, 700.0);
        assert!(left(&f) < 0.2, "another size");
        f.told.0 = f.size;
        f.note(vec![input_json("up", true.into())]);
        assert!(left(&f) < 0.06, "something was done");
        f.done.clear();
        assert!((0.2..=0.31).contains(&left(&f)), "what it changed there: {}", left(&f));
        f.again.clear();
        f.error = "x".into();
        assert!((1.5..=2.0).contains(&left(&f)), "it did not answer: {}", left(&f));
    }
}
