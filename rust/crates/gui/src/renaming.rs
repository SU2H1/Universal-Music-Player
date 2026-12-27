//! 2.6 (1o, Rust app only): renaming and merging artists, album artists and albums, and the
//! rest of the genres' tools for composers.
//!
//! The Genres page's tools of 2.3 and 2.5 (choosing several cards with Select or a
//! Ctrl/Cmd-click, Rename…, Merge…, Merge N genres…, Merge into… and dragging a card onto
//! another, `genredrag.rs`) work on the pages of `SELECT_KINDS`: Genres, Composers, Artists,
//! Album Artists and Albums.  Genres, composers and years keep `retag_group()` (one new value
//! per song).  Artists and albums are written per song (`ConfirmAction::RetagItems`,
//! `RenameJob::with_items()`):
//!
//! * an artist (on the Artists or the Album Artists page) changes wherever the artist or the
//!   album artist field of a song names it (`musiclib::artist_changes()`): in a field of
//!   several only that artist, so "Daft Punk feat. Kali Uchis" stays a duet;
//! * albums become one album named as typed or chosen, by the chosen album's artist (else
//!   the biggest album's): the album name, and the album artist of the songs whose own one
//!   differs, so they share one album key (`musiclib::merged_album_changes()`).  When their
//!   disc and track numbers clash (two discs that were two albums), the question offers to
//!   number the discs on in the albums' order, ticked.
//!
//! The question names how many songs change, nothing is written before it is answered, and
//! the page of a renamed artist or album follows it to its new name.

use egui::Ui;
use realhires::i18n::{self, tr_name};
use realhires::musiclib::{self, Album};
use realhires::pyunicode::{casefold, strip};
use realhires::samename;
use realhires::{n_, tr};

use crate::look::Palette;
use crate::player::{plural, rename_texts, unknown_name, ConfirmAction, NameAction, Page, Player};

/// 2.61: the least width of a title row with the button that chooses the pictures written out
/// (`webinfo.rs page_picture_button()`); a narrower one has its icon only and a search box
/// narrower by `PICTURES_SEARCH`, so that the title's lines keep their room (at 1024 px they
/// would take a line more, and push the cards down).
const PICTURES_ROOM: f32 = 940.0;
const PICTURES_SEARCH: f32 = 50.0;

/// The pages whose cards can be chosen several at once, merged, renamed and dragged onto
/// each other (their grouping kinds).
pub const SELECT_KINDS: [&str; 5] = ["genres", "composers", "artists", "album_artists", "albums"];

/// The kind whose cards the page chooses and merges, if it is one of `SELECT_KINDS`.
pub fn select_kind(page: &Page) -> Option<&'static str> {
    match page {
        Page::Genres => Some("genres"),
        Page::Composers => Some("composers"),
        Page::Artists => Some("artists"),
        Page::AlbumArtists => Some("album_artists"),
        Page::Albums => Some("albums"),
        _ => None,
    }
}

/// Whether the songs of these kinds are written per song (`RetagItems`).
pub fn per_song(kind: &str) -> bool {
    matches!(kind, "artists" | "album_artists" | "albums")
}

/// The texts of merging, per kind (translated where they are shown).
pub struct MergeTexts {
    pub title: &'static str,
    pub into: &'static str,
    pub many_title: &'static str,
    pub many_prompt: &'static str,
    pub ask_one: &'static str,
    pub ask_many: &'static str,
    pub menu_many: &'static str,
    pub click: &'static str,
    pub press: &'static str,
    pub drag: &'static str,
}

