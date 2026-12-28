//! 2.62 (the user's ask of 2026-12-27, "Same name but different artist, how to fix?", and the
//! "Yes please" to a "different artist with the same name" option): an album on an artist's page
//! that is by another artist of that name goes to a page of its own artist, and no tag changes.
//!
//! **Different Artist with the Same Name…** in the menu of an album on an artist's (album
//! artist's) page asks what the app shall call the other one ("Eve (2)" is filled in, or the one
//! an album was given to before).  The album leaves this artist's page for theirs
//! (`realhires::samename`).  On their page the same menu has **Same Artist as “Eve”**, which
//! takes the album back, their **Rename…** changes only what the app calls them, and merging them
//! with the first artist makes the two one again.  Merging them into an artist of another name,
//! and renaming the first one, write the tags of their own songs only (`renaming.rs`).
//!
//! The choices follow an album whose name or album artist is changed (`same_names_follow()`), as
//! the hidden albums of 2.42 do.

use egui::Ui;
use realhires::i18n::{tr_name, tr_text};
use realhires::musiclib::{self, Album, Track};
use realhires::samename::{self, name_key};
use realhires::tr;

use crate::player::{unknown_name, LibView, NameAction, Page, Player};

/// The groupings whose names are artists' names.
const KINDS: [&str; 3] = ["artists", "album_artists", "composers"];

/// The name a song or an album shows for an artist: the one in its tags, although the app calls
/// the artist by another.
pub fn shown_name(artist: &str) -> String {
    samename::tag_name(artist).unwrap_or_else(|| tr_name(artist).to_string())
}

impl LibView {
    /// The artists of a song's artist field as its tags have them (`musiclib::split_artists()`),
    /// each with the name of its page, which two artists with the same name do not share.
    pub fn artist_pages_of(&self, t: &Track) -> Vec<(String, String)> {
        let field = t.display_artist();
        let names = musiclib::split_artists(&field, &self.known);
        let names = if names.is_empty() { vec![field] } else { names };
        let pages = samename::page_names(names.clone(), t);
        names.into_iter().zip(pages).collect()
    }

    /// The artists of an album's artist field, by the names of their pages.
    pub fn artists_of_album(&self, a: &Album) -> Vec<String> {
        let names = musiclib::split_artists(&a.artist, &self.known);
        let names = if names.is_empty() { vec![a.artist.clone()] } else { names };
        names.into_iter().map(|n| samename::page_name(&n, || a.key.clone())).collect()
    }
}

impl Player {
    /// What an album's menu offers on an artist's page: the artist, and the name in the tags when
    /// the app calls the artist by another.
    pub(crate) fn same_name_offer(&self, album: usize) -> Option<(String, Option<String>)> {
        let (artist, _) = self.hide_album_offer(album)?;
        (artist != unknown_name("artists")).then(|| (artist.clone(), samename::tag_name(&artist)))
    }

    /// **Same Artist as “Eve”** (on the page of another Eve) and **Different Artist with the Same
    /// Name…** in an album's menu.
    pub(crate) fn same_name_entries(&mut self, ui: &mut Ui, album: usize) {
        let Some((artist, tag)) = self.same_name_offer(album) else { return };
        let tip = tr!("The album stays in your library, and its files are not changed.");
        if let Some(tag) = tag {
            if ui.button(tr!("Same Artist as “{name}”", name = tag)).on_hover_text(tip).clicked() {
                let key = self.lib.albums[album].key.clone();
                self.give_album(&tag, &tag, &key);
                ui.close();
            }
        }
        if ui.button(tr!("Different Artist with the Same Name…")).on_hover_text(tip).clicked() {
            self.ask_same_name(&artist, album);
            ui.close();
        }
    }

