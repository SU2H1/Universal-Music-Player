//! 2.55 (Android 1.9.0, issue #140): a computer's library from any network, in the user's words of
//! 2026-12-25: "Like I mentioned, I don't wanna fidget with anything, just connect and play",
//! "press side bar press network, access x library", "24/7 any where when my PC is online". The
//! connection is the core's `link.rs`; this is what the app does with it.
//!
//! * The computer with the songs (`link_part()`, on the Network page and in Settings → Network):
//!   Show a Code… asks Windows once to let the app be reached (`firewall.rs`), then shows a code of
//!   eight characters. A device that types it is paired: it may use this library even while
//!   that is not shared on the local network (`Player::linked()`: the servers then answer only
//!   what comes in through the link), and control this player (`remote_control` is turned on).
//!   `link_tick()` lets the paired devices in for as long as the app is open.
//! * The other device (`link_code()`, at the top of a phone's Network page): the code is typed
//!   once. The computer then has a row there like any other (`phonelibrary.rs`), whose
//!   address is a door on 127.0.0.1 (`Link::key`), opened at every start (`open_doors()`); a tap
//!   connects, and the connection ends when the library is no longer used.

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Rect, RichText, Ui};
use realhires::i18n::tr_text;
use realhires::link::{self, Admitted, Node, Offered};
use realhires::remote::Link;
use realhires::{applog, tr, upnp};

use crate::firewall::Firewall;
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// How often the devices let in are looked at again.
const CHECK: Duration = Duration::from_secs(1);
/// How long the router and the VPN may take to give this computer a port before it is said that
/// they do not.
const PORT_WAIT: Duration = Duration::from_secs(30);

enum Msg {
    /// whether the firewall lets the app be reached (None: not known, or there is none to ask)
    Firewall(Option<bool>),
    /// the user was asked, and this is what they chose
    Asked(bool),
    Paired(Result<Admitted, String>),
}

/// What Show a Code… is at.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Nothing,
    /// the firewall is looked at, or Windows asks the user
    Firewall,
    Code,
}

pub struct LinkCtl {
    node: Option<Arc<Node>>,
    /// the tests: how it connects
    pub config: Option<link::Config>,
    pub firewall: Firewall,
    step: Step,
    /// what the firewall was last known to do
    allowed: Option<bool>,
    looked: bool,
    /// Allow… was chosen, without a code
    asking: bool,
    /// the last news of pairing
    pub notice: String,
    opened: bool,
    next_check: Instant,
    /// since when this computer lets devices in without a port of its own
    no_port: Option<Instant>,
    // ---- the device that types a code
    /// the box for it is shown although a computer is paired already
    pub adding: bool,
    pub typed: String,
    pub error: String,
    pub pairing: bool,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Default for LinkCtl {
    fn default() -> LinkCtl {
        let (tx, rx) = mpsc::channel();
        LinkCtl {
            node: None,
            config: None,
            firewall: Firewall::default(),
            step: Step::Nothing,
            allowed: None,
            looked: false,
            asking: false,
            notice: String::new(),
            opened: false,
            next_check: Instant::now(),
            no_port: None,
            adding: false,
            typed: String::new(),
            error: String::new(),
            pairing: false,
            tx,
            rx,
        }
    }
}

impl LinkCtl {
    fn node(&mut self) -> Arc<Node> {
        let config = self.config.clone();
        self.node.get_or_insert_with(|| Arc::new(Node::new(config.unwrap_or_default()))).clone()
    }

    /// How the paired computer with this key is reached now.
    pub fn way(&self, key: &str) -> Option<link::Way> {
        self.node.as_ref().filter(|_| !key.is_empty())?.way(key)
    }

    #[cfg(test)]
    pub fn is_connected(&self, key: &str) -> bool {
        self.node.as_ref().is_some_and(|n| n.is_connected(key))
    }

    /// The app is closed: nobody is let in any more.
    pub fn close(&self) {
        if let Some(n) = &self.node {
            n.withdraw();
            n.stop_serving();
        }
    }

    pub(crate) fn leave(&self, key: &str) {
        if let Some(n) = self.node.as_ref().filter(|_| !key.is_empty()) {
            n.leave(key);
        }
    }

