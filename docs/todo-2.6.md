# The 2.6 to-do list: a brief for each run

This file is for whoever builds the 2.6 items, above all Claude Code started by `@claude` on GitHub
(`.github/workflows/claude.yml`), which has no memory of the conversations in which the items were asked for.
Everything the user said is in `docs/player-spec.md`, section "2.6" (each item quotes the user and records the
answers they gave); this file says how to work on the items, where the code is, what each one depends on and how
to know it is done. The checklist the user follows is issue #13; the spec lives on the branch
`claude/tender-volta-n6x67y-2.6` (pull request #14). 1j, 1v and 1x were built and released in 2.5.1 (2026-12-02), and 1c, 1w, 12, 1z, 1y, 1aa, 1ab, 1ac, 1, 1b, 1t, 1u and 1n are built for 2.6 (not released yet; 1ab without "Delete N Songs…", which waits for 1k; of 1s only the sidebar row of the scan's lyrics download, built with 1y; 1ac, 1, 1b, 1t, 1u and 1n in the Rust app only, since the user decided on 2026-12-03 that new features are built only in `rust/`); nothing else has been built yet.

## How to work on an item

- **One item per run.** Read its section of `docs/player-spec.md` in full, and the "Settled while building"
  paragraphs of earlier versions it builds on. Read `CLAUDE.md` first: its standing instructions hold for every
  run (keep README.md and the docs current, Rust only, Japanese for every
  new text, tests that also hold at 1024 × 768). `docs/code-map.md` says where the code is, and
  `docs/gotchas.md` has the lessons learned for the area you touch.
- **Rust only (since 2026-12-03).** Every item is built in the Rust/egui app (`rust/crates/gui/src/`), with shared
  logic in the core (`rust/crates/core/src/*.rs`). The Python/Tk app in `realhires/` is frozen at 2.5.1 and gets no
  new features; the `python_*.json` vectors are fixed reference files.
- **Texts.** Write every new text in English through `tr()` / `tr!()`, add its Japanese to a new
  `i18n/ja/8x-<part>-2.6.json`, then `python3 tools/i18n_keys.py --merge`. `i18n/GLOSSARY.md` holds the wording.
- **Tests to run before pushing** (on the Actions runner everything below is installed by the workflow):
  `cd rust && cargo build --release && cargo test --release` (the first build takes a while); the Python tests in
  `tests/` belong to the frozen Python version and are no longer run. Never skip, disable or loosen a test to get green.
- **Docs and changelog.** Update the item in `docs/player-spec.md` with a "Settled while building" paragraph,
  README.md (user-facing), `docs/code-map.md` (the module's row), `docs/gotchas.md` (a lesson that would bite
  again) and a line at the top of `docs/changelog.md`, in the same commit.
- **Do not** bump the version, publish a release, merge a pull request or delete anything the user has not asked
  to delete. The version bump and release of 2.6.0 are a separate step the user starts.
- **Write to the user in full sentences**, plainly, and say what was and was not verified (no sound hardware, no
  real VST plugins, Windows and macOS only through CI, and so on).

## Suggested order

Small fixes first, then the pieces others build on, then the large features. Sizes: S (an hour or two), M (a
day), L (several days), XL (a project of its own).

| Order | Item (spec section) | Size | Depends on |
| --- | --- | --- | --- |
| 1 | 1j Lyrics tab hides the lyrics; current line level with the cover's centre (done in 2.5.1) | S | |
| 2 | 1v A song without lyrics gets the centred cover (done in 2.5.1) | S | 1j |
| 3 | 1c Play and Shuffle text centred (done for 2.6) | S | |
| 3b | 1w Hiding the pointer on Now Playing when the mouse rests (done for 2.6) | S | |
| 3c | 1x The newest shuffle choice wins (done in 2.5.1) | S | |
| 3d | 12 An error log (Show Log…, Copy Diagnostic Information) (done for 2.6) | M | |
| 3e | 1z A playback error says what went wrong in a sentence (done for 2.6) | S–M | 12 |
| 3f | 1y Get lyrics is no longer blocked by the scan's lyrics download (done for 2.6) | M | 1s |
| 3g | 1aa Recently Added keeps the date a song was added (done for 2.6) | M | |
| 3h | 1ab Deleting songs (to the Recycle Bin) and Remove from Library (done for 2.6; Delete N Songs… waits for 1k) | M | 1k |
| 3i | 1ac A search box on every page (done for 2.6, Rust app only) | M | 2 (matching) |
| 4 | 1 Outline on the turned jacket's back while scrolling (done for 2.6, Rust app only) | S–M | |
| 5 | 1b Names on the jacket's back are links (done for 2.6, Rust app only) | S | |
| 6 | 1t Songs without a composer (or genre) at the end (done for 2.6, Rust app only) | S | |
| 7 | 1u Built-in theme "Mainstream" in the style of Spotify's dark look (done for 2.6, Rust app only) | S | |
| 8 | 1q Watch Music Video (YouTube search in the browser) (done for 2.6, Rust app only) | S | |
| 9 | 1p Refresh on the Quality Check page (done for 2.6, Rust app only) | M | |
| 10 | 1r Lyrics for a whole album; 1s showing that lyrics are being downloaded (the scan's row done with 1y) | M | |
| 11 | 1f Your Stats' Details scrolls smoothly (done for 2.6, Rust app only) | M | |
| 12 | 1d Genres are links, a field of several genres split (done for 2.6, Rust app only) | M | |
| 13 | 2 Search finds artists, albums, features, parts of titles and genres (done in 2.5.4, Rust app only) | M | 1d |
| 13b | 2a Albums in the search results as covers (jackets), not text | S | 2 |
| 13c | 2b The closest genre, artist and album first in the search results ("R&B" before "Contemporary R&B") | S | 2 |
| 13d | 1ad "Tyler, the Creator" is one artist, not two (names with a comma, & or / kept whole) | S–M | |
| 13e | 1ae A list of artist names that are never split, in Settings | S | 1ad |
| 13f | 1af Watch Music Video adds "music video" to the end of its YouTube search | S | 1q |
| 13g | 1ag A long page title (a genre of several genres) no longer runs under Play and Shuffle | S | |
| 13h | 1ah Bug in 1d: a genre field separated by commas ("Country Pop, Dance, …") is split too | S | 1d |
| 13i | 1ai The lyrics start at the top for every new song (the scroll position is not kept across songs) | S | |
| 13j | 1aj The turning jacket ignores the pointer while another window is open over it | S | |
| 13k | 1ak Download synced lyrics with other names than the tags (editable title and artist, search again) | M | |
| 13l | 1al A song without lyrics opens the lyrics half on the Lyrics button (closed by default, as now), with Get lyrics in its centre | S–M | 1v |
| 13m | 1am Adding songs to moods, and moods that learn the user's meaning from those choices | M–L | |
| 13n | 1an Discs on the jacket's back: the disc number next to the album name, and the other discs' songs to choose from | M | 1, 1b |
| 13o | 1ao The Quality Check details text can be scrolled (cut off under the buttons now) | S | |
| 13p | 1ap Editing a song's lyrics: plain text, and synced lines with their times, saved as .lrc or .txt next to the song | M | 1ak, 1al |
| 13q | 1aq Removing a mood: delete a mood the user made (with a count of its songs), or hide a built-in one; no song is removed | S–M | 1am |
| 13r | 1ar Shuffle that keeps to a mood, and custom shuffle options (same mood, genre, artist, era, no repeats) | M | 1am |
| 13s | 1as Next and Previous in the Properties window: step through the songs of the list it was opened from | S–M | |
| 13t | 1at Play on an album, playlist or genre page plays in order and turns shuffle off (the page's Shuffle button still shuffles) | S | |
| 14 | 1n Merge into… narrows its list while typing (done for 2.6, Rust app only) | S | |
| 15 | 1o Rename and merge artists, albums and composers like genres | L | 1n, 1d |
| 16 | 1h Removing songs from Up Next (×, several, Clear) | M | |
| 17 | 1i Column widths of the song lists | M | |
| 18 | 1k Choosing several songs in a list | M | |
| 19 | 1e Properties with tabs, equalizer per song, Convert cover art, copyright rows | L | |
| 20 | 1l Properties of several songs at once | M | 1e, 1k |
| 21 | 1g Pasting lyrics; 1m marking a song as instrumental | M | 1e |
| 22 | 5 Full ReplayGain (scanner that writes tags) | M | |
| 23 | 7 Equalizer chosen by the output device | M | 1e (per-song EQ wins) |
| 24 | 11 Every Noise at Once genre map in For You | L | 1d |
| 24b | 13 Likes, playlists and history travel with a library on a USB drive (and Export/Import My Data) | L | 1aa |
| 24c | 14 A fidelity score and a DSP score in Playback info | M–L | 12 (wording of reasons) |
| 25 | 3 Ripping CDs and converting; 4 every encoder | XL | |
| 26 | 8 Profiles sharing one library | L | |
| 27 | 6 Open component architecture with an add-on browser | XL | |
| 28 | 10 Music on the local network | XL | |
| 29 | 9 Android version | XL | most of the above |
| 30 | 15 Updating in place, and a notice at launch when an update is out (Rust app) | M–L | |
| 31 | 16 The Mainstream layout: home chips, an icon rail with pins, a full-screen player (Rust app) | L | 1ac, 1u |
| 32 | 17 Easy customisation in Settings: font, RGB colours of the panels, panel positions (Rust app) | M | 16 |

## Where the code is, item by item

Paths are relative to the repository. "egui" is the Rust app, where the work happens; the "Tk" paths name the frozen
Python app, which is only read to see how a feature was built there.

- **1 Jacket outline** (done for 2.6, Rust app only): Tk `realhires/player_jacket.py` (`Jacket`, `_draw_songs`), egui
  `rust/crates/gui/src/jacket.rs`; core `realhires/jacket.py` / `rust/crates/core/src/jacket.rs`
  (`back_layout()`), `covers.back_picture()`. The user's screenshots showed a hard line where the scrolled list
  meets the album title, a cut edge at the bottom and a lighter rounded box behind the row under the pointer.
  Tests: `tests/test_jacket_25.py`, `jacket::tests`. The line and bands were egui's own scroll-area edge fades in
  the page's colour (now off, the songs fade into the picture through `jacket::edge_fade()`), the box 2.5's hover
  tint (now the row's number and time turn white); test `jacket::tests::jacket_26_the_back_has_no_outline_and_its_names_are_links`.
- **1b Names as links** (done for 2.6, Rust app only): the same files, with the link helpers of
  `realhires/player_stats.py` (`add_link()`, `artist_link()`, `album_link()`) and egui `leaderboard.rs` (`Link`,
  `follow()`); artists split by `musiclib.split_artists()`. Built with the helpers of the names under Now Playing's
  cover instead (`pages::Link`, `pages::artist_pieces()`, `pages::link_hover()`), so the look is theirs.
- **1c Play/Shuffle** (done for 2.6): Tk `PillButton` in `realhires/player_theme.py`, egui `pages::pill_button` in
  `rust/crates/gui/src/pages.rs`; check English and Japanese. Every egui pill button is now `pages::pill_widget()`;
  tests `tests/test_buttons_26.py` and `player::tests::buttons_26_icon_and_text_centred_in_pill_buttons`.
- **1d Genre links and split genres**: core `realhires/musiclib.py` (`genres()`, `_group_by()`, like
  `split_artists()`/`known_artists()`/`_group_by_many()`) and `rust/crates/core/src/musiclib.rs`, new
  `split_genres()`/`known_genres()`/`COMMON_GENRES` with vectors (cases: R&B, R&B/Soul, R&B/Trap, R&B & Trap, Pop Rap;Trap, Foo/Bar); Tk `AlbumPage._fill()` (`meta_l`) and `DetailsView` in
  `realhires/player_pages.py`, `PlaybackInfoWindow` in `realhires/player_windows.py`, the Genre column in
  `realhires/player_widgets.py` (`SongList`); egui `pages.rs`, `eqwin.rs` (`info_window`); renaming and merging
  in `realhires/tagedit.py` (`rename_group()`) and `tagedit.rs`; stats `realhires/stats.py`, tabs
  `realhires/smarttabs.py` (and their Rust twins).
- **1e Properties**: Tk `EditInfoWindow` (`realhires/player_windows.py`), Tag Tools and All Tags
  (`realhires/player_tagtools.py`), Cover window (`CoverWindow`), song menu `PlayerApp.song_menu()` in
  `realhires/player_gui.py`, album menu `album_menu()` in `player_pages.py`; egui `editinfo.rs`, `coverwin.rs`,
  `tagtools.rs`, `pages.rs` (`song_menu`), `player.rs` (`album_menu`). Per-song equalizer: `realhires/eq.py`,
  `realhires/playerstate.py` (player.json), `realhires/player.py` (the decoder's filter per song, gapless next),
  egui `audio.rs` (`Stages::eq`, per segment); renames through `paths_renamed()` in both apps. Convert cover
  art through `tagedit.set_cover()`; copyright tags through `probe.normalize_tags()`.
- **1f Stats Details**: Tk `StatsDetailsPage` in `realhires/player_collections.py` and `realhires/player_stats.py`;
  egui `library_pages.rs` (`stats_details_page`), `leaderboard.rs`. Measure first; a fake history can be
  written with `Library.add_play()` (see `tests/player_library.py`).
- **1g Pasting lyrics, 1m instrumental**: core `realhires/lyrics.py` (`save_lyrics()`, `write_text()`,
  `INSTRUMENTAL_LRC`, `read_lyrics_file()`), `realhires/embed.py`, and their Rust twins; `smarttabs` field
  "Instrumental"; Now Playing `LyricsView` / `NowPlayingPage` in `player_pages.py`, egui `pages.rs`.
  1m has no "Not instrumental" and never deletes a lyrics file (the user's choice).
- **1h Up Next** (done for 2.6, Rust app only, except choosing several songs, which comes with 1k): core
  `rust/crates/core/src/playqueue.rs` (`remove_upcoming()`, `clear_upcoming()`), egui `upnext.rs` (the row's ×,
  `remove_id()`, `clear_button()`, `clear_id()`), `Player::up_next_action()`, `ask_clear_up_next()`,
  `clear_up_next()` and `ConfirmAction::ClearUpNext`; tests `playqueue::tests::clear_26_empties_up_next_and_keeps_the_song_playing`
  and `player::tests::up_next_26_remove_with_the_x_and_clear`.
- **1i Column widths**: Tk `Column`/`SongList` in `player_widgets.py`, `COLUMN_DEFS` in `player_pages.py`,
  `playerstate.py` (`columns`, new `column_widths`, vectors in `python_playerstate.json`); egui `pages.rs`
  (`SongCol`, the table).
- **1j / 1v Now Playing**: Tk `PlayerApp.set_np_tab()` and `toggle_now_playing()` (`player_gui.py`),
  `NowPlayingPage.mode()` and `LyricsView._line_target()` (`player_pages.py`); egui `Player::set_np_tab()`,
  `lyrics_button()`, `np_mode()` (`player.rs`) and the lyrics view in `pages.rs`. The cause of 1j is known:
  `set_np_tab()` always sets `lyrics_hidden` to false.
- **1w Hiding the pointer** (done for 2.6): Tk `realhires/player_pointer.py` (`PointerHider`, ticked by `PlayerApp._tick()` and `show_page()`; it restores each widget's own `cursor`), egui `rust/crates/gui/src/pointer.rs` (`Player::pointer_tick()` at the end of `Player::ui()`: `set_cursor_icon(egui::CursorIcon::None)`, `request_repaint_after`); tests `tests/test_pointer_26.py` and `player::tests::pointer_26_hidden_on_now_playing_when_the_mouse_rests`.
- **1x Shuffle**: Tk `PlayerApp.play_list(shuffle=True)` and `set_shuffle()` (`player_gui.py`), the shuffle menu (`shuffle_menu()`, `shuffle_popup`); egui `Player::shuffle_list()` and `set_shuffle()` (`player.rs`) and the shuffle menu; core `PlayQueue.set_shuffle()` / `_rebuild()` (`playqueue.py`, `playqueue.rs`).
- **1y Lyrics while scanning** (done for 2.6): the app's one LRCLIB worker, core `realhires/lyricsqueue.py` / `rust/crates/core/src/lyricsqueue.rs` (`LyricsQueue`: `submit()` for the user's songs, first; `new_batch()`/`add()` for the scan's), owned by `gui.App.lyrics_queue` / `App::lyrics_queue` (`rust/crates/gui/src/app.rs`, posters in `work.rs`); the scan's row in the sidebar: Tk `Sidebar.set_lyrics()` from `gui.App.lyrics_progress()`, egui `Player::lyrics_row()` from `App::lyrics_progress()`. Tests `tests/test_lyrics_queue_26.py`, `lyricsqueue::tests`, `player::tests::lyrics_queue_26_get_lyrics_goes_first_and_the_sidebar_shows_and_stops_the_scans_lyrics`. A new lyrics download (1r's album) goes through `lyrics_queue.submit()` (the lyrics window does).
- **1z Playback errors** (done for 2.6): core `realhires/playerror.py` / `rust/crates/core/src/playerror.rs` (`classify()`, the sentences and causes, `log_text()`; vectors `python_playerror.json` from `rust/tools/gen_playerror_vectors.py`) and `applog.log_entry()`/`find_entry()`; the engines' `_post_error()` (`realhires/player.py`) and `failure()` (`audio.rs`); the LCD in `player_gui.py` (`Lcd`, `player_quality.error_tip()`) and `player.rs` (`lcd()`, `message_entry`); Show Log at an entry: `LogMixin.show_log(at=)`/`show_playback_error()`, `LogWindow.show_entry()` and `Player::show_log_at()`/`show_playback_error()`, `LogWindow::show_entry()`. Tests `tests/test_playback_errors_26.py`, `audio::tests::playback_errors_26_flac_kinds_normal_stops_and_failures_in_a_sentence`, `player::tests::playback_errors_26_a_sentence_in_the_lcd_opens_its_log_entry`. Still open from 12: the links from the lyrics and Fix windows and the Quality Check page to their log entries (`show_log(at=…)` / `show_log_at()` take any entry).
- **12 Log** (done for 2.6): core `realhires/applog.py` / `rust/crates/core/src/applog.rs` (vectors `python_applog.json`, `rust/tools/gen_applog_vectors.py`), used by both apps and both CLIs (`--log FILE`); Tk `realhires/player_log.py` (`LogMixin`, `LogWindow`), egui `rust/crates/gui/src/logwin.rs`; the buttons under About in Settings; tests `tests/test_applog_26.py` and `player::tests::log_26_show_log_and_copy_diagnostic_information`. Linking error messages to their entries: the playback error's is built by 1z; the lyrics and Fix windows' are built in 2.5.5 (`loglinks26.rs`); the Quality Check page's are still open.
- **1aa Date added** (done for 2.6): core `realhires/musiclib.py` / `rust/crates/core/src/musiclib.rs`: the column `added` of `tracks` and `Track.added`, the pure rule `date_added()` (vectors in `python_library.json` from `rust/tools/gen_player_vectors.py`), `created_ns()`, `added_of()`, `album_added()`, `recently_added()`, `Library.put()` (keeps a song's date), `refresh()` (dates new songs; a library's first reading by their files), `_date_old_songs()` / `date_old_songs()` (the migration of `LIBRARY_VERSION` 3; `REREAD_BELOW` 2); `LibraryPage.newest` (`player_collections.py`), `AlbumsPage(recent=True)`, `track_value()`/`track_sort()` "added" (`player_pages.py`); egui `LibView::new()` (`recent`), `cell_text()`/`sort_key()` `SongCol::Added` (`player.rs`); `smarttabs.field_value()` `added_days` in both cores. Tests `tests/test_date_added_26.py`, `player::tests::date_added_26_recently_added_keeps_an_edited_album_in_its_place`, `musiclib::tests::an_old_index_is_migrated_once_and_dates_are_kept`, `library_vectors.rs`. A file that leaves the library and comes back is dated again when it is seen (24b).
- **1ab Deleting songs** (done for 2.6): core `realhires/trash.py` / `rust/crates/core/src/trash.rs` (`move_to_trash()`: Windows `SHFileOperationW`, macOS NSFileManager, the freedesktop.org Trash by hand; `$REALHIRES_TRASH` for tests; `delete_songs()` with `own_sidecars()` and `left_empty()`; vectors `python_delete.json` from `rust/tools/gen_delete_vectors.py`), `PlayQueue.forget()`, `PlayerState.forget_song()`, `Library.forget()`/`hide()`/`unhide()`/`hidden()` (the table `hidden`); Tk `realhires/player_delete.py` (`DeleteMixin`: `delete_songs()`, `leave_queue()`, `remove_from_library()`, `bring_back()`; `hidden_rows()` for Settings → Library), the menus (`PlayerApp.song_menu()`, `player_pages.album_menu()`), `SongList(on_delete=)`; egui `rust/crates/gui/src/delete.rs` (`Player::ask_delete()`, `delete_songs()`, `leave_queue()`, `poll_delete()`, `remove_from_library()`, `bring_back()`, `hidden_settings_ui()`), `ConfirmAction::DeleteSongs`/`Notice`, the menus in `pages.rs`. Tests `tests/test_delete_songs_26.py`, `trash::tests`, `delete_vectors.rs`, `musiclib::tests::hidden_songs_and_forgotten_songs`, `player::tests::delete_26_delete_song_album_and_remove_from_library`. Left for 1k: "Delete N Songs…" in the menu of several chosen songs (call `delete_songs()` / `ask_delete()` with all of them). Deleting for good (2026-12-03, Rust app only): the question's checkbox "Delete the files permanently (skip the Trash)" is `ConfirmAction::DeleteSongs { permanent, permanent_text, .. }` (drawn in `Player::windows()`' confirmation, `delete::permanent_label()`/`permanent_button()`, the ticked text from `delete::question(.., How::Permanent)`), `Player::delete_songs(paths, how)` and core `trash::How`, `trash::delete_songs(paths, roots, how)` and `trash::remove_for_good()`; tests `trash::tests::deleting_songs_permanently_skips_the_trash` and `delete::tests::delete_26_permanent_delete_song_skips_the_trash_in_english_and_japanese`.
- **1ac Page search** (done for 2.6, Rust app only): the matching is the core module `rust/crates/core/src/textmatch.rs` (`fold()`, `fold_fields()`, `Query`; unit tests in it), which item 2's main search should use too (`pages.rs search_page()` still only casefolds); the box and the filtering are `rust/crates/gui/src/pagesearch.rs` (`PageSearch` as `Player::page_search`, `has_box()`, `of_count()`, `page_search_box()`, `search_row()`/`search_title()` for the headers, `filter_songs()`/`filter_items()`/`filter_albums()`/`filter_groups()`, memoised per list, library, language and words, `page_songs_shown()` for Play of the bar), used by the pages in `pages.rs`, `library_pages.rs`, `tabs.rs`, `moodpages.rs`, `foryou.rs` and `leaderboard.rs`; Esc in `Player::windows()` (`esc_clears_page_search()`, `App::has_window()`), Ctrl/Cmd+F in `Player::keys()`. Test `pagesearch::tests::page_search_26_narrows_each_page_counts_clears_and_plays_what_is_shown`; `profile_big_library` also times typing. A new page that lists things gets the box through `search_title()` or `search_row()` and its list through `filter_songs()` or `filter_items()`, and goes into `has_box()`.
- **1k / 1l Choosing several songs**: Tk `SongList.selected` (one index today) in `player_widgets.py`, egui
  `pages.rs` table; Properties for several songs already exists for albums (`common_values()`, "Several values").
  1k also adds "Delete N Songs…" (1ab) to the menu of several songs: Tk `app.delete_songs(tracks)`, egui
  `Player::ask_delete(&paths, None)`, which already take several songs ("Delete Songs").
- **1n / 1o Merge lists, renaming artists, albums and composers**: Tk `NameDialog(choices=)` in
  `player_windows.py`, `GroupPage` (`multi=kind == "genres"`), `rename_group`/`merge_groups` in
  `player_pages.py`, `realhires/player_genredrag.py`; egui `player.rs` (`ask_name_with`, the name dialog's
  choices), `pages.rs` (`kind == "genres"` in several places), `genredrag.rs`; core `tagedit.rename_group()` /
  `save_tags_each()`. 1n is done for 2.6 (Rust app only): `rust/crates/gui/src/mergelist.rs` (`NameRow`,
  `name_rows()` with `textmatch`, `new_row_text()`, `NameDialog::refresh()`/`rows()`/`taken()`, `take_keys()`,
  `choice_list()`), the dialog in `player.rs` (`NameDialog` gained `counts`, `row`, `typed`, `list`, `drawn`;
  `ask_name_choosing()`, `other_groups()`, used by `ask_merge_groups()` and by `ask_rename_group()` for composers and
  years); tests `mergelist::tests::merge_list_26_*`. 1o's artists and albums get the list through
  `ask_name_choosing()` (its "New …" row text in `new_row_text()`).
- **1p Refresh** (done for 2.6, Rust app only): egui `rust/crates/gui/src/app.rs` (`App::refresh_files()`,
  `can_refresh()`, `on_refreshed()`, `RefreshCounts`, `App::stamps`, `refresh_note`, the button in `toolbar_right()`,
  F5 and Ctrl/Cmd+R in `shortcuts()`) and `work.rs` (`Stamp`, `stamp_of()`, the stamps in `Msg::Listing`,
  `start_refresh()` and `Msg::Refreshed`, `PlotCache::forget()`); `Icon::Refresh` in `icons.rs`,
  `style::flat_icon_button_on()`. The core is unchanged (`store::stat()`, `ResultStore::lookup()` with the moved-file
  fingerprint). Test `app::tests::refresh_26_lists_again_keeps_results_and_scans_only_new_and_changed_files`.
- **1q YouTube** (done for 2.6, Rust app only): the address is core `tagedit::music_video_url()` /
  `music_video_query()` (`rust/crates/core/src/tagedit.rs`, next to `web_search_url()`; unit tests
  `tagedit::music_video_tests`); egui `rust/crates/gui/src/musicvideo.rs` (`Player::music_video_url()`,
  `can_watch_video()`, `watch_music_video()` through `web.rs`, `music_video_item()` for the song menus), the entry in
  `pages.rs song_menu_in()` after Get lyrics…, the button beside the title in `pages.rs np_block()` (`Icon::Video`,
  `NpHits::video`), Up Next's menu in `upnext.rs` (`UpNextAction::WatchVideo`, `Player::up_next_action()`). Test
  `musicvideo::tests::music_video_26_menu_entry_and_now_playing_button_open_a_youtube_search`. Playing the video
  inside the app (YouTube's embedded player in a web view) is left for later.
- **1r / 1s Lyrics downloads** (1s: at the bottom left in the sidebar's status area, with a progress bar, × to cancel, and a panel for several jobs at once): Tk `PlayerApp.get_lyrics()`, `lyrics_for_library()`, the lyrics worker of
  `gui.py` (`_lyrics_while_scanning`), the sidebar status (`Sidebar.set_status()`, see
  `player_moods._set_mood_status()`); egui `player.rs` (`lyrics_for_library`), `app.rs` (`lyrics_status`),
  `work.rs`, `moodpages.rs` (`mood_status_line`). LRCLIB's rules in CLAUDE.md and `docs/gotchas.md` hold (one request at a time).
  Built with 1y: the row of the scan's lyrics download (`Sidebar.set_lyrics()`/`lyrics_row`, egui
  `Player::lyrics_row()`, both from `lyrics_progress()`); extend it for the lyrics window's jobs (`LyricsQueue.submit()`).
- **1t Composers** (done for 2.6, Rust app only): core `musiclib.composers()` / `genres()` and `_group_by()` (Years already put "Unknown
  Year" last), Rust `musiclib.rs`; vectors `python_library.json` (`gen_player_vectors.py`); the card in
  `GroupPage` / egui `pages.rs`. Built in the egui app's grouping, not in the vector-checked core:
  `LibView::new()` moves the group to the end (`player::folder_last()`), `player::folder_label()`,
  `is_folder_group()` and `group_label()` name it, `pages.rs` `group_card()` draws it with `folder_cover()` and
  `group_item_page()` titles its page, `pagesearch.rs` `group_names()` finds it by its label, and `genredrag.rs`
  lets it be dragged but never be a drop target; tests `composers26::composers_26_*`.
- **1u Theme** (done for 2.6, Rust app only): `realhires/themes.py` `BUILTIN`, `rust/crates/core/src/themes.rs`, vectors
  `python_themes.json`, the theme name's Japanese ("Mainstream" → "メインストリーム") in `i18n/ja/00-core.json`, and the Appearance help text listing the built-in themes. Do not use Spotify's name.
  Built as the ninth `themes::BUILTIN` of the Rust core (its extra colours derived), `settings::THEMES` and the
  Theme setting's help text; the Japanese is in `i18n/ja/86-composers-theme-2.6.json`; `tests/player_additions.rs`
  compares only the first eight with Python's vectors; tests `themes::tests::theme_26_mainstream` and
  `composers26::theme_26_mainstream_chosen_in_settings_appearance`.
- **2 Search**: Tk `PlayerApp._search()` (`player_gui.py`) and `SearchPage` (`player_pages.py`); egui
  `Player::search_page()` in `pages.rs`. Put the matching in the cores with vectors. (1ac built the matching
  in the Rust core, `textmatch.rs`: use it.)
- **2a Album covers in search**: `search_page()` in `rust/crates/gui/src/pages.rs` (its Albums group already
  calls `album_card()`, so find first why the user sees text: the covers of `cover_cache.rs` for that page, or
  another search), test in `rust/crates/gui/src/search26.rs` style.
- **2b Closest genre first**: the order of `SearchHits::genres` in `rust/crates/gui/src/pagesearch.rs`
  (`search_hits()`); put the ranking (equal, starts with, whole word, contains; then more songs, then name) in the
  core next to `textmatch.rs` with unit tests, and use it for Artists and Albums too (the user agreed on 2026-12-04).
- **1ad / 1ae Artist names kept whole**: `split_artists()`, `known_artists()` and `MAYBE_SEPARATORS` in
  `rust/crates/core/src/musiclib.rs` (a whole piece that is a known artist, a built-in list like `COMMON_GENRES`,
  and the user's list), with unit tests there; the setting in `rust/crates/core/src/settings.rs` and Settings →
  Library in `rust/crates/gui/src/pages.rs`; the library grouped again when the list changes.
- **1af "music video" in the YouTube search**: `music_video_query()` in `rust/crates/core/src/tagedit.rs` and its
  `music_video_tests`, and the addresses `musicvideo.rs`'s test expects.
- **1ag Long page titles**: the header with the title and the Play/Shuffle/"…" buttons of the group, album,
  playlist and tab pages in `rust/crates/gui/src/pages.rs` (`page_title()`, `search_title()`/`search_row()` in
  `pagesearch.rs`): give the title only the width left of the buttons, cut it with "…" (`elided()`) and show the
  whole name on hover.
- **1ah Commas in genre fields**: `split_genres()`, `genre_spans()`, `known_genres_in()`, `COMMON_GENRES` and
  `renamed_genres()` in `rust/crates/core/src/musiclib.rs` (unit tests there, next to
  `split_genres_by_the_rule_of_1d`); the links (`pages::genre_links()`) follow without changes.
- **1ai Lyrics scroll per song**: the lyrics' `ScrollArea` (`id_salt("lyrics")`) in Now Playing (`pages.rs`) and
  the Lyrics panel (`app.rs`), with `lyrics_line`/`lyrics_away` reset on a change of song.
- **1aj Jacket under windows**: the jacket's hover, drag and scroll in `rust/crates/gui/src/jacket.rs` and
  `pages.rs` (`np_left()`), checked against the layer under the pointer and `App::has_window()` (`app.rs`).
- **1ak Lyrics with other names**: the Download synced lyrics window `rust/crates/gui/src/lyrics.rs`
  (`LyricsWindow`), the core's `lyrics.rs` (`Track`, `find_lyrics()`, `best_match()`) and
  `lyricsqueue.rs`; tests with the fake LRCLIB server.
- **1al Get lyrics in the lyrics half**: Now Playing's lyrics half in `rust/crates/gui/src/pages.rs` (`now_playing()`,
  `np_mode()`, 1v's centred cover for songs without lyrics), the Lyrics panel in `app.rs`, and the song menu's Get
  lyrics… (`lyrics.rs`, the core's `lyricsqueue.rs`).
- **1am Moods the user sorts**: the core's `rust/crates/core/src/moods.rs` (`mood_label()`, the learning from the
  user's examples, unit tests), the moods table of `library.sqlite` (with `paths_renamed()` and `forget_tracks()`),
  `rust/crates/gui/src/moodpages.rs` (the mood pages, drag and drop, Remove from This Mood) and the song menu
  (`pages.rs song_menu_in()`); Japanese in a new `i18n/ja/*.json`.
- **1an Discs on the jacket's back**: `jacket_back()` in `rust/crates/gui/src/jacket.rs` (the title line, the
  song list and its scroll id), `core::back_layout()`, the album's tracks and disc numbers in
  `rust/crates/core/src/musiclib.rs`; Japanese in a new `i18n/ja/*.json`.
- **1ao The Quality Check details scroll**: `dashboard()` of the Quality Check page in `rust/crates/gui/src/app.rs`
  (the Details text under the buttons, its own scroll area); a Real-Hi-Res port only where that code is still shared.

- **1ap Editing a song's lyrics**: the lyrics half of Now Playing (`rust/crates/gui/src/pages.rs`) and the lyrics window's song menu (`rust/crates/gui/src/lyrics.rs`), the lyrics writer in `rust/crates/core/src/lyrics.rs` (`.lrc` and `.txt` through a temp file); Japanese in a new `i18n/ja/*.json`.

- **1aq Removing a mood**: the moods list and a mood's page (`rust/crates/gui/src/moodpages.rs`), the moods table in `rust/crates/core/src/musiclib.rs` or `moods.rs` (hide or delete a mood, the songs' links), Settings → Moods; Japanese in a new `i18n/ja/*.json`.

- **1ar Shuffle with custom options**: the shuffle logic in `rust/crates/core` (a new module of shuffle rules over `moods.rs`, the library and the history), the shuffle button and its menu in `rust/crates/gui`, Settings → Playback for the options; Japanese in a new `i18n/ja/*.json`.

- **1as Next and Previous in Properties**: the Properties window (Edit Info) in `rust/crates/gui` (the buttons, the unsaved-edits check), the list it was opened from (`rust/crates/core` list order for albums, genres, playlists, moods and search results); Japanese in a new `i18n/ja/*.json`.

- **1at Play turns shuffle off**: the page's Play action and the playback queue in `rust/crates/gui` (`pages.rs`, `library_pages.rs`) and `rust/crates/core` (the shuffle state in `playerstate.rs`); Japanese in a new `i18n/ja/*.json`.

- **3 / 4 Ripping and converting**: new core modules; FFmpeg's encoders (`ffmpeg -encoders`) and command-line
  encoders through command templates like foobar2000's converter; reading CDs needs a library or tool per system
  (to be settled; the bundled FFmpeg has no CD input).
- **5 ReplayGain scanner**: core `realhires/replaygain.py` / `.rs` already measures (`ebur128`, table
  `loudness`); writing tags goes through `tagedit.save_tags()`.
- **6 Add-ons**: today's components are files (`dspchain.py`, `docs/components.md`); the user asked for
  "the same as foobar2000" (components that run code), with an add-on browser. Plan it as a spec section first.
- **7 EQ by device**: `audioout` device names, `eq.py` presets, Playback info; the per-song EQ of 1e wins.
- **8 Profiles**: one library, several profiles (likes, history, playlists, settings per profile); player.json and
  `library.sqlite`'s `plays` would gain a profile. Plan it as a spec section first.
- **9 Android**: Rust only; egui on Android, FFmpeg for Android, a touch-first design (the user asked for "Full
  touch friendly design"), signed APKs from CI.
- **10 Network**: settled: UPnP/DLNA (MediaServer, control point, MediaRenderer) and an HTTP/JSON interface of our
  own with a six-digit pairing code for the remote; no Chromecast or AirPlay in 2.6. Off by default, local network
  only, no new library (Python `http.server`, Rust `std::net`).
- **13 Portable library data**: `realhires/playerstate.py` (player.json), `realhires/musiclib.py` (`library.sqlite`, the `plays`, `moods`, `loudness`, `musicbrainz` tables, `rename_path()`), `realhires/store.py` (`fingerprint()`, `results.sqlite`), `settings.library_folders`, and their Rust twins; a new core module for the library's own data file and the merge rules, with vectors.
- **14 Fidelity and DSP score**: a new core module (Python `realhires/fidelity.py`, Rust `fidelity.rs`) with the
  scoring rules and vectors, fed by what the engines already report: `realhires/bitperfect.py` (`status()`,
  `Plan`, `EQ_ON`, `LOSSY_NOTE`), `realhires/audioout.py` (`status()`, `resampling_text()`, `dither_control()`),
  `realhires/replaygain.py`, the song's Quality Check verdict (`store.py` saved results), `eq.response()` for the
  equalizer's curve, `dspchain.active()`/`ffmpeg_filter()` and `vsthost.py` for the chain and plugins (a
  measured DSP score needs a test signal run through them, like the DSP chain's FFmpeg check), and the Rust twins
  (`bitperfect.rs`, `audioout.rs`, `eq.rs`, `dspchain.rs`, `vsthost.rs`). Shown in Playback info, as the
  user asked (Tk `realhires/player_audio.py` `AudioMixin`/`ControlRow`, egui `audioinfo.rs` and `eqwin.rs`
  `info_window`); nowhere else unless the user asks.
- **11 Every Noise at Once**: the data (6,291 genres, positions and colours) is bundled; the owner decided so
  (no licence stated on the site); credit it. Core `realhires/recommend.py` / `recommend.rs`, vectors
  `python_recommend.json` (`gen_recommend_vectors.py`); results deterministic and equal in both versions.

- **15 Updates**: `packaging/rust_build.sh` and `.github/workflows/build.yml` (a checksum file published with each release; no installer, settled), a new core module for the release check (version comparison, the asset for this system, the checksum; pure parts with unit tests, the request through `ureq` as in `lyrics.rs`), and in `rust/crates/gui` the notice in the sidebar's lowest line, the setting and Check for Updates Now beside About, and the helper that replaces the files after the app quits.

- **16 Mainstream layout**: `rust/crates/core/src/layout.rs` (a built-in layout and its new parts: the chips, the rail, pins; vectors kept), `rust/crates/gui/src/layoutwin.rs` (the rail as a sidebar body, Customize Layout), `library_pages.rs` (the Library start page's chips), `pages.rs` (Now Playing's full-screen view, `np_block()`), `leaderboard.rs`/`rust/crates/core/src/stats.rs` (`leaderboard()` for the most played covers), `playerstate.rs` (pins in `player.json`, `paths_renamed()`), `audioinfo.rs` (Playback info over full screen); the layout file `docs/layouts/mainstream.json`; Japanese in a new `i18n/ja/*.json`.
- **17 Easy customisation**: `rust/crates/gui/src/pages.rs` (Settings → Appearance and the theme editor), a colour picker with RGB sliders and fields (egui's own `color_edit` widgets or a small one of ours), `rust/crates/core/src/themes.rs` (the user's "My colours" theme), `layout.rs`/`layoutwin.rs` (positions), `look.rs` (the chosen font loaded from the system, with the CJK fallback); Japanese in a new `i18n/ja/*.json`.

## Open questions (ask the user before building these parts)

- 1am: moods of the user's own beyond the four, the learning method and how many examples it needs, and whether a
  song may be in several moods.
- 17: which panel colours the easy Colours list names, and whether the font list is every installed font.
- 16: how many most-played covers the rail lists, and whether full screen hides the window's title bar (create
  jacket = a playlist with its own cover, and what counts as an audiobook, were answered on 2026-12-03).
- 1e: what Convert cover art should convert (re-save as JPEG or PNG at a chosen size is our reading), and which
  tags the Proprietor and Distributor rows read.
- 3: how CDs are read on each system.
- 6 and 8: the plan, before any code.
- 14: the weight of each stage, and whether the DSP score is measured with a test signal or estimated from the
  settings (the reading itself, a score for the playback path and one for the processing, was confirmed on 2026-12-02).

Settled on 2026-12-02: 1u is called "Mainstream" ("メインストリーム"); 10 uses UPnP/DLNA and an interface of our own
with pairing, without Chromecast or AirPlay (the user left it to us; see the spec); 13 does both, the library's own
folder on the drive by default plus Export/Import My Data; 1z's song is a FLAC file; 1d never splits a known genre
such as R&B (the rule is in the spec).
Settled on 2026-12-03: 15 checks for updates at launch, on by default; it offers the update and the user chooses (no
automatic install); no separate Windows installer, the app updates the copy it runs from (the reasons are in the spec).
