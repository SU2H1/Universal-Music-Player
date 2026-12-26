//! Watch Music Video (2.6, item 1q; built in the Rust app only, as the user decided on
//! 2026-12-03): a button beside the song's title on Now Playing (`pages.rs np_block()`)
//! and an entry in every song menu (`song_menu_in()`, which the playback bar's "…", the
//! song lists, Your Stats and Most Played use, and Up Next's rows, `upnext.rs`) open a
//! YouTube search for the song's artist and title (`tagedit::music_video_url()`), or the video
//! the user gave the song (Music Video Address…, or since 2.57 a video file: Music Video File…): inside the player on Windows and macOS (issue
//! #13 item 31, `videowin.rs`; 2.54: the song's own video in place of its cover) and in the
//! browser elsewhere (through `crate::web`, whose fake records the address in the tests).  A song
//! without a title has nothing to look for: the button and the entry are greyed out then, with a
//! tooltip that says why.

use egui::Ui;
use realhires::{tagedit, tr};

use crate::player::{ConfirmAction, Player};
use crate::videowin::Where;

impl Player {
    /// The address of the song's own music video (2.30, issue #13 item 31: given with a
    /// right-click on Watch Music Video), else the YouTube search for the song at `path`; None
    /// when the library does not know the song or it has no title.
    pub fn music_video_url(&self, path: &str) -> Option<String> {
        if let Some(url) = self.state.video_urls.get(path) {
            return Some(url.clone());
        }
        let t = self.lib.track(path)?;
        tagedit::music_video_url(&t.artist, &t.album_artist, &t.title)
    }

    /// Whether Watch Music Video can look for the song (it has a title, or an address of its own).
    pub fn can_watch_video(&self, path: &str) -> bool {
        self.state.video_files.contains_key(path) || self.state.video_urls.contains_key(path) || self.lib.track(path).is_some_and(|t| !tagedit::clean_value(&t.title).is_empty())
    }

    /// 2.57 (the user's ask of 2026-12-26: "you can add URL/Code or video file from your computer"):
    /// the video file of the song at `path`, shown rather than an address.
    pub fn video_file(&self, path: &str) -> Option<String> {
        self.state.video_files.get(path).cloned()
    }

    /// Music Video File…: asks for the file, which is then the song's video.
    pub fn choose_video_file(&mut self, path: &str) {
        let now = self.video_file(path).or_else(|| Some(path.to_string()));
        let folder = now.and_then(|f| std::path::Path::new(&f).parent().map(|p| p.to_path_buf())).filter(|p| p.is_dir());
        // (as they are, and in capitals: some dialogs tell them apart)
        let types: Vec<String> = VIDEO_TYPES.iter().flat_map(|t| [t.to_string(), t.to_uppercase()]).collect();
        let mut dialog = crate::filepick::FileDialog::new().set_title(tr!("Music Video File")).add_filter(tr!("Video files"), &types).add_filter(tr!("All files"), &["*"]);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        if let Some(file) = dialog.pick_file() {
            self.set_video_file(path, Some(&file.to_string_lossy()));
        }
    }

    /// `file` is the video of the song at `path` from now on; None: its address again, or the
    /// YouTube search.
    pub fn set_video_file(&mut self, path: &str, file: Option<&str>) {
        let file = file.map(realhires::paths::abspath);
        if self.video_file(path) == file {
            return;
        }
        match file {
            Some(f) => self.state.video_files.insert(path.to_string(), f),
            None => self.state.video_files.remove(path),
        };
        self.save_state();
        self.own_video_changed(path);
    }

    /// The song shown with its video gets the one it has now, or its cover back.
    fn own_video_changed(&mut self, path: &str) {
        if !self.video_in_cover(path) {
            return;
        }
        if let Some(file) = self.video_file(path) {
            let video = crate::videofile::VideoFile::open(&self.ctx, &file);
            self.show_video(path, &file, Some(video), Where::Cover);
        } else if let Some(url) = self.state.video_urls.get(path).cloned().filter(|_| crate::webview::available()) {
            self.show_video(path, &url, None, Where::Cover);
        } else {
            self.close_video();
        }
    }

