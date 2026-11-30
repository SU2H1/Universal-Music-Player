# Universal Music Player 2.5: hand-over of unfinished work (2026-11-30)

This folder (`wip/2.5/`) exists only to carry unfinished work from one session to the next. **Delete the whole folder
before 2.5 is finished** (it must not be in the release commit).

## Where things are

- The product's repository is `SU2H1/Universal-Music-Player`. This branch was built in a session that could only
  push to `SU2H1/Real-Hi-Res`, so it lives there as `claude/wizardly-galileo-mz8ip2` (draft pull request
  SU2H1/Real-Hi-Res#9, "do not merge here"). It is based on Universal-Music-Player's unreleased 2.4.0 branch
  `claude/kind-goldberg-fgzok6` (commit `6a3fcf1`); check whether that branch has moved or been merged to `main` since
  and merge the newer state in.
- The user's request and the specification: section "2.5" at the end of `docs/player-spec.md` (eleven items, the
  user's words quoted under each). Every item is built in both apps (Python/Tk and Rust/egui), with Japanese texts,
  parity vectors and tests.
- `wip/2.5/BRIEF.md` is the brief the helper agents worked from (rules, how to build and test, the report format).
  Its machine paths (`/home/user/venv312`, the scratchpad, `/home/user/Real-Hi-Res/rust/target`) belong to the old
  container: set up Python 3.12 with Tk, NumPy, miniaudio and pytest again (`apt-get install python3-tk xdotool
  fonts-noto-cjk libxkbcommon-x11-0 libasound2-dev`, a venv with `--system-site-packages`), and build Rust once.

## State of the eleven items

| Item | State |
| --- | --- |
| 4. Your Stats cards, Most Played's sort and periods; 5. Quality tooltip | **merged** in this branch |
| 1. For You mixes | **merged** |
| 2. The turning jacket; 9. cover search (MusicBrainz / Google), jacket click and menu | **merged**, two CI failures open (below) |
| 7. Playback info controls; 8. ReplayGain, resampling, output format, dither | `wip/2.5/audio/` (9 patches on `86d9f2c`): both apps built, Rust GUI tests passed (34); the whole Python suite was not run after the last commits, and no report was written |
| 11d. Tag tools | `wip/2.5/tagtools/` (6 patches on `86d9f2c`, the last one is a WIP commit): both cores, the Tk windows and the egui windows exist; the Rust app test was being written; hooks and Japanese texts may be incomplete; nothing verified by the lead |
| 3. Close buttons; 10. dragging a genre onto another | `wip/2.5/library/` (3 patches on `c0804d8`, the last one WIP): the Tk side is done with tests; the Rust side (`genredrag.rs`, the X on every egui window) was in progress |
| 11a/11b. DSP chain and component files | `wip/2.5/dsp/` (2 patches on `86d9f2c`, the last one WIP): only the Python core `dspchain.py`, the chain in the Python engine and example components; no Rust, no DSP Manager, no tests seen by the lead |
| 6. Windows taskbar buttons | not started (the task text is in this file, below) |
| 11e. Layout | not started |
| 11c. VST adapter | not started (build after the DSP chain) |
| Version 2.5.0, README, CLAUDE.md, release notes, packaged READMEs, screenshots | not started |

Apply a package: `git checkout -b wt/<name> <base>` and `git am wip/2.5/<name>/*.patch`, finish and test it there,
then merge it into the working branch. Expect these merge conflicts, all mechanical: `realhires/assets/lang/ja.json`
(take either side, then `python tests/i18n_keys.py --merge` and `python rust/tools/gen_i18n_vectors.py`),
`tests/i18n_keys.py` (`PY_FILES += [...]` lines: keep both), `realhires/player_gui.py` (imports and the bases of
`class PlayerApp(TabsMixin, PlacesMixin, MoodsMixin, ForYouMixin, JacketMixin)`: keep all), and lists of menu entries
or Library entries in older tests (update the expectation, never delete the test).

The audio package must be merged before the DSP chain is finished (both change `player.filter_chain()` and
`audio::decode_args()`; the order of processing is ReplayGain, equalizer, DSP chain, VST plugins, volume, dither).

## Open CI failures on commit `1fbdd9c` (not investigated yet)

1. `tests/test_jacket_25.py::test_the_jacket_turns_over_and_covers_come_from_musicbrainz` on macOS x86_64 (Tk):
   `assert app.np_side == "songs" and j.turning()` got `('songs', None)`: on the slow runner the 360 ms turn had
   already ended when the test looked. The test must not depend on catching the turn in flight (set a long duration
   for that check, or record that a turn ran).
2. Rust `jacket::tests::the_jacket_turns_over_and_covers_come_from_musicbrainz` on Windows x64: panicked at
   `crates/gui/src/jacket.rs:613` after 180 s (both runs). Read the job log for the message; probably the same kind
   of timing, or the fake server.
3. `tests/test_covers.py::test_scrolling_the_album_grid_does_not_run_ffmpeg_again` on macOS arm64: "30 s: 108 FFmpeg
   runs, 0 queued". This test existed before 2.5 and was already unstable on that runner in 2.4 (see the 2.4 commits
   "Cover grid test: …"); check whether the sixteenth Library entry or the jacket's `back_picture()` adds FFmpeg runs.
