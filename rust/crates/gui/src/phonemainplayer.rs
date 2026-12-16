//! APK 1.1: the Mainstream layout's full-screen player on a phone held upright (the user's
//! answers of 2026-12-14, with a streaming app's player as the idea only): "First photo is not
//! full screen, when you tap jacket becomes full screen. When you scroll down there lyrics with
//! full screen button", and "as you could see lyrics are already on bottom left by default".
//!
//! The song's picture fills the screen behind the controls, fading into the cover's colour at
//! its foot. From the top: ⌄, where the music plays from and ⋯ (the song's menu); at the bottom
//! left the line being sung, then the song (its jacket, title and artists) with Dislike, Like and
//! + (playlists and moods), the position, Shuffle, Previous, Play, Next and Repeat, and a row of
//! Play On, the sleep timer, the quality (a tap: short or whole; holding it: Playback info) and
//! Up Next. A tap on the picture leaves only the top, the line being sung, the song and the
//! position over it (a tap brings the rest back); a swipe sideways skips, down (at the top)
//! leaves the player. Scrolling down shows the Lyrics card, whose full-screen button (or a tap
//! on it) opens the lyrics page: ⌄, the song, the lyrics, the position and Play.
//!
//! Held sideways, the Mainstream layout uses the phone's usual player (`fullscreen.rs`).

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Rect, Sense, Ui};
use realhires::{i18n, tr};

use crate::fullscreen::{icon_at, FsHits};
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::phoneplayer::{gradient, BUTTON};
use crate::player::{Page, Player, ShownLyrics};

/// How much of the Lyrics card shows under the player before it is scrolled (points).
pub const PEEK: f32 = 60.0;
/// The Lyrics card's height.
const CARD_H: f32 = 330.0;
/// The lines the Lyrics card shows before and after the line being sung.
const CARD_BEFORE: usize = 2;
const CARD_AFTER: usize = 3;
/// A line of the Lyrics card.
const CARD_LINE: f32 = 40.0;

/// The line being sung (its index and text), for the line at the player's bottom left: None
/// without synced lyrics, before the first line and on an empty line.
pub fn line_now(lyrics: Option<&ShownLyrics>, pos_ms: u32) -> Option<(usize, String)> {
    let Some(ShownLyrics::Synced(lines)) = lyrics else { return None };
    let i = lines.iter().rposition(|(ms, _)| *ms <= pos_ms)?;
    let text = lines[i].1.trim();
    (!text.is_empty()).then(|| (i, text.to_string()))
}

/// The part of a square picture that fills `rect` without stretching it: its middle, cut at its
/// sides when `rect` is taller than wide (at its top and bottom when wider).
pub fn fill_uv(rect: Rect) -> Rect {
    let aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
    if aspect < 1.0 {
        Rect::from_min_max(pos2(0.5 - aspect / 2.0, 0.0), pos2(0.5 + aspect / 2.0, 1.0))
    } else {
        let h = 1.0 / aspect;
        Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
    }
}

/// The Lyrics card's lines: (text, the line being sung), at most `CARD_BEFORE` + 1 +
/// `CARD_AFTER` of synced lyrics around the line being sung (the first ones before the song
/// reaches it), the first lines of plain lyrics.
pub fn card_lines(lyrics: &ShownLyrics, pos_ms: u32) -> Vec<(String, bool)> {
    let most = CARD_BEFORE + 1 + CARD_AFTER;
    match lyrics {
        ShownLyrics::Synced(lines) => {
            let cur = lines.iter().rposition(|(ms, _)| *ms <= pos_ms);
            let first = cur.unwrap_or(0).saturating_sub(CARD_BEFORE);
            let first = first.min(lines.len().saturating_sub(most));
            lines.iter().enumerate().skip(first).take(most).map(|(i, (_, t))| (if t.trim().is_empty() { "…".to_string() } else { t.trim().to_string() }, Some(i) == cur)).collect()
        }
        ShownLyrics::Plain(text) => text.lines().map(str::trim).filter(|l| !l.is_empty()).take(most).map(|l| (l.to_string(), false)).collect(),
        ShownLyrics::Instrumental => vec![(tr!("Instrumental").to_string(), false)],
    }
}