    /// 2.30 (issue #13 item 31): Music Video Address… (a right-click on Watch Music Video, or
    /// the song menus): the address of this song's music video, typed or pasted.
    pub fn ask_video_url(&mut self, path: &str) {
        let now = self.state.video_urls.get(path).cloned().unwrap_or_default();
        // (2.54: where the video is shown in the player, in place of the cover)
        let prompt = if crate::webview::available() {
            tr!("The address of this song's music video, or the embed code its site gives (on YouTube: Share, then Embed). Watch Music Video then shows it in place of the cover. Leave this empty to search YouTube again.")
        } else {
            tr!("The address of this song's music video, which Watch Music Video then opens instead of a YouTube search. Leave it empty to search again.")
        };
        self.ask_name_with(&tr!("Music Video Address"), prompt, &now, crate::player::NameAction::VideoUrl(path.to_string()), vec![]);
    }

    /// The address typed for the song at `path` (empty: none, the YouTube search again).
    pub fn set_video_url(&mut self, path: &str, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            if self.state.video_urls.remove(path).is_some() {
                self.save_state();
                if self.video_file(path).is_none() {
                    self.own_video_changed(path);
                }
            }
            return Ok(());
        }
        let Some(url) = realhires::playerstate::clean_video_url(text) else {
            return Err(tr!("Paste a web address that begins with https:// or http://, or the embed code of a video.").to_string());
        };
        // (2.57: the address given last is the one meant, not the file given before)
        let file = self.state.video_files.remove(path).is_some();
        if self.state.video_urls.insert(path.to_string(), url.clone()) != Some(url) || file {
            self.save_state();
            self.own_video_changed(path);
        }
        Ok(())
    }

    /// Show the song's own video (2.54: in place of its cover) or the YouTube search (in a
    /// window) inside the player (issue #13 item 31: on Windows and macOS, `videowin.rs`), else
    /// open it in the browser.
    pub fn watch_music_video(&mut self, path: &str) {
        if let Some(file) = self.video_file(path) {
            // 2.57: its video file, drawn by the player itself (on Linux too)
            if std::path::Path::new(&file).is_file() {
                self.watch_file(path, &file);
            } else {
                let text = tr!("The video file of this song isn't there: {file}", file = file);
                self.confirm = Some(ConfirmAction::Notice { title: tr!("Watch Music Video").to_string(), text });
            }
            return;
        }
        let Some(url) = self.music_video_url(path) else { return };
        if crate::webview::available() {
            if self.state.video_urls.contains_key(path) {
                self.watch_in_cover(path, &url);
            } else {
                self.open_video(path, &url);
            }
        } else {
            self.open_in_browser(&url);
        }
    }

    /// Open `url` in the browser; a browser that cannot be opened is said in a message (and
    /// written to the log).
    pub fn open_in_browser(&mut self, url: &str) {
        if let Err(e) = crate::web::open_url(url) {
            realhires::applog::warning("browser", &format!("{url}: the browser could not be opened: {e}"));
            let text = tr!("The browser could not be opened: {error}", error = e);
            self.confirm = Some(ConfirmAction::Notice { title: tr!("Watch Music Video").to_string(), text });
        }
    }

    /// The song menus' Watch Music Video, greyed out for a song without a title, and the entries
    /// that give the song a video of its own.
    pub fn music_video_item(&mut self, ui: &mut Ui, path: &str) {
        let can = self.can_watch_video(path);
        let resp = ui.add_enabled(can, egui::Button::new(tr!("Watch Music Video"))).on_disabled_hover_text(no_title());
        if resp.clicked() {
            self.watch_music_video(path);
            ui.close();
        }
        self.own_video_items(ui, path);
    }

    /// The song's own video (also a right-click on Watch Music Video): Music Video Address… (2.30),
    /// Music Video File… and, once it has one, Remove the Video File (2.57).
    pub fn own_video_items(&mut self, ui: &mut Ui, path: &str) {
        if ui.button(tr!("Music Video Address…")).clicked() {
            self.ask_video_url(path);
            ui.close();
        }
        // (a phone has no FFmpeg program to read one with)
        if cfg!(target_os = "android") {
            return;
        }
        if ui.button(tr!("Music Video File…")).clicked() {
            ui.close();
            self.choose_video_file(path);
        }
        if self.state.video_files.contains_key(path) && ui.button(tr!("Remove the Video File")).clicked() {
            self.set_video_file(path, None);
            ui.close();
        }
    }
}