4. Earlier, once: the Intel macOS FFmpeg download answered HTTP 429 when the push run and the pull-request run
   downloaded at the same time (not caused by the changes; commented on the pull request).

## Facts from the merged packages, for README, CLAUDE.md and the release notes

**Item 4 and 5 (stats).** Release notes: "Your Stats: every card now leads somewhere. Click Top song, Top artist, Top
album or Top genre to open Most Played with that ranking; click Your biggest day to jump to that day in the calendar;
the other cards open Details. Most Played has a new Genres ranking, a Sort by switch (Times played or Time listened;
the number it is sorted by is highlighted), and its own period control: Day, Week, Month, Year or All time, with ‹ and
› to step back and forward. Hovering a song's Quality now shows its bit rate as well as its resolution ("24-bit/96 kHz
· 2,304 kbps"), in every song list, on the playback bar's quality badge and on the Format line of Now Playing's
Details. In a small window the Rust app's playback bar no longer runs under its buttons."
CLAUDE.md: `stats.py`/`stats.rs`: `LEADERBOARD_KINDS` has "genres"; `LEADERBOARD_SORTS`; `leaderboard(..., by)` / Rust
`leaderboard_by()`; `SPAN_UNITS`, `period_span()`, `span_days()`, `span_name()`, `span_range()`, `span_title()`
(vectors in `python_leaderboard.json`). `musiclib.quality_detail()` with the bit rate; `Library.first_play()`. Tk
`player_stats.py` (`open_most_played()`, `card_target()`, `draw_segments()`, `draw_controls()`, `MostPlayedPage.step()`)
and new `player_quality.py` (`AreaTip`, `quality_tip()`, `badge_tip()`, `details_tip()`); Rust `leaderboard.rs`
(`MostState`, `CardTarget`, `segments()`, `span_nav()`, `Player::open_most_played()`/`card_click()`). The Rust LCD
shrinks to 200 px (it ran under the Like button at 1024 px). An artist's page shows album cards, so "an artist's songs"
means an album opened from it. Gotchas: egui tooltips in headless tests need the pointer still for about half a
second of frame time; a general date pattern in `00-core.json` takes week names unless the week patterns come first;
never add a `tr_text()` pattern for a bare number.

**Item 1 (For You).** Release notes: "For You: the player now makes mixes for you from the songs you like, how much
of each song you listen to, and the time you spend with it. Open For You on the Library page or in the sidebar (above
Liked Songs). You get a Favourites Mix, On Repeat (what you played most in the last 30 days), Rediscover (songs you
loved and have not played for two months), New For You (songs you have not played yet by artists, albums and genres
you like) and a Daily Mix that changes every day. A song you keep skipping sinks, a song you hear to the end rises,
recent listening counts more than old, disliked songs never appear, and no mix has more than a few songs by one
artist. Open a mix to Play or Shuffle it, or Save as Playlist to keep it as an ordinary playlist. Everything is worked
out on your computer; nothing is sent anywhere. A mix appears once it has at least five songs."
CLAUDE.md: core `recommend.py`/`recommend.rs` (`song_stats()`, `candidates()`, `mixes()`, `limit_artists()`,
`spread_artists()`, `daily_mix()`, `key()`; constants `HALF_LIFE_DAYS` 60, `PRIOR_R` 0.5, `PRIOR_N` 2, `LIKE_POINTS` 2,
`RETENTION_POINTS` 4, `TIME_UNIT` 180, `MIN_SONGS` 5, `MAX_PER_ARTIST` 4, `DAILY_PER_ARTIST` 3, `MIN_FILL` 12, sizes
50/30/30/30/40); the time term is `Σ w·seconds·r` (with the spec's `Σ w·seconds`, a song skipped a hundred times
ranked as a favourite); vectors `python3 rust/tools/gen_recommend_vectors.py` → `python_recommend.json`. Tk
`player_foryou.py` (`ForYouMixin`, `ForYouPage`, `MixPage`, `Sidebar.PLAYLISTS`), Rust `foryou.rs` (`Page::ForYou`,
`Page::Mix(id)`, `ForYouState`). The Library page has sixteen entries (README's count and
`docs/gui-player-library.png` need updating). Gotchas: compare scores only through `recommend.key()`; code that
writes plays outside `_listen_end()` must call `foryou_changed()` (Tk) or bump `history_gen` (Rust); at 1024 × 768
the egui sidebar scrolls, so tests scroll to its lower entries before clicking.