pub fn merge_texts(kind: &str) -> MergeTexts {
    match kind {
        "composers" => MergeTexts {
            title: n_!("Merge composers"),
            into: n_!("Merge the composer “{name}” into which composer? Choose one, or type a new name."),
            many_title: n_!("Merge {count} composers"),
            many_prompt: n_!("Merge {count} composers into one. Its name:"),
            ask_one: n_!("Merge the composer “{name}” into “{target}”? The composer of {n} becomes “{target}”."),
            ask_many: n_!("Merge {count} composers ({listed}) into “{target}”? The composer of {n} becomes “{target}”."),
            menu_many: n_!("Merge {n} composers…"),
            click: n_!("Click composers to select them"),
            press: n_!("Press Select or {mod}-click composers to merge or rename them"),
            drag: n_!("Drag a composer onto another to merge them."),
        },
        "artists" => MergeTexts {
            title: n_!("Merge artists"),
            into: n_!("Merge the artist “{name}” into which artist? Choose one, or type a new name."),
            many_title: n_!("Merge {count} artists"),
            many_prompt: n_!("Merge {count} artists into one. Its name:"),
            ask_one: n_!("Merge the artist “{name}” into “{target}”? Where the artist or album artist of {n} names it, it becomes “{target}”."),
            ask_many: n_!(
                "Merge {count} artists ({listed}) into “{target}”? Where the artist or album artist of {n} names one of them, it becomes “{target}”."
            ),
            menu_many: n_!("Merge {n} artists…"),
            click: n_!("Click artists to select them"),
            press: n_!("Press Select or {mod}-click artists to merge or rename them"),
            drag: n_!("Drag an artist onto another to merge them."),
        },
        "album_artists" => MergeTexts {
            title: n_!("Merge album artists"),
            into: n_!("Merge the album artist “{name}” into which album artist? Choose one, or type a new name."),
            many_title: n_!("Merge {count} album artists"),
            many_prompt: n_!("Merge {count} album artists into one. Its name:"),
            ask_one: n_!(
                "Merge the album artist “{name}” into “{target}”? Where the artist or album artist of {n} names it, it becomes “{target}”."
            ),
            ask_many: n_!(
                "Merge {count} album artists ({listed}) into “{target}”? Where the artist or album artist of {n} names one of them, it becomes “{target}”."
            ),
            menu_many: n_!("Merge {n} album artists…"),
            click: n_!("Click album artists to select them"),
            press: n_!("Press Select or {mod}-click album artists to merge or rename them"),
            drag: n_!("Drag an album artist onto another to merge them."),
        },
        "albums" => MergeTexts {
            title: n_!("Merge albums"),
            into: n_!("Merge the album “{name}” into which album? Choose one, or type a new name."),
            many_title: n_!("Merge {count} albums"),
            many_prompt: n_!("Merge {count} albums into one. Its name:"),
            ask_one: n_!("Merge the album “{name}” into “{target}” by {artist}? The album of {n} becomes “{target}”."),
            ask_many: n_!("Merge {count} albums ({listed}) into “{target}” by {artist}? The album of {n} becomes “{target}”."),
            menu_many: n_!("Merge {n} albums…"),
            click: n_!("Click albums to select them"),
            press: n_!("Press Select or {mod}-click albums to merge or rename them"),
            drag: n_!("Drag an album onto another to merge them."),
        },
        _ => MergeTexts {
            title: n_!("Merge genres"),
            into: n_!("Merge the genre “{name}” into which genre? Choose one, or type a new name."),
            many_title: n_!("Merge {count} genres"),
            many_prompt: n_!("Merge {count} genres into one. Its name:"),
            ask_one: n_!("Merge the genre “{name}” into “{target}”? The genre of {n} becomes “{target}”."),
            ask_many: n_!("Merge {count} genres ({listed}) into “{target}”? The genre of {n} becomes “{target}”."),
            menu_many: n_!("Merge {n} genres…"),
            click: n_!("Click genres to select them"),
            press: n_!("Press Select or {mod}-click genres to merge or rename them"),
            drag: n_!("Drag a genre onto another to merge them."),
        },
    }
}

/// A translated text of `merge_texts()` filled in.
pub fn fill(text: &'static str, values: &[(&str, String)]) -> String {
    i18n::fill(i18n::tr(text), values)
}

/// The album key songs get when their album is `title` by `artist` (`Song::album_key()`).
pub fn album_key_of(title: &str, artist: &str) -> String {
    format!("{}\u{0}{}", casefold(strip(title)), casefold(strip(artist)))
}

/// "“A”, “B”" for the question.
fn listed(names: &[String]) -> String {
    let v: Vec<String> = names.iter().map(|f| tr!("“{name}”", name = tr_name(f))).collect();
    v.join(tr!(", "))
}