    /// Asks what the app shall call the artist of this album, who only shares the name of
    /// `artist`, whose page is shown.
    pub(crate) fn ask_same_name(&mut self, artist: &str, album: usize) {
        let tag = samename::tag_name(artist).unwrap_or_else(|| artist.to_string());
        let (key, title) = (self.lib.albums[album].key.clone(), self.lib.albums[album].title.clone());
        let songs = |p: &Player, name: &str| {
            KINDS.iter().find_map(|k| p.lib.find_group(k, name).map(|i| p.lib.groups(k)[i].tracks.len())).unwrap_or(0)
        };
        let others: Vec<(String, usize)> = self
            .state
            .same_names_of(&tag)
            .into_iter()
            .filter(|n| name_key(n) != name_key(artist))
            .map(|n| (n.clone(), songs(self, &n)))
            .collect();
        let first = match others.first() {
            Some((name, _)) => name.clone(),
            None => self.state.free_same_name(&tag, |n| self.has_artist(n)),
        };
        let prompt = tr!(
            "“{album}” is by another artist named “{name}”. What should the app call them? The files keep the name “{name}”.",
            album = tr_name(&title),
            name = tag
        );
        let action = NameAction::SameName { artist: artist.to_string(), album: key };
        self.ask_name_choosing(tr!("Different artist with the same name"), &prompt, &first, action, others);
    }

    /// Whether an artist, album artist or composer of the library has this name.
    fn has_artist(&self, name: &str) -> bool {
        KINDS.iter().any(|k| self.lib.find_group(k, name).is_some())
    }

    /// The answer to `ask_same_name()`; Err keeps the question open.
    pub(crate) fn same_name_given(&mut self, artist: &str, album: &str, text: &str) -> Result<(), String> {
        let name = realhires::tagedit::check_group_name("artists", text).map_err(|e| tr_text(&e.0))?;
        let tag = samename::tag_name(artist).unwrap_or_else(|| artist.to_string());
        if name_key(&name) == name_key(artist) {
            return Err(tr!("Give the other artist a name other than “{name}”.", name = artist));
        }
        self.free_for(&name, &tag)?;
        self.give_album(&tag, &name, album);
        let title = self.lib.album_index.get(album).map(|i| tr_name(&self.lib.albums[*i].title).to_string()).unwrap_or_default();
        self.show_note(tr!("“{album}” is on the page of “{artist}” now.", album = title, artist = name), String::new());
        Ok(())
    }

    /// Err when `name` is the name of an artist who is not called `tag` in the tags.
    fn free_for(&self, name: &str, tag: &str) -> Result<(), String> {
        let theirs = match self.state.same_name(name) {
            Some(s) => name_key(&s.artist) != name_key(tag),
            None => name_key(name) != name_key(tag) && self.has_artist(name),
        };
        if theirs { Err(tr!("Your library already has an artist named “{name}”.", name = name)) } else { Ok(()) }
    }

    /// The `tag` of this album's tags is the artist the app calls `name` from now on (`tag`
    /// itself: the first one again); saved at once.
    pub(crate) fn give_album(&mut self, tag: &str, name: &str, album: &str) {
        self.give_albums(tag, name, &[album.to_string()]);
    }

    fn give_albums(&mut self, tag: &str, name: &str, albums: &[String]) {
        let mut artists: Vec<String> = albums.iter().map(|a| samename::page_name(tag, || a.clone())).collect();
        artists.push(name.to_string());
        artists.sort();
        artists.dedup();
        let before: Vec<Vec<String>> = artists.iter().map(|a| self.titles_of(a)).collect();
        for album in albums {
            let from = samename::page_name(tag, || album.clone());
            if self.state.set_same_name(tag, name, album) {
                self.state.set_album_hidden(&from, album, false); // it is not on that page any more
            }
        }
        self.same_names_changed();
        // the photo and the description found through the albums before may be the other one's
        for (artist, before) in artists.iter().zip(before) {
            let after = self.titles_of(artist);
            if !after.is_empty() {
                self.artist_again(artist, &before, &after);
            }
        }
        // the page of an artist without an album left is the one their albums went to
        let name = name.to_string();
        self.pages_follow(|p, k, n| p.lib.find_group(k, n).is_none() && artists.iter().any(|a| name_key(a) == name_key(n)), &name);
    }

    /// The artists that share a name changed: they are saved, and the library grouped again.
    fn same_names_changed(&mut self) {
        samename::use_names(&self.state.same_names);
        self.save_state();
        self.regroup_library();
    }

    /// The page shown, and those Back and Forward lead to, go to the artist `to` where `gone`
    /// says so of (kind, name).
    fn pages_follow(&mut self, gone: impl Fn(&Player, &str, &str) -> bool, to: &str) {
        let moved = |p: &Player, page: &Page| match page {
            Page::Group(k, n) if KINDS.contains(k) && gone(p, k, n) => Some(Page::Group(*k, to.to_string())),
            _ => None,
        };
        if let Some(page) = moved(self, &self.page) {
            self.page = page;
        }
        for i in 0..self.back.len() {
            if let Some(page) = moved(self, &self.back[i]) {
                self.back[i] = page;
            }
        }
        for i in 0..self.forward.len() {
            if let Some(page) = moved(self, &self.forward[i]) {
                self.forward[i] = page;
            }
        }
    }