    /// 2.55.1: the user is done with the computer with this key, or uses it again: the connection
    /// to it ends at once, or stays.
    pub(crate) fn done_with(&self, key: &str, done: bool) {
        if let Some(n) = self.node.as_ref().filter(|_| !key.is_empty()) {
            if done {
                n.done_with(key);
            } else {
                n.take_up(key);
            }
        }
    }

    /// Android 1.9.2: the song that follows the one that plays; a paired computer's is loaded ahead.
    pub(crate) fn load_next(&self, path: Option<&String>) {
        if let Some(n) = &self.node {
            n.load_next(path.map(String::as_str));
        }
    }

    /// Does `work` in a thread and gives its answer to the next tick.
    fn later(&self, ctx: &egui::Context, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("link-app".into()).spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }
}

/// The address of a door of this device.
fn door(port: u16) -> String {
    format!("http://127.0.0.1:{port}/description.xml")
}

/// The id of the box for a code.
pub fn code_id() -> egui::Id {
    egui::Id::new("link-code")
}

impl Player {
    /// Whether a device is paired that comes in from any network.
    pub(crate) fn linked(&self) -> bool {
        self.state.remote_paired.iter().any(|p| !p.key.is_empty())
    }

    /// Where the computer of this pairing is asked: one that is reached from any network always
    /// through its door, also when the network search found it.
    pub(crate) fn link_home(&self, location: &str) -> String {
        self.remote_link(location).filter(|l| !l.key.is_empty()).map_or_else(|| location.to_string(), |l| l.location.clone())
    }

    /// Android 1.11, the data saver: whether a paired computer's songs are asked for in their smaller
    /// version now.  (Also asked before each next song, for the app that is in the background.)
    pub(crate) fn save_mobile_data(&self) {
        if let Some(n) = &self.link.node {
            n.save_data(self.scanner.cfg.save_mobile_data && crate::netpolicy::on_mobile_data());
        }
    }

    /// What the engine knows of its output (`Engine::info()`), and how the song came.
    pub(crate) fn output_info(&self) -> Option<crate::audio::OutputInfo> {
        let mut out = self.engine.info()?;
        out.facts.smaller = self.link.node.as_ref().and_then(|n| n.is_small(&out.path)).unwrap_or(false);
        Some(out)
    }

    /// Every frame (also while the window is hidden), before the servers' ticks.
    pub fn link_tick(&mut self) {
        while let Ok(msg) = self.link.rx.try_recv() {
            match msg {
                Msg::Firewall(allowed) => {
                    self.link.allowed = allowed;
                    if self.link.step == Step::Firewall {
                        self.link_firewall(allowed != Some(false));
                    }
                }
                Msg::Asked(allowed) => {
                    self.link.asking = false;
                    self.link.allowed = Some(allowed);
                    if self.link.step == Step::Firewall {
                        self.link_firewall(true); // (the code works either way)
                    }
                }
                Msg::Paired(result) => self.link_paired(result),
            }
        }
        if !self.link.opened {
            self.link.opened = true;
            self.open_doors();
        }
        self.save_mobile_data(); // (before a song that is chosen in this frame)
        if Instant::now() < self.link.next_check {
            return;
        }
        self.link.next_check = Instant::now() + CHECK;
        let keys: Vec<String> = self.state.remote_paired.iter().filter(|p| !p.key.is_empty()).map(|p| p.key.clone()).collect();
        if !keys.is_empty() || self.link.node.is_some() {
            let remote = self.remote.server.as_ref().map_or(0, |s| s.port);
            let media = self.net.server.as_ref().map_or(0, |s| s.port);
            let node = self.link.node();
            node.serve(&keys, remote, media);
            self.link.no_port = match node.has_port() {
                Some(false) => self.link.no_port.or_else(|| Some(Instant::now())),
                _ => None,
            };
        }
        if !keys.is_empty() && !self.link.looked {
            self.look_at_firewall();
        }
    }

    // --------------------------------------------------------- the computer with the songs ---

    fn look_at_firewall(&mut self) {
        self.link.looked = true;
        let look = self.link.firewall.allowed.clone();
        self.link.later(&self.ctx, move || Msg::Firewall(look()));
    }