fn with_note(question: &str) -> String {
    tr!("{question} Only the information in the files is changed; the music itself is not touched.", question = question)
}

impl Player {
    /// The albums of these keys, in the library's order (by title, then artist).
    fn albums_of(&self, keys: &[String]) -> Vec<usize> {
        let mut v: Vec<usize> = keys.iter().filter_map(|k| self.lib.album_index.get(k).copied()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The other albums' names (each title once, case ignored) with their numbers of songs, for
    /// the Merge into… list.
    fn other_album_names(&self, keys: &[String]) -> Vec<(String, usize)> {
        let mut seen = std::collections::HashSet::new();
        let mut out = vec![];
        for a in &self.lib.albums {
            if keys.iter().any(|k| *k == a.key) {
                continue;
            }
            if seen.insert(casefold(strip(&a.title))) {
                out.push((a.title.clone(), a.tracks.len()));
            }
        }
        out
    }

    /// Rename Album…: asks for the album's new name.
    pub fn ask_rename_album(&mut self, key: &str) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let Some(&i) = self.lib.album_index.get(key) else { return };
        let title = self.lib.albums[i].title.clone();
        let texts = rename_texts("albums");
        let prompt = i18n::fill(i18n::tr(texts.prompt), &[("name", tr_name(&title).to_string())]);
        self.ask_name_choosing(i18n::tr(texts.title), &prompt, &title, NameAction::RenameGroup("albums", key.to_string()), vec![]);
    }

    /// Merge into… (one album) or Merge N albums… (several, by their keys).
    pub fn ask_merge_albums(&mut self, keys: Vec<String>) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let idx = self.albums_of(&keys);
        if idx.is_empty() {
            return;
        }
        let texts = merge_texts("albums");
        if idx.len() == 1 {
            let title = self.lib.albums[idx[0]].title.clone();
            let others = self.other_album_names(&keys);
            let prompt = fill(texts.into, &[("name", tr_name(&title).to_string())]);
            self.ask_name_choosing(&tr!("Merge into"), &prompt, "", NameAction::MergeGroups("albums", keys), others);
        } else {
            let mut biggest = idx.clone();
            biggest.sort_by_key(|&i| std::cmp::Reverse(self.lib.albums[i].tracks.len()));
            let mut seen = std::collections::HashSet::new();
            let choices: Vec<(String, usize)> = biggest
                .iter()
                .map(|&i| &self.lib.albums[i])
                .filter(|a| seen.insert(casefold(strip(&a.title))))
                .map(|a| (a.title.clone(), a.tracks.len()))
                .collect();
            let first = choices.first().map(|c| c.0.clone()).unwrap_or_default();
            let k = idx.len().to_string();
            self.ask_name_choosing(
                &fill(texts.many_title, &[("count", k.clone())]),
                &fill(texts.many_prompt, &[("count", k)]),
                &first,
                NameAction::MergeGroups("albums", keys),
                choices,
            );
        }
    }