/// The video files that Music Video File… offers (All files offers the rest; FFmpeg reads them).
const VIDEO_TYPES: [&str; 14] = ["mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "ts", "m2ts", "mpg", "mpeg", "vob", "ogv"];

/// The tooltip of the greyed-out button and entry.
pub fn no_title() -> &'static str {
    tr!("This song has no title to search for.")
}

#[cfg(test)]
mod tests {
    //! Watch Music Video in the player, headlessly in a 1024 x 768 window (the CI runners'
    //! screens), in English and in Japanese: a song menu's entry, Now Playing's button
    //! beside the title and Up Next's menu open the YouTube search (`crate::web`'s fake
    //! records it, so no browser opens); a song without a title has both greyed out.
    use super::*;
    use crate::player::{NpTab, Page};
    use crate::web::fake;
    use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
    use realhires::settings::Settings;
    use realhires::{i18n, musiclib, playerstate};
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;
    const YT: &str = "https://www.youtube.com/results?search_query=";
    const LONG: &str = "A Very Long Title That Goes On And On And On Past The Width Of The Whole Page Under The Cover Of This Album";

    /// A 20-second song `NN name.flac` in `dir` with these tags ("" leaves a tag out).
    fn song(dir: &Path, n: u32, name: &str, title: &str, artist: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let out = dir.join(format!("{n:02} {name}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
        let mut meta = vec!["album=Mix Tape".to_string(), format!("track={n}")];
        if !title.is_empty() {
            meta.push(format!("title={title}"));
        }
        if !artist.is_empty() {
            meta.push(format!("artist={artist}"));
        }
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    /// One frame of the 1024 x 768 window with these events: every text drawn and where,
    /// in drawing order (menus and tooltips after the page).
    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut v = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
        out.drop_without_applying_deltas();
        v
    }

    /// A few frames, then the last one's texts.
    fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        for _ in 0..3 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![])
    }

    fn names(t: &[(String, Rect)]) -> Vec<&str> {
        t.iter().map(|(s, _)| s.as_str()).collect()
    }

