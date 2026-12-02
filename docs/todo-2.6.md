# The 2.6 to-do list: a brief for each run

This file is for whoever builds the 2.6 items, above all Claude Code started by `@claude` on GitHub
(`.github/workflows/claude.yml`), which has no memory of the conversations in which the items were asked for.
Everything the user said is in `docs/player-spec.md`, section "2.6" (each item quotes the user and records the
answers they gave); this file says how to work on the items, where the code is, what each one depends on and how
to know it is done. The checklist the user follows is issue #13; the spec lives on the branch
`claude/tender-volta-n6x67y-2.6` (pull request #14). Nothing here has been built yet (2026-12-01).

## How to work on an item

- **One item per run.** Read its section of `docs/player-spec.md` in full, and the "Settled while building"
  paragraphs of earlier versions it builds on. Read `CLAUDE.md` first: its standing instructions hold for every
  run (keep README.md and CLAUDE.md current, keep the Rust port equal to the Python version, Japanese for every
  new text, parity vectors for shared maths and data, tests that also hold at 1024 × 768).
- **Both apps.** Every item is built in the Python/Tk app (`realhires/player_*.py`) and the Rust/egui app
  (`rust/crates/gui/src/`), with shared logic in the cores (`realhires/*.py`, `rust/crates/core/src/*.rs`) and
  vectors from `rust/tools/gen_*_vectors.py` when the cores change. The only exception is the Android version (9),
  which is Rust only.
- **Texts.** Write every new text in English through `tr()` / `tr!()`, add its Japanese to a new
  `i18n/ja/8x-<part>-2.6.json`, then `python3 tests/i18n_keys.py --merge` and
  `python3 rust/tools/gen_i18n_vectors.py`. `i18n/GLOSSARY.md` holds the wording.
- **Tests to run before pushing** (on the Actions runner everything below is installed by the workflow):
  `xvfb-run -a -s "-screen 0 1600x1000x24" python -m pytest -q -p no:cacheprovider tests` (about 6 minutes),
  `cd rust && cargo build --release && cargo test --release` (the first build takes a while), and for layout
  checks also `-s "-screen 0 1024x768x24"`. Never skip, disable or loosen a test to get green.
- **Docs and changelog.** Update the item in `docs/player-spec.md` with a "Settled while building" paragraph,
  README.md (user-facing) and CLAUDE.md (layout rows, gotchas, changelog line) in the same commit.
- **Do not** bump the version, publish a release, merge a pull request or delete anything the user has not asked
  to delete. The version bump and release of 2.6.0 are a separate step the user starts.
- **Write to the user in full sentences**, plainly, and say what was and was not verified (no sound hardware, no
  real VST plugins, Windows and macOS only through CI, and so on).

## Suggested order

Small fixes first, then the pieces others build on, then the large features. Sizes: S (an hour or two), M (a
day), L (several days), XL (a project of its own).

| Order | Item (spec section) | Size | Depends on |
| --- | --- | --- | --- |
| 1 | 1j Lyrics tab hides the lyrics; current line level with the cover's centre | S | |
| 2 | 1v A song without lyrics gets the centred cover | S | 1j |
| 3 | 1c Play and Shuffle text centred | S | |
| 3b | 1w Hiding the pointer on Now Playing when the mouse rests | S | |
| 3c | 1x The newest shuffle choice wins | S | |
| 3d | 12 An error log (Show Log…, Copy Diagnostic Information) | M | |
| 3e | 1z A playback error says what went wrong in a sentence | S–M | 12 |
| 3f | 1y Get lyrics is no longer blocked by the scan's lyrics download | M | 1s |
| 3g | 1aa Recently Added keeps the date a song was added | M | |
| 3h | 1ab Deleting songs (to the Recycle Bin) and Remove from Library | M | 1k |
| 3i | 1ac A search box on every page | M | 2 (matching) |
| 4 | 1 Outline on the turned jacket's back while scrolling | S–M | |
| 5 | 1b Names on the jacket's back are links | S | |
| 6 | 1t Songs without a composer (or genre) at the end | S | |
| 7 | 1u Built-in theme "Mainstream" in the style of Spotify's dark look | S | |
| 8 | 1q Watch Music Video (YouTube search in the browser) | S | |
| 9 | 1p Refresh on the Quality Check page | M | |
| 10 | 1r Lyrics for a whole album; 1s showing that lyrics are being downloaded | M | |
| 11 | 1f Your Stats' Details scrolls smoothly | M | |
| 12 | 1d Genres are links, a field of several genres split | M | |
| 13 | 2 Search finds artists, albums, features, parts of titles and genres | M | 1d |
| 14 | 1n Merge into… narrows its list while typing | S | |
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
| 24c | 14 A fidelity score and a DSP score (Playback info, LCD, DSP Manager, Equalizer) | M–L | 12 (wording of reasons) |
| 25 | 3 Ripping CDs and converting; 4 every encoder | XL | |
| 26 | 8 Profiles sharing one library | L | |
| 27 | 6 Open component architecture with an add-on browser | XL | |
| 28 | 10 Music on the local network | XL | |
| 29 | 9 Android version | XL | most of the above |

## Where the code is, item by item

Paths are relative to the repository. "Tk" is the Python app, "egui" the Rust app.

- **1 Jacket outline**: Tk `realhires/player_jacket.py` (`Jacket`, `_draw_songs`), egui
  `rust/crates/gui/src/jacket.rs`; core `realhires/jacket.py` / `rust/crates/core/src/jacket.rs`
  (`back_layout()`), `covers.back_picture()`. The user's screenshots showed a hard line where the scrolled list
  meets the album title, a cut edge at the bottom and a lighter rounded box behind the row under the pointer.
  Tests: `tests/test_jacket_25.py`, `jacket::tests`.
- **1b Names as links**: the same files, with the link helpers of `realhires/player_stats.py` (`add_link()`,
  `artist_link()`, `album_link()`) and egui `leaderboard.rs` (`Link`, `follow()`); artists split by
  `musiclib.split_artists()`.
- **1c Play/Shuffle**: Tk `PillButton` in `realhires/player_theme.py`, egui `pages::pill_button` in
  `rust/crates/gui/src/pages.rs`; check English and Japanese.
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
- **1h Up Next**: core `realhires/playqueue.py` (`remove_upcoming()`), Tk `PlayerApp.up_next_menu()` and
  `SongList(on_move=)`, egui `upnext.rs` and `Player::up_next_action()`.
- **1i Column widths**: Tk `Column`/`SongList` in `player_widgets.py`, `COLUMN_DEFS` in `player_pages.py`,
  `playerstate.py` (`columns`, new `column_widths`, vectors in `python_playerstate.json`); egui `pages.rs`
  (`SongCol`, the table).
- **1j / 1v Now Playing**: Tk `PlayerApp.set_np_tab()` and `toggle_now_playing()` (`player_gui.py`),
  `NowPlayingPage.mode()` and `LyricsView._line_target()` (`player_pages.py`); egui `Player::set_np_tab()`,
  `lyrics_button()`, `np_mode()` (`player.rs`) and the lyrics view in `pages.rs`. The cause of 1j is known:
  `set_np_tab()` always sets `lyrics_hidden` to false.
- **1w Hiding the pointer**: Tk `NowPlayingPage` (`player_pages.py`, its `<Motion>` bindings and an `after()` timer; restore each widget's own `cursor`), egui the Now Playing page in `pages.rs` / `player.rs` (`ui.ctx().set_cursor_icon(egui::CursorIcon::None)`, `request_repaint_after`).
- **1x Shuffle**: Tk `PlayerApp.play_list(shuffle=True)` and `set_shuffle()` (`player_gui.py`), the shuffle menu (`shuffle_menu()`, `shuffle_popup`); egui `Player::shuffle_list()` and `set_shuffle()` (`player.rs`) and the shuffle menu; core `PlayQueue.set_shuffle()` / `_rebuild()` (`playqueue.py`, `playqueue.rs`).
- **1y Lyrics while scanning**: egui `App::download_lyrics_now()`, `scan_lyrics_busy()`, `scan_lyrics_counts` (`rust/crates/gui/src/app.rs`), the worker in `work.rs`; Tk `gui.py` (`_lyrics_while_scanning`, `download_lyrics()`).
- **1z Playback errors**: egui `audio.rs` (the decoder's stderr, about line 956–1057), the LCD in `player.rs`; Tk `realhires/player.py` (the decoder's errors) and the LCD in `player_gui.py`.
- **12 Log**: new core module (Python `realhires/applog.py`, Rust `applog.rs`) used by both apps and the CLI; `store.data_dir()` for the folder; Settings → About in both apps.
- **1aa Date added**: core `realhires/musiclib.py` (`Track`, `Library.refresh()`, `update_file()`, `rename_path()`, `LIBRARY_VERSION`) and `musiclib.rs`; `LibraryPage` (`self.newest`) in `player_collections.py`; `smarttabs.field_value()` `added_days` and its Rust twin; the Recently Added page in both apps.
- **1ab Deleting songs**: the song and album menus (`PlayerApp.song_menu()`, `player_pages.album_menu()`; egui `pages.rs song_menu()`, `Player::album_menu()`), `embed.retrying()` and the release hooks (2.5), `musiclib` (forgetting a song), `playerstate` (likes, labels, playlists), `PlayQueue` (Up Next); a new core helper for moving files to the Trash on each system.
- **1ac Page search**: the page headers in `player_pages.py`/`player_collections.py`/`player_tabs.py` (Tk) and `pages.rs`/`library_pages.rs`/`tabs.rs` (egui); filtering in `SongList` / the song tables and the card grids (`AlbumGrid`, `cached_list()`); the matching shared with item 2 in the cores.
- **1k / 1l Choosing several songs**: Tk `SongList.selected` (one index today) in `player_widgets.py`, egui
  `pages.rs` table; Properties for several songs already exists for albums (`common_values()`, "Several values").
- **1n / 1o Merge lists, renaming artists, albums and composers**: Tk `NameDialog(choices=)` in
  `player_windows.py`, `GroupPage` (`multi=kind == "genres"`), `rename_group`/`merge_groups` in
  `player_pages.py`, `realhires/player_genredrag.py`; egui `player.rs` (`ask_name_with`, the name dialog's
  choices), `pages.rs` (`kind == "genres"` in several places), `genredrag.rs`; core `tagedit.rename_group()` /
  `save_tags_each()`.
- **1p Refresh**: Tk `realhires/gui.py` (`App`, sources, `list_source()`, `lookup_saved()`, `start_scan()`),
  egui `rust/crates/gui/src/app.rs` and `work.rs`.
- **1q YouTube**: `tagedit.web_search_url()` style URL building, `PlayerApp.open_url()` (Tk) and `web.rs`
  (egui; fakes under `cfg(test)`, so tests never open a browser).
- **1r / 1s Lyrics downloads** (1s: at the bottom left in the sidebar's status area, with a progress bar, × to cancel, and a panel for several jobs at once): Tk `PlayerApp.get_lyrics()`, `lyrics_for_library()`, the lyrics worker of
  `gui.py` (`_lyrics_while_scanning`), the sidebar status (`Sidebar.set_status()`, see
  `player_moods._set_mood_status()`); egui `player.rs` (`lyrics_for_library`), `app.rs` (`lyrics_status`),
  `work.rs`, `moodpages.rs` (`mood_status_line`). LRCLIB's rules in CLAUDE.md hold (one request at a time).
- **1t Composers**: core `musiclib.composers()` / `genres()` and `_group_by()` (Years already put "Unknown
  Year" last), Rust `musiclib.rs`; vectors `python_library.json` (`gen_player_vectors.py`); the card in
  `GroupPage` / egui `pages.rs`.
- **1u Theme**: `realhires/themes.py` `BUILTIN`, `rust/crates/core/src/themes.rs`, vectors
  `python_themes.json`, the theme name's Japanese ("Mainstream" → "メインストリーム") in `i18n/ja/00-core.json`, and the Appearance help text listing the built-in themes. Do not use Spotify's name.
- **2 Search**: Tk `PlayerApp._search()` (`player_gui.py`) and `SearchPage` (`player_pages.py`); egui
  `Player::search_page()` in `pages.rs`. Put the matching in the cores with vectors.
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
  (`bitperfect.rs`, `audioout.rs`, `eq.rs`, `dspchain.rs`, `vsthost.rs`). Shown in Playback info (Tk
  `realhires/player_audio.py` `AudioMixin`/`ControlRow`, egui `audioinfo.rs` and `eqwin.rs` `info_window`), the LCD
  (`player_gui.py`, `player.rs`, the quality tooltip of `player_quality.py`), the DSP Manager (`player_dsp.py`,
  `dspwin.rs`) and the Equalizer window (`player_windows.py`, `eqwin.rs`).
- **11 Every Noise at Once**: the data (6,291 genres, positions and colours) is bundled; the owner decided so
  (no licence stated on the site); credit it. Core `realhires/recommend.py` / `recommend.rs`, vectors
  `python_recommend.json` (`gen_recommend_vectors.py`); results deterministic and equal in both versions.

## Open questions (ask the user before building these parts)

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