    /// Artists or album artists renamed or merged into `text`: the songs whose artist or
    /// album artist names one of them, each with its new fields, asked about first.
    pub fn retag_artists(&mut self, kind: &'static str, names: &[String], text: &str, merge: bool) -> Result<(), String> {
        let new = realhires::tagedit::check_group_name(kind, text).map_err(|e| realhires::i18n::tr_text(&e.0))?;
        let mut from: Vec<String> =
            names.iter().filter_map(|n| self.lib.find_group(kind, n)).map(|g| self.lib.groups(kind)[g].name.clone()).collect();
        // 2.62: joining an artist only the app calls so: that name is written for their songs too
        if samename::tag_name(&new).is_some() && !from.iter().any(|f| samename::name_key(f) == samename::name_key(&new)) {
            from.push(new.clone());
        }
        let items: Vec<(String, Vec<(String, String)>)> = self
            .lib
            .tracks
            .iter()
            .filter_map(|t| {
                // 2.42: an album hidden from the artist's page is by another artist of that name
                // 2.62: of two artists with one name only the songs of the one renamed
                let from = samename::in_tags(&self.not_hidden_from(t, &from), t);
                let c = musiclib::artist_changes(t, &from, &new, &self.lib.known);
                (!c.is_empty()).then(|| (t.path.clone(), c))
            })
            .collect();
        let texts = rename_texts(kind);
        if items.is_empty() {
            return Err(i18n::fill(i18n::tr(texts.same), &[("new", new.clone())]));
        }
        let n = plural(items.len(), "song");
        let old = from.first().cloned().unwrap_or_default();
        let m = merge_texts(kind);
        let (title, what) = if merge && from.len() > 1 {
            (
                i18n::tr(m.title).to_string(),
                fill(m.ask_many, &[("count", from.len().to_string()), ("listed", listed(&from)), ("target", new.clone()), ("n", n)]),
            )
        } else if merge {
            (i18n::tr(m.title).to_string(), fill(m.ask_one, &[("name", tr_name(&old).to_string()), ("target", new.clone()), ("n", n)]))
        } else if old == unknown_name(kind) {
            (i18n::tr(texts.title).to_string(), i18n::fill(i18n::tr(texts.ask_unknown), &[("n", n), ("new", new.clone())]))
        } else {
            (i18n::tr(texts.title).to_string(), i18n::fill(i18n::tr(texts.ask), &[("name", old), ("new", new.clone()), ("n", n)]))
        };
        self.confirm = Some(ConfirmAction::RetagItems {
            title,
            text: with_note(&what),
            kind,
            from,
            name: new.clone(),
            follow: new,
            items,
            renumbered: None,
        });
        Ok(())
    }

    /// Albums (by their keys) renamed or merged into one named `text`: by the artist of the
    /// album of that name among them (else among the others, else the biggest of them).
    pub fn retag_albums(&mut self, keys: &[String], text: &str, merge: bool) -> Result<(), String> {
        let name = realhires::tagedit::check_group_name("albums", text).map_err(|e| realhires::i18n::tr_text(&e.0))?;
        let mut idx = self.albums_of(keys);
        if idx.is_empty() {
            return Err(String::new());
        }
        let same = |a: &Album| casefold(strip(&a.title)) == casefold(strip(&name));
        let target = if merge {
            let mut by_size = idx.clone();
            by_size.sort_by_key(|&i| std::cmp::Reverse(self.lib.albums[i].tracks.len()));
            by_size
                .iter()
                .copied()
                .find(|&i| same(&self.lib.albums[i]))
                .or_else(|| (0..self.lib.albums.len()).find(|&i| same(&self.lib.albums[i])))
                .or(by_size.first().copied())
        } else {
            idx.first().copied()
        };
        let Some(target) = target else { return Err(String::new()) };
        let artist = self.lib.albums[target].artist.clone();
        if merge && !idx.contains(&target) && same(&self.lib.albums[target]) {
            // merged into another album: its songs join (they keep their names), in the library's order
            idx.push(target);
            idx.sort_unstable();
        }
        let set: Vec<&Album> = idx.iter().map(|&i| &self.lib.albums[i]).collect();
        let items = musiclib::merged_album_changes(&set, &name, &artist, false);
        let renumbered = (merge && set.len() > 1 && musiclib::albums_clash(&set))
            .then(|| (true, musiclib::merged_album_changes(&set, &name, &artist, true)));
        let texts = rename_texts("albums");
        if items.is_empty() && renumbered.is_none() {
            return Err(i18n::fill(i18n::tr(texts.same), &[("new", name.clone())]));
        }
        let from: Vec<String> = keys.to_vec();
        let titles: Vec<String> = self.albums_of(keys).iter().map(|&i| self.lib.albums[i].title.clone()).collect();
        let n = plural(items.len().max(1), "song");
        let m = merge_texts("albums");
        let (title, what) = if merge && titles.len() > 1 {
            (
                i18n::tr(m.title).to_string(),
                fill(
                    m.ask_many,
                    &[
                        ("count", titles.len().to_string()),
                        ("listed", listed(&titles)),
                        ("target", name.clone()),
                        ("artist", tr_name(&artist).to_string()),
                        ("n", n),
                    ],
                ),
            )
        } else if merge {
            (
                i18n::tr(m.title).to_string(),
                fill(
                    m.ask_one,
                    &[
                        ("name", tr_name(&titles[0]).to_string()),
                        ("target", name.clone()),
                        ("artist", tr_name(&artist).to_string()),
                        ("n", n),
                    ],
                ),
            )
        } else {
            (
                i18n::tr(texts.title).to_string(),
                i18n::fill(i18n::tr(texts.ask), &[("name", tr_name(&titles[0]).to_string()), ("new", name.clone()), ("n", n)]),
            )
        };
        self.confirm = Some(ConfirmAction::RetagItems {
            title,
            text: with_note(&what),
            kind: "albums",
            from,
            follow: album_key_of(&name, &artist),
            name,
            items,
            renumbered,
        });
        Ok(())
    }