    /// Where the last text `s` was drawn.
    fn last(t: &[(String, Rect)], s: &str) -> Rect {
        t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("no {s:?} in {:?}", names(t))).1
    }

    /// The song's row on the page (not the sidebar's or the playback bar's texts).
    fn row(p: &Player, t: &[(String, Rect)], title: &str) -> Pos2 {
        let side = p.layout_ui.sidebar_rect.expect("the sidebar");
        let (top, bottom) = if p.state.layout.bar_bottom() { (0.0, H - 70.0) } else { (70.0, H) };
        t.iter()
            .find(|(s, r)| s == title && (r.left() >= side.right() || r.right() <= side.left()) && r.top() >= top && r.bottom() <= bottom)
            .map(|(_, r)| r.center())
            .unwrap_or_else(|| panic!("no row {title:?} in {:?}", names(t)))
    }

    fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
        }
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        press(ctx, p, at, PointerButton::Primary);
        run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    }

    /// Rest the pointer on `at` for about three quarters of a second of frames (egui shows
    /// a tooltip after half a second, and none for a widget clicked less than 0.1 s before
    /// the pointer moved, hence the frames first); the texts then.
    fn hover(ctx: &egui::Context, p: &mut Player, at: Pos2) -> Vec<(String, Rect)> {
        for _ in 0..12 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for _ in 0..45 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![])
    }

    fn escape(ctx: &egui::Context, p: &mut Player) {
        let key = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        run(ctx, p, vec![key]);
        run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
        run(ctx, p, vec![]);
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Play `path` from the list `all`, paused once it has started, and show Now Playing
    /// with `tab`; the texts then.
    fn now_playing(ctx: &egui::Context, p: &mut Player, all: &[String], path: &str, tab: NpTab) -> Vec<(String, Rect)> {
        p.play_list(all.to_vec(), Some(path), "Mix Tape");
        run_until(ctx, p, "the song playing", |p| p.now.as_ref().is_some_and(|n| n.path == path) && p.engine.position().unwrap_or(0.0) > 0.2);
        p.toggle_play(); // paused: the song stays
        p.go(Page::NowPlaying);
        p.set_np_tab(tab);
        texts(ctx, p)
    }

    /// The title under Now Playing's cover (not the playback bar's).
    fn np_title(p: &Player, t: &[(String, Rect)], starts: &str) -> Rect {
        let cover = p.np_hits.cover.expect("the cover");
        t.iter()
            .find(|(s, r)| s.starts_with(starts) && r.top() > cover.bottom() && r.top() < cover.bottom() + 50.0)
            .unwrap_or_else(|| panic!("no title {starts:?} under the cover in {:?}", names(t)))
            .1
    }

    /// Right-click song `title` on All Songs: the menu's texts, with Watch Music Video
    /// after Go to the album, Mark as Instrumental and Add to Audiobooks, and before Music Video
    /// Address…, Music Video File… and Properties….
    fn song_menu(ctx: &egui::Context, p: &mut Player, title: &str) -> Vec<(String, Rect)> {
        p.go(Page::AllSongs);
        let t = texts(ctx, p);
        press(ctx, p, row(p, &t, title), PointerButton::Secondary);
        let t = texts(ctx, p);
        let watch = tr!("Watch Music Video");
        let i = t.iter().rposition(|(s, _)| s == watch).unwrap_or_else(|| panic!("no {watch:?} in {:?}", names(&t)));
        // (2.6, 1e: the lyrics items moved to the Lyrics tab of Properties; Mark as Instrumental stays)
        // (2.28: Add to Audiobooks after Mark as Instrumental; 2.30: Music Video Address… after Watch Music Video;
        // 2.57: Music Video File… after it)
        let around = (
            t[i - 3].0.as_str(),
            t[i - 2].0.as_str(),
            t[i - 1].0.as_str(),
            t[i + 1].0.as_str(),
            t[i + 2].0.as_str(),
            t[i + 3].0.as_str(),
        );
        assert_eq!(
            around,
            (
                tr!("Go to the album"),
                tr!("Mark as Instrumental"),
                tr!("Add to Audiobooks"),
                tr!("Music Video Address…"),
                tr!("Music Video File…"),
                tr!("Properties…")
            ),
            "{:?}",
            names(&t)
        );
        t
    }

    #[test]
    fn music_video_26_menu_entry_and_now_playing_button_open_a_youtube_search() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-video26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music").join("Mix");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
        let boxer = song(&music, 1, "boxer", "The Boxer #2", "Simon & Garfunkel");
        let yoru = song(&music, 2, "yoru", "夜行", "ヨルシカ");
        let theme = song(&music, 3, "theme", "Instrumental Theme", "");
        let untitled = song(&music, 4, "untitled", "", "Nobody");
        let long = song(&music, 5, "long", LONG, "Someone");
        let all = vec![boxer.clone(), yoru.clone(), theme.clone(), untitled.clone(), long.clone()];
        let mut cfg = Settings::default();
        cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 5 && !p.library_updating());
        let opened = || fake::opened().len();
        let boxer_url = format!("{YT}Simon+%26+Garfunkel+The+Boxer+%232+music+video");
        let yoru_url = format!("{YT}%E3%83%A8%E3%83%AB%E3%82%B7%E3%82%AB+%E5%A4%9C%E8%A1%8C+music+video");
        assert_eq!(p.music_video_url(&boxer).as_deref(), Some(boxer_url.as_str()));
        assert_eq!(p.music_video_url(&untitled), None);

        // ---- a song's menu: Watch Music Video after Get lyrics…, the artist and the title
        let t = song_menu(&ctx, &mut p, "The Boxer #2");
        let n = opened();
        click(&ctx, &mut p, last(&t, "Watch Music Video").center());
        assert_eq!(fake::opened()[n..], [boxer_url.clone()]);
        assert!(!names(&texts(&ctx, &mut p)).contains(&"Watch Music Video"), "the menu closed");

        // a song without an artist: the title alone
        let t = song_menu(&ctx, &mut p, "Instrumental Theme");
        click(&ctx, &mut p, last(&t, "Watch Music Video").center());
        assert_eq!(fake::opened().last().unwrap(), &format!("{YT}Instrumental+Theme+music+video"));

        // a song without a title (its row shows the file's name): greyed out, nothing opens
        let t = song_menu(&ctx, &mut p, "04 untitled");
        let n = opened();
        press(&ctx, &mut p, last(&t, "Watch Music Video").center(), PointerButton::Primary);
        assert_eq!(opened(), n, "nothing opened");
        escape(&ctx, &mut p); // (egui's menus close on any click; Esc in case one did not)
        assert!(!names(&texts(&ctx, &mut p)).contains(&"Watch Music Video"), "the menu closed");

        // ---- Now Playing: the button right beside the title, its tooltip, the search
        let t = now_playing(&ctx, &mut p, &all, &yoru, NpTab::Lyrics);
        let cover = p.np_hits.cover.expect("the cover");
        let (video, can) = p.np_hits.video.expect("Watch Music Video beside the title");
        let title = np_title(&p, &t, "夜行");
        assert!(can);
        assert!((title.center().x - cover.center().x).abs() < 1.5, "a short title stays centred: {title:?} {cover:?}");
        assert!(video.left() >= title.right() + 4.0 && video.left() <= title.right() + 16.0, "beside it: {title:?} {video:?}");
        // on its line: the title's middle within the button's height (macOS's CJK fallback font
        // gives the glyph row other metrics than the galley's, 5.5 px off on the arm64 runner)
        assert!(video.top() <= title.center().y && title.center().y <= video.bottom(), "on its line: {title:?} {video:?}");
        assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(video));
        let t = hover(&ctx, &mut p, video.center());
        assert!(names(&t).iter().any(|s| s.starts_with("Watch Music Video\n")), "the tooltip: {:?}", names(&t));
        let n = opened();
        click(&ctx, &mut p, video.center());
        assert_eq!(fake::opened()[n..], [yoru_url.clone()]);
        assert_eq!(p.page, Page::NowPlaying);

        // a long title in the cover's half (Up Next shown beside it) is cut short and moves
        // left, so that the button stays inside the half
        let t = now_playing(&ctx, &mut p, &all, &long, NpTab::UpNext);
        let (video, can) = p.np_hits.video.unwrap();
        let cover = p.np_hits.cover.unwrap();
        let title = np_title(&p, &t, "A Very Long Title");
        let side = p.layout_ui.sidebar_rect.expect("the sidebar");
        let half_right = 2.0 * cover.center().x - side.right();
        // (the galley keeps the whole text; its glyphs end with "…" at the width it was given)
        assert!(can && title.left() >= side.right() + 29.0 && title.width() < half_right - side.right() - 60.0, "{title:?}");
        assert!(video.left() >= title.right() + 4.0 && video.right() <= half_right - 29.0, "{title:?} {video:?} {half_right}");
        assert!(title.center().x < cover.center().x - 4.0, "moved left: {title:?} {cover:?}");
        click(&ctx, &mut p, video.center());
        assert!(fake::opened().last().unwrap().ends_with("+Past+The+Width+Of+The+Whole+Page+Under+The+Cover+Of+This+Album+music+video"));

        // a song without a title: the button is greyed out, says why, and opens nothing
        let t = now_playing(&ctx, &mut p, &all, &untitled, NpTab::Lyrics);
        let (video, can) = p.np_hits.video.unwrap();
        let title = np_title(&p, &t, "04 untitled");
        assert!(!can && video.left() >= title.right() + 4.0);
        let n = opened();
        click(&ctx, &mut p, video.center());
        assert_eq!(opened(), n, "nothing opened");
        let t = hover(&ctx, &mut p, video.center());
        assert!(t.iter().any(|(s, _)| s.contains("Watch Music Video") && s.contains(no_title())), "{:?}", names(&t));

        // ---- Up Next (Now Playing's view): its menu has the entry too
        now_playing(&ctx, &mut p, &all, &boxer, NpTab::UpNext);
        assert_eq!(p.np_hits.up_next, all[1..].to_vec());
        let (_, can) = p.np_hits.video.unwrap();
        assert!(can, "the cover's half keeps the button");
        for (i, want) in [(1usize, Some(format!("{YT}Instrumental+Theme+music+video"))), (2, None)] {
            let at = ctx.read_response(crate::upnext::row_id("now-playing", i)).expect("an Up Next row").rect.center();
            press(&ctx, &mut p, at, PointerButton::Secondary);
            let t = texts(&ctx, &mut p);
            let remove = last(&t, "Remove from Up Next");
            let watch = last(&t, "Watch Music Video");
            assert!(watch.top() > remove.top(), "under Remove from Up Next");
            let n = opened();
            press(&ctx, &mut p, watch.center(), PointerButton::Primary);
            match want {
                Some(url) => assert_eq!(fake::opened()[n..], [url]),
                None => {
                    assert_eq!(opened(), n, "greyed out for the song without a title");
                    escape(&ctx, &mut p);
                }
            }
            run(&ctx, &mut p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
            assert_eq!(p.np_hits.up_next.len(), 4, "the songs stay in Up Next");
        }

        // ---- 2.30 (issue #13 item 31): a right-click on the button (2.57: its menu) gives the song
        // a video address of its own, which Watch Music Video then opens instead of the search
        now_playing(&ctx, &mut p, &all, &yoru, NpTab::Lyrics);
        let (video, _) = p.np_hits.video.unwrap();
        press(&ctx, &mut p, video.center(), PointerButton::Secondary);
        let t = texts(&ctx, &mut p);
        click(&ctx, &mut p, last(&t, "Music Video Address…").center());
        assert_eq!(p.name_dialog.as_ref().map(|d| d.action.clone()), Some(crate::player::NameAction::VideoUrl(yoru.clone())), "the address is asked for");
        assert!(p.set_video_url(&yoru, "www.example.com/video").is_err(), "only a web address");
        p.name_dialog = None;
        p.set_video_url(&yoru, " https://www.youtube.com/watch?v=yoru123 ").unwrap();
        assert_eq!(realhires::playerstate::load(None).video_urls.get(&yoru).map(String::as_str), Some("https://www.youtube.com/watch?v=yoru123"), "kept");
        let n = opened();
        click(&ctx, &mut p, video.center());
        assert_eq!(fake::opened()[n..], ["https://www.youtube.com/watch?v=yoru123".to_string()]);
        // the song menus have Music Video Address… too
        let t = song_menu(&ctx, &mut p, "The Boxer #2");
        assert!(names(&t).contains(&"Music Video Address…"), "{:?}", names(&t));
        escape(&ctx, &mut p);
        // emptied, the search again
        p.set_video_url(&yoru, "").unwrap();
        assert_eq!(p.music_video_url(&yoru), Some(yoru_url.clone()));

        // ---- in Japanese
        i18n::set_thread_language("ja");
        assert_eq!(tr!("Watch Music Video"), "ミュージックビデオを見る");
        let t = song_menu(&ctx, &mut p, "The Boxer #2");
        let n = opened();
        click(&ctx, &mut p, last(&t, "ミュージックビデオを見る").center());
        assert_eq!(fake::opened()[n..], [boxer_url.clone()]);
        // greyed out without a title, with the reason as its tooltip
        let t = song_menu(&ctx, &mut p, "04 untitled");
        let t = hover(&ctx, &mut p, last(&t, "ミュージックビデオを見る").center());
        assert!(names(&t).contains(&"この曲にはタイトルがないため、検索できません。"), "{:?}", names(&t));
        let n = opened();
        press(&ctx, &mut p, last(&t, "ミュージックビデオを見る").center(), PointerButton::Primary);
        assert_eq!(opened(), n);
        escape(&ctx, &mut p);
        // Now Playing's button, its tooltip in Japanese
        let t = now_playing(&ctx, &mut p, &all, &yoru, NpTab::Lyrics);
        let (video, can) = p.np_hits.video.unwrap();
        assert!(can && video.left() >= np_title(&p, &t, "夜行").right() + 4.0);
        let t = hover(&ctx, &mut p, video.center());
        assert!(names(&t).iter().any(|s| s.starts_with("ミュージックビデオを見る\n")), "{:?}", names(&t));
        click(&ctx, &mut p, video.center());
        assert_eq!(fake::opened().last(), Some(&yoru_url));

        i18n::set_thread_language("en");
        std::env::remove_var(realhires::trash::TRASH_ENV);
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
