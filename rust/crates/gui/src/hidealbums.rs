//! 2.42 (the user's ask of 2026-12-22: "allow user to hide/remove albums from artist
//! discography since same artist may have the same name but credited a song they haven't worked
//! on"): two artists can share a name, so an artist's page can list albums by the other one.
//!
//! **Hide from This Artist's Page** in the menu of an album on an artist's (album artist's)
//! page takes it off that page only: the album stays in the library, on its own page, on
//! Albums, in the search and on every other artist's page, and no file is changed.  Its songs
//! are not the artist's any more either: not in the page's counts, Play and Shuffle, not on
//! the artist's card, and neither its cover nor its title finds the artist's picture
//! (`webinfo.rs`).  Under the page's counts **Show N hidden albums** lists them after the
//! others, greyed out, whose menu has **Show on This Artist's Page**.
//!
//! The choices are kept in player.json by the artist's name and the album's key
//! (`PlayerState::hidden_albums`), so they outlast renamed and moved files, and follow an album
//! whose name or album artist is changed (`hidden_albums_follow()`).  `LibView::hiding()`
//! applies them to every library read, so no page has to ask.

use egui::{vec2, Color32, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::musiclib::Track;
use realhires::playerstate::{artist_name_key, HiddenAlbums};
use realhires::{n_, tr};

use crate::look::{self, Palette};
use crate::player::{LibView, Page, Player};

/// The pages an album can be hidden from.
const KINDS: [&str; 2] = ["artists", "album_artists"];

impl LibView {
    /// This library without the albums hidden from their artists' pages (and without their
    /// songs) in the artists' and album artists' groups.
    pub fn hiding(mut self, hidden: &HiddenAlbums) -> LibView {
        if hidden.is_empty() {
            return self;
        }
        for kind in KINDS {
            let mut per = self.group_albums.remove(kind).unwrap_or_default();
            let mut groups = std::mem::take(if kind == "artists" { &mut self.artists } else { &mut self.album_artists });
            let mut away = vec![vec![]; groups.len()];
            for (i, g) in groups.iter_mut().enumerate() {
                let Some(keys) = hidden.get(&artist_name_key(&g.name)) else { continue };
                let (off, on): (Vec<usize>, Vec<usize>) = per[i].iter().partition(|a| keys.contains(&self.albums[**a].key));
                if off.is_empty() {
                    continue;
                }
                g.tracks.retain(|t| !keys.contains(&t.song().album_key()));
                per[i] = on;
                away[i] = off;
            }
            if kind == "artists" {
                self.artists = groups;
            } else {
                self.album_artists = groups;
            }
            self.group_albums.insert(kind, per);
            self.hidden_albums.insert(kind, away);
        }
        self
    }

    /// The albums hidden from the page of group `i` of `kind`.
    fn hidden_of(&self, kind: &str, i: usize) -> &[usize] {
        self.hidden_albums.get(kind).and_then(|v| v.get(i)).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// A hidden album's cover while its artist's page shows it: greyed out, with the word on it.
pub fn paint_hidden(ui: &Ui, cover: Rect, pal: &Palette) {
    let p = ui.painter();
    p.rect_filled(cover, CornerRadius::same(8), pal.bg.gamma_multiply(0.65));
    let g = p.layout_no_wrap(tr!("Hidden").to_string(), look::title(12.0), Color32::WHITE);
    let pill = Rect::from_center_size(cover.center(), g.size() + vec2(20.0, 10.0));
    p.rect_filled(pill, CornerRadius::same(12), Color32::from_black_alpha(170));
    p.galley(pill.center() - g.size() / 2.0, g, Color32::WHITE);
}

impl Player {
    /// The artist whose page is shown, if one is.
    fn artist_page_name(&self) -> Option<(&'static str, &str)> {
        match &self.page {
            Page::Group(kind, name) if KINDS.contains(kind) => Some((*kind, name.as_str())),
            _ => None,
        }
    }

    /// Whether the album of this key is hidden from the artist's page that is shown.
    pub fn album_hidden_here(&self, key: &str) -> bool {
        self.artist_page_name().is_some_and(|(_, name)| self.state.is_album_hidden(name, key))
    }

    /// What an album's menu offers on an artist's page: the artist, and whether the album is
    /// hidden there now; None elsewhere, and for an album that is not the artist's.
    pub fn hide_album_offer(&self, album: usize) -> Option<(String, bool)> {
        let (kind, name) = self.artist_page_name()?;
        let i = self.lib.find_group(kind, name)?;
        if self.lib.hidden_of(kind, i).contains(&album) {
            return Some((name.to_string(), true));
        }
        let shown = self.lib.group_albums.get(kind).and_then(|v| v.get(i)).is_some_and(|v| v.contains(&album));
        shown.then(|| (name.to_string(), false))
    }

    /// **Hide from This Artist's Page** / **Show on This Artist's Page** in an album's menu.
    pub fn hide_album_entry(&mut self, ui: &mut Ui, album: usize) {
        let Some((artist, hidden)) = self.hide_album_offer(album) else { return };
        let key = self.lib.albums[album].key.clone();
        let label = if hidden { tr!("Show on This Artist's Page") } else { tr!("Hide from This Artist's Page") };
        let tip = tr!("The album stays in your library, and its files are not changed.");
        if ui.button(label).on_hover_text(tip).clicked() {
            self.set_album_hidden(&artist, &key, !hidden);
            ui.close();
        }
    }

    /// Hide an album from an artist's page, or show it there again; saved at once.
    pub fn set_album_hidden(&mut self, artist: &str, key: &str, on: bool) {
        let before = self.titles_of(artist);
        if !self.state.set_album_hidden(artist, key, on) {
            return;
        }
        self.save_state();
        self.regroup_library();
        let after = self.titles_of(artist);
        self.artist_again(artist, &before, &after);
    }

    /// The titles that find the artist's photo and description.
    pub(crate) fn titles_of(&self, artist: &str) -> Vec<String> {
        let of = |kind: &str| self.lib.find_group(kind, artist).and_then(|i| self.lib.group_albums.get(kind)?.get(i));
        KINDS.iter().find_map(|k| of(k)).map(|albums| self.artist_titles(artist, albums)).unwrap_or_default()
    }

    /// The artists of `names` whose page this song's album is not hidden from.
    pub fn not_hidden_from(&self, t: &Track, names: &[String]) -> Vec<String> {
        if self.state.hidden_albums.is_empty() {
            return names.to_vec();
        }
        let key = t.song().album_key();
        names.iter().filter(|n| !self.state.is_album_hidden(n, &key)).cloned().collect()
    }

    /// The hidden albums the page of artist `i` lists after the others: all while they are
    /// shown, else none.
    pub fn hidden_albums_shown(&self, kind: &str, i: usize) -> Vec<usize> {
        let name = &self.lib.groups(kind)[i].name;
        if self.hidden_shown.is_empty() || self.hidden_shown != artist_name_key(name) {
            return vec![];
        }
        self.lib.hidden_of(kind, i).to_vec()
    }

    /// **Show N hidden albums** / **Stop showing hidden albums**, a link on the page of an
    /// artist with hidden albums.
    pub fn hidden_albums_link(&mut self, ui: &mut Ui, pal: &Palette, kind: &str, name: &str) {
        let n = self.lib.find_group(kind, name).map_or(0, |i| self.lib.hidden_of(kind, i).len());
        if n == 0 {
            return;
        }
        let key = artist_name_key(name);
        let shown = self.hidden_shown == key;
        let text = if shown {
            tr!("Stop showing hidden albums").to_string()
        } else {
            crate::player::count(n, n_!("Show 1 hidden album"), n_!("Show {n} hidden albums"))
        };
        let r = ui.add(egui::Label::new(RichText::new(text).color(pal.accent)).sense(Sense::click()));
        if r.hovered() {
            crate::pages::link_hover(ui, ui.painter(), r.rect, pal.accent);
        }
        if r.clicked() {
            self.hidden_shown = if shown { String::new() } else { key };
        }
    }

    /// The albums of `keys` that have another key in the library just read (`read`, not shown
    /// yet) because their name or album artist was changed: (the key before, the key now).
    pub(crate) fn albums_renamed<'a>(&self, read: &LibView, keys: impl Iterator<Item = &'a String>) -> Vec<(String, String)> {
        let mut keys: Vec<&String> = keys.collect();
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter()
            .filter(|k| !read.album_index.contains_key(*k))
            .filter_map(|k| {
                let old = &self.lib.albums[*self.lib.album_index.get(k)?];
                let new = old.tracks.iter().find_map(|t| read.album_of(&t.path))?;
                (!self.lib.album_index.contains_key(&new.key)).then(|| (k.clone(), new.key.clone()))
            })
            .collect()
    }

    /// The library was read again (`read`, not shown yet): a hidden album whose name or album
    /// artist was changed is another album now, and stays hidden where it was.  Songs that
    /// joined an album the library had already are left to that album.
    pub(crate) fn hidden_albums_follow(&mut self, read: &LibView) {
        let moved = self.albums_renamed(read, self.state.hidden_albums.values().flatten());
        let changed = moved.iter().filter(|(old, new)| self.state.hidden_album_renamed(old, new)).count();
        if changed > 0 {
            self.save_state();
        }
    }
}

#[cfg(test)]
mod tests {
    //! Two artists named Nova: "Tides" is by the other one, and "Rooms" is a compilation with
    //! one song credited to a Nova.
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui::PointerButton;
    use realhires::{playerstate, settings::Settings};

    use super::*;
    use crate::pins210::{click_with, isolate, last, order, run, settle};

    /// (title, artist, album, album artist, year)
    const SONGS: [(&str, &str, &str, &str, &str); 6] = [
        ("Amber", "Nova", "Echo", "Nova", "2001"),
        ("Birch", "Nova", "Echo", "Nova", "2001"),
        ("Coast", "Nova", "Tides", "Nova", "2020"),
        ("Delta", "Nova", "Tides", "Nova", "2020"),
        ("Ember", "Nova", "Rooms", "Various", "2010"),
        ("Fjord", "Mira", "Rooms", "Various", "2010"),
    ];
    const ALBUMS: [&str; 3] = ["Echo", "Rooms", "Tides"];

    fn song(dir: &Path, n: usize, (title, artist, album, album_artist, year): (&str, &str, &str, &str, &str)) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
        let meta = [
            format!("title={title}"),
            format!("artist={artist}"),
            format!("album={album}"),
            format!("album_artist={album_artist}"),
            format!("date={year}"),
            format!("track={}", n + 1),
        ];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    fn library(ctx: &egui::Context, p: &mut Player, what: &str) {
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The entries of the menu a right-click on `text` opens; `entry` is clicked if given.
    fn menu_of(ctx: &egui::Context, p: &mut Player, text: &str, entry: Option<&str>) -> Vec<String> {
        let d = settle(ctx, p);
        let at = last(&d, text).center();
        click_with(ctx, p, at, PointerButton::Secondary);
        for _ in 0..3 {
            run(ctx, p, vec![]);
        }
        let nodes = run(ctx, p, vec![]).nodes;
        match entry {
            Some(e) => {
                let r = nodes.iter().find(|(l, _)| l == e).unwrap_or_else(|| panic!("no {e:?} in the menu of {text:?}")).1;
                click_with(ctx, p, r.center(), PointerButton::Primary);
            }
            None => run_escape(ctx, p),
        }
        settle(ctx, p);
        nodes.into_iter().map(|n| n.0).collect()
    }

    fn run_escape(ctx: &egui::Context, p: &mut Player) {
        for pressed in [true, false] {
            let key = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
            run(ctx, p, vec![key]);
        }
    }

    fn key(p: &Player, title: &str) -> String {
        p.lib.albums.iter().find(|a| a.title == title).unwrap().key.clone()
    }

    fn click(ctx: &egui::Context, p: &mut Player, text: &str) {
        let d = settle(ctx, p);
        click_with(ctx, p, last(&d, text).center(), PointerButton::Primary);
        settle(ctx, p);
    }

    #[test]
    fn hide_albums_242_from_an_artists_page() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-hidealbums242-{}", std::process::id()));
        isolate(&tmp);
        let music = tmp.join("Music");
        let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        cfg.theme = "Light".into();
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        library(&ctx, &mut p, "the library");
        const HIDE: &str = "Hide from This Artist's Page";
        const SHOW: &str = "Show on This Artist's Page";

        // ---- elsewhere an album's menu does not offer it
        p.go(Page::Albums);
        assert!(!menu_of(&ctx, &mut p, "Tides", None).iter().any(|l| l == HIDE || l == SHOW));

        // ---- the other Nova's album and the credited song leave the artist's page
        p.go(Page::Group("artists", "Nova".into()));
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ALBUMS);
        last(&d, "Artist · 3 albums, 5 songs");
        assert!(!d.texts.iter().any(|(s, _)| s.contains("hidden album")));
        assert!(menu_of(&ctx, &mut p, "Tides", Some(HIDE)).iter().any(|l| l == HIDE));
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ["Echo", "Rooms"]);
        last(&d, "Artist · 2 albums, 3 songs");
        last(&d, "Show 1 hidden album");
        menu_of(&ctx, &mut p, "Rooms", Some(HIDE));
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ["Echo"]);
        last(&d, "Artist · 1 album, 2 songs");
        last(&d, "Show 2 hidden albums");
        let (tides, rooms) = (key(&p, "Tides"), key(&p, "Rooms"));
        let mut both = vec![tides.clone(), rooms.clone()];
        both.sort();
        assert_eq!(playerstate::load(None).hidden_albums.get("nova"), Some(&both), "saved at once");

        // the picture is the latest album left
        let i = p.lib.find_group("artists", "Nova").unwrap();
        let left = p.lib.group_albums["artists"][i].clone();
        assert_eq!(p.latest_album(&left).map(|a| p.lib.albums[a].title.clone()).as_deref(), Some("Echo"));

        // ---- everywhere else nothing changed: Albums, the other artist, the library's songs
        assert_eq!((p.lib.albums.len(), p.lib.tracks.len()), (3, 6));
        p.go(Page::Albums);
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ALBUMS);
        p.go(Page::Group("artists", "Mira".into()));
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Rooms"]);
        // the album artist of that name is the same artist
        p.go(Page::Group("album_artists", "Nova".into()));
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Echo"]);

        // ---- renaming the artist leaves the other Nova's files alone
        p.retag_artists("artists", &["Nova".into()], "Nova (UK)", false).unwrap();
        match p.confirm.take() {
            Some(crate::player::ConfirmAction::RetagItems { items, .. }) => {
                let mut paths: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
                paths.sort_unstable();
                assert_eq!(paths, [files[0].as_str(), files[1].as_str()]);
            }
            _ => panic!("no question"),
        }

        // ---- the hidden ones shown after the others, and one shown on the page again
        p.go(Page::Group("artists", "Nova".into()));
        click(&ctx, &mut p, "Show 2 hidden albums");
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ALBUMS);
        assert_eq!(d.texts.iter().filter(|(s, _)| s == "Hidden").count(), 2);
        last(&d, "Artist · 1 album, 2 songs");
        assert!(menu_of(&ctx, &mut p, "Rooms", Some(SHOW)).iter().all(|l| l != HIDE));
        last(&settle(&ctx, &mut p), "Artist · 2 albums, 3 songs");
        click(&ctx, &mut p, "Stop showing hidden albums");
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ["Echo", "Rooms"]);
        last(&d, "Show 1 hidden album");

        // ---- a hidden album keeps hidden under a new name and after its files moved
        let mut tracks = p.lib.tracks.clone();
        for t in tracks.iter_mut().filter(|t| t.album == "Tides") {
            t.album = "Tides (Deluxe)".into();
        }
        p.hidden_albums_follow(&LibView::new(tracks));
        assert!(p.state.is_album_hidden("Nova", &tides.replace("tides", "tides (deluxe)")) && !p.state.is_album_hidden("Nova", &tides));
        p.state.hidden_album_renamed(&tides.replace("tides", "tides (deluxe)"), &tides);
        p.save_state();
        drop(p);
        std::fs::rename(music.join("Tides"), music.join("Elsewhere")).unwrap();
        let mut p = Player::new(&ctx, cfg, vec![]);
        library(&ctx, &mut p, "the library again");
        assert!(p.lib.tracks.iter().any(|t| t.path.contains("Elsewhere")), "the moved files were read");
        p.go(Page::Group("artists", "Nova".into()));
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Echo", "Rooms"]);

        // ---- every album hidden: the page says so and brings them back
        for k in [key(&p, "Echo"), rooms] {
            p.set_album_hidden("Nova", &k, true);
        }
        last(&settle(&ctx, &mut p), "Every album is hidden from this page.");
        p.go(Page::Artists);
        last(&settle(&ctx, &mut p), "0 albums · 0 songs");
        p.go(Page::Group("artists", "Nova".into()));
        click(&ctx, &mut p, "Show 3 hidden albums");
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ALBUMS);

        // ---- Play plays only what is left (last, since the player bar then names the album)
        let echo = key(&p, "Echo");
        p.set_album_hidden("Nova", &echo, false);
        click(&ctx, &mut p, "Play");
        assert_eq!(p.queue.as_ref().unwrap().context.len(), 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