    /// The answer to `RetagItems`: the files are written in a thread (`RenameJob`), and the
    /// page of a renamed artist or album follows it.
    pub fn retag_items_confirmed(&mut self, action: ConfirmAction) {
        let ConfirmAction::RetagItems { title, kind, from, name, follow, items, renumbered, .. } = action else { return };
        if self.tag_job.as_ref().is_some_and(|j| !j.done()) {
            return;
        }
        let items = match renumbered {
            Some((true, list)) => list,
            _ => items,
        };
        let named = |n: &str| from.iter().any(|f| casefold(f.trim()) == casefold(n.trim()));
        match &self.page {
            Page::Album(k) if kind == "albums" && from.iter().any(|f| f == k) => self.page = Page::Album(follow.clone()),
            Page::Group(k, n) if matches!(*k, "artists" | "album_artists") && kind != "albums" && named(n) => {
                self.page = Page::Group(k, follow.clone());
            }
            _ => {}
        }
        if matches!(kind, "artists" | "album_artists") {
            // 2.42: what was hidden from the old name's page is all that is left on it
            let hidden = from.iter().filter(|n| self.state.show_albums_of(n)).count();
            if hidden > 0 {
                self.save_state();
            }
            self.same_names_written(&from); // 2.62
        }
        self.done_selecting();
        let cfg = self.scanner.cfg.clone();
        self.tag_job = Some(crate::editinfo::RenameJob::with_items(&self.ctx, title, kind, items, name, cfg));
    }

    /// The checkbox of `RetagItems` when the merged albums' track numbers clash.
    pub fn renumber_checkbox(ui: &mut Ui, on: &mut bool) {
        ui.add_space(8.0);
        ui.checkbox(on, tr!("Number the discs 1, 2, … in the albums' order (their track numbers clash)"));
    }

