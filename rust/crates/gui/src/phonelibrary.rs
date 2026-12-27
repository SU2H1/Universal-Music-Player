//! 2.53 (Android 1.8.0): a computer's library on the phone, in the user's words of 2026-12-25:
//! "just use it normally but the entire library is available", "Like press side bar press
//! network, access x library. Something simple".
//!
//! * The top of a phone's Network page (`phone_libraries()`): a row for this phone's library and
//!   one for each paired computer; a tap uses that library on every page (`connlib.rs`), the one
//!   in use has a tick, and a computer's ⋯ leads to what it plays there (`remotepage.rs`). Under
//!   them (2.58) the computers found to pair with, and Add a Computer….
//! * The line above the tabs' own pages while a computer's library is in use, or is being
//!   connected to (`phone_connected_bar()`): its name, how it stands and one button. The pages
//!   opened from them have it only while the computer in use does not answer.

use egui::{pos2, vec2, CornerRadius, Frame, Margin, Rect, RichText, Sense, Ui};
use realhires::{connlib, netshare, remote, tr};

use crate::connidle::Left;
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::{elided, text_width};
use crate::player::{Page, Player};
use crate::remotectl::remote_key;

/// A library's row on the Network page.
const ROW: f32 = 56.0;

/// What stands at the end of a row of a phone's Network page.
#[derive(Clone, Copy, Default)]
pub(crate) struct End {
    /// it is in use
    pub tick: bool,
    /// it has a menu (⋯)
    pub more: bool,
    /// it opens in place: whether it is open
    pub fold: Option<bool>,
}

impl End {
    pub fn fold(open: bool) -> End {
        End { fold: Some(open), ..End::default() }
    }
}

/// How a library stands, for its row and the line above the pages.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stand {
    /// this library is in use
    InUse,
    /// in use, but its computer does not answer now
    Away,
    /// being connected to for the first time
    Connecting,
    /// it could not be reached and is tried again by itself
    Waiting,
    /// it is not shared now: asked again by itself
    NotShared,
    /// 2.55: in use, but only over a slow detour that carries no songs
    Detour,
    /// connected, and waiting for the music to stop
    Ready,
    /// it could not be used, and is not asked again
    Failed,
    /// Android 1.13: left by itself because no song played (`connidle.rs`); 1.14: connected to only
    /// with a tap (`connauto.rs`)
    Resting,
    /// another library is in use
    Other,
}

impl Player {
    /// How the library of the paired computer at `location` stands.
    pub(crate) fn library_stand(&self, location: &str) -> Stand {
        let c = &self.connlib;
        if let Some(u) = c.connected.as_ref().filter(|u| u.location == location) {
            return match () {
                _ if !u.error.is_empty() => Stand::Away,
                _ if !self.link_trouble().is_empty() => Stand::Detour,
                _ => Stand::InUse,
            };
        }
        if c.ready_at() == Some(location) {
            return Stand::Ready;
        }
        let mine = c.connecting() == Some(location) || (c.connected.is_none() && self.state.connected_library == location);
        if !mine {
            return Stand::Other;
        }
        if c.error.is_empty() {
            return match () {
                _ if c.connecting().is_some() => Stand::Connecting,
                _ if c.rest.left.is_some() => Stand::Resting,
                _ => Stand::Other,
            };
        }
        if !(c.waiting() || c.connecting().is_some()) {
            return Stand::Failed;
        }
        if c.error == connlib::NOT_SHARED {
            Stand::NotShared
        } else if c.error == connlib::OPENING {
            Stand::Connecting // (its app has just started)
        } else {
            Stand::Waiting
        }
    }