**Items 2 and 9 (jacket).** Release notes: "The cover turns over. On Now Playing, swipe the cover sideways, click one
of the two dots under it, or press ← / → with the pointer over it: the jacket turns over like a record sleeve, and its
back shows the album's songs, inside the cover's own square, over the cover mirrored and blurred. The song playing is
bold; double-click a song to play it. A click on the cover now opens the album; right-click it for Cover…, Change
Cover…, Search Cover Online and Go to Album. Search Cover Online now offers MusicBrainz…, which finds the album on
MusicBrainz and shows the covers of its releases from the Cover Art Archive (click one to see it large, then Use this
cover), or Google Images as before. It is also in the menus of songs and albums."
CLAUDE.md: core `jacket.py`/`jacket.rs` (`FLIP_MS` 360, `FADE_MS` 120, `DARKEN` 0.35, `PERSPECTIVE` 0.06, `SWIPE_PX`
60, `turn_frame()`, `drag_progress()`, `drag_finishes()`, `back_layout()`), `coverart.py`/`coverart.rs`
(`DEFAULT_SERVER` https://coverartarchive.org, `$REALHIRES_COVERART`, `MAX_RELEASES` 12, `THUMB_PX` 250, one download
at a time, never retried, 404 = no cover, 429/503 end the batch), `covers.back_picture()`; vectors `python3
rust/tools/gen_jacket_vectors.py`. Tk `player_jacket.py` (`Jacket`, `turn_picture()`, `JacketMixin`),
`player_coverart.py` (`CoverSearchWindow`); Rust `jacket.rs`, `coversearch.rs`. `$REALHIRES_NO_ANIMATION` makes the
turn instant (tests). **Still to do for the docs: credit the Cover Art Archive** in the README, the packaged READMEs
and the release notes (it is already in the search window and About). Not checked: the Tk Cover window's button row
in Japanese at 1024 px may run past the screen.

## The task text for item 6 (taskbar), as it was given to the helper that was stopped before writing anything

Windows' thumbnail toolbar (`ITaskbarList3::ThumbBarAddButtons`/`ThumbBarUpdateButtons`; clicks arrive as
`WM_COMMAND` with `HIWORD(wParam) == THBN_CLICKED` 0x1800; add the buttons after the registered message
"TaskbarButtonCreated" and again when it repeats). Python: `realhires/taskbar.py`, ctypes only (the Tk toplevel's HWND
is `GetParent(winfo_id())`; wrap its window procedure with `SetWindowLongPtrW`, keep the callback alive, restore it
before the window is destroyed, declare `argtypes`/`restype` everywhere). Rust: `rust/crates/gui/src/taskbar.rs` with
the `windows` crate the workspace already uses (`SetWindowSubclass`, a queue the app drains every frame). Split a
pure part (button states, tooltips, icon pixels, decoding the message) that is tested everywhere from the thin
Windows-only part, which must fail silently. Neither can be run on Linux: check the Rust part with `cargo check
--target x86_64-pc-windows-gnu` if possible, and write Windows-only tests that CI's Windows runner runs (attach to a
real window, send the button messages, check the callbacks). Reuse the playback bar's existing tooltip texts.

## Progress of the session that continued on 2026-11-30 (branch `claude/tender-volta-n6x67y-2.5` of SU2H1/Universal-Music-Player, PR #10)

### CI fixes (package 1)
- Rust `Player::update_library()` dropped a request made while an update ran; it now sets `lib_again` and runs again
  when the update ends (Python's `lib_again`). Test `player::tests::an_update_asked_for_while_one_runs_runs_afterwards`.
- Tk jacket test: the turn is checked right after the press/release (before Tk runs anything else).
- Rust quality tooltip test helper skips texts already on the page (linux-arm64 took Details' row for the tooltip).
- The Rust jacket test reports the cover window's summary first; on Windows it said "Could not change the cover of
  07 Song Number 7.flac: Access is denied. (os error 5)": the paused current song's FFmpeg decoder holds the file.
  Fix pending (task: release the playing song's file before a write, both engines).
- `tests/test_player_gui.py` history check prints each play's start and length (macOS x86_64 logged First Light
  twice once in 2.4.0 code; not reproduced).

### Audio (items 7 and 8), merged, reviewed and fixed
Release notes facts: ReplayGain (Settings → Playback: Off/Track/Album, pre-amp −12…+12 dB, prevent clipping; tags
incl. Opus R128, else the player's own measurement with FFmpeg's ebur128 in the background, kept in `library.sqlite`
table `loudness`; files never changed), resampling quality (Standard/High/Very high = soxr 20/28/33, swr 32/64/128
taps) and Resample to (a fixed rate when the device takes it), Output format (32-bit float default, 16/24/32-bit
integers, nearest offered), Dither (Off, TPDF default, Noise shaping), and Playback info's rows as controls (Device,
Equalizer, Gapless, ReplayGain, Resampling, Output format, Dither). After the review: "Dither is now available (and
used) on sound devices without a float format, and bit-perfect playback dithers songs the device cannot hold."
CLAUDE.md facts: core `replaygain.py/.rs`, `dither.py/.rs`, `audioout.py/.rs` (vectors `gen_audio_vectors.py` →
`python_audioout.json` etc., `audio25_vectors.rs`); Tk `player_audio.py` (`AudioMixin`, `audio_library_changed()`,
`ControlRow`), Rust `audioinfo.rs` (`AudioState`, `dither_control()`); engines: `Player._regain()`/`_rg_token`/
`wait_replaygain()`, `format_in_use()`; Rust `start_regain()`, `Engine::poll()` every frame, `regain_pending()`,
`Segment::rg_version`, `Opened::fixed`, `rate_with()`; `dither_control(format, bit_perfect, in_use)`. Gotchas: a
ReplayGain change never reads tags on the window's thread; the EQ comes before the volume on every path (integer too);
processing order ReplayGain, EQ, DSP chain, VST, volume, dither. Tests `tests/test_audio_25.py`,
`tests/test_audio_gui_25.py`, Rust `audioinfo::tests::*`, `audio::tests::*` (fixed rate with bit-perfect fallback,
EQ before volume, ReplayGain off the UI thread). A running loudness measurement is not killed on quit (like moods).

