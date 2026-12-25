//! Music on the local network (2.13, issue #13 item 10), the first batch: the library
//! shared with other devices, and the Network page that finds the libraries other
//! computers share and plays their songs.
//!
//! * Sharing: `Net::server` runs `netshare::Server` while the setting `share_library` is on;
//!   `net_tick()` starts and stops it, gives it the library again after the library or a
//!   playlist changed (made in a thread), and follows `share_name`.
//! * The Network page (`Page::Network`): "" is the list of the media servers found on the
//!   network (SSDP, `upnp::discover`) and of the addresses the user added
//!   (`PlayerState::network_places`); a key made by `page_key()` is a folder of one of them,
//!   browsed in a thread (`upnp::browse`) and drawn as the Folders page draws a folder: its
//!   folders as rows, its songs as a song list.
//! * A song of another computer is played by its `http://` address; its tags are kept in
//!   `LibView::remote` so the player shows it like a song of the library, and it is never
//!   changed, liked or kept in this library's history (`upnp::is_network_path`).

use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::musiclib::Track;
use realhires::netshare::{self, Titles};
use realhires::upnp::{self, Device, Entry};
use realhires::{n_, tr};

use crate::icons::Icon;
use crate::library_pages::{back_link, LibraryEntry};
use crate::look::{self, Palette};
use crate::pages::pill;
use crate::player::{Page, Player};

/// The start of a Network page key that is a folder of another device.
pub const NET_PREFIX: &str = "net\u{1f}";
const SEP: char = '\u{1f}';
/// A folder row without a count.
pub const NO_COUNT: usize = usize::MAX;
/// How long a search waits for answers.
const SEARCH_WAIT: Duration = Duration::from_millis(2500);
/// At most this many addresses are kept.
const MAX_PLACES: usize = 20;

/// The key of the Network page of folder `id` of the device whose description is at
/// `location`, named `title`.
pub fn page_key(location: &str, id: &str, title: &str) -> String {
    format!("{NET_PREFIX}{location}{SEP}{id}{SEP}{title}")
}

/// (location, id, title) of a key made by `page_key()`.
pub fn parse_key(key: &str) -> Option<(&str, &str, &str)> {
    let rest = key.strip_prefix(NET_PREFIX)?;
    let mut parts = rest.splitn(3, SEP);
    Some((parts.next()?, parts.next()?, parts.next().unwrap_or("")))
}

/// A folder of another device: being read, read, or what went wrong.
pub enum Listing {
    Loading,
    Ready { folders: Vec<(String, String, usize)>, songs: Arc<Vec<String>> },
    Failed(String),
}

enum Msg {
    Found(Vec<Device>, Vec<String>, Vec<realhires::remote::Player>),
    Listed(String, String, Option<Device>, Result<Vec<Entry>, String>),
    Built(u64, netshare::Library),
    Started(Result<netshare::Server, String>),
}

pub struct Net {
    pub server: Option<netshare::Server>,
    /// why sharing could not start (shown on the Network page and in Settings → Network)
    pub share_error: String,
    starting: bool,
    shared_sig: u64,
    building: Option<u64>,
    next_check: Instant,
    default_name: Option<String>,
    /// the media servers found (this computer's own server left out)
    pub devices: Vec<Device>,
    /// the added addresses that did not answer at the last search
    pub silent: Vec<String>,
    pub searching: bool,
    pub searched: bool,
    pub lists: HashMap<(String, String), Listing>,
    /// the Add by Address field
    pub typed: String,
    pub typed_error: String,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    /// the tests: the server's ports, and where a search is sent
    pub config: Option<netshare::Config>,
    pub search_target: Option<std::net::SocketAddr>,
}

impl Default for Net {
    fn default() -> Net {
        let (tx, rx) = mpsc::channel();
        Net {
            server: None,
            share_error: String::new(),
            starting: false,
            shared_sig: 0,
            building: None,
            next_check: Instant::now(),
            default_name: None,
            devices: vec![],
            silent: vec![],
            searching: false,
            searched: false,
            lists: HashMap::new(),
            typed: String::new(),
            typed_error: String::new(),
            tx,
            rx,
            config: None,
            search_target: None,
        }
    }
}