    /// The paired computers whose libraries can be used here: (address, name). One the network
    /// search found at another address is asked there.
    pub(crate) fn library_computers(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for l in self.state.remote_links.iter().filter(|l| !l.phone) {
            let known = self.remote.players.iter().any(|p| p.location == l.location);
            // (2.55: one reached from any network always through its door)
            let moved = self.remote.players.iter().find(|p| !known && l.key.is_empty() && !l.udn.is_empty() && p.udn == l.udn);
            let at = moved.map(|p| p.location.clone()).unwrap_or_else(|| l.location.clone());
            let name = if l.name.trim().is_empty() { self.remote_name(&at) } else { l.name.clone() };
            if !out.iter().any(|(o, _)| *o == at) {
                out.push((at, netshare::short_name(&name).to_string()));
            }
        }
        out
    }

    /// The libraries to choose from, at the top of a phone's Network page.
    pub(crate) fn phone_libraries(&mut self, ui: &mut Ui, pal: &Palette) {
        let computers = self.library_computers();
        // the computers found on this network that are not paired yet
        let found: Vec<(String, String)> = self.other_players().into_iter().filter(|(_, _, paired)| !paired).map(|(at, name, _)| (at, name)).collect();
        let title = if computers.is_empty() { tr!("Your computer's library") } else { tr!("Library in use") };
        ui.label(RichText::new(title).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        if computers.is_empty() {
            self.link_code(ui, pal); // 2.55: one code, then a row here
            ui.add_space(8.0);
            if !self.computers_found(ui, pal, &found) {
                self.add_by_address(ui, pal);
                ui.add_space(16.0);
            }
            return;
        }
        let own = self.connlib.connected.is_none();
        let r = self.net_row(ui, pal, "own", Icon::Phone, tr!("This phone's library"), "", End { tick: own, ..End::default() });
        if r.0.clicked() {
            if own && self.state.connected_library.is_empty() {
                self.go(Page::Library);
            } else {
                self.disconnect_library();
                self.go(Page::Library);
            }
            return;
        }
        let mut note = None;
        for (location, name) in &computers {
            let stand = self.library_stand(location);
            let resting = self.connlib.rest.left.map_or(String::new(), |why| match why {
                Left::Idle(_) => format!("{} {}", tr!("Disconnected."), why.text()),
                Left::Start => why.text(),
            });
            let under = match stand {
                Stand::InUse | Stand::Other => "",
                Stand::Connecting => tr!("Connecting…"),
                Stand::Away | Stand::Waiting => tr!("Can't be reached now. The app keeps trying."),
                Stand::NotShared => tr!("Not shared now. The app keeps trying."),
                Stand::Detour => tr!("Connected, but the music can't get through."),
                Stand::Ready => tr!("Ready. It opens when the music stops, or with a tap."),
                Stand::Failed => tr!("Could not be used"),
                Stand::Resting => &resting,
            };
            let used = matches!(stand, Stand::InUse | Stand::Away | Stand::Detour);
            let label = tr!("{name}'s library", name = name).to_string();
            let (row, more) = self.net_row(ui, pal, location, Icon::Computer, &label, under, End { tick: used, more: true, fold: None });
            if matches!(stand, Stand::Away | Stand::Waiting | Stand::NotShared | Stand::Failed | Stand::Detour) {
                let error = match &self.connlib.connected {
                    _ if stand == Stand::Detour => self.link_trouble().to_string(),
                    Some(c) if used => c.error.clone(),
                    _ => self.connlib.error.clone(),
                };
                note = Some((location.clone(), name.clone(), error, used));
            }
            if row.clicked() {
                if used {
                    self.go(Page::Library);
                } else {
                    self.connect_library(location);
                }
                return;
            }
            if let Some(more) = more {
                let mut act = None;
                // 2.58: whose lists of that computer are used here
                let whose = stand == Stand::InUse && self.can_add_connected_profile();
                let listed = self.connlib.connected.as_ref().is_some_and(|c| !c.profiles.is_empty());
                let (addons, mut remote) = (self.far_addons(location), None);
                crate::popmenu::menu(&more, false, |ui| {
                    let label = if listed { tr!("Choose a Profile…") } else { tr!("Add Profile") };
                    if whose && crate::popmenu::item(ui, Icon::Person, label, true) {
                        self.connlib.picker = true;
                        ui.close();
                    }
                    if crate::popmenu::item(ui, Icon::PlayOn, tr!("What It Plays…"), true) {
                        act = Some(false);
                        ui.close();
                    }
                    // 2.60: the remotes of its add-ons
                    for a in &addons {
                        if crate::popmenu::item(ui, Self::far_icon(a), &format!("{}…", a.name), true) {
                            remote = Some(a.id.clone());
                            ui.close();
                        }
                    }
                    if crate::popmenu::item(ui, Icon::Trash, tr!("Forget This Computer"), true) {
                        act = Some(true);
                        ui.close();
                    }
                });
                if let Some(addon) = remote {
                    return self.go(Page::Network(crate::addonremote::addon_key(&addon, location)));
                }
                match act {
                    Some(true) => return self.remote_forget(location),
                    Some(false) => return self.go(Page::Network(remote_key(location))),
                    None => {}
                }
            }
        }
        // (Android 1.9.2) paired without a code, it is found on its own network only: the box for
        // the code that reaches it from anywhere is right here, not behind Add a Computer…
        let mut boxed = false;
        if let Some((location, name, error, used)) = note {
            boxed = remote::unreachable(&error) && self.remote_link(&location).is_some_and(|l| l.key.is_empty());
            let why = if boxed {
                tr!(
                    "{name} can't be reached on this network. To reach it from anywhere, open Network in this app on {name}, choose Show a Code…, and type the code here once.",
                    name = name
                )
                .to_string()
            } else {
                self.library_error(&name, &error)
            };
            ui.add_space(4.0);
            ui.label(RichText::new(why).color(pal.accent));
            if boxed {
                self.link_box(ui, pal);
            }
            ui.add_space(4.0);
            if error == remote::NOT_PAIRED {
                if ui.button(tr!("Pair Again…")).clicked() {
                    self.pair_again(&location);
                }
            } else if !used && self.connlib.connecting().is_none() && ui.button(tr!("Try Now")).clicked() {
                self.connect_library(&location);
            }
        }
        if self.computers_found(ui, pal, &found) {
            return;
        }
        // 2.55: another computer, or this one anew, by the code it shows (the box above takes the
        // code of any computer)
        if !boxed {
            let open = self.link.adding;
            if self.net_row(ui, pal, "add", Icon::Plus, tr!("Add a Computer…"), "", End::fold(open)).0.clicked() {
                self.link.adding = !open;
                self.link.error.clear();
            }
            if open {
                ui.add_space(4.0);
                self.add_computer(ui, pal);
            }
        }
        ui.add_space(16.0);
    }

    /// The rows of the computers found that can be paired with; true when one was tapped.
    fn computers_found(&mut self, ui: &mut Ui, pal: &Palette, found: &[(String, String)]) -> bool {
        for (location, name) in found {
            let name = if name.is_empty() { self.remote_name(location) } else { name.clone() };
            let r = self.net_row(ui, pal, location, Icon::Computer, netshare::short_name(&name), tr!("On this network. Tap to pair it."), End::default());
            if r.0.clicked() {
                self.go(Page::Network(remote_key(location)));
                return true;
            }
        }
        false
    }

    /// Why the library of the computer `name` cannot be used now, for the user.
    pub(crate) fn library_error(&self, name: &str, error: &str) -> String {
        if error == remote::NOT_PAIRED {
            return tr!("{name} no longer accepts this phone. Pair them again.", name = name).to_string();
        }
        if error == connlib::NOT_SHARED {
            return tr!("{name} does not share its library now. On it, turn on Settings → Network → Share my library on the local network.", name = name).to_string();
        }
        self.reach_error(name, error)
    }

    /// A row of a phone's Network page: its icon and name, how it stands under it, and `end`.
    /// Returns the row's tap and that of ⋯.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn net_row(&mut self, ui: &mut Ui, pal: &Palette, key: &str, icon: Icon, name: &str, under: &str, end: End) -> (egui::Response, Option<egui::Response>) {
        let End { tick, more, fold } = end;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let fill = if resp.is_pointer_button_down_on() { pal.row_hover } else { pal.lcd };
        let card = rect.shrink2(vec2(0.0, 2.0));
        ui.painter().rect_filled(card, CornerRadius::same(10), fill);
        icons::paint(ui.painter(), Rect::from_center_size(pos2(card.left() + 24.0, card.center().y), vec2(22.0, 22.0)), icon, pal.accent);
        let mut end = card.right() - 8.0;
        let dots = more.then(|| {
            let at = Rect::from_center_size(pos2(end - 18.0, card.center().y), vec2(36.0, 36.0));
            let r = ui.interact(at, ui.scope_id().with(("library-more", key)), Sense::click());
            icons::paint(ui.painter(), at.shrink(9.0), Icon::More, pal.secondary);
            end = at.left() - 4.0;
            r
        });
        if let Some(open) = fold {
            let at = Rect::from_center_size(pos2(end - 12.0, card.center().y), vec2(16.0, 16.0));
            icons::paint(ui.painter(), at, if open { Icon::ChevronUp } else { Icon::ChevronDown }, pal.secondary);
            end = at.left() - 8.0;
        }
        if tick {
            let at = Rect::from_center_size(pos2(end - 12.0, card.center().y), vec2(18.0, 18.0));
            icons::paint(ui.painter(), at, Icon::Check, pal.accent);
            end = at.left() - 8.0;
        }
        let left = card.left() + 48.0;
        let a = elided(ui, name, look::title(16.0), pal.text, end - left);
        if under.is_empty() {
            ui.painter().galley(pos2(left, card.center().y - a.size().y / 2.0), a, pal.text);
        } else {
            let b = elided(ui, under, look::text(12.0), pal.secondary, end - left);
            let top = card.center().y - (a.size().y + 1.0 + b.size().y) / 2.0;
            let below = top + a.size().y + 1.0;
            ui.painter().galley(pos2(left, top), a, pal.text);
            ui.painter().galley(pos2(left, below), b, pal.secondary);
        }
        self.phone.home.push((format!("library:{key}"), rect));
        if let Some(d) = &dots {
            self.phone.home.push((format!("library-more:{key}"), d.rect));
        }
        (resp, dots)
    }