    /// Rename… and Merge… of artists that share a name, when it is only about what the app calls
    /// them: another name for one of them, or two of them one again.  None when the songs' tags
    /// have to be written (`retag_group()` goes on).
    pub(crate) fn same_names_only(&mut self, names: &[String], text: &str, merge: bool) -> Option<Result<(), String>> {
        let new = realhires::tagedit::check_group_name("artists", text).ok()?;
        let tag_of = |n: &str| samename::tag_name(n).unwrap_or_else(|| n.to_string());
        let tag = tag_of(names.first()?);
        if self.state.same_names_of(&tag).is_empty() || names.iter().any(|n| name_key(&tag_of(n)) != name_key(&tag)) {
            return None;
        }
        if name_key(&tag_of(&new)) == name_key(&tag) && (merge || samename::tag_name(&names[0]).is_some()) {
            if !merge && name_key(&new) == name_key(&names[0]) {
                return Some(self.called_now(&names[0], &new)); // (its letters only)
            }
            let albums: Vec<String> = names.iter().filter(|n| name_key(n) != name_key(&new)).flat_map(|n| self.albums_named(n)).collect();
            self.give_albums(&tag, &new, &albums);
            self.done_selecting();
            return Some(Ok(()));
        }
        if merge || samename::tag_name(&names[0]).is_none() {
            return None;
        }
        Some(self.free_for(&new, &tag).and_then(|()| self.called_now(&names[0], &new)))
    }

    /// The app calls the artist `old` `new`: with their page, their pins and colours, the albums
    /// hidden from it and the photo the user chose.
    fn called_now(&mut self, old: &str, new: &str) -> Result<(), String> {
        let photo = self.chosen_photo_path(old);
        if !self.state.rename_same_name(old, new) {
            return Err(tr!("Your library already has an artist named “{name}”.", name = new));
        }
        self.same_names_changed();
        self.chosen_photo_moved(&photo, new);
        let old = name_key(old);
        self.pages_follow(|_, _, n| name_key(n) == old, new);
        self.done_selecting();
        Ok(())
    }

    /// The keys of the albums with songs of the artist `name`, hidden ones too.
    fn albums_named(&self, name: &str) -> Vec<String> {
        if let Some(s) = self.state.same_name(name) {
            return s.albums.clone();
        }
        let of = |t: &Track| {
            let fields = [t.display_artist(), t.album_artist.clone(), t.composer.clone()];
            let known = [&self.lib.known, &self.lib.known, &self.lib.known_composers];
            fields.iter().zip(known).flat_map(|(f, k)| musiclib::split_artists(f, k)).collect::<Vec<_>>()
        };
        let named = |a: &&Album| a.tracks.iter().any(|t| samename::page_names(of(t), t).iter().any(|n| name_key(n) == name_key(name)));
        self.lib.albums.iter().filter(named).map(|a| a.key.clone()).collect()
    }

    /// The tags of these artists' songs are written with another name: the app's own names for
    /// them go.
    pub(crate) fn same_names_written(&mut self, names: &[String]) {
        let gone = names.iter().filter(|n| self.state.forget_same_name(n)).count();
        if gone > 0 {
            samename::use_names(&self.state.same_names);
            self.save_state();
        }
    }