/// The names of the shared library's top folders in the language in use.
fn titles() -> Titles {
    Titles {
        root: tr!("Music").to_string(),
        all: tr!("All Songs").to_string(),
        albums: tr!("Albums").to_string(),
        artists: tr!("Artists").to_string(),
        genres: tr!("Genres").to_string(),
        playlists: tr!("Playlists").to_string(),
    }
}

/// Whether a folder's children are songs (its count is then a number of songs).
fn holds_songs(class: &str) -> bool {
    ["album", "playlist", "person", "genre"].iter().any(|k| class.contains(k))
}

/// The id of the box for a computer's address, whatever stands above it (2.53).
pub fn address_id() -> egui::Id {
    egui::Id::new("network-address")
}

impl Player {
    /// The name the shared library has on other devices.
    pub fn share_name(&mut self) -> String {
        let given = self.scanner.cfg.share_name.trim().to_string();
        if !given.is_empty() {
            return given;
        }
        self.net.default_name.get_or_insert_with(netshare::default_name).clone()
    }

    /// 2.55: whether the songs are served: to the local network, or only to the devices paired by
    /// a code (`linkctl.rs`).
    fn serves_library(&self) -> bool {
        self.scanner.cfg.share_library || self.linked()
    }

    /// The servers start or stop at the next frame.
    pub(crate) fn net_check_now(&mut self) {
        self.net.next_check = Instant::now();
    }