    /// The line above a phone's pages while a computer's library is in use or being connected to.
    pub(crate) fn phone_connected_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let c = &self.connlib;
        let location = match (&c.connected, c.ready_at(), c.connecting()) {
            (Some(u), _, _) => u.location.clone(),
            (None, Some(l), _) | (None, None, Some(l)) => l.to_string(),
            _ => self.state.connected_library.clone(),
        };
        if location.is_empty() {
            return;
        }
        let stand = self.library_stand(&location);
        // (its rows say the same on the Network page)
        let network = matches!(&self.page, Page::Network(k) if k.is_empty());
        let library = self.page == Page::Library; // (a tap on its row leads there)
        // Android 1.13: on every page its songs have just gone from, until one of the phone's plays
        let why = self.connlib.rest.left.filter(|_| stand == Stand::Resting);
        let gone = matches!(why, Some(Left::Idle(_))) && self.now.is_none();
        if stand == Stand::Other || network || !(self.phone_root() || library || gone || matches!(stand, Stand::Away | Stand::Detour)) {
            return;
        }
        let full = self.connlib.connected.as_ref().map(|u| u.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| self.remote_name(&location));
        let name = netshare::short_name(&full).to_string();
        let title = match stand {
            Stand::Connecting => tr!("Connecting to {name}…", name = name).to_string(),
            Stand::Away | Stand::Waiting => tr!("{name} can't be reached", name = name).to_string(),
            Stand::NotShared => tr!("{name} does not share its library", name = name).to_string(),
            Stand::Detour => tr!("Music from {name} can't get through", name = name).to_string(),
            Stand::Ready => tr!("{name}'s library is ready", name = name).to_string(),
            Stand::Failed => tr!("{name}'s library could not be used", name = name).to_string(),
            Stand::Resting if why != Some(Left::Start) => tr!("Disconnected from {name}", name = name).to_string(),
            Stand::Resting | Stand::InUse | Stand::Other => tr!("{name}'s library", name = name).to_string(),
        };
        let resting = why.map_or(String::new(), Left::text);
        let under = match stand {
            Stand::Away | Stand::Waiting | Stand::NotShared => tr!("The app keeps trying. Tap for more."),
            Stand::Ready => tr!("It opens when the music stops."),
            Stand::Failed | Stand::Detour => tr!("Tap for more."),
            Stand::Resting => &resting,
            _ => "",
        };
        let button = match stand {
            Stand::InUse | Stand::Away | Stand::Detour => tr!("Disconnect"),
            Stand::Ready => tr!("Open Now"),
            Stand::Resting => tr!("Connect"),
            _ => tr!("Cancel"),
        };
        let height = if under.is_empty() { 40.0 } else { 52.0 };
        egui::Panel::top("phone-connected")
            .exact_size(height)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(12, 4)))
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                let font = look::title(13.0);
                let w = text_width(ui, button, &font) + 26.0;
                let at = Rect::from_center_size(pos2(rect.right() - w / 2.0, rect.center().y), vec2(w, 30.0));
                // 2.58: whose lists of that computer these are; a tap chooses another profile
                let who = self.connlib.connected.as_ref().filter(|_| stand == Stand::InUse).and_then(|u| u.profile().cloned());
                let mut edge = at.left() - 8.0;
                self.connlib.profile_button = None;
                if let Some(p) = who {
                    let pic = Rect::from_center_size(pos2(edge - 18.0, rect.center().y), vec2(36.0, rect.height()));
                    let r = ui.interact(pic, ui.scope_id().with("connected-profile"), Sense::click());
                    crate::profilepic::paint_avatar(ui.painter(), pic.center(), 14.0, &p, None, None);
                    self.connlib.profile_button = Some(pic);
                    self.connlib.picker |= r.clicked();
                    edge = pic.left() - 6.0;
                }
                let rest = Rect::from_min_max(rect.min, pos2(edge, rect.bottom()));
                let more = ui.interact(rest, ui.scope_id().with("connected-more"), Sense::click());
                icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(18.0, 18.0)), Icon::Computer, pal.accent);
                let left = rect.left() + 28.0;
                let a = elided(ui, &title, look::title(14.0), pal.text, rest.right() - left);
                if under.is_empty() {
                    ui.painter().galley(pos2(left, rect.center().y - a.size().y / 2.0), a, pal.text);
                } else {
                    let b = elided(ui, under, look::text(12.0), pal.secondary, rest.right() - left);
                    let top = rect.center().y - (a.size().y + b.size().y) / 2.0;
                    let below = top + a.size().y;
                    ui.painter().galley(pos2(left, top), a, pal.text);
                    ui.painter().galley(pos2(left, below), b, pal.secondary);
                }
                let r = ui.put(at, egui::Button::new(RichText::new(button).font(font).color(pal.text)).corner_radius(CornerRadius::same(15)));
                self.phone.hits.push(("connected_button", r.rect));
                self.phone.hits.push(("connected_bar", rest));
                if r.clicked() {
                    if matches!(stand, Stand::Ready | Stand::Resting) {
                        self.connect_library(&location);
                    } else {
                        self.disconnect_library();
                    }
                } else if more.clicked() {
                    self.phone.more = false;
                    self.go(Page::Network(String::new()));
                }
            });
    }
}