    /// The library was read again (`read`, not shown yet): an album whose name or album artist
    /// was changed stays with the artist it was given to.  True when one was (`read` is then
    /// grouped again).
    pub(crate) fn same_names_follow(&mut self, read: &LibView) -> bool {
        let keys: Vec<String> = self.state.same_names.iter().flat_map(|s| s.albums.iter().cloned()).collect();
        let moved = self.albums_renamed(read, keys.iter());
        let changed = moved.iter().filter(|(old, new)| self.state.same_name_album_renamed(old, new)).count() > 0;
        if changed {
            samename::use_names(&self.state.same_names);
            self.save_state();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    //! Two artists named Ysa: "Tides" is by the other one, who is also featured on Doja's
    //! "Planet" (the user's case: Doja Cat's album on the page of the wrong Eve).
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui::{pos2, vec2, Event, PointerButton};
    use realhires::{playerstate, settings::Settings};

    use super::*;
    use crate::phonelibrary253 as phone;
    use crate::pins210::{click_with, isolate, last, order, run, settle, Drawn};
    use crate::player::ConfirmAction;

    /// (title, artist, album, album artist, year)
    const SONGS: [(&str, &str, &str, &str, &str); 6] = [
        ("Amber", "Ysa", "Echo", "Ysa", "2019"),
        ("Birch", "Ysa", "Echo", "Ysa", "2019"),
        ("Coast", "Ysa", "Tides", "Ysa", "2001"),
        ("Delta", "Doja; Ysa", "Planet", "Doja", "2021"),
        ("Ember", "Doja", "Planet", "Doja", "2021"),
        ("Fjord", "Mira", "Rooms", "Mira", "2010"),
    ];
    const ALBUMS: [&str; 4] = ["Echo", "Planet", "Rooms", "Tides"];
    const OTHER: &str = "Different Artist with the Same Name…";
    const SAME: &str = "Same Artist as “Ysa”";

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

    fn library(ctx: &egui::Context, p: &mut Player) {
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The entries of the menu a right-click on `text` opens; `entry` is clicked if given.
    fn menu_of(ctx: &egui::Context, p: &mut Player, text: &str, entry: Option<&str>) -> Vec<String> {
        let d = settle(ctx, p);
        click_with(ctx, p, last(&d, text).center(), PointerButton::Secondary);
        for _ in 0..3 {
            run(ctx, p, vec![]);
        }
        let nodes = run(ctx, p, vec![]).nodes;
        match entry {
            Some(e) => {
                let r = nodes.iter().find(|(l, _)| l == e).unwrap_or_else(|| panic!("no {e:?} in the menu of {text:?}")).1;
                click_with(ctx, p, r.center(), PointerButton::Primary);
            }
            None => {
                for pressed in [true, false] {
                    let key = egui::Key::Escape;
                    run(ctx, p, vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
                }
            }
        }
        settle(ctx, p);
        nodes.into_iter().map(|n| n.0).collect()
    }

    fn ok(ctx: &egui::Context, p: &mut Player) -> Drawn {
        let at = last(&settle(ctx, p), "OK").center();
        click_with(ctx, p, at, PointerButton::Primary);
        settle(ctx, p)
    }

    /// The albums on an artist's page.
    fn page(ctx: &egui::Context, p: &mut Player, kind: &'static str, name: &str) -> Vec<String> {
        assert!(p.lib.find_group(kind, name).is_some(), "no page of {name}");
        p.go(Page::Group(kind, name.into()));
        order(&settle(ctx, p), &ALBUMS)
    }

    /// The texts that a phone's window cuts short with "…".
    fn cut_short(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) if t.galley.elided => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let screen_rect = Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(phone::W, 915.0)));
        let out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| p.ui(ui));
        let mut texts = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
        out.drop_without_applying_deltas();
        texts
    }

    fn key(p: &Player, title: &str) -> String {
        p.lib.albums.iter().find(|a| a.title == title).unwrap().key.clone()
    }

    fn names(p: &Player, kind: &str) -> Vec<String> {
        p.lib.groups(kind).iter().map(|g| g.name.clone()).collect()
    }

    #[test]
    fn two_artists_with_the_same_name_262() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-samenames262-{}", std::process::id()));
        isolate(&tmp);
        let music = tmp.join("Music");
        let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
        let contents = |files: &[String]| files.iter().map(|f| std::fs::read(f).unwrap()).collect::<Vec<_>>();
        let written = contents(&files);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        cfg.theme = "Light".into();
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        library(&ctx, &mut p);

        // ---- one page for both of them, and the entry only there
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa"), ["Echo", "Planet", "Tides"]);
        p.go(Page::Albums);
        assert!(!menu_of(&ctx, &mut p, "Planet", None).iter().any(|l| l == OTHER));