impl Player {
    /// The Mainstream layout's full-screen player on a phone held upright (see the module's notes);
    /// `FullScreen::lyrics` is the lyrics page here.
    pub(crate) fn full_screen_main_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let area = ui.max_rect();
        let screen = ui.ctx().viewport_rect();
        self.phone.hits.clear();
        let (mut lyrics_on, mut up_next_on) = self.full_screen.as_ref().map(|f| (f.lyrics, f.up_next)).unwrap_or_default();
        // Android's back gesture: an open menu, Playback info, the lyrics page, Up Next, the picture
        // alone, then the player itself (a window open over it takes the gesture)
        if ui.ctx().input(|i| i.key_pressed(egui::Key::BrowserBack)) && self.folder_browser.is_none() {
            if egui::Popup::is_any_open(ui.ctx()) {
                egui::Popup::close_all(ui.ctx());
            } else if self.info.is_some() {
                self.info = None;
            } else if lyrics_on {
                lyrics_on = false;
            } else if up_next_on {
                up_next_on = false;
            } else if self.phone.main.clean {
                self.phone.main.clean = false;
            } else {
                self.leave_full_screen();
                return;
            }
        }
        let mut hits = FsHits::default();
        let now = self.now.as_ref().map(|n| (n.path.clone(), n.active));
        let track = now.as_ref().map(|(p, _)| self.lib.track(p).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: p.clone(), ..Default::default() }));
        let lyrics = if now.is_some() { self.lyrics_of_now() } else { None };
        let pos_ms = (self.engine.position().unwrap_or(0.0) * 1000.0) as u32;
        let album_now = now.as_ref().and_then(|(p, _)| self.lib.album_of(p).cloned());
        let cover_key = track.as_ref().map(|t| t.song().album_key());
        let cover_tex = match (&now, &cover_key) {
            (Some((path, _)), Some(key)) => {
                let paths: Vec<String> = album_now.as_ref().map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
                self.covers.get_large(key, &paths)
            }
            _ => None,
        };
        let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let (tint_top, tint_bottom) = match cover_key.as_deref().and_then(|k| self.covers.colour(k)) {
            Some(c) => {
                let (t, b) = realhires::jacketcolour::backdrop(c, pal.dark);
                (rgb(t), rgb(b))
            }
            None => (pal.sidebar, pal.bg),
        };
        crate::phone::painter_in(ui, screen).rect_filled(screen, CornerRadius::ZERO, tint_bottom);
        // (its colour and picture, for its slide down when it is left: `phoneanim.rs`)
        self.phone.anim.ghost = Some(crate::phoneanim::Ghost { top: tint_bottom, bottom: tint_bottom, cover: cover_tex.as_ref().map(|t| t.id()), fade_end: screen.bottom() - 240.0 });
        let (Some((path, active)), Some(t)) = (now.clone(), track.clone()) else {
            let exit = Rect::from_min_size(pos2(area.left() + 14.0, area.top() + 10.0), vec2(40.0, 40.0));
            hits.buttons.push(("exit", exit));
            if icon_at(ui, exit, Icon::ChevronDown, false, true, tr!("Leave full screen (Esc)"), "fs-exit").clicked() {
                self.leave_full_screen();
                return;
            }
            ui.painter().text(area.center(), Align2::CENTER_CENTER, tr!("Nothing is playing"), look::title(20.0), pal.secondary);
            self.keep_main_fs(false, false, hits);
            return;
        };
        if lyrics_on {
            match self.main_lyrics_page(ui, pal, area, &path, &t, active, lyrics, &mut hits) {
                Some(true) => lyrics_on = false,
                Some(false) => return, // left the player
                None => {}
            }
            self.keep_main_fs(lyrics_on, false, hits);
            return;
        }
        let m = 20.0;
        let clean = self.phone.main.clean;
        let mut open_lyrics = false;
        let mut left = false;
        egui::ScrollArea::vertical().id_salt("main-player").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            // the player and the Lyrics card under it, taken at once: the controls are put at
            // their places in it (a `scope_builder()` moves the cursor to its own foot)
            let block_h = (area.height() - PEEK).max(400.0);
            let (all, _) = ui.allocate_exact_size(vec2(w, block_h + CARD_H + 24.0), Sense::hover());
            let block = Rect::from_min_size(all.min, vec2(w, block_h));
            let offset = area.top() - block.top();
            // ---- the picture, from the top of the screen (under the status bar) to the foot of
            // the player, cut at its sides
            let pic = Rect::from_min_max(pos2(screen.left(), block.top() - (area.top() - screen.top())), pos2(screen.right(), block.bottom()));
            let painter = crate::phone::painter_in(ui, Rect::from_min_max(screen.min, pos2(screen.right(), area.bottom())));
            // APK 1.2 (the user's ask of 2026-12-14, "Are you going to add swiping song
            // animation?"): the picture follows a finger sideways and the next or the previous
            // song's comes in after it (`phoneanim::cover_slide()`)
            let next_path = self.queue.as_ref().and_then(|q| q.up_next(1).into_iter().next());
            let prev_path = self.queue.as_ref().and_then(|q| q.previous_song().map(String::from));
            let (dx, slide_to) = self.cover_slide(ui.ctx(), block, pic.width(), true, prev_path.is_some());
            let beside = match (dx, &next_path, &prev_path) {
                (d, Some(p), _) if d < 0.0 => self.cover_and_tint(p, pal).0,
                (d, _, Some(p)) if d > 0.0 => self.cover_and_tint(p, pal).0,
                _ => {
                    // (asked for before a finger comes)
                    for p in next_path.iter().chain(prev_path.iter()) {
                        self.cover_and_tint(p, pal);
                    }
                    None
                }
            };
            // (Android 1.3.0: the picture follows the phone's tilt, drawn a little larger so no
            // edge shows, `phonetilt.rs`)
            let (drawn, shift) = if crate::phonetilt::on(self) {
                let k = crate::phonetilt::strength(&self.scanner.cfg);
                self.phone.tilt.want();
                let s = self.phone.tilt.shift(ui.ctx(), k);
                self.phone.tilt.shown = s;
                (pic.expand(k.max), s)
            } else {
                (pic, egui::Vec2::ZERO)
            };
            // (kept to the picture's place, so a moved picture never shows below it)
            let pictures = painter.with_clip_rect(painter.clip_rect().intersect(pic));
            if let Some(tex) = &cover_tex {
                let at = drawn.translate(vec2(dx, 0.0) + shift);
                pictures.add(egui::epaint::RectShape::filled(at, CornerRadius::ZERO, Color32::WHITE).with_texture(tex.id(), fill_uv(at)));
            }
            if let (Some(tex), true) = (&beside, dx != 0.0) {
                let at = drawn.translate(vec2(dx + if dx < 0.0 { pic.width() } else { -pic.width() }, 0.0) + shift);
                pictures.add(egui::epaint::RectShape::filled(at, CornerRadius::ZERO, Color32::WHITE).with_texture(tex.id(), fill_uv(at)));
            }
            match slide_to {
                Some(1) => self.next(),
                Some(-1) => self.previous_song_now(),
                _ => {}
            }
            let clear = tint_bottom.gamma_multiply(0.0);
            gradient(&painter, Rect::from_min_max(pic.min, pos2(pic.right(), block.top() + 96.0)), &[(0.0, tint_top.gamma_multiply(0.55)), (1.0, clear)]);
            let fade = if clean { 240.0 } else { 460.0 };
            let fade = Rect::from_min_max(pos2(pic.left(), block.bottom() - fade), pic.max);
            gradient(&painter, fade, &[(0.0, clear), (0.4, tint_bottom.gamma_multiply(0.75)), (0.72, tint_bottom), (1.0, tint_bottom)]);
            // a tap on the picture: the picture alone (and back); a swipe sideways skips, down
            // (started at the top) leaves the player; the controls drawn after it take their own taps
            let tap = ui.interact(block, ui.scope_id().with("main-fs-picture"), Sense::click());
            hits.cover = Some(block);
            let top_id = ui.scope_id().with("main-fs-top");
            let down = ui.input(|i| i.pointer.primary_down());
            if down && ui.data(|d| d.get_temp::<bool>(top_id)).is_none() {
                ui.data_mut(|d| d.insert_temp(top_id, offset < 2.0));
            }
            let began_at_top = !down && ui.data_mut(|d| d.remove_temp::<bool>(top_id)).unwrap_or(false);
            // (a swipe sideways is the picture's own slide, above)
            match crate::phone::swipe_over(ui, block, "main-fs") {
                Some(crate::phone::Swipe::Left | crate::phone::Swipe::Right) => {}
                Some(crate::phone::Swipe::Down) if began_at_top => {
                    left = true;
                    return;
                }
                _ => {
                    if tap.clicked() {
                        self.phone.main.clean = !clean;
                    }
                }
            }
            // ---- the top: ⌄, where it plays from, ⋯
            let exit = Rect::from_min_size(pos2(block.left() + m - 6.0, block.top() + 10.0), vec2(40.0, 40.0));
            hits.buttons.push(("exit", exit));
            if icon_at(ui, exit, Icon::ChevronDown, false, true, tr!("Leave full screen (Esc)"), "fs-exit").clicked() {
                left = true;
                return;
            }
            let more = Rect::from_min_size(pos2(block.right() - m - 34.0, block.top() + 10.0), vec2(40.0, 40.0));
            let r = icon_at(ui, more, Icon::More, false, true, tr!("More"), "fs-more");
            hits.buttons.push(("more", more));
            let before = self.page.clone();
            self.phone_song_popup(&r, pal, &path, &[], true);
            if self.page != before || self.full_screen.is_none() {
                return;
            }
            if !self.queue_name.is_empty() && !self.playing_from_album() {
                let name = crate::player::shown_queue_name(&self.queue_name);
                let at = pos2(block.center().x, block.top() + 14.0);
                ui.painter().text(at, Align2::CENTER_TOP, tr!("Playing from"), look::text(12.0), pal.secondary);
                let g = crate::pages::elided(ui, &name, look::title(15.0), pal.text, w - 2.0 * (m + 44.0));
                let pos = pos2(block.center().x - g.size().x / 2.0, at.y + 17.0);
                let r = Rect::from_min_size(pos, g.size());
                ui.painter().galley(pos, g, pal.text);
                hits.source = Some(r);
                if let Some(page) = self.queue_page.clone() {
                    if ui.interact(r.expand(6.0), ui.scope_id().with("fs-source"), Sense::click()).clicked() {
                        self.full_screen_go(page);
                        return;
                    }
                }
            }
            // ---- from the foot up: the row of Play On, the sleep timer, the quality and Up Next;
            // Shuffle, Previous, Play, Next and Repeat; the position; the song; the line being sung
            let lower = Rect::from_center_size(pos2(block.center().x, block.bottom() - 30.0), vec2(w - 2.0 * m, BUTTON));
            let transport = Rect::from_center_size(pos2(block.center().x, lower.center().y - 66.0), vec2(w - 2.0 * m, 64.0));
            let bar_y = if clean { block.bottom() - 40.0 } else { transport.top() - 22.0 };
            let bar = Rect::from_center_size(pos2(block.center().x, bar_y), vec2(w - 2.0 * m - 84.0, 4.0));
            let song_row = Rect::from_min_max(pos2(block.left() + m, bar.top() - 76.0), pos2(block.right() - m, bar.top() - 22.0));
            if !clean {
                let side = 40.0;
                let play_on = Rect::from_center_size(pos2(lower.left() + side / 2.0, lower.center().y), vec2(side, side));
                ui.scope_builder(egui::UiBuilder::new().max_rect(play_on).layout(egui::Layout::left_to_right(Align::Center)).id_salt("fs-play-on"), |ui| {
                    self.play_on_button(ui, pal, side);
                });
                hits.buttons.push(("play_on", play_on));
                let sleep = Rect::from_min_size(pos2(play_on.right() + 10.0, lower.top()), vec2(BUTTON, BUTTON));
                self.fs_sleep(ui, sleep, &mut hits.buttons);
                let queue = Rect::from_center_size(pos2(lower.right() - side / 2.0, lower.center().y), vec2(side, side));
                if icon_at(ui, queue, Icon::UpNext, up_next_on, true, tr!("Up Next"), "fs-queue").clicked() {
                    up_next_on = !up_next_on;
                }
                hits.buttons.push(("up_next", queue));
                let room = Rect::from_min_max(pos2(sleep.right() + 6.0, lower.top()), pos2(queue.left() - 6.0, lower.bottom()));
                self.fs_quality(ui, pal, room, Some(&t), &mut hits.buttons);
                // Shuffle at the left edge, Repeat at the right, Play in the middle
                let at = |x: f32| Rect::from_min_size(pos2(x, transport.center().y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
                let shuffle = at(transport.left() - 4.0);
                let repeat = at(transport.right() - BUTTON + 4.0);
                self.fs_shuffle(ui, shuffle, &mut hits.buttons);
                self.fs_repeat(ui, repeat, &mut hits.buttons);
                let scale = 1.25;
                let play = Rect::from_center_size(transport.center(), egui::Vec2::splat(42.0 * scale));
                let between = |from: f32, to: f32| Rect::from_min_max(pos2(from, transport.top()), pos2(to, transport.bottom()));
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(between(shuffle.right(), play.left())).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)).id_salt("fs-transport-left"),
                    |ui| self.previous_button(ui, scale),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(play).layout(egui::Layout::left_to_right(Align::Center)).id_salt("fs-transport"), |ui| {
                    self.play_button(ui, scale);
                });
                hits.buttons.push(("play", play));
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(between(play.right(), repeat.left())).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)).id_salt("fs-transport-right"),
                    |ui| self.next_button(ui, scale),
                );
                hits.transport = Some(transport);
            }
            let p = ui.painter().clone();
            self.position_bar(ui, &p, pal, bar, ui.scope_id().with("fs-seek"), t.duration, active, 12.0);
            hits.seek = Some(bar);
            // the song: its jacket (the album), its title (the album) and artists (each their page);
            // Dislike, Like and + at the right
            let thumb = Rect::from_min_size(pos2(song_row.left(), song_row.center().y - 24.0), vec2(48.0, 48.0));
            crate::player::cover(ui.painter(), thumb, cover_tex.as_ref(), &t.display_album(), 4);
            hits.buttons.push(("thumb", thumb));
            let album_key = album_now.as_ref().map(|a| a.key.clone());
            if ui.interact(thumb, ui.scope_id().with("main-fs-thumb"), Sense::click()).clicked() {
                if let Some(key) = album_key.clone() {
                    self.full_screen_go(Page::Album(key));
                    return;
                }
            }
            let add = Rect::from_min_size(pos2(song_row.right() - BUTTON + 6.0, song_row.center().y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
            self.fs_add(ui, pal, add, Some(&path), &mut hits.buttons);
            let liked = self.state.is_liked(&path);
            let like = add.translate(vec2(-BUTTON, 0.0));
            let r = icon_at(ui, like, if liked { Icon::HeartFilled } else { Icon::Heart }, liked, true, if liked { tr!("Unlike") } else { tr!("Like") }, "fs-like");
            hits.buttons.push(("like", like));
            if r.clicked() {
                self.toggle_like(&path);
            }
            let disliked = self.state.is_disliked(&path);
            let dislike = like.translate(vec2(-BUTTON, 0.0));
            let r = icon_at(ui, dislike, Icon::ThumbDown, disliked, true, if disliked { tr!("Remove dislike") } else { tr!("Dislike") }, "fs-dislike");
            hits.buttons.push(("dislike", dislike));
            if r.clicked() {
                self.toggle_dislike(&path);
            }
            let x = thumb.right() + 12.0;
            let room = dislike.left() - x - 4.0;
            // the title, and "artist - album" under it, each moving when too long (APK 1.2)
            let pos = pos2(x, song_row.center().y - 23.0);
            let (r, rects, tapped) = self.phone_song_lines(ui, pal, &path, &t, pos, song_row.center().y + 13.0, room, (look::title(19.0), look::text(14.0)));
            hits.title = Some(r);
            hits.artists = rects;
            match tapped {
                Some(crate::pages::Link::Album) => {
                    if let Some(key) = album_key.clone() {
                        self.full_screen_go(Page::Album(key));
                        return;
                    }
                }
                Some(crate::pages::Link::Artist(name)) => {
                    self.leave_full_screen();
                    self.open_artist(&name);
                    return;
                }
                None => {}
            }
            // the line being sung, at the bottom left (always, the user's word)
            if let Some((_, line)) = line_now(lyrics.as_ref(), pos_ms) {
                let g = ui.painter().layout(line, look::title(15.0), pal.text, w - 2.0 * m);
                let at = pos2(block.left() + m, song_row.top() - 8.0 - g.size().y);
                hits.buttons.push(("line", Rect::from_min_size(at, g.size())));
                ui.painter().galley(at, g, pal.text);
            }
            if active {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            // ---- the Lyrics card under the player
            let card = Rect::from_min_size(pos2(all.left() + 14.0, block.bottom() + 4.0), vec2(w - 28.0, CARD_H));
            open_lyrics = self.main_lyrics_card(ui, pal, card, lyrics.as_ref(), pos_ms, tint_top, &mut hits);
        });
        if left {
            self.leave_full_screen();
            return;
        }
        if self.full_screen.is_none() || self.page != Page::NowPlaying && self.full_screen.as_ref().is_some_and(|f| f.page.as_ref() != Some(&self.page)) {
            return;
        }
        if open_lyrics {
            lyrics_on = true;
            up_next_on = false;
        }
        // APK 1.2: Up Next is a page of its own over the player (`phonequeue.rs`)
        if self.phone_queue(ui.ctx(), pal, up_next_on) {
            up_next_on = false;
        }
        if up_next_on {
            hits.up_next_panel = self.phone.queue.hit("page");
        }
        self.keep_main_fs(lyrics_on, up_next_on, hits);
    }

    /// Keeps what the player shows and where it drew its parts.
    fn keep_main_fs(&mut self, lyrics: bool, up_next: bool, hits: FsHits) {
        if let Some(fs) = self.full_screen.as_mut() {
            fs.lyrics = lyrics;
            fs.up_next = up_next;
            fs.hits = hits;
        }
    }

    /// The Lyrics card: its title and full-screen button, then a few lines around the one being
    /// sung (that one brighter and larger). True when it was tapped (the lyrics page opens).
    fn main_lyrics_card(&mut self, ui: &mut Ui, pal: &Palette, card: Rect, lyrics: Option<&ShownLyrics>, pos_ms: u32, fill: Color32, hits: &mut FsHits) -> bool {
        let tapped = ui.interact(card, ui.scope_id().with("main-lyrics-card"), Sense::click()).clicked();
        let painter = ui.painter_at(card);
        painter.rect_filled(card, CornerRadius::same(16), fill);
        painter.text(card.left_top() + vec2(18.0, 18.0), Align2::LEFT_TOP, tr!("Lyrics"), look::title(16.0), pal.text);
        let open = Rect::from_min_size(pos2(card.right() - 50.0, card.top() + 10.0), vec2(40.0, 40.0));
        painter.circle_filled(open.center(), 17.0, Color32::from_black_alpha(70));
        let opened = icon_at(ui, open, Icon::Expand, false, true, tr!("Full-screen lyrics"), "main-lyrics-open").clicked();
        hits.buttons.push(("lyrics_card", card));
        hits.buttons.push(("lyrics_open", open));
        let mut y = card.top() + 60.0;
        match lyrics {
            Some(l) => {
                for (text, now) in card_lines(l, pos_ms) {
                    let (font, colour) = if now { (look::title(21.0), pal.text) } else { (look::title(18.0), pal.text.gamma_multiply(0.55)) };
                    let g = crate::pages::elided(ui, &text, font, colour, card.width() - 36.0);
                    painter.galley(pos2(card.left() + 18.0, y), g, colour);
                    y += CARD_LINE + if now { 6.0 } else { 0.0 };
                }
            }
            None => {
                let g = ui.painter().layout(tr!("No lyrics for this song yet. Open the lyrics to look for them.").to_string(), look::text(15.0), pal.secondary, card.width() - 36.0);
                painter.galley(pos2(card.left() + 18.0, y), g, pal.secondary);
            }
        }
        tapped || opened
    }

    /// The lyrics page: ⌄ (back to the player) and the song over the lyrics, the position and
    /// Play at its foot. Some(true): back to the player; Some(false): the player was left.
    #[allow(clippy::too_many_arguments)]
    fn main_lyrics_page(&mut self, ui: &mut Ui, pal: &Palette, area: Rect, path: &str, t: &realhires::musiclib::Track, active: bool, lyrics: Option<ShownLyrics>, hits: &mut FsHits) -> Option<bool> {
        let m = 20.0;
        let close = Rect::from_min_size(pos2(area.left() + m - 6.0, area.top() + 10.0), vec2(40.0, 40.0));
        hits.buttons.push(("lyrics_close", close));
        if icon_at(ui, close, Icon::ChevronDown, false, true, tr!("Back to the player"), "main-lyrics-close").clicked() {
            return Some(true);
        }
        let width = area.width() - 2.0 * (m + 44.0);
        let g = crate::pages::elided(ui, &i18n::tr_name(&t.display_title()), look::title(15.0), pal.text, width);
        let at = pos2(area.center().x - g.size().x / 2.0, area.top() + 14.0);
        hits.title = Some(Rect::from_min_size(at, g.size()));
        ui.painter().galley(at, g, pal.text);
        let g = crate::pages::elided(ui, &i18n::tr_name(&t.display_artist()), look::text(13.0), pal.secondary, width);
        ui.painter().galley(pos2(area.center().x - g.size().x / 2.0, area.top() + 36.0), g, pal.secondary);
        // the foot: Play in the middle, the position above it
        let scale = 1.25;
        let play = Rect::from_center_size(pos2(area.center().x, area.bottom() - 48.0), egui::Vec2::splat(42.0 * scale));
        ui.scope_builder(egui::UiBuilder::new().max_rect(play).layout(egui::Layout::left_to_right(Align::Center)).id_salt("main-lyrics-play"), |ui| {
            self.play_button(ui, scale);
        });
        hits.buttons.push(("play", play));
        let bar = Rect::from_center_size(pos2(area.center().x, play.top() - 26.0), vec2(area.width() - 2.0 * m - 84.0, 4.0));
        let p = ui.painter().clone();
        self.position_bar(ui, &p, pal, bar, ui.scope_id().with("main-lyrics-seek"), t.duration, active, 12.0);
        hits.seek = Some(bar);
        let body = Rect::from_min_max(pos2(area.left() + m, area.top() + 64.0), pos2(area.right() - m, bar.top() - 24.0));
        hits.lyrics = Some(body);
        let path = path.to_string();
        ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt("main-lyrics"), |ui| {
            self.np_lyrics(ui, pal, &path, lyrics, false, true);
        });
        if active {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        (self.full_screen.is_none()).then_some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_being_sung_and_the_cards_lines() {
        i18n::set_thread_language("English");
        let lines: Vec<(u32, String)> = (0..10).map(|i| (i * 1000 + 1000, format!("line {i}"))).collect();
        let l = ShownLyrics::Synced(lines.clone());
        assert_eq!(line_now(Some(&l), 500), None, "before the first line");
        assert_eq!(line_now(Some(&l), 4500), Some((3, "line 3".into())));
        assert_eq!(line_now(Some(&ShownLyrics::Plain("a\nb".into())), 4500), None);
        let mut blank = lines.clone();
        blank[3].1 = "  ".into();
        assert_eq!(line_now(Some(&ShownLyrics::Synced(blank)), 4500), None, "an empty line shows nothing");
        let shown = card_lines(&l, 4500);
        assert_eq!(shown.len(), 6);
        assert_eq!(shown[0].0, "line 1");
        assert!(shown[2].1 && shown[2].0 == "line 3", "{shown:?}");
        assert_eq!(card_lines(&l, 0)[0].0, "line 0", "before the song reaches the first line: from the first");
        let end = card_lines(&l, 99_000);
        assert_eq!(end.last().map(|x| x.0.as_str()), Some("line 9"));
        assert_eq!(end.len(), 6, "the last lines still fill the card");
        assert_eq!(card_lines(&ShownLyrics::Plain("one\n\ntwo".into()), 0), vec![("one".to_string(), false), ("two".to_string(), false)]);
    }

    #[test]
    fn the_picture_is_cut_not_stretched() {
        let tall = fill_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 800.0)));
        assert!((tall.width() - 0.5).abs() < 1e-4 && (tall.center().x - 0.5).abs() < 1e-4 && tall.height() == 1.0, "{tall:?}");
        let wide = fill_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0)));
        assert!((wide.height() - 0.5).abs() < 1e-4 && wide.width() == 1.0, "{wide:?}");
    }
}