### Tag tools (item 11d), finished
Release notes (from the helper): "Tag Tools: right-click a song (or an album, artist, genre, year or composer), or
click Tag Tools… in Properties. Fill tags from file names, set a field from a pattern (such as Album artist from
%artist%), find and replace, change case, number the tracks, or rename the files from their tags. A preview shows
every change and how many files will change before anything is written. A song's menu can work on the whole list it
stands in. Renamed files keep their lyrics files, likes, playlists, colour labels, play history, moods, loudness and
saved quality results. The song that is playing is never renamed, and a name that is taken gets " (2)". Properties →
All Tags… shows every tag a file holds; in FLAC, Ogg and Opus files any field, in MP3 files the free (TXXX) fields,
can be added, edited and removed."
CLAUDE.md facts: `tagformat.py/.rs` (vectors `gen_tagformat_vectors.py` → `python_tagformat.json`,
`tagformat_vectors.rs`; `ID3_FIELDS`), `player_tagtools.py`, `tagtools.rs`; `ResultStore.rename_path()`,
`rename_files(..., cfg)` → `Library.rename_path()` (every table with a path column) and `ResultStore.rename_path()`,
then `paths_renamed()` (player state, queue, in-memory moods and loudness, history views, the engine's gapless next,
an open Properties/All Tags window). Gotchas: any new in-memory map keyed by path must be added to `paths_renamed()`
in both apps; on Windows Rust `std::fs::rename` replaces an existing file, so `move_file()` checks first. Tests
`tests/test_tagtools_25.py`, Rust `tagtools::tests::tag_tools_and_all_tags_in_the_player`. Gap left: the Rust Your
Stats/leaderboard song menus open Tag Tools without "All songs of this list" (those menus have no list).

