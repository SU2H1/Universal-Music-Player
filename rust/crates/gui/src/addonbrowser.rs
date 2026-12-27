//! The add-on browser in the egui player (2.7, issue #13 item 6, third batch; Rust app only;
//! the list and the download are `realhires::addonindex`).
//!
//! Settings → Add-ons → **Browse add-ons…** opens a window with the add-ons of the list in
//! the add-ons' repository (`index.json`, read in a thread when the window opens and on
//! Refresh), with a search box.  Each add-on shows what can be done: **Install**, **Update to
//! …** (an older version is installed; with **Remove…**), **Installed** with **Remove…**, or why it cannot be
//! installed here (no file for this computer, another version of the add-on interface, a newer player needed).
//! Install and Update ask the add-on question first (`ConfirmAction::InstallListed`), then
//! download the file for this computer in a thread (checked against the list's size and
//! SHA-256), and check and install it as Install from file… does
//! (`Player::install_addon()`), refusing a file that calls itself by another id.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use egui::{Align2, RichText};
use realhires::addonindex::{self as ix, Index, Listed, Offer};
use realhires::addons as a;
use realhires::i18n::tr_text;
use realhires::tr;

use crate::look::Palette;
use crate::player::{ConfirmAction, Player};
use crate::phone::PhonePage;

/// The browser window's state (`AddonsUi::browser`).
#[derive(Default)]
pub struct Browser {
    pub open: bool,
    /// the list (Err: why it could not be loaded); None until it has come
    pub index: Option<Result<Index, String>>,
    loading: Option<Receiver<Result<Index, String>>>,
    pub query: String,
    /// the add-on being downloaded (its id and name)
    pub downloading: Option<(String, String)>,
    download_rx: Option<Receiver<Result<PathBuf, String>>>,
}

impl Browser {
    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }

    fn listed(&self, id: &str) -> Option<(Listed, Index)> {
        let index = self.index.as_ref()?.as_ref().ok()?;
        index.addons.iter().find(|l| l.id == id).map(|l| (l.clone(), index.clone()))
    }
}

/// Where the list is read from.  The tests never reach the list on GitHub: without
/// `$REALHIRES_ADDON_INDEX` they read a file that does not exist.
fn source() -> String {
    #[cfg(test)]
    if std::env::var_os(ix::INDEX_ENV).is_none() {
        return std::env::temp_dir().join("rhr-no-addon-index.json").to_string_lossy().into_owned();
    }
    ix::source()
}

fn transport() -> realhires::lyrics::Transport {
    realhires::lyrics::http_transport_limited(ix::MAX_FILE_BYTES + 1)
}

/// Where downloaded add-ons wait for their check (removed after it).
fn download_dir() -> PathBuf {
    std::env::temp_dir().join(format!("realhires-addon-downloads-{}", std::process::id()))
}

impl Player {
    /// Browse add-ons…: the window, and the list (once; Refresh reads it again).
    pub fn open_addon_browser(&mut self) {
        self.addons.browser.open = true;
        if self.addons.browser.index.is_none() && !self.addons.browser.loading() {
            self.load_addon_index();
        }
    }