    /// What tells the shared library to change: the library, the playlists, the language.
    fn share_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.lib.gen.hash(&mut h);
        realhires::i18n::language().hash(&mut h);
        for p in &self.state.playlists {
            (&p.id, &p.name, &p.songs).hash(&mut h);
        }
        h.finish()
    }

    /// Every frame (also while the window is hidden): the answers of the network threads,
    /// and every two seconds whether sharing must start, stop or be given the library again.
    pub fn net_tick(&mut self) {
        while let Ok(msg) = self.net.rx.try_recv() {
            match msg {
                Msg::Found(devices, silent, players) => {
                    let own = self.net.server.as_ref().map(|s| s.udn().to_string()).unwrap_or_default();
                    self.net.devices = devices.into_iter().filter(|d| d.udn != own || own.is_empty()).collect();
                    self.net.silent = silent;
                    // 2.13 (batch 3): the players to control (this one's own left out)
                    let own = self.remote.server.as_ref().map(|s| s.udn().to_string()).unwrap_or_default();
                    self.remote.players = players.into_iter().filter(|p| own.is_empty() || p.udn != own).collect();
                    self.net.searching = false;
                    self.net.searched = true;
                }
                Msg::Listed(location, id, device, result) => {
                    if let Some(d) = device {
                        if !self.net.devices.iter().any(|x| x.location == d.location) {
                            self.net.devices.push(d);
                        }
                    }
                    let listing = match result {
                        Ok(entries) => self.listing_of(&location, entries),
                        Err(e) => Listing::Failed(e),
                    };
                    self.net.lists.insert((location, id), listing);
                }
                Msg::Built(sig, library) => {
                    self.net.building = None;
                    if let Some(s) = &self.net.server {
                        s.set_library(library);
                        self.net.shared_sig = sig;
                    } else if self.serves_library() && !self.net.starting {
                        self.net.starting = true;
                        self.net.shared_sig = sig;
                        let mut cfg = self.net.config.clone().unwrap_or_default();
                        cfg.name = self.share_name();
                        let tx = self.net.tx.clone();
                        let ctx = self.ctx.clone();
                        let private = !self.scanner.cfg.share_library;
                        let _ = std::thread::Builder::new().name("share-start".into()).spawn(move || {
                            let started = if private { netshare::Server::start_private(cfg, library) } else { netshare::Server::start(cfg, library) };
                            let _ = tx.send(Msg::Started(started));
                            ctx.request_repaint();
                        });
                    }
                }
                Msg::Started(result) => {
                    self.net.starting = false;
                    match result {
                        Ok(server) if self.serves_library() && server.is_private() != self.scanner.cfg.share_library => {
                            if server.is_private() {
                                realhires::applog::info("Sharing", "The library is open to the devices paired by a code.");
                            } else {
                                realhires::applog::info("Sharing", &format!("The library is shared on the local network as {:?} (port {}).", server.name(), server.port));
                            }
                            self.net.server = Some(server);
                            self.net.share_error.clear();
                            self.remote.next_check = Instant::now(); // (2.53: offered to paired computers at once)
                        }
                        Ok(server) => stop_later(server),
                        Err(e) => {
                            realhires::applog::warning("Sharing", &e);
                            self.net.share_error = e;
                        }
                    }
                }
            }
        }
        if Instant::now() < self.net.next_check {
            return;
        }
        self.net.next_check = Instant::now() + Duration::from_secs(2);
        if !self.serves_library() {
            self.net.share_error.clear();
            if let Some(s) = self.net.server.take() {
                stop_later(s);
            }
            return;
        }
        if !self.net.share_error.is_empty() || self.net.starting {
            return;
        }
        // 2.55: shared on the local network from now on, or with the devices paired by a code alone
        let shared = self.scanner.cfg.share_library;
        if let Some(s) = self.net.server.take_if(|s| s.is_private() == shared) {
            stop_later(s);
        }
        let name = self.share_name();
        if let Some(s) = &self.net.server {
            if s.name() != name {
                s.set_name(&name);
            }
        }
        let sig = self.share_signature();
        let current = self.net.server.is_some() && self.net.shared_sig == sig;
        if current || self.net.building == Some(sig) || self.lib_progress.is_some() {
            return;
        }
        self.net.building = Some(sig);
        let tracks = self.lib.tracks.clone();
        let playlists: Vec<(String, Vec<String>)> = self.state.playlists.iter().map(|p| (p.name.clone(), p.songs.clone())).collect();
        let titles = titles();
        let tx = self.net.tx.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new().name("share-library".into()).spawn(move || {
            let _ = tx.send(Msg::Built(sig, netshare::Library::new(&tracks, &playlists, &titles)));
            ctx.request_repaint();
        });
    }

    /// A folder's entries as the page shows them; its songs' tags go into
    /// `LibView::remote` and their covers are remembered.
    fn listing_of(&mut self, location: &str, entries: Vec<Entry>) -> Listing {
        let mut folders = vec![];
        let mut songs = vec![];
        for e in entries {
            if e.container {
                let n = if holds_songs(&e.class) { e.child_count.unwrap_or(NO_COUNT) } else { NO_COUNT };
                folders.push((page_key(location, &e.id, &e.title), e.title.clone(), n));
            } else if e.playable() && upnp::is_local_url(&e.url) {
                upnp::remember_art(&e.url, &e.art);
                let track: Track = e.to_track();
                self.lib.remote.insert(e.url.clone(), track);
                songs.push(e.url);
            }
        }
        Listing::Ready { folders, songs: Arc::new(songs) }
    }

    /// The Library page's Network entry: the devices found, or what it is for.
    pub fn network_library_entry(&self) -> LibraryEntry {
        let count = if self.net.searched {
            crate::player::count(self.net.devices.len(), n_!("1 device with music"), n_!("{n} devices with music"))
        } else if self.net.server.as_ref().is_some_and(|s| !s.is_private()) {
            tr!("Your library is shared").to_string()
        } else {
            tr!("Music of other computers").to_string()
        };
        LibraryEntry { icon: Icon::Network, name: tr!("Network").to_string(), count, page: Page::Network(String::new()) }
    }

    /// Looks for media servers on the network (and asks the added addresses) in a thread.
    pub fn net_search(&mut self) {
        if self.net.searching {
            return;
        }
        self.net.searching = true;
        let places = self.state.network_places.clone();
        let target = self.net.search_target;
        let tx = self.net.tx.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new().name("net-search".into()).spawn(move || {
            // 2.13 (batch 3): the players to control, looked for at the same time
            let mut remote_places = places.clone();
            // 2.43: a phone whose hotspot or USB tethering this computer uses
            for p in realhires::transfer::gateway_places().into_iter().filter(|_| target.is_none()) {
                if !remote_places.contains(&p) {
                    remote_places.push(p);
                }
            }
            let players = std::thread::spawn(move || realhires::remote::find_players(&remote_places, SEARCH_WAIT, target));
            let mut locations: Vec<String> =
                upnp::discover(upnp::MEDIA_SERVER, SEARCH_WAIT, target).unwrap_or_default().into_iter().map(|f| f.location).collect();
            for p in &places {
                if !locations.contains(p) {
                    locations.push(p.clone());
                }
            }
            let asks: Vec<(String, std::thread::JoinHandle<Result<Device, String>>)> = locations
                .into_iter()
                .map(|l| {
                    let loc = l.clone();
                    (l, std::thread::spawn(move || upnp::describe(&loc)))
                })
                .collect();
            let mut devices = vec![];
            let mut silent = vec![];
            for (loc, h) in asks {
                match h.join() {
                    Ok(Ok(d)) if !d.control.is_empty() => {
                        if !devices.iter().any(|x: &Device| x.udn == d.udn && !d.udn.is_empty()) {
                            devices.push(d);
                        }
                    }
                    _ if places.contains(&loc) => silent.push(loc),
                    _ => {}
                }
            }
            devices.sort_by_key(|d| (!d.is_ours(), d.name.to_lowercase()));
            let (players, answered) = players.join().unwrap_or_default();
            // an address that answered as a player to control did answer
            silent.retain(|p| !answered.contains(p));
            let _ = tx.send(Msg::Found(devices, silent, players));
            ctx.request_repaint();
        });
    }

    /// The listing of folder `id` of the device at `location`, read in a thread the first time.
    fn net_listing(&mut self, location: &str, id: &str) -> &Listing {
        let key = (location.to_string(), id.to_string());
        if !self.net.lists.contains_key(&key) {
            self.net.lists.insert(key.clone(), Listing::Loading);
            let known = self.net.devices.iter().find(|d| d.location == location).cloned();
            let (loc, oid) = key.clone();
            let tx = self.net.tx.clone();
            let ctx = self.ctx.clone();
            let _ = std::thread::Builder::new().name("net-browse".into()).spawn(move || {
                let (device, result) = match known {
                    Some(d) => {
                        let r = upnp::browse(&d.control, &oid);
                        (None, r)
                    }
                    None => match upnp::describe(&loc) {
                        Ok(d) if !d.control.is_empty() => {
                            let r = upnp::browse(&d.control, &oid);
                            (Some(d), r)
                        }
                        Ok(_) => (None, Err(realhires::i18n::tr("This device has no music to browse.").to_string())),
                        Err(e) => (None, Err(e)),
                    },
                };
                let _ = tx.send(Msg::Listed(loc, oid, device, result));
                ctx.request_repaint();
            });
        }
        &self.net.lists[&key]
    }

    /// Adds the address typed on the Network page and looks again.
    pub fn net_add_typed(&mut self) {
        let typed = self.net.typed.trim().to_string();
        match upnp::typed_location(&typed, netshare::DEFAULT_PORT).filter(|l| upnp::is_local_url(l)) {
            Some(loc) => {
                self.net.typed_error.clear();
                self.net.typed.clear();
                self.state.network_places.retain(|p| *p != loc);
                self.state.network_places.insert(0, loc);
                self.state.network_places.truncate(MAX_PLACES);
                self.state_dirty = true;
                self.net.searching = false; // a search running now would not ask the new address
                self.net_search();
            }
            None => {
                self.net.typed_error = tr!("Type the other computer's address as its Settings → Network shows it, such as 192.168.1.5.").to_string();
            }
        }
    }

    /// The sentence about sharing, for the Network page and Settings → Network.
    pub fn share_status(&mut self) -> String {
        if !self.scanner.cfg.share_library {
            return tr!("Your library is not shared.").to_string();
        }
        if !self.net.share_error.is_empty() {
            return realhires::i18n::tr_text(&self.net.share_error).to_string();
        }
        let Some(s) = &self.net.server else { return tr!("Starting to share your library…").to_string() };
        let (name, address, found) = (s.name(), s.address(), s.discoverable);
        let mut text = tr!(
            "Your library is shared on the network as “{name}”. Another computer with this app finds it on its Network page, or can add it there by this computer's address, {address}.",
            name = name,
            address = address
        )
        .to_string();
        if !found {
            text.push(' ');
            text.push_str(tr!("Other devices cannot find this computer by themselves (UDP port 1900 is in use or blocked), so add it on them by its address."));
        }
        text
    }

    /// Settings → Network's own part: what is shared, and the Network page.
    pub fn network_settings(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(8.0);
        let status = self.share_status();
        ui.label(RichText::new(status).color(pal.secondary));
        ui.add_space(6.0);
        if ui.button(tr!("Open the Network Page")).clicked() {
            self.go(Page::Network(String::new()));
        }
        // 2.55: the devices that use this library from anywhere (a phone has none of its own to give)
        if !crate::phone::is_phone(ui.ctx()) {
            ui.add_space(12.0);
            self.link_part(ui, pal);
        }
        self.remote_settings(ui, pal); // 2.13 (batch 3): being controlled from another computer
    }

    /// The Network page: the devices found (`key` empty), or a folder of one of them.
    pub fn network_page(&mut self, ui: &mut Ui, pal: &Palette, key: &str) {
        if let Some(location) = crate::remotectl::is_remote_key(key) {
            let location = location.to_string();
            return self.remote_page(ui, pal, &location); // 2.13 (batch 3): a player to control
        }
        if let Some(location) = crate::phonesend::is_phone_key(key) {
            let location = location.to_string();
            return self.phone_page(ui, pal, &location); // 2.43: a phone songs are copied to
        }
        match parse_key(key) {
            Some((location, id, title)) => {
                let (location, id, title) = (location.to_string(), id.to_string(), title.to_string());
                self.network_folder(ui, pal, &location, &id, &title);
            }
            // (2.43: it scrolls, as a phone's screen is too low for it)
            None => {
                egui::ScrollArea::vertical().id_salt("network-page").auto_shrink([false, false]).show(ui, |ui| self.network_devices(ui, pal));
            }
        }
    }

    fn network_devices(&mut self, ui: &mut Ui, pal: &Palette) {
        if !self.net.searched && !self.net.searching {
            self.net_search();
        }
        ui.label(RichText::new(tr!("Network")).font(look::title(28.0)).color(pal.text));
        ui.add_space(8.0);
        // 2.43: songs copied from a computer to a phone, on each of them
        let phone = crate::phone::is_phone(ui.ctx());
        if phone {
            // 2.53: first the libraries this phone can use, then the computers to pair with
            self.phone_libraries(ui, pal);
            if matches!(&self.page, Page::Network(k) if k.is_empty()) {
                self.remote_players_list(ui, pal);
            }
            if !matches!(&self.page, Page::Network(k) if k.is_empty()) {
                return;
            }
            self.network_address(ui, pal);
            ui.add_space(4.0);
            if self.net.searching {
                ui.label(RichText::new(tr!("Looking…")).color(pal.secondary));
            }
            self.network_silent(ui, pal); // (what became of the address typed, right under it)
            ui.add_space(16.0);
            self.receive_part(ui, pal);
        } else {
            self.link_part(ui, pal); // 2.55: this library on the phone, from anywhere
            ui.add_space(16.0);
            self.phones_list(ui, pal);
            ui.add_space(16.0);
            ui.label(RichText::new(tr!("This computer's library")).font(look::title(17.0)).color(pal.text));
            ui.add_space(4.0);
        }
        if !matches!(&self.page, Page::Network(k) if k.is_empty()) {
            return;
        }
        // this computer's library
        let status = self.share_status();
        ui.label(RichText::new(status).color(pal.secondary));
        if !self.scanner.cfg.share_library {
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("To play its songs on another computer or device, turn on Share my library on the local network.")).color(pal.secondary));
            ui.add_space(4.0);
            if ui.button(tr!("Share My Library…")).clicked() {
                self.settings_group = crate::pages::settings_tab_of("Network");
                self.go(Page::Settings);
                return;
            }
        }
        ui.add_space(16.0);
        // the music of other devices
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Music on other devices")).font(look::title(17.0)).color(pal.text));
            ui.add_space(8.0);
            let label = if self.net.searching { tr!("Looking…") } else { tr!("Look Again") };
            if ui.add_enabled(!self.net.searching, egui::Button::new(label)).clicked() {
                self.net_search();
            }
        });
        ui.add_space(6.0);
        if self.net.searching && self.net.devices.is_empty() {
            ui.label(RichText::new(tr!("Looking for music on the network…")).color(pal.secondary));
        } else if self.net.devices.is_empty() && phone {
            // (how to share and add a computer is said above)
            ui.label(RichText::new(tr!("No music was found on the network.")).color(pal.secondary));
        } else if self.net.devices.is_empty() {
            ui.label(
                RichText::new(tr!(
                    "No music was found on the network. On the other computer, turn on Settings → Network → Share my library on the local network, and check that both are on the same network. If it still does not show up, add it by its address below."
                ))
                .color(pal.secondary),
            );
        }
        let mut open = None;
        let w = ui.available_width().min(720.0);
        for (i, d) in self.net.devices.iter().enumerate() {
            let what = if d.is_ours() {
                tr!("Universal Music Player").to_string()
            } else {
                [d.manufacturer.as_str(), d.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
            };
            let host = upnp::split_url(&d.location).map(|(h, _, _)| h).unwrap_or_default();
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 44.0), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.row_hover);
            } else if i % 2 == 1 {
                ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.zebra);
            }
            let p = ui.painter_at(rect);
            crate::icons::paint(&p, egui::Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), egui::vec2(20.0, 20.0)), Icon::Network, pal.accent);
            let name = if d.name.is_empty() { host.clone() } else { d.name.clone() };
            p.text(egui::pos2(rect.left() + 42.0, rect.top() + 13.0), egui::Align2::LEFT_CENTER, &name, look::text(13.5), pal.text);
            let sub = if what.is_empty() { host } else { format!("{what} · {host}") };
            p.text(egui::pos2(rect.left() + 42.0, rect.top() + 31.0), egui::Align2::LEFT_CENTER, sub, look::text(11.5), pal.secondary);
            if resp.clicked() {
                open = Some(page_key(&d.location, "0", &name));
            }
        }
        if let Some(k) = open {
            self.go(Page::Network(k));
            return;
        }
        if phone {
            return;
        }
        self.network_silent(ui, pal);
        // 2.13 (batch 3): the players this one can control
        self.remote_players_list(ui, pal);
        if !matches!(&self.page, Page::Network(k) if k.is_empty()) {
            return;
        }
        self.network_address(ui, pal);
        // 2.55: ...or a computer on any network, by its code
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Add a computer with a code")).font(look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        self.link_code(ui, pal);
    }

    /// The added addresses that did not answer.
    fn network_silent(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut forget = None;
        for loc in self.net.silent.clone() {
            ui.horizontal(|ui| {
                let host = upnp::split_url(&loc).map(|(h, p, _)| if p == netshare::DEFAULT_PORT { h } else { format!("{h}:{p}") }).unwrap_or_default();
                ui.label(RichText::new(tr!("{address} did not answer.", address = host)).color(pal.secondary));
                if ui.small_button(tr!("Forget")).clicked() {
                    forget = Some(loc.clone());
                }
            });
        }
        if let Some(loc) = forget {
            self.state.network_places.retain(|p| *p != loc);
            self.net.silent.retain(|p| *p != loc);
            self.state_dirty = true;
        }
    }

    /// Adding a computer the search does not find by its address.
    fn network_address(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Add a computer by its address")).font(look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let edit = crate::remotepage::text_box(ui, address_id(), &mut self.net.typed, "192.168.1.5", 220.0);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(tr!("Add")).clicked() || enter {
                self.net_add_typed();
            }
        });
        if !self.net.typed_error.is_empty() {
            ui.label(RichText::new(self.net.typed_error.clone()).color(pal.accent));
        }
    }

    fn network_folder(&mut self, ui: &mut Ui, pal: &Palette, location: &str, id: &str, title: &str) {
        let device = self.net.devices.iter().find(|d| d.location == location).map(|d| d.name.clone()).unwrap_or_default();
        let mut goto = None;
        let page_id = format!("net:{location}:{id}");
        self.search_row(ui, pal, |_, ui| {
            ui.horizontal_wrapped(|ui| {
                if back_link(ui, pal, tr!("Network")).clicked() {
                    goto = Some(Page::Network(String::new()));
                }
                if id != "0" && !device.is_empty() {
                    ui.label(RichText::new("›").color(pal.secondary));
                    if ui.add(egui::Label::new(RichText::new(&device).color(pal.accent)).sense(egui::Sense::click())).clicked() {
                        goto = Some(Page::Network(page_key(location, "0", &device)));
                    }
                }
            });
        });
        if let Some(p) = goto {
            self.go(p);
            return;
        }
        let shown_title = if title.is_empty() { device.clone() } else { title.to_string() };
        let listing = match self.net_listing(location, id) {
            Listing::Loading => None,
            Listing::Failed(e) => Some(Err(e.clone())),
            Listing::Ready { folders, songs } => Some(Ok((folders.clone(), songs.clone()))),
        };
        ui.label(RichText::new(&shown_title).font(look::title(28.0)).color(pal.text));
        ui.add_space(6.0);
        if id == "0" {
            self.shared_library_use(ui, pal, location); // 2.16
        }
        match listing {
            None => {
                ui.label(RichText::new(tr!("Loading…")).color(pal.secondary));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(realhires::i18n::tr_text(&e)).color(pal.accent));
                ui.add_space(6.0);
                if ui.button(tr!("Try Again")).clicked() {
                    self.net.lists.remove(&(location.to_string(), id.to_string()));
                }
            }
            Some(Ok((folders, songs))) => {
                let list = self.filter_songs(&page_id, songs.clone());
                let (folders, count) = self.filter_folder_rows(&page_id, folders, Some((list.len(), songs.len())));
                if let Some(c) = count {
                    ui.label(RichText::new(c).color(pal.secondary));
                    ui.add_space(6.0);
                } else if !songs.is_empty() {
                    ui.label(RichText::new(crate::player::plural(songs.len(), "song")).color(pal.secondary));
                    ui.add_space(6.0);
                }
                if !list.is_empty() {
                    ui.horizontal(|ui| {
                        if pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                            self.play_in_order(list.to_vec(), &shown_title);
                        }
                        if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                            self.shuffle_list(list.to_vec(), &shown_title);
                        }
                    });
                    ui.add_space(10.0);
                }
                if folders.is_empty() && list.is_empty() {
                    if self.page_filtering() {
                        self.nothing_matches(ui, pal);
                    } else {
                        ui.label(RichText::new(tr!("This folder is empty.")).color(pal.secondary));
                    }
                    return;
                }
                self.table_folders = folders;
                self.song_table_kind(ui, pal, &list, &shown_title, "folders", false);
            }
        }
    }
}

/// Stops a server in a thread (it says goodbye on the network and waits for its threads).
fn stop_later(server: netshare::Server) {
    let _ = std::thread::Builder::new().name("share-stop".into()).spawn(move || server.stop());
}