### Writing a loaded song on Windows (found by the jacket test's diagnostics), fixed in both engines
Cause: the engine's FFmpeg keeps the song it decodes open (a paused song indefinitely; the next song once decoded for a
gapless join), and Windows refuses to replace it ("Access is denied", os error 5), also after the 5 s retry. Bug since
2.2 (Change Cover…, Properties, MusicBrainz, Tag Tools, Fix on the album you listen to). Fix: every replace, rename or
removal of an audio file goes through `embed.retrying()` / `embed::retrying()` (`Released` keeps files let go during
Fix's steps); an in-use refusal asks the hooks of `add_release_hook()`; the engines register one, stop their FFmpeg on
that file, start none while it is held, and take the song up at the position heard, paused or playing, with the next
song still set (Rust through `Engine::poll()`, woken by `Engine::set_waker()`). Tests make Linux refuse like Windows with
`add_in_use_check()` (`/proc`; macOS `lsof`, not run here): `tests/test_release_25.py`, the Rust audio test, the jacket
test. In Rust, take the next-song slot only with the buffer locked. Release notes: "On Windows you can now change the
cover or the information of the song that is playing or paused; before, that song was skipped with 'Access is denied'."

### Close buttons (item 3) and genre drag-to-merge (item 10), finished
Release notes (from the helper): "Genres can be merged by dragging, like making a folder on a phone. On the Genres page,
press a genre and move it: a see-through copy follows the pointer, and the genre under it grows a little inside a
coloured ring. Let go there, and the Merge dialog opens with both genres chosen and that genre's name filled in; the
confirmation says how many files will change. Let go anywhere else, or press Esc, and nothing happens. To merge several
at once, select them first (Select, or Ctrl-click; Cmd-click on a Mac) and drag one of them onto the target; a badge
shows how many. Every window now has a close button (X) at the right of its title bar, including Properties, Acquire
Metadata, Tag Tools and All Tags, and while Properties waits for an answer you copied from the browser, a small X beside
its note stops waiting."
CLAUDE.md facts: Tk `player_genredrag.py` (`CardDrag`: `START` 5, `EDGE` 40, `SCROLL_MS` 30, `SCROLL_STEP` 14, `GHOST`
4/5, `GROW` 17/16; `scaled()`, `translucent(img, alpha, master)`, `GHOST_ALPHA` 0.72; hooks `GroupPage.drag`,
`cancel_drag()`, `merge_dragged()`, `_fit_sub()`; `merge_groups(..., initial=)`; `PlayerApp._escape()` ends a drag
first; `AlbumGrid` cards act on button release). Rust `genredrag.rs` (`GenreDrag` = `Player::genre_drag`, `CardState`,
`genre_card()`, `genre_drag_frame()`, `merge_dragged()`, `target_painter()` with `TARGET_ROOM` 16; `DRAG_START` 5,
`EDGE` 40, `GROW` 1.06; the copy on an `Order::Tooltip` layer; cards `Sense::click_and_drag()`; `page_shown()` cancels
a drag; header buttons' width in egui temp data `("group-head-buttons", kind)`), `closebuttons.rs` (the test),
`dialogs::modal_heading()` (X on the Quality check's modal boxes). Tests `tests/test_library_25.py`,
`genredrag::tests::genres_are_dragged_onto_each_other_to_merge`, `closebuttons::every_window_has_a_close_button_that_closes_it`.
Gotchas: egui `Painter::with_clip_rect` only narrows (clone and `set_clip_rect()` to paint past a scroll area's edge);
a card half under a page header takes clicks only on its visible part, and egui keeps a grid's scroll offset when a
page is opened again; Tk 8.6 blends partly transparent photo pixels; draw a ring on a cover's edge (Tk's round_rect
corners are squarer); every new egui window needs `.open(&mut open)` and a place in the close-button test.
CI fixes after package 4: the Tk close-button test waits until a window has the keyboard focus before sending Esc
(Windows moved the focus from Properties to Acquire Metadata only a moment later); the Rust close-button test checks
the X against the title text's row (the CI runners, without the CJK fallback font, drew Playback info's X 32 px below
the window's top). The Rust quality tooltip test hovers Details' Format row only once it stands still.

### Windows taskbar buttons (item 6), built; the Windows side has run only on CI
Release notes: "On Windows, rest the pointer on the player's taskbar button: the preview now has Previous, Play/Pause
and Next buttons, so you can skip or pause without opening the window."
CLAUDE.md facts: `realhires/taskbar.py` and `rust/crates/core/src/taskbar.rs` (shared: `buttons(has_song, playing)`,
command ids 0x7A01-0x7A03, `decode_command()` takes only `WM_COMMAND` with `THBN_CLICKED`, icon size 16 px × DPI/96 up
to 96, white or black icons from polygons on a 16-unit grid, `light_taskbar()` with a missing `SystemUsesLightTheme`
= dark); `rust/crates/gui/src/taskbar.rs` (Windows side, `SetWindowSubclass` looked up at run time, the subclass only
queues, `Player::taskbar_tick()` drains every frame); vectors `rust/tools/gen_taskbar_vectors.py` →
`python_taskbar.json`, `taskbar_vectors.rs`; tests `tests/test_taskbar_25.py` (a Windows-only real-window test),
Rust `taskbar::tests::*` and `taskbar::win::tests` (Windows only). `windows` 0.62 features added: `Win32_UI_Shell`,
`Win32_UI_WindowsAndMessaging`, `Win32_System_LibraryLoader`, `Win32_System_Registry`. Gotchas: window procedures only
queue (COM calls can re-enter them); take only `THBN_CLICKED` commands (Tk treats other `WM_COMMAND` ids as menu
entries); never send `WM_DPICHANGED` with a NULL lParam to a Tk window in tests; a Python window procedure must stay
alive (`_KEEP`) and the original be restored before the window or the interpreter goes (`_LIVE`, atexit).

### Tk timers and macOS update() (found by CI after package 4)
`player_theme.guard_timers()` (installed once by the player and `gui.scanner_main()`) wraps `tk.Misc.destroy()` and
`tk.Misc.deletecommand()` so that a widget's pending `after()` timers are cancelled with it: Tkinter names callbacks by
the Python object's id and reuses names, and on the Windows runner a closed window's timer called a new Slider's
handler with no event. Test `test_a_destroyed_widgets_timers_are_cancelled_with_it`. The shared `HEADER` of
`tests/test_player_gui.run_script()` makes `update()` handle a bounded number of events on aqua only (Tk's update()
sometimes never returned on the macOS arm64 runner). The Rust Quality check Settings window is capped at the screen
and its grid scrolls both ways (the Windows runner drew a row wider). Do not build a worktree into another
checkout's `rust/target`: cargo hashes path dependencies relative to the workspace, so the two overwrite each other.

### miniaudio and the toolbar's COM (found by the Windows CI after package 5)
A miniaudio 0.11 context calls `CoInitializeEx(COINIT_MULTITHREADED)` on the thread that makes it and, when that
worked, `CoUninitialize()` on the thread that ends it. The engine thread opened the sound device and the Tk thread
sometimes closed it (a format or bit-perfect change, Quit), so the Tk thread lost a share of COM it never had: its COM
ended, `ExplorerFrame.dll` was unloaded and the taskbar toolbar's `ITaskbarList3` pointed at freed code, so Quit crashed
in its `Release` (access violation in `test_audio_gui_25` and `test_bit_perfect_playback_controls` on Windows). A
temporary CI diagnosis (commit 84e9943, removed) showed the apartment gone and the DLL unloaded right after
`MiniaudioOutput._close` on the main thread; miniaudio's own `CoInitializeEx`/`CoUninitialize` are balanced only per
context, not per thread. Fix: `player.on_audio_thread()` runs `MiniaudioOutput.devices()`, `exclusive()`, `open()` and
`close()` on one long-lived audio control thread on Windows (`SEPARATE_COM_THREAD`; `REALHIRES_AUDIO_THREAD=1` does it
elsewhere for tests; directly on that thread itself and at interpreter shutdown), so every context is made and ended on
the same thread. Safeguard: `taskbar._ThumbBar._com_alive()` compares the thread's apartment (`CoGetApartmentType`) with
the one its object was made in before every call; when COM was ended behind its back it drops the pointer without a
call, marks the toolbar dead, and `Taskbar._attach()` makes it again. Tests
`test_miniaudio_contexts_are_made_and_ended_on_one_thread_on_windows` and the Windows-only
`test_sound_devices_leave_the_toolbars_com_alone` (opens on another thread, closes on the window's, checks the apartment
and `ExplorerFrame.dll`; then a deliberate unbalanced `CoUninitialize` and the toolbar made again). The Rust app needs
nothing: cpal keeps COM per thread and undoes it only on that thread, and `audio_wasapi.rs`'s `Com` guard is scoped.
CLAUDE.md gotcha: on Windows never make or end a miniaudio context outside `MiniaudioOutput`'s public methods (they go
through `on_audio_thread()`); a context ended on another thread than the one that made it ends that thread's COM.

### The DSP chain and its components (package 6 finished)
Release-notes paragraph: "DSP Manager: shape the sound with a chain of effects that runs after the equalizer. Open it
from Settings → Playback, from the DSP row of Playback info, or by right-clicking the equalizer button. Thirteen effects
come with the player: Crossfeed for headphones, Stereo width, Bass boost, Treble, Compressor, Limiter, Volume leveller,
Mono, Swap left and right, Balance, Subsonic filter, Echo and Gain. Add them, switch each on or off, drag them into the
order you like, and set them with sliders. Save chains as presets, and export or import them to share. Anyone can write
new effects as small JSON files (docs/components.md explains how). Use Import component… or drop the file into the
components folder; the player checks every file, and no file can run a program."

CLAUDE.md facts. Core `realhires/dspchain.py` / `rust/crates/core/src/dspchain.rs`: `BUILTIN` (13 components),
`check_component()` (full-sentence reasons, `ComponentError`), `parse_template()`/`render()`, `ALLOWED_FILTERS` (name →
options with ranges, fixed options, ensured options; `pan` has its own grammar `parse_pan()`), `TEMPLATE_CHARS`,
`clean_chain()`, `MAX_CHAIN` 16, `MAX_PRESETS` 100, `MAX_FILE_BYTES` 1 MB, `ECHO_MAX_MS` 1000, `ffmpeg_filter()`,
`ffmpeg_filters()` (`ffmpeg -filters` asked once; components using a missing filter are shown "not in this FFmpeg"),
`active()`, `summary()`, the components folder `components` in `data_dir()` (`$REALHIRES_COMPONENTS`),
`load_components()`, `import_component()`, `delete_component()`, chain files `export_chain()`/`import_chain()`; formats
`universal-music-player-component` and `universal-music-player-dsp-chain`; player.json key `dsp` =
`{on, chain, presets, vst}` (params kept sorted by key: compare chains through `clean_state()`). Rust also has
`eq_filter()` (Python's `eq.ffmpeg_filter()` text). Vectors `python3 rust/tools/gen_dspchain_vectors.py` →
`python_dspchain.json`, `dspchain_vectors.rs` (rerun after changing `dspchain.py` or `docs/components/*.json`).
Engines: Python `filter_chain(dsp=)`, `chain_changes(dsp=)`, `dsp_changes()`, `Player.set_dsp()` (restarts the song at its
position after 80 ms), `dsp_error` (a chain FFmpeg refuses plays the song without it; cleared when the song fails without
it too), `_dsp_used()`, `_dsp_refused()`, `_restart_soon()`; the chain counts as changing the samples for dither and the
Bit-perfect line ("The DSP chain is on, so the samples are changed.", `audioout.status(more=)`); the VST place (11c) is
after it. Rust `Engine::set_dsp()`/`dsp_error()`/`restart_pending()`, `Stages::{eq,dsp}`, `Segment::eq_ffmpeg` (while
the chain is on the equalizer runs in FFmpeg before it, natively otherwise; the callback skips the frames FFmpeg
already equalised by a per-frame `eq_done` flag), `native_eq()`, `refuse_dsp()`, `RESTART_DELAY` 80 ms. Tk
`realhires/player_dsp.py`: `DspMixin` (`components`, `component_problems`, `dsp_filters`, `apply_dsp`, `dsp_changed`,
`dsp_summary`, `dsp_row`, `open_dsp`, `reload_components`) and `DspManager`; egui `rust/crates/gui/src/dspwin.rs`: `Dsp`,
`DspWindow`, `row_text()` (thread-local `KNOWN`), `Player::open_dsp`/`apply_dsp`/`dsp_changed`/`import_component_path`/
`import_chain_path`/`export_chain_path`/`load_dsp_preset`/`save_dsp_preset`; the egui window's questions (preset name,
Delete…, Remove…) are a row inside it. Opened from Settings → Playback, Playback info's DSP row ("3 active", DSP
Manager…) and the equalizer button's right-click (tooltip "Equalizer (right-click: DSP Manager)"). `docs/components.md`
for authors (also lists the extension points: themes, tabs, components and chain presets, layouts, VST); its examples are
in `docs/components/` and tested. Japanese `i18n/ja/76-dsp-2.5.json` (54 patterns for the check sentences). Tests
`tests/test_dsp_25.py` (incl. `test_real_ffmpeg_accepts_every_builtin_and_example_and_each_allowed_option`),
`dspchain_vectors.rs`, the Rust engine and Manager tests, the DSP row in `test_audio_gui_25.py`. Gotchas: keep a reference
to a Tk menu's `StringVar` (else the menu shows empty); an egui window holding a ScrollArea can lay out short when no
further frame comes, so size its lists to the screen; `egui::Button::selectable` with `min_size` centres its text (add
`Atom::grow()`); a Rust gapless test whose first song is shorter than the 2 s decode buffer races `set_next()`. Not
verified: CI's static FFmpeg builds (the FFmpeg test runs there), real sound hardware.

### A layout of your own (package 7 finished)
Release-notes paragraph: "A layout of your own: open Settings → Appearance → Layout, or right-click the sidebar and
choose Customize Layout…. Put the sidebar on the left or the right and drag its edge to make it wider; put the playback
bar at the top or the bottom; show Now Playing's cover on the left or the right; choose comfortable or compact rows for
song lists; and choose the page the app opens on: Library, the page you had open last, or any entry. In Customize
Layout, tick the entries the sidebar and the Library page should show, and drag them (or use Up and Down) into the order
you like. Reset layout goes back to the default, and Export layout…/Import layout… share a layout as a file. New
playlists, tabs and entries from later versions always appear next to their neighbours, so nothing can go missing."

CLAUDE.md facts. Core `realhires/layout.py` / `rust/crates/core/src/layout.rs`: `clean_layout`, `arrange` (the merge
rule: an entry the layout does not know comes right after the one before it in the default order, never hidden), `rows`,
`shown_sidebar`, `shown_foot`, `shown_library`, `move`/`move_entry`, `move_to`, `set_shown`, `set_value`, `rename_tab`,
`start_choices`, `start_page`, `clean_last`, `layout_text`, `parse_layout`, `import_layout`, `export_layout`; tables
`SIDEBAR`, `FOOT`, `LIBRARY`, `ALWAYS` (Library and Settings always shown; Quality Check can be hidden, not moved; the
headings are entries, and a heading with nothing shown under it is not drawn). player.json `layout` (`sidebar_order`,
`sidebar_hidden`, `sidebar_side`, `sidebar_width` 180–360 default 220, `bar`, `library_order`, `library_hidden`,
`cover`, `rows`, `start`) and `last_page` (the sidebar entry of the last page shown; Settings, Now Playing and Search
never). Layout file `{"format": "universal-music-player-layout", "version": 1, "layout": {…}}`, at most 64 KB. Vectors
`python3 rust/tools/gen_layout_vectors.py` → `python_layout.json`, `layout_vectors.rs`. Tk `realhires/player_layout.py`
(`LayoutMixin`, `LayoutWindow`, `EntryList`, `LayoutSection`; `place_sidebar()`/`place_bar()`, `remember_page()` in
`show_page`, `app.row_height()`, `SongList.set_row_height()` (Comfortable 32 px, Compact 24 px), errors in
`app.layout_message`); egui `rust/crates/gui/src/layoutwin.rs` (the sidebar body moved there, `p.layout_ui.sidebar_rect`,
`Player::song_row_h()` 30/22 px; the width is saved only after a real drag of the edge). The Tk sidebar gained a
Playlists entry (as Rust had), and the Rust default sidebar width is 220 px (was 224). Now Playing with the cover on the
right puts the back link in the cover's half. Settings → Appearance → Layout, and Customize Layout… on a right-click of the
sidebar (the last item of a playlist's or tab's own menu). Japanese `i18n/ja/79-layout-2.5.json`. Tests
`tests/test_layout_25.py`, `layoutwin::tests::a_layout_of_your_own_applied_at_once_kept_and_shared`, both close-button
tests. Gotchas: a new sidebar or Library page entry must be added to `layout.SIDEBAR`/`LIBRARY` in both cores and to the
apps' key↔page maps (Tk `ICONS`/`page_entry()`, Rust `entry_page()`/`page_entry()`/`entry_icon()`); tests must never
hard-code the sidebar's width or side (`p.layout_ui.sidebar_rect`, Tk `app.sidebar.winfo_*`). Not verified: Windows and
macOS (CI), the Tk sidebar right-click outside X11 (the tests call the menu directly there).

### The VST adapter (package 8 finished)
Release-notes paragraph: "VST plugins: you can now add VST 2.4 effect plugins to the sound. Open the DSP Manager,
choose Add VST plugin… and pick the plugin file (.dll on Windows, .vst or .dylib on macOS, .so on Linux). Because a
plugin is a program, the player asks first and tests it in a separate process; a plugin that crashes, hangs or is not a
stereo effect is refused with the reason. Added plugins run after the DSP chain, in the order you set; switch each on or
off, drag or move them with Up and Down, and set their controls with sliders that show the plugin's own names and
values. Settings are kept between starts. VST3 plugins, instruments and the plugins' own windows are not supported. VST
is a trademark of Steinberg Media Technologies GmbH."

CLAUDE.md facts. Hosts written against the VST 2.4 ABI only (no SDK header): `realhires/vsthost.py` (ctypes) and
`rust/crates/core/src/vsthost.rs` (`libloading` 0.8.9, ISC, already in Cargo.lock): entry `VSTPluginMain`, else `main`
or `main_macho`; the host callback answers the version 2400, rate, block size (`BLOCK_FRAMES` 512), process level (2
while processing, 1 otherwise), vendor "SU2H1", product "Universal Music Player", the app's version and the language,
0 otherwise; `.dll`, `.so`, `.dylib` and `.vst` bundles (Info.plist), `.vst3` refused. The check runs in a separate
process: `PROBE_ARG` `--vst-probe PLUGIN ANSWER.json` reaches `gui.main()` (frozen) / `python -m realhires.vsthost`
(source) / `main.rs` (Rust); the answer goes to a file (a windowed program may have no stdout); `PROBE_TIMEOUT_S` 30;
it checks the file and its first bytes (system, processor), the entry, `'VstP'`, effect (not instrument or shell), at
least 2 in and 2 out, `processReplacing`, finite output for `TEST_FRAMES` of noise; every failure is a full sentence
(`CRASHED`, `HUNG`, …); the check runs in a thread in both apps. A plugin whose file size or time (`stamp`) changed is
checked again before it is loaded; the load guard file `vst-loading` beside player.json makes the start after a crash
while loading plugins switch them all off and say why. Processing: each plugin that is on gets float32 stereo blocks of
at most 512 frames in the decode thread, after the FFmpeg chain, before the volume and dither; every call goes through
the rack's lock; a rate change suspends, sets rate and block size, resumes; seeks and new songs keep the plugins; a
change restarts the song after 80 ms, nothing when the rack is unchanged (`Rack.version`); NaN output becomes 0 (±inf
±1); libraries are never unloaded while the app runs; plugin latency (`initialDelay`) is ignored. Bit-perfect: applied
and dithered, the line says "VST plugins are on (names), so the samples are changed."; Rust runs the equalizer in FFmpeg
while a plugin is on. State `dsp.vst` = `[{path, on, params, chunk, name, vendor, stamp}]`, `dspchain.clean_vst()` (both;
`MAX_VST` 16, values 0..1, chunk only valid base64; the chunk is restored first, then the values); a missing file shows
"(not found)". DSP Manager: plugins after the chain in Active ("VST plugins" heading in egui), switch, Up/Down, drag among
the plugins, Remove, sliders with the plugin's names and value texts and Reset; Available's "VST plugins" group with its
note and Add VST plugin…; the question `QUESTION`; DSP on switches the plugins too and Playback info's DSP row counts
them. Tk `realhires/player_vst.py` (`VstMixin`), egui `rust/crates/gui/src/vstwin.rs` (`pick_vst()` reads the test queue
`CHOSEN`, so tests never open a dialog). "VST is a trademark of Steinberg Media Technologies GmbH" (`vsthost.TRADEMARK`)
is in About in both apps and must be in the README. Japanese `i18n/ja/77-vst-2.5.json`. Tests: `tests/vst/gain.c` (our own
gain plugin, plus refusal cases from `tests/vst_plugins.py`), built at test time with cc, gcc, clang or cl and skipped
without one; `tests/test_vst_25.py`, `rust/tools/gen_vst_vectors.py` → `python_vsthost.json` (cross-host samples; needs a
C compiler), `vsthost_vectors.rs`, `audio::tests::vst_plugins_run_after_the_chain_stay_loaded_and_dither_with_bit_perfect`,
`vstwin::tests::vst_plugins_in_the_dsp_manager`; the Rust tests' probe child is their own test binary with
`--exact <path>::probe_child` and `REALHIRES_VST_PROBE_CHILD`; `vsthost::test_plugins::build()` builds the C plugin for
both crates. Gotchas: never write over a loaded plugin file in place (the code being run changes and the app segfaults;
tests delete the file first); never call a rack method while holding the engine lock (lock order rack → engine); a
plugin that crashes while processing still crashes the app (it runs in-process). Not verified: Windows `.dll` and macOS
`.vst`/`.dylib` loading (CI), real third-party plugins, `--vst-probe` inside the frozen packages.