    /// Show a Code…: first the firewall, then the code.
    pub fn link_offer(&mut self) {
        self.link.notice.clear();
        self.link.step = Step::Firewall;
        self.look_at_firewall();
    }

    /// The firewall lets the app be reached (or was asked), so the code is made; or Windows asks.
    fn link_firewall(&mut self, go_on: bool) {
        if !go_on {
            let ask = self.link.firewall.ask.clone();
            self.link.asking = true;
            self.link.later(&self.ctx, move || Msg::Asked(ask()));
            return;
        }
        self.link.step = Step::Code;
        let hub = self.remote_hub();
        let udn = self.remote.config.clone().unwrap_or_default().udn;
        self.link.node().offer(move |a| Admitted { token: hub.admit(&a.name, &a.id, &a.key), name: hub.name(), id: udn.clone(), key: String::new() });
    }

    /// The devices let in changed.
    pub(crate) fn link_check_now(&mut self) {
        self.link.next_check = Instant::now();
    }

    pub(crate) fn link_withdraw(&mut self) {
        self.link.step = Step::Nothing;
        if let Some(n) = &self.link.node {
            n.withdraw();
        }
    }

    /// A device was paired by the code: it may also control this player.
    pub(crate) fn link_admitted(&mut self, name: &str) {
        self.link.step = Step::Nothing;
        self.link.next_check = Instant::now();
        self.net_check_now();
        self.remote_check_now();
        if !self.scanner.cfg.remote_control {
            self.scanner.cfg.remote_control = true;
            self.scanner.save_settings();
        }
        self.link.notice = tr!("{name} is paired. It can use this library and control this player from anywhere while this app is open.", name = name).to_string();
        applog::info("Link", &format!("{name} was paired by a code."));
    }

