# Real-Hi-Res 2.0 music player: shared specification

Both desktop apps (Python/Tkinter `realhires/gui.py` + new modules, and Rust/egui `rust/crates/gui`) implement this
specification, so they behave the same. The maths and data live in the shared core modules, which both versions
already have and which are checked against each other: `eq` (equalizer), `playqueue` (shuffle/repeat queue),
`playerstate` (`player.json`: likes, volume, modes, EQ, last song), `musiclib` (`library.sqlite`: the tag index of
the library folders), `embed` (lyrics inside MP3/FLAC files) and `lyrics` (LRCLIB, with `lyrics_save_as`).

## What the user asked for (2026-11-24)

The app becomes a music player that looks similar to Apple Music, with SF Pro Display Bold for headings (SF Pro on
macOS from the system; Windows and Linux use a similar font, Inter, bundled under the SIL Open Font License; the user
can choose another font in Settings). Every function the app has today (scan for fake files, Fix, lyrics download,
saved results, all settings) is reached from Settings. The Now Playing view shows the album picture on the left and
the lyrics on the right; without lyrics the cover is centred. Songs can be liked. The playback info is easy to see,
and clicking it shows the track info and the decoder. Shuffle offers: Off, Songs in this list, All songs in the
library, Same genre, Same artist, Same album. Repeat offers: Off, Repeat song, Repeat album, Stop after this song.
There is a graphic and a parametric equalizer. Lyrics can be downloaded as the scan goes, and saved as an .lrc file,
inside the audio file, both, or as plain lyrics inside the file (`lyrics_save_as`, already in the core).

## Window

- **Sidebar** (left, about 220 px, slightly darker than the content): a Search box at the top; the heading
  "Library" with Recently Added, Artists, Albums, Songs, Genres; the heading "Playlists" with Liked Songs; at the
  bottom Settings, and a one-line status while the library index is being updated ("Updating the library: 120 of
  500 songs").
- **Playback bar** (top, about 64 px): left the buttons Shuffle, Previous, Play/Pause, Next, Repeat; in the middle
  the "LCD": a rounded panel with a 44 px cover, the title (bold), "Artist — Album" (grey), a thin seek bar
  (click or drag to seek) with the elapsed time on the left and the remaining time ("-1:23") on the right, and a
  quality badge ("Hi-Res Lossless", "Lossless", or the codec and bit rate, `musiclib.quality()`); right: the heart
  (like the current song), Lyrics (toggles the Now Playing view), Up Next (toggles the queue panel), EQ (opens the
  equalizer window), and the volume: a speaker icon (click mutes) and a slider. When nothing plays, the LCD shows
  the app name in grey and Previous, Next and the heart are disabled (volume, EQ, Lyrics and Up Next stay usable);
  Play then plays the songs of the page shown.
- **Icons** are drawn as vector shapes (Tk Canvas, egui painter), never emoji or rare Unicode symbols, which several
  Linux fonts cannot show. A mode that is on (shuffle not off, repeat not off) is drawn in the accent colour; repeat
  song adds a small "1", stop after this song draws a small square.
- **Shuffle button**: a click opens a menu with the six modes as radio items (labels from
  `playqueue.SHUFFLE_LABELS` / `shuffle_label()`); choosing one calls `PlayQueue.set_shuffle()` and saves it in the
  player state. **Repeat button**: the same with the four repeat modes (`REPEAT_LABELS` / `repeat_label()`). The
  tooltip names the current mode. "Stop after this song" is never saved (the core already drops it on load).
- **Pages** in the content area:
  - Recently Added: album cards, newest first (the newest `mtime_ns` of an album's tracks).
  - Albums: album cards in `musiclib.albums()` order. A card is the square cover (rounded corners), the album title
    (bold) and the artist (grey) below it. Clicking a card opens the album page.
  - Album page: the cover (about 220 px) on the left; on the right the title (large, bold), the artist (accent
    colour), "Genre · Year" (grey), the buttons Play and Shuffle (accent filled), then the track list: number, title,
    a heart for liked songs, the duration, and at the end "N songs, M minutes". Double-click (or Enter) plays from
    that song with the album as the list.
  - Artists: the artists (`musiclib.artists()`) as a list; choosing one shows its albums as cards, with Play and
    Shuffle for all its songs.
  - Songs: a table (Title, Artist, Album, Genre, Time, Quality, and a heart column); a click on a column heading
    sorts by it; double-click plays from that song with the shown rows as the list.
  - Genres: the genres (`musiclib.genres()`); choosing one shows its songs as the table above.
  - Liked Songs: the liked songs as the table above (`PlayerState.liked`, library order).
  - Search: typing in the sidebar's Search box (after a 200 ms pause) shows the albums and songs whose title, artist,
    album or genre contains the text (case-folded); clearing it returns to the page before.
  - Now Playing (the Lyrics button, or a click on the LCD's cover): the cover on the left half (as large as fits, at
    most 480 px) and the lyrics on the right. Synced lyrics (`embed.lrc_entries()`): every line, the current one
    (the last line whose time is not after the position) bold in the text colour, the others grey; the view scrolls
    smoothly to keep the current line about a third from the top unless the user scrolled in the last 3 s; a click
    on a line seeks there. Plain lyrics: the text, scrollable. No lyrics: the cover centred with the title and artist
    under it, and a button "Get lyrics" that downloads them for this song (the lyrics window, one song). The lyrics
    are found with `lyrics.read_lyrics_file()` (an .lrc/.txt next to the song, else the lyrics inside the file).
  - Settings (see below) and Quality check (the 1.x scanner UI, unchanged, with all its functions).
- **Up Next panel** (right, about 300 px, toggled): "Playing from <list name>", then `PlayQueue.up_next(50)` with
  title and artist; double-click jumps to that song.
- **Playback info window** (a click on the quality badge): three sections, each a two-column list, and Copy.
  "Track": Title, Artist, Album, Album artist, Genre, Year, Track ("3 of 12" when known), Disc, Duration, File (full
  path), Size. "Decoder": Format (codec upper-case, e.g. FLAC, with "lossless"/"lossy"), Sample rate ("96 kHz"),
  Bit depth ("24-bit", "32-bit float", or "—" for lossy), Channels ("Stereo", "Mono", "6 channels"), Bit rate
  ("2,304 kbps"), Decoder ("FFmpeg", plus its version line when known). "Output": Device (name), Output ("96 kHz,
  32-bit float, stereo"), Resampling ("None: the device runs at the song's rate" or "From 96 kHz to 48 kHz (soxr)"),
  Volume ("−6.0 dB" or "Muted"), Equalizer ("Off", "Graphic: Rock", "Parametric: 3 bands", plus " (pre-amp −4.5
  dB)" when not zero), Gapless ("On"/"Off"). A fourth section "Quality check" shows the saved Real-Hi-Res verdict and
  summary of the file when the results store has one ("Not checked yet" otherwise).
- **Equalizer window**: "Equalizer on" checkbox (`enabled`), "Prevent clipping" (`prevent_clipping`, automatic
  headroom from `eq.preamp_db()`), two tabs Graphic and Parametric (each with its own `enabled`). Above the tabs the
  combined response curve (`eq.response()`, 20 Hz–20 kHz log axis, ±12 dB). Graphic: a preset menu (`PRESETS` plus
  "Custom", which is shown when the gains match no preset, `preset_name()`), a pre-amp slider and ten vertical
  sliders (−12…+12 dB, labels `GRAPHIC_LABELS`), double-click on a slider resets it to 0. Parametric: a pre-amp slider
  and one row per band: on, type (`BAND_TYPE_LABELS`), frequency (20–20000 Hz), gain (ignored and disabled for the
  types without gain), Q (0.1–10), and Remove; "Add band" until `MAX_PARAMETRIC_BANDS`. Changes are heard at once
  (Rust: the biquads are recomputed in the audio thread; Python: the decoder restarts at the current position with the
  new `eq.ffmpeg_filter()`) and saved in the player state when the window closes or the app quits.
- **Likes**: the heart in the playback bar and the heart column of every song table toggle `PlayerState.set_liked()`;
  the state is saved at once.

## Settings page

The Settings page replaces the Settings window of 1.x (the window stays reachable from the Quality check page). It
has one tab (or section list on the left) per `settings.GROUPS` entry, built from `Settings.field_info()` as before,
and adds actions:

- Library: the folder list (`library_folders`) with Add folder… and Remove; "Update the library now" (re-reads the
  tags with `Library.refresh(library_files(cfg))`); "Check the library for fake files" (opens the Quality check page
  with the library folders as its sources and starts a scan); "Download lyrics for the whole library…" (the lyrics
  window with every library song); "Open the quality checker" (the Quality check page as it was).
- Playback: `output_device` (a menu of the system's output devices, "" = the system default), `gapless`, and
  "Equalizer…".
- Appearance: `font_family` (a menu of the installed font families, "" = "SF Pro (macOS) / Inter"), `theme`.
- Lyrics: as before, plus `lyrics_save_as` and `lyrics_while_scanning`.
- Saved results: as before, with "Delete all saved results…".

Every change is saved at once (as in 1.x); fonts and theme apply at once.

## Library index

`library_folders` lists the music folders. On start, the app shows the index saved in `library.sqlite` at once and
always refreshes it in a background thread (only new or changed files are probed; files that are gone are dropped),
updating the pages when it finishes; the same happens when the folders change. When `scan_library_on_start` ("Check
new songs when the app starts") is on, the refresh is followed by a quality scan of the library folders in the
Quality check page's scanner (saved results answer unchanged songs at once), without switching to that page. Before any folder is set, the Albums page
shows "Add your music folder in Settings to start" with a button "Choose a music folder…", which adds it and starts
the update. Covers come from `covers.cover_png()` (cached per album, loaded in a thread).

## Playback engine

- Decoding goes through FFmpeg (`probe.tool("ffmpeg")`, `external_env()`, no window on Windows), always to 32-bit
  float, stereo (mono files are duplicated, more channels are downmixed by FFmpeg `-ac 2`): `ffmpeg -nostdin -v
  error -ss <start> -i <file> -map 0:a:0 -vn [-af <filters>] -f f32le -ac 2 -ar <out rate> pipe:1`.
- The output opens at the song's sample rate when the device supports it ("Resampling: None"); otherwise at the
  device's default rate, and FFmpeg resamples with soxr (`aresample=resampler=soxr:precision=28`, or the default
  resampler when the FFmpeg build lacks soxr).
- Gapless (`gapless` on): the engine keeps about 2 s decoded ahead; when the current song has been decoded to its
  end it goes straight on decoding the next song of the queue (`PlayQueue.up_next(1)` when repeat is not song/stop;
  the same song again for repeat song) into the same buffer, so there is no silence between them, when that song gets
  the same output rate; otherwise the device is reopened at the next song's rate. The engine reports `Started` when a
  song's first sample is heard, `Ended(chained)` when its last one is (chained: the next song follows gaplessly) and
  `Failed`; on `Started` of a chained song the UI advances the queue with `next(auto=True)`.
- Volume: gain = volume² (volume 0…1 from the slider), 0 when muted; applied in the output callback, after the EQ.
  The Playback info shows it as dB (20·log10(gain)).
- EQ: when `enabled` and the active stages are not all identity, the stages of `eq.stages(state, out_rate)` run on
  the float samples before the volume, with the pre-amp `eq.preamp_db()` (0 when prevent clipping is off). Rust runs
  them in the audio callback (`EqProcessor`); Python lets FFmpeg run them (`eq.ffmpeg_filter()`).
- Position: the frames played since the song started (not decoded), so the seek bar and the lyrics follow what is
  heard. Seeking restarts FFmpeg at the new position and drops the buffer.
- Errors (no output device, unreadable file) show in the LCD's second line for that song, and playback moves to the
  next song after 2 s, except when every song failed.
- Writing a song the engine has open (2.5; found by CI's Windows runner, where Change Cover… could not change the song
  that was loaded and paused): FFmpeg keeps the song it decodes open while it waits for the buffer to empty (a paused
  song: as long as it is paused), and the next song once it is decoded for a gapless join; Windows refuses to replace
  or rename such a file. Every write of an audio file (tags, covers, lyrics inside the file, MusicBrainz, Tag Tools,
  renames, Fix) goes through `embed.retrying()` / `embed::retrying()`: when it is refused because the file is in use,
  it asks the release hooks (`add_release_hook()`; the engine registers one when it is created) to let go of the file
  and tries again at once (the 5 s retry for other programs stays). The engine stops every FFmpeg that reads the file,
  starts none for it until the write is over, and then takes it up again: the song heard goes on at the position
  heard, paused or playing as before, with the next song still set to follow (a new generation, as a seek makes;
  the song is read again, since Fix changes it; Rust starts it in `Engine::poll()`, woken through `set_waker()`);
  when only the next song's preparation had the file (Python prepares it about 10 s ahead), the song heard plays on
  and the next song is prepared again. Elsewhere a rename never fails because of readers, so nothing changes there;
  tests make writes refuse as Windows does with `add_in_use_check()`.
- On quit the player state saves the song and position (`last_path`, `last_position`); on start the LCD shows that
  song paused at that position (it does not start playing by itself), with its album as the list it plays from.

## Lyrics while scanning

When `lyrics_while_scanning` is on, the Quality check scan (and "Check the library for fake files") passes every
analysed file to one lyrics worker (one `LrclibClient`, sequential requests, as LRCLIB asks), which follows the
Lyrics settings (`skip_reason()`, `lyrics_save_as`) and reports in the status line ("Lyrics: 12 saved, 3 not
found": " · Lyrics: N saved, M not found" at the end of the scanner's status line; saved = the outcome saved
anything, not found = NOT_FOUND). The scanner owns the worker (started on first use); Stop or a new scan stops it
after the current song. Lyrics written into a file keep its saved scan result (`ResultStore.retag()`). Since 2.6
(1y) the worker is the app's one LRCLIB worker, which the lyrics window (Get lyrics) shares: the user's songs go
first, the status line adds ", N to go", and the player's sidebar shows the download on every page with × to stop
only the lyrics.

## Fonts and theme

- macOS: the system font (`/System/Library/Fonts/SFNS.ttf`, the variable SF Pro) at weight 700 for headings ("SF Pro
  Display Bold") and 400 for text; Windows and Linux: the bundled Inter (`assets/fonts/InterVariable.ttf`,
  with `LICENSE-Inter.txt`), 700 and 400. Tk uses the family names ("SF Pro Display"/".AppleSystemUIFont" on macOS,
  "Inter" after loading the bundled file where Tk can, else the platform's UI font) with the bold weight.
- `font_family` set: that family for everything, bold for headings.
- Colours (light / dark): background #FFFFFF / #1E1E1E, sidebar #F5F5F7 / #262628, text #1D1D1F / #F5F5F7, secondary
  text #6E6E73 / #A1A1A6, separators #D2D2D7 / #3A3A3C, accent #FA2D48 (both), the LCD panel #F2F2F4 / #2C2C2E.
  `theme` "Match the system" follows the system's dark mode where it can be read (egui does; Tk reads the macOS and
  Windows setting and otherwise uses light).

## Quality check page

The 1.x app unchanged (sources, list, dashboard, summary, Fix, lyrics, find bar, card views, export), shown in the
content area with the sidebar beside it, so every existing test keeps working. Its scan also feeds the lyrics worker
when `lyrics_while_scanning` is on.

## Additions (asked for on 2026-11-24, after the first version of this spec)

The user asked for a Library landing page with fourteen entries, playlists, dislikes, a play history with "Your
Stats", named equalizer presets that can be imported and exported, and custom themes; and that Settings → "Scan
library" opens the quality checker as it is. The core of all of it exists in both versions, checked against each
other (`tests/test_player_library.py`, `rust/crates/core/tests/player_additions.rs`): `musiclib` (composer tag,
`album_artists()`, `years()`, `composers()`, `folder_view()`, `album_sorted()`, the play history `add_play()`,
`plays()`, `recently_played()`, `clear_history()`), `stats` (`compute()`, `cards()`, `period_range()`,
`library_stats()`, `PERIODS`), `playerstate` (`disliked`, `set_disliked()`, playlists, `eq_presets`), `playqueue`
(`disliked`: left out of shuffled orders), `eq` (`export_json()`, `export_apo()`, `import_eq()`), `themes`
(`BUILTIN`, `load_custom()`, `save_custom()`, `resolve()`, `check_name()`, `copy_name()`, `export_theme()`,
`import_theme()`), and the `theme` setting, which is now free text holding a theme name.

### The Library page (the start page)

The app opens on **Library**: the title "Library", then the fourteen entries as a grid of tiles (icon, name, and a
count in grey: songs, folders, albums...), in this order: **All Songs**, **Folders**, **Albums**, **Artists**,
**Album Artists**, **Genres**, **Years**, **Composers**, **Playlists**, **Liked Songs**, **Disliked Songs**,
**Recently Played**, **Recently Added**, **Your Stats**. Under the tiles: a row of the most recently added albums
(cards) and, when there are plays this year, a small "Your Stats" banner with the minutes listened this year.

The sidebar lists the same: **Library** (the landing page) at the top, then the section "Library" with All Songs,
Folders, Albums, Artists, Album Artists, Genres, Years and Composers; the section "Playlists" with Liked Songs,
Disliked Songs and every playlist by name (and "New Playlist…"); the section "History" with Recently Played,
Recently Added and Your Stats; Settings at the bottom. The pages of the first version keep their behaviour ("Songs"
is now called All Songs).

- **Folders**: the library folders as the roots; a folder page shows its subfolders (folder icon, name, song count;
  a click opens it) above its songs (a song table in album order), with a breadcrumb ("Music › Jazz › 1999") whose
  parts are clickable; Play and Shuffle play the songs in the folder and below it.
- **Artists** (the track's artist), **Album Artists**, **Genres**, **Years** (newest first, "Unknown Year" last)
  and **Composers**: the names on the left with their counts, the songs or albums of the chosen one on the right
  (Artists and Album Artists show album cards; Genres, Years and Composers show song tables), each with Play and
  Shuffle.
- **Playlists**: a page with the playlists as cards (a 2×2 mosaic of the first four songs' covers, the name and the
  number of songs) and "New Playlist…". A playlist page: the mosaic, the name (Rename…, Delete… with a
  confirmation), "N songs, M minutes", Play, Shuffle, and the song table in the playlist's order, where the context
  menu adds "Remove from this playlist", "Move up" and "Move down". Every song's context menu (and the playback
  bar's "…" menu for the song playing) has "Add to playlist ▸" with the playlists and "New Playlist…". Playlist
  songs whose files are gone are shown in grey as "Not in the library" and skipped when played.
- **Disliked Songs**: the songs marked with the dislike button (a thumbs-down drawn as a vector icon, next to the
  heart in the playback bar and in the song's context menu: "Dislike" / "Remove dislike"). Liking a song removes
  its dislike and the other way round. Disliked songs are left out when shuffling (`PlayQueue.disliked`), unless
  you choose one yourself.
- **Recently Played**: the last 200 different songs played (`Library.recently_played()`), newest first, as a song
  table with a "Played" column ("Today 14:05", "Yesterday", or the date), and "Clear history…" (confirmation).
- **Recently Added**: as before.
- **Your Stats**: a period menu (`stats.PERIODS`, "This year" by default) and the summary as large coloured cards
  (`stats.cards()`: label small, big text bold, detail grey; each card in its own accent colour, like a yearly music
  review), then **Details**. The details show: the totals (minutes, plays, songs, artists, albums, genres, days with
  music, longest streak), bar charts of listening by hour of the day (24 bars), by weekday and by month, the top 50
  songs, artists, albums and genres as numbered lists with plays and minutes, and what the library holds
  (`stats.library_stats()`: songs, albums, artists, total length and size, formats, Hi-Res Lossless / Lossless /
  Lossy, sample rates and bit depths). Without plays in the period: "No listening yet in this period. Play some
  music and come back."

### Play history

A song is logged (`Library.add_play(track, started, seconds)`) when it stops being the current song (it ended, the
user skipped or stopped, chose another, or quit), with the seconds actually heard: the sum of the position's forward
steps between UI updates while playing, so seeking does not count; songs heard for less than a second are not
logged. `started` is the wall-clock time when it began. Settings → Library has "Clear the play history…".

### Equalizer presets

The preset menu of the equalizer lists the built-in presets, then "My presets" (`PlayerState.eq_presets`), and
"Custom" when the gains match none. A user preset holds the whole equalizer (graphic and parametric). Buttons:
**Save as preset…** (asks for a name; `check_preset_name()` errors are shown under the field), **Rename…**,
**Delete…**, **Import…** (a file dialog for .json and .txt: `eq.import_eq()`; the imported preset is applied and
saved under its name, a taken name getting " 2"; the notes are shown) and **Export…** (save as .json, Real-Hi-Res's
own format, or .txt, Equalizer APO / AutoEQ text: `export_json()` / `export_apo()`, by the extension chosen). The
name of the matching user preset (`matching_eq_preset()`) is shown in the menu.

### Themes

Settings → Appearance → Theme is a menu of `themes.names()`: "Match the system", the built-in themes (Light, Dark,
Midnight, Graphite, Forest, Ocean, Sepia, Rose) and the user's own. Under it the theme editor: **New theme…**
(a copy of the chosen theme, named by `copy_name()`), and for the user's own themes **Rename…**, **Delete…**, a
"Dark theme" switch and a colour button for each of the eight colours (`COLOR_KEYS`, labels from
`COLOR_LABELS`/`color_label()`), which change the app at once; **Import…** and **Export…** (.json). Built-in themes
cannot be edited; editing one offers to make a copy. The user's themes are saved in `themes.json`.

### Theme files (asked for later on 2026-11-24: "import custom theme … via files")

A theme is a file: **Export…** writes one (`export_theme()`, format `real-hi-res-theme`) and **Import…** reads one
into the user's own themes. Besides that, the **themes folder** (`themes.folder()`: "themes" next to
`themes.json`) holds theme files that are used as they are: every `.json` file in it that is a theme appears in the
theme menu after the user's own themes (`themes.load_folder()`, in file-name order; a taken name gets " 2", " 3"…;
other files are ignored). Under the theme menu a line says "Theme files (.json) put into the themes folder appear
in this menu." with **Open themes folder** (creates the folder when needed and opens it in the file manager) and
**Import theme…**. The folder is read again whenever the menu can change: Python each time the menu opens (the
combobox's `postcommand`) and the Settings page is built, Rust when the Settings page is shown and then every two
seconds while it is. A theme from the folder is not edited in the app: the editor says "“Neon” comes from the file
neon.json in the themes folder. Change that file, or make a copy you can change here with New theme…", and offers
New theme… and Export…. The editor's row no longer has Import…: importing is the Import theme… button of that
line. If its file goes away, the theme falls back to "Match the system" (`resolve()`).
The Rust app also imports a theme `.json` dropped onto its window (into the user's own themes, selected at once,
as Import… does); Tk has no drag and drop, so the Python app has only the folder and Import….

### Song information (asked for later on 2026-11-24: "edit meta data ie album author, author release date")

**Edit info…** in every song's menu (right-click in a song table, and the playback bar's **…** for the song
playing) and **Edit album info…** on an album page (all of its songs) open the **Edit Info** window, one at a time
(titled "Edit Info"; at its top the song's title with "artist · album" under it, or the album's title with "artist ·
12 songs"; the cursor starts in Title for one song and in Album for an album, and Enter saves).
Its fields are `tagedit.FIELDS` with `tagedit.LABELS`: Title, Artist, Album, Album artist, Genre, Release date,
Track, Disc, Composer; Release date, Track and Disc have the grey hints of `tagedit.HINTS`. The window first reads
the songs' tags with ffprobe in a background thread ("Reading the information of 12 songs…", fields disabled),
then fills each field with `common_values()`: the songs' value, or, where they differ, an empty field with the
grey note "Several values: kept unless you type here". A field counts as changed when its `clean_value()` differs
from that of what it started with (for a "several values" field: when anything was typed, so emptying such a field
leaves it as it is). **Save** checks the changes
(`check_changes()`, its message in red under the fields, the window stays open), closes the window when nothing
changed, and otherwise saves in a background thread with `save_tags()` ("Saving 3 of 12…"): FLAC, MP3, Ogg Vorbis and
Opus natively, other formats through FFmpeg's stream copy (used only when the copy decodes to the same samples), saved results moved with the new tags, the library index updated.
Then the app refreshes the library (its pages and the LCD show the new values). When every song was saved without a
note the window closes; otherwise it shows `save_summary()` (headline and sentences) with a Close button.
**Cancel** (or Esc) closes it without saving; while saving it cannot be closed.

### Settings → Library

The buttons are: Update the library now; **Scan library** (opens the Quality check page, as in the first version,
with the library folders as its sources, and starts the scan); Download lyrics for the whole library…; Open the
quality checker; Clear the play history….

### Details settled while building both apps

- With one library folder, Folders opens it at once (the breadcrumb starts at that folder's name); the list of
  library folders appears only with several.
- The playlist mosaic shows the covers of up to four different albums of the playlist's songs; with fewer than four
  albums it shows the first album's cover full size.
- Your Stats → Details is a page of its own with a back link.
- New theme… makes the copy at once, named by `copy_name()`, and selects it; Rename… asks for a name.
- Choosing one of your own EQ presets keeps the equalizer on if it was on.
- When nothing plays, Previous, Next, the heart, the dislike button and "…" are disabled; Shuffle, Repeat, the
  volume, EQ, Lyrics and Up Next stay usable.
- A song counts in the play history from one second of listening; the seconds are the forward steps of the position
  while playing (the Python app ignores steps over 1.5 s, the Rust app over 2 s, between screen updates), so seeking
  never counts.

### Language (2.1, asked for on 2026-11-24: "add language settings … for now Japanese and English")

Settings → Appearance → **Language** (`language`, first in the group; "English" or "日本語", each shown in its own
language; default English). Every text the apps show is written in English in the code and passed through the
translation core (`realhires/i18n.py`, `rust/crates/core/src/i18n.rs`): `tr()` / `tr!()` for the apps' own texts
(with `{name}` placeholders filled after translating), `tr_name()` for library names (only the core's placeholders
such as "Unknown Album" are translated, never a real name), and `tr_text()` for the finished texts of the shared core
(verdict summaries, reasons and notes, Fix, lyrics, Edit Info and MusicBrainz messages, Your Stats cards, the time
left, the Playback info labels), which are matched against the catalog's patterns (`{name}` any text, `{name:num}` a
number; a text of "; "-joined parts or of several sentences is translated part by part, and the values a pattern
takes are translated in turn). Settings show `tr(group)`, `tr(label)`, `tr_text(help)` and `tr(choice)` but store
the English values, so `settings.json`, the saved results and `player.json` never depend on the language. The
catalog is `assets/lang/ja.json`, joined from `i18n/ja/*.json` by `tools/i18n_keys.py --merge`; the Rust
app includes the same file at build time. A text missing from the catalog is shown in English.

- The Rust app changes language at once (egui draws every frame; the scanner's `apply_settings()` calls
  `set_language()`). The Tk app sets the language once per start; when the chosen language differs from the one in
  use, the Appearance section shows "The new language is used when the app starts again." and **Restart now**
  (`PlayerApp.restart()`: saves everything as Quit does, then starts the app again with the same arguments); the
  Quality check page's own Settings window shows the note only. This is an intended difference.
- The command-line tools always write English.
- Japanese glyphs: Tk uses the system's font fallback; the Rust app adds a system CJK font as a fallback to its
  fonts (`look.rs`), so Japanese titles show in either language.

### Song information from MusicBrainz (2.1, asked for on 2026-11-24: "auto add metadata to library (default is off) … add metadata via musicbrainz")

The core is `realhires/musicbrainz.py` and `rust/crates/core/src/musicbrainz.rs` (checked against each other with
`rust/crates/core/tests/python_musicbrainz.json`): `MusicBrainzClient` (one request at a time, at least one second
apart across every client of the app that uses the real clock, the User-Agent "UniversalMusicPlayer/<version> (
<project URL> )", 503/429 waited for with Retry-After or a back-off and retried up to 4 times), `search_releases()`,
`search_recordings()`, `release()` (one lookup with the track list, artist credits, release group with its first
release date and genres, and the works' composers), `match_tracks()`, `changes_for()`, `search_candidates()`,
`find_album()`/`find_song()` (the automatic mode's certain matches) and `run_auto()` with the lookup log (table
`musicbrainz` in `library.sqlite`).

- **Get info from MusicBrainz…** in every song's menu (and so in the playback bar's "…") and **Get album info from
  MusicBrainz…** on an album page (next to Edit album info…) open the **MusicBrainz** window, one at a time: the
  heading as Edit Info's; a search row (Album or Title, Artist, Search; Enter searches) filled from the songs' tags
  (`album_of()` for an album, the title and artist for one song; the folder name or file name when the tag is
  empty), which searches at once; the status line ("Reading the information of 12 songs…", "Searching
  MusicBrainz…", "Reading the release…", "4 of 4 songs found on this release.", "Nothing found on MusicBrainz…");
  **Releases found**: one line per release ("Title — Artist  ·  date · country · formats · N tracks", plus the
  status when it is not Official), the first chosen and read at once; **Changes**: per song "file → number. title"
  (or "file: no matching track on this release, left as it is") and in grey "Field: old → new" ("(empty)" for an
  empty tag) or "Nothing to change"; one checkbox per field (`tagedit.FIELDS`, all on) and **Only fill in empty
  fields** (off), which redraw the changes; the error line (red); **Save** (only when something would change) and
  **Cancel**/Esc; the credit `musicbrainz.CREDIT` in small grey text. Save writes each song's own changes with
  `save_changes()` ("Saving 2 of 4…"), marks them `saved` in the lookup log and refreshes the library; it closes
  when everything was saved without a note, else it shows `tagedit.save_summary()` with Close.
- The date written is the release group's first release date (else the release's), the track "n/total", the disc
  "n/total" only for releases of several discs, the genre the release group's (else the release's) genre with the
  most votes in title case, the composer the works' composers (else their writers), joined with ", ".
- **Add song information from MusicBrainz automatically** (`musicbrainz_auto`, Settings → Library, off by default)
  and **MusicBrainz server** (`musicbrainz_server`). When it is on, every finished library update starts the
  automatic lookup in a thread (one at a time): songs not in the lookup log (or changed since) whose index entry
  misses one of artist, album, album artist, release date, track number or genre are read again with ffprobe,
  grouped by folder and album tag, and looked up (`find_album()`: the same album and artist, room for every song,
  every song found by number or title with the length within 3 s; at most 3 releases read per album;
  `find_song()` for a song without album tag: same title and artist, length within 3 s, the most suitable release:
  official, not a compilation or live album, album before EP before single, earliest). Only empty tags are filled.
  The sidebar's status line shows "Getting song information from MusicBrainz: 3 of 20 albums" and then
  `auto_summary()`; the library is refreshed when something was filled. **Look up the library on MusicBrainz now**
  (Settings → Library) runs it at once, also when the switch is off, and always reports. Quitting stops it.
- Help → About adds `musicbrainz.ABOUT_CREDIT`.

## 2.2 (asked for on 2026-11-24, after 2.0.0 was released; built as PR #4 and released as 2.2.0 after
2.1.0, which brought the language setting and MusicBrainz above. Every text 2.2 adds is translated as the
Language section says.)

The user asked: "Finding Fakes [the Quality check page] should have the same aesthetics as the player. Also remove
the Files, Controls, View and Help tab … from the top, it looks ugly. Implement Bit perfect playback as an option."

### No menu bars

- Neither app shows a menu bar in its window any more: the player's File / Controls / View / Help and the Quality
  check page's File / Edit / View / Help are gone (Tk: the player never calls `root.configure(menu=…)`, so macOS shows
  only Tk's default application menu; egui: no "menu" panel). The standalone 1.x window (`gui.scanner_main()`, only
  used for development) keeps its menu.
- Everything they held stays reachable, and every keyboard shortcut stays as it was:
  - Player: New Playlist… (sidebar), Add music folder / Update the library now / Scan library / Download lyrics for
    the whole library… / Clear the play history… (Settings → Library), Settings (sidebar), Quit (closing the window,
    Ctrl/Cmd+Q), playback controls (the playback bar and the keys), the pages (sidebar and the Library page), Now
    Playing (Lyrics button, Ctrl/Cmd+L), Up Next (its button), Equalizer and Playback info (their buttons).
  - The sidebar always shows **Quality Check** (the check-mark icon) just above Settings at the bottom, selected while
    that page is shown.
  - The Settings page shows a button "About Universal Music Player" under its group list (both apps), which opens the
    About box.
  - The Quality check page gets a **More** button (the player's "…" icon) at the right end of its toolbar. Its menu
    holds, in this order with separators between the groups: Export listed files as CSV… / as JSON…; Fix selected
    files to real resolution… / Fix all fake files to real resolution…; Download synced lyrics for selected songs… /
    for all songs…; Re-scan selected files / Re-scan files checked by older rules; Select all listed files / Copy path
    / Open file location / Open file / Find…; Scan summary… / Show problem files only / Show all files; Delete all
    saved results…. (Add Folder…, Add Files…, the view switch and Settings are buttons on the page.) The right-click
    menu of the list is unchanged.

### Quality check page: the player's look

The page keeps every function, widget name and shortcut (the tests drive them), but is drawn like the other pages,
in the theme's colours (light, dark and custom themes) and the app's fonts:

- A page title "Quality Check" in the page-title font (as "Library"), with the status line under it in secondary
  text (what the status bar said: files, problems, scanning progress and time left, saved results). The old status
  bar at the bottom goes.
- Buttons in the player's style: flat, rounded, the surface colour (the LCD panel colour) with text colour, hover
  slightly darker; the primary action **Scan** filled with the accent colour and white text (Stop takes its place
  while a scan runs). Toolbar: Add Folder…, Add Files…, Clear, the "Quick scan (first 90 s)" switch; on the right
  Scan/Stop, Settings…, More.
- Sources to scan: a rounded panel in the surface colour, rows like a song table, Remove as a small button.
- The view switch (Files / By album / By artist) and the dashboard's Spectrogram / Average spectrum / Lyrics switch
  are segmented controls, drawn like the Equalizer window's Graphic / Parametric tabs.
- The verdict filters are pill-shaped toggles ("chips") with a dot in the verdict's colour and the count
  ("Fake lossless 3"); a chip that is on is filled with the surface colour and drawn in the text colour, one that is off
  is outlined and grey. The search field is drawn like the sidebar's Search box.
- The file list looks like the player's song tables: no borders or grid lines, the same row height and fonts, column
  headings in bold secondary text, hover and selection in the theme's colours; the verdict and "Why" text keep the
  verdict colours. The By album / By artist cards look like the player's album cards (rounded cover, title bold,
  subtitle grey) with the fake/suspicious ring on the cover's corner.
- Dashboard: a rounded panel; the verdict badge as a rounded pill in the verdict colour; the file name bold; the facts
  in two columns (labels secondary, values text colour); the action buttons in the player's style; Details in the
  body font. The plots keep their dark plot area inside a rounded frame.
- The windows opened from the page (Settings, Fix, Fix finished, Download synced lyrics, Scan summary, the find bar)
  use the theme's colours and fonts too.

### Bit-perfect playback

New setting `bit_perfect` (Playback group, "Bit-perfect playback", default off; not a Detection setting): "Send each
song's samples to the sound device exactly as they are in the file: at the song's own sample rate, without the
equalizer, the volume control or resampling, and with the device to this app alone where the system allows it
(exclusive mode on Windows, the ALSA hardware device on Linux; on macOS the device is switched to the song's rate).
Set the volume on your amplifier or DAC. While a song plays this way, other programs may not be heard." Turning it
on or off applies from the next song (and at once to the song playing, which restarts at its position).

While it is on:

- **Signal path.** FFmpeg decodes with no `-ar` and no filters (`-af` only for a mono song: `pan=stereo|c0=c0|c1=c0`,
  a pure copy). Integer samples of up to 24 bits become 32-bit floats exactly, so the samples that reach the output
  are the file's own. The equalizer is bypassed (its settings are kept; the Equalizer window shows the note
  "Bypassed while bit-perfect playback is on."), and the gain is exactly 1: the volume slider is disabled and shows
  full volume, the saved volume is kept and used again when the setting is turned off. Mute still silences.
- **Output format.** The device is opened at the song's sample rate, stereo, in the first format it supports from:
  16-bit songs I16, I32, F32; 24-bit songs I32, F32; 32-bit integer songs I32, F32; float and lossy songs F32, I32,
  I16. Floats become integers as round(x · 2^(bits−1)), clamped, which gives back the file's integers.
- **Device access.** Windows: WASAPI exclusive mode (Python: miniaudio's `shareMode` exclusive; Rust: a small WASAPI
  exclusive output beside cpal). macOS: the device's nominal sample rate is set to the song's (cpal does this; the
  Python output does it through CoreAudio). Linux: the ALSA hardware device (`hw:` of the chosen output device's card,
  or of card 0) is opened directly. When this fails (another program or the sound server holds the device, or it
  cannot play that rate or format) the song plays through the normal path instead, and Playback info says why.
- **Gapless** joins only songs of the same sample rate and output format; otherwise the device is reopened.
- **Playback info**, section Output, gains a line "Bit-perfect": "Off" (setting off); "Yes: 24-bit, 96 kHz,
  exclusive mode (WASAPI)" / "Yes: 16-bit, 44.1 kHz, ALSA hardware device hw:0" / "Yes: 24-bit, 96 kHz, the device
  runs at 96 kHz (CoreAudio)"; or "No: " and every reason that applies, as full sentences:
  "The device cannot play 192 kHz, so the song is resampled to 96 kHz.", "The device is in use by another program,
  so the sound is mixed by the system.", "The device has no 24-bit format, so the samples are converted.",
  "This 6-channel song is mixed down to stereo.", "The 32-bit samples are played with 24-bit precision.",
  "The song is decoded from a lossy format, so it is played as decoded." (the last one does not make it "No": lossy
  songs say "Yes (decoded lossy audio): …"). The Output line names the format the device really gets ("96 kHz,
  24-bit integer in 32-bit, stereo").
- The decisions and texts come from one core module in both versions (`realhires/bitperfect.py`,
  `rust/crates/core/src/bitperfect.rs`), checked against Python's answers with parity vectors, so both apps say the
  same thing. The tests check bit-exact output through the manual output: 16-bit, 24-bit and mono FLACs come out of
  the engine as exactly the integers FFmpeg decodes, also with the volume at 50 % and the equalizer on.

### Now Playing and lyrics (asked for later on 2026-11-24)

- "When user is in full screen and unclicks lyric button, the album cover should be in the centered and the user
  shouldn't be put back in All songs": on Now Playing the **Lyrics button** (and Ctrl/Cmd+L) hides the lyrics
  column and the page stays, showing the cover in the middle with the title and the artist under it (no "Get
  lyrics" button, since the song has lyrics); pressed again it shows the lyrics. On any other page it opens Now
  Playing with the lyrics shown. The button is drawn "on" only while the lyrics are shown. The hidden state lasts
  for the session (`lyrics_hidden`). A click on the **LCD's cover** opens Now Playing, or goes back to the page
  before when Now Playing is shown. (The Rust app gained Ctrl/Cmd+L, which it lacked.)
- "LRCGET lyrics aren't synced": the Rust app showed the user's lyrics as plain text. The order in which a song's
  lyrics are found (`lyrics.read_lyrics_file()`, both versions) is now: the .lrc next to the song; the lyrics
  inside the file when they are synced; the .txt next to the song; the plain lyrics inside the file. Before, a
  plain .txt beat synced lyrics inside the file, which is what LRCGET's "plain text" and "embed" exports together
  leave behind. LRC kept in a .txt or in the plain-lyrics tag (USLT, UNSYNCEDLYRICS), recognised by
  `embed.looks_synced()` (at least half of the non-empty lines start with a timestamp), counts as synced.

### Album covers are kept (asked for later on 2026-11-24)

"When user scrolls down album or artist, it loads as it goes. Should be cached so it doesn't load in every time
user goes down their library." Covers were made by FFmpeg from the songs whenever a card first came into view,
after every start (and the Python app forgot all but 600 images). Now, in both versions:

- **On disk**, shared by both versions: `covers/` in the data folder (`store.data_dir()`; `$REALHIRES_COVERS`
  overrides it, and the tests point it at a temporary folder), one PNG per album and size. The name is the SHA-1
  of a key made from the size, the album's track paths as given to `covers.cover_png()` (the first four), each
  one's file size and `mtime_ns`, and the `mtime_ns` of their folders, so a changed song or a new folder image
  gives a new entry; an album without a cover is remembered as an empty file. Both versions compute the same name
  (`covers.cache_name()` / `covers::cache_name()`, checked by a parity vector). Files are written through a temp
  file and `os.replace`; a damaged or unreadable file is made again. The folder is kept under 500 MB: when it grows
  past that, the least recently used files (their modification time is touched when read) are deleted.
- **In memory**, a cover once shown stays for the session (Python: no eviction of the grid size, a generous limit
  for the large sizes; Rust: textures are kept, and the library refresh no longer drops them unless the songs
  changed).
- **Made ahead**: once the library index is ready, one background worker makes the grid-size covers of every album
  that has none on disk yet, after the covers asked for on screen (those always go first), so the next scroll finds
  them ready; it stops when the app quits.
- The sizes are the same in both apps where they can be, so the disk entries are shared.

### Ten more requests (later on 2026-11-24)

The user's words, then what both apps do:

1. "Equaliser's my preset delete button doesn't work": find out why in both apps and fix it. Deleting one of the
   user's own presets (after the confirmation) removes it from `player.json` (`PlayerState.delete_eq_preset()`), from
   the preset menu, and leaves the current EQ settings as they are (the menu then shows "Custom" when they match no
   preset). A test presses the button's handler and checks all three.
2. "Quality tab should display bit/kHz instead of the current display": the **Quality column** of every song table
   shows `musiclib.resolution()` ("24-bit/96 kHz", "16-bit/44.1 kHz", "32-bit float/192 kHz"); lossy songs show
   the codec, bit rate and rate ("MP3 · 320 kbps · 44.1 kHz"). Sorting by it sorts by bits, then rate. (The LCD badge
   keeps "Hi-Res Lossless" / "Lossless".)
3. "When user scrolls down library, it lags a little": scrolling the song tables, album grids and the new grids of
   item 10 must stay smooth on a library of 5,000 songs and 500 albums: nothing expensive per frame or per scroll
   step (no FFmpeg, no file access, no re-sorting, no per-pixel image work on the UI thread; draw only the visible
   rows/cards). Measure before and after (Tk: time a scroll step's redraw; egui: frame time) and say what changed.
   (Cover loading itself is handled by "Album covers are kept".)
4. "Allow user to merge genre folders, rename them etc": on the Genres page a genre's menu (right-click, and "…" on
   its page) has **Rename genre…** (a name dialog; every song of that genre gets the new name through
   `tagedit.save_tags()`, so the audio is untouched and the saved results and the library follow) and **Merge
   into…** (choose another genre from a list, or type a name; the songs of this genre get that genre). The Genres
   page also lets several genres be selected (Ctrl/Cmd-click) and merged at once ("Merge N genres…", asking for the
   resulting name, defaulting to the genre with the most songs). A confirmation says how many files will be
   changed; the outcome is reported as with Edit Info (`save_summary()`); files that cannot be changed are listed.
   Composers and Years get Rename… the same way (Years: the date's year is replaced, the rest of the date kept).
5. "The lyrics should display whether lyrics are synced or just a text": Now Playing shows a small label above the
   lyrics: "Synced lyrics" or "Lyrics (not synced)", plus where they come from in secondary text (".lrc file",
   "inside the file", ".txt file").
6. "When user scrolls while lyrics are synced, a button should appear so they can go back to where the lyrics are
   synced": while the user has scrolled synced lyrics away from the current line (the 3-second pause of the
   automatic scrolling), a pill button "Back to the current line" floats at the bottom of the lyrics column; a click
   scrolls back at once and resumes following. The button stays until clicked or the user scrolls the current line
   back into view; the automatic scrolling stays paused while it is shown (no 3-second timeout any more).
7. "Allow user to increase or decrease lyric font size and the jacket, album artist name on the left should be in
   the middle as a set": two small buttons "A−" / "A+" by the lyrics label change the lyrics' size in steps (16 to
   48 px, default 26 (Rust 24 → 26 as well)), saved in `player.json` as `lyrics_size` (PlayerState in both versions,
   with the parity vectors); and the cover with the title and "Artist — Album" under it form one block centred
   vertically (and horizontally) in the left half, as the centred layout without lyrics already is.
8. "When user clicks the jacket/album name or the artist name, it should bring them to the album or artist": on Now
   Playing the cover and the album name open the album page, the artist name opens the artist page (pointer cursor
   and underline on hover). The same in the playback bar's LCD: the title/album line opens the album, the artist
   opens the artist (the LCD's cover keeps opening/leaving Now Playing).
9. "Get lyrics button doesn't work": find out why in both apps and fix it (the Now Playing "Get lyrics" button and
   the song menus' Get lyrics): it must open the lyrics window for that song and start the download at once, and
   when lyrics are saved, Now Playing shows them without leaving the page. A test presses it against `FakeLrclib`.
10. "The artist, composer, year, genre etc tab should display like album, not series of artist names": Artists,
    Album Artists, Composers, Years and Genres are card grids like Albums: each card a square picture (an artist,
    album artist or composer: a mosaic of up to four of their album covers, or the one cover when there is one; a
    genre or year: the same mosaic of its albums) with the name in bold and "N albums · M songs" in grey under it,
    sorted as the list was. A click opens the same page as before. Unknown names keep their "Unknown …" label.

### Play Next and Add to Queue (asked for later on 2026-11-24)

"When user right clicks on song, user should have the option to add to queue or play next." Every song menu
(right-click, and "…") starts with **Play Next** and **Add to Queue**. The play queue (`playqueue.PlayQueue`, both
versions, parity vectors `user_runs` in `python_queue.json`) keeps the songs the user queued in `queued`: Play Next
puts the song before the songs queued earlier, Add to Queue after them. When the current song ends (or Next is
pressed), the first queued song plays before the list goes on, whatever the shuffle and repeat modes; repeat album
treats a queued song as an interruption (`inserted`: after it the album being repeated goes on). After Previous,
Next first walks back up through the songs already played (`top`). Up Next lists those songs, then the queued ones,
then the rest of the list; a double-click there (`jump()`) plays that song, dropping the queued songs listed before
it (or all of them when the chosen song comes from the list). With nothing playing, both items start playing the
song. The queue lasts for the session. The gapless look-ahead asks a copy of the queue in both apps, so the queued
song follows without a gap.

### Eight more requests (later on 2026-11-24)

1. "Near the lyrics, user should be able to choose lyrics or queue for the songs that'll be playing or
   description": on Now Playing, the right half has a segmented switch at its top: **Lyrics** | **Up Next** |
   **Details**. Lyrics is what was there (with the label, size buttons and Back button of the earlier requests);
   Up Next is the queue as in the Up Next panel (`up_next()`, Play Next / Add to Queue songs first, double-click
   jumps); Details is the song's description: title, artist, album, album artist, composer, genre, year, track and
   disc, duration, the format line ("FLAC · 24-bit/96 kHz · 2,304 kbps"), the file's path, the comment tag when
   there is one, and the Quality check verdict with its summary when the results store has one. The choice is kept
   for the session; the Lyrics button and Ctrl/Cmd+L select Lyrics (and hide/show it as before when it is selected).
2. "Add calendar on top of the current stats page, user can click on date to see what songs they played at what
   time": Your Stats starts with a month calendar (‹ month ›, Monday first, days with plays tinted by minutes
   played, today outlined); a click on a day lists that day's plays under the calendar: time (local, "14:05"),
   title, artist, minutes listened, newest first; a click on a song plays it. Uses `Library.plays(since, until)`
   with the day's local midnight bounds (`stats` gets a pure helper for the month's per-day minutes, with parity
   vectors).
3. "When user clicks on album, there's a list of songs but unlike the list on All Songs, it doesn't display artist,
   album, genre and quality but only time": the album page's track list uses the same columns as All Songs (number
   first, then Title, Artist, Album, Genre, Time, Quality, the heart), sortable the same way, in track order by
   default.
4. "Make it so default display for Quality is Lossless etc. but when user hovers over it, it displays the bit/Hz":
   this replaces item 2 of "Ten more requests": the Quality column shows `musiclib.quality()` ("Hi-Res Lossless",
   "Lossless", "MP3 320 kbps") and hovering a cell shows `musiclib.resolution()` as a tooltip ("24-bit/96 kHz",
   lossy songs "MP3 · 320 kbps · 44.1 kHz"). Sorting by the column sorts by bits, then rate.
5. "Mouse 4 and 5 should be usable": the mouse's back and forward buttons go back and forward between pages, like a
   browser. Both apps keep a forward list (cleared when a new page is opened); Alt+Left / Alt+Right (Cmd+[ / Cmd+]
   on macOS) do the same. Tk: X11 buttons 8/9, Windows and macOS buttons 4/5 (not the wheel); egui:
   `PointerButton::Extra1`/`Extra2`.
6. "User should be able to make edit window big or small": the song information window can be resized; the fields
   grow with its width, and its size is kept for the session.
7. "Instead of edit info, should be labeled as properties": the menu items read **Properties…** (a song) and
   **Album Properties…** (an album page), and the window's title is "Properties". (Names in the code may stay.)
8. A new app icon from the user's picture of a maki roll: the roll cut out of its (painted) checkerboard background
   onto transparency, centred with a small margin, as `assets/icon.png` (which every package, window and
   menu entry uses); `packaging/make_icon.py` makes it from `packaging/icon-source.png`.

### Several artists in one field (asked for later on 2026-11-24)

"When there are several artists, as an example 'Mariah Carey, Michael Bublé', and they click 'Michael Bublé', it
should send the user to their library's Michael Bublé page." `musiclib.split_artists(name, known)` (both versions,
vectors `python_artists.json`) gives the artists of an artist field: it always splits at ';' (how FFmpeg joins
several ARTIST tags) and at "feat." / "ft." / "featuring" (also in brackets), and splits at ", ", " & ", " x " and
" / " only when one of the names it gives stands on its own somewhere in the library (`known_artists()`: the
artist and album artist fields of every song, split at the first kind only), so "Earth, Wind & Fire" and "Simon &
Garfunkel" stay whole. Artists and Album Artists list every artist of the field on its own, and a song is on the
page of each of its artists. Wherever an artist is shown as a link (the album page's artist line, Now Playing, the
LCD, the Details view), each artist of the field is its own link, with the separators between them as plain text,
and a click opens that artist's page (`open_artist(name)`; a name that is not an artist of the library opens the
first artist it splits into).