        // ---- Planet is by another Ysa: the app asks what to call them
        p.go(Page::Group("artists", "Ysa".into()));
        assert!(!menu_of(&ctx, &mut p, "Planet", Some(OTHER)).iter().any(|l| l == SAME));
        let d = settle(&ctx, &mut p);
        last(&d, "“Planet” is by another artist named “Ysa”. What should the app call them? The files keep the name “Ysa”.");
        assert_eq!(p.name_dialog.as_ref().unwrap().text, "Ysa (2)");
        // (the page's own name and another artist's are refused, and the question stays)
        p.name_dialog.as_mut().unwrap().text = "ysa".into();
        last(&ok(&ctx, &mut p), "Give the other artist a name other than “Ysa”.");
        p.name_dialog.as_mut().unwrap().text = "Mira".into();
        last(&ok(&ctx, &mut p), "Your library already has an artist named “Mira”.");
        p.name_dialog.as_mut().unwrap().text = "Ysa (2)".into();
        let d = ok(&ctx, &mut p);
        assert!(p.name_dialog.is_none());
        assert_eq!(order(&d, &ALBUMS), ["Echo", "Tides"], "it left the page");
        assert_eq!(p.lcd_note.as_ref().unwrap().0, "“Planet” is on the page of “Ysa (2)” now.");
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa (2)"), ["Planet"]);
        assert_eq!(page(&ctx, &mut p, "artists", "Doja"), ["Planet"], "Doja's page is as it was");
        assert_eq!(playerstate::load(None).same_names, p.state.same_names, "saved at once");

        // ---- the next album goes to the same one: the name is there already
        p.go(Page::Group("artists", "Ysa".into()));
        menu_of(&ctx, &mut p, "Tides", Some(OTHER));
        assert_eq!(p.name_dialog.as_ref().unwrap().text, "Ysa (2)");
        ok(&ctx, &mut p);
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa"), ["Echo"]);
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa (2)"), ["Planet", "Tides"]);
        assert_eq!(page(&ctx, &mut p, "album_artists", "Ysa (2)"), ["Tides"]);
        assert_eq!(page(&ctx, &mut p, "album_artists", "Ysa"), ["Echo"]);