    /// The paired devices that come in from anywhere, and Show a Code…; on the Network page
    /// (`page`) also Add a Computer….
    pub fn link_part(&mut self, ui: &mut Ui, pal: &Palette, page: bool) {
        let title = if page { tr!("Your devices") } else { tr!("Your library from anywhere") };
        ui.label(RichText::new(title).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "Pair your phone once with a code. It then opens this library with one tap on its Network page, at home or away, whenever this computer is on and this app is open. Another computer with this app can be paired the same way."
            ))
            .color(pal.secondary),
        );
        ui.add_space(6.0);
        let offered = self.link.node.as_ref().map_or(Offered::Nothing, |n| n.offered());
        match (self.link.step, offered) {
            (Step::Firewall, _) if self.link.asking => {
                ui.label(RichText::new(tr!("Windows asks once whether your devices may reach this app. Choose Yes.")).color(pal.accent));
            }
            (Step::Firewall, _) | (Step::Code, Offered::Preparing) => {
                ui.label(RichText::new(tr!("Getting a code ready…")).color(pal.secondary));
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
            (Step::Code, Offered::Code(code, left)) => {
                ui.label(RichText::new(code).font(look::title(30.0)).color(pal.accent));
                let minutes = left.as_secs().div_ceil(60).max(1);
                ui.label(
                    RichText::new(tr!(
                        "On the phone, open Network in this app and type this code. It works for {minutes} more minutes, once.",
                        minutes = minutes
                    ))
                    .color(pal.secondary),
                );
                ui.add_space(4.0);
                if ui.button(tr!("Cancel")).clicked() {
                    self.link_withdraw();
                }
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
            (_, other) => {
                if let (Step::Code, Offered::Failed(why)) = (self.link.step, &other) {
                    ui.label(RichText::new(tr_text(why)).color(pal.accent));
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    if crate::style::primary_button(ui, tr!("Show a Code…"), true).clicked() {
                        self.link_offer();
                    }
                    if page && ui.add(egui::Button::new(tr!("Add a Computer…")).selected(self.link.adding)).clicked() {
                        self.link.adding = !self.link.adding;
                        self.link.error.clear();
                    }
                });
                if page && self.link.adding {
                    ui.add_space(8.0);
                    self.add_computer(ui, pal);
                }
            }
        }
        if !self.link.notice.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(self.link.notice.clone()).color(pal.accent));
        }
        self.link_devices(ui, pal);
    }

    fn link_devices(&mut self, ui: &mut Ui, pal: &Palette) {
        if !self.linked() {
            return;
        }
        ui.add_space(8.0);
        let mut remove = None;
        for (i, p) in self.state.remote_paired.iter().filter(|p| !p.key.is_empty()).enumerate() {
            let under = tr!("Paired on {date}. It can open this library and control this player.", date = p.since);
            let row = crate::networkpage::device_row(ui, pal, i, Icon::Network, &p.name, &under);
            let at = Rect::from_center_size(pos2(row.rect.right() - 48.0, row.rect.center().y), vec2(80.0, 24.0));
            if ui.put(at, egui::Button::new(tr!("Remove"))).clicked() {
                remove = Some(p.id.clone());
            }
        }
        if let Some(id) = remove {
            self.remote_unpair(&id);
            self.link.notice.clear();
        }
        // what may keep them out
        let mut error = self.net.share_error.clone();
        if error.is_empty() {
            error = self.remote.error.clone();
        }
        if !error.is_empty() {
            ui.label(RichText::new(tr_text(&error)).color(pal.accent));
        }
        if self.link.allowed == Some(false) {
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("Windows Firewall may keep your paired devices out.")).color(pal.accent));
            if ui.add_enabled(!self.link.asking, egui::Button::new(tr!("Let Them In…"))).clicked() {
                let ask = self.link.firewall.ask.clone();
                self.link.asking = true;
                self.link.later(&self.ctx, move || Msg::Asked(ask()));
            }
        }
        if self.link.no_port.is_some_and(|t| t.elapsed() > PORT_WAIT) {
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr!(
                    "Neither your router nor a VPN gives this computer a port of its own, so on some networks the music may not get through. What helps is Proton VPN with port forwarding turned on here, or UPnP turned on in the router. The app finds the port by itself."
                ))
                .color(pal.secondary),
            );
        }
    }

    // --------------------------------------------------------------- the other device ---

    /// The doors of the paired computers, when the app starts.
    fn open_doors(&mut self) {
        let links: Vec<Link> = self.state.remote_links.iter().filter(|l| !l.key.is_empty()).cloned().collect();
        for l in links {
            let wanted = upnp::split_url(&l.location).map_or(link::DEFAULT_PORT, |(_, port, _)| port);
            match self.link.node().reach(&l.key, wanted) {
                Ok(port) if port == wanted => {}
                Ok(port) => self.link_at(&l.location, &door(port)),
                Err(e) => {
                    applog::warning("Link", &e);
                }
            }
        }
    }

    /// The door of a paired computer has another port now (another program uses the old one).
    fn link_at(&mut self, old: &str, new: &str) {
        for l in self.state.remote_links.iter_mut().filter(|l| l.location == old) {
            l.location = new.to_string();
        }
        if self.state.connected_library == old {
            self.state.connected_library = new.to_string();
        }
        self.state_dirty = true;
    }

    /// Pairs with the computer that shows the code typed.
    pub fn link_pair(&mut self) {
        if self.link.pairing {
            return;
        }
        if link::tidy_code(&self.link.typed).len() != link::CODE_LEN {
            self.link.error = link::CODE_LENGTH.to_string();
            return;
        }
        self.link.error.clear();
        self.link.pairing = true;
        let (code, name, id, node) = (self.link.typed.clone(), self.share_name(), self.remote_id(), self.link.node());
        self.link.later(&self.ctx, move || Msg::Paired(node.pair(&code, &name, &id)));
    }

    fn link_paired(&mut self, result: Result<Admitted, String>) {
        self.link.pairing = false;
        let opened = result.and_then(|a| {
            let wanted = self.state.remote_links.iter().find(|l| l.key == a.key).and_then(|l| upnp::split_url(&l.location)).map_or(link::DEFAULT_PORT, |(_, port, _)| port);
            let port = self.link.node().reach(&a.key, wanted)?;
            Ok((a, door(port)))
        });
        let (a, location) = match opened {
            Ok(x) => x,
            Err(e) => {
                self.link.error = e;
                return;
            }
        };
        self.link.typed.clear();
        self.link.error.clear();
        self.link.adding = false;
        applog::info("Link", &format!("Paired with {} by a code.", a.name));
        // (its library may be in use, or waited for, with the pairing this one replaces)
        let c = self.connlib.connected.as_ref();
        let again = c.is_some_and(|c| c.location == location)
            || (c.is_none() && self.state.remote_links.iter().any(|l| !a.id.is_empty() && l.udn == a.id && l.location == self.state.connected_library));
        let (profile, home) = self.kept_of(&location, &a.id);
        self.state.remote_links.retain(|l| l.location != location && l.key != a.key && (a.id.is_empty() || l.udn != a.id));
        self.state.remote_links.insert(0, Link { name: a.name, location: location.clone(), udn: a.id, token: a.token, phone: false, key: a.key, profile, home, ..Default::default() });
        self.state.remote_links.truncate(crate::remotectl::MAX_LINKS);
        if again {
            self.disconnect_library();
        }
        self.remote.views.remove(&location);
        self.save_state();
        self.connect_library(&location); // it was paired to be used
    }

    /// Add a Computer…: the box for a code, and behind a link the one for an address.
    pub(crate) fn add_computer(&mut self, ui: &mut Ui, pal: &Palette) {
        self.link_code(ui, pal);
        self.add_by_address(ui, pal);
    }

    /// The box for the address of a computer on the same network, behind a link: a code is all
    /// that is needed, and two boxes had people type the one into the other.
    pub(crate) fn add_by_address(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(6.0);
        if !self.net.by_address && self.net.silent.is_empty() && self.net.typed_error.is_empty() {
            let link = egui::Label::new(RichText::new(tr!("Use its address instead…")).color(pal.accent)).sense(egui::Sense::click());
            if ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.net.by_address = true;
            }
            return;
        }
        ui.label(
            RichText::new(tr!(
                "A computer on the same network shows up on this page by itself once it shares its library (Settings → Network there). If it does not, type its address:"
            ))
            .color(pal.secondary),
        );
        ui.add_space(4.0);
        self.network_address(ui, pal);
        if self.net.searching {
            ui.label(RichText::new(tr!("Looking…")).color(pal.secondary));
        }
    }

    /// The box for a code, with how to get one.
    pub(crate) fn link_code(&mut self, ui: &mut Ui, pal: &Palette) {
        let phone = crate::phone::is_phone(ui.ctx());
        let how = if phone {
            tr!("To use your computer's library on this phone, from anywhere: choose Show a Code… on the Network page of this app there, and type the code here.")
        } else {
            tr!("To use another computer's library here, from anywhere: choose Show a Code… on the Network page of this app there, and type the code here.")
        };
        ui.label(RichText::new(how).color(pal.secondary));
        self.link_box(ui, pal);
    }

    /// The box for a code by itself, under what says where the code comes from.
    pub(crate) fn link_box(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(6.0);
        let pairing = self.link.pairing;
        let mut go = false;
        ui.horizontal(|ui| {
            let edit = crate::remotepage::text_box(ui, code_id(), &mut self.link.typed, "ABCD EFGH", 150.0);
            self.phone.hits.push(("link_code", edit.rect));
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let label = if pairing { tr!("Connecting…") } else { tr!("Connect") };
            go = (ui.add_enabled(!pairing, egui::Button::new(label)).clicked() || enter) && !pairing;
        });
        if go {
            self.link_pair();
        }
        if !self.link.error.is_empty() {
            ui.label(RichText::new(tr_text(&self.link.error)).color(pal.accent));
        }
    }

    /// Pair Again…: the box for the code of a computer that is reached from any network, else
    /// that computer's own page.
    pub(crate) fn pair_again(&mut self, location: &str) {
        if self.remote_link(location).is_some_and(|l| !l.key.is_empty()) {
            self.link.adding = true;
            self.go(Page::Network(String::new()));
        } else {
            self.go(Page::Network(crate::remotectl::remote_key(location)));
        }
    }

    /// Why no music gets through from the computer whose library is in use ("": it does).
    pub(crate) fn link_trouble(&self) -> &'static str {
        let Some(c) = self.connlib.connected.as_ref().filter(|c| c.error.is_empty()) else { return "" };
        self.link.way(&c.key).and_then(|w| w.trouble).unwrap_or("")
    }
}