### Choosing the columns of song lists (asked for later on 2026-11-24)

"Allow user to select what they tab for all songs, folders and album. Currently shows title, artist, album, genre,
time, quality on the top." A right-click on a song table's column headings (and on its empty area right of the
last heading) opens a menu of check items, one per column; ticking one shows that column, unticking hides it.
Title cannot be hidden. "Reset columns" returns to the default. The choice is kept per kind of list, in
`player.json` as `columns` (PlayerState, both versions, parity vectors): `"songs"` (All Songs, and every other list
of songs: genre, year, composer and artist pages, playlists, Liked, Disliked, search), `"folders"` (Folders) and
`"album"` (album pages); Recently Played keeps its own fixed columns. The columns, in this order: # (track number),
Title, Artist, Album, Album Artist, Composer, Genre, Year, Disc, Time, Quality (with the resolution tooltip),
Format (codec, e.g. "FLAC"), Bit rate ("1,411 kbps"), Date added (the file's date), File (its name), and the heart.
Defaults: songs and folders: Title, Artist, Album, Genre, Time, Quality, heart; album: #, Title, Artist, Album,
Genre, Time, Quality, heart. Any shown column can sort the list, as before. An unknown column name in the file is
ignored; an empty list falls back to the default.

### Inspecting and changing a cover (asked for later on 2026-11-24)

"When user is playing a song and entered fullscreen then clicks on jacket, allow user to inspect, change jacket
photo etc." On Now Playing, a click on the cover opens the **Cover** window (this replaces "the cover opens the
album" of the earlier request; the album name still opens the album, and the LCD's cover still opens/leaves Now
Playing). The window shows the cover as large as fits (resizable window), with under it: its size in pixels, its
format and where it comes from ("Inside 01 Song.flac", "cover.jpg in the album's folder"); and the buttons:

- **Change cover…**: choose a JPEG or PNG image; a choice "All N songs of this album" (default) or "This song only",
  and a check "Also save it as cover.jpg in the album's folder" (off by default; a PNG is saved as cover.png).
  The picture is embedded as the front cover: FLAC natively (a PICTURE metadata block, type 3, replacing earlier
  front covers), MP3 natively (an APIC frame, type 3, replacing earlier ones), Ogg Vorbis/Opus natively
  (METADATA_BLOCK_PICTURE), and other formats FFmpeg can write through a stream copy with the picture as an
  attached_pic stream, kept only when the audio decodes to the same samples (`pcm_digest()`), as Edit Info does;
  formats that cannot hold a picture (WAV, AIFF without ID3, APE, DSF…) are listed as not changed (and only the
  folder file helps them). Only the tag changes; the saved scan results follow (`ResultStore.retag()`), the
  library re-reads the songs and the cover caches show the new picture at once. A summary says what was changed.
- **Save image as…**: writes the picture as it is stored (JPEG or PNG) to a chosen file.
- **Remove cover**: after a confirmation, removes the embedded front cover from the album's songs (the same choice
  as above); a folder image is not deleted.
- **Show album**, and **Close** (Esc).

The core lives with the tag editor: `tagedit.set_cover(paths, image_bytes, mime, cfg)` / `remove_cover(...)`, and
`covers.cover_source(paths)` (where the shown cover comes from), in both versions, with the native FLAC/MP3/Ogg
results byte-identical between them (parity vectors) and tests on real files.

### Acquire Metadata (asked for later on 2026-11-24, after 2.1.0 was released)

The user asked: "User should be able to right click songs/album and press aquire meta deta to add metadata for
song/album via musisbrainz".

- The MusicBrainz items of 2.1 are named **Acquire Metadata…** (Japanese: メタデータを取得…) in both apps: in every
  song's right-click menu (and the playback bar's "…"), where "Get info from MusicBrainz…" was, and on the album page,
  where "Get album info from MusicBrainz…" was. They open the same MusicBrainz window as before, one at a time.
- A song's Acquire Metadata… looks up that song (song lists select one song at a time in both apps).
- Every album cover card (Albums, Recently Added, an artist's albums, search results) has a right-click menu:
  **Play**, **Shuffle**, **Play Next**, **Add to Queue**, then **Acquire Metadata…** (the MusicBrainz window for the
  whole album, as from the album page) and **Album Properties…** (the Properties window for all its songs).

## 2.3 (asked for on 2026-11-25, after 2.2.0 was released)

Fifteen requests, all in both apps, with every new text translated into Japanese as the Language section says, and
the shared maths and data checked against Python's answers with parity vectors, as before. Where a request names a
place ("full screen") it means Now Playing, the page with the cover on the left.

### Up Next can be edited

"Allow user to drag to change order or right click and select to remove from queue." Up Next is three parts (see
"Play Next and Add to Queue"): the songs stepped back over with Previous (`order[pos+1..=top]`), the queued songs
(`queued`), then the rest of the order (`order[top+1..]`). `PlayQueue` (both versions) gains:

- `remove_upcoming(index)` (an index into `up_next()`; returns the path, or None when out of range): a stepped-back
  song is removed from `order` (and `top` moves down by one), a queued song from `queued`, a song of the rest from
  `order`. A removed song that came from the list (stepped-back or rest) goes into `removed`, unless it is the song
  playing: `_upcoming()` and `_restart_album()` leave `removed` songs out, so a removed song stays out when the order
  is built again (another shuffle mode, repeat album) until a new list is played (`start()` empties `removed`).
- `move_upcoming(src, dst)` (indices into `up_next()`, `dst` counted after the move; False when either is out of
  range or they are equal): the song is taken out of its part (without going into `removed`) and put at `dst`, into
  the part of the song it is now placed before (at the very end: the rest of the order). So a song dragged to the top,
  before queued songs, becomes queued; a queued song dragged among the list's songs becomes part of the order.
  `inserted` positions are kept pointing at the same songs whenever `order` changes.
- Parity vectors `edit_runs` in `python_queue.json` (moves and removals within and across the three parts, then
  next/previous/shuffle/repeat album).

In the Up Next panel and in Now Playing's Up Next view: a row can be dragged to another place (a press becomes a drag
after 5 px; a line in the accent colour with a small circle at its left end shows the gap it will drop into; the
list scrolls when the pointer is near its top or bottom edge; only the primary button drags), and a right-click
opens a menu with one item, **Remove from Up Next**. After either, the song that follows gaplessly is set again.

### 1. Change Cover… in the menus, and Search Cover Online

"Change cover tab should be displayed when user right clicks then selects to change jacket. Next to change cover,
there should be option to search cover; it should redirect user to browser that searches image of [artist name]
[album name]." Every song menu (right-click, and "…"), every album card's menu and the album page's menu get
**Change Cover…**, which opens the Cover window for that song's album (the window of "Inspecting and changing a
cover", with Change cover… as before). In the Cover window, right after **Change cover…**, a button **Search Cover
Online** opens the system's browser at Google Images, `https://www.google.com/search?tbm=isch&q=` + the URL-encoded
query `<album artist (else artist)> <album>` (a song without an album: `<artist> <title>`; parts that are unknown are
left out). The query is built by one core function in both versions (`covers.cover_search_url()`), with vectors.

### 2. The Library page as a list

"User should have the option to have All Songs, Folders etc. to be in a list." New setting `library_layout`
(Appearance group, label "Library page", choices "Tiles" (default) and "List"; not a Detection setting). List shows
the Library page's entries (the fourteen, then the custom tabs of item 6) as rows 44 px high, the width of the page:
the entry's icon in the accent colour, its name in bold and its count in secondary text on the right, a line between
rows, hover in the theme's hover colour; a click opens the entry as a tile click does. The Library page's title row
gets two small icon buttons on its right (tiles, list) that switch the same setting (the one in use is drawn on).

### 3. Choosing genres to merge

"User should be able to merge the genre folders/lists then rename them." The Genres page's title row gets a pill
button **Select**. In select mode a click on a card toggles it (a filled check mark in the accent colour in the
cover's top-right corner, a ring in the accent colour around the cover) instead of opening it, and the title row
shows "N selected", **Merge…** (enabled from two genres), **Rename…** (exactly one) and **Done** (leaves select mode
and clears the selection). Merge… asks for the merged genre's name in one dialog (a combobox listing the selected
genres, prefilled with the one with the most songs, and free to type a new name), then confirms how many files will
change, as Merge N genres… did. Ctrl-click (Cmd-click on macOS, where Ctrl-click is a right-click) still selects
without select mode, and the page's hint names the right key for the system.

### 4. Instrumental songs: the cover in the centre

"If song is instrumental, jacket should be automatically centered." When the song's lyrics are marked instrumental
(`[au: instrumental]` from LRCGET/LRCLIB) and Now Playing shows the Lyrics view, the page uses the centred layout: the
cover with the title and the artist under it and "Instrumental" under them in secondary text (no lyrics column, no
Get lyrics). Up Next and Details keep the two halves.

### 5. Back from Now Playing