    /// The title row of a page whose cards can be chosen (2.3's Genres page, 2.6 1o's other
    /// pages): the title, the count (or "3 of 40"), the hints, and at the right the page's
    /// search box with Select, or Done, Rename…, Merge… and "N selected".
    pub fn select_head(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, title: &str, sub: String, n: usize) {
        use crate::look;
        use crate::pages::pill_button;
        use egui::{Align, Layout, RichText};
        let texts = merge_texts(kind);
        // (Years: only the title and the search box)
        let multi = SELECT_KINDS.contains(&kind);
        let selected = if multi { self.group_selected.len() } else { 0 };
        let selecting = multi && (self.group_select_mode || selected > 0);
        // the title and its lines wrap beside the title row's buttons (as wide as they were
        // drawn last frame), so "N selected" never runs into them at 1024 px (2.5)
        if crate::phone::is_phone(ui.ctx()) {
            self.select_head_phone(ui, pal, kind, title, sub, n);
            return;
        }
        let buttons_id = egui::Id::unique(("group-head-buttons", kind));
        let buttons_w: f32 = ui.ctx().data(|d| d.get_temp(buttons_id)).unwrap_or(0.0);
        let narrow = ui.available_width() < PICTURES_ROOM;
        let pictures = n > 0 && crate::webinfo::has_pictures(kind);
        ui.horizontal(|ui| {
            let left_w = (ui.available_width() - buttons_w - 16.0).max(200.0);
            ui.vertical(|ui| {
                ui.set_max_width(left_w);
                ui.label(RichText::new(title).font(look::title(28.0)).color(pal.text));
                let mut sub = sub;
                if multi && n > 0 {
                    sub += " · ";
                    sub += &if self.group_select_mode {
                        i18n::tr(texts.click).to_string()
                    } else {
                        fill(texts.press, &[("mod", crate::player::MOD_NAME.to_string())])
                    };
                }
                ui.label(RichText::new(sub).color(pal.secondary));
                if multi && n > 1 {
                    // 2.5: a card dragged onto another merges them (`genredrag.rs`)
                    ui.label(RichText::new(i18n::tr(texts.drag)).color(pal.secondary));
                }
            });
            let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // 2.6 (1ac): the page's search box at the right, its buttons before it
                let box_w = crate::pagesearch::BOX_W - if narrow && pictures { PICTURES_SEARCH } else { 0.0 };
                self.page_search_box_of(ui, pal, box_w);
                ui.add_space(8.0);
                if selecting {
                    if pill_button(ui, pal, None, tr!("Done"), true, true).clicked() {
                        self.done_selecting();
                    }
                    if pill_button(ui, pal, None, tr!("Rename…"), false, selected == 1).clicked() {
                        self.rename_selected();
                    }
                    if pill_button(ui, pal, None, tr!("Merge…"), false, selected >= 2).clicked() {
                        self.merge_selected();
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr!("{n} selected", n = selected)).color(pal.secondary));
                } else if multi && n > 0 && pill_button(ui, pal, Some(crate::icons::Icon::Check), tr!("Select"), false, true).clicked() {
                    self.group_select_mode = true;
                }
                // 2.35: Sort beside Select on Albums and Artists (`cardorder235.rs`); 2.61: on
                // Composers too, and what the pictures of the artists and composers show (a narrow
                // row has no room for them beside the buttons of the cards selected)
                if n > 0 && !(selecting && narrow) {
                    self.card_sort_button(ui, pal, kind);
                    if pictures {
                        self.page_picture_button(ui, pal, kind, selecting || narrow);
                    }
                }
                ui.min_rect().width()
            });
            ui.ctx().data_mut(|d| d.insert_temp(buttons_id, right.inner));
        });
        ui.add_space(12.0);
    }

    /// `select_head()` on a phone (issue #13 item 9; the user's asks of 2026-12-13: "There's so
    /// much clutter", "No dragging, selecting then merge", and the approved drawer pages): the
    /// title with a search icon at its right, which opens the page's filter box under it (and
    /// closes and empties it again), the count, and while cards are chosen a bar of Done,
    /// Rename…, Merge…, "N selected" and ⋮ (the chosen card's menu, or for several Merge… and
    /// Clear selection). No hints and no Select button: holding a card chooses it
    /// (`hold_selects()`).
    fn select_head_phone(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, title: &str, sub: String, n: usize) {
        use crate::icons::{self, Icon};
        use crate::look;
        use crate::pages::pill_button;
        use egui::{Align, Layout, RichText};
        let multi = SELECT_KINDS.contains(&kind);
        let selected = if multi { self.group_selected.len() } else { 0 };
        let selecting = multi && (self.group_select_mode || selected > 0);
        let open_id = egui::Id::new(("phone-page-search", self.page.clone()));
        let filtering = self.page_filtering();
        let mut open = filtering || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        let width = ui.available_width();
        // Android 1.18.0: what the pictures of the artists and composers show (`webinfo.rs`)
        let pictures = n > 0 && crate::webinfo::has_pictures(kind);
        ui.horizontal(|ui| {
            ui.set_min_width(width);
            // (Android 1.6.0: the Skin Head layout has the cards' Sort beside the search icon)
            let sort = self.state.layout.skinhead() && matches!(kind, "albums" | "artists" | "composers");
            let room = (width - if sort { 220.0 } else if pictures { 90.0 } else { 48.0 }).max(80.0);
            ui.scope(|ui| {
                ui.set_max_width(room);
                ui.add(egui::Label::new(RichText::new(title).font(look::title(26.0)).color(pal.text)).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = icons::button(ui, Icon::Search, 36.0, open, true, tr!("Filter"));
                self.phone.hits.push(("page_search", r.rect));
                if r.clicked() {
                    if open {
                        // closing it empties it, so the whole page shows again
                        self.page_search.texts.remove(&self.page);
                        open = false;
                    } else {
                        open = true;
                        self.page_search.focus = true;
                    }
                    ui.data_mut(|d| d.insert_temp(open_id, open));
                }
                if sort {
                    self.card_sort_button(ui, pal, kind);
                } else if pictures {
                    self.page_picture_button(ui, pal, kind, true);
                }
            });
        });
        if pictures && self.state.layout.skinhead() {
            // (beside the count: the title's row has Sort there)
            ui.horizontal(|ui| {
                ui.label(RichText::new(sub).color(pal.secondary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.page_picture_button(ui, pal, kind, true));
            });
        } else {
            ui.add(egui::Label::new(RichText::new(sub).color(pal.secondary)).wrap());
        }
        if selecting && n > 0 {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if pill_button(ui, pal, None, tr!("Done"), true, true).clicked() {
                    self.done_selecting();
                }
                if pill_button(ui, pal, None, tr!("Rename…"), false, selected == 1).clicked() {
                    self.rename_selected();
                }
                if pill_button(ui, pal, None, tr!("Merge…"), false, selected >= 2).clicked() {
                    self.merge_selected();
                }
                ui.label(RichText::new(tr!("{n} selected", n = selected)).color(pal.secondary));
                let more = icons::button(ui, Icon::More, 32.0, false, selected > 0, tr!("More"));
                self.phone.hits.push(("cards_more", more.rect));
                // APK 1.2: one chosen card's options pop out as its held card's do (the computer's
                // menu had Merge into…, Tag Tools…, Convert… and Burn to CD…, the user's report of
                // 2026-12-14); several: Merge and Clear selection, popping out the same way
                match self.group_selected.clone().as_slice() {
                    [one] => {
                        let menu = if kind == "albums" { crate::phonealbum::HeroMenu::Album(one.clone()) } else { crate::phonealbum::HeroMenu::Group(kind, one.clone()) };
                        self.phone_more_popup(&more, pal, menu, true);
                    }
                    _ => crate::popmenu::menu(&more, false, |ui| self.chosen_menu(ui, kind)),
                }
            });
        }
        if open {
            ui.add_space(6.0);
            ui.horizontal(|ui| self.page_search_box(ui, pal));
        }
        ui.add_space(10.0);
    }

    /// The menu of the cards chosen on a phone (the ⋮ of `select_head_phone()`): one card's own
    /// menu, as its right-click opens on a computer, or for several Merge… and Clear selection.
    fn chosen_menu(&mut self, ui: &mut Ui, kind: &'static str) {
        let chosen = self.group_selected.clone();
        match chosen.as_slice() {
            [] => {
                ui.close();
            }
            [one] => {
                if kind == "albums" {
                    match self.lib.albums.iter().position(|a| a.key == *one) {
                        Some(i) => self.album_menu(ui, i),
                        None => ui.close(),
                    }
                } else {
                    self.group_menu(ui, kind, one, false);
                }
            }
            many => {
                let texts = merge_texts(kind);
                if crate::popmenu::item(ui, crate::icons::Icon::Library, &fill(texts.menu_many, &[("n", many.len().to_string())]), true) {
                    self.merge_selected();
                    ui.close();
                }
                if crate::popmenu::item(ui, crate::icons::Icon::Close, tr!("Clear selection"), true) {
                    self.group_selected.clear();
                    ui.close();
                }
            }
        }
    }

    /// issue #13 item 9: on a phone, holding a card of a page whose cards are chosen chooses it
    /// (and starts choosing; holding it again leaves it out), instead of opening its menu, which
    /// the ⋮ of the bar over the cards opens there (`select_head_phone()`). True when the hold
    /// was taken.
    pub fn hold_selects(&mut self, ui: &Ui, resp: &egui::Response, key: &str) -> bool {
        if !crate::phone::is_phone(ui.ctx()) || !resp.long_touched() {
            return false;
        }
        self.group_select_mode = true;
        if self.group_selected.iter().any(|s| s == key) {
            self.group_selected.retain(|s| s != key);
        } else {
            self.group_selected.push(key.to_string());
        }
        true
    }
}