        // ---- songs and albums show the name in their tags, and lead to the right page
        p.go(Page::Album(key(&p, "Tides")));
        let d = settle(&ctx, &mut p);
        assert!(!d.texts.iter().any(|(s, _)| s.contains("(2)")), "{:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
        click_with(&ctx, &mut p, last(&d, "Ysa").center(), PointerButton::Primary);
        settle(&ctx, &mut p);
        assert!(p.page == Page::Group("artists", "Ysa (2)".into()), "the other one's page");
        let delta = p.lib.track(&files[3]).unwrap().clone();
        assert_eq!(p.lib.artist_pages_of(&delta), [("Doja".to_string(), "Doja".to_string()), ("Ysa".into(), "Ysa (2)".into())]);
        let link = |p: &Player, song: usize| {
            let artist = p.lib.track(&files[song]).unwrap().artist.clone();
            let spans = p.artist_spans(&artist, &artist, p.album_key_of_song(&files[song]).as_deref());
            spans.into_iter().filter_map(|s| s.2).map(|l| format!("{l:?}")).collect::<Vec<_>>()
        };
        assert!(link(&p, 3)[1].contains("Ysa (2)") && !link(&p, 0)[0].contains("(2)"), "{:?} {:?}", link(&p, 3), link(&p, 0));

        // ---- Rename… of the other one is only about what the app calls them
        p.go(Page::Group("artists", "Ysa (2)".into()));
        p.state.set_pinned("artist", "Ysa (2)", true);
        p.ask_rename_group("artists", "Ysa (2)");
        last(&settle(&ctx, &mut p), "What should the app call “Ysa (2)”? The files keep the name “Ysa”.");
        p.name_dialog.as_mut().unwrap().text = "Mira".into();
        last(&ok(&ctx, &mut p), "Your library already has an artist named “Mira”.");
        p.name_dialog.as_mut().unwrap().text = "Ysa (US)".into();
        let d = ok(&ctx, &mut p);
        assert!(p.name_dialog.is_none() && p.confirm.is_none() && p.tag_job.is_none(), "no file is written");
        assert!(p.page == Page::Group("artists", "Ysa (US)".into()), "the page follows");
        assert_eq!(order(&d, &ALBUMS), ["Planet", "Tides"]);
        assert_eq!(names(&p, "artists"), ["Doja", "Mira", "Ysa", "Ysa (US)"]);
        assert!(p.state.is_pinned("artist", "Ysa (US)") && !p.state.is_pinned("artist", "Ysa (2)"));

        // ---- renaming the first one writes only their own songs
        p.ask_rename_group("artists", "Ysa");
        p.name_dialog.as_mut().unwrap().text = "Ysa (JP)".into();
        ok(&ctx, &mut p);
        match p.confirm.take() {
            Some(ConfirmAction::RetagItems { items, .. }) => {
                let mut paths: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
                paths.sort_unstable();
                assert_eq!(paths, [files[0].as_str(), files[1].as_str()]);
            }
            _ => panic!("no question"),
        }

        // ---- an album stays theirs under a new name, and all of it after a restart
        let mut tracks = p.lib.tracks.clone();
        for t in tracks.iter_mut().filter(|t| t.album == "Tides") {
            t.album = "Tides (Deluxe)".into();
        }
        let (tides, deluxe) = (key(&p, "Tides"), key(&p, "Tides").replace("tides", "tides (deluxe)"));
        assert!(p.same_names_follow(&LibView::new(tracks)));
        assert!(p.state.same_name("Ysa (US)").unwrap().albums.contains(&deluxe));
        p.state.same_name_album_renamed(&deluxe, &tides);
        p.save_state();
        drop(p);
        realhires::samename::use_names(&[]);
        let mut p = Player::new(&ctx, cfg, vec![]);
        library(&ctx, &mut p);
        assert_eq!(names(&p, "artists"), ["Doja", "Mira", "Ysa", "Ysa (US)"]);
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa (US)"), ["Planet", "Tides"]);

        // ---- Same Artist as “Ysa” takes an album back; the last one takes the page along
        assert!(menu_of(&ctx, &mut p, "Tides", Some(SAME)).iter().any(|l| l == OTHER));
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Planet"]);
        menu_of(&ctx, &mut p, "Planet", Some(SAME));
        assert!(p.page == Page::Group("artists", "Ysa".into()));
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Echo", "Planet", "Tides"]);
        assert!(p.state.same_names.is_empty() && playerstate::load(None).same_names.is_empty());

        // ---- merging the two makes them one again, without a file written
        let tides = key(&p, "Tides");
        p.same_name_given("Ysa", &tides, "Ysa (2)").unwrap();
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa"), ["Echo", "Planet"]);
        p.retag_group("artists", &["Ysa".into(), "Ysa (2)".into()], "Ysa", true).unwrap();
        assert!(p.confirm.is_none() && p.tag_job.is_none() && p.state.same_names.is_empty());
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa"), ["Echo", "Planet", "Tides"]);
        assert!(contents(&files) == written, "no file was changed");

        // ---- an album that was hidden (2.42) is not hidden from its own artist's page
        p.set_album_hidden("Ysa", &tides, true);
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa"), ["Echo", "Planet"]);
        p.same_name_given("Ysa", &tides, "Ysa (2)").unwrap();
        assert!(!p.state.is_album_hidden("Ysa", &tides) && !p.state.is_album_hidden("Ysa (2)", &tides));
        assert_eq!(page(&ctx, &mut p, "artists", "Ysa (2)"), ["Tides"]);

        // ---- on a phone the album's menu opens on its card, and every word of the entry is seen
        // (a phone's window begins on Home)
        phone::settle(&ctx, &mut p);
        p.go(Page::Group("artists", "Ysa".into()));
        phone::settle(&ctx, &mut p);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            modifiers: Default::default(),
            source: egui::MouseWheelSource::Unknown,
        };
        phone::run(&ctx, &mut p, vec![Event::PointerMoved(pos2(200.0, 700.0)), wheel]);
        let at = phone::at(&phone::settle(&ctx, &mut p), "Planet").center();
        for pressed in [true, false] {
            let button = Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Default::default() };
            phone::run(&ctx, &mut p, vec![Event::PointerMoved(at), button]);
        }
        let t = phone::settle(&ctx, &mut p);
        assert_eq!(cut_short(&ctx, &mut p), Vec::<String>::new());
        phone::tap(&ctx, &mut p, phone::at(&t, "Different Artist, Same Name…").center());
        phone::settle(&ctx, &mut p);
        assert_eq!(p.name_dialog.take().expect("the question").text, "Ysa (2)");

        // ---- into an artist of another name: the tags of their own songs only
        p.retag_group("artists", &["Ysa (2)".into(), "Mira".into()], "Mira", true).unwrap();
        match p.confirm.take() {
            Some(ConfirmAction::RetagItems { items, .. }) => {
                assert_eq!(items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), [files[2].as_str()]);
            }
            _ => panic!("no question"),
        }
        drop(p);
        realhires::samename::use_names(&[]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