"After clicking on a song then full screening, there should be an option to return in the full screen top left.
Return to whatever was the last screen, i.e. search bar result, all songs etc." Now Playing gets a back button at
its top left: a chevron and the name of the page it returns to ("All Songs", "Search", the album's name, "Genres",
a playlist's name…), drawn in the accent colour, pointer cursor. A click goes back to that page as the mouse's back
button does (a search page comes back with its text and results). It is shown only when there is a page to go back
to.

### 6. Custom tabs

"Allow user to add custom tabs like High Res or anything via files. Make it benefit the fact this is open source."
A **tab** is a saved set of rules that picks songs from the library, shown in the sidebar like a playlist. No code
runs, so a shared tab file is safe to open.

- Core module `realhires/smarttabs.py` / `rust/crates/core/src/smarttabs.rs`. A tab is JSON:
  `{"format": "universal-music-player-tab", "version": 1, "name": "Hi-Res", "match": "all" | "any", "rules": [{"field":
  …, "op": …, "value": …}, …], "sort": <field>, "descending": false, "limit": 0}`. Fields: text `title`, `artist`,
  `album`, `album_artist`, `genre`, `composer`, `format` (the codec as the Quality column's tooltip names it, e.g.
  "FLAC", "MP3"), `folder` (the song's folder path), `quality` ("Hi-Res Lossless", "Lossless" or "Lossy"); numbers
  `year`, `bits` (0 for lossy), `sample_rate` (Hz), `bit_rate` (kbps), `duration` (seconds), `added_days` (days since
  the file's modification time); yes/no `lossless`, `liked`, `disliked`. Operators: text `is`, `is_not`, `contains`,
  `not_contains`, `starts_with` (case-folded); numbers `=`, `!=`, `>`, `>=`, `<`, `<=`; yes/no `is`. `matches(tab,
  track, ctx)` (ctx: liked and disliked sets, the time now) and `tab_songs(tab, tracks, ctx)` (the matching paths,
  sorted by `sort` then title, at most `limit` when it is above 0). `check_tab()` raises `TabError` with a full
  sentence for a missing name, an unknown field or operator, a value of the wrong kind, or a format/version it does
  not know. `TEMPLATES`: "Hi-Res" (quality is "Hi-Res Lossless": the rules are a flat all/any list, so the badge's
  own definition stands in for "lossless and (bits >= 24 or sample_rate > 48000)"), "Lossy" (lossless is no),
  "Added in the last 30 days" (added_days <= 30, sorted by added_days), "Long songs" (duration >= 600). A tab
  without rules has every song; a new rule starts with an operator every song passes (text contains "", number
  >= 0, yes/no is Yes), so the count does not drop to 0 before a value is typed; Quality's value is chosen from a
  menu (shown translated, stored in English). Names are unique case-insensitively; at most 100 rules, a limit of
  0..100000, files over 1 MB are skipped.
- Files: one `.json` per tab in the tabs folder (`tabs` in `store.data_dir()`, `$REALHIRES_TABS` overrides it),
  read in file-name order (`load_tabs()`, which skips files that are not tabs and says which); `save_tab()` (written
  through a temp file), `delete_tab()`, `export_tab(tab, path)`, `import_tab(path)` (copied into the folder; a taken
  name gets " 2", " 3"…), `tab_file_name()`. Both versions write the same bytes (vectors `python_tabs.json`: rule
  evaluation on invented tracks, every check message, file round trips).
- Sidebar: a heading **Tabs** after Playlists, with each tab (a filter icon) and **New Tab…**. The Library page lists
  the tabs after its fourteen entries, with their song counts. A tab's page: its name as the title, "N songs, M
  minutes", Play and Shuffle, and the song table (column kind "songs"). A right-click on a tab in the sidebar (and
  "…" on its page): **Edit Tab…**, **Export Tab…**, **Delete Tab…** (confirmed; the file is deleted) and
  **Colour Label** (the label follows a rename and goes with a delete). Saving a new tab, importing one or dropping a
  tab file opens its page; renaming a tab renames its file.
- The tab window (New Tab… / Edit Tab…): Name; "Start from" (the templates, New Tab… only); "Match all / any of these
  rules"; one row per rule (field menu, operator menu fitting the field, value: an entry, or Yes/No); Add rule and a
  remove button per row; Sort by (field menu and Descending); Limit (0 = no limit); a live line "N songs match"; Save
  and Cancel. Errors from `check_tab()` are shown under the rules and keep the window open.
- Settings → Library gets **Import tab…** and **Open tabs folder**. The Rust app also imports a tab file dropped onto
  its window (as themes). The folder is read at start, after every change made in the app, and whenever the Library
  page or a tab's page is shown, so files copied into it appear without a restart.

### 7. The equalizer with bit-perfect playback

"Is it possible for bit perfect and EQ to work together? Currently Bypassed while bit-perfect playback is on." While
bit-perfect playback is on and the equalizer is on, the equalizer is applied (it is no longer bypassed); everything
else of bit-perfect playback stays: the device runs at the song's own rate, in exclusive mode / on the hardware
device, and the volume control is not used (gain 1, the slider disabled as before). The equalizer runs in 64-bit
float on the decoded samples; when the device takes integers, the result is converted with TPDF dither (±1 LSB of the
output format) and clamped. With the equalizer off the output is bit-perfect exactly as before (the tests' bit-exact
checks keep passing). Playback info's "Bit-perfect" line then reads "No: The equalizer is on, so the samples are
changed. The device still runs at 96 kHz in exclusive mode." (the rate and the access from the plan), and the
Equalizer window's note reads "Bit-perfect playback is on: with the equalizer on, the sound is not bit-perfect. The
device still gets the song's own sample rate." The texts come from `bitperfect` in both versions (vectors).

### 8. The Equalizer window's close button

"Equalizer X button is not on the actual right." In Japanese (and with the bit-perfect note) the Rust window's
content was wider than its fixed width, so the content overflowed and the title bar with its X kept the smaller
width. Both apps: the Equalizer window is as wide as its content in every language, and its title bar (with the
close button) spans the whole window. The preset row wraps to a second line rather than overflowing when it is too
wide. A test opens the window in Japanese with bit-perfect on and checks that no widget lies outside the window.

### 9. Colours

"Currently quality color is all gray, allow user to customize the color code each quality type. In fact, allow user to
color code anything."

- **Every colour the app draws is a theme colour.** Besides the eight `COLOR_KEYS`, a theme may set the colours that
  are now derived from them (`EXTRA_COLOR_KEYS`, each with a label and its derivation from the eight, in
  `themes.py`/`themes.rs`): `row_hover`, `zebra`, `selection`, `field`, `placeholder`, `placeholder_icon`,
  `disabled`, `on_accent`; the quality colours `quality_hires`, `quality_lossless`, `quality_lossy`; the verdict
  colours of the Quality Check page (`verdict_fake_lossless`, `verdict_fake_hires`, `verdict_suspicious`,
  `verdict_real_hires`, `verdict_cd`, `verdict_lossy`, `verdict_error`); and `calendar` (the tint of days with plays).
  `themes.colors(theme)` returns all of them (a theme's own value, else the derivation), with vectors. Built-in
  themes keep their look, except that the quality colours are no longer grey: Hi-Res Lossless in gold (`#c9a227`
  in light themes, `#e0b84a` in dark ones), Lossless in the accent colour, Lossy in the secondary text colour.
- The theme editor shows the eight colours as before, then a section **More colours** with every extra colour (its
  swatch shows the derived colour while it is not set, and a small Reset button returns it to derived). Exported and
  imported theme files carry the extra colours that are set; older files without them keep working.
- **Quality colours** are used by the playback bar's quality badge (outline and text) and the Quality column of the
  song tables (the text).
- **Colour labels.** Every song menu, album card menu, artist/album artist/genre/year/composer card menu, playlist
  menu and tab menu gets **Colour Label ▸** with Red, Orange, Yellow, Green, Blue, Purple, Grey (fixed colours that
  read on light and dark themes), **Custom…** (the system's colour chooser) and **None**. Labels are kept in
  `player.json` as `labels`: `{"song": {path: "#rrggbb"}, "album": {album key: …}, "artist": {…}, "album_artist":
  {…}, "genre": {…}, "year": {…}, "composer": {…}, "playlist": {id: …}, "tab": {name: …}}` (PlayerState
  `label_of(kind, key)`, `set_label(kind, key, color or None)`, vectors). A label is drawn as a dot 8 px wide: before
  the title in song tables (and Up Next), at the bottom-left corner of a card's cover, and after a playlist's or tab's
  name in the sidebar.
- As built: both apps use the same derivations (the Python app's former ones), so the Rust app's text fields are the
  "Text fields" colour (grey in Light) and its missing covers the grey placeholder. "Selected item" colours the
  sidebar selection (and the selected song row in Rust; Python's tables keep their accent-filled row). Not theme
  colours: the Quality Check card rings, the plots, the error/warning/ok texts, the Your Stats hero cards and egui's
  text-selection highlight. Label keys of artists, album artists, genres and composers are case-folded, since the
  groupings join names in any case; albums use the album key, years are kept as written, playlists by id, tabs by
  name. A playlist's menu (right-click in the sidebar or on a Playlists card) has Play, Shuffle, Rename…, Delete… and
  Colour Label. The Rust editor's More colours grid drops to one column below 660 px.

### 10. Lyrics filling Now Playing

"Allow synced lyrics to be full screen." The lyrics header (next to A− / A+) gets a button **Lyrics only** (an
expand icon; on while active). While it is on, the cover column is hidden and the lyrics use the whole page width,
centred, one step (4 px) larger than the chosen size; the header with the Lyrics / Up Next / Details switch stays.
Pressed again, or Esc, brings the cover back. It lasts for the session (`lyrics_wide`) and applies to synced and plain
lyrics (an instrumental song or a song without lyrics keeps the centred cover).

### 11. Swiping the cover to the album's songs

"Allow user to drag/swipe jacket while in full screen to see album's playlist and make the current song's title
bold." On Now Playing, dragging the cover sideways by more than 60 px (or a horizontal scroll / trackpad swipe over
it) turns the left half to the album's songs: a list of the album's tracks in track order (number, title, time), the
song playing in bold with the speaker icon, hover in the theme's colour, a double-click plays that song with the album
as the list. Two small dots under it (cover, songs) show which one is shown and switch on a click; swiping the other
way returns to the cover. A click on the cover without a drag still opens the Cover window. The choice lasts for the
session and follows the song (a song from another album shows that album's songs).

### 12. Properties: Acquire Metadata and searching the web

"Acquire data should be under properties. Additionally acquire data should have option for google as well: if they
select a song then want to acquire the data for composer, allow user to press a button that redirects them to their
browser with an already googled result, then if copied, autofill."

- In every menu, **Acquire Metadata…** comes right after **Properties…** (and Album Properties…).
- The Properties window gets **Acquire Metadata…** at the bottom left (it opens the MusicBrainz window for the same
  songs, as the menu item does).
- Every field of the Properties window gets a small **Search** button (a magnifier icon, tooltip "Search the web for
  the composer") at its right end. A click opens the browser at `https://www.google.com/search?q=` + the URL-encoded
  query: for a song, `"<title>" <artist> <field>`; for several songs (Album Properties), `"<album>" <album artist>
  <field>`; the field's English name in lower case ("composer", "release date" for the date, "genre", "album artist",
  "track number", "disc number"…), or its Japanese name when the language is Japanese. The query comes from one core
  function (`tagedit.web_search_url(field, values, language)`, vectors).
- After the click the window watches the clipboard for up to two minutes (Tk: `clipboard_get()` every 500 ms; Rust:
  the system clipboard through `arboard`): the first new text that differs from what the clipboard held at the click,
  trimmed, one line, at most `MAX_VALUE` characters, is put into that field (the field flashes in the accent colour
  and the note "Filled in from the clipboard." appears under the fields). It is not saved until Save. Clicking
  another field's Search, closing the window or Save stops the watch. A note under the fields says, while watching:
  "Copy the answer in your browser and it will be filled in here."

### 13. Your Stats: the day's songs beside the calendar

"If user press your stats then clicks on a date, use the space next to calendar, it's wasted space." The calendar
keeps its size on the left, and the day's plays (and the hint "Click a day to see the songs you played on it.") fill
the space to its right, as tall as the calendar and scrolling inside it when longer. When the page is narrower than
the calendar plus 360 px, the list goes under the calendar as before.

### 14. Details in the centre

"When user clicks details, details should be centered like the jacket." Now Playing's Details view is one block
centred vertically in the right half (and horizontally, the labels and values kept in their two columns), as the cover
block is in the left half; a long file path wraps within the block. When the block is taller than the page it starts
at the top and scrolls.

## 2.4 (asked for on 2026-11-25, after 2.3.0 was released)

"Folder cannot be scrolled, for stats allow to click the artist and songs, stats of the most played songs (like a
leaderboard), location of where the song was played with the calendar, analyze whether are song are sad up-tempo etc.
and create playlist." Asked about the location's source, the user chose the approximate location from the internet
(off until turned on in Settings, kept only on the computer). Everything below is built in both apps, with Japanese
texts (`i18n/ja/67-stats-2.4.json`, `68-places-2.4.json`, `69-moods-2.4.json`), parity vectors for the core, and
tests that also run at 1024 × 768.

### 1. Folders scroll

The Folders page must scroll with the mouse wheel, the trackpad and the scroll bar however many subfolders and songs a
folder holds, in both apps: the subfolders and the songs of a folder form one scrolling page (the subfolders above the
songs), not two boxes of fixed height.

The causes found (2026-11-25): in the Rust app the subfolders were drawn straight into the page, which has no scroll
area of its own, so a folder with more subfolders than the window holds could not be scrolled at all (wheel, trackpad
or scroll bar), and the songs' table below them got only the height that was left, none when the subfolders filled
the window. In the Tk app the subfolders were a list of their own above the songs, whose `configure(height=…)` had no
effect (a frame takes the requested size of the widgets packed into it, 120 px), so it stayed about three rows tall
and scrolled on its own while the songs scrolled in a second box. Both apps now show one list: the subfolders are its
first rows (a folder icon, the name and the number of songs; one click opens one, they stay first when the songs are
sorted), the songs follow, with the song columns' headings above the list only when the folder has songs of its own.

### 2. Your Stats: names are links, and a leaderboard

- Every song, artist, album and genre named on Your Stats (the cards, the top lists of Details, the day beside the
  calendar) is a link: a song plays it (with the songs of that list as the queue), an artist opens the artist's page,
  an album its page, a genre its page. The pointer becomes a hand over them, and the song menu opens on a right-click
  of a song.
- **Leaderboard**: a section of Your Stats (and a page of its own opened from it, "Most Played") ranking the most
  played songs of the chosen period (the periods Your Stats already has): rank, cover, title, artist, plays and
  minutes listened, the top three marked; a switch between Songs, Artists and Albums; up to 100 rows; ties share a
  rank. Play / Shuffle play the ranked songs in rank order. The ranking is computed in the core (`stats.leaderboard()`)
  with vectors.
- Settled while building (2026-11-25): only rows with at least one counted play (30 s, or half of a shorter song) are
  ranked; they are ordered by plays, then by the whole minutes listened (rounded as shown), then by name, and rows
  with the same plays and minutes share a rank (1, 2, 2, 4); the keys are those of the top lists (an artist is the
  song's artist field, as in Details). An artist's or album's songs are played most played first. The section on Your
  Stats shows the first 10 rows, a "See All" link opens Most Played (with Back, the period menu, Play, Shuffle and the
  switch); the switch is kept for the session and shared by both. The top three ranks sit on gold, silver and bronze
  badges. The song links of a card play the period's ranked songs, those of Details' top songs that list, those of
  the day beside the calendar the day's songs; a name the library does not hold (a song whose file is gone, an
  artist, album or genre no longer in it) is not a link.

### 3. Where a song was played

- Setting `play_location` (Library or Playback group, off by default) and `location_server`. When on, the app asks a
  free IP geolocation service for the computer's approximate place (city, region, country, and the rounded latitude and
  longitude the service gives) once when it starts and again after at most every 2 hours while music plays, and
  stores the place with each play in the play history (`library.sqlite`, new columns; old plays have none). Only the
  request itself goes out (the service sees the IP address); no song, path or tag is ever sent. The client follows the
  service's published limits, names the app in its User-Agent, honours Retry-After, never retries in a loop, and a
  failure only leaves the place empty. Tests never contact the real service (a fake server, as for LRCLIB).
- The calendar of Your Stats shows where music was played: the day beside the calendar names the place of each play,
  and a "Places" part of Your Stats lists the places of the period with their plays and minutes (a click shows that
  place's songs). Settings has **Forget play locations** (confirmed), which clears the stored places but keeps the
  plays.
- The service is chosen by the implementer after reading its terms (free use without a key over HTTPS, no
  registration); the choice, its limits and its terms are recorded here and in the README, which also says plainly what
  the setting sends.

**Built (2.4).** The service is **FreeIPAPI**'s free API, `https://free.freeipapi.com/api/v1/json/`
(`places.DEFAULT_SERVER`, the default of `location_server`), chosen on 2026-11-25 after reading the terms of FreeIPAPI,
ipwho.is, ipapi.co and ipinfo.io. FreeIPAPI says it is "free for both commercial and non-commercial use with no account or
API key required", its free plan includes TLS/SSL and "Commercial use allowed", and it allows 60 requests a minute (10 in
10 seconds) per address (https://freeipapi.com/rate-limit); its terms (https://freeipapi.com/terms) ask for reasonable
use (no scraping, no querying of large IP ranges) and say nothing against keeping the answer. ipapi.co's terms forbid
keeping its data longer than 24 hours (a play history keeps it for good), ipinfo.io needs a token and gives only the
country for free, and ipwho.is (1,000 requests a day, no key) grants use "for personal or internal business purposes"
only; its answers are still understood, so `location_server` can point at it. What goes out: one GET of that address
with the User-Agent `UniversalMusicPlayer/<version> ( <home page> )` and `Accept: application/json`, nothing else (no
query, no song, path or tag); the service sees the IP address, which is how it finds the place. The answer's city,
region, country, country code and latitude/longitude rounded to 2 decimals are kept (`places.Place`); everything else
it says is dropped.

- Core: `realhires/places.py` / `rust/crates/core/src/places.rs` (vectors `python_places.json`). `GeoClient` sends one
  request at a time at least `MIN_INTERVAL_S` (2 s) apart; a 429/503 answer's Retry-After (else 10 minutes, at most 6
  hours) is kept in `not_before` and the lookup gives up at once (no request before that time); server errors and
  network errors are tried `MAX_ATTEMPTS` (3) times in all with a 2 s, then 4 s back-off; other 4xx answers and
  answers without a place fail at once. `parse_place()` reads FreeIPAPI's field names (`cityName`, `regionName`,
  `countryName`, `countryCode`, `latitude`, `longitude`) and ipwho.is's (`city`, `region`, `country`, `country_code`,
  `success`/`message`), cleans the names (`MAX_NAME` 100 characters) and drops coordinates out of range. `place_text()`
  ("Shinjuku, Tokyo, Japan", a region or country named like the part before it left out) and `place_key()` (the
  names case-folded). `PlaceCache.due()`: a lookup at once the first time (the app starts with the setting on, or it is
  turned on, or the service is changed), then only while music plays and `REFRESH_S` (2 hours) after the last one
  began, never before `not_before`; a failure leaves the place empty and is not retried before the next 2 hours (no
  loop). `period_places()` (the places of a period's plays: plays counted as in `stats.counted()`, minutes, songs,
  most played first) and `place_songs()`.
- `library.sqlite`: the `plays` table gained `place_city`, `place_region`, `place_country`, `place_country_code`,
  `place_latitude`, `place_longitude` (added with `ALTER TABLE` to older databases; their plays have none).
  `add_play(…, place=)` (Rust `add_play_at()`; `add_play()` keeps its three arguments), `plays()` gives each play's
  `place` (`stats.Play.place`), `forget_places()`, `places_count()`. `stats.day_plays()` rows carry `place`.
- Both apps: the lookup runs in a thread of its own; the Tk player's `PlacesMixin` (`realhires/player_places.py`)
  takes its answer in every second (`_places_tick()`), the egui player's `places_tick()` every frame
  (`rust/crates/gui/src/places.rs`); a play is stored with the place found last (`play_place()`, None while the
  setting is off). Settings → Playback: the switch and the service (ordinary rows), then the note naming exactly what
  is sent and to which host (HTTPS or, for an `http://` address, "unencrypted HTTP"), the lookup's state ("Approximate
  place now: … (looked up at 14:05)", "Turned off…", or why none was found), how many plays have a place, and
  **Forget play locations…** (confirmed). The day list of the calendar puts a line with a pin and the place's name
  above each run of plays made at the same place ("Place unknown" for plays without one, shown only when the day has
  places). Your Stats ends with **Places**: a row per place of the period with "N plays · M min" (a hint pointing at
  the setting when it is off); a click opens the place's page (`show_page("place", place=key)` / `Page::Place(key)`):
  its name, the period's minutes and plays there, Play, Shuffle and its songs, most played first, with the Played
  column telling when each was last played there. Back and Now Playing's back link name the place.

### 4. Moods, tempo and playlists

- Core `realhires/moods.py` / `rust/crates/core/src/moods.rs` analyses each song on this computer, from its audio, with
  NumPy only in Python (no new dependency): the tempo (BPM, from an onset envelope's autocorrelation), the energy
  (loudness), the brightness and whether it is in a major or a minor key (chroma against key profiles). From these it
  gives labels: **Up-tempo** / **Mid-tempo** / **Slow**, **Energetic** / **Calm**, and a mood among **Happy**,
  **Sad**, **Chill**, **Intense** (thresholds as module constants, documented). The labels are estimates and the app
  says so. Both versions give the same labels and BPM (within rounding) on the test songs (vectors).
- Results are kept in `library.sqlite` (a `moods` table keyed by path, size and modification time), so a song is
  analysed once until it changes. The analysis runs in the background after library updates, one song at a time at a
  low priority (setting `analyse_moods`, on by default; its progress shows in the sidebar's status like the library
  update).
- A **Moods** entry on the Library page (and in the sidebar's Library list) opens a page with a card per mood and per
  tempo (with song counts); a card opens its songs with Play, Shuffle and **Create Playlist**, which makes an ordinary
  playlist of those songs (named e.g. "Sad songs", a taken name gets " 2"). Song lists can show **BPM** and **Mood**
  columns (choosable, as the other columns), Details on Now Playing shows the mood, tempo and key, and custom tabs get
  the fields `bpm` (number), `mood` and `tempo` (text, chosen from a menu like Quality).
- **How a song is analysed** (`moods.py`'s docstring has the details; the Rust module repeats every step): FFmpeg
  decodes at most 90 s (from 30 s in, as late as a whole 90 s stretch still fits, or all of a shorter song) as two
  channels at 22,050 Hz, below normal priority (`nice` on macOS and Linux, the below-normal class on Windows), and
  the two are averaged. *Tempo*: a spectral-flux onset envelope (1,024-point Hann frames every 256 samples, about
  86 per second; log(1 + 1000·|X|), the rise summed over the bins, the 0.5 s local mean taken off), its
  autocorrelation over 50–210 BPM weighted by a log-normal prior around 120 BPM one octave wide; the best peak must
  lie 0.05 above the median of those lags (noise has no beat, BPM 0); a peak at half the lag at least 0.8 as strong
  makes the tempo twice as fast; the lag is refined by parabolas through its peaks at 1–4 times the lag. *Energy*:
  the RMS level in dBFS. *Brightness*: the spectral centroid of the average power spectrum. *Key*: a chroma vector
  (8,192-point frames, 65–2,100 Hz, each bin to its nearest pitch class) against the 24 Krumhansl–Kessler profiles.
- **Labels and thresholds**: Up-tempo from 120 BPM, Slow below 90, else Mid-tempo; Energetic from −16 dBFS, else
  Calm. The mood: the valence is the mode (major positive), or the brightness (from 1,500 Hz positive) when the best
  major and minor correlations lie less than 0.05 apart; the arousal is high when Energetic (+1), Up-tempo (+1) and
  Slow (−1) add up to at least 1. Positive and high: Happy; positive and low: Chill; negative and high: Intense;
  negative and low: Sad. A stretch quieter than −60 dBFS or shorter than 1 s gets no labels. On the invented test
  songs (clicks over major and minor chord progressions, 56–200 BPM) the BPM is within ±2 and the mode right; a
  90 s stretch takes about 0.35 s, decoding included.
- **The table** `moods` of `library.sqlite`: path (key), size, mtime_ns, bpm, energy, brightness, key, mode, labels
  (JSON: tempo, energy, mood) and the analyser's version (`ANALYSER_VERSION`, 1); a song is analysed again when its
  size or modification time changes or the version is another, and its old labels are shown until then. A song that
  cannot be decoded is not written, so it is tried again after the next library update.
- **Details settled while building both apps**: the job's progress ("Analysing moods: 3 of 120 songs") is the least
  important text of the sidebar's status (it never replaces another one) and is cleared when the job ends; new
  results reach the pages at most every 2 s while it runs; the Moods page says how many songs are analysed and that
  the labels are estimates, the column menu says "BPM (estimated)" and "Mood (estimated)", the cells' tooltip lists
  everything found, and Details' rows are "Mood (estimated)", "Tempo (estimated)" and "Key (estimated)". The cards
  are Happy, Sad, Chill, Intense, then Up-tempo, Mid-tempo, Slow, each in its own colour; a card's songs are sorted
  as All Songs is in each app. Create Playlist stays on the card's page and says what it made ("Made the playlist
  “Sad songs” with 12 songs."); the playlist's name is in the language in use. Turning `analyse_moods` off stops a
  running job (the results are kept).

## 2.5 (asked for on 2026-11-25, after 2.3.0 was released and while 2.4.0 was being finished)

The user's list, each point quoted under its heading. Everything is built in both apps, with Japanese texts in the
part's own file (`i18n/ja/7x-<part>-2.5.json`), parity vectors for every new piece of shared maths or data, and
tests that also hold at 1024 × 768. New settings are not Detection settings (they never change `settings_key()`).

### 1. For You: playlists made from likes, retention and listening time

"Make playlist algorithm based on user like and retention for the songs and time played back."

- Core `realhires/recommend.py` / `rust/crates/core/src/recommend.rs` (vectors `python_recommend.json`). Inputs: the
  library's tracks, the whole play history (`Library.plays()`), the liked and disliked sets and the time now. No
  randomness that differs between the versions (a day's order comes from SHA-1 of the date and the path).
- Per song, from its plays: `r` of a play is the part of the song heard, `min(1, seconds / duration)` (a play without
  a known duration: `min(1, seconds / 30)`); `w` of a play is its recency weight `0.5 ** (age in days /
  HALF_LIFE_DAYS)` (60). **Retention** is the smoothed, recency-weighted mean of `r`: `(Σ w·r + PRIOR_R·PRIOR_N) /
  (Σ w + PRIOR_N)` with `PRIOR_R` 0.5 and `PRIOR_N` 2, so one play never decides it. **Time** is `Σ w·seconds`.
  **Score** = `LIKE_POINTS` (2.0) when liked + `RETENTION_POINTS` (4.0) × (retention − 0.5) + log2(1 + time / 180)
  (three minutes of recent listening are worth one point). A song never played and not liked scores 0. Disliked
  songs and songs no longer in the library are never in a mix. `song_stats()` returns per song: plays (counted as in
  `stats.counted()`), skips (plays that are not counted), seconds, retention, last played, score.
- The mixes (`recommend.mixes()` → `[{"id", "name", "description", "paths"}]`, in this order, a mix with fewer than
  `MIN_SONGS` (5) songs is left out):
  - **Favourites Mix** (`favourites`): the songs with the highest scores above 0, at most 50.
  - **On Repeat** (`on_repeat`): the songs heard most in the last 30 days (by counted plays, then seconds), at most 30.
  - **Rediscover** (`rediscover`): songs you liked or heard to the end often (at least 3 counted plays and a
    retention of 0.6 or more) that were not played in the last 60 days, by the score without the recency weight, at
    most 30.
  - **New For You** (`discover`): songs never played (no counted play), ranked by how much you like their artist,
    album and genre (the mean score of the played songs that share it; artist counts twice), only those above 0, at
    most 30.
  - **Daily Mix** (`daily`): 40 songs for today: 24 from the favourites' candidates, 8 from Rediscover's and 8 from
    New For You's (missing ones filled from the favourites), put in the order of SHA-1(`YYYY-MM-DD` + path), so it
    changes every day and both apps show the same one.
  - In every mix no artist has more than `MAX_PER_ARTIST` (4) songs (Daily Mix: 3), and two songs of one artist do
    not follow each other where the mix can avoid it (`spread_artists()`).
- Both apps: a new Library entry **For You** (after Playlists, on the Library page, and in the sidebar's Playlists
  section above Liked Songs; a sparkle icon drawn as a vector). Its page shows a card per mix (the playlist mosaic
  of its first songs, the name, "N songs" and the description in secondary text) and one line on how they are made:
  "Made on this computer from your likes, how much of each song you listen to and the time you spend with it."
  Without mixes: "Play and like some songs, and your mixes will appear here." A mix's page: the mosaic, the name, the
  description, "N songs, M minutes", Play, Shuffle and **Save as Playlist** (an ordinary playlist with the mix's
  name, a taken name gets " 2"; the page says what it made), then the song table in the mix's order, with the usual
  song menu. The mixes are computed when the page opens and again after a song is logged, liked or disliked.
- **Settled while building** (the constants and rules are in `recommend.py`'s docstring, which the Rust module
  follows step by step). *Time* is `Σ w·seconds·r`, not `Σ w·seconds`: with every second counting, a song skipped
  after ten seconds a hundred times collected enough "listening" to score +0.8 and enter the favourites; counted by
  the part heard it scores −1.5, and a song heard to the end counts in full. A dislike takes `LIKE_POINTS` off (it
  only matters for New For You, where one disliked song speaks against its artist). On Repeat and Rediscover take
  only songs with a score above 0 (Rediscover: the score without the recency weight, at least one play, and the
  *plain* retention ≥ 0.6, because the weighted one fades to 0.5 for exactly the songs it is about). New For You
  leaves out liked songs (they are favourites) and songs skipped more than once (`DISCOVER_SKIPS`), ranks by
  `(2·artist + album + genre) / 4` over the songs the user knows (a counted play, a like or a dislike) plus the
  song's own score, a missing tag counting 0. The Daily Mix draws each part from the best three times as many
  candidates (24, 24, 72) in the day's order, so its songs change with the day, not only their order. The artist of
  a song is the first name of its artist field (else of the album artist), any case; songs without one are not
  limited; when the limit leaves a mix under `MIN_FILL` (12) songs it rises one song at a time, or a library of one
  or two artists would get no mix at all. Scores are ordered as whole millionths with the path as the tie-break, so
  a last-bit difference of `pow` or `log2` between platforms cannot change an order. Pages: the Library entry says
  "N mixes" or "No mixes yet"; Save as Playlist stays on the mix and names the playlist in the language in use; a
  mix that has gone (too few songs after a dislike or a cleared history) shows its page without songs; the Tk mix
  page numbers its songs as its playlist page does, the egui one does not (as its playlist page). The Japanese
  names are おすすめ, お気に入りミックス, ヘビーローテーション, 再発見, 新しい発見 and デイリーミックス.

### 2. The cover turns over like a record sleeve

"Swiping the cover to see the album's songs: the length and width should be within the album jacket, it should be
the similar aesthetic as flipping over a cd or vinyl jacket. Maybe make the background mirrored and blurred. Also
when flipping it, there should be some kind of animation."

- The album's songs (2.3, item 11) are the **back of the jacket**: drawn inside the cover's own square (same place,
  same size, same rounded corners), never wider or taller than it. Its background is the cover itself, mirrored left
  to right and blurred (`covers.back_picture()`: the picture is flipped, scaled down to 64 px, box-blurred three times
  with radius 3 and scaled up again), under a black scrim of 50 %, so the text reads on any cover: the album's title
  (bold) and artist at the top, then the tracks (number, title, time) in white, secondary texts in white at 70 %,
  the song playing bold with the speaker icon, hover as a white tint of 12 %. More tracks than fit scroll inside the
  square (wheel, trackpad, a thin bar). A double-click plays that song with the album as the list, as before.
- **The turn.** Swiping (a sideways drag of the cover, a sideways scroll or trackpad swipe over it), a click on one
  of the two dots under it, or the keys ← / → while the pointer is over it turn the jacket about its vertical axis in
  `FLIP_MS` (360 ms, ease in-out): the face shown gets narrower until it is edge-on at the half-way point, then the
  other face grows from the edge, darkened by up to 35 % while it is turned away, with the far edge drawn slightly
  shorter (a perspective of about 6 % of the height) where the toolkit can draw it. While the pointer drags, the turn
  follows it (a drag of the cover's width is a half turn) and on release it finishes when the drag passed 60 px or a
  quarter of the width, and springs back otherwise. During the turn the faces are pictures only (the cover, and the
  blurred back); the back's text fades in over 120 ms when the turn ends. With "reduce motion" there is none to read,
  so the turn is always shown; tests can set the duration to 0 (`REALHIRES_NO_ANIMATION=1`).
- The dots, the session-long choice and following the song stay as in 2.3.

Settled while building: the title and "Artist — Album" stay under the square while it turns (only the square is the
jacket). The measures of the back come from one function (`jacket.back_layout(size)`: four steps of text size and row
height by the square's size, 4 rows at 160 px, 12 at 480 px). A sideways drag may start anywhere in the left half, as
in 2.3, and the side changes when the pointer lets go (in 2.3: when the drag passed 60 px); "60 px or a quarter of the
width" is whichever is less. A sideways scroll keeps 2.3's meaning (one way the songs, the other way the cover); the
arrow keys always turn to the other face, in the key's direction, and a turn asked for during a turn goes back from
where it is. The easing is cubic. The far edge is drawn shorter and the near edge keeps the whole height, so the
jacket never leaves its square. An album without a cover turns as a plain sleeve in the placeholder's colour. In Tk
the back's text cannot be translucent: its colours are white mixed with the back's average colour (the fade too), and
the hover tint is a brightened copy of the row's pixels; the Tk app scrolls the back by whole rows (three a wheel
step), egui by pixels. A click on the back does nothing (a double-click on a song plays it), so the album is opened
from the front, the album's name or Go to Album.

### 3. Close buttons

"Acquire Metadata… and per-field Search buttons in Properties: there should be an X button."

- Rust app: the Properties window and the MusicBrainz (Acquire Metadata) window had no close button in their title
  bars (every other window has one). Every window of the app now has the **X** at the right end of its title bar;
  in Properties it does what Cancel does, in the MusicBrainz window what Close does (a lookup that runs is stopped).
  A test opens every window and checks for the close button. Tk app: the same windows close with the system's own
  close button and with Esc.
- While Properties watches the clipboard after a Search click (2.3, item 12), the note "Copy the answer in your
  browser and it will be filled in here." gets a small **X** (tooltip "Stop waiting for a copied answer") that stops
  the watch at once; the note then disappears.

Settled while building: Tag Tools, All Tags and its Add a field / Edit the field dialog (built after this item, for
11d) got the X as well: Close, or Cancel in the dialog, and nothing while files are written, as their buttons then.
The Quality check page's questions and messages in the Rust app are egui modal boxes without a title bar; their
heading row gets the X at its right end (No for a question, OK for a message), drawn as egui draws a window's.

### 4. Your Stats: the cards lead on, and a leaderboard you can filter

"The stats on the bottom like top song and top artist should redirect user after clicking. After clicking top
song, it should be more detailed like a leaderboard. Also there should be an option for top song by times played or
length played. Leaderboard should have a button to filter by year, month, week, day etc."

- Every card of Your Stats is one click target (hand pointer, the card lifts slightly on hover): **Top song** opens
  Most Played with Songs, **Top artist** with Artists, **Top album** with Albums, **Top genre** with the new kind
  Genres; the listening-time and plays cards open Details; the busiest-day card selects that day in the calendar and
  scrolls to it. (The names inside those cards are no longer links of their own: the whole card is.)
- `stats.leaderboard(plays, kind, top, by)` gains `by`: `"plays"` (as in 2.4) or `"time"`, which orders by the
  seconds listened (the whole minutes as shown, then plays, then the name) and ranks rows with the same minutes and
  plays together; and the kind `"genres"` (the genre's name; its songs most played first). Most Played gets a
  **Sort by** switch: **Times played** / **Time listened**; the number sorted by is drawn in the text colour and the
  other in secondary text. The switch is kept for the session and shared by the section on Your Stats.
- **Filtering by time.** Most Played has its own period control: the units **Day**, **Week**, **Month**, **Year**
  and **All time** as a segmented switch, and for the first four a row with ‹ and › and the period's name between
  them ("25 November 2026", "23 – 29 November 2026", "November 2026", "2026"); › is disabled at the present. Weeks
  run Monday to Sunday. Core: `stats.span_range(unit, offset, now, localtime, mktime)` → `(since, until)` and
  `stats.span_title(unit, offset, now, localtime)` (offset 0 is the day/week/month/year of `now`, −1 the one
  before), with vectors. Opened from Your Stats it starts from that page's period: Last 30 days → Month, This year →
  Year, Last year → Year one back, All time → All time. Without counted plays in the period: "Nothing was played in
  this period."
- Settled while building (2026-11-25): the cards that are not named above (songs played, listening hour, listening
  day, longest streak) open Details too, the listening hour and day scrolled to their charts; a right click on the
  top song's card still opens that song's menu. With "time" the same rows are ranked as with "plays" (those with at
  least one counted play), a row's songs come the longest listened first, and Play / Shuffle follow that order.
  Genres rows are one line (the name, a link to the genre's page). The three switches are segmented controls (a
  panel, the chosen segment raised) and each is one unit when the row wraps. ‹ is disabled when the history holds no
  play before the period shown (`Library.first_play()`), so one cannot page into years without music; a unit's
  button returns to the present. Core: `span_days(unit, offset, today)` and `span_name()` are the pure parts with
  vectors, `span_range()`/`span_title()` take the local time; a week across months or years reads "30 November – 6
  December 2026" / "28 December 2026 – 3 January 2027". The section of Your Stats keeps that page's period and the
  text "No plays yet in this period."; See All opens Most Played from that period.

### 5. Quality: hover for the bit rate and sample rate

"In all songs, album discography, artist discography and folder content, when user hovers upon quality, it should
display bitrate/kHz."

- `musiclib.quality_detail()` (the Quality cell's tooltip) now names the bit rate for every song that has one: a
  lossless song reads "24-bit/96 kHz · 2,304 kbps", a lossy one "MP3 · 320 kbps · 44.1 kHz" as before (vectors).
- The tooltip shows wherever a song's quality is shown: every song table (All Songs, album pages, the songs of an
  artist, album artist, genre, year or composer, folders, playlists, tabs, moods, search, Recently Played, Liked and
  Disliked Songs, Most Played), the playback bar's quality badge and Now Playing's Details. A test hovers the Quality
  cell on All Songs, an album page, an artist's songs and a folder in both apps.
- Settled while building (2026-11-25): the tooltip already appeared on every song table of both apps (they share one
  table each); what it lacked was the bit rate of lossless songs. A bit rate that rounds to 0 kbps is left out, and a
  lossless song without a known sample rate reads "Hi-Res Lossless · 4,608 kbps". An artist's page shows the artist's
  albums as cards (as since 2.0), so an artist's songs are the tables of those albums: the tests open an artist,
  click an album there and hover, and also hover a genre's songs. On the playback bar's badge the tooltip has a
  second line, "Playback info" (what a click opens, as the Rust app said before). In Details the Format row has the
  tooltip. The Rust app's badge could not be hovered in a 1024-pixel window, because the bar's LCD was at least
  280 px wide and ran under the Like button; the LCD now gets as narrow as 200 px.

### 6. Previous, Play/Pause and Next on the taskbar (Windows)

"When user hovers on app on task bar, allow user to skip, pause or play."

- On Windows both apps add a thumbnail toolbar to their taskbar button (the preview that appears when the pointer
  rests on it): **Previous**, **Play** / **Pause** (the icon and tooltip follow the state) and **Next**. Previous and
  Next are disabled when nothing plays, as in the playback bar. The icons are drawn by the app (white, or black when
  Windows' light taskbar is in use). Python: `realhires/taskbar.py` (ctypes: `ITaskbarList3`, the window procedure of
  the Tk toplevel wrapped to receive `THBN_CLICKED`); Rust: `rust/crates/gui/src/taskbar.rs` (the `windows` crate,
  `SetWindowSubclass`). Any failure leaves the app without the toolbar and is never shown to the user. Other systems:
  nothing changes (the modules do nothing there).
- The pure parts (button states from the player's state, the icon bitmaps) are tested everywhere; a Windows-only test
  adds the toolbar to a real window and sends it the button messages.

Settled while building: the pure part is a core module in both languages (`realhires/taskbar.py`,
`rust/crates/core/src/taskbar.rs`, vectors `python_taskbar.json`), so both apps draw the same pixels: the icons are
convex polygons on a 16-unit grid (two triangles for Previous and Next, as in the playback bar; straight edges on
whole pixels so they stay sharp at 100 %), 4 × 4 samples per pixel, 16 px × DPI / 96 (at most 96 px), made again
when Windows reports a changed setting or DPI (so switching the taskbar between light and dark changes their colour).
The buttons' command ids are 0x7A01–0x7A03, and only `WM_COMMAND`s whose high word is `THBN_CLICKED` are taken (a
menu command with the same id stays the window's). The window procedure only queues what arrived; the player's tick
(Tk, every 100 ms) or frame (egui, woken by the click) adds or updates the buttons and acts on the clicks; Previous
and Next clicks are ignored while nothing is loaded, as their disabled buttons would be. The tooltips are the playback
bar's texts, shown in the app's language (the Rust app updates them when the language changes). The Tk app wraps the
frame window's procedure on the first tick after the window is mapped (and adds the buttons at once if the taskbar
button exists already), gives it back in Quit, when the window is destroyed and at exit; the Rust app attaches from
eframe's creation context and looks up comctl32's subclass functions and `GetDpiForWindow` at run time, so that a
missing one only means no toolbar.

### 7. Playback info: choose the equalizer, gapless and the output device

"When accessing playback info, user should be able to choose equalizer, gapless and output device."

- In the Playback info window the Output section's rows **Device**, **Equalizer** and **Gapless** are controls: a
  menu of the output devices ("System default" first), a menu with Off, the built-in presets, My presets and
  "Open Equalizer…", and a switch. They act at once and are saved as the Settings page's and the Equalizer window's
  own controls are (`output_device`, `gapless`, the player state's equalizer). The rows of item 8 (ReplayGain,
  Resampling quality, Output format, Dither) and the DSP row of item 11 ("3 active" and **DSP Manager…**) are controls
  there too. A control that cannot apply (the volume with bit-perfect playback…) is disabled and says why.
- **Settled while building.** The Output section's rows are, in this order: Device (menu), Output, Output format
  (menu), Dither (menu), Bit-perfect, Resampling, Resampling quality (menu), ReplayGain (menu), Volume (slider),
  Equalizer (menu) and Gapless (switch); Output, Bit-perfect and Resampling stay texts. A control's row keeps its text
  (what Copy copies): the value, and after it the note shown under the control ("16-bit. Bit-perfect playback chooses
  the format: the song's own where the device has it."). Disabled with the reason as their note: the volume and the
  output format while bit-perfect playback is on, and dither while the output format is 32-bit float and bit-perfect
  playback is off ("Only used when the output format is 16-, 24- or 32-bit."). The Equalizer menu chooses a built-in
  preset (the graphic bands alone, the equalizer on), one of the user's presets, Off, or opens the Equalizer window,
  which follows when it is open; it shows "Custom" while the equalizer is none of them. "Resample to" is set in
  Settings only. The Output section and the Quality check are the window's right column, the track and the decoder
  its left one, so that the window fits a 1024 × 768 screen. The DSP row of item 11 is one more control row.

### 8. ReplayGain, dithering and resampling

"Add replay gain, high quality dithering and resampling."

- **ReplayGain.** Settings → Playback: `replaygain` ("Off" by default, "Track", "Album"), `replaygain_preamp_db`
  (−12…+12 dB, 0) and `replaygain_prevent_clipping` (on). Core `realhires/replaygain.py` / `replaygain.rs` (vectors):
  the gain is read from the song's tags (`REPLAYGAIN_TRACK_GAIN`, `REPLAYGAIN_ALBUM_GAIN`, `REPLAYGAIN_TRACK_PEAK`,
  `REPLAYGAIN_ALBUM_PEAK` in any case, from the file's and the stream's tags, and Opus' `R128_TRACK_GAIN` /
  `R128_ALBUM_GAIN`, which are 1/256 dB relative to −23 LUFS: + 5 dB), Album falling back to the track's gain. A song
  without tags uses the loudness the player measured itself: a background job like the moods job (FFmpeg's `ebur128`
  with the true peak, the whole song, below normal priority, one song at a time, only while `replaygain` is not Off)
  keeps each song's integrated loudness and peak in `library.sqlite` (table `loudness`, keyed by path, size and
  modification time; the song's file is never changed); the gain is −18 LUFS minus the loudness, and an album's is
  computed from its measured songs (the duration-weighted mean power). A song with neither plays unchanged. With
  Prevent clipping the gain is lowered so that peak × gain ≤ 1. The gain is applied as the first FFmpeg filter of the
  song (`volume=<x>dB`) in both apps, so gapless albums keep their levels in Album mode. Playback info's **ReplayGain**
  row says what was applied and where it came from ("Track gain −6.48 dB (from the song's tags)", "Album gain −5.10 dB
  (measured by the player)", "No gain known for this song yet", "Off").
- **Resampling.** `resampler_quality`: "Standard", "High" (default, as before) and "Very high" (soxr precision 20, 28
  and 33; FFmpeg builds without soxr use swr with a 32-, 64- and 128-tap filter), and `resample_to`: "Only when the
  device needs it" (default) or a fixed rate (44.1, 48, 88.2, 96, 176.4, 192 kHz) that every song is converted to when
  the device takes it (otherwise the device's rate, as before; Playback info says which and why).
- **Output format and dither.** `output_format`: "32-bit float" (default), "16-bit", "24-bit", "32-bit" integers
  (the device is opened in that format where it offers it; otherwise the nearest it offers, and Playback info says
  so), and `dither`: "Off", "TPDF" (default) and "Noise shaping" (TPDF with a second-order error feedback), used
  whenever the app itself converts to integers (an integer output format, and bit-perfect playback with processing
  on). Core `realhires/dither.py` / `dither.rs` with a seeded generator, so both versions give the same samples
  (vectors); without processing and at full volume a 16- or 24-bit song still reaches a same-depth device unchanged.
- With bit-perfect playback on, ReplayGain, a fixed resampling rate and the DSP chain follow the equalizer's rule of
  2.3: what is switched on is applied, the device keeps its exclusive access, and the Bit-perfect line names what
  changes the samples.
- **Settled while building.** *ReplayGain*: tags win over measurements (album tag, else track tag; a file whose tags
  hold only an album gain uses it in Track mode too), then the album's measured loudness (Album), then the song's.
  The job only notes songs whose tags hold a gain (table `loudness`: path, size, mtime_ns, lufs, peak_db, duration,
  tagged, version; `MEASURE_VERSION` 1) and measures the others with `ebur128=peak=true:framelog=quiet` (a mono song
  through `pan=stereo|c0=c0|c1=c0` first, as it is played); an FFmpeg whose ebur128 has no `peak` option gives the
  sample peak through `volumedetect`, one without `framelog=quiet` uses `framelog=verbose`, and one without ebur128
  measures nothing (songs then play unchanged). A measurement at or below −70 LUFS (silence) gives no gain; the
  pre-amp is limited to ±12 dB and the result to −60…+24 dB; without a known peak Prevent clipping lowers nothing; a
  gain of 0.00 dB adds no filter. The filter is `volume=<x>dB:precision=double`, x with two decimals. The row adds
  sentences: "This song has no album gain.", "The pre-amp of +2.00 dB is included.", "Lowered from +8.00 dB to prevent
  clipping.", and reads "Nothing is playing" while nothing plays. The gain of the song playing changes at once when
  the setting changes (it goes on at its position), but not when a measurement arrives while it plays. The job's
  progress ("Measuring loudness: 3 of 120 songs") is the least important text of the sidebar's status. *Resampling*:
  FFmpeg's own resampler gets `filter_size=32/64/128` (before, the Python app used its default of 32 and the Rust app
  256 taps for builds without soxr); "Resample to" is a menu of the six rates; the Resampling row reads "From 44.1 kHz
  to 96 kHz (soxr, High quality). This rate is chosen in Settings.", "None: the song already has the rate chosen in
  Settings, 96 kHz", or adds "The device cannot run at 192 kHz, so the rate chosen in Settings is not used.". *Output
  format*: when the device lacks the format asked for, the next larger integers are tried, then float, then smaller
  ones, and the Output format row says "The device has no 24-bit format, so 32-bit is used."; the Python app asks
  miniaudio for the device's native formats (a system mixer that takes only float keeps float). *Dither*
  (`dither.py`/`dither.rs`): samples become fixed-point numbers with 16 bits below the output's LSB; the noise is
  SplitMix64 used as a counter, two 16-bit numbers per sample (TPDF of ±1 LSB); noise shaping is the error feedback
  1 − 2z⁻¹ + z⁻², clamped afterwards (the Python version computes it for whole blocks as a double running sum, the
  Rust one sample by sample, with the same integers). Dithered are the samples that are no longer the file's own:
  after ReplayGain, resampling or the equalizer, at a volume below full, and integers or floats that do not fit the
  format; silence (paused, muted, an empty buffer) never is. This now also holds for bit-perfect playback that has to
  resample for the device, and for a device of the Rust app that offers only integers. The Bit-perfect line's new
  reasons are "ReplayGain is on, so the samples are changed." and "The song is resampled to 96 kHz as set in
  Settings, so the samples are changed."; a fixed rate the exclusive device does not offer is not used.
- **Settled after the review (2026-11-30).** The Dither control follows the format the device was opened with
  (a device without a float format gets integers even with "32-bit float", and they are dithered), and the
  format `output_format` asks for only while no device is open. With bit-perfect playback a song the device's
  format does not hold (a 24-bit song on a 16-bit device, a lossy or float song on an integer device) is dithered
  too; a song that fits stays bit-exact. Bit-perfect playback that cannot have the device plays through the normal
  path without the rate chosen in Settings (as before in the Tk app), so its songs still follow each other
  gaplessly. A ReplayGain change works out the gain of the song playing in a thread (ffprobe may have to read its
  tags), never in the window's; the song restarts at its position as soon as the gain is known and differs. The
  Output format row's note is shown whenever the device is open. In the sidebar's status the moods job's progress
  replaces the loudness job's, which comes back when the moods job's goes. On the way to an integer device the
  equalizer comes before the volume in both apps, as on the float path.

### 9. Covers: MusicBrainz or Google, and what a click on the jacket does

"Change Cover… in song and album menus, and Search Cover Online: this should have the option to be MusicBrainz or
Google. Additionally, right clicking the jacket and then clicking another button should lead the user to it. Clicking
the jacket itself should direct the user to the album."

- **Search Cover Online** becomes a menu button with **MusicBrainz…** and **Google Images**. Google Images opens the
  browser as before. MusicBrainz… opens a part of the Cover window (or a window of its own) that looks the album up
  on MusicBrainz (the existing client, its one request a second and User-Agent) and shows the front covers of up to
  12 matching releases from the Cover Art Archive (`https://coverartarchive.org/release/<mbid>/front-250` for the
  grid, `/front` for the chosen one; one download at a time, redirects followed, at most 20 MB): a grid of
  thumbnails with the release's title, artist, year, country and format; a click shows it large with its size in
  pixels, and **Use this cover** sets it exactly as Change cover… does (for the album or the song). Only the
  album's artist and title are sent, never a path. Tests use a fake MusicBrainz and a fake Cover Art Archive.
  MusicBrainz and the Cover Art Archive are credited where MusicBrainz already is.
- **Clicking a jacket goes to the album; the Cover window is on the right-click menu.** On Now Playing a click on the
  cover (without a drag) opens the album's page. A right-click on that cover opens a menu: **Cover…** (the Cover
  window), **Change Cover…**, **Search Cover Online ▸** (MusicBrainz…, Google Images) and **Go to Album**. The album
  page's own cover gets the same menu (without Go to Album) and keeps opening the Cover window on a click, since the
  page is the album already. Album cards and song menus keep Change Cover… and gain Search Cover Online ▸.

Settled while building: the cover search belongs to the Cover window (MusicBrainz… opens the Cover window first when
it is not open; Tk: a window on top of it, egui: a window beside it), so Use this cover goes through the Cover window's
own Change cover… path, with its choice of songs and its "also save as cover.jpg" (both are shown again with the
chosen cover) and its summary. The search fields (Album, Artist) are filled from the tags and can be changed; a song
without an album is looked up by its title. Releases without a front cover are not shown (the status line counts
them). A cover chosen a second time is not downloaded again. The archive is never asked twice for the same thing:
HTTP 404 is "no cover", 429/503 end the batch with a message, anything else is that picture's error. Its address is
`coverart.DEFAULT_SERVER`, or `$REALHIRES_COVERART` for tests. In a cover's own menu Cover… opens the Cover window
and Change Cover… opens it with its file chooser at once (in the other menus Change Cover… opens the window, as in
2.3). The cover's menu is also on the back of the jacket. The credit is in the search window and in About
(`coverart.CREDIT`, `ABOUT_CREDIT`).

### 10. Genres: drag one onto another to merge

"Selecting several genres to merge or rename: user should be able to drag genre via mouse, like how iPhone folders
can be made by merging apps."

- On the Genres page a card can be dragged (a press becomes a drag after 5 px; a slightly transparent copy of the
  card follows the pointer). The card under the pointer shows that it will take the dragged one: a ring in the accent
  colour and the cover drawn 6 % larger. Dropping opens the Merge dialog of 2.3 with both genres chosen and the
  target's name filled in; the confirmation says how many files change, as before. Dropping elsewhere, or Esc, does
  nothing. With several genres selected (Select mode or Ctrl/Cmd-click), dragging one of them drags them all (a
  badge shows how many) and merges them into the target. The page's hint says "Drag a genre onto another to merge
  them."

Settled while building: in both apps the copy that follows the pointer is the card's cover (its mosaic) at 80 % of
its size, 72 % opaque, in a 2-pixel ring of the accent colour (Tk makes it translucent with an RGBA picture, which
Tk 8.6 blends with what lies under it). During a drag the wheel scrolls the grid as always, and near the grid's top or
bottom edge (40 px) the grid scrolls along, so a genre far down can be reached. A press that never moves 5 px is the
click it always was (open, or select in select mode). The target's enlarged cover may reach into the page's margins
(it is not cut off at the grid's edge). The grey lines under the title wrap beside the title row's buttons, so "N
selected" and the buttons keep their room in a 1024 px window (the 2.3 line ran into them there).

### 11. Components, a DSP chain, a VST adapter, tag tools and a layout of your own

"Make it more customizable like foobar2000 by adding DSP components, 3rd party components support via open
component architecture, VST Adapter, advanced tagging capabilities and customizable layout."

**11a. The DSP chain and its components.** Core `realhires/dspchain.py` / `rust/crates/core/src/dspchain.rs`
(vectors `python_dspchain.json`).

- A **component** is a description, not code: an id, a name, an author, a description, parameters (key, label, kind
  `number` with min/max/step/default/unit or `choice` with choices and default) and an FFmpeg audio-filter template
  with `{key}` placeholders. Both apps run the chain inside the song's FFmpeg decode (`-af`), so they sound the same.
  The order of processing is: ReplayGain, the equalizer, the DSP chain, the VST plugins (11c), the volume, dither.
  (The Rust app runs its equalizer through FFmpeg, as the Python app always has, while the chain or a plugin is
  active, and natively as before otherwise.)
- Built-in components (`dspchain.BUILTIN`): Crossfeed for headphones (`crossfeed`), Stereo width (`extrastereo`),
  Bass boost (`bass`), Treble (`treble`), Compressor (`acompressor`), Limiter (`alimiter`), Volume leveller
  (`dynaudnorm`), Mono (`pan`), Swap left and right (`pan`), Balance (`pan`), Subsonic filter (`highpass`), Echo
  (`aecho`). Each with sensible ranges and defaults that are safe for the ears (no gain above +12 dB).
- The chain is kept in `player.json` as `dsp`: `{"on": true, "chain": [{"id", "on", "params"}]}`; `clean_chain()`
  drops unknown components and clamps values; `ffmpeg_filter(chain, components)` builds the filter text; at most
  `MAX_CHAIN` (16) entries. A change is heard at once (the decoder restarts at the position, as for the equalizer).
- **DSP Manager** (a window, from Settings → Playback, the Playback info window and the equalizer button's
  right-click): "DSP on" switch; left **Active** (the chain in order: a switch per entry, drag to reorder or Up/Down,
  Remove, and the selected entry's parameters as sliders/menus with Reset); right **Available** (built-in, then
  installed components and VST plugins, with author and description; double-click or Add). Named **chain presets**
  can be saved, loaded, exported and imported (`.json`, format `universal-music-player-dsp-chain`).

**11b. Third-party components: an open, file-based format.** A component file is JSON (`{"format":
"universal-music-player-component", "version": 1, "type": "dsp", "id": "author.name", "name", "author",
"description", "homepage", "params": […], "filter": "…"}`) in the components folder (`components` in
`store.data_dir()`, `$REALHIRES_COMPONENTS`), read like tabs and themes (at start, after changes in the app and when
the DSP Manager opens). No code runs: the template may only use FFmpeg filters from `dspchain.ALLOWED_FILTERS`
(sample-processing audio filters that read no file, load no library and open no device or network), its characters
are restricted, a parameter value is always a checked number or one of the listed choices, and
`check_component()` says in a full sentence what is wrong with a file. DSP Manager: **Import component…**, **Open
components folder**, **Remove** (the file is deleted). The format is documented for authors in
`docs/components.md` with example files in `docs/components/` (tested: every example loads and builds a filter that
this FFmpeg accepts). Themes, custom tabs, DSP components and chain presets, layouts (11e) and VST plugins are the
app's open extension points, and the document names them all.

Settled while building (11a and 11b): the built-in components are the twelve listed plus **Gain** (`volume`,
−24…+12 dB, to leave room for a boost); Balance uses `stereotools=balance_out` (one parameter cannot be two `pan`
gains). **Echo** is one echo (`aecho`, delay 20–1000 ms, level 0.05–0.7, dry sound unchanged); it is the only
allowed filter that changes a song's length: its tail (at most its delay, `ECHO_MAX_MS` 1 s) is heard after the
song's last sample, before the next song; every other filter keeps every sample's count and timing (tested on each
built-in and example at its defaults and extremes). The template language is parsed and the filter text written
again from the parse (`parse_template()`, `render()`), so only names from `ALLOWED_FILTERS` and numbers the app
formats reach FFmpeg; levels can be written in dB, frequencies are capped at 45 % of the decode rate, options the
player must set are added (`alimiter` `level=0:latency=1`, `aemphasis` `mode=reproduction`, `volume`
`precision=double`, `dynaudnorm` `maxgain=4` unless set). The chain's text starts with
`aformat=sample_fmts=dbl:channel_layouts=stereo`. The apps ask `ffmpeg -filters` once, in a thread
(`dspchain.ffmpeg_filters()`); a component whose filter is missing is shown "(not in this FFmpeg)" and left out of the
chain. A chain FFmpeg refuses (a decoder that ends with an error before its first sample while the chain is in its
filters) plays the song without it, and the DSP Manager's status line and Playback info's DSP row say "FFmpeg
refused the DSP chain…" until the chain is changed; when the song fails without the chain too, it was the song's
fault and the chain is tried again. A change restarts the song at its position after 80 ms without changes (as the
equalizer); in the Rust app the equalizer runs in FFmpeg (`dspchain::eq_filter()`, Python's `eq.ffmpeg_filter()`
text) before the chain while the chain is on, the callback leaves those frames alone (`eq_done`), and an equalizer
change then restarts the song too. With bit-perfect playback the Bit-perfect line adds "The DSP chain is on, so the
samples are changed." (`audioout.status(more=)`), and the changed samples are dithered for integer devices. The DSP
Manager: Active's switch is the On column (Tk: a click on it) or a checkbox (egui) per row, and the selected entry also
has an On switch beside Reset; adding a component switches the chain on; removing an installed component also takes
it out of the chain; an entry whose component is not installed is shown "(not installed)" and can be removed; a chain
preset is loaded by choosing it in the menu (it replaces the chain and switches it on); Import… keeps the file as a
preset (a taken name gets " 2") and loads it, naming the components that are not installed; Export… writes the
chain under the chosen preset's name, else "DSP chain". In the egui window the questions (Save as preset…'s name,
Delete…, Remove…) are a row inside the Manager, and its lists shrink with the screen's height so that the window
never grows past it. The equalizer button's tooltip says "Equalizer (right-click: DSP Manager)". Playback info's DSP
row comes after Equalizer. `REALHIRES_COMPONENTS` names the components folder (tests).

**11c. VST adapter.** Core `realhires/vsthost.py` / `rust/crates/core/src/vsthost.rs` (or the gui crate where it
needs the engine): a host for **VST 2.4 effect plugins** (64-bit `.dll` on Windows, `.so` on Linux, `.vst` bundles
and `.dylib` on macOS, the same processor architecture as the app), written against the plugin ABI only (the
`AEffect` structure, `VSTPluginMain`/`main`, the dispatcher opcodes, `processReplacing`), without Steinberg's SDK.
The DSP Manager's **Add VST plugin…** registers a plugin file (kept in `player.json` under `dsp.vst`: path, on, the
parameter values and the plugin's own chunk when it has one); its parameters show as sliders with the plugin's own
names and value texts (the plugin's own editor window is not opened). Plugins process 32-bit float stereo blocks of
the decoded stream in the engine's decode thread, after the FFmpeg chain. A plugin that fails to load, is not an
effect, has no stereo in/out or crashes its load check is refused with the reason and never added. Because a plugin
is native code, adding one asks: "A VST plugin is a program. Only add plugins you trust." VST3 is not supported.
Tests build a small gain plugin from C (`tests/vst/`) where a C compiler is present and check both hosts sample for
sample. "VST is a trademark of Steinberg Media Technologies GmbH" is stated in the README and About.

Settled while building (11c): the host is our own code against the ABI (`realhires/vsthost.py` with `ctypes`,
`rust/crates/core/src/vsthost.rs` with `libloading`, which was already in the lock file); both answer the plugin's
questions alike (VST version 2400, the rate, the block size `BLOCK_FRAMES` 512, the process level: 2 while processing,
1 otherwise, vendor "SU2H1", product "Universal Music Player", the app's version as 2500, English) and 0 to the rest.
The check (`probe()`) runs the app's own program with `--vst-probe PLUGIN ANSWER.json` (the frozen Python app through
`gui.main()`, Python from source as `python -m realhires.vsthost`, the Rust app through `main.rs`), which writes its
answer to the file (a windowed program may have no standard output); before loading anything it checks the name
(`.dll`/`.so`/`.vst`/`.dylib`; `.vst3` is refused with its own sentence) and the first bytes (`check_binary()`: a
library of another system, or for another processor, "This plugin is made for 32-bit x86, but the player runs on 64-bit
x86 (x64)…"), then the entry point, the 'VstP' mark, an effect (not the synth flag or the synth, generator or shell
category), at least two inputs and outputs (more are fed silence and left out), `processReplacing`, at most 100,000
parameters, and finite samples for 2,048 frames of noise; it is refused after `PROBE_TIMEOUT_S` 30 s. A check is never
needed again unless the plugin's file changes: its size and time are kept (`stamp`), and a changed file is checked
again before it is loaded. A start that crashed while loading the plugins (the file `vst-loading` beside player.json is
still there) switches them off and loads none; each is loaded when it is switched on again, and the DSP Manager says
why. Plugins are listed in Active after the chain entries (a "VST plugins" heading in egui), move only among themselves
(they always run after the chain), and have a "VST plugins" group in Available whose only row, Add VST plugin…, shows
the note (VST 2.4 effects only, 64-bit, no VST3, no instruments, no plugin windows); Add VST plugin… is also a button.
The question comes after the file is chosen (with its name); in egui it is a row inside the Manager. "DSP on" switches
the plugins too, and Playback info's DSP row counts them. A plugin's parameters are sliders 0…1 with its own name and
"display label" text (never translated), Reset gives the values it had when it was loaded, and its chunk (when it keeps
one) is restored before its parameter values. A change of the plugins restarts the song at its position after 80 ms,
as the equalizer does; the same rack unchanged restarts nothing (`Rack.version`). While a plugin is on, the Rust app
runs the equalizer in FFmpeg, so that it comes before the plugins. A plugin's output that is not a number becomes 0.
Plugin libraries are never unloaded while the app runs. Not verified here: loading Windows `.dll` and macOS `.vst`
plugins (only CI's runners can), real third-party plugins, and the frozen packages' `--vst-probe`.

**11d. Tag tools.** Core `realhires/tagformat.py` / `tagformat.rs` (vectors): a small pattern language,
`%title%`, `%artist%`, `%album%`, `%album artist%`, `%track%`, `%disc%`, `%year%`, `%genre%`, `%composer%`,
`%filename%`, `%folder%`, and the functions `$upper(x)`, `$lower(x)`, `$caps(x)` (the first letter of each word),
`$trim(x)`, `$num(x,n)` (zero-padded), `$left(x,n)`, `$right(x,n)`, `$replace(x,a,b)`, `$if2(a,b)` (a, or b when a
is empty); `format_value()`, `parse_name()` (the reverse: a pattern against a file name gives the fields),
`safe_file_name()`. A **Tag Tools…** window (every song menu for the selected songs, album and group menus, and a
button in Properties), with a preview table (file, before, after; changed cells marked) and the number of files that
will change before anything is written, through `tagedit.save_tags()`:
  - **Fill tags from file names** (pattern, e.g. `%track%. %artist% - %title%`; `%folder%` parts with `/`).
  - **Set a field from a pattern** (target field and pattern, e.g. Album artist ← `%artist%`).
  - **Find and replace** (field or all text fields, match case, whole text only).
  - **Change case** (Title Case, Sentence case, UPPER, lower; fields chosen).
  - **Number the tracks** (in the order shown, from a start number, with or without the total, the disc number).
  - **Rename files from tags** (pattern for the file name, within its folder; characters a file system refuses are
    replaced, a taken name gets " (2)"; the song's `.lrc`/`.txt` follow; likes, dislikes, playlists, colour labels,
    the play history, moods and loudness follow the new path through `PlayerState.rename_path()` and
    `Library.rename_path()`; never while that song plays).
  - Properties gets an **All tags** view: every tag the file holds, as name and value, where the format lets the app
    write free fields (FLAC, Ogg, Opus: any name; MP3: `TXXX`), with Add, Edit and Remove.

Settled while building: song lists select one song at a time, so a song's menu opens Tag Tools for that song and
the window offers "All N songs of this list" (the list the menu was opened in) beside "This song"; album and group
menus give their songs in album order. The preview has one row per changed field (File, Field, Before, After),
lyrics files that follow a renamed song in grey, files with nothing to do dimmed and skipped files in red with the
reason; the egui table also sets each new value in bold, which a Tk Treeview cannot do per cell. `%folder%` parts
are written as a pattern per folder level, separated by `/` (`%artist%/%album%/%track% %title%`), and `%skip%`
ignores a part; a pattern that reads names holds fields and text only. Set a field starts with Album artist ←
`%artist%`. A rename also carries the saved quality check results (`ResultStore.rename_path()`), the moods and
loudness the apps keep in memory, the song the engine holds for the gapless join and an open Properties or All Tags
window; "never while that song plays" covers the current song while paused too. All Tags is a window opened from
Properties (one song); in MP3 files only `TXXX` frames are free, the other frames are shown (those that hold a field
of Properties with its name, "TIT2 (Title)"); pictures and lyrics are shown but changed only with Change Cover… and
Get lyrics…; a value of several lines can be removed but not typed over; other formats are written through FFmpeg,
which keeps only the usual fields, so their tags are only shown.

**11e. A layout of your own.** Core `realhires/layout.py` / `layout.rs` (vectors): the layout is kept in
`player.json` as `layout` and can be exported and imported as a file (format `universal-music-player-layout`).
Settings → Appearance → **Layout** (and **Customize Layout…** on a right-click of the sidebar):
  - Sidebar: which entries are shown and in which order (drag, or Up/Down; Library and Settings always stay), on the
    left or the right, and its width (drag its edge; kept).
  - Playback bar: at the top (default) or at the bottom.
  - Library page: which entries are shown and in which order.
  - Now Playing: the cover on the left (default) or on the right.
  - Song lists: Comfortable (default) or Compact rows.
  - Start page: Library (default), the page that was open last, or one chosen entry.
  - **Reset layout**, **Export layout…**, **Import layout…**. Entries the layout does not know (a new version's, a
    new tab) are shown after the known ones, so nothing can disappear by an update.

Settled while building (11e): the layout is one object in `player.json` (`layout`: `sidebar_order`, `sidebar_hidden`,
`sidebar_side`, `sidebar_width` 180–360 px (default 220; the Rust sidebar was 224 before), `bar`, `library_order`,
`library_hidden`, `cover`, `rows`, `start`), cleaned by `layout.clean_layout()`; a layout file is
`{"format": "universal-music-player-layout", "version": 1, "layout": {…}}` (at most 64 KB). The sidebar's list is one
list of keys in which the headings ("head:library", "head:playlists", "head:tabs", "head:history") are entries too, so
an entry can be moved under another heading and a heading can be hidden; a heading with no shown entry under it is
left out. Each playlist (`playlist:<id>`) and tab (`tab:<name>`) is an entry of its own; a renamed tab keeps its place,
whether it is shown, and the start page. The merge rule (`arrange()`): an entry the layout does not know is placed right
after the entry that comes before it in the default order (a new playlist after the playlist before it, a new tab after
its tab, a newer version's entry after its neighbour), never hidden; entries that are gone are left out. Quality Check
and Settings stay at the bottom of the sidebar: Quality Check can be hidden, neither is moved, and the Customize Layout
list shows them last ("Quality Check (at the bottom)"). The Tk sidebar gained the Playlists entry the Rust one had, so
both start from the same default. Customize Layout is a window (both apps' other editors are windows; one at a time, Esc
and the X close it, it never grows past the screen and its lists scroll): the choices (two per row), then the sidebar's
and the Library page's lists side by side (a box per entry, a click on a row selects it for Up and Down, a drag moves
it; the egui list moves the entry live and saves when the pointer lets go), then Reset layout, Export layout…, Import
layout… and Done; Settings → Appearance → Layout (after Library page) has the same choices, one per row, the width, and
the four buttons. A right-click anywhere on the sidebar offers Customize Layout…; on a playlist or a tab it is the last
entry of that row's own menu. The sidebar's width is changed by dragging its inner edge (Tk: a 5-pixel grip beside the
separator line; egui: the panel's own resize edge) and kept when the pointer lets go. With the cover on the right, Now
Playing's halves change places and its back link moves to the top left of the cover's half, clear of the switch above
the lyrics. Compact rows are 24 px in Tk (32 comfortable) and 22 px in egui (30), in every song list (Up Next keeps its
two-line rows). "The page that was open last" is the sidebar entry of the last page shown (an album page counts as
Albums, a genre as Genres, Your Stats' Details, Most Played and a place as Your Stats, a mix as For You); Settings, Now
Playing and Search are never remembered, so a start after closing on Settings opens the page before it. A start page
that is gone (a deleted playlist or tab) gives Library. Export and import errors are shown in the window's and the
Settings section's note line, never in a message box.

## 2.6 (asked for on 2026-12-01, after 2.5.0 was released)

The user's list, each point quoted under its heading, with the answers they gave on 2026-12-01 to the questions
asked before the work began. As before, everything is built in both apps (except the Android version, below), with
Japanese texts in the part's own file (`i18n/ja/8x-<part>-2.6.json`), parity vectors for every new piece of shared
maths or data, and tests that also hold at 1024 × 768. Each part is specified in full under its heading before it is
built, and its decisions are added as "Settled while building" paragraphs.

### 1. The back of the turned jacket while its songs scroll

"When you flip the jacket and scroll, there's a weird texture that appears on the back of the jacket, like an outline
for a square or a rectangle." A bug of 2.5's turning jacket (item 2 of 2.5): find what draws the outline in each app
and remove it; the back must look the same scrolled as unscrolled. The user's screenshots (album "My Everything", the
Rust app, whose list scrolls by pixels and cuts rows in half at its edges) show a hard grey line across the back
where the scrolled list meets the album title, with a lighter band below it and a matching cut edge at the bottom,
and the row under the pointer as a lighter rounded box whose edges stand out against the blurred cover.

Settled while building (for 2.6, 2026-12-03, built in the Rust app only, since the user decided on 2026-12-03 that
new features are built only in `rust/`; the Tk app keeps 2.5's back): the line and the band were egui's own edge
fades of a scroll area (egui 0.37's `ScrollArea` paints a gradient 20 px tall at an edge with content past it, from
half of the page's background colour to clear, `Spacing::scroll.fade`). On a page they blend in; on the back they were bands of the
page's colour over the blurred cover, with a hard edge where they start: under the album's artist when scrolled,
and at the bottom whenever more songs follow (so the cut edge at the bottom was there unscrolled too). They are off
for the back's list, and the songs fade into the cover itself instead: the back's own picture is painted again over
the list's top and bottom 0.6 of a row (`jacket::edge_fade()`), opaque at the list's edge and clear inside it, with
the same texture and mapping as the back, so the fade has no edge of its own; it is as strong as the songs scrolled
past that edge, up to 0.6 of a row (none at the top while nothing is scrolled under the title, none at the bottom at
the end of the list), as egui's was, and in the plain colour on a sleeve without a cover. The row under the pointer
no longer gets the lighter rounded box (the hover tint of 2.5): its number and time turn white like its title,
nothing is drawn behind it. Test: `jacket::tests::jacket_26_the_back_has_no_outline_and_its_names_are_links` (1024 ×
768, the turn instant through `REALHIRES_NO_ANIMATION`): over the back's list, after its picture, nothing but texts,
the picture's own texture and narrow shapes (the speaker, the thin bar) is drawn, unscrolled, scrolled to the middle
and with the pointer on a row; no rectangle with an outline; the fade's vertices map the picture as the back does;
the time of the row under the pointer is white and the others' grey. It fails on egui's fades and on 2.5's hover box.

### 1b. The names on the jacket's back are links

"When you flip the jacket, you can see artist name and album name, make those clickable like other artist name and
album name." The album title and the artist name at the top of the turned jacket's back become links like every other
album and artist name in the player: the album opens its page, the artist theirs (several artists: each name its own
link), with the same hover look and hand pointer.

Settled while building (for 2.6, 2026-12-03, built in the Rust app only, as item 1): the back's album name is a link
to the album's page and its artist line is the album's artist field split by `musiclib::split_artists()` (the field
itself when it gives no names), each artist its own link to their page (`Player::open_artist()`, as on the album
page and Now Playing), separated by plain ", " and cut with "…" to fit the square as the line under the cover is
(`pages::artist_pieces()`, the artist part of `artist_line()`). The look is the one of the names under the cover
and in the LCD (`pages::link_hover()`, shared with `paint_links()`): underlined in the name's own colour (white for
the album, the back's grey for the artists) and the hand pointer, only once the back's text has faded in. A click
returns `jacket::Action::OpenAlbum` or `OpenArtist(name)` to Now Playing, which opens the page; a right click on a
name opens the cover's menu, as anywhere else on the back. The links are in `Jacket::links` for the tests. The same
test as item 1 checks the three links of an album by "June Harbor, Aurora Fields", that each name is drawn where its
link is, the underline and the hand pointer on the album's and an artist's name, that a click on the album opens the
album and on each artist that artist's page, and that a right click still opens the cover's menu.

### 1c. Play and Shuffle buttons with their text in the centre

"Also the play button and shuffle button text is not centered for the button, it's on the left not center." The Play
and Shuffle buttons (album pages, the headers of song lists, and wherever else they appear) show their icon and text
at the left of the button; the icon and text together are centred in it, in both languages.

Settled while building (for 2.6, 2026-12-02): the cause was in the Rust app. Its Play and Shuffle buttons are at least
110 px wide (`pill()`, copied into five files), but their icon and text were drawn from the left edge, so a short text
("Play", "Shuffle", 「再生」) sat about 15 px left of the middle. Every pill button of the Rust app is now one widget,
`pages::pill_widget()` (`pill()` for the wide ones, `pill_button()` for the others), which centres what is seen: the
icon's ink (`icons::ink_x()`, the icon painted on a scratch layer and measured, since each icon keeps its own margin
in its square and the Play triangle sits right of its centre), a 7 px gap and the text's glyphs. The widths stay as
they were. The Tk app's `PillButton` was already as wide as its content and centred to within about a pixel (its Play
was 1 px right, through the triangle's margin); it now centres the same way (the icon's ink measured from its items by
`player_theme.ink_x()`, the gap, the text) and, when a geometry manager makes it wider than it asks, in the width it
has (`<Configure>`), which `Button` on the Quality check page shares. A button with the menu arrow keeps it at its
right edge and centres its content in the part left of it. No caller relied on the left alignment. Two small
differences came with the one widget: the grey Create Playlist and Save as Playlist (Moods, For You) take the hover
colour like the other grey buttons, and the Tabs and Places pages' Play and Shuffle use the theme's on-accent colour
instead of a fixed white. Tests: `tests/test_buttons_26.py` (every pill button on an album page, All Songs, Genres
while choosing and Playlists, and a stretched button, in English and Japanese in a 1024 × 768 window, measured on the
canvas items and, on X11, on the screen's pixels) and Rust
`player::tests::buttons_26_icon_and_text_centred_in_pill_buttons` (the same pages at 1024 × 768, measured on the
shapes the frame draws).

### 1d. Genres are links

"Genre should be clickable." Wherever a song's or an album's genre is shown as text, it becomes a link like the
artist and album names: a click opens that genre's page (the page a card of the Genres page opens), with the same
hover look and hand pointer. That is the album page's line under the title ("Pop · 2020": the genre part only),
Now Playing's Details (the Genre row), the Track section of Playback info, the Genre column of the song lists, and
the turned jacket's back if it shows the genre. Your Stats already links its genres (2.4). A song without a genre
shows no link, and the genre is matched as the Genres page groups it.

Several genres in one field: "so for genre's song songs have two and displayed like the following: Pop Rap;Trap or
Pop Rap/Trap or Pop Rap&Trap. Make the genre clickable as pop rap and trap." A genre field is split into its genres
the way 2.2 splits artists (`musiclib.split_artists()`), by this rule (the user asked on 2026-12-02 whether R&B
becomes "R" and "B": it never does):

1. The field is split at ";" always (FFmpeg also gives several genre tags joined with ";"), and each piece is
   trimmed.
2. A piece that is a known genre stays whole. Known genres are the genres that stand alone in some song's field of
   the library, a built-in list of common names with "/" or "&" in them (`COMMON_GENRES`: R&B, R&B/Soul, Rhythm &
   Blues, Drum & Bass, Rock & Roll, Hip-Hop/Rap, Singer/Songwriter, Christian & Gospel, more as they come up), and,
   once 11 bundles it, every genre name of the Every Noise at Once list. They are compared without case and without
   the spaces around "/" and "&".
3. Any other piece is cut at "/" and "&", and neighbouring parts are joined again, longest run first, wherever
   together they make a known genre. The piece is split only when at least one of the parts left is a known genre;
   otherwise it stays whole, as it was.

So "R&B" stays "R&B" (step 2; and since "R" and "B" are no genres, step 3 would keep it whole as well); "Pop
Rap;Trap" always becomes Pop Rap and Trap, and "Pop Rap/Trap" and "Pop Rap&Trap" do too once Pop Rap or Trap is
known; "R&B/Soul" stays whole (it is in the list); "R&B/Trap" and "R&B & Trap" become R&B and Trap ("R" and "B" are
joined back); and "Foo/Bar", with neither part known, stays "Foo/Bar". Each genre is its own link ("Pop Rap" and "Trap", with the field's own separator
between them), and the song is in both genres' groups: the Genres page lists Pop Rap and Trap (not "Pop Rap;Trap"),
each genre's page holds the song, and the genre search (2), custom tabs' genre rules, Your Stats' genres and the
leaderboard count it under each. Renaming or merging a genre (2.2, 2.5) changes only that genre inside a field of
several and keeps the field's separator. Shared code with parity vectors: `split_genres()` and `known_genres()`.

Settled while building (2026-12-04, Rust app only, since the Python version is frozen at 2.5.1): the rule is
`musiclib::split_genres()`, with `genre_spans()` (where each genre lies in the field, so that the text between two
is the field's own separator), `genre_key()` (no case, no spaces around "/" and "&"), `known_genres()` and
`COMMON_GENRES` (the list above plus R&B/Hip-Hop, Hip Hop/Rap, Gospel & Religious, Country & Western,
Dance/Electronic, Electronic/Dance, Pop/Rock and Soundtrack/Score). "Stand alone in some song's field" means a piece
between ";" without "/" or "&", or one with them that the rule keeps whole with those known genres ("Foo/Bar"), so a
field such as "R&B/Trap" never makes itself known and is still split. With the Python code frozen there are no
parity vectors: unit tests in `musiclib.rs` hold the cases. A field of nothing but ";" and spaces is a song without
a genre. The album page's line, Details, the Track section of Playback info and the Genre column draw each genre as
a link (`pages::genre_links()`; in the song lists the cell stays one text and only the genre under the pointer is
underlined and clickable) and open `Player::open_genre()`, the genre's page as the Genres page groups it (the Genres
page if the library has no such genre). The turned jacket's back shows no genre, so it has no link. Your Stats and
the leaderboard split the plays' genre fields with the genres known from those plays; custom tabs' genre rules
match the whole field or any of its genres ("is", "is not", "starts with"; "contains" looks at the whole field).
Renaming or merging a genre writes each song's own new field (`musiclib::renamed_genres()`, `tagedit::rename_genres()`):
only the genres renamed change, a genre the field would then have twice is kept once, and the songs without a genre
get the new name. The Now Playing "Same genre" shuffle and For You still compare whole fields. No new texts.

### 1e. Properties with tabs: Song info, Cover, File and Lyrics

"When you right click on a songs, there's a lot of options so let's put the options that can be compiled to
properties like this. Song info, jacket, file info (song quality as well) let's add lyric info. Keep our current
asthetic but implment this kind of UI." The user showed three screenshots of another player's properties window: a
title bar with the song's title and an X, tabs (General, Cover art, File) under it with the chosen one underlined,
the tab's content, and at the bottom Previous and Next at the left and OK (accent filled) and Cancel at the right.
General holds the tag fields as labelled rows; Cover art the picture at the left and its buttons at the right
(Select cover art…, Delete, Acquire cover art, Convert cover art); File the path (a link) with Move to other
folder…, then format, bit rate, sampling frequency, bit depth, file size, channels and the analysis state in two
columns, then the dates and the play count.

The Properties window (2.2) takes this layout in the player's own look (its colours, fonts, pill buttons and the
segmented or underlined tabs it already uses), in both apps, with four tabs:

- **Song info**: today's fields (title, artist, album, album artist, genre, year, track, disc, composer) with their
  Search buttons, and Acquire Metadata…, Tag Tools… and All Tags….
- **Cover**: the album's cover large, with what the Cover window (2.2) and the menus offer: Change Cover…,
  Remove, Search Cover Online ▸ (MusicBrainz…, Google Images) and the picture's size and format.
- **File**: the path as a link with Show in folder, the format, bit rate, sample rate, bit depth, channels, file
  size, the date added, last played and play count, the ReplayGain values and the mood analysis (2.4); and the song
  quality: the Quality check's verdict, its one-line reason and the After fix outlook, with Check quality (or
  Re-scan).
- **Lyrics**: the song's lyrics as Now Playing shows them, where they come from (.lrc, .txt, inside the file) and
  whether they are synced, with Get lyrics….

Previous and Next step through the list the song was opened from (asking first when changes are unsaved), and OK
saves and closes while Cancel closes without saving, as in the screenshots. Several songs (Album Properties…) keep
today's "Several values" fields; the File and Lyrics tabs then summarise or name the first song.

The song menu then keeps what acts on the song (Play, Play Next, Add to Queue, Like, Dislike, Add to playlist ▸,
Colour Label ▸, Show album, Properties…, and Playback Info… for the song that is playing); Get lyrics…, Acquire
Metadata…, Change Cover…, Search Cover Online ▸, Tag Tools… and Show in folder move into Properties' tabs.

The user's answers about the screenshots' other parts (2026-12-01): "no star rating Sort as" fields" (read as no
Rating and no "Sort as" fields); "Move to other folder just means open in folder" (that is the File tab's Show in
folder); and three additions:

- **Equalizer per song** ("allow user to choose custom eqs for song but also for the option to have them off"): a
  choice on Song info with *The player's equalizer* (the default: whatever the Equalizer window has on), *Off* (no
  equalizer for this song, so it stays bit-exact where bit-perfect allows), and every preset, built-in and the
  user's own. It is kept in player.json by path (and follows renames, `paths_renamed()`), applied when the song
  starts (also at a gapless join, from the next song's first sample), and wins over the equalizer chosen by the
  output device (item 7). Playback info's Equalizer row and the Equalizer window say when the playing song has its
  own choice. Several songs (Album Properties…) set it for all of them.
- **Convert cover art**: a button on the Cover tab that re-saves the embedded cover in a chosen format (JPEG or PNG)
  and largest size (for example 500, 600, 1000 pixels or as it is), for players and devices that cannot show large
  or PNG covers; it writes through the cover code of 2.2 (`set_cover()`), so the audio never changes. (The user
  named the button; what it converts is our reading of it, to be confirmed before it is built.)
- **Proprietor, Distributor and Copyright rows** on the File tab, read from the file's tags (copyright: Vorbis
  `COPYRIGHT`, ID3 `TCOP`, MP4 `cprt`; the exact tags of the other two are settled while building, among ID3 `TOWN`
  and `TPUB` and Vorbis `ORGANIZATION`/`LABEL`/`PUBLISHER`); empty rows stay empty, as in the screenshot.

Not included: Kind and Accumulated transfers (not asked for).

### 1f. Your Stats' Details scrolls smoothly

"Your stats's detail is laggy when scrolling." The Details page of Your Stats (its top lists, cards and links)
stutters while it scrolls. Find out what each scroll step costs in both apps (a redraw of the whole page, covers
made again, the stats or leaderboards worked out again, links measured again) with a long play history (for
example the 5,000 invented songs of `profile_big_library` and a year of plays), and make scrolling as smooth as the
song lists: work out and draw only what changes, keep covers and texts that are already made, and draw only the
rows on the screen. A test measures the time per scroll step on that history in both apps. The user saw it in the Rust app
of 2.5.0 (2026-12-01), so start there.

Settled while building (2026-12-03, Rust app only, since the Python version is frozen at 2.5.1): measured with the 5,000
invented songs of `profile_big_library` and a year of plays (4,380, twelve a day) at 1024 × 768, a scroll step of
Details cost about 38 ms, of which about 35 ms went to working out the library's numbers ("Your library", qualities,
formats, sample rates, bit depths) again in every frame, about 3 ms to the top lists (the albums' leaderboard copied,
200 links looked up, every text made, all 200 rows laid out though about 20 are on the screen) and the rest to copying
the stats. Covers are not shown on this page. Now the whole page is worked out once into a `DetailsView` (every text,
number and link), made again only when the period, the play history (`history_gen`), the library (`lib.gen`) or the
language changes; only the rows of the top lists on the screen are drawn, the others are room of the height of a
row drawn, so the page is as tall as before and keeps its scroll position; the charts and the Totals cards are not
painted while scrolled away. A scroll step now costs about 0.5 ms (first frame of the page about 0.2 s, once). The
page looks the same: the test `details_scroll_smoothly_on_a_big_history` (`leaderboard.rs`) checks the time per scroll
step (under 25 ms in release builds), every row of the four top lists, that a song, an artist, an album and a genre
still lead on, and that new plays are shown; the texts drawn at each step, with their positions, were the same before
and after the change.

### 1g. Pasting lyrics

"Allow user to just paste text for lyrics." The Lyrics tab of Properties (1e), and Now Playing's lyrics view when a
song has none, get Paste lyrics… (and Edit lyrics… when it has some): a text box the user pastes or types into,
with Save and Cancel. Text with LRC time stamps (`[mm:ss.xx]`) is saved as synced lyrics, other text as plain
lyrics, in the place `lyrics_save_as` chooses (an .lrc or .txt next to the song, inside the file, or both), through
the same code as downloaded lyrics (`lyrics.save_lyrics()`, `write_text()`, `embed`), so LRCGET's conventions hold
and the audio never changes. Line endings and a byte-order mark are cleaned; empty text saves nothing (removing
lyrics is not part of this). Now Playing shows the new lyrics at once.

### 1h. Removing songs from Up Next without hunting for it

"Allow user to remove songs from up next." Since 2.3 a song leaves Up Next only through its right-click menu
(Remove from Up Next), one song at a time, which the user did not find. Up Next (the panel and Now Playing's Up
Next view) gets an × on the row under the pointer that removes that song; several songs can be chosen (Ctrl- or, on
macOS, Cmd-click, and Shift-click for a range) and removed together with the Delete key or the menu (Remove N
songs from Up Next); and a Clear button at the top empties Up Next (the songs added with Play Next and Add to
Queue, then the rest of the list, asking first). Removing works as 2.3's `remove_upcoming()` does (removed list
songs stay out until something new is played), the song that is playing is never removed, and dragging to reorder
keeps working.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user's rule of 2026-12-03), without
choosing several songs, which waits for 1k (Remove N songs from Up Next and the Delete key come with it). The row under
the pointer has a 22-pixel × 8 pixels from its right edge, over the row's hover colour so a long title never runs under
it, a circle behind it while the pointer is on it, and the tooltip "Remove from Up Next"; a click removes the song as the
menu does, asking nothing, and starts no drag. Clear is a button at the right of the panel's "Up Next" heading and of the
"Playing from …" line of Now Playing's Up Next view, greyed out while nothing is to come; it asks "Take the N songs out
of Up Next? The song playing goes on, and no file is deleted." (Clear, Cancel) and then takes every song out with the
core's `PlayQueue::clear_upcoming()`, which removes them one at a time as `remove_upcoming()` does, so the list's songs
stay out until something new is played; nothing follows the song playing gaplessly afterwards.

### 1i. Column widths of the song lists

"So there's like tabs on top title, artist, album, allow user to adjust the width of them." The headings of the song
lists (Title, Artist, Album and the other columns of 2.2) get a draggable edge: the pointer turns into a
left-right arrow on the line between two headings, and dragging it makes the column to its left wider or narrower
(each column has a smallest width, so its heading stays readable). A double-click on the edge fits the column to
the widest text it shows. Today the text columns share the free width by fixed proportions (Title 300, Artist 200,
Album 200, …); a width the user set is kept, the columns they did not touch still share what is left, and when the
list is too narrow for the widths set, the columns that stretch shrink first, down to their smallest widths. The
widths are kept per kind of list, like the chosen columns, in player.json (`column_widths`, logical pixels at 100 %
scale, so both apps and every screen scale agree), and the headings' menu's Reset columns resets them too. Up Next's
single column is not part of this.

### 1j. The Lyrics button hides the lyrics, and the current line sits level with the cover's centre

"When lyrics are displayed and user clicks lyrics button again, lyrics should dissapear and jacket should be
centered. Also I don't think lyrics are currently centered. The current lyric should be in the center of the jacket
as a reference."

- The Lyrics button (and Ctrl/Cmd+L) on Now Playing with the lyrics shown hides them and centres the cover with the
  title and artist under it; pressed again it shows them. This has been the rule since 2.2 (`toggle_now_playing()`,
  `lyrics_button()`, `lyrics_hidden`, `NpMode::Centred`), and the user found which button fails (2026-12-01, Rust
  app of 2.5.0): "the top right lyric button works but not the button that has the letter lyrics next to up next
  button". The playback bar's Lyrics icon button toggles as it should; the **Lyrics segment of Now Playing's switch**
  (Lyrics / Up Next / Details, 2.2) does not, because choosing a segment always shows its view
  (`set_np_tab()` sets `lyrics_hidden` to false in both apps). So a click on the Lyrics segment while it is already
  chosen and the lyrics are shown hides them and centres the cover, and another click shows them again, exactly as
  the icon button does; choosing Up Next or Details still shows that view. The segment is drawn chosen only while
  the lyrics are shown, like the icon button. Test it in both apps, also with the lyrics only mode of 2.3, the
  instrumental layout, the cover on the right (2.5 layout) and the jacket turned over (2.5).
- The current line of synced lyrics is kept at the height of the cover's centre (its middle level with the middle of
  the jacket beside it), instead of a third from the top as now (`LyricsView._line_target()` and the Rust
  equivalent); the lyrics column scrolls to keep it there, the first lines can sit lower before the song reaches them
  and the last ones higher at the end. In the lyrics only mode (2.3), with no cover beside it, the current line is in
  the middle of the page. Scrolling away and Back to the current line (2.2) work as before. Plain lyrics start level
  with the cover's top, as now.

Settled while building (2.5.1, 2026-12-02): a click on the Lyrics segment reaches `set_np_tab()` also when Lyrics is
chosen already (Tk `Segmented.choose()` no longer returns early for the chosen key; egui's `segmented()` returns
every click), and `set_np_tab()` toggles `lyrics_hidden` only when Lyrics is chosen again on Now Playing. With the
lyrics hidden the page is laid out like an instrumental song's (the switch above the centred block, the block 56 px
lower in Tk and 44 px in egui), and the switch draws no segment chosen (Tk `NowPlayingPage.switch_value()`, egui
`Player::np_switch_value()`). The current line's middle is kept at the cover's centre measured in the lyrics
column (Tk `LyricsView.mid_of`/`line_mid()`, egui `NpHits::lyrics_mid`, a scroll target shifted by half the view's
height minus that height), never closer than one line to the column's top or bottom; with Lyrics only it is the
middle of the column, and without a cover beside it (never the case today) a third from the top. The first synced
line starts at that height and the space after the last line is the column's height below it, so the first and last
lines can reach it. When the cover moves (the window resized) the current line follows it.

### 1k. Choosing several songs in a list

"Be able to select multiple files in genre or albums etc." Every song list (All Songs, an album, a genre, artist,
year or composer page, a playlist, a tab, Folders, search results, Most Played, Recently Played, Moods) lets the
user choose several songs, as file managers do: Ctrl-click (Cmd-click on macOS) adds or removes one, Shift-click
chooses the range from the last one clicked, Ctrl/Cmd+A chooses every song shown, and Esc or a click on one song
alone goes back to one. The chosen rows are drawn in the selection colour. A right-click on a chosen song acts on
all of them (Play, Play Next, Add to Queue, Add to playlist ▸, Like, Dislike, Colour Label ▸, Properties…, Get
lyrics…, Mark as instrumental, Acquire Metadata…, Tag Tools…), with the count in the menu ("Play Next (5 songs)");
a right-click on a song that is not chosen chooses it alone first. Enter or a double-click still plays from the
song clicked. Dragging chosen songs onto a playlist in the sidebar adds them all. Folder rows (2.4) are never
chosen.

### 1l. Properties of several songs at once

"If selected songs have same property be able to change them as a batch (ie select multiple songs and be able to
right click select properties and change songs)." Properties… on several chosen songs (1k) opens the Properties
window (1e) for all of them, as Album Properties… does since 2.0: a field the songs share shows its value, a field
that differs shows "Several values" (empty, with the note), and only the fields the user changes are written, to
every chosen song (`tagedit.save_tags()`, so the audio never changes and each file keeps its other tags). The
title bar says how many songs ("5 songs"). The Cover tab sets one cover for all of them; the per-song equalizer
(1e) is set for all of them; the File and Lyrics tabs show the songs as a list (name, format, quality) instead of
one file. Previous and Next are hidden while several songs are open.

### 1m. Marking a song as instrumental

"Add tag for insturmental like lrcget." A song can be marked as instrumental by hand, as LRCGET marks one: Mark as
instrumental (song menu, several chosen songs at once (1k), and the Lyrics tab of Properties (1e)) writes the
LRCGET mark `[au: instrumental]` (`lyrics.INSTRUMENTAL_LRC`, written since 1.12.0 when LRCLIB says a song is
instrumental) as the song's `.lrc`, or inside the file, where `lyrics_save_as` says. Now Playing then shows the
instrumental layout of 2.3, the lyrics download skips the song, and a custom tab can pick such songs (a yes/no field
"Instrumental"). A song that already has lyrics asks before they are replaced by the mark. There is no "Not instrumental": a
mark set by mistake is replaced by real lyrics, pasted (1g) or downloaded with "Download again and replace
them", so no lyrics file is ever deleted (asked on 2026-12-01; the user did not want an undo).

### 1n. Merge into… narrows its list while typing

"Make search bar for merge into narrow down when typing in." The Merge into… and Merge N genres… windows (2.2, and
the one a genre dropped onto another opens, 2.5) ask for the genre's name in a field with every genre to choose
from (a drop-down in the Tk app, a list under the field in the Rust app), and the list does not change as the user
types. It becomes a list under the field in both apps that shows only the genres whose names contain what is typed
(case, accents and punctuation ignored, as search does (2)), names that start with it first, then the others by
number of songs, each with its number of songs. Up and Down move through the list, Enter or a click takes the
highlighted genre, and when nothing in the list matches the text exactly, its first row is "New genre “…”" for
the typed name. Composers and years merged or renamed the same way (2.2) get the same list.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user's rule of 2026-12-03), in
`rust/crates/gui/src/mergelist.rs` with the core's `textmatch` (1ac). A name is listed when every word typed occurs
in it, whole or as a part ("rb" finds "R&B", "cafe" "Café Jazz"). The order: the name that equals the text (case and
the spaces at its ends ignored) first, then the names that start with it (folded as search folds them), then the
others, each part by number of songs, most first (equal numbers keep the library's order); each row shows "N
songs" at its right. "Matches exactly" is that same comparison, so typing "rock" lists Rock first with no "New genre"
row, while "roc" gets "New genre “roc”" above Rock. Until the field is typed into, the list shows every name by
number of songs and highlights the name the dialog starts with (Merge N genres… and a genre dropped onto another
fill one in), so the other names stay in sight; once typed into, the first row is highlighted, so Enter on a new
name works as before. Enter, OK and a click on a row all take the highlighted row (a click goes on to the question
at once, which still asks before any file is changed); with no row highlighted (an empty field) they take the
field's text. Composers and years have no Merge into… in the Rust app, so they get the list in their Rename… dialog
(the other composers or years, "New composer “…”", "New year “…”"); a genre's Rename… keeps a plain field, Merge
into… being there for that. The rows are worked out only when the text changes, never in every frame. Fixed on the
way: the field kept the cursor of the name dialog before it, so typing into a name filled in (Rename…) could land
in its middle; the cursor now starts at the end of the name.

### 1o. Renaming and merging artists and albums, several at once

"Add function to merge artists and rename artist (in a batch). Same for albums please." Since 2.2 only genres,
composers and years can be renamed and merged (Rename…, Merge into…, Select, Ctrl/Cmd-click, and since 2.5
dragging one card onto another). Artists, album artists and albums get the same:

- **Artists and album artists** (their pages' cards, an artist's page, the right-click menus): Rename…, Merge
  into… (with the list of 1n), choosing several cards and Merge N artists… or Rename…, and dragging one artist card
  onto another. An artist inside a field of several (2.2, `split_artists()`) is changed alone, keeping the others
  and the field's separators; the change is made in the artist and the album artist fields alike (a choice in the
  window: "Artist and album artist" (default), "Artist only", "Album artist only").
- **Albums** (Albums page cards, the album page's "…", the right-click menu): Rename… sets the album title of all
  its songs; Merge into… / Merge N albums… give the chosen albums' songs one album title and one album artist (the
  target's, or one typed), for albums split by a "(Disc 2)" or a different album artist; when their disc and track
  numbers would clash, the window offers to number the discs in the albums' order (1, 2, …). Dragging one album
  card onto another merges them too.

Everything is written through `tagedit.rename_group()` / `save_tags_each()` (the audio never changes, each file
keeps its other tags, and `cannot_edit()` formats are named and left alone), with the confirmation sentence of 2.2
("The artist of 24 songs changes"), a progress window for big libraries, and afterwards the library, colour labels
(2.3), the play history's names and the MusicBrainz lookup log follow the new names. Several cards renamed at
once with one name is a merge, and the window says so.

"So like the same function for genres. Do that for composers as well." Each of these works exactly as genres do
(the same Rename…, Merge into…, Select, Ctrl/Cmd-click, Merge N…, the list of 1n and dragging one card onto
another). Composers already have Rename… (2.2) but none of the rest, which only genres have (`multi=kind ==
"genres"` in `player_pages.py`, `kind == "genres"` in `pages.rs`): composers get Merge into…, choosing several,
Merge N composers… and dragging too. A composer field is changed as a whole, as genres are.

### 1p. A Refresh button on the Quality Check page

"Add refresh button for quality check." Today the Quality Check page lists its sources once (and again only when
the file extensions or "Include subfolders" change), so files added, removed, renamed or changed since then are not
seen until the app is restarted. A Refresh button (the circular-arrow icon, with the tooltip "Refresh: look for new,
changed and removed files") next to Scan, also F5 and Ctrl/Cmd+R, lists every source again: rows of files that are
gone are dropped, new files appear (with their saved results at once where the store has them, else "Not
scanned"), renamed files keep their results (the store's fingerprint, 1.9.0), and then only the new and changed
files are scanned. Results already shown are kept, as are the filters, the sort, the selection where the file is
still there, and the scroll position. It is greyed out while a scan or a fix runs. The status line says what was
found ("3 new files, 1 removed, 2 changed").

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user's rule of 2026-12-03), in
`rust/crates/gui/src/app.rs` and `work.rs`; the core is unchanged. "Changed" needs to know a file as it was when it was
listed, so the listing now records each file's stamp, its size and modification time in ns as the saved results key
them (`store::stat()`; `work::Stamp`, `stamp_of()`, sent with `Msg::Listing`), kept in `App::stamps`; a fixed file
(`add_fixed_result()`) and a song the app wrote lyrics into (`lyrics_saved()`, unless lyrics are saved only as
`.lrc` files) are stamped again, since the store keeps their results valid. Refresh (`App::refresh_files()`) sends the
sources and the stamps to a thread (`work::start_refresh()`), which walks every source as the listing does
(`walk_audio_files()`, the extensions and "Include subfolders" of the settings), stamps every file, and looks up in the
saved results, with a connection of its own, the files that are new or whose stamp differs (`ResultStore::lookup()`,
which finds a renamed or moved file by its size, time and fingerprint and records it under its new path); one
`Msg::Refreshed` brings everything back. `App::on_refreshed()` then replaces the files of each source (not of a source
removed or being listed again meanwhile), drops the results, stamps and graphs of the files that are gone, shows the
saved results found, forgets the graphs of changed files (`PlotCache::forget()`; the cache's file names come from a
counter now, since names taken from the index's length could overwrite another file's graphs), and counts: a new file
whose saved result moved from a path that is gone is "renamed" and counts neither as new nor as removed. The rows are
rebuilt at once with the filters, the search and the sort as they are, the selection keeps the files still there and
follows a renamed one (as do the dashboard's file and an open album's or artist's list), and egui keeps the table's
scroll position (the table's id is unchanged). Then only the new and changed files without a saved result are
scanned (`start_scan(Some(files), false)`), so a renamed file is not analysed again (without saved results, Settings →
Saved results off, it is a new file and a removed one). The status line says "Looking for new, changed and removed
files…" while the thread looks, then what was found: "1 new file" / "3 new files", "1 removed", "1 renamed", "2
changed", joined with ", " ("、" in Japanese, `RefreshCounts::text()`), or "Nothing changed"; while the scan it
started runs and after it, those words stay in front of the scan's status ("3 new files, 1 removed  ·  Scanning: …",
`refresh_note`, until another scan, Clear or a new source). The button (`Icon::Refresh`, an arc open at the top right
with its arrowhead going clockwise; `style::flat_icon_button_on()`) is greyed out while a scan, the listing of a
source with its look-up of saved results, a fix or another Refresh runs, and when there are no sources; its tooltip
then adds "Not while a scan, a listing or a fix runs." F5 and Ctrl/Cmd+R work while the page is shown and no text
field has the keyboard and no window of the page is open (`App::shortcuts()`); greyed out, they do nothing. Scan
pressed while a Refresh looks waits for it and then scans everything (as while a folder is listed); Clear, a change
of the file extensions or subfolders (which lists again) and a change of the Detection or Saved results settings stop a
Refresh under way. The right-hand buttons did not fit beside the others any more on the page next to the sidebar on a
1024-pixel screen: there Settings… shows only its gear (with "Settings…" as its tooltip), and on a narrower page the
right-hand buttons move onto a row of their own, on the right (`App::toolbar_right()`, widths measured in the last
full frame, per language). Japanese in `i18n/ja/88-refresh-2.6.json`. Test
`app::tests::refresh_26_lists_again_keeps_results_and_scans_only_new_and_changed_files` (the page 804 pixels wide, as
beside the sidebar at 1024 × 768; a file removed, one renamed, one changed and one added; the button, F5 and Ctrl/Cmd+R,
not while the find bar has the keyboard; English and Japanese).

### 1q. Watch music video

"Watch music video" (asked on 2026-12-01): a button (Now Playing, beside the song's title) and a song-menu entry,
Watch Music Video, that open a YouTube search for the song's artist and title in the web browser:
`https://www.youtube.com/results?search_query=<artist> <title>`, the query URL-encoded (as Properties' Search
buttons do, `tagedit.web_search_url()`, through `PlayerApp.open_url()` / Rust `web.rs`, so tests never open a
browser). A song without an artist searches for the title alone; without a title the entry is greyed out.

Ruled out, with the user's reasons: the YouTube Data API (a search costs 100 of the 10,000 daily quota units, and a
key built into the app would be shared by every user); yt-dlp or any other scraping (YouTube's Terms of Service
forbid automated access and downloading, and, as the user notes, VLC removed its youtube.lua script in May 2026
because scraping no longer works). Playing the video inside the app would only be allowed through YouTube's official
embedded player (at least 200 × 200 pixels) in a web view, which can be a later option.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user's rule of 2026-12-03). The address
is made in the core, `tagedit::music_video_url(artist, album_artist, title)` next to `web_search_url()` in
`rust/crates/core/src/tagedit.rs`: `https://www.youtube.com/results?search_query=` and the words encoded by
`lyrics::urlencode()` as the Search buttons' (UTF-8 bytes as `%XX`, a space as `+`, so "&", "#", "%", "+" and "/" stay
part of the words). The words (`music_video_query()`) are "<artist> <title>", each as one line with single spaces;
the artist is the one the app shows for the song, its artist, else its album artist, and an artist field of several
names stored as "A; B" is sent as "A, B" (as the lyrics search sends it); a song with neither searches for the title
alone. "Without a title" means without a title tag: a song whose list row shows its file name has nothing to look
for, so the entry and the button are greyed out, with the tooltip "This song has no title to search for." The menu
entry Watch Music Video comes right after Get lyrics… in the song menu (`pages.rs song_menu_in()`, so also in the
playback bar's "…", Your Stats' song links and day list, the leaderboard and Most Played, and every song list) and after Remove from Up Next in Up
Next's menu (the panel and Now Playing's view, `upnext.rs`, `UpNextAction::WatchVideo`). On Now Playing the button
(a screen with a play triangle, `Icon::Video`, 26 px, `pages::VIDEO_BUTTON`) sits 8 px right of the title on its
line; the title stays centred under the cover, and a long one is cut shorter and moves left so that the two stay
within the cover's half (with Lyrics only there is no title, so no button). A browser that cannot be opened is said
in a message ("The browser could not be opened: …") and written to the log (source "browser"). The jacket's back
keeps the cover's menu on its rows (1b), so it has no entry. Code: `rust/crates/gui/src/musicvideo.rs`
(`Player::music_video_url()`, `can_watch_video()`, `watch_music_video()`, `music_video_item()`), `pages.rs
np_block()`, `icons.rs`; Japanese in `i18n/ja/87-music-video-2.6.json` ("ミュージックビデオを見る"). Tests
`tagedit::music_video_tests` (Japanese, "&", "#", "%", "+", no artist, no title) and
`musicvideo::tests::music_video_26_menu_entry_and_now_playing_button_open_a_youtube_search` (1024 × 768, English and
Japanese: the menu entry, the Now Playing button and its tooltip, a long title, Up Next's menu, greyed out without a
title; the addresses recorded by `web.rs`'s fake, so no browser opens).

### 1r. Download lyrics for a whole album

The player downloads lyrics for one song (Now Playing, a song's menu: `App.get_lyrics(paths)` in
`realhires/player_gui.py`) or for the whole library (`lyrics_for_library()`, and Rust `Player::lyrics_for_library()`),
but not for an album. The album page (its "…" menu and its button row) and the album card's right-click menu get
Download Lyrics for This Album, which opens the lyrics window for all songs of the album in track order (disc, then
track, as `album_sorted()` orders them), starting at once as Get lyrics does, in both apps, with English and
Japanese texts (`i18n/ja/`). The window's usual rules hold (songs with lyrics skipped per `lyrics_existing`, one
download window at a time, LRCLIB's request rules), and Now Playing shows the lyrics of the playing song as soon as
they are saved.

### 1s. Showing whether lyrics are being downloaded

"Also let user know whether lyrics are getting scanned" (2026-12-01). Today lyrics downloads show their progress
only in the lyrics window, and the ones made by "Download lyrics while scanning" only on the Quality Check page's
status line ("Lyrics: 12 saved, 3 not found, 40 to go"). The player itself shows nothing, so on any other page the
user cannot tell whether lyrics are being fetched. While any lyrics download runs (the lyrics window, an album
(1r), the whole library, or while scanning), the sidebar's status line (where moods show "Analysing moods: …",
2.4) says so: "Downloading lyrics: 12 of 340" and, when it ends, "Lyrics: 300 saved, 40 not found" for a few
seconds; a click on it opens the lyrics window (or the Quality Check page for downloads made while scanning). Now
Playing shows "Looking for lyrics…" in the lyrics column while the playing song's lyrics are being looked up, and
"No lyrics found" afterwards. The lyrics status comes before the moods status, which is the least important.

Where and how it is shown (the user, 2026-12-02: "currently there's no knowing whether lyrics are getting scanned so
add it to the bottom left like when scanning library or add another layer to the bottom right with progress and a
option to cancel"): at the bottom left, in the sidebar's status area where the library scan shows its progress, as
"Downloading lyrics: 12 of 340" with a thin progress bar and a small × that cancels it (the songs already done keep
their lyrics; the scan itself goes on). When several background jobs run at once (library scan, lyrics, moods,
loudness, MusicBrainz lookup), the area shows the most important one with "+2 more", and a click opens a small panel
above it listing each job with its own progress bar and Cancel button. (The user offered either the bottom left or a
new layer at the bottom right; the bottom left is used because the library scan's progress already lives there. If
the user prefers the bottom right, the same panel moves there.)

Settled while building (for 2.6, 2026-12-03, with 1y): only the row of the scan's lyrics download ("Download lyrics
while scanning") is built, as 1y describes it: "Downloading lyrics: 12 of 340" with a thin bar and × at the bottom
of the sidebar on every page, "(paused for your songs)" while the user's songs go first, a click opening the Quality
Check page, and "Lyrics: 300 saved, 40 not found" for 4 seconds at its end. Still to build for 1s: the row for the
lyrics window's, the album's and the library's downloads (the window shows their progress meanwhile), "Looking for
lyrics…" and "No lyrics found" on Now Playing, and the "+2 more" panel for several background jobs.

### 1t. Songs without a composer at the end of the Composers page

"When you click composer theres a list of composer and their songs right now, when user scrolls down, there should
be a folder? of songs that don't have composers." Songs without a composer are already grouped as "Unknown
Composer" (`musiclib.composers()`, Rust `musiclib.rs`), but `_group_by()` sorts that group by its name among the
others, so it sits somewhere under "U" and is easy to miss. It moves to the very end of the Composers page (as
"Unknown Year" already ends the Years page), drawn as a folder card (a folder icon instead of the composer card) named
"Songs without a composer", with its number of songs; a click opens its songs like any composer's page. The same for
"Unknown Genre" on the Genres page ("Songs without a genre"). The stored name stays "Unknown Composer" (and its
Japanese translation through `tr_name()`), so renaming (2.2), colour labels and tabs keep working; only the place
and the label change, in the tile and list layouts of 2.3, in both apps, with the vectors regenerated.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user decided on 2026-12-03 that new
features are built only in `rust/`), so the core's `musiclib::composers()` and `genres()` keep sorting the group by
its name, as Python's, whose vectors check them; the Rust app moves it to the end of its pages when it groups the
library (`LibView::new()`, `player::folder_last()`), and Python's vectors are not made again. The folder card
(`pages::folder_cover()`: the folder icon in the accent colour on the theme's "Missing cover" colour, as the Folders
page draws its folders) is named "Songs without a composer" ("作曲者のない曲") or "Songs without a genre"
("ジャンルのない曲") with "N songs" under it (no album count); a click opens the group's page, titled the same with
"N songs" under the title (no "Composer ·"), and Now Playing's back link and "Playing from …" name it so too (`player::group_label()`, `shown_queue_name()`).
The grouping pages have only the card grid; the tile and list layouts of 2.3 are those of the Library page, and the
Composers and Genres pages are the same whichever of them opened them. The page's search box (1ac) finds the card by
its label as well as by its stored name. On the Genres page the folder card can be dragged onto a genre (2.5): the
Merge dialog opens with that genre, so its songs get it, as with its Merge into…; but it takes no genres itself (a
genre dropped onto it does nothing), since a genre cannot be merged into "no genre", and while dragged it is drawn as
the folder. "Unknown Year" stays a card at the end of the Years page, as before. Tests
`composers26::composers_26_songs_without_a_composer_or_genre_are_a_folder_at_the_end` and
`composers26::composers_26_folder_cards_in_japanese` (1024 × 768).

### 1u. A built-in theme in the style of Spotify

"Add theme similar to spotify" (2026-12-01). A ninth built-in theme (`themes.BUILTIN`, both apps, with a Japanese
name) with Spotify's well-known dark look: a near-black page (background about `#121212`), a black sidebar
(`#000000`), dark grey panels (playback panel about `#181818`, highlight and row hover about `#282828`), white text
and light grey secondary text (about `#b3b3b3`), thin dark lines (about `#2a2a2a`), and a bright green accent (about
`#1ed760`, with black text on it: `on_accent`), the quality and verdict colours left to `derived()`. It is called
"Mainstream" (the user's choice, 2026-12-02; Japanese "メインストリーム"), never by Spotify's name or with its logo
(a trademark), and the README may say it is inspired by Spotify's dark look. The Appearance help text that lists the
built-in themes names it too, in both languages. The theme changes colours only; the layout, which can already be arranged with
Customize Layout (2.5), stays as it is. The vectors of `python_themes.json` gain it.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only (the user's rule of 2026-12-03), as the
ninth entry of `themes::BUILTIN` in `rust/crates/core/src/themes.rs`, after Rose: dark, background `#121212`,
sidebar `#000000`, text `#ffffff`, secondary `#b3b3b3`, separator `#2a2a2a`, accent `#1ed760`, panel `#181818`,
hover `#282828`. Every other colour is derived (`derived()`): `on_accent` is `#1d1d1f`, the near-black the app puts on
every light accent (luminance above 0.62), so the green buttons have black text; Hi-Res is the dark themes' gold, and
the verdict colours are the usual ones. `settings::THEMES` and the Theme setting's help text name it (in Japanese
"メインストリーム"). Python's `python_themes.json` is not made again: `tests/player_additions.rs` compares the first
eight built-in themes and the theme menu without "Mainstream" with Python's answers, and
`themes::tests::theme_26_mainstream` checks Mainstream itself. Like every built-in name, "Mainstream" can no longer
be the name of one of the user's own themes in the Rust app (an imported theme file of that name becomes
"Mainstream 2"). Tests `themes::tests::theme_26_mainstream` and
`composers26::theme_26_mainstream_chosen_in_settings_appearance` (chosen in Settings → Appearance, English and
Japanese).

### 1v. A song without lyrics gets the centred cover, like an instrumental one

"Even if previous songs had lyrics and display lyrics was turned on, when the song has no lyrics or is
instrumental, jacket should automatically be centered like instrumental songs" (2026-12-01). Today an instrumental
song gets the centred layout of 2.3 (`NowPlayingPage.mode()` "instrumental", Rust `NpMode::Instrumental`), but a
song with no lyrics at all keeps the two halves with an empty lyrics column. From now on, with Lyrics chosen and
the lyrics shown, a song that has no lyrics (no `.lrc`, `.txt` or lyrics inside the file) gets the same centred
layout as an instrumental one: the cover in the middle, the title and artist under it, the switch (Lyrics / Up Next
/ Details) above, and under the artist a small Get lyrics button (and Paste lyrics…, 1g) instead of the empty column.
This follows each song by itself: the user's choice to show lyrics (`lyrics_hidden`, 1j) is not changed, so the next
song with lyrics shows them again in the two halves, without a click. While the playing song's lyrics are being
looked up (1s) the page stays centred with "Looking for lyrics…" under the artist, and moves to the two halves when
lyrics arrive. The lyrics only mode (2.3) also falls back to the centred layout for such a song. In both apps.

Settled while building (2.5.1, 2026-12-02): the new mode is Tk "nolyrics" and egui `NpMode::NoLyrics`, chosen when Lyrics
is chosen, the lyrics are shown and the song has no lyrics; Get lyrics sits under the artist (the block is 40 px
taller for it). Paste lyrics… (1g) and "Looking for lyrics…" (1s) are not built yet; they join this layout when
those items are built.

### 1w. Hiding the pointer on Now Playing when the mouse rests

"When player is in full screen ie jacket in middle or lyrics diplayed or non displayed, if mouse is idle, hide mouse
curors" (2026-12-01). On Now Playing, in every layout (the two halves, the cover centred with the lyrics hidden, an
instrumental song or one without lyrics, Lyrics only, Up Next or Details chosen), the mouse pointer is hidden when it
has not moved for 3 seconds over the window, as video players do. Any movement, click, scroll or key shows it again
at once. It is never hidden while a menu, a window of the app, a tooltip or a drag is open or a mouse button is held,
nor on any other page. Tk: the cursor `none` on the window and its widgets, restored to each widget's own cursor
(links keep their hand); egui: `ctx.set_cursor_icon(CursorIcon::None)` each frame while hidden, with a repaint
scheduled for the 3-second mark. In both apps, with a test that the pointer hides after the wait and comes back on a
move.

Settled while building (for 2.6, 2026-12-02): the wait is measured from the last movement, click, scroll or key
anywhere in the main window, and the pointer is hidden over the whole window (the sidebar and the playback bar too)
while Now Playing is shown. Tk: a module of its own, `realhires/player_pointer.py` (`PointerHider`,
`PlayerApp.pointer`), rather than `NowPlayingPage`'s `<Motion>` bindings, since a key or a click anywhere in the
window must show the pointer. Input is seen through the "all" bind tag; while the pointer is hidden every widget of
the window also gets a bind tag of its own first, because the window's Space and arrow bindings end the event with
"break" before "all" sees it. Hiding gives the window and every widget with a cursor of its own the cursor `none` (the
others take their parent's); showing gives each its own back unless it changed meanwhile, so the cover and the buttons
keep their hand. The 3-second mark is checked by the player's 100 ms tick and by `show_page()`. Open windows and
tooltips are Tk's mapped toplevels (`wm stackorder`), a menu posted on X11 holds a grab, and on Windows and macOS,
where `tk_popup()` returns only when its menu closes, the calls under way are counted (`count_popups()` wraps
`tk.Menu.tk_popup`, as `guard_timers()` wraps `destroy`). egui: `rust/crates/gui/src/pointer.rs` (`PointerIdle`,
`Player::pointer_tick()` at the end of every frame, after everything that sets a cursor); a movement is a change of
the pointer's position, an open window, menu or tooltip is a visible layer of egui's Middle, Foreground or Tooltip
order (or `Popup::is_any_open()`), and the time is egui's. Tests: `tests/test_pointer_26.py` (every layout, Space, a
click, a scroll, another page, a held button, Playback info and the Equalizer, a tooltip, the cover's menu on X11, and
the real 3-second wait) and Rust `player::tests::pointer_26_hidden_on_now_playing_when_the_mouse_rests` (the same with
frames carrying their own time, the pointer leaving the window, and the repaint asked for at the mark). Not verified
here: how Windows and macOS show the cursor `none` and egui's `CursorIcon::None` (CI runs the tests there, but no one
looks at the screen).

### 1x. The newest shuffle choice wins

"With current set up if user has selected shuffle artist and selects shuffle album, newest selection does not
override, make it so it overrides older input" (2026-12-02). The shuffle modes are Off, Songs in this list, All
songs in the library, Same genre, Same artist and Same album (`playqueue.SHUFFLE_MODES`). The likely cause: a page's
Shuffle button (album, artist, genre, playlist, tab, Folders) only turns shuffle on when it is off
(`PlayerApp.play_list(shuffle=True)`: `if self.state.shuffle == "off": set_shuffle("songs")`; Rust
`Player::shuffle_list()` the same), so with Same artist chosen earlier, the album page's Shuffle keeps shuffling the
artist's songs instead of the album's. From now on the latest choice always replaces the earlier one: a page's
Shuffle button sets the mode to Songs in this list (the album, artist, playlist… shown), whatever was on before, and
the shuffle menu, the playback bar's shuffle icon and Up Next show the new mode at once; choosing a mode in the
shuffle menu replaces the earlier mode and rebuilds Up Next from the playing song (`PlayQueue.set_shuffle()`
already does; check that the menu in the Rust app of 2.5.0, the user's, reaches it). Tests in both apps: Same artist
chosen, then an album's Shuffle pressed, gives an Up Next of only that album's songs, and the reverse; choosing
Same album after Same artist in the menu does the same.

Settled while building (2.5.1, 2026-12-02): the cause was as described; `play_list(shuffle=True)` (Tk) and
`shuffle_list()` (egui) now always set Songs in this list. The shuffle menu already reached `set_shuffle()` in both
apps, which rebuilds Up Next from the playing song.

### 1y. "Lyrics are being downloaded for the songs of the scan" no longer blocks Get lyrics

The user, in the Rust app of 2.5.0 (2026-12-02): "Lyrics are being downloaded for the songs of the scan; wait for
them or stop the scan first stuck". The player's Get lyrics refuses with that message while the scan's lyrics worker
("Download lyrics while scanning", 2.0) still has songs left (`App::download_lyrics_now()` and `scan_lyrics_busy()`
in `rust/crates/gui/src/app.rs`, the same rule in `gui.py`), because LRCLIB wants one request at a time. With a
whole library scanned at start-up that worker can take hours (0.7 s or more per song), and nothing outside the
Quality Check page shows it, so the message looks stuck. From now on:

- Get lyrics (and the album and library downloads, 1r) go first: the background worker pauses after its current
  song, the user's songs are fetched through the same single client (still one request at a time), and the worker
  then carries on. No message blocks the user any more.
- The worker's progress is shown on every page (1s: "Downloading lyrics: 12 of 340", with a Stop button), and it
  can be stopped without stopping the scan.
- Check that the worker's "songs left" count cannot stay above zero after its queue is empty (a skipped, failed or
  removed song must also count down; `scan_lyrics_counts` in `app.rs`, `_lyrics_while_scanning` in `gui.py`), with a
  test that ends a scan with songs skipped and failed and then starts Get lyrics at once.

Settled while building (for 2.6, 2026-12-03): an app has one LRCLIB worker, a core module in both versions
(`realhires/lyricsqueue.py` / `rust/crates/core/src/lyricsqueue.rs`): one thread with one `LrclibClient`, owned by the
Quality Check page's app (`App.lyrics_queue`), taking the user's jobs (`submit()`: the lyrics window, so Get lyrics,
the library's and later the album's downloads) first, one after the other, and the scan's batch (`new_batch()`,
`add()`) whenever no job waits. A job that comes while a song of the scan is being looked up waits for that song
(its pauses and a Retry-After hold across both, since the client is the same); the scan's songs then carry on. The
client takes the stop flag of the job a song belongs to, so the lyrics window's Stop ends only its job and the
sidebar's × only the batch. The Python app had no refusal at all: its lyrics window ran a second client next to the
scan's worker, two requests at once, which this ends too. The Rust app's scan also stopped feeding songs to its
worker while the lyrics window ran (those songs never got lyrics); now they wait in the batch. The songs left are
counted from the batch's own queue (the songs waiting plus the one being looked up), not by counting outcomes down,
so the count is zero once the queue is empty, whatever became of the songs: saved, not found, skipped (an .lrc
already there), failed, without tags, stopped, or removed (Remove and Clear on the Quality Check page take the songs
no longer listed out of the batch). An error nobody expected in one song is logged and counted as failed ("The
lyrics could not be looked up: …") instead of ending the worker. The Quality Check page's status line names the songs
left in both apps (", 12 to go", which only the Rust app had). From 1s, only the part for this worker is built: the
sidebar's lowest line, on every page, says "Downloading lyrics: 12 of 340" (songs looked up of songs added) over a
thin progress bar, with × at its right (tooltip "Stop downloading lyrics (the scan goes on)"), and "(paused for your
songs)" while the user's songs go first; a click on the text opens the Quality Check page; when the batch ran out or
× was pressed it says "Lyrics: 300 saved, 40 not found" for 4 seconds (`LYRICS_SUMMARY_S`, `LYRICS_SUMMARY`) and goes.
The lyrics window still shows its own progress, and only one lyrics window runs at a time. Tk: `gui.App.lyrics_progress()`,
`stop_scan_lyrics()`, `_drop_scan_lyrics()`, `Sidebar.set_lyrics()` (`lyrics_row`, `lyrics_l`, `lyrics_x`,
`lyrics_bar`), refreshed by `PlayerApp._tick()`; egui: `App::lyrics_progress()` (`LyricsProgress`),
`scan_lyrics_counts()` (`BatchCounts`), `stop_scan_lyrics()`, `Player::lyrics_row()` (`lyrics_row_hits`),
`work::job_poster()`/`batch_poster()`. Tests `tests/test_lyrics_queue_26.py` and
`player::tests::lyrics_queue_26_get_lyrics_goes_first_and_the_sidebar_shows_and_stops_the_scans_lyrics`, with
`lyricsqueue::tests` in the Rust core.

### 1z. A playback error says what went wrong in a sentence

The user's screenshot (Rust app of 2.5.0 on Windows, 2026-12-02) shows the LCD for "1. That Old Feeling" (Lossless)
with FFmpeg's raw last line, cut off: "[…:0/pcm_f32le @ 000002d18ef69d40] Task finished with error: In…". The
song is a FLAC file (the user, 2026-12-02), so FLAC files of several kinds are tested first: 16- and 24-bit, high
sample rates, with an embedded cover, with an ID3 tag or large padding in front, and cut short. The
engine shows FFmpeg's stderr as it is (`audio.rs` collects it, the Python engine likewise), which tells the user
nothing and hides the cause. From now on a song that cannot be played shows a short sentence in the LCD ("This song
could not be played: FFmpeg could not read it.", or the specific case: file missing, file locked by another program,
format not supported, damaged file, sound device refused the format), the playback continues with the next song as
before, and the whole FFmpeg output goes to the log (12), where a click on the message opens it. Find out why this
song fails: FFmpeg's "Task finished with error" line comes from its output side (the `pcm_f32le` stream the engine
reads), which also happens when the engine stops reading early (a seek, a skip, a song change), so check first that
a normal stop is not reported as an error; then reproduce with the user's file if needed (its format and the full
log line, once 12 exists).