    /// Reads the list in a thread (one request).
    pub fn load_addon_index(&mut self) {
        if self.addons.browser.loading() {
            return;
        }
        let (tx, rx) = channel();
        let (from, ctx) = (source(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("addon-index".into()).spawn(move || {
            let _ = tx.send(ix::load(&from, &mut transport()));
            ctx.request_repaint();
        });
        self.addons.browser.index = None;
        self.addons.browser.loading = Some(rx);
    }

    /// Every frame (from `addons_tick()`): the list and the download that have come.
    pub(crate) fn addon_browser_tick(&mut self) {
        if let Some(rx) = &self.addons.browser.loading {
            if let Ok(result) = rx.try_recv() {
                self.addons.browser.loading = None;
                self.addons.browser.index = Some(result);
            }
        }
        let got = self.addons.browser.download_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(result) = got {
            self.addons.browser.download_rx = None;
            let Some((id, name)) = self.addons.browser.downloading.take() else { return };
            match result {
                Ok(file) => {
                    let path = file.to_string_lossy().into_owned();
                    self.addons.expected = Some((id, name));
                    self.addons.downloaded = Some(file);
                    self.install_addon(&path);
                }
                Err(text) => self.addons.notice(tr!("Install add-on").to_string(), tr_text(&text)),
            }
        }
    }

    /// Install or Update was confirmed: the file for this computer is downloaded in a thread,
    /// then checked and installed.
    pub fn install_listed(&mut self, id: &str) {
        if self.addons.browser.downloading.is_some() || self.addons.checking.is_some() {
            return;
        }
        let Some((listed, index)) = self.addons.browser.listed(id) else { return };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        self.addons.browser.downloading = Some((listed.id.clone(), listed.name.clone()));
        let _ = std::thread::Builder::new().name("addon-download".into()).spawn(move || {
            let _ = tx.send(ix::download(&listed, &index, &mut transport(), &download_dir()));
            ctx.request_repaint();
        });
        self.addons.browser.download_rx = Some(rx);
    }
}

/// The browser window; true while it is open (Esc belongs to it then).
pub fn addon_browser_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if !p.addons.browser.open {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let busy = p.addons.browser.downloading.is_some() || p.addons.checking.is_some();
    let mut install: Option<(String, String)> = None;
    let mut remove: Option<(String, String)> = None;
    let mut refresh = false;
    egui::Window::new(tr!("Browse add-ons"))
        .id(egui::Id::unique("player-addon-browser"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Browse add-ons"))
        .show(ctx, |ui| {
            let width = 560.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            ui.add(egui::Label::new(RichText::new(tr_text(ix::ABOUT)).small().color(pal.secondary)).wrap());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut p.addons.browser.query).hint_text(tr!("Search add-ons")).desired_width(width - 120.0));
                if ui.add_enabled(!p.addons.browser.loading(), egui::Button::new(tr!("Refresh"))).clicked() {
                    refresh = true;
                }
            });
            if let Some((_, name)) = &p.addons.browser.downloading {
                ui.label(RichText::new(tr_text(&ix::downloading(name))).color(pal.secondary));
            } else if let Some(file) = &p.addons.checking {
                ui.label(RichText::new(tr!("Checking {file}…", file = a::file_name(file))).color(pal.secondary));
            }
            ui.add_space(6.0);
            let index = match &p.addons.browser.index {
                None => {
                    ui.label(RichText::new(tr_text(ix::LOADING)).color(pal.secondary));
                    return;
                }
                Some(Err(text)) => {
                    ui.add(egui::Label::new(RichText::new(tr_text(text)).color(crate::style::error_color(pal))).wrap());
                    return;
                }
                Some(Ok(index)) => index,
            };
            if index.skipped > 0 {
                ui.label(RichText::new(tr_text(&ix::skipped(index.skipped))).color(pal.secondary));
            }
            if index.addons.is_empty() {
                ui.label(RichText::new(tr_text(ix::EMPTY)).color(pal.secondary));
                return;
            }
            let here = ix::platform();
            let shown: Vec<&Listed> = index.addons.iter().filter(|l| ix::matches(l, &p.addons.browser.query)).collect();
            if shown.is_empty() {
                ui.label(RichText::new(tr!("No add-on matches your search.")).color(pal.secondary));
            }
            egui::ScrollArea::vertical().id_salt("addon-browser-list").max_height((screen.height() - 260.0).max(120.0)).show(ui, |ui| {
                for l in shown {
                    let installed = p.addons.list.entries.iter().find(|e| e.id() == l.id).map(|e| &e.manifest);
                    let offer = ix::offer(l, installed, here, crate::APP_VERSION);
                    egui::Frame::new()
                        .fill(pal.zebra)
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(l.title()).strong().color(pal.text));
                                if !l.author.is_empty() {
                                    ui.label(RichText::new(tr!("by {author}", author = l.author)).color(pal.secondary));
                                }
                            });
                            if !l.description.is_empty() {
                                ui.add(egui::Label::new(RichText::new(&l.description).color(pal.text)).wrap());
                            }
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                match &offer {
                                    Offer::Install => {
                                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(tr!("Install")).strong())).clicked() {
                                            install = Some((l.id.clone(), l.title()));
                                        }
                                    }
                                    Offer::Update(was) => {
                                        let label = tr!("Update to {version}", version = l.version);
                                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(label).strong())).clicked() {
                                            install = Some((l.id.clone(), l.title()));
                                        }
                                        ui.label(RichText::new(tr!("Version {version} is installed.", version = was)).color(pal.secondary));
                                        if ui.add_enabled(!busy, egui::Button::new(tr!("Remove…"))).clicked() {
                                            remove = Some((l.id.clone(), installed.map(|m| m.name.clone()).unwrap_or_else(|| l.name.clone())));
                                        }
                                    }
                                    Offer::Installed => {
                                        ui.label(RichText::new(tr!("Installed")).color(pal.secondary));
                                        if ui.add_enabled(!busy, egui::Button::new(tr!("Remove…"))).clicked() {
                                            remove = Some((l.id.clone(), installed.map(|m| m.name.clone()).unwrap_or_else(|| l.name.clone())));
                                        }
                                    }
                                    Offer::NotHere => {
                                        ui.label(RichText::new(tr_text(ix::NOT_FOR_HERE)).color(pal.secondary));
                                    }
                                    Offer::OtherInterface(api) => {
                                        ui.label(RichText::new(tr_text(&a::wrong_api(*api))).color(pal.secondary));
                                    }
                                    Offer::NeedsPlayer(version) => {
                                        ui.label(RichText::new(tr_text(&ix::needs_player(version))).color(pal.secondary));
                                    }
                                }
                                if !l.homepage.is_empty() && ui.button(tr!("Web page")).on_hover_text(&l.homepage).clicked() {
                                    let _ = crate::web::open_url(&l.homepage);
                                }
                            });
                        });
                    ui.add_space(8.0);
                }
            });
        });
    if refresh {
        p.load_addon_index();
    }
    if let Some((id, title)) = install {
        p.confirm = Some(ConfirmAction::InstallListed(id, title));
    }
    if let Some((id, name)) = remove {
        p.confirm = Some(ConfirmAction::RemoveAddon(id, name));
    }
    let esc = p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if !open || esc {
        p.addons.browser.open = false;
    }
    true
}
