//! The Network page itself (`Page::Network("")`), 2.58 and Android 1.11: what is wanted most comes
//! first, and the rest is one line until it is opened (the user's "Current UI is kind of
//! unintuitive" of 2026-12-26, after the box for the code could not be found among the others).
//!
//! * On a phone: the libraries to use, the computers found to pair with and Add a Computer…
//!   (`phone_libraries()`, `phonelibrary.rs`), then under More a row each for copying songs from a
//!   computer (`receive_part()`), sharing this phone's library and the music of other devices.
//! * On a computer: Your devices (`link_part()`: Show a Code…, Add a Computer…, the devices paired
//!   and the players found), Copy songs to a phone (`phones_list()`) and Music on the local network
//!   (what this computer shares, and the media servers found).
//! * A folder of another device is `network_folder()` in `netpage.rs`.

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::upnp;
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::netpage::page_key;
use crate::phonelibrary::End;
use crate::player::{count, Page, Player};

/// A row of the page: the icon, the name, and how it stands under it.
pub(crate) fn device_row(ui: &mut Ui, pal: &Palette, i: usize, icon: Icon, name: &str, under: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(720.0), 44.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
    } else if i % 2 == 1 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.zebra);
    }
    let p = ui.painter_at(rect);
    icons::paint(&p, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(20.0, 20.0)), icon, pal.accent);
    p.text(pos2(rect.left() + 42.0, rect.top() + 13.0), Align2::LEFT_CENTER, name, look::text(13.5), pal.text);
    p.text(pos2(rect.left() + 42.0, rect.top() + 31.0), Align2::LEFT_CENTER, under, look::text(11.5), pal.secondary);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Player {
    fn on_network_page(&self) -> bool {
        matches!(&self.page, Page::Network(k) if k.is_empty())
    }

    pub(crate) fn network_devices(&mut self, ui: &mut Ui, pal: &Palette) {
        if !self.net.searched && !self.net.searching {
            self.net_search();
        }
        ui.label(RichText::new(tr!("Network")).font(look::title(28.0)).color(pal.text));
        ui.add_space(8.0);
        if crate::phone::is_phone(ui.ctx()) {
            self.network_on_phone(ui, pal);
        } else {
            self.network_on_computer(ui, pal);
        }
    }

    fn network_on_phone(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone_libraries(ui, pal);
        if !self.on_network_page() {
            return;
        }
        ui.label(RichText::new(tr!("More")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        // 2.43: songs copied from a computer (open while the phone receives, until it is closed)
        let on = self.scanner.cfg.receive_songs;
        let open = self.receiving.open.unwrap_or(on);
        let under = if on { tr!("With a USB cable or over Wi-Fi") } else { tr!("With a USB cable, or over Wi-Fi once it is turned on") };
        if self.net_row(ui, pal, "copy", Icon::Note, tr!("Copy songs from a computer"), under, End::fold(open)).0.clicked() {
            self.receiving.open = Some(!open);
        }
        if open {
            ui.add_space(4.0);
            self.receive_part(ui, pal);
            if !self.on_network_page() {
                return;
            }
        }
        // this phone's library: Settings → Network says how it is shared, and turns it on and off
        let under = if self.scanner.cfg.share_library { tr!("Shared on the local network") } else { tr!("Not shared") };
        if self.net_row(ui, pal, "share", Icon::Library, tr!("Share this phone's library"), under, End::default()).0.clicked() {
            self.settings_group = crate::pages::settings_tab_of("Network");
            self.go(Page::Settings);
            return;
        }
        let found = self.net.devices.len();
        let under = match found {
            0 if self.net.searching => tr!("Looking…").to_string(),
            0 => tr!("None was found").to_string(),
            n => count(n, n_!("1 device was found"), n_!("{n} devices were found")),
        };
        let open = self.net.music_open;
        if self.net_row(ui, pal, "music", Icon::Network, tr!("Music on other devices"), &under, End::fold(open)).0.clicked() {
            self.net.music_open = !open;
        }
        if open {
            ui.add_space(4.0);
            self.look_again(ui);
            ui.add_space(4.0);
            self.music_devices(ui, pal);
        }
    }

    fn network_on_computer(&mut self, ui: &mut Ui, pal: &Palette) {
        self.link_part(ui, pal, true); // 2.55: this library on the phone, from anywhere
        self.remote_players_list(ui, pal); // 2.13 (batch 3): the players this one can control
        if !self.on_network_page() {
            return;
        }
        ui.add_space(20.0);
        self.phones_list(ui, pal);
        if !self.on_network_page() {
            return;
        }
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Music on the local network")).font(look::title(17.0)).color(pal.text));
            ui.add_space(8.0);
            self.look_again(ui);
        });
        ui.add_space(4.0);
        // this computer's library, then the music of other devices
        let status = self.share_status();
        ui.label(RichText::new(status).color(pal.secondary));
        if !self.scanner.cfg.share_library {
            ui.label(RichText::new(tr!("To play its songs on another computer or device, turn on Share my library on the local network.")).color(pal.secondary));
            ui.add_space(4.0);
            if ui.button(tr!("Share My Library…")).clicked() {
                self.settings_group = crate::pages::settings_tab_of("Network");
                self.go(Page::Settings);
                return;
            }
        }
        ui.add_space(8.0);
        self.music_devices(ui, pal);
    }

    /// Look Again (Looking… while a search runs).
    fn look_again(&mut self, ui: &mut Ui) {
        let label = if self.net.searching { tr!("Looking…") } else { tr!("Look Again") };
        if ui.add_enabled(!self.net.searching, egui::Button::new(label)).clicked() {
            self.net_search();
        }
    }

    /// The media servers found: a click opens their folders.
    fn music_devices(&mut self, ui: &mut Ui, pal: &Palette) {
        if self.net.devices.is_empty() {
            let text = if self.net.searching {
                tr!("Looking for music on the network…")
            } else {
                tr!("No music was found on the network. On the other computer, turn on Settings → Network → Share my library on the local network, and check that both are on the same network. If it still does not show up, add it with Add a Computer… above, by its address.")
            };
            ui.label(RichText::new(text).color(pal.secondary));
        }
        let mut open = None;
        for (i, d) in self.net.devices.iter().enumerate() {
            let what = if d.is_ours() {
                tr!("Universal Music Player").to_string()
            } else {
                [d.manufacturer.as_str(), d.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
            };
            let host = upnp::split_url(&d.location).map(|(h, _, _)| h).unwrap_or_default();
            let name = if d.name.is_empty() { &host } else { &d.name };
            let under = if what.is_empty() { host.clone() } else { format!("{what} · {host}") };
            if device_row(ui, pal, i, Icon::Network, name, &under).clicked() {
                open = Some(page_key(&d.location, "0", name));
            }
        }
        if let Some(k) = open {
            self.go(Page::Network(k));
        }
    }
}