Settled while building (for 2.6, 2026-12-03): FFmpeg 8 prints `[aost#0:0/pcm_f32le @ …] Task finished with error:
Invalid argument` (after "Could not open encoder before EOF") when its encoder gets no frame at all: it opened the
file but decoded no audio from it, and the earlier lines say why ("Cannot determine format of input 0:0 after EOF",
the decoder's own errors). 2.5.0's Rust engine joined FFmpeg's whole output into one line, which the LCD drew centred
and clipped, so its middle showed. FLAC files of every kind asked for play to their end in both engines, with
FFmpeg 6.1 and with FFmpeg 8 (BtbN master of 2026-12-02): 16- and 24-bit, 44.1 to 384 kHz, mono, 5.1, 32-bit, an
embedded cover, an ID3v2 tag or 16 MB of padding in front of the audio, frames of up to 65,535 samples, and cut
short (it plays what is there); a seek past the end ends cleanly. So the user's file gives FFmpeg 8 no audio at all,
and finding out why needs the file or its log entry, which this item now keeps. A normal stop (a seek, a skip,
another song, Stop, quitting, also before the first sample) is never reported in either engine, but two faults on
that path were fixed: a decoder stopped for a write or another song before its first sample could be taken for a
DSP chain FFmpeg refused (both engines now check the generation first), and the Rust engine kept the events of the
songs before a new one, so a Started of the song just replaced, not yet taken by the app, was read as a gapless
follow and the new song's failure was ignored (it now drops them when a song is started, as the Python engine's new
generation always did). Not changed: with FFmpeg 8 an ID3v1 tag after the last FLAC frame, or damage, glues two
frames into one packet for the FLAC decoder's frame threads ("Not yet implemented in FFmpeg, patches welcome"); the
song still plays (a damaged one loses a little more than with one thread). The classification is a core module in
both versions, `realhires/playerror.py` / `rust/crates/core/src/playerror.rs` (vectors `python_playerror.json` from
`rust/tools/gen_playerror_vectors.py`): `classify(text, exists, stage)` with the stages decode (FFmpeg or ffprobe read
the file), start (FFmpeg could not be run: always "FFmpeg could not read it") and device (the sound output), and the
kinds missing (the file is gone, whatever FFmpeg said, or "No such file or directory"), locked ("Permission denied",
"being used by another process"…), unsupported (no audio stream, no decoder), damaged (invalid data, decoding errors,
nothing decodable), device, no sound output (a seventh case, for no device at all or the missing miniaudio package)
and else FFmpeg; markers are matched in that order, folding only ASCII letters, and FFmpeg 8's "Task finished…" lines
are no marker, since they name no cause. When ffprobe cannot describe a file, the Python engine has FFmpeg decode its
first second (`player.ffmpeg_says()`), so both engines judge the same FFmpeg output (the Rust engine decodes such a
file). The sentences are "This song could not be played: <cause>." in the LCD's second line in red; where the whole
sentence does not fit, its cause alone ("The file is damaged.", `playerror.cause_of()`), cut with "…" if need be (the
Tk LCD has about 90 pixels for its texts at 1024 × 768), and the tooltip holds the whole sentence and "Show Log…".
The log entry is `<path>: <sentence>` followed by "FFmpeg said:" (or "FFmpeg could not be started:", "The sound
output said:") and the whole output, written outside the engine's locks; the error event carries the entry's time
(`applog.log_entry()`), and a click on the sentence opens Show Log at the entry of that time and source
(`applog.find_entry()`), marked with the selection colour and scrolled into view (the window no longer follows the
end while an entry is marked). The links from the lyrics and Fix windows and the Quality Check page to their entries,
which 12 also left here, are not built yet: `show_log(at=…)` / `show_log_at()` take any entry for them.

### 1aa. Recently Added keeps the date a song was added

"Why it's added to newest" (2026-12-02). Recently Added (the Library page's newest albums and its page) and a tab's
"Days since added" rule use the file's modification time (`Track.mtime_ns`: `LibraryPage` sorts `app.albums` by the
newest `mtime_ns`, `smarttabs.field_value("added_days")` counts from it, and the Rust app does the same). Every
write to a song changes that time: Properties, Acquire Metadata and the automatic MusicBrainz lookup, Change Cover,
lyrics saved inside the file, Fix, Tag Tools and renames. So an album that was only edited jumps to the top of
Recently Added as if it were new, which is what the user saw. From now on the library index keeps a separate date
added: the first time a file is seen in the library (`library.sqlite`, a new column `added`, kept when the file
changes and moved along with renames by `Library.rename_path()`). For songs already in the index the migration
(`LIBRARY_VERSION` bump) takes the file's creation time where the system records one (Windows, macOS), else its
current modification time once. Recently Added, "Days since added" and any "Date added" column sort by it, and
writing tags never moves an album up again. Both apps, with vectors for the migration rule and a test that an album
edited in Properties keeps its place in Recently Added.

(This reads "why it's added to newest" as an edited album showing up in Recently Added; if the user meant something
else, this item changes.)

Settled while building (for 2.6, 2026-12-03): `library.sqlite`'s table `tracks` gained the column `added INTEGER`
(Unix nanoseconds, like `mtime_ns`; the columns are now path, size, mtime_ns, data, added in both versions, for a new
index and a migrated one alike), and `Track` the field `added`, which the track's JSON in `data` carries too (the same
text in both versions). The rule is one pure function in both cores, `musiclib.date_added(created_ns, mtime_ns,
now_ns, from_file)` (vectors in `python_library.json`): a song that was in the library before the index knew its date
takes the file's creation time where the system records one (`created_ns()`: `st_birthtime(_ns)` on macOS and
Windows, `st_ctime_ns` on Windows before Python 3.12, Rust `metadata.created()` only on those two systems, so Linux,
where Rust's statx would find one, gives 0 in both versions), else its modification time, never later than now; any
other song the moment it is first seen. "Before the index knew its date" means the songs of an index made by 2.5 or
older (`LIBRARY_VERSION` 3 adds the column and dates them once, when an app opens the index; version 3 no longer
empties the index, `REREAD_BELOW` 2 still does for indexes without composers) and also every song of a library's
first reading (an empty index), because dating a whole library by the moment it was first read would leave Recently
Added without an order. `Library.put()` keeps the date of a song the index has, whatever it is given, so writing tags
(Properties, Acquire Metadata, the automatic MusicBrainz lookup, Tag Tools), a cover, lyrics inside the file, Fix
and a re-read never change it; `rename_path()` moves it with the row; a song the index has not dated takes the
time it is written. Recently Added (the Library page's newest twelve and its page) is `musiclib.recently_added()`
(albums by their newest song's date added, albums added at the same moment in their order), and the Date added
column, its sort and a tab's "Days since added" use `musiclib.added_of()` (the date added, or the modification time
of a track the index has not dated). Not covered: a file that leaves the library and comes back (a drive that was
not plugged in while the library was read, or a file moved or renamed outside the app) is new to the index then and
dated when it is seen again (24b, a library on a USB drive, takes this up); 2.5 and older cannot add songs to an index
2.6 has opened, since their writes give four values for its five columns (both apps are updated together). No new
texts.

### 1ab. Deleting songs

"Add option to delete song" (2026-12-02). The song menu (and the menu of several chosen songs, 1k, and an album's
menu for all its songs) gets Delete Song… (Delete N Songs…, Delete Album…), and the Delete key does the same in a
song list. It asks first, naming the songs, and moves the files to the system's Recycle Bin / Trash, so they can be
restored from there; nothing is deleted for good. Files that belong only to that song go with it: its `.lrc`/`.txt`
lyrics next to it (the one exception to "lyrics files are never deleted", because the song is going too), never a
folder's `cover.jpg` or other songs' files; an album folder left empty is removed too (also to the Trash). A song
that is playing or paused is let go of first (the engines' release hooks of 2.5, `embed.retrying()`), and playback
moves on to the next song. Afterwards the library forgets the song: it leaves the lists, playlists (or shows there as
missing, like a song whose file is gone, 2.0), Up Next and the queue; its likes, dislikes and colour label go; its play
history stays, so Your Stats does not change. Songs the system refuses to move (a read-only drive, a file another
program holds) are named in a short message, and the others still go.

The same menus also get Remove from Library, which keeps the file but hides the song from the player (a list of
hidden songs in Settings → Library, where each can be brought back), for files the user wants to keep on the disk.

Moving to the Trash needs each system's own way: Windows (IFileOperation or `SHFileOperationW` with
`FOF_ALLOWUNDO`, through `ctypes`), macOS (`NSFileManager trashItemAtURL`, through the system's tools), Linux (the
freedesktop.org Trash specification, written by hand); the Rust app may use the `trash` crate. No new Python runtime
dependency (`send2trash` would be one). Both apps, Japanese texts, and tests with a fake trash folder.

Settled while building (for 2.6, 2026-12-03): 1k (choosing several songs) is not built yet, so Delete works on one
song (the song menus, incl. Now Playing's "…", and the Delete key on the song chosen in a song list; on macOS also the
key labelled delete, Backspace) and on an album (Delete Album… in the album card's menu and the album page's "…");
"Delete N Songs…" comes with 1k, whose menu of several songs calls the same code (both apps' `delete_songs()` already
take several songs, with the title "Delete Songs"). The entries come last in the menus, after a separator: Remove from
Library, then Delete Song… (Delete Album…); Delete is offered only when the file is there, Remove from Library only for
a song of the library (not for a playlist's missing song). The question names the song ("Move “Title” — Artist to the
Trash?", or the album and up to ten of its songs, then "and N more") and says that its own lyrics files go too; its
button is Delete. Moving to the Trash is one core module in each version, `realhires/trash.py` and
`rust/crates/core/src/trash.rs`, without a new dependency (Rust declares `SHFileOperationW` against shell32 and calls
NSFileManager through the Objective-C runtime itself). Windows uses `SHFileOperationW` with `FOF_ALLOWUNDO`,
`FOF_NOCONFIRMATION`, `FOF_SILENT`, `FOF_NOERRORUI` and also `FOF_WANTNUKEWARNING`, so that Windows asks before it
would delete a file for good (a drive without a Recycle Bin) instead of doing it silently; "No" there leaves the file.
macOS uses `-[NSFileManager trashItemAtURL:resultingItemURL:error:]` (no permission prompt, unlike Finder through
`osascript`). Linux follows the freedesktop.org Trash specification 1.0: the home trash `$XDG_DATA_HOME/Trash` for a
file on the home's file system (`Path=` absolute), else the file system's top directory: `.Trash/$uid` when `.Trash`
exists with the sticky bit and is no link, else `.Trash-$uid` (made with mode 700), with `Path=` relative to the top
directory; a file whose file system has neither is refused ("Its drive has no Trash folder that it could be moved to, so
it was left where it is."), never copied or deleted. The `.trashinfo` file is written first with an exclusive create,
`Path=` escapes every byte of the UTF-8 path but ASCII letters, digits, `-._~` and `/` as `%XX` (as GLib and KDE write
it), `DeletionDate=` is local time `YYYY-MM-DDThh:mm:ss`, and a name taken in `files/` gets GLib's `name.2`, `name.3`…
(vectors in `python_delete.json`). `$REALHIRES_TRASH` points the tests at a folder used as the home trash for every
file on every system, so no test touches the real Trash. A song's own lyrics files are `<stem>.lrc` and `<stem>.txt`
beside it, unless another file with the same stem stays (`Song.mp3` beside `Song.flac` shares them); a song folder
inside a library folder (never a library folder itself) goes to the Trash too when it is left with nothing, or only
`.DS_Store`, `Thumbs.db`, `desktop.ini` or `.directory`; an album folder that keeps its `cover.jpg` stays, and so does
an artist folder above it. The files are moved in a thread (`trash.delete_songs()`), each song through
`embed.retrying()`, so a song the engine still holds is let go of. Before that the songs leave the queue
(`PlayQueue.forget()`: the library it draws from, the list, the order before and after the current song, the queued
songs; the song playing stays current until the player moves on, then goes too, so Previous never returns to it); when
the song playing was one of them, the next song plays, or, when it was paused, the next song is ready at its start, and
with none left playback stops. Afterwards the library forgets the songs (`Library.forget()`: every table of
`library.sqlite` with a `path` column but `plays`, so Your Stats does not change; saved quality results stay),
`PlayerState.forget_song()` takes their like, dislike, colour label and "last song", and playlists keep them, shown as
missing. A refusal names each song with the system's reason ("These songs could not be moved to the Trash, so they stay
where they are:"); the others still go and the refused ones stay in the library. Remove from Library hides the songs in
the new table `hidden (path TEXT PRIMARY KEY, since INTEGER)` of `library.sqlite` (the same text in both versions, so
both apps share the list); `Library.tracks()` leaves them out, `rename_path()` moves them, playlists leave them out (they
keep their place in the playlist and come back with them), and they leave the queue as a deleted song does (the song
playing moves on). Settings → Library lists them under "Hidden songs" (by title, at most 50, then "and N more"), each
with Bring Back, and Bring All Back for two or more; bringing one back reads the library again. No dialog asks before
Remove from Library, since nothing changes on the disk.
Deleting for good (2026-12-03, "Make it option to actually delete file", "Like delete song with checkbox that says
delete file or smth"; Rust app only, since new features are built only in `rust/`): the question of Delete Song… /
Delete Album… (and of the Delete key) has a checkbox under its text, "Delete the files permanently (skip the Trash)"
("Recycle Bin" on Windows), unticked each time the question opens and never remembered; while it is ticked the text
asks "Delete “Title” — Artist permanently?", says that its own lyrics files are deleted with it and ends with the
warning "The files do not go to the Trash: once deleted, they cannot be recovered.", and the button reads Delete
Permanently (unticked it stays Delete). The same songs, own lyrics files and emptied song folders then go for good
(`trash::delete_songs(.., How::Permanent)` with `remove_for_good()`: `remove_file`, and a folder only when it holds
nothing but the files a system leaves, which go first, then `remove_dir`), still in the thread and through
`embed::retrying()`, never to any Trash or `$REALHIRES_TRASH`; refused songs are named under "These songs could not be
deleted, so they stay where they are:", the log (source "delete") says "Deleted permanently, not moved to the Trash",
and everything afterwards is as for the Trash.

### 1ac. A search box on every page

"Each tab should have their own search bar" (2026-12-02). Today there is one search, the sidebar's, which searches
the whole library and opens its own page. From now on every page that lists things gets its own search box at the top
right of its header, which narrows only what that page shows, as the user types: All Songs, Albums, Artists, Album
Artists, Genres, Years, Composers, Moods, Folders, Recently Added, Recently Played, Liked Songs, a playlist, a
custom tab (2.3), an album's, artist's, genre's, year's or composer's page, For You's mixes and Most Played. In song
lists it keeps the rows whose title, artist, album, album artist, genre or composer contain the words typed; on card
pages (Albums, Artists, Genres, …) the cards whose name (and artist) do. Matching is the same as the main search (2):
case, accents and punctuation are ignored and parts of words count, so "weeknd" finds "The Weeknd". The header says
"12 of 340 songs" while a filter is on, Esc or the box's × clears it, Ctrl/Cmd+F puts the cursor in it (the Quality
Check page keeps its own Find bar), and each page remembers its text until the app is closed. Play and Shuffle then
play the songs shown. In both apps, with English and Japanese texts and tests that the filter narrows a song list and
a card page and that the counts follow.

Settled while building (for 2.6, 2026-12-03): built in the Rust app only. On 2026-12-03 the user decided that the
project goes Rust-only, so from 1ac on new features are built only in `rust/`; the Python app is being retired and
has no page search box. The matching is a pure core module, `rust/crates/core/src/textmatch.rs`, which item 2's main
search is to use too: a text is folded by NFKD, Python's `casefold()` (`pyunicode`), dropping every combining mark
but the kana voicing marks U+3099/U+309A (put back on their kana with NFC, so "か" does not find "が"), keeping
letters and numbers of every script, turning whitespace into one space and removing punctuation and symbols (so
"AC/DC" is "acdc" and "Don't" is "dont"); what is typed is folded the same way and split into words, and an item
matches when every word occurs, whole or as a part of a word, in its folded fields joined by spaces (a word never
runs across two fields). So "weeknd" finds "The Weeknd", "beyonce" "Beyoncé", "AC DC" and "acdc" "AC/DC", "strasse"
"Straße", "ｶﾞｰﾙ" "ガール"; text that folds to nothing (only spaces or punctuation) narrows nothing. The box (200 px,
a magnifier, the hint "Filter", × while it has text, tooltip "Clear the filter") sits at the right of the page's
first row: beside the title (All Songs, Albums, Recently Added, Liked and Disliked Songs, Recently Played, Playlists,
a tab, Moods and a mood's page, For You, the grouping pages, where Genres' Select, Merge… and Rename… stand before
it), or beside the back link or the folder's path (an album's page, an artist's, genre's, year's or composer's
page, a playlist, a mix, Most Played, Folders). The Playlists page has one too (its cards by name), and so does
Disliked Songs; Your Stats' place pages, Stats Details, the Library start page, Search, Now Playing, Settings and the
Quality Check page have none. What each kind of page keeps: a song list its songs by title, artist, album, album
artist, genre and composer; Albums and Recently Added their cards by title and artist; an artist's (album
artist's) page its album cards by title and artist; the grouping pages their cards by name (as stored and as shown,
so "Unknown Genre" is found in Japanese too); Playlists by name; Moods its cards and For You its mixes by name (in
English and as shown); Folders its subfolders by name and its songs as a song list; Most Played its rows by name
and artist (a song's row also by album, album artist, genre and composer). While a filter is on the header's count
says "12 of 340 songs" ("3 of 40 albums", "1 of 4 genres", "2 of 5 folders, 3 of 12 songs"…; "{n} of 1 song" when
there is one), in place of the page's "N songs, M minutes" where it has one (an album's page adds it under its
line), and a box that keeps nothing says "Nothing on this page matches “…”." instead of the list. Play and Shuffle
play the songs shown (an artist's page: the songs of the album cards shown; an album's page: its songs shown, in
track order), and so does Play of the playback bar with nothing playing (`page_songs()`: on Albums, Recently Added
and an artist's page the songs of the albums shown, on the grouping pages those of the cards shown, on Playlists
those of the playlists shown, on For You the first mix shown; Moods plays the library); Save as Playlist and Create
Playlist still save the whole mix or card. Esc with the box focused empties it and is used up (it closes no window as
well); Esc with the keyboard elsewhere empties it when no window, dialog or pop-up menu is open (the player's own
windows, Genres' choosing and Lyrics only take it first, and the Quality check's windows, `App::has_window()`);
Enter in the box ends the typing without playing the song chosen in the list. Ctrl/Cmd+F gives the page's box the
keyboard with its text chosen, and on a page without a box the sidebar's search as before. Each page's text is kept
in a map keyed by the page (`PageSearch::texts`, `Page` is `Hash`) until the app closes, so an album's, a genre's
or a folder's page each has its own. What a box keeps is worked out only when the list, the library, the language or
the words change (`filter_songs()`, `filter_items()`, with the songs' folded fields kept per library), never in
every frame: with 5,000 invented songs (`profile_big_library`) the frame after a key on All Songs takes about 16 ms
the first time (every song folded once) and under 1 ms after that, and scrolling a narrowed page costs what it cost
before. Rust: `rust/crates/gui/src/pagesearch.rs` (`PageSearch`, `has_box()`, `of_count()`, `page_search_box()`,
`search_row()`, `search_title()`, `filter_songs()`, `filter_items()`, `filter_albums()`, `filter_groups()`,
`page_songs_shown()`, `esc_clears_page_search()`, `nothing_matches()`), used by `pages.rs`, `library_pages.rs`,
`tabs.rs`, `moodpages.rs`, `foryou.rs` and `leaderboard.rs`. Japanese `i18n/ja/84-page-search-2.6.json`. Tests:
`textmatch::tests` and `pagesearch::tests::page_search_26_narrows_each_page_counts_clears_and_plays_what_is_shown`
(1024 × 768, English and Japanese).

### 1ad. "Tyler, the Creator" is one artist

"one issue artist like tyler, the creator shows tyler and the creator as two artists" (2026-12-04). 2.2's rule for
several artists in one field (`musiclib::split_artists()`) splits at ", ", " & ", " x " and " / " when one of the
names it gives is an artist of the library on its own (`known_artists()`), so "Tyler, the Creator" falls apart as
soon as any song's artist field reads "Tyler" or "the Creator" on its own (or a part of a field such as
"Tyler, the Creator; …" does). A name that is itself a known artist must stay whole: when the whole piece, as
written, is the artist or album artist of some song, or is in a built-in list of well-known artists whose names
hold a separator (as `COMMON_GENRES` does for genres: Tyler, the Creator; Earth, Wind & Fire; Crosby, Stills, Nash &
Young; Simon & Garfunkel; Hall & Oates; Florence + the Machine; Mumford & Sons…), it is never split, and a field
holding it with others ("Tyler, the Creator & Kali Uchis") is split only around it. The Artists page, the artist
pages, search, Your Stats and every artist link then show one "Tyler, the Creator". The rule is a pure core
function with unit tests (the field above, the names of the list, and the cases 2.2's tests already hold).

To settle while building: why the user's library split it (which field made "Tyler" or "the Creator" known), so the
fix covers the real cause.

### 1ae. A list of artist names that are never split, in Settings

"also add like a whitelist in options" (2026-12-04). Settings (Library) gains **Artist names that are never split**:
a list the user edits (Add, Remove, one name per row, case ignored), shown with a sentence such as "Names with a
comma, & or / that are one artist, such as Tyler, the Creator." Every name in it is kept whole by 1ad's rule, as the
built-in list is, and the library is grouped again at once when the list changes (no rescan). The list is saved in
the settings file (a new field, `artist_whole_names`, empty by default; old settings files keep working). The
artist's right-click menu could gain "Never split this name" for a field that was split; to settle while building.

### 1af. Watch Music Video searches for "<artist> <title> music video"

"also the button which redirects to youtube should include the term music video in the end" (2026-12-04). The
YouTube search of 1q gets the words "music video" at its end: "<artist> <title> music video" (a song without an
artist: "<title> music video"), so YouTube finds the song's video rather than audio uploads and covers. The change
is in the core's `tagedit::music_video_query()` (its unit tests and the GUI test's recorded addresses follow); the
words are the same English ones whatever the app's language, as YouTube's own titles use them.

### 1ag. A long page title is no longer cut off under the buttons

"genre is clipping" (2026-12-04, with a screenshot). A genre page whose name is a long field of several genres
("Country Pop, Dance, Dance-Pop, Electro House, Electronic, Electropop, Folk Pop, House, Pop, Progressive H…", 15
songs, opened with the sidebar's search holding "tyler") draws its big title across the whole width, so it runs
under Play, Shuffle and "…" and is cut off mid-word. The title of every page with buttons beside it (genre, artist,
composer, year, album, playlist and tab pages) must end before the buttons: it is cut with "…" at the space left,
and the whole name is shown as a tooltip on hover (our reading; a title that wraps to a second line is the other
way, to settle with the user if they prefer it). The buttons keep their place and size, also at 1024 × 768 and in
Japanese. Test: a genre page with the name above at 1024 × 768, the title's rect left of the Play button's.

The page is named after the whole field because 1d's rule does not split at commas (1ah fixes that); a long title
must still fit, since a long genre, artist, album or playlist name can come up anyway.

### 1ah. A genre field separated by commas is split too

"Country Pop, Dance, Dance-Pop, Electro House, Electronic, Electropop, Folk Pop, House, Pop, Progressive House · 2013
· 15 songs, 1 hr 18 min. Still listed as one genre, not country pop and dance etc" (2026-12-04, an album page's
line). A bug in 1d (released in 2.5.3): its rule splits a genre field at ";" always and at "/" and "&" when a part is
a known genre, but never at ",", so a field written with commas (as many taggers and stores write it) stays one
genre: one link on the album page, one card on the Genres page, one genre page (1ag's screenshot). The rule gains
commas: a field is split at "," (and ", ") as it is at ";", each piece trimmed, unless the whole piece is a known
genre (step 2 of 1d), so names that hold a comma stay whole; `COMMON_GENRES` gains the common ones ("Folk, World, &
Country" from Discogs; more as they come up). Then each piece goes through 1d's steps 2 and 3 as before. So the field
above becomes ten genres, each its own link on the album page's line, in Details, Playback info and the Genre
column, and the album is on each genre's page; renaming or merging one keeps the field's ", " separator
(`renamed_genres()`). Unit tests in `musiclib.rs`: the field above, "Folk, World, & Country", "Pop, R&B/Soul", a
field with ", " and ";" mixed, and the cases 1d's tests already hold.

To settle while building: whether a comma splits always (our reading, since genre names with a comma are rare and
listed) or only when a part is a known genre, as "/" and "&" do; the user's field would not split with the second
reading if none of its genres stands alone in the library.

### 1ai. The lyrics start at the top for every new song

"when you scroll the lyrics to the bottom, it remembers the coordinates and when you skip to next song, still
remains same coordinate and not the top" (2026-12-04). Now Playing's lyrics (and the Lyrics panel beside the list)
keep their scroll position from one song to the next, because their scroll area has the same id for every song
(`id_salt("lyrics")` in `pages.rs` and `app.rs`), so egui keeps its offset. When the song changes (next, previous, a
song chosen anywhere, the end of a song), the lyrics start at the top: plain lyrics show their first line, and
synced ones follow the current line from the start as they do when the app opens; scrolling away (1j's
`lyrics_away`) is forgotten too. Scrolling within one song is kept as now, also when the page is left and opened
again. The fix gives the scroll area the song in its id, or sets its offset to 0 on a change of song. Test: scroll a
long song's lyrics to the bottom, skip to the next song, and its lyrics are at the top (1024 × 768, plain and
synced).

### 1aj. The turning jacket ignores the pointer while another window is open

"currently if you have another open, the album flipping is still reacting to dragging/cursor movement" (2026-12-04).
Now Playing's jacket (2.5's turning cover, `jacket.rs`, `pages.rs np_left()`) still turns, tilts and follows a
sideways drag or scroll when the pointer moves or drags over a window that lies on top of it (Properties, Playback
info, the equalizer, the lyrics window, Settings windows, a menu or pop-up). While any window, menu or pop-up is
open and the pointer is over it (or a drag started on it), the jacket takes no hover, drag or scroll; it reacts
again as soon as the pointer is over the jacket itself, as egui's layers decide (`ctx.layer_id_at()`, or
`App::has_window()` for the modal ones). Test: open Playback info over Now Playing at 1024 × 768, drag across it
above the cover, and the jacket does not turn; close it, drag, and it turns.

### 1ak. Download synced lyrics with other names than the tags

"download synced songs currently you can't type a different/alternative name of the songs/artists. make so user can
type in alternative/different names" (2026-12-04). The Download synced lyrics window looks a song up only by its
tags, so a song whose tags differ from LRCLIB's names (a translated or romanised title, "feat." in the title, an
artist spelt another way) is never found. The window gets, for the selected song (and in the song's Get lyrics…),
editable **Title** and **Artist** fields (and Album), filled from the tags, with **Search again**: the lookup then
uses the names typed, with the song's length as before (`/api/get`, then `/api/search`), and the result is saved
next to the song as usual. A list of LRCLIB's search results to pick from (title, artist, album, length, synced or
plain) is shown when the names do not match exactly. The names typed are used only for the lookup and never
written into the song's tags (Edit Info does that). LRCLIB's rules hold: one request at a time through the app's
`lyricsqueue::LyricsQueue`, no paths or file names sent. Tests with the fake LRCLIB server.

To settle while building: whether the names typed are remembered for the song (so a later download uses them), and
whether the album window (1r) gets the fields per song too.

### 1al. A song without lyrics still opens the lyrics half, with Get lyrics in its centre

"so when there's a song without lyrics, make it so when you press the lyrics button, it shows the side pannel like
songs with lyrics but it displays the get lyrics button in the center." (2026-12-04). Today (1v, 2.5.1) a song
without lyrics shows only the centred cover, as an instrumental one does, whatever the Lyrics button says. This
changes 1v for songs without lyrics only when the user asks: "but the lyrics pannel should be closed by default
like right now" (2026-12-04). So a song without lyrics still opens with 1v's centred cover, also when the previous
song showed its lyrics; only a press of the Lyrics button on that song opens the same halves as for a song with
lyrics (the cover on its side, the lyrics half on the other), and a second press closes them again. The next song
without lyrics starts closed again. The lyrics half holds, in its centre, a
**Get lyrics** button (the song menu's Get lyrics…, which looks the song up on LRCLIB through the app's one
`LyricsQueue`) with a short line above it such as "No lyrics for this song yet." While the lookup runs the button
reads "Looking for lyrics…"; found lyrics replace it at once; if none are found the line says so ("LRCLIB has no
lyrics for this song.") and the button stays for another try (with 1ak's other names when built). The Lyrics panel
beside the list does the same. A song marked instrumental (1m) keeps 1v's centred cover with "Instrumental", and with
the Lyrics button off the cover is centred as now. Japanese for the new texts. Test at 1024 × 768 with the fake
LRCLIB server: a song without lyrics opens with the centred cover, the Lyrics button shows the halves and the
button, a click fetches and shows its lyrics.

### 1am. Adding songs to moods, and moods that learn the user's meaning

"Allow user to add songs to moods, make it so the algorithm have better understanding of user's definiton of moods"
(2026-12-04). Today a song's mood (Happy, Sad, Chill, Intense) comes only from `moods::mood_label()`, fixed rules on
the measured mode, key strength, brightness, tempo and energy (2.x item 4), and the user cannot change it.

- **Adding a song to a mood.** The song menu (every song list, Now Playing's "…") gains **Add to Mood ▸** with the
  four moods, and a mood's page accepts songs dragged onto it (as playlists do); the mood page's song menu gains
  **Remove from This Mood**. A song the user put in a mood is in it whatever the analysis says, and a song the user
  removed is never put back by it. These choices are kept in `library.sqlite` (a table of path, mood and
  added/removed, renamed and forgotten with the song like the other maps keyed by path), shown in the song's Details
  ("Mood: Chill (yours)"), and undone with **Reset to the Analysis**.
- **Learning the user's meaning.** The user's choices teach the analysis: for each mood, the songs the user added
  and removed are examples, and every song the user has not chosen for is labelled by how close its measurements
  (tempo, energy, brightness, mode and key strength, normalised) are to the user's examples of each mood (for example
  the nearest examples, or a centre per mood), falling back to today's rules while a mood has fewer than a few
  examples (say 5), and leaning more on the examples the more there are. So if the user files slow songs in major
  keys as Sad, more such songs become Sad. The learning is local and deterministic (no network, no account), a pure
  core function in `moods.rs` with unit tests, and is worked out again in the background when the choices change,
  not in every frame. The Moods page says the moods are "estimated from the audio and the songs you sorted".

To settle while building: whether the user can also add moods of their own beyond the four (our reading: not in
this item), the exact learning method and how many examples it needs before it overrides the rules, and whether a
song may be in more than one mood.

### 1an. Discs on the jacket's back

"If there are several discs for a album, display disc number behind jacket next to album name and allow user to
select the other disc behind jacket and select song from there as well" (2026-12-04). The back of Now Playing's
turned jacket (2.5's item 2, 1 and 1b; `jacket.rs jacket_back()`) shows the album's name, its artists and its songs.
For an album of several discs (disc numbers in the tags, or an album the library holds as one per disc folder):

- next to the album's name, on its line, the disc of the song playing: "Disc 1" (or "Disc 1 of 2"; in Japanese
  "ディスク 1"), in the artist line's grey, cut first when the line is too narrow;
- the disc label is a switch: a click (or a small ‹ › pair beside it, or a menu of "Disc 1", "Disc 2"…) shows that
  disc's songs in the list below, scrolled to the top, without changing what plays; the playing disc is chosen again
  when the song changes to another disc or the jacket is turned back;
- a song of another disc plays from the list exactly as one of the playing disc does (a click plays it, with the
  album's order as the queue, as the back's list does now; its right-click gives the same menu).

An album of one disc shows no label. Tests at 1024 × 768: a two-disc album shows "Disc 1" next to its name, the
switch lists disc 2's songs, a click there plays that song.

To settle while building: how the library groups the discs today (one album with disc numbers, or one album per
"Disc 1"/"CD2" folder; if the latter, the jacket's discs come from the albums of the same title and album artist),
and which of the switch's forms fits the back best.

### 1ao. The Quality Check details can be scrolled

"Quality Check details is not scrollable" (2026-12-04, with a screenshot of a suspicious file's dashboard). On the
Quality Check page the Details text under a result's buttons is cut off at the bottom of the panel and cannot be
scrolled, so the rest of the reasons and the saved-result note are never reached. The Details part gets its own
scroll bar when its text is longer than the space it has; the badge, the title, the facts and the buttons stay where
they are, and the Details text is read from its first line to its last at 1024 × 768. The Rust desktop app is the
one to change. Quality Check is shared with SU2H1/Real-Hi-Res, so the same fix goes there only if its code is still
the same (the standing rule); the item itself does not change that.

### 1ap. Editing a song's lyrics

"add option to edit lyric data" (2026-12-04). A song's lyrics can be changed by hand: its plain text, and for synced
lyrics the text of each line and its timing. The option sits in the lyrics half of Now Playing and in the Download
synced lyrics window's song menu, and opens an editor with the lines of the song (each line's time beside its text,
times in the same form the .lrc files use). Saving writes the lyrics file next to the song (`.lrc` for synced, `.txt`
for plain, the conventions of 1.12's lyrics feature) through a temp file, and the file is never deleted or replaced
with an empty one. The audio is never changed. Lyrics the user edits are kept on a new download unless the user asks
to replace them (the rule of the lyrics feature).

To settle while building: whether a line can be added or removed in the synced editor (our reading: yes), and whether
an edited synced file keeps a copy of the lyrics LRCLIB sent (our reading: no).

### 1aq. Removing a mood

"add remove option for mood" (2026-12-04). A mood can be taken off the list itself, not only songs out of it (1am's
"Remove from This Mood" does that for songs). A mood's page or its menu in the moods list has "Remove mood…". A mood
the user made is deleted with its songs' links to it, after a confirmation that names how many songs are in it; a
built-in mood is hidden instead (it comes back from Settings → Moods, with its songs unchanged). Removing a mood never
removes a song from the library or changes its tags.

To settle while building: whether the four built-in moods can be removed at all, or only hidden (our reading: hidden
only).

### 1ar. Shuffle that keeps to a mood, and custom shuffle options

"add same mood option for shuffle. Actually allow user for custom shuffle options in settings or whatever makes sense"
(2026-12-04). Shuffle can keep to the song that is playing: "Shuffle same mood" plays only songs of the current
song's mood (1am's moods), and when the current song has no mood the option says so and stays off. Beyond that the
user chooses which shuffle rules apply, as custom options. Proposals, to be settled with the user: same mood, same
genre, same artist, same era (the decade of the release year), and not repeating a song or an artist within a set
number of songs. The options sit in Settings → Playback, or in a menu on the shuffle button (the reading that fits
the button best; to be decided while building). Shuffle order is computed from the library and the history, never
from the audio.

To settle with the user: which options are offered first, whether they can be combined (our reading: yes, all of
them must hold), and whether the menu on the button or Settings is the place.

### 1as. Next and Previous in the Properties window

"add next button in properties. displays next songs in the same albun genre playlist etc" (2026-12-04). The song
Properties window (Edit Info's window, `rust/crates/gui`) gets Previous and Next buttons that show the properties of
the neighbouring song in the list the window was opened from: the same album, genre, playlist, mood or search result.
The window keeps the list's order, so the user can go through songs without closing it. Unsaved edits are asked
about before the window moves on, and a song that has left the list (removed or re-tagged) is skipped. The audio is
never changed by these buttons.

To settle with the user: whether Previous is wanted as well as Next (the coordinator's reading is yes, as in the
request's "etc"), and whether the buttons also show the position ("3 of 12").

### 1at. Play on a page turns shuffle off

"when user presses play in a album or whatever, shuffle should be switched off" (2026-12-04). Pressing Play on an
album, playlist, genre or other song list plays it in its order and switches shuffle off, so the first song is the
first track. The Shuffle button on those pages keeps working as before: it plays the list shuffled and turns shuffle
on, and a later Play on the page plays in order again. The change applies to Play on the page (and its own song
rows' Play); a song played from another list keeps the shuffle state that is set.

To settle with the user: whether Play switches shuffle off only when shuffle was on (our reading: it always plays in
order, and the button's state shows which), and whether the Shuffle setting for the whole app, if one exists, changes
with it.

### 2. Search finds artists, their albums, the songs they are featured on, and parts of titles

"When you use the search bar (as an example the weekend), it only shows the song that has the word the weekend
instead of the artist itself, the artist's album, the song the artist is featured in and the words/letters in a
song's name." Search results are grouped: Artists (the artist, also when the words match only part of the name),
Albums (by the artist, and albums whose title matches), Songs (titles that contain the letters typed anywhere, and
songs on which the artist appears, as main artist or featured: "feat."/"ft."/"with" in the title or the artist tag,
and the several-artists field of 2.2), each opening its page. Matching ignores case, accents and punctuation, so
"the weeknd" and "The Weeknd" agree.

"Genre should be also searchable and show up in search results." The results also have a Genres group: the genres
whose name contains the words typed (as the Genres page groups them), each opening the genre's page (1d), with the
number of its songs.

Settled while building (2026-12-04, released in 2.5.4, Rust app only): the user decided while it was built that the songs stay one list, as before, with the groups above it: Artists, Albums and Genres, in that order, each shown only when something matches, each name a button that opens its page (a right-click gives its menu) with the number of its songs beside it. A song is found when every word typed occurs in its title, artist, album, album artist, genre or composer together; an artist, album (title or artist) or genre (the split genres of 1d) when every word occurs in its name. The matching is the core's `textmatch` (1ac), so "feat. The Weeknd" in a title or artist tag finds the song under "weeknd" and featured artists need no list of their own. At most 60 names per group and 2,000 songs. The results are worked out once per words, library and language (`pagesearch::SearchMemo`), not in every frame. Test `search26.rs`.

### 2a. Albums in the search results as covers

"search result for album should be a folder(jacket) and not text" (2026-12-04). The Search page's Albums group
shows each album as its cover (the jacket), with the title and artist under it, as the Albums page's cards do, and
not as text: a click opens the album, the play button on the cover plays it, and a right-click gives the album
menu. Albums without a cover show the same placeholder as on the Albums page.

To settle while building: `search_page()` in `rust/crates/gui/src/pages.rs` already calls `album_card()` (150 px)
for this group, so first reproduce what the user sees in 2.5.5 (for example the covers never being made for the
Search page, so every card stays the title placeholder, or a different search than the sidebar's) and fix that
cause; whether the row stays one horizontal row or becomes a grid like the Albums page.

### 2b. The closest genre first in the search results

"currently when you type R&B, genre that have R&B pop up than the genre R&B. Results with the closest match should
be top search result for genre." (2026-12-04). Today the Genres group lists every genre whose name holds the words
in the Genres page's order, so "R&B" can come after "Contemporary R&B" or "Alternative R&B". The group is ordered by
how closely the name matches what was typed: first the genre whose name equals it (ignoring case, accents and
punctuation, as `textmatch` does), then names that start with it, then names that contain it as a whole word, then
the rest; within each step the genre with more songs first, then by name. The ordering is a pure core function
with unit tests, worked out once per words and library (`pagesearch::SearchMemo`), not in every frame.

Artists and Albums are ordered the same way (the user's answer of 2026-12-04, "yes"), so "The Weeknd" comes before
artists whose names only contain it, and an album whose title equals the words before albums that only contain them.

### 3. Ripping audio CDs and converting between every supported format

"Support for ripping Audio CDs as well as transcoding all supported audio formats." A converter for songs, albums
and lists into any format FFmpeg can write, keeping tags and covers, and a CD ripper (the disc read on each system,
looked up on MusicBrainz by its disc id, checked with AccurateRip where possible), writing through the converter.
Neither this machine nor CI has an optical drive, so the ripper is tested against a simulated disc.

### 4. Every encoder

"Compatible with every encoder." Besides FFmpeg's own encoders, any command-line encoder (LAME, qaac, opusenc, flac,
…) through a command template with the input and output placeholders, as foobar2000's converter does.

### 5. Full ReplayGain

"Full ReplayGain support." 2.5 plays ReplayGain from tags or its own measurement. Added: a ReplayGain scanner that
writes track and album gain and peak into the files (`REPLAYGAIN_*`, and R128 gains for Opus), removes them, and
shows what it found, through the tag writers of 2.0 (the audio never changes).

### 6. An open component architecture with an add-on browser

"Open component architecture allowing third-party developers to extend functionality of the player - browse add-on
components." Answer to "only file-based components, or add-ons that run their own code?": "Same as foobar2000",
that is, components are programs that run inside the player and extend it, and an online list lets the user browse,
install, update and remove them. To be designed as one component interface that both apps load (a C ABI, as the VST
host of 2.5 loads plugins in both), with a published SDK and documentation for developers, the services a component
can offer, a check in a separate process before a component is loaded, the question "A component is a program.
Only add components you trust.", and a catalog the player reads and the user browses.

### 7. An equalizer chosen by the output device

"Automatically apply EQ base on output device/type." An equalizer preset can be tied to an output device or a kind of
device (headphones, speakers, USB DAC, …, recognised through each system's own interface), and is applied when that
device is used; correction curves for known headphones can be suggested from the AutoEQ data.

### 8. Profiles

"Profiles like netflix accounts." Answer to "should profiles share one music library?": "Same library". Every
profile has its own likes and dislikes, play history and Your Stats, playlists, For You, layout, theme, equalizer and
other personal settings, over one shared library and its shared scan results, moods and loudness; a profile picker
at the start; the data the user has now becomes the first profile.

### 9. An Android version

"Making a apk version of this latest program/function." Answer to "a first working version first, or a full
touch-friendly design?": "Full touch friendly design". The Rust app on Android (the Python/Tk app cannot run there),
with a design made for touch rather than the desktop's mouse layout, FFmpeg built for Android, Android's audio output
and storage access, signed APKs built by CI; tested in an emulator.

### 10. Music on the local network

"Stream music on your local network; foobar2000 can be used to control network audio players or foobar2000 running
on another device." Three parts, all off until turned on in Settings, all on the local network only (never reached
from the Internet), in both desktop apps and later the Android version (9):

- **Sharing the library**: the player can offer its library to other devices on the network, so network players,
  TVs, phones and other copies of Universal Music Player can browse it (by album, artist, genre, folder, playlist)
  and stream its songs unchanged (no transcoding unless the other device cannot play the format).
- **Playing on a network player**: the output device menu (Playback info, 2.5) also lists the network audio players
  found on the network, and the song that is playing, the queue, pause, seek and volume then go to that player
  instead of the computer's own output.
- **Controlling another copy of the player**: the player can find another Universal Music Player on the network
  (a desktop or the Android version) and act as its remote: see what it plays, its Up Next and its library, and
  play, pause, skip, seek, change the volume and choose songs there. A copy accepts a remote only after the user
  allows it on that device once (pairing), and can forget remotes again.

Settled on 2026-12-02 (the user left the choice to us):

- **Sharing** uses UPnP AV / DLNA, the open standard of local-network media servers and players: the app is a UPnP
  MediaServer (found through SSDP; its ContentDirectory browses by album, artist, genre, folder and playlist; songs
  are served over HTTP with range requests, so seeking works).
- **Playing on a network player** uses UPnP AV too: the app is a control point that finds the MediaRenderers on the
  network and drives their AVTransport (the song's URL on the app's own server, play, pause, seek, next song) and
  RenderingControl (volume). The player decodes the file itself, so the app's equalizer, DSP chain, VST plugins and
  ReplayGain do not reach it, and gapless joins only where the player supports the next-URI action; Playback info
  says so.
- **Controlling another copy** uses a small HTTP/JSON interface of our own on the local network (each copy is found
  through SSDP like the rest) with pairing: the copy to be controlled shows a six-digit code, the remote types it in
  once, and both keep a token; Settings lists the paired remotes, each with Forget. Each copy is also a UPnP
  MediaRenderer, so other UPnP control points can play to it.
- **Chromecast and AirPlay** are not part of 2.6: each is one company's protocol (Google's, Apple's) rather than an
  open standard, and UPnP/DLNA reaches most network players and TVs. They can be added later if wanted.
- **No new library**: Python's `http.server`, `socket` and `xml.etree`, Rust's `std::net` with the XML written out,
  as the tests' fake servers already do, with parity vectors for the XML and JSON both versions send.
- **Safety**: the app listens only while one of the parts is turned on, answers only addresses of the local network
  (private and link-local ranges), and serves only the songs of the library folders. Windows and macOS ask once
  whether the app may accept connections; Settings says so before a part is turned on.

### 11. For You through the Every Noise at Once genre map

Asked on 2026-12-01. Bundle the genre map of Every Noise at Once (https://everynoise.com/) in the app: 6,291 genres,
each with a position (the "top" and "left" pixel values of its element on the site: up is more mechanical and
electric, down more organic; left is dense and atmospheric, right spiky and bouncy) and a colour. The site states no
licence; the owner of this project has decided to bundle it (credited, like LRCLIB and MusicBrainz, in About, the
README, the packaged READMEs and the release notes).

- **Matching tags to the map**: a song's genre tag is matched to the map by a percentage similarity of the words,
  not by exact names (for example the overlap of words after lower-casing and splitting on spaces, hyphens and
  slashes), so tags such as "Electronic", "J-Pop" or "Alternative/Indie" still find their nearest map genres. A
  field of several genres (1d) is matched genre by genre. A tag that matches nothing well enough has no place on the
  map and is left to today's rules.
- **Scoring**: the For You algorithm (`realhires/recommend.py`, `rust/crates/core/src/recommend.rs`, kept identical
  through `rust/crates/core/tests/python_recommend.json` and `rust/tools/gen_recommend_vectors.py`) already scores
  songs by likes and dislikes and by retention (the share of each song heard). It also scores a song by how close
  its genre lies on the map to the genres of songs the user likes and listens to the end, and how far from those of
  disliked ones. New For You and the Daily Mix use this instead of the exact genre match, and a new mix of
  neighbouring genres is considered.
- **Determinism**: results stay deterministic and equal in both versions (distances on whole pixels, ties broken
  by path, as `recommend.key()` does), with new vectors for the matching and the scores.

### 12. An error log for finding and fixing problems

"Add terminal or error log for debugging and fixing purpose" (2026-12-02). Both apps keep a log of what goes wrong
and of the background work: FFmpeg's output when a song, a scan, a fix or a mood or loudness measurement fails;
network errors and answers of LRCLIB, MusicBrainz, the Cover Art Archive and the location service (never the
user's key or tokens); worker threads that stop; VST plugin checks; and the app's version, the system, the FFmpeg
version and the sound device at start. It is written to `logs/` in the data folder (`store.data_dir()`), one file per
day, the oldest removed after 14 days or above 20 MB in all, and it stays on the computer (nothing is sent anywhere).
Settings → About gets Show Log… (a window that shows the log as it grows, like a terminal, with a level filter
(errors, warnings, everything), Copy and Open Log Folder) and Copy Diagnostic Information (version, system, FFmpeg,
the last errors), so the user can paste it into an issue. Error messages in the app (1z, the lyrics and fix windows,
the Quality Check page) link to their entry. The command-line tool keeps printing to the terminal and gains
`--log FILE`. In both apps, with the same file format, and tests that a failure is logged with its whole text.

Settled while building (for 2.6, 2026-12-03): the log is a core module in both versions (`realhires/applog.py`,
`rust/crates/core/src/applog.rs`), checked by `python_applog.json` (`rust/tools/gen_applog_vectors.py`), so both write
and read the same lines. An entry is `2026-12-02 23:46:43.123 ERROR   playback: <text>`: local time with milliseconds,
the level (ERROR, WARNING or INFO) padded to seven characters, a short lower-case source (`playback`, `scan`, `fix`,
`moods`, `loudness`, `lyrics`, `musicbrainz`, `coverart`, `location`, `vst`, `thread`, `app`), and the text's further
lines indented by four spaces, so FFmpeg's whole output stays with its entry; the files are `logs/YYYY-MM-DD.log`
(`$REALHIRES_LOGS` for tests), and only files named so are ever removed. Before anything is written, values after the
names of keys, tokens, passwords, sessions, signatures and cookies, the Authorization header line, the word after
"Bearer" and the user part of an address are replaced by `[hidden]`; texts above 65,536 characters keep their start
and end. The apps start the log in their `main()` (so tests that make the app themselves write nothing unless they ask
for it), with an INFO entry of the version, the system, FFmpeg (its first `-version` line and its path) and the
sound output setting; each failure point got one call where the error was already caught: the engines' decode and
start failures and a DSP chain FFmpeg refused, a scan result that is ERROR (logged where the results arrive, since the
Python workers are other processes), Fix's FFmpeg and file errors, a mood analysis and a loudness measurement that
failed, each request of the four network clients that fails (and each retry, as a warning), every VST check
(passed: INFO, refused: WARNING), threads that stop (Python `threading.excepthook` and Tk's callback errors, Rust's
panic hook). The Show Log window reads the files themselves every half second (`Follower`), so it shows what both
apps write, keeps the last 2,000 entries and the level filter starts at Everything; Copy copies the entries shown;
Copy Diagnostic Information adds the log folder and the last ten errors and the button says "Copied" for a moment.
The three buttons are under About in Settings' section list. Linking error messages to their entries (the lyrics
and fix windows, the Quality Check page and 1z's playback errors) is left for item 1z, which builds those messages.

Settled while building (2026-12-04, released in 2.5.5, Rust app only): the lyrics and Fix windows now link their
failures too. A song that failed in Download synced lyrics has **Show in Log** under its details when it is chosen,
and a failed file in the Fix window has it in its Result column, as has the "Fixing finished" pop-up when something
failed. Each opens the log window at the failure's entry, marked, as 1z's playback error does: the newest entry of
that source ("lyrics", "fix") written before the window heard of the failure, so a later retry or another song's
entry is not taken; with none, the log opens at its end. The Quality Check page's ERROR rows are still unlinked.
Test `loglinks26.rs`.

### 13. Likes, playlists and history travel with a library on a USB drive

"Currently if songs are on usb and you change laptops/pc, there's no data on liked songs/playlist etc, make it so
they are transferred" (2026-12-02). Asked whether the data should be kept with the library on the drive or only
moved by Export/Import, the user chose both, with the library's own folder on the drive as the default. Today everything the player learns about the songs lives on the computer, in the
data folder (`store.data_dir()`: `player.json` with likes, dislikes, playlists, colour labels and the last song;
`library.sqlite` with the play history, moods, loudness and the MusicBrainz log; `results.sqlite`), and songs are
known by their full path (`E:\Music\…`). On another computer the drive gets another letter or mount point
(`F:\`, `/media/usb/…`) and the data folder is empty, so nothing comes along. From now on:

- **The library's data lives with the library.** Each library folder gets a small hidden folder of its own
  (`.universal-music-player/` at the folder's top, with a file in the format both apps share) holding the likes,
  dislikes, playlists, colour labels, play history, moods, loudness measurements and the Quality Check results of its
  songs, with every path relative to that folder. The app writes it as it changes (through a temporary file, as
  elsewhere) and also keeps its own copy in the data folder, so nothing is lost when the drive is unplugged. A
  setting (Library, on by default) turns it off, and a drive that cannot be written to is used read-only.
- **The same songs on another drive letter or computer are recognised.** A song is matched by its path inside the
  library folder, and when that fails by the fingerprint the saved results already use (size, and the first and last
  64 KB: `store.fingerprint()`), so `E:\Music` today and `F:\Music` or `/media/usb/Music` tomorrow are the same
  library, also on the same computer when Windows hands out another letter.
- **Adding the folder on another computer brings the data in.** When a library folder with that data is added (or
  plugged in again), the app says what it found ("This library has 230 liked songs, 12 playlists and 1,840 plays from
  another computer") and merges it: likes and dislikes as a union (a song liked on one and disliked on the other asks),
  playlists by name (the same name with other songs asks: merge, keep both, or keep this computer's), the play history
  by time without doubles, colour labels where this computer has none. Settings that belong to the computer (sound
  device, layout, theme, EQ) are not carried by the library.
- **Export and import without a drive.** Settings → Library gets Export My Data… and Import My Data… (one file with
  likes, playlists, history, labels, EQ presets, themes, tabs, components, the layout and the settings), for moving to
  a new computer or keeping a backup.

Both apps read and write the same files, with vectors for the format and the merge rules, and tests with a library
that moves from one path to another and from one data folder to another. To settle while building: the file format
(one SQLite file or JSON), and what to do when two computers changed the same playlist while apart.

### 14. A fidelity score and a DSP score

"Add to Todo list fidelity and DSP score" (2026-12-02). Asked whether it means a score for the playback path and the
sound processing or a score for the files themselves, the user chose the playback path and the processing (the
files already have the Quality Check verdicts): two numbers that say how faithfully the sound that leaves the player follows the file,
and how much of that is the user's own sound processing.

- **Fidelity score** (0–100, with a word such as Bit-perfect, Lossless, High quality or Changed, in the manner of a
  signal-path display): worked out from the path a song takes today, stage by stage, from what the engines already
  know (`bitperfect.status()`, `audioout.status()`, Playback info's Output rows): the source (a lossy format, or a
  Quality Check verdict of fake lossless or fake hi-res, lowers it), resampling and its quality, a lower output bit
  depth and the dither used, the volume below 100 % in software, ReplayGain, the system mixer (shared mode instead of
  exclusive or `hw:`), and the equalizer, the DSP chain and the VST plugins. Bit-perfect playback with nothing on
  scores 100. Every point taken off is named in a sentence ("Resampled from 96 kHz to 48 kHz (−10)"), so the score
  explains itself.
- **DSP score**: how far the equalizer, the DSP chain and the VST plugins move the sound away from the file, as a
  measured number rather than a list of what is on: for example the largest change of the frequency response in dB
  (the equalizer's curve is known from `eq.response()`; the chain and the plugins can be measured by running a test
  signal through them) and the level of the difference signal (what is left when the processed sound is subtracted
  from the original), so a preset that changes little scores close to the original and a heavy chain scores lower.
- **Where it is shown**: in Playback info, as the user asked ("add it to the playback info", 2026-12-02): both scores
  as rows at the top of its Output column, each with its word and the sentences that explain every point taken off
  under it, updated as the song, the output or the processing changes. Other places (a badge beside the LCD's quality
  line, the DSP score of the chain or preset being edited in the DSP Manager and the Equalizer window) were not asked
  for; add them only if the user wants them.

Both apps compute the same scores from the same rules, in the cores with vectors. To settle with the user before
building: the weights of each stage, and whether the DSP score is measured or only estimated from the settings.

### 15. Updating in place, and telling the user that an update is out

"When installing updated version, it's actually updates the already existing app. In fact can't we automate or give
notification that there's an update?" (2026-12-03). Today a new version is a new archive (a Windows `.zip`, a macOS
`.dmg` or `.zip`, a Linux `.tar.gz`) that the user unpacks by hand, so an update easily ends up as a second copy next
to the old one, and nothing in the app says that a newer version exists. Built in the Rust app only (the user's rule
since 2026-12-03). Asked the same day, the user answered: check for updates on launch, on by default ("Yes on
launch"); offer the update and let the user choose, never install by itself ("Offer update, user can choose"); and
left the Windows installer to us ("Whatever is the better option"), see the last point.

- **The app says when an update is out.** At each launch (not on a timer while it runs) the app asks GitHub for the
  latest release (`releases/latest` of SU2H1/Universal-Music-Player: one GET in a background thread, no song, path
  or tag sent, a User-Agent that names the app, Retry-After honoured; a failure is only logged, never shown). When
  the release is newer than the running version, a quiet notice appears (the sidebar's lowest line, like the lyrics
  row) with "Version X is out", What's new (the release's "What's new" section) and Update now / Later / Skip this
  version. A setting (Settings → General: Check for updates at launch, on by default) turns it off, and Check for
  Updates Now sits next to About.
- **The user chooses; nothing installs by itself.** Update now downloads the package for this system and processor
  from the release, checks it (size and SHA-256 against a checksum file the release publishes), and installs it after
  the app quits: a small helper (the app's own program started with an argument) replaces the files of the folder
  the app runs from, so the update lands on the copy already there instead of beside it, and starts the new version.
  A failed or interrupted update leaves the old version as it was and says why, with the details in the error log.
  Later hides the notice until the next launch; Skip this version hides it until a newer one comes out.
- **No separate Windows installer (our choice, as the user left it to us).** The in-app update replaces the
  installed copy on every system the same way, which is what the user asked for, without a new installer program:
  an installer (Inno Setup or WiX) would be one more executable for antivirus engines to judge (a self-extracting
  installer is flagged far more often than the plain programs, the same reason the Python build avoids one-file
  mode), one more thing to build and sign on CI, and would still not update a copy unpacked somewhere else. The
  archives stay as they are; on macOS the `.dmg` dragged onto Applications keeps replacing the app of the same name,
  and on Linux `install.sh` keeps replacing its copy. The user's data (settings, library index, saved results, likes,
  playlists, logs) lives in the data folder and is never touched by an update.

To settle while building: how the release publishes the checksum file (a `SHA256SUMS.txt` asset written by the
`release` job), and what the helper does when the app's folder cannot be written (it offers to open the download in
the file manager instead).

### 16. The Mainstream layout: icon rail, home chips and a full-screen player

"add todo list / make similar custom layout to this, provide it to github / change "All, Music, Podcasts,
Audiobooks" to "All, Music, Albums, Artists, Audiobook" / Side bar top icon on the left should redirect to folders,
underneath shoould allow user to create jacket. Under the plus buttons should display most played
album/artits/playlist and user should be able to pin them. / Full screen should be like this, bottom right should
include a button that redirects or displays playback info, volume slider, the mic button should have lyrics in the
center and remove jacket and que button. top left should display album or playlist name and clicking it should
redirect to it. bottom left should display song name and artist again clickable." (2026-12-03, with two screenshots
of a well-known streaming app's desktop player: its home page and its full-screen player. The screenshots are only a
layout reference and are not committed; the app keeps its own look, icons, colours and names.) Built in the Rust app
only (the user's rule since 2026-12-03), on top of 2.5's layout of your own (`layout.rs`, `layoutwin.rs`).

- **A layout to choose, and to share: "Mainstream".** The user named it on 2026-12-03 ("call the custom layout to
  mainstream, theme color should be mainstream but interchanagble"). A built-in layout, "Mainstream", next to the
  default one in Settings → Appearance → Layout (and Customize Layout…), which switches on the parts below; the
  default layout stays as it is. Choosing it also switches to the Mainstream theme (1u), but the theme stays
  interchangeable: any other theme can be chosen afterwards and is kept with the layout. It is also published as a
  layout file in the repository (`docs/layouts/mainstream.json`, the 2.5 layout format), so it can be imported,
  changed and shared like any other layout ("provide it to github").
- **The home page's chips.** The Library start page gets a row of chips at its top: All, Music, Albums, Artists,
  Audiobook (the user's words, in this order; the streaming app's Podcasts and Audiobooks are not copied). All shows
  the page as now; Music the songs, Albums and Artists their grids, Audiobook the audiobooks (see below). One chip is
  chosen at a time, and the choice is kept until the app closes.
- **A narrow icon rail as the sidebar.** The sidebar becomes a rail of icons and covers (about 72 px): at the top an
  icon that opens Folders; under it a + button that creates a playlist with a cover of its own ("create jacket": a
  name, and a picture chosen or made from its songs' covers, as the user confirmed); under the + the most played albums, artists and
  playlists as covers (artists round), from the play history, each opening its page, with a tooltip naming it.
  Right-click → Pin keeps one at the top of the list, in the order pinned, whatever is played later; Unpin lets it go.
  The pins are kept in `player.json` (with a song's renames followed like the other path maps).
- **A full-screen player.** Now Playing gets a full-screen view (a button on the playback bar and on Now Playing,
  Esc or the same button leaves it), the cover large in the middle over the page's background:
  - top left: the name of the album or playlist playing, a link to its page (leaving full screen);
  - bottom left: the song's title and artist, each a link (title to the album, artist to the artist's page);
  - bottom centre: the playback controls and the position bar, as on the playback bar;
  - bottom right: a Playback info button (opens the Playback info window over the full-screen view) and the volume
    slider;
  - the lyrics button (a microphone): the lyrics fill the middle, centred, and the cover and the Up Next button are
    hidden until it is pressed again (a song without lyrics keeps the cover and greys the button out).

Answered by the user on 2026-12-03 ("yes" to both readings): "create jacket" is creating a playlist with a cover of
its own, and an audiobook is a song whose genre is Audiobook or Spoken Word, or an `.m4b` file. Still to settle while
building: how many covers the rail lists below the pins (our reading: as many as fit, at most 20), and whether full
screen also hides the window's title bar (true full screen) or only the app's sidebar and bar.

### 17. Easy customisation in Settings, with Layout files for the rest

"call the custom layout to mainstream, theme color should be mainstream but interchanagble. infact, customising
should be more friendly like change phont or color on left pannel or change panel location etc. use rgb for color
selection but still maintain deep customisiblity via Layout. most people wont do deep customisability via layout so
provide easy option for them" (2026-12-03). Built in the Rust app only. Today a change beyond choosing a theme means
the theme editor or Customize Layout…, which most users will not open; this adds the common changes as plain choices,
and keeps the layout and theme files as the way to change everything.

- **One Customize page.** Settings → Appearance gains a Customize section (also reachable from a right-click on the
  sidebar, beside Customize Layout…) with the changes most people want, each applied at once and undone with Reset:
  - **Font:** the app's font chosen from the fonts installed on the system (Inter stays the default, the CJK
    fallback is kept for Japanese), and its size (Smaller, Default, Larger, Largest);
  - **Colours:** the colour of each main area (left panel / sidebar, page background, playback bar, accent, text),
    each with a colour picker that takes RGB (sliders and the R, G, B numbers, plus a #rrggbb field);
  - **Panel positions:** the sidebar on the left or right, the playback bar at the bottom or top, the sidebar's width,
    and whether the Now Playing cover is on the left or right (the 2.5 layout already has these; here they are one
    click each).
- **Kept in the files that already exist.** The colours are saved as a theme of the user's own ("My colours", made
  from the theme in use the first time a colour is changed, so the built-in themes are never changed), and the
  positions and font in the layout (`player.json` `layout`). So everything changed here shows up in the theme editor
  and in Customize Layout… and in exported theme and layout files, which stay the way to change everything else
  (every colour key, the order and visibility of every entry). Choosing another theme or layout afterwards replaces
  these choices, and the Customize page shows the values in use.

To settle while building: which areas the Colours list names (the five above are our reading of "color on left
pannel"), and whether the font list is every installed font or a short list that is known to show Japanese.
