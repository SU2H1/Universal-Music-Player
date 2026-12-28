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
only the lyrics. Since 2.5.9 a song that the scan answers from its saved result goes to the worker only when its
lyrics were never looked up for its file as it is (`ResultStore::lyrics_looked_up()`: any answer but a failure, from
the scan or the lyrics window, is remembered with the file's size and time), so the check at start-up asks LRCLIB only
for new or changed songs and for songs whose lookup failed or was stopped; an analysed song always goes.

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
   "inside the file", ".txt file"). Removed from Now Playing and full screen in 2.41.0 (the user's ask of
   2026-12-22); the Lyrics tab of Properties still shows it.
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
- (Since 2026-12-22 the mood and Energetic/Calm come from a small network instead: "Better moods" at the end.)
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

Changed in 2.11.1 (the user's report of 2026-12-09, "get lyrics is being displayed even when lyrics pannel is
collapsed"): with the lyrics half closed (`NpMode::NoLyrics`) the Rust app draws no Get lyrics button under the
artist; it shows only "Looking for lyrics…" while the song is looked up and "No lyrics found" once LRCLIB had none,
as a line. Get lyrics stays in the lyrics half that the Lyrics button opens (1al) and in the song's menu.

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

Settled while building (2.9, 2026-12-08; Rust app only, so "both versions" no longer applies): everynoise.com
cannot be reached from the cloud sessions, so the owner saved `engenremap.html` in a browser and uploaded it (the
owner's choice on a card; an EveryNoise-Watch copy of 5,453 genres was the stand-in until then). Its 6,291 genre
elements became `assets/genremap/everynoise.tsv` (name, `left`, `top`, colour; its `README.md` says how), credited in
About, on the Song Map, the README, the packaged README and the release notes. On it techno lies near the top and
classical near the bottom, as written above.

The owner then narrowed and widened the item (2026-12-08). The map is used only for playlists and mixes: New For You,
the Moods pages and a shuffle option. There is no mix of neighbouring genres, the map's names are not known genres for
splitting fields (so rule 2 of 1d above stays without them), and nothing is matched automatically: the word
similarity first built was taken out. A genre is on the map only when its `genre_key()` equals a map name's, and a
field of several genres is placed genre by genre after the Genres page's split, so "rap/hip hop" becomes Rap and Hip
Hop only when the library also has plain Rap or Hip Hop, and "Hip Hop/Rap" (`COMMON_GENRES`) is always whole.

- **New For You** (`recommend.rs`): two places are neighbours within 500 pixels, weighed `(500 - d) / 500`; a song's
  genre term is the mean score of the known songs (played, liked or disliked) near its places, weighed so, with one
  more song of score 0 at full weight in the mean (so more and nearer songs count more, and disliked ones pull it
  down); a genre off the map keeps the exact genre's mean. The Daily Mix draws from it as before.
- **Moods** (the owner's card: "Rank by your nearby genres"): a mood or tempo card's page lists its songs by the same
  term (`map_scores()`, `map_order()`; since 2.39 by `taste_scores()`) until a column heading is clicked.
- **Shuffle**: the keep option **Nearby genres (genre map)** (`nearby`, Settings → Playback) keeps to the songs with
  a place within 500 pixels of one of the starting song's; a song off the map keeps nothing out.
- **Song Map** (a page after Genres, key `songmap`): every map genre at its place, the library's in its map colour
  and bold (a click opens the genre's page, or Properties when several library genres count as it), the others in
  grey or hidden (**Only genres in my library**, setting `song_map_mine_only`); a search box with suggestions and Did
  you mean that scrolls to and rings a genre; zoom from 50 to 200 %; dragging pans. A right-click on a genre offers
  Open, Properties…, Rename on the Map… (to the library's name), Use the Map's Name and, for an added genre, Remove
  from the Map; on an empty place, Add a Genre Here…. The ⋯ menu exports and imports the user's map.
- **The user's map** (`genremap.json` beside player.json, `REALHIRES_GENREMAP`): renamed map genres (the map's own
  name kept), added genres with their places, and inclusions. **Genre Properties** (the owner's request of 16:11
  UTC) shows the jackets of the library genres that count as a map genre: the one of the same name ("Same name", no
  ×) and the included ones, each with × to take it out; **+ Include a Genre…** lists the library genres that do not
  count as it yet. An included genre loses its warning sign and is placed there for every use above, and one
  library genre can be included in several map genres.
- **Warning sign**: each genre card of the Genres page without an exact match (after renames, added genres and
  inclusions) has a drawn amber warning sign at its top right (no emoji), whose tooltip says so and how to fix it;
  its menu has Genre Map Properties for each map genre it counts as.
- **Typing a genre**: Edit Info's Genre field and the genre Rename, Merge into and Merge N genres dialogs suggest the
  map's names as the last genre of the field is typed, and offer "Did you mean" for a typo of up to one letter in
  four. **Only allow genres on the genre map** (`genre_map_only`, off by default as the owner asked; a checkbox
  beside those fields and in Settings → Library) refuses a genre that is not on the map, with the reason.

The Python vectors were updated from the Rust core (`python_recommend.json`, `python_layout.json`); new tests
`genremap29.rs` and the app's `songmap29.rs`.

Settled while building (2.9.1, 2026-12-09; the owner's reports after 2.9.0): "hip hop/rap has warning label" — a
name kept whole (Hip Hop/Rap, R&B/Soul) whose parts are each exactly a map name, after renames and inclusions, is on
the map at its parts' places and loses its warning sign; it stays one genre on the Genres page, and Genre Properties
shows it under each part as "By its parts" without × (it was not included, so there is nothing to take out).
Hip-Hop/Rap is not, because the map has no "hip-hop". This matches parts by their exact names only, which keeps the
owner's rule of no automatic matching. "The search bar is not updating ... like google search bar" and "allow higher
case to be same result as lower" — letter case did not count already, but a typed name on the map ("Trip Hop", the
map's "trip hop") showed only as "New genre"; now the New row and the help under Edit Info's Genre field say "on the
genre map", "Did you mean" shows as soon as the dialog opens, and the Edit Info help floats over the rows under it.
Suggestions are a list under the field; the field does not fill in the rest of a name as you type. "allow user to
hide or display ! mark" — **Mark genres that are not on the genre map** (`genre_map_warning`, Settings → Library,
on by default) hides or shows the warning signs. The owner's other reports of 04:44–04:50 UTC, in the same patch:
composer fields of several composers are split as artist fields are, so a song is on each composer's page ("is this
intended. same composer on the left but not inside that composer's discovergraphy" — it was not: only artist fields
were ever split); the song lists' Artist and Album cells are links ("album, artist not clickable"); accent buttons
centre their label ("propertyies okay not centered"); the Song Map drags at once ("sluggish ... make it smooth") and
opens with its genre in the middle of the view ("center the song map properly").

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

Settled while building (2.8, 2026-12-08; Rust app only, so "both apps" no longer applies): the files are JSON
(`library.json` for the user's data, `analysis.json` for the Quality Check results, moods and loudness, which is only
a cache and is taken in silently by relative path and size), written about 20 seconds after a change and when the app
closes. Another computer's data is brought in only through the Library Data window (Bring Them In / Not Now), and until
then this computer never writes over that folder's file. Two computers that changed the same playlist while apart:
the window shows each such playlist with "Merge them" (the songs missing here are added at its end; the default),
"Keep both" (the other one is added as "Name 2") or "Keep this computer's". A song liked on one and disliked on the other
is asked about once for all such songs (keep this computer's choice, the default, or take the other's), and a choice
kept is not asked about again. Play locations never go into a library folder; Export My Data keeps them, as it is the
user's own backup. This computer's own data found under another drive letter moves its paths by itself (when the old
folder no longer exists). Export/Import My Data's file also carries the DSP chain presets; an import adds presets,
themes, tabs and components only under names not taken here, and "Use its layout and settings" keeps this computer's
library folders, sound device and Fix folders.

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

Settled while building (2.8, 2026-12-08): the checksum is the `digest` GitHub itself computes for every release file
and lists in the release's API answer (since June 2025), so the release job publishes no checksum file and every
release already has one. When the app's folder cannot be written, the app says so with the folder and the reason and
points to the release page, without downloading anything. Settings → General does not exist, so the setting has a group
of its own, Settings → Updates, which also has Check for Updates… (the user asked for a button to check at any time on
2026-12-08); a second one under About was removed in 2.9.0, as the user asked ("Why do we have two check for
updates in setting"). The notice is a row at the foot of the sidebar (the area of the
background jobs, `jobs.rs`), × on it is Later, and after an update the same row says "Updated to version X" until ×.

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

Settled while building (2026-12-09, built for 2.11.0 with the user's themes request "have mainstream and this theme
called ethical installed as default"): the layout file has a new key `style` ("standard", the default and never
written, so older files and vectors stay valid, or "mainstream"); choosing the style in Settings → Appearance →
Layout or Customize Layout… sets the bar at the bottom and switches to the Mainstream theme, which can be changed
afterwards, and going back to Standard keeps the theme and gives the sidebar back its width. The rail lists the pins
first (all of them, in the order pinned, the 2.10 pins of albums, artists and playlists, so `player.json` now keeps
the pins as one ordered list) and then the most played albums, artists and playlists, at most 20 covers in all; a
playlist's plays are the counted plays of its songs, since a play does not record where it was started from. The rail
also has Library and Search at its top (the top bar holds the search box and the jobs), and Quality Check and
Settings at its foot, so every page stays one click away; Customize Layout… is in a right-click on the rail. A
playlist's own cover is a square PNG in `playlist-covers/` beside `player.json`; Playlist Cover… (the playlist's menu,
a click on its cover) changes it in every layout. Full screen is true full screen (the window's title bar goes too),
reachable in every layout, and leaving the page (a link, a menu) or the system's full screen leaves it.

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

## 2.10 (asked for on 2026-12-09, after 2.9.0 was released)

### Pin to Top

The owner: "be able to pin song, album artist, composer etc so they stay in the top", and on the card that asked
where, "Top of their own page". A song, album, artist, album artist, genre, year, composer or playlist gets
**Pin to Top** in its menu (just above Colour Label) and then stays first on its own page (All Songs, Albums,
Artists, Album Artists, Genres, Years, Composers, Playlists) whatever the sort; **Unpin** puts it back.

Settled while building: pins are kept in `player.json` ("pins", {kind: [keys]}), keyed as colour labels are
(artist, album artist, genre and composer names in any letter case). Several pinned items keep the order they were
pinned in. A pinned card shows a pin on a dark badge at the top left of its cover (the colour label's dot keeps the
bottom left), and a pinned song a small pin before its title in every song list. Pins are not shown first on other
pages (an artist's albums, search results), because the owner chose "their own page". A song keeps its pin when its
file is renamed or moved through the app; a deleted song or playlist loses it.

### A For You playlist every month

The owner: "make a for you playlist for every month, add option to turn off", and on the card, "A new Monthly Mix,
kept": once a month the app makes a mix of up to 50 songs (favourites plus new picks, like the Daily Mix) and saves
it as an ordinary playlist "For You · <Month Year>"; past months stay; a setting turns it off.

Settled while building: the mix is drawn as the Daily Mix is, with 10 songs to rediscover, 10 new ones and the
favourites, at most four by an artist, in the month's own order. It is made on the first frame in a month when the
library is read and has at least five songs to choose from (else again after a play, a like or a library change),
named in the app's language at that moment ("For You · December 2026", "おすすめ · 2026年12月"), and the month is
kept in `player.json` ("monthly_mix"), so a playlist deleted by the user is not made again in the same month.
**Settings → Library → Make a For You playlist every month** (`monthly_mix`, on by default) turns it off; the
playlists already made stay.

## 2.11 (asked for on 2026-12-09, after 2.10.0 was released)

"let's create themes. have mainstream and this theme called ethical installed as default", "make theme called
ethical. explore should be the map. background image when in full screen should be similar to jacket color", and
"add theme called skin head. Also when making themes, make sure all functions are involved and accessible. No feature
should be excluded because of a certain theme." (2026-12-09, with screenshots of two well-known streaming apps as a
layout reference only; their names, logos, icons, colours and artwork are not copied.) Mainstream is item 16 above.
Each theme is a built-in colour theme and a layout style of the same name (Settings → Appearance → Layout → Style),
and every page, menu and action stays reachable in each.

### The Ethical layout and theme

Settled while building (2026-12-09): the theme "Ethical" is near-black with cool grey panels and a soft teal accent.
The layout keeps a sidebar, arranged in three sections: Music (Home, which is the Library page; Explore, which opens
the Song Map; For You; Moods; Recently Played; Your Stats), Collection (every other page of the library, Liked and
Disliked Songs, Recently Added and the tabs) and Playlists (each with its cover and number of songs, then New
Playlist…), with Quality Check and Settings at the foot; Customize Layout… still hides and orders the entries within
their sections. Home shows rows of For You's mixes, the albums played lately and the albums added lately, the Your
Stats banner, and then every Library entry under Your Collection. The playback bar goes to the bottom and keeps its
quality badge. In full screen the background is a gradient in the colour of the playing song's cover: the strongest
family of colours in the cover (a grey for a cover without colour), darkened for a dark theme or lightened for a
light one so the text stays readable.

### The Skin Head layout and theme

Settled while building (2026-12-09): the theme "Skin Head" is a warm near-black with a light coral accent (dark text
on it). The layout has no sidebar: a bar at the top holds the app's name, **Home** (the Library page), **Library**,
the search box (Ctrl/Cmd+F reaches it on pages without a search box of their own) and **More** (⋯), with the jobs
under way at its right. More lists every entry the sidebar would show, in the layout's order and under its headings
(the playlists in a submenu, Your Playlists), then Quality Check, Settings and Customize Layout…; what Customize
Layout… hides is left out, as in the sidebar. Library opens the tab shown last (Recents at first); the tabs are chips
above their pages: **Recents** (Recently Played), **Playlists**, **Artists**, **Albums** and **Songs** (All Songs,
with a **Sort** menu: Title, Artist, Album, Date added, Year, Time, Quality, and Descending). Every other page is in
More and on Home. Home is the Ethical Home (rows of mixes, the albums played lately and added lately, Your Stats,
Your Collection) with **See more** at the right of each row. Artists (and album artists) are round, with one cover
and their names centred, and each song of a list shows its album's cover before its title. The playback bar goes to
the bottom; full screen keeps the page's background.

### The themes' fonts

"Main stream should use the following font: ... the default sans-serif font for the platform ... Helvetica Neue,
Helvetica, Arial. Ethical should use Avenir Next Pro LT. Skin head should use amazon ember" (2026-12-09). Settled
while building: each built-in theme names its fonts, the first one installed is used, and only while Settings →
Appearance → Font is empty (a font chosen there wins). Mainstream: the platform's sans-serif (SF Pro on macOS, Segoe
UI on Windows, the desktop's sans-serif on Linux), Helvetica Neue, Helvetica, Arial. Ethical: Avenir Next LT Pro
(the font's real name), Avenir Next (macOS has it), then Mainstream's list. Skin Head: Amazon Ember, then Mainstream's
list. None of these fonts is bundled: Avenir Next is Linotype's, and Amazon Ember was designed for Amazon's exclusive
use, with no licence found that allows putting it into another app.

## 2.12 (asked for on 2026-12-09, after 2.11.1 was released)

### Choosing the lyrics

"Allow user to choose which lyric" (2026-12-09). Settled while building: LRCLIB often has several records for one
song (studio and live versions, edits, synced and plain lyrics), and the app picked one by itself. **Choose Lyrics…**
on the Lyrics tab of a song's Properties, and **Show all results** beside Search again in the Download synced lyrics
window, ask LRCLIB with the song's names and length (/api/get and /api/search, one request each) whatever lyrics the
song has, save nothing, and list every record (up to 20): the exact match first, marked "Exact match", then synced
before plain and by the nearest length. **Use these lyrics** beside one replaces the song's lyrics as Settings →
Lyrics saves them. Lyrics files are still never deleted.

### Switching themes

"Make it so you can choose themes, like if you imported themes you can easily swtich from one to another or go back to
default or the one you were using earlier" (2026-12-09). Settled while building: Settings → Appearance → Themes starts
with every theme (Match the system, the built-in ones, the user's own and those of the themes folder) as a tile in its
own colours, the one in use outlined; a click uses it at once. **Use the Default Theme** goes back to Match the system
(the settings' default), **Back to <theme>** to the theme used before the one in use, remembered in player.json
whichever way the theme was changed. "Have the three themes included as default": Mainstream, Ethical and Skin Head are
built in since 2.11.0.

### Playing on while the window is hidden

"if im tabbed out, song stops playing" (2026-12-09). Settled while building: the app's toolkit stops drawing a
minimised window (on a Mac also one covered by other windows) and the player did its work while drawing, so the song
playing ended and the next one never started. While the window is hidden the player still starts the next song,
counts the play history and scrobbles, answers the add-ons and the Windows taskbar's buttons.

### No "No lyrics found" under the cover

"no need to display no lyrics found" (2026-12-09, with a screenshot of Now Playing with the lyrics half closed).
Settled while building: under the cover of a song without lyrics Now Playing writes only "Looking for lyrics…" while
they are looked up, and nothing once LRCLIB had none; the lyrics half, which the Lyrics button opens, still says so
above Get lyrics, and so does the Lyrics tab of Properties.

## 2.13 (asked for on 2026-12-09, while 2.12.0 was being released)

### Music on the local network (issue #13 item 10)

"is it possbile for me to have the song on my windows pc but able to play on mac if we are on the same network?" and
"okay, start working on it for now" (2026-12-09), for issue #13 item 10: share the library with other devices, play on
network audio players, and control another copy of the player (as foobar2000 does), with UPnP / DLNA plus a paired
remote of our own, and no Chromecast or AirPlay. Built in three batches released together as 2.13.0: sharing the
library and playing another computer's, then network audio players, then the paired remote.

Settled while building (batch 1): Settings → Network → **Share my library on the local network** (off by default)
makes the app a UPnP / DLNA media server named "<computer> (Universal Music Player)", or **Name other devices show**;
other copies of the app and DLNA players find it by themselves, and Settings → Network shows the address to type where
the network blocks that. The **Network** entry (Library page and sidebar, after Folders) lists the music found on the
network, with **Look Again** and **Add a computer by its address** (remembered; **Forget** removes one that does not
answer). A copy of this app offers All Songs, Albums, Artists, Genres and Playlists, another server its own folders,
each a song list with Play, Shuffle and the search box. Its songs play here with the equalizer, the DSP chain and
gapless playback and can be sought; they are fetched while they play and never copied, added to the library, liked,
disliked, counted in the history or scrobbled, and their menu has Play Next and Add to Queue. Only local addresses are
answered and asked, songs are offered by a code instead of their paths, and nothing is changed on either computer.

Settled while building (batch 2): the **Play On** button in the playback bar (beside the volume, and in the
full-screen player) lists This Computer and the network players found (UPnP / DLNA MediaRenderer devices: network
speakers, AV receivers, TVs, streamers), with Look Again. A player chosen plays the song from where it was, and the
queue goes on there: play, pause, seeking, Next, Previous and the volume control it, and the LCD follows its
position. It fetches the songs from a server the app opens only for them (by a code, nothing to browse); a format it
does not take is turned into FLAC, WAV or MP3 first. The equalizer, the DSP chain and ReplayGain are not applied
there, and songs are not gapless. This Computer brings the music back; a player that stops answering is given up with
a sentence. The choice lasts while the app runs.

Settled while building (batch 3): the paired remote. Settings → Network → **Let paired computers control this
player** (off by default) lets another copy of the app control this one; **Pair a Computer…** shows a six-digit code
for ten minutes, which pairs one computer once and stops working after five wrong tries, and **Paired computers**
lists the computers paired, each with **Remove**, which ends its pairing at once. The other copy's Network page lists
the players to control (found on the network, or by the address of a computer added there) and those paired before;
a player's page asks once for its code, then shows what plays there with the cover and the position (drag to seek),
Previous, Play / Pause, Next, the volume (not with bit-perfect playback there), its Up Next (a click plays a song now,
Remove takes one out) and a search of its library with Play, Play Next and Add to Queue for songs and Play and Add
to Queue for albums; **Forget This Player** forgets it on this side. The songs play on the controlled computer from
its library with its own settings. Only the local network is answered, every request carries the pairing's key (the
controlled computer keeps only its SHA-256), and songs travel as codes, never paths. Not built: control from a phone
(issue #13 item 26), and a remote that browses the other computer's library page by page (its search finds songs and
albums).

## 2.14 (built on 2026-12-09 while 2.13.0 was being released)

### The equalizer by output device (issue #13 item 7)

Issue #13 item 7: an equalizer chosen automatically by the output device or kind of device. The user's rules of
2026-12-08: each device has a fixed paired preset (its default EQ); an EQ picked by hand lasts only for that session
and never changes the pairing, so the next launch of the app (or a change of output device) goes back to the paired
preset. 2026-12-09: "Device EQ should win" (over a song's own equalizer, which the 2026-12-08 rules let win), then
"Add option to choose which overrides it".

Settled while building: the Equalizer window names the output device in use (Settings → Playback → Output device, or
the system's default, asked every few seconds while it matters) and pairs it, or every device of its kind, with Off,
a built-in preset or one of the user's own. The kinds are Headphones, HDMI and TV outputs, USB audio devices and
Speakers, read from words in the device's name; a device's own pairing beats its kind's. A device without a pairing
plays with the equalizer the user set, which is the one kept in player.json (a change by hand while a pairing is in use
is never saved). **Other paired devices** lists the rest with **Remove**. Settings → Playback → **When a song has its
own equalizer** chooses between **The device's paired preset** (the default, as the user asked) and **The song's own
equalizer**; songs without one always play with the paired preset. While a network player plays (2.13), the pairing
of the device before stays. Released as 2.14.0.

## 2.15 (built on 2026-12-09 while 2.14.0 was being released)

### The fidelity score and the DSP score (issue #13 item 14)

Issue #13 item 14: a fidelity score and a DSP score, both shown in Playback info. The user's choices of 2026-12-09:
the DSP score is measured with a test sound rather than estimated from the settings ("Measure with a test sound"),
then "Whatever makes it accurate". The fidelity weights were told to the user before building (no objection): a lossy
or fake source −15, the system mixer (shared mode) −10, resampling −10, fewer bits at the device −10, rounding changed
samples −2, the volume below 100 % −3, ReplayGain −3, and the equalizer, the DSP chain and VST plugins −10 each.

Settled while building: add-ons that process the sound (2.7) and a mixdown of more than two channels cost 10 points
each too. 100 is Bit-perfect, 80 or more High quality, 50 or more Changed, below that Heavily changed. The DSP score
runs 12 seconds of pink noise (the two channels independent, at −20 dBFS) through the equalizer heard, the DSP chain in
FFmpeg and fresh copies of the VST plugins, in a thread and never into the song's own path, so nothing is heard; it
finds the latency, then compares the result with the original by third-octave band from 25 Hz (the tone change is the
spread of the bands, the level change their mean) and measures what is left as a difference level, which shows
compression, echo, stereo changes and distortion. Points: 4 per dB of tone change from 0.5 dB (at most 50), 1 per dB
of level change from 0.5 dB (at most 10), the difference level above −30 dB (at most 30); Untouched at 100, Slight
from 90, Moderate from 60, Heavy below. Add-ons run only in the song's path and cannot be measured without being heard,
so the DSP score names them and takes 10 points. Both rows say that nothing is scored while a network player (2.13)
plays. Released as 2.15.0.

## 2.16 (built on 2026-12-09/10 while 2.15.0 was being released)

### Another computer's library used as this computer's own

Asked on 2026-12-09 after the user tried 2.13.0's shared library between a Windows PC and a Mac: "when user connects,
it should be where when you click the tabs or anything inside the app (in this case macbook), I should have entrie
access like I would in the windows pc", "so seamless useage and add button to disconnect". On the card the user chose
"Only the PC's library": while connected, the Mac's pages, playlists and likes are the PC's own, changes are saved on
the PC, pairing is needed, and Disconnect brings back the Mac's own library.

Settled while building: the connection goes through the paired remote (2.13 batch 3), which now runs while the library
is shared even when the player is not controlled; its new requests offer the library by code (never paths) and take
the changes. Shared: the songs (streamed from the PC's media server as before), likes, dislikes, playlists and the play
history (plays heard on the Mac are added to the PC's). Not shared, and so changed only on the PC: tags, lyrics,
covers, files, pins, colour labels and moods (their menu entries say so). The Mac asks every 5 seconds whether the
library changed. player.json keeps the Mac's own data while connected, and the connection is made again at the next
start. A bar above the page in every layout names the PC and has Disconnect (Cancel while connecting; Try Again and
Use This Computer's Library when the PC cannot be reached).

## 2.17 (built on 2026-12-10 while 2.16.0 was being released)

### The system's media controls (for Pano Scrobbler)

Asked on 2026-12-09/10: the user pointed at Pano Scrobbler ("I think this will allow to scrobble without needing API
key", "If that's the case replace it with our current Scrobbling"). Last.fm now needs a paid Pro subscription to make
API keys, so the user decided on 2026-12-10: "current scrobble + what you're proposing", that is, keep the app's own
scrobbling unchanged and tell the operating system what plays, which Pano Scrobbler reads on Windows (SMTC) and Linux
(MPRIS); it has no macOS version. The Last.fm website is never automated.

Settled while building: Windows' System Media Transport Controls, macOS's Now Playing and Linux's MPRIS are told the
title, artist, album, length, cover (the playback bar's cover file), playing / paused / stopped and the position (on
a seek and every 5 seconds while playing). Their Play, Pause, Next, Previous, seek and volume buttons, and the media
keys, control the player; Stop pauses; the system cannot quit the app. Always on (as in other players), with
`REALHIRES_NO_MEDIA_CONTROLS` to turn it off. Released as 2.17.0.

## 2.18 (built on 2026-12-10 while 2.16.0 and 2.17.0 were being released)

### The ReplayGain scanner (issue #13 item 5)

Item 5 ("Full ReplayGain support"; spec "### 5. Full ReplayGain" above): a scanner that writes track and album gain
and peak into the files, removes them, and shows what it found, through the tag writers of 2.0. Built during
downtime under the user's standing rule; nothing beyond the item was added.

Settled while building: **ReplayGain Scan…** is in the menus of a song, an album, an artist, genre or other group
and a selection of songs, and Settings → Playback has **ReplayGain Scan of the Whole Library…**; while another
computer's library is in use (2.16) it is refused, like every other change to files. The window measures the songs at
once (up to four at a time) with 2.5's meter (FFmpeg's EBU R128 with the true peak), using what the library already
measured for unchanged songs and keeping what it measures. It lists each song's loudness, track gain and peak, album
gain and peak, and a status. **Album gain** is "The albums by their tags" (the library's albums; a song without an
album name gets no album gain) or "All these songs as one album", worked out again at once when changed. A song that
could not be measured, or is silent, gets nothing written and is left out of its album. **Write to Files** writes
`REPLAYGAIN_TRACK_GAIN` ("-6.48 dB", towards −18 LUFS as the player's own measurement), `REPLAYGAIN_TRACK_PEAK`
("0.988553", the true peak), `REPLAYGAIN_ALBUM_GAIN` and `REPLAYGAIN_ALBUM_PEAK`; Opus files get `R128_TRACK_GAIN` and
`R128_ALBUM_GAIN` instead (RFC 7845) and lose any `REPLAYGAIN_*` tags, which the player would prefer. Every other
ReplayGain tag (`REPLAYGAIN_REFERENCE_LOUDNESS`, stale R128 tags) is removed. **Remove ReplayGain Tags** removes them
all. FLAC, Ogg Vorbis, Opus, MP3 (ID3v2 TXXX), WAV (an ID3v2 tag in an "id3 " chunk) and MP4/M4A (iTunes freeform
items) are written directly, because FFmpeg's copy drops unknown tags in MP4 and WAV; AIFF, WavPack, Matroska, CAF,
TTA and the rest through FFmpeg's stream copy. Every file is written to a copy first, and the copy replaces it only
when its tags read back as the gains written (and an MP4 decodes to the same samples); otherwise the row gives the
reason and the file stays as it was (Wave64, for one, whose tags FFmpeg does not keep). The window cannot be closed
while it writes; afterwards the library reads the songs again. Released as 2.18.0.

## 2.19 (built on 2026-12-10 while 2.17.0 and 2.18.0 were being released)

### The converter (issue #13 item 4)

Item 4 ("every encoder"): converting songs with FFmpeg's own encoders and with any command-line encoder through a
command template, as foobar2000's converter does. Built during downtime under the user's standing rule; CD ripping
was not part of this release.

Settled while building: **Convert…** is in the menus of a song, an album, an artist, genre or other group and a
selection of songs (after ReplayGain Scan…); while another computer's library is in use (2.16) it is refused, and
another computer's songs are left out. **Format** lists FFmpeg's FLAC (level 8), ALAC (M4A), WAV, AIFF, WavPack, MP3
(LAME V0 and 320 kbps), AAC 256 kbps (M4A, through Apple's AudioToolbox where FFmpeg has it), Opus 160 kbps and Ogg
Vorbis (quality 6), each only when the app's FFmpeg has its encoder, then the user's command-line encoders. **Add
Command-Line Encoder…** takes a name, the program file, the parameters (`%d` the new file, required; `%s` the song as a
temporary WAV file, else the WAV goes to the encoder's standard input), the extension and the bit depth it is given
(16, 24 or 32-bit float), with ready-made templates for LAME, qaac (AAC and ALAC), opusenc, flac and oggenc; **Edit…**
and **Remove** change it; a name already in the list is refused. Lossless formats keep the song's sample rate and bit
depth (lossy and floating-point songs become 24-bit; WAV, AIFF and WavPack keep floats). The new file gets the song's
tags (written by the app where the encoder did not carry them) and its own embedded picture (a folder image stays in
its folder). Files go into a "Converted" folder beside the first song, or a folder chosen with **Choose…** (kept;
**Beside the Songs** goes back). Each file is written under a temporary name and renamed when complete; a name that is
taken gets " (2)", nothing is overwritten and the songs are never changed. Up to eight songs are converted at a time;
**Stop** leaves the songs not yet started; the window cannot be closed while it converts; afterwards **Show Folder**
opens the destination and the library is read again (so files converted into a library folder join it). The
command-line encoders, the format and a chosen folder are kept in player.json. Released as 2.19.0.

## 2.20 (built on 2026-12-10 while 2.18.0 and 2.19.0 were being released)

### Easy customisation (issue #13 item 17)

Item 17: a Customize section in Settings → Appearance for the font and its size, the colours of the left panel, page,
playback bar, accent and text with an RGB colour picker, and the panels' positions, saved as a "My colours" theme and in
the layout. Built during downtime under the user's standing rule; nothing beyond the item was added.

Settled while building: the font stays the Font setting and its size is the new **Text size (%)** setting (80 to 130,
100 by default), both on Settings → Appearance above the section (which follows the Layout section); the size zooms the whole app, so the controls
grow with the text and nothing is cut off. **Customize** holds the colours of the sidebar, the page, the playback bar,
the accent and the text (egui's RGB colour picker) and the panels: the sidebar on the left or right, the playback bar
at the top or bottom, Now Playing's cover on the left or right (the same values as the Layout section's menus) and the
sidebar's width (a slider, kept when let go). A colour changed there changes the user's own theme in use; while a
built-in theme, a theme file or "Match the system" is in use, a copy of the theme in use called "My colours" ("My
colours 2", … when the name is taken) is made, chosen and changed, so the original stays as it was and the theme editor
below can still set every other colour. The panels' places are kept in the layout (player.json), so theme and layout
files keep their deeper customisation. The section is on the Settings page, which every theme and layout reaches.
Released as 2.20.0.

## 2.21 (built on 2026-12-10 while 2.19.0 was being checked)

### Listening streaks (issue #13 item 19)

Item 19: a small flame emoji at the top right of list rows, cover art, album jackets and artist tiles, with the streak
days marked on a calendar; a setting hides the streak markers everywhere. Built during downtime under the user's
standing rule; nothing beyond the item was added.

Settled while building: a song, an album or an artist has a streak when it was played on **3 or more days in a row**, the
last of them today or yesterday (today may still come), counting only plays that count as plays (30 seconds, or half of a
shorter song) on the computer's calendar; an album's or artist's days are the days any of its songs was played. The
flame 🔥 (Noto Emoji's, in orange, the same on every system) sits right after a song's title at the top of its row in
every song list, at the top right of an album's cover, an artist's or album artist's tile (on the edge of a round tile
in the Skin Head layout) and Now Playing's cover for the playing song, and the number of days shows on hover ("Played on
5 days in a row"). Genres, years and composers get none, as the item names artists only. Your Stats' calendar marks
every day of a listening streak (3 or more days in a row with music, past streaks too) with a small flame at the top
right of the day, counting the days with music as its "Longest streak" card does. **Settings → Appearance → Show
listening streaks** (on by default) hides every flame. Released as 2.21.0.

## 2.22 (built on 2026-12-10)

### Yearly recap (issue #13 item 20)

Item 20: Yearly recap (Wrapped-style): a new recap released as a pop-up on December 2nd, past years kept to look back
at, each recap downloadable as an image, showing listening streaks, top songs, albums, genres and artists, total
listening minutes and similar highlights; the user can customise the image's look (such as its colours) and choose which
sections appear, but cannot change the rankings or numbers. Built after the user's "Start working on features that
won't cause trouble due to overlap in code" (2026-12-10); nothing beyond the item was added.

Settled while building: a year's recap counts the plays from 1 January to the start of 2 December on the computer's
calendar, and is made on the first start (or hour) from 2 December on; the recaps of earlier years with plays are made
at the same time, and only the newest pops up. Its sections, in order: **Minutes listened** (with the number of plays),
**Longest listening streak** (the longest run of days with music, with its first and last day, as Your Stats' "Longest
streak" counts it), **Top songs**, **Top artists**, **Top albums** and **Top genres** (5 each, by plays, then minutes,
only what was played) and **Highlights** (days with music, songs played by how many artists, the biggest day and the top
month with their minutes). The recap is kept in `recaps.json` beside `player.json`, so its numbers and rankings never
change afterwards, clearing the history included; only its look (background, text and accent colours; Reset Colours) and
which sections it shows can be changed. The window shows it as a 9:16 card (a phone story's shape) beside its settings;
**Save as Image…** saves the card as a PNG picture at the screen's pixel density. **Yearly Recap…** at the top of Your
Stats opens the newest again, with the year to pick beside the card when there are several; before the first recap it
is greyed out and says when it comes. No recap is made while another computer's library is in use. Released as 2.22.0.

## 2.23 (built on 2026-12-10)

### Shuffle that stays in one mood (issue #13 item 25)

Item 25 (the user's ask of 2026-12-09, "todo shuffle same mood", decided 2026-12-10): if the song the order starts from
has one mood, the existing Mood option stays as it is. If it has two or more moods, the shuffle menu shows a separate
option for each of them, and the option picked keeps playing songs of that mood only. A song counts for every mood it is
tagged with, and a song with no mood yet keeps nothing out, as the Mood option of 1ar does. Built after the user's "Start
working on features that won't cause trouble due to overlap in code" (2026-12-10).

Settled while building: "the shuffle menu" is the shuffle button's menu (the playback bar's and the full-screen
player's), and "the song the order starts from" is the queue's current song, from which shuffle builds the order again
whenever an option changes. When it has two or more moods (as shown, the analysis's and the user's own), the menu lists
**Keep to one mood** after the shuffle modes, with **Only {mood}** for each; the one picked keeps the songs to come to
songs in that mood (any of their moods), whether or not the Mood option is ticked, and a click on it again goes back. It
belongs to the list playing: it goes on through the next songs (and stays listed, ticked, even while a song with fewer
moods plays, so it can be turned off), and playing another list or turning shuffle off clears it. While shuffle is off
the entries are greyed out. Not kept in `player.json`. Released as 2.23.0.

## 2.24 (built on 2026-12-10)

### Profiles over one library (issue #13 item 8)

Item 8 ("Profiles like netflix accounts", "Same library"; spec "### 8. Profiles" above) with the user's rule of
2026-12-07 that profiles must be something to opt in to or out of. Built after the user's "Okay, work on that first"
(2026-12-10), before the rest of item 3.

Settled while building: profiles are off until **Settings → Profiles → Use profiles** (a group of its own after
Add-ons) turns them on; the data there is then becomes the first profile, named after the computer's account (Rename…
changes it), and its files stay where they were (`player.json`, `recaps.json`, `scrobbling.json`, the playlist covers,
and the plays without a profile in `library.sqlite`), so turning profiles off, or an older version, finds them unchanged.
Every other profile keeps those files in `profiles/<id>` beside `player.json`, and its plays in `library.sqlite` with its
id (`plays.profile`). Each profile has its own likes and dislikes, playlists, play history (with Your Stats, For You and
its monthly playlists, streaks and yearly recaps), colour labels, pins, mood choices, columns, layout, volume and the
song it was playing, equalizer with its presets, songs' own and devices' equalizers, DSP chain and VST plugins, and
listening services; and its own personal settings: the Appearance group (language, font, text size, streaks, library
layout, theme), scrobbling's two switches, the monthly For You playlist, play locations and which equalizer wins. A new
profile starts with the personal settings of the profile in use and nothing else. Shared: the library and its folders,
the Quality Check results, moods and loudness, the genre map, themes, tabs, components and add-ons installed, the other
settings, and the parts of `player.json` that belong to the computer (the network's places and paired players, the
library of another computer in use, the converter's encoders). A library folder's own data (2.8) is the first profile's;
while another profile is in use, it is neither written nor merged.

While profiles are on, **Who's Listening?** asks at every start (the profiles' pictures: a circle of the profile's
colour with its initial, the profile in use ringed, then **Add Profile** and **Manage Profiles**); the window's X or Esc
keeps the profile used last. Settings → Profiles lists the profiles with **Use**, **Rename…** and **Delete…**, and has
**Add Profile…** and **Switch Profile…** (which asks again); at most 12 profiles, names unique in any letter case. The first
profile and the one in use cannot be deleted; deleting a profile deletes its folder and plays after a question. Choosing
another profile starts the player again for it, as quitting and starting the app would (the song stops, the profile's own
last song waits where it was, the Quality Check page starts empty); it waits while songs are being written (renaming,
deleting, converting, writing ReplayGain tags). Turning profiles off goes back to the first profile and keeps the others.
Released as 2.24.0.

## 2.25 (built on 2026-12-10)

### Every missed version on the update page (issue #13 item 29)

The user asked (2026-12-10): when the app is old and several updates came out, the update page showed only the newest; it
should show which updates were missed, and the user should choose the version to update to. The check now reads GitHub's
list of releases (the 50 newest, which reach back past 2.8.0, the first version that could update itself; drafts and
pre-releases left out) instead of only the latest. With one newer version nothing changes. With several, the notice at
the foot of the sidebar says "3 updates are out", and the Updates window lists every missed version, newest first and
chosen at first ("2.27.0 (newest)"); under the list, What's new shows each version the choice brings (the chosen one and
every missed one before it, each under "Version X"). **Update to X** installs the chosen version as Update now did, and
**Skip these versions** skips up to the newest, so the start says nothing until a newer one comes out. Settled while
building: a version older than the running one is never offered (no downgrades), and Release page opens the chosen
version's page.

### Japanese text on the same line as Latin text (the user's report of 2026-12-10)

The user's yearly recap showed "1. 雲と幽霊 · ヨルシカ" with the kanji slightly above the "1.". The cause was egui's way of
mixing fonts: a character from a fallback font (the Japanese font comes after Inter or SF Pro) was centred on the line by
the two fonts' line heights instead of sitting on the first font's baseline, so a Japanese font with a taller line drew
higher. Every family now gets the Japanese font moved onto its own baseline, which fixes the whole app (the recap's
picture is a picture of the window). Released as 2.25.0 together with the item above, as the user asked.

## 2.26 (built on 2026-12-10)

### CD ripping (issue #13 item 3)

The user asked (2026-12-10, "You can just start working on the CD related stuff") to start on the CD items: ripping
first, then burning (item 3b). **Rip an Audio CD…** on Settings → Library opens the Rip Audio CD window: the computer's
CD and DVD drives (Look Again), Read Disc, the disc's tracks and length, its names from MusicBrainz by its disc id (a
choice of releases, or "None of these (type the names)"), the album's fields and each track's title and artist (all
editable), a tick for each track, Format (the converter's formats; FLAC first), Destination (the first library folder, or
one chosen and remembered), the drive's read offset (from AccurateRip's list of drives, or the user's own, remembered per
drive), the cover from the Cover Art Archive, and Rip, Stop and Show Folder. Each track is read with the read offset,
read again on errors (unreadable sectors become silence and are counted), encoded with the chosen format, tagged, and
checked against AccurateRip (v1 and v2 checksums): "Accurate (n)", "Not accurate" or "Ripped; not in AccurateRip".
Files go to `Album artist/Album/01 Title.ext` ("1-01" on a set). Settled while building: only the disc's ids go to
MusicBrainz and AccurateRip; DriveOffsets.bin is kept for 30 days; a disc swapped after reading is refused; the ripper is
off while another computer's library is in use; the rip folder and read offsets are shared by every profile; macOS reads
the tracks through the `.aiff` files the system shows on the disc's volume. Nothing could be tested with a real drive
(none here or in CI): a simulated disc and fake servers stand in for them.

## 2.27 (built on 2026-12-10)

### CD burning (issue #13 item 3b)

Item 3b, after ripping (the user's order of 2026-12-10: the CD items, then the phone features): burn audio CDs from songs
in the library. **Burn to CD…** in the menus of a song, an album, a group (artist, genre…), a playlist and a selection
opens the Burn Audio CD window with those songs (another computer's songs are left out): the drives that can write CDs
(Look Again), a line saying what is in the chosen drive, the songs in order (Move up, Move down, Remove on the selected
row), their length against what the disc holds, Gaps ("2 seconds between songs" or "No gaps (for live albums and
mixes)"), a note that the songs are written as they are, and Burn, Stop and Close. Settled while building: each song is
made CD audio by FFmpeg (44.1 kHz, 16-bit stereo, soxr where the FFmpeg has it; triangular dither only where bits are
lost, so CD-quality songs stay bit-exact) in a temporary folder that is removed afterwards; tracks are whole sectors,
at least 4 seconds, at most 99; without gaps a song's last part sector runs on into the next track, so the stream is
unbroken. The disc is looked at before anything is prepared; Stop works only while preparing, since stopping a burn would
lose the disc, and the window cannot be closed meanwhile. Writers: Windows IMAPI2 (track-at-once for 2-second gaps, a
disc-at-once raw image without them), macOS `drutil burn -audio` (2-second gaps only, so "No gaps" is greyed out there),
Linux wodim, cdrecord or cdrskin in disc-at-once mode (the 2-second gaps written as silence at the end of each track,
`defpregap=0` without gaps). Nothing could be tested with a real drive: a simulated drive (the ripper's
`REALHIRES_CD_SIM`, with `blank.txt` for a blank disc) and a fake wodim stand in.

## 2.28 (built on 2026-12-10 and 2026-12-11)

The user's asks of 2026-12-10 after 2.27, shipped together as 2.28.0 before the phone features.

### Settings in fewer tabs, Profiles first

"Scanning, detection, fixing, lyrics should fall under same tab", and Profiles at the top of Settings. The tabs are now
Profiles, Library, Playback, Appearance, Scrobbling, Network, Scanning and Lyrics, Saved results, Display, Updates and
Add-ons (`pages::SETTINGS_TABS`; `settings_tab_of()` finds the tab of a group). Settled while building: a unit test
keeps every group of settings.json on exactly one tab.

### Instrumental, audiobooks and their automatic playlists

"Mark as Instrumental" on a song already marked takes the mark off (a toggle), also for an album or several chosen songs
whose songs are all marked, and the menu of several chosen songs has it too (the user's report: it could not be applied
to a selection). Songs can be labelled as audiobooks (Add to Audiobooks / Remove from Audiobooks in the menus of a song
and of a selection); audiobooks leave All Songs, the For You mixes and the month's playlist, the Moods pages and
whole-library shuffle (the user's card choice "Also keep them out of mixes") and get their own Audiobooks page (the
Library heading, after Moods; the Mainstream chips' Audiobook). The automatic playlists the user asked for update
themselves as marks change: "Instrumental" (every song marked instrumental) is a page under Playlists, and "Audiobooks"
is that Audiobooks page. Settled while building: a song is an audiobook by its
genre (Audiobook, Spoken Word) or an `.m4b` file unless the user took it out, or when the user added it; only choices
that differ from that are kept, in player.json's "audiobooks" (for every profile). Instrumental sits after Disliked
under Playlists; the marks are read in a thread once the page or its count is wanted.

### Smaller asks and fixes

- "Rename Album…" left the album menu (Album Properties renames, merges with an album of the new name, and the album
  page follows the new name, as after Acquire Metadata; the Albums page's Select → Rename… stays).
- Loudness measuring stood still at "109 of 7,007 songs" on Windows with nothing in the log: each song now has a time
  limit (a minute plus a quarter of its length, 30 minutes when unknown; tags 30 seconds), after which FFmpeg is ended
  and the song skipped, and the log says when measuring starts and ends and names each song that failed or was skipped.
- "Clean Bandit feat. Kandaka Moore, Nikki Cislyn": the featured artists after "feat." are cut at ", " and " & " even
  when none of them has a song of its own; well-known names, the never-split list and another song's whole field stay
  whole.
- The never-split lists (artists, genres) are a list box of a fixed height: click a name, Remove (or Delete) takes it
  out; rows no longer grow upwards.
- "Changing EQ doesn't change Fidelity score", "accurate as possible both fidelity and DSP": once the DSP score has
  measured them, the equalizer, the DSP chain and the VST plugins together take off the DSP score's points scaled from
  90 to 30 (at least 1 when the sound changes measurably), instead of 10 each; 10 each while measuring or when they
  cannot be measured, and add-ons always 10. "Improve on playback info UI": the window opens with the song (cover,
  names, format), the signal path as tiles (stages that change the sound in the accent colour) and the two scores as
  cards; Copy copies the same text as before.

### Profile pictures, each profile's stats and the profile button

A profile picks a picture of its own or one of a set of premade pictures; without either, the first letter of its name
as before (the user's card choice "Yes, a picture per profile"). The premade pictures must be the app's own: twelve
drawn by the app from circles, bars and lines in white on the profile's colour (Record, Musical Notes, Headphones,
Equalizer, Sound Wave, Cassette, Star, Crescent Moon, Sunshine, Speaker, Heart, Planet). A picture of one's own is made
square (256 px PNG by FFmpeg) and kept in `profile-pictures/<id>.png` beside profiles.json. With several profiles, each
profile's stats are on Settings → Profiles (plays and minutes under the name, Stats… opens Profile Stats with plays,
minutes, liked songs, playlists and Your Stats' cards over its own plays). The profile button opens stats and changing
user: its menu has Your Stats, Switch Profile…, Change Picture… and Manage Profiles (Use Profiles… while profiles are
off).

### Theme layouts that match the user's screenshots (layout ideas only, original designs)

"If user clicks on theme's everything should match, not just colour, placement of each UI": a click on the Mainstream,
Ethical or Skin Head tile brings that layout style; any other built-in theme or Match the system brings back Standard;
own and imported themes keep the layout (`layout::theme_style()`). Mainstream: the profile button at the top right,
Home and the search box in the middle of the top bar (Search left the rail), and Now Playing as a panel at the right
of the page (cover, names, Like, a lyrics card, the next song, Playback info; hidden and shown by the bar's Now Playing
View button for the session; only while the window is at least 900 pixels wide), with the rail of covers on the left
as before. Ethical: the profile button at the top left of the sidebar. Skin Head: the profile button at the top right,
next to the search box. Every function stays reachable in every theme; the Standard layout reaches the profile
functions from Settings → Profiles and Your Stats. Settled while building: the Ethical sidebar's top row cuts the app's
name to the sidebar's width, since a row wider than the kept width made the panel grow and shrink in turns.

## 2.29 (built on 2026-12-11)

Issue #13 item 26, the phone remote, after the CD work and 2.28 (the user's order of 2026-12-10). The user was asked on
a card whether the remote should first work in a phone's browser or only inside the Android app (item 9); the
recommended "Phone's browser first" was built while the card waited, since it reaches every phone with nothing to
install and the Android app can reuse it.

### The remote page

The controlled player's server (2.13, port 52101, only answering the local network) also serves a page for a phone's
browser at its address (`http://<address>/`). Settings → Network shows that address with Copy while "Let paired
computers control this player" is on. The page pairs with the six-digit code of Pair a Computer… (the phone is named
iPhone, iPad, Android phone or Phone), keeps its key in the browser, and then shows: the song playing with cover,
artist and album, the position (drag to seek), Previous, Play/Pause, Next, the volume (greyed with a note when the
player's volume is fixed), Up Next (tap to play now, × to remove, "And {n} more") and Search (albums: tap to play, Add to
Queue; songs: tap to play, Play Next, Add to Queue). Forget This Player forgets the key in that browser; a key the player
no longer knows brings the pairing form back. Settled while building: the page is one file built into the app (no
outside fonts, scripts or images), puts every text in through `textContent`, and is served with a strict
Content-Security-Policy; it is in the app's language, and follows a change of language at its next load.

A fix found on CI went into the same release: on macOS a program started by one thread could keep a pipe that another thread had just made (Rust marks it close-on-exec only after making it there), so whoever read that pipe waited for the wrong program. Programs started through `probe::command()` now get only standard input, output and errors on macOS, and `probe::output_within()` no longer waits for a pipe's end once its program has ended.

## 2.30 (being built on 2026-12-11; not released)

Issue #13 item 9: "An Android version (APK) of the Rust app, with a full touch-friendly design", after the phone remote (the user's order of 2026-12-10). Settled while building (my choices, not asked): the app is the desktop app's own code, started by Android's NativeActivity (no Java code), so every function stays the same; FFmpeg is built for Android from its source and bundled; the APK is built only on GitHub (the user chose not to allow dl.google.com in cloud sessions), signed with the key in the repository's secrets or a throwaway key, and is a preview artifact of each build until it has been tried on a phone.

The touch design is a layout of its own for windows narrower than 600 points: a top bar with Back and Search, the page, the song playing above four buttons (For You, Library, Search, More; More shows the theme's whole sidebar, so every page stays reachable, as the rule of 2026-12-09 asks), song rows a finger can hit with a ⋮ button for the song's menu (holding a row opens it too), a full-screen player made for a phone, and Settings as a list of tabs whose tab opens over the whole width with each setting's control under its name. Android's Back closes More, a Settings tab, the full-screen player or goes back a page. Folders are chosen in the app's own Choose a Folder window (the phone's storage and memory cards, Up, Use This Folder), and a card asks for "All files access" until it is given, since the app reads and writes the songs where they are. Files to import are chosen in the same window, which then lists the folder's files of the right kind (a tap takes one) and has no Use This Folder; VST plugins and encoder programs cannot be chosen, since they are made for computers (the app says so). Known limits of the preview: typing that needs the keyboard's composition (Japanese) may not work with NativeActivity, and playback while another app is in front is not kept going. Exports are saved in the phone's Download folder under the proposed name, never over a file already there.

## 2.32 (built on 2026-12-13)

The user's asks of 2026-12-13, sent while the Android version was being built: "Album page should be like this but no
description for now. Make the artist page the same but the picture should be the latest album photo for now" (with a
phone screenshot of another app's album page: the cover over a background in its colour, centred title, artist, a line
with genre, year and format, Shuffle, Play and an add button, a description with MORE, numbered tracks), then "If
possible use Wikipedia API or music brain to have artist photo, implement that to desktop as well. In fact, also use
Wikipedia API or musicbrainz to include consise info regarding album if possible", and (23:28 UTC, while the pull
request was in CI) "Add concise description for artist as well please" and (23:35 UTC) "Allow user to choose artist
photo". The screenshot was taken as an idea
for the layout only; the pages keep the app's own design.

### Album pages

The header stands on a background in the cover's colour that fades into the page. The line under the artist says the
genre, the year, the quality most of the album's songs have (such as Hi-Res Lossless) and the songs and minutes. Under
the buttons is the album's description: the opening paragraph of its Wikipedia article (at most about 600 characters,
cut at the end of a sentence), three lines of it with "…", Read more (Show less) and a Wikipedia link to the article.
An album that MusicBrainz or Wikipedia does not know shows no description, as before.

### Artist pages

The Artists and Album Artists pages of one artist show a round picture beside the name, the "Artist · N albums, M
songs" line, Play and Shuffle, the artist's description under them (the opening of the artist's Wikipedia article, as
the album's: three lines, Read more, the Wikipedia link), on the picture's colour, and then the artist's albums. The picture is the artist's photo
from Wikimedia Commons (Wikidata's image of the artist found through MusicBrainz), with its photographer and licence in
the hover text and its Commons page on a click; without one it is the cover of the artist's latest album (the highest
year), which opens that album. A photo of the user's own comes first: Choose Photo… in the picture's right-click menu
and in the page's "…" menu (which also has the artist's Rename and Merge into…) takes a JPEG or PNG, made square as
the looked-up photos; Use the Automatic Photo goes back. It is kept by the artist's name (whatever the app's language)
in `artist-photos`, and shown also while the lookups are off. Genres, years and composers keep their pages.

### Settled while building

Only the album's or artist's name is sent, to MusicBrainz (through the one-per-second gate the other lookups share),
then only Wikidata ids, article titles and file names to Wikimedia, one request at a time, with the app's User-Agent and
Retry-After honoured. A page is looked up when it is first shown (since 2.33 also in the background, see "2.33");
answers are kept in `library.sqlite` (photos in
`artist-photos`), so it works offline afterwards, and an album or artist with nothing found is asked again after 30
days. In Japanese the Japanese article is used when there is one. The switch Settings → Library → "Artist and album
information from the internet" is on by default (the user asked for the feature); off, nothing is sent, artist pages
show the latest album's cover and neither page a description. Credits for Wikipedia, Wikidata and Wikimedia
Commons are in the README's Acknowledgements only (the user's rule of 2026-12-10), and each description and photo shows
where it comes from.

## 2.33 (built on 2026-12-14)

The user asked, about the 2.32 setting's "Only an album's or an artist's name is sent, one request at a time, when its
page is first shown": "Can't do it in pararell when scanning library?". The answer: not in parallel (MusicBrainz allows
about one request a second, and Wikimedia asks for one at a time), but in the background while and after the library
is read, so that pages already have their photo and description; the user answered "Yes please".

After each library update (the one at start, an update after files changed, Refresh, Update the library now), when the
setting is on, every artist, album artist and album of the library is queued behind the pages' own lookups: the ones
the store knows are passed over without a request, the others are looked up in turn, one request at a time, and kept,
exactly as a page would (the same keys and album titles). A page opened meanwhile is looked up first. The run draws
nothing and loads no photo; it shows as a row of the background jobs area, "Getting artist photos and album
information: 12 of 340", with a thin bar and ×.

### Settled while building

Artists (and album artists) come before albums. A new library update starts the run again with the library as it is
then; × stops it until the next update, and so does turning the setting off (also by another profile); turning it on,
changing the app's language (other articles) or the MusicBrainz server starts it at once. Three failed lookups in a
row (no internet, a service refusing) end the run; what failed is not kept, so the next update tries it again. Nothing
is shown when everything is known already (after a restart, nothing is asked).

The user also sent a 2.32.0 log with MusicBrainz answering "the server asked to slow down" again and again, said that
artist information should download in the background, that the photo appeared only the second time the page was
opened, that "the program should automatically limit the rate", and that the bottom left should show the lookup while
it runs (the row above). So after a 503 or 429 every request of the app is spaced twice as far apart (up to 16 s;
Wikimedia up to 10 s), every client waits for a Retry-After, and the spacing narrows by 5 % per answer; a page shown
again while its lookup still waits goes next. Failures (also after slow-downs) are never kept as "nothing found".

2.33.1: the user's 2.33.0 log still showed "the server asked to slow down", now with requests 16 s apart, and photos
were missing. A probe from a GitHub runner (another address, the same User-Agent) showed that musicbrainz.org itself
was busy: its gateway turned away about every second request for everyone, whatever the spacing, with
`X-RateLimit-Who: global` or `search-shed` and "The MusicBrainz web server is currently busy". Such a refusal no longer
widens the app's spacing; the request is asked again after its Retry-After (1 s, then doubling up to 8 s), up to eight
times, and the log says once in ten minutes that MusicBrainz is busy instead of a warning per refusal. A 503 or 429
about this address still slows the app down as in 2.33.0.

## 2.36 (built on 2026-12-16)

The user asked (2026-12-16, desktop): "allow user to choose which lyrics and its content", and confirmed the reading: see each lyrics result's words before choosing it. **Settled while building:** each result of Choose Lyrics and of the lyrics window's search results has **Show lyrics** beside **Use these lyrics**; one result's lyrics at a time open under its row (synced lyrics with their timestamps in grey, else the plain lyrics, else "instrumental"), in a box that scrolls; **Hide lyrics** closes it, and a new lookup closes it too. Showing saves nothing.

## 2.39 (built on 2026-12-22)

The user asked (2026-12-22): "Could you improve on the shuffle or playlist algorithm?", "Could you make it like YouTube
Music's algorithm? It's like super good.", "Also the curated playlists too". No new mode, mix or setting was asked for,
and none was added.

What Google has published about YouTube Music's ranking ("Transformers in music recommendation", 2024) is that it reads
the sequence of what a listener did (plays, skips, likes) in the light of what they are doing now, and ranks what comes
next by it; a person who usually skips fast music gets it in the gym. Its second source, what millions of others play, is
not there for a library on one computer. So the app takes the first half, and the listener's own history (which artists
they play in one sitting) in place of the second. Nothing is sent anywhere.

### Settled while building

- **Shuffle** draws every song's place from its weight: what the user thinks of it and of songs like it, how well it
  fits this sitting, and how long ago it was played. A sitting ends after 30 minutes without music. Each song heard,
  skipped, liked or disliked weighs the songs to come again; only songs whose weight changed move. Every song still comes
  once. Songs the user queued stay, and once the user moves a song in Up Next the order is theirs until the next shuffle.
- Two songs of an artist have up to six others between them, fewer when the list has many of theirs, and an artist's
  albums take turns. In order, Same album and Repeat album are as they were.
- **New For You** also counts mood, tempo and decade, each compared with what the user thinks of all songs, and is drawn
  anew every Monday, as Rediscover is. About half of its songs stay from one week to the next when there are many to
  choose from: a stronger draw brought in clearly worse songs.
- **The Daily Mix** is made from what was known at midnight, so playing it does not change it; a song disliked meanwhile
  still leaves at once. The monthly playlist and the Moods pages use the same ranks.
- The strengths were set with a simulated listener (the figures are in the changelog's 2.39.0 entry).

## 2.41: the mini player (built on 2026-12-22)

The user's ask of 2026-12-22: "Desktop mini player: a small window that stays on top, with the cover, controls and the
current lyric line."

### Settled while building

- It is a window beside the big one, not the big one made small: the big window stays as it is, and can be minimised.
- The controls are Previous, Play/Pause, Next and the position; everything else is one click away in the big window
  (the cover or the button with two arrows).
- Its size is fixed (380 x 152 points, growing with the text size of Settings). It opens in the big window's bottom
  right corner, so on the same screen, then where it was last; the place is not kept over a restart, since that screen
  may be gone.
- Without synced lyrics the line says so instead of showing a line that may be wrong.
- The playback bar shows its button only where the volume slider keeps its full width; Now Playing always has it.

## 2.40 (built on 2026-12-22)

The user asked (2026-12-22): "could you try reverse engineering YT algorithm?" The model itself runs on Google's servers
and cannot be read, and YouTube's terms forbid probing it with programs, so what its engineers have published was
compared with 2.39. Two parts that work with one listener's data were missing, and the user chose "Build both": learning
how much each signal matters, and lowering suggestions that were shown and ignored. Their YouTube Music history was
offered as a test and not chosen, so none of it is used.

### Settled while building

- **What matters to the listener** is learned once a day from the plays before midnight, so the mixes stay the same all
  day. With fewer than 100 plays, or fewer than 20 skipped or 20 heard ones, everything counts as in 2.39.
- The learning moves strength between artist, album, genre, mood, tempo and decade, never between the whole history and
  this sitting, and never touches how long a song just played waits: the first made long histories worse in the
  simulation, the second would play the same favourites more and more.
- **Seen and not played**: a song counts as seen on a day when it stays on the screen for two seconds on the page of New
  For You, Rediscover or the Daily Mix. The first day costs nothing; each one after it costs half of the mix's weekly draw,
  for six days at most. It changes only the order, so a mix never gets shorter. Today's days count from tomorrow.
- Shuffle does not use what was seen: there a skip already says it.

## 2.43 (built on 2026-12-22): the last items of the 2.6 to-do list

The user asked (2026-12-22): "make sure 2.6 to-do list and APK to-dos (phone app) are done, if not work on them, after
tick it off and label it as completed." Items 35 and 31 of issue #13 were open.

### Leave out instrumental songs (item 35)

"add option to skip/not include instrumental songs in shuffle/replay or automatically made playlists" (2026-12-13).

- "Replay" is read as Repeat: with the setting on, Repeat album passes over the marked songs, as shuffle does. The
  automatically made playlists are the For You mixes and the month's playlist. The Moods pages and the Instrumental
  playlist show songs rather than choose them, so they stay whole.
- A choice of the user's wins: a song clicked or queued plays, a list played in its order is played whole, and a list with
  nothing but instrumental songs is played as it is.
- Off by default, one choice per profile. Only marked songs count (Mark as Instrumental, or LRCLIB's answer).

### The music video inside the player (item 31)

The user chose (2026-12-13): inside the player on Windows and macOS, in the browser on Linux; not on the phone.

- The page is YouTube's own (the search, or the address given with Music Video Address…), not its small player for other
  sites, which many official videos refuse to play in.
- The song playing pauses when the window opens and stays paused when it closes; the user presses Play.
- The system's web view lies over everything the player draws, so it hides while a menu, a tooltip or another window of the
  player overlaps it, and says so.
- It goes to web pages only, saves no downloads, and is given no camera, microphone or place; a link that wants a window of
  its own opens in the browser. A view that cannot be made (no WebView2) opens the browser, with the reason in the log.

## 2.43 and Android 1.6 (built on 2026-12-22)

The user: "Also implement within program for seamless file transfer via app to apk (as an example, what songs are not
trasnfered, only transfer songs that aren't there, transfer playlist etc)"; then, asked about lyrics, "Lyrics files too";
then "likes and dislikes too, so like merge the ones on pc to apk".

### Settled while building

- **One direction**: from the computer to the phone. Nothing on the phone is changed or deleted, and nothing comes back.
- **The same song**: the same file name and size, or the same title, artist, album and length (within two seconds), so a
  song in another folder or format on the phone is not copied twice.
- **Playlists**: one of the same name only gains the songs it lacks, in the computer's order. A month's For You playlist is
  listed but not ticked, because the app on the phone makes one of its own songs.
- **Likes and dislikes**: the computer's are added; a song marked on the phone keeps its mark, also the opposite one.
- **Everything is ticked when it fits** (with 200 MB left free), else nothing, so the user chooses.
- **Not copied**: picture files beside the songs, playlist pictures, play history, settings.
- **The connection**: the paired remote's server on the phone; the computer connects to it. USB tethering is recommended
  because Android gives an app no other way to use the cable, and it works where a Wi-Fi network keeps its devices apart.

## Better moods (built on 2026-12-22)

The user asked (2026-12-22): "Is there anyway to improve the detection accuracy for moods, some songs are like way off".

### Settled while building

- **What was wrong**: major or minor stood for pleasant or not, and loudness with tempo for lively or not. On songs whose
  moods listeners had given, that found the right mood for 30 % (DEAM) and 42 % (PMEmo), and called one song in five and
  one in eight the opposite of what it is. Modern masters are nearly all loud, and many cheerful songs are in minor.
- **What listens now**: a small network that knows sounds (YAMNet) hears up to 60 seconds spread from the song's beginning
  to its end, and a linear model turns that, the loudness, the brightness, the tempo and the key into two numbers: how
  pleasant and how lively. Their signs give the four moods, which stay as they are. The figures are in
  `assets/moodnet/README.md`.
- **The genre was left out**: added to what the network hears it made the guesses slightly worse, so the genre map is not
  used either, and a wrong genre tag cannot give a wrong mood.
- **Only data whose licence allows it is in the app**: the model learned from captions under CC BY-SA 4.0. Learning from
  DEAM as well would have put more pop songs right (70 % instead of 54 %) but the moods taken one by one hardly better
  (45 % instead of 43 %), and its licence forbids commercial use, so it was only measured with.
- **What stays**: the moods the user chose, what the app learns from them and how, Up-tempo to Slow, the BPM and the key.
  Every song is analysed once more in the background, and shows its old mood until its turn.
- **An edited song stays as it is** (the user's ask of 2026-12-22, "Could you make it so those won't change?"): once a
  mood of a song is ticked or unticked in Add to Mood, all four stay as they stand at that moment, those left alone too,
  until Back to the Analysis. Only what the user ticked or unticked teaches the analysis, so a kept mood never spreads to
  other songs. Songs edited before 2.43 keep what they show at the first start. Songs never edited follow as before.
- **Moods of your own** (2.44, the user's ask of 2026-12-22, "If user creates new mood, have option to have the app
  automatically label or only allow songs to be labeled as that mood by user."): a mood has a name and is either filled
  by the app too or only by the user. The app compares `Mood::sound`. Measured on the words of the Song Describer
  captions with the examples' artists left out: a song whose mean likeness to the three nearest examples is at least 0.6
  is added, which adds 0.6 %, 4.4 % and 13.6 % of a library with 3, 6 and 12 examples, named so 3.8, 3.1 and 2.3 times
  as often as chance. So it needs three songs, and a song taken out keeps away the ones nearer to it than to any put in.
  An edited song is in an own mood only by the user's choice. The names are never translated and never equal to one of
  the four moods, in English or in the language in use. Not built, since nobody asked: icons or colours to choose, and
  rules by tempo or genre (a custom tab does that).
- Nothing is downloaded or sent: the network's 3.3 MB are part of the app, and a song takes about a second.

## 2.41: the Vinyl player add-on (built on 2026-12-22)

The user asked (2026-12-22): "add addon where when user clicks on album, it plays an animation of a vinyl coming out of
a vinyl jacket (with jacket picture and it plays on a vinyl player."

### Settled while building

- It is an add-on, as asked: without it (or with it switched off) a click on an album opens its page as before. It is for
  the desktop version.
- A click on an album's cover (the Albums page, an artist's page, Home's rows, the sidebar's covers) shows the jacket
  with the album's cover; the record slides out, lands on the turntable and turns, and the album starts when the needle
  comes down. The sidebar and the playback bar stay in reach.
- **Show album** and Esc open the album's page with the track list; before the needle is down that starts nothing.
- A song of the album that plays already goes on, and one that is paused is resumed.
- The record turns only while a song of the album plays, and the tonearm stands where the album has got to.
- With animations switched off, the record lies on the turntable at once.
- Add-ons cannot draw, so the add-on describes the scene (shapes and key frames) and the player draws it. The add-on
  stays small, looks right at every size and in every theme, and other add-ons can show scenes of their own.

## 2.41: your own app logo (built on 2026-12-22)

The user asked (2026-12-22): "Allow user to change the app logo to anything they want", and chose, for the phone, "Also a
home screen shortcut on Android" (Android changes an app's icon only to others built into it).

### Settled while building

- One logo for the whole app, not one per profile: the shortcuts, the Dock and the taskbar are not a profile's.
- A picture is fitted whole into the square, never cropped, since a logo cut at its sides is not the logo chosen.
- The logo shows wherever the system lets an app change its icon (README, "Your own app logo"). What an update makes
  anew (the `.app`, the menu entry, the installer's shortcuts) gets it back at the next start; the installer keeps it.
- The installer's shortcuts belong to every user, so changing them asks for an administrator's permission. That is never
  asked for unless the user presses **Change Them Too…**.
- On a phone, a picture without gaps fills the icon's shape and one with transparent parts stands on white. The app can
  give a shortcut another picture later but cannot remove it: the user does that on the home screen.

## 2.41: the Discord status (built on 2026-12-22)

The user asked (2026-12-22): "Discord status: shows what you're playing on your profile", for the desktop app. They
registered the application "Universal Music Player" on Discord's developer site for it, and chose where the pictures come
from: "Covers from Cover Art Archive".

### Settled while building

- It tells other people what the user listens to, so **Settings → Scrobbling → Show what I'm playing on Discord** is off
  until the user turns it on. Each profile has its own switch, and a new profile starts with it off even when the profile
  it was made from has it on.
- The profile shows the song as "Listening to", with the title, the artist, the album (over the cover) and the time, and
  the list of members shows the title. A paused or stopped song is taken away rather than shown as paused.
- A song without a title tag is not shown, because only its file name is known.
- Discord takes only web addresses as pictures. The album is looked up on MusicBrainz once, strictly (the same title and
  artist), and the archive's address of its cover is given when the archive has one; otherwise the app's icon is shown.
  The user's own covers are not uploaded anywhere.
- The app speaks to the Discord app on the same computer and to nothing else of Discord's. When Discord is not running it
  looks again every 15 seconds; the line under the setting says how it stands.

## 2.42: transitions and crossfade (built on 2026-12-22)

The user asked (2026-12-22): "Create an addon where user can choose a song to transition and from which specifc second,
like a dj rig", and "Crossfade: songs blend into each other automatically. It could share work with the DJ add-on."
Later the same day they agreed to a repository just for add-ons, so the add-on (DJ transition) lives there and the player
has what it needs: windows for add-ons, and transitions.

### Settled while building

- **A transition** leaves the song playing at one second and comes into the other at another, over 0 to 30 seconds in the
  add-on. The markers can be moved until it begins. The other song becomes the current one in the middle of the blend, and
  the queue goes on after it. Seeking keeps the transition; another song or Stop drops it.
- No tempo matching, scratching or effects: they were not asked for.
- **The output keeps its sample rate** while two songs are blended, because reopening the device would be a gap. The song
  that comes in is resampled when its rate differs, and Playback info says so; the next song that is not blended opens the
  device at its own rate again. That holds for a transition with bit-perfect playback on too: the user asks for it song by
  song, and it is the only way to hear both.
- **Crossfade never blends with bit-perfect playback on**, since a mix is not the samples of a file, **nor songs that
  follow each other on their album** (same album and album artist, the next track, or track 1 of the next disc), so
  gapless albums stay gapless. Audiobooks are left alone, and a song the user skips to starts at once.
- A blend is at most half of either song.

## 2.42: albums hidden from an artist's page (built on 2026-12-22)

The user asked (2026-12-22): "also allow user to hide/remove albums from artist discography since same artist may have the
same name but credited a song they haven't worked on."

### Settled while building

- Hiding is per artist and by hand. Artists of the same name are not split into two, and nothing is guessed.
- A hidden album stays in the library and everywhere else; no tag is changed. Its songs stop being the artist's on the
  artist's page and card, so counts, Play, Shuffle and the picture are right too. History, stats and mixes are unchanged.
- An artist is one name: hidden on the Artists page is hidden on the Album Artists page as well, and for every profile.
- Renaming or merging an artist leaves the hidden albums' files alone, since they are by someone else. What remains under
  the old name then shows on that name's page again.
- An artist whose albums are all hidden keeps an empty card, because that page is where they are brought back.

## 2.44: screens for add-ons, for the Karaoke add-on (built on 2026-12-22)

The user asked (2026-12-22): "Create a addon where it allows app to become a functional karaoke machine with scoring
mechanics", and "karaoke should function similar to this" with a picture of a Japanese karaoke machine's scoring screen: the
notes to sing with the sung line over them, counters for しゃくり, こぶし, フォール and ビブラート, an expression gauge, six
sections, and two large lines of lyrics with readings that fill with colour over a video. The add-on lives in the add-ons'
own repository; the player has what it needs.

### Settled while building

- It works like the picture and looks its own way: no name, logo or artwork of a karaoke company is used.
- **The player draws, the add-on composes.** The add-on says for every frame where which shape lies, so that another add-on
  can have a wholly different screen without a new version of the player. The bar below is the player's, so play, pause, the
  position, full screen and closing work the same in all of them.
- **The original singer** is taken out by a network inside the add-on (about 46 MB); nothing is downloaded or sent when a
  song is sung. How much of the singer stays can be chosen.
- **The notes to sing** are read from the singer's separated voice, because no source of notes for any song exists. An
  octave higher or lower counts as right.
- **The words** within a line are timed by the singer's voice, as synced lyrics only give each line's start.
- At the end of a song the score stays on the screen, and the next song waits for a click.
- The microphone's sound stays on the computer and is not saved. It can be heard along with the song, off at first, because
  it whistles through speakers.
- With no song playing or the screen closed the add-on leaves the sound alone, so playback is bit-perfect again.

## 2.45 and Android 1.7 (built on 2026-12-23)

The user, about copying songs to the phone: "Make it work via just normal usb connection instead of using network stuff".

### Settled while building

- **The phone's own "File transfer" mode** (MTP), the one Windows Explorer uses: a cable, a tap on the phone's USB
  notification, nothing to pair and no switch in the app.
- **What is copied and the rules** are those of 2.43: only what is missing, from the computer to the phone, nothing there
  changed or deleted, the phone's own marks kept.
- **The phone's app need not be open while copying**, but must have been opened once (1.7 or later), because its list of
  songs is what the computer compares with. It adds playlists, likes and dislikes when it is next opened.
- **A phone that is plugged in** has a row at the foot of the sidebar until its page was opened or × clicked, in every
  theme, and is listed first on the Network page.
- **Wi-Fi stays as the second way**, for copying without a cable; its switch says so now. USB tethering still works but is
  no longer recommended.

## 2.46: choosing the song on the karaoke screen (built on 2026-12-23)

The user: "Make karaoke UI so user can choose song not needing to play then open karaoke page".

### Settled while building

- **Karaoke has its own entry** in the sidebar and on the Library page while the add-on is installed and on, and so has any
  other add-on with a screen of its own. It opens the screen over the page that is open, and closing it returns there.
- **The list of songs is the player's own** (search box, covers, lengths), so it looks the same in every add-on and theme.
  Music that plays goes on until a song is chosen.
- **While singing**, Choose a song pauses the song and shows the list; Back goes on where it was. The score has the button too.
- A song's menu still starts karaoke with the songs chosen, one after the other.

## 2.47: Karaoke's own screen (built on 2026-12-23)

The user: "provide karake with its own UI", then "add option to not make song insutemtal" and "release as a batch 1.2".

### Settled while building

- **Karaoke fills the window** with its own look; none of the player's bars or lists are on it. Choosing the song, singing and
  the score are three pictures of the same screen, each with its own buttons, and **Back to the player** is at the top right
  of all of them. Esc does the same.
- **The look is an original one**: dark, with stage lights and yellow for what is to be pressed, in every theme of the player.
- **Original singer** switches between the song as it is and the song without its singer; the notes, the lyrics and the score
  work in both. The slider beside it, for how much of the singer stays, is as before.
- **The microphone, your own voice and the background** are used less while singing, so they are behind **Mic and background**.
- Any add-on can have such a screen; what the player gives it is in `docs/components.md`.

## 2.48: the page of a phone (built on 2026-12-23)

The user, after copying to a real phone over USB: "it worked, could you improve on UI and options to display artists
instead of rows of songs, albums etc" and "option to filter and also add songs only no lrc, filter all songs instead of non
transfered songs etc".

### Settled while building

- **Four views**: Artists (first), Albums, Songs, Playlists. The view is remembered, the filter starts at what is not on the
  phone each time the app starts.
- **Artists are those of the Artists page**, so a song of two artists is under both and ticked in both at once.
- **Songs on the phone show with "All songs" and "On the phone" but have no tick**: a song is still never copied twice.
- **"Songs only"** is about the lyrics files (`.lrc`, `.txt`) beside the songs. Likes, dislikes and ticked playlists go along
  as before, and lyrics inside a song's own file stay in it, because the file is copied as it is.

## 2.49: genres the map does not have (built on 2026-12-23)

The user: "auto place genre on map that doesn't exist based on analysis", "so genres that aren't recognized by app but
labeled in library are placed automatically", "the non official ones still have ⚠ and add option to hide ⚠", "map should
have option to only display default labelings too".

### Settled while building

- **By sound only.** The user's rule of 2.9 stays: a name is never matched. A genre is placed by the average sound of its
  analysed songs against the library's genres on the map and 55 genres heard in the Free Music Archive.
- **A rough place, only shown.** The figures are in `assets/genremap/README.md`: half of the test genres came within
  about 2,100 pixels with 30 songs. Nearby genres are 500 pixels apart for the mixes and shuffle, so these go on as if the
  genre were not on the map, and the sign ⚠ stays.
- **The option to hide ⚠** existed (2.9.1, Settings → Library); the user had not found it, so the Song Map's ⋯ has it too.
- **From one song on.** One song says little but more than nothing; the place improves as songs are analysed. While a
  library is being analysed the places stay, so names do not jump about.
- **The user's own place wins**: Add a Genre Here…, or counting the genre as one of the map. Both take the ⚠ away, as before.
- **Only the map's own genres** (`song_map_original`, off by default) hides added and placed genres and shows the map's
  names of renamed ones. The library's genres keep their colour. It is a view: nothing is changed.
- **No name covers another** (2.50.5; the user on 2026-12-25: "bug where genres overlap each other"). A placed genre was
  written over the map's own names. It now stands at the nearest place with room for its name, some tens of pixels away,
  which is nothing next to how rough the place is. Genres added or renamed by the user do the same; the map's own stay.

## 2.50: the output device for add-ons (built on 2026-12-23)

The user, about Karaoke: "add options to select input and output".

### Settled while building

- **One output for everything.** The add-on changes the player's own setting Output device, so the song and the singer's own
  voice come out of the same speakers, and the choice stays when the karaoke screen is closed. A second output only for
  the add-on would leave the music where it was.
- **The input** (the microphone) was the add-on's own setting before and stays so: the player records nothing.

## 2.51: the alert that an update is out is a pop-up (built on 2026-12-25)

The user: "could you make new update alert to be a full pop-up instead of appearing on the bottom left?"

### Settled while building

- **The Updates window's content, over the dimmed app**, when the check at the start finds a newer version: what is new,
  the missed versions to choose from, Update now, Later and Skip this version. × and Esc are Later. A click beside it
  does nothing, so it cannot be lost by accident. The line at the bottom left no longer says that a version is out.
- **It waits for the user.** It opens once no window, menu or question is open, nothing is typed, and the full-screen player
  or an add-on's screen is left.
- **Update now goes on in the ordinary Updates window**, so the app can be used while it downloads. How far the download
  is, and "Updated to version X" after it, stay at the bottom of the sidebar: they are not the alert. A download that
  fails with the window closed opens the pop-up with the reason, because the line that told of it is gone.
- **The desktop only.** The phone app keeps its line in the menu; the user's ask was about the bottom left of the desktop.

## 2.52: a screen for when nobody uses the player (built on 2026-12-25)

The user: "create an addon where when you play songs/playlist etc, you can have a image/video/timer/widgets when player is
idle during play. For starters have a fireplace video playing when songs playing."

### Settled while building

- **The add-on is Idle screen**, in the add-ons' repository. The player only learned to tell an add-on that a song plays and
  nobody uses it; what is shown is the add-on's.
- **Idle means that the player was not touched**: no pointer over it, no click, no key for three minutes (the add-on's own
  setting) while a song plays. What the user does in another program does not count, so on a second display the
  fireplace burns beside their work.
- **Any touch puts the player back and does nothing else**: the first click or key only wakes it, as with a screen saver.
- **It never comes over an open window or menu** (a half-typed tag, a question), over another add-on's screen, or while
  nothing plays, and it goes when the music ends. While the song is paused it stays, but the display may switch off.
- **It fills the player's window.** The whole display is a setting of the add-on, and only when the player is the window in
  use, so it never covers another program.
- **Opened by hand** (its entry in the sidebar and on the Library page) the same screen stays, and it is set up there: the background
  (fireplace, a picture or video, the song's cover), its darkness, and where the clock, the timer, the song and the lyrics
  stand.
- Phones have no stages, so none of this is there.

## 2.53 and Android 1.8: the PC's library on the phone, and songs on the PC (built on 2026-12-25)

The user: "I want it to be accessible via apk", "But I want to play songs on my pc via apk", "Like use the apk and just
use it normally but the entire library is available", "I just want to connect it via smartphone not needing to open up
other apps etc.", "Like press side bar press network, access x library. Something simple", and "play from its library
search bar text doesn't work, keyboard just pops up". With them came a picture of the paired PC's page on the phone, cut
off at its right edge.

### Settled while building

- **One tap.** ☰ → Network has a row for each library at its top: This phone's library and every paired computer's. A tap
  uses that library and opens it. No address, port or further step once the two are paired; the first pairing is by
  code, from the computers found below or by address.
- **The choice stays while the PC is away.** The app asks for it again by itself (every 5 seconds for a minute, then every
  15, after four minutes every 30; every 30 seconds while the app is hidden), and says so in one line above the tabs'
  pages. The phone's own library is used meanwhile. It stops only when the PC no longer accepts the phone.
- **A connection made by itself never interrupts**: the page in view stays, and while a song plays the library waits until
  the music has stopped for a minute, or Open Now.
- **Not to another address by itself.** A paired PC that the network search finds at another address is offered there, and
  the pairing follows only once it answered there to the user's tap: its key is not sent to whoever claims its name.
- **Play On lists the paired computers** first, after This Phone. The phone's queue stays the master: the song and up to 50
  that follow go to the PC, so it plays on when the phone sleeps, and a change here is sent after it. The PC plays its
  own file of a song it has (named by the song's code, or the same title, artist, album and length), and takes one it
  lacks from the phone while it plays; nothing is copied and no path is sent.
- **The PC sounds as the PC is set**: its equalizer, DSP chain, ReplayGain and bit-perfect output, not the phone's. Its own
  queue is replaced, as when the user plays something else there. The phone counts the plays.
- **Whoever plays something on the PC wins.** The phone then has its song back, paused where it was; so it does when the
  PC has not answered for 45 seconds, or 4 seconds after its app was closed. It never starts to sound by itself.
- **The PC must allow it**: Let paired computers control this player, as for the remote. An older version there says that it
  needs an update.
- **A paired computer's page on a phone** has everything within the screen's width, long names cut with "…", Up Next from
  the left, "this phone" instead of "this computer", and says what to check instead of an address and a system error.

## 2.54: the music video in place of the jacket (built on 2026-12-25)

The user: "For music video, there's a issue where there's no audio from the music video, additionally what happened to the
idea of pasting embeded music video, like allow user to watch music video within the player, it should replace jacket."

### Settled while building

- **No sound**: with bit-perfect playback (WASAPI's exclusive mode, an ASIO driver) the player had the device for itself, and
  a paused song kept it, so Windows gave a video nothing to play on. A song now lends the device while a video is shown.
  The two never sound together: a song that plays closes the video.
- **In place of the jacket**: the video of a song with an address of its own, as wide as the cover's half allows (a video in
  the jacket's square would be very small). The title, the artist, the lyrics and the buttons stay where they are. The
  full-screen player does the same.
- **An embed code can be pasted as it is**; the address in it is kept.
- **Videos that may not be embedded**: YouTube's player for other sites says so, and YouTube's own page of the video takes
  its place, drawn smaller, with a line that says why. This is why 2.43 used YouTube's page for everything. The page is not
  changed or cut down to the video.
- **The search stays in its window**, since a page of results needs the room. Show in Place of the Cover takes the video chosen
  there over, because the window shows no address to copy.
- **Another song's video**: that song comes into Now Playing, paused, because the jacket shown there is the current song's.
- **Out of sight the video pauses**: YouTube does not allow its videos to play on unseen.
- **The sound goes to the system's default output**: a web view cannot be sent to another one. A line names it when the songs go
  elsewhere.

## 2.55 and Android 1.9: a computer's library from any network

The user on 2026-12-25: "I just want to connect it via smartphone not needing to open up other apps etc.", "I don't want
the VPN on the entire time, just when I want to access my songs", "Like I mentioned, I don't wanna fidget with anything,
just connect and play", "Like press side bar press network, access x library. Something simple", "I can't access it 24/7
any where when my PC is online", "Should also work for High Res". Their own idea was their paid Proton VPN on the PC,
which turned out to be what makes it fast enough on their residence's network.

### Settled while building

- **One pairing, by a code of eight characters**, valid for ten minutes and once. It is the whole setup: it turns on Let
  paired computers control this player, opens the library to that device, and asks Windows once to let the app be reached.
  No address, port or network setting is shown anywhere. The six-digit code stays for the local network.
- **The library stays unshared.** With Share my library on the local network off, both servers answer only 127.0.0.1 and
  only devices with a key get the library; a computer paired on the local network does not.
- **Direct or not at all for music.** The public relay carried 0.1 to 0.4 Mbit/s in the user's test. The library itself
  goes over it (compressed), songs never do; the app says what helps.
- **What gives the computer a port** is asked for by itself: the router, and Proton VPN with port forwarding on (every
  20 seconds, and followed when it changes). Nothing in Proton's or the router's settings is changed by the app.
- **Connected only while in use**: about a minute after the last request the connection ends; a phone put away without
  music asks nothing.
- **Everything else is as on the local network**, since the other device talks to a door on 127.0.0.1 with the same
  requests: the library, likes and playlists, plays, covers, the remote's page and Play On (the phone's own songs come
  back the same way).
- **Proton VPN itself is the user's to turn on**; the app does not start or configure it.
- **Disconnect ends the connection** (2.55.1 and Android 1.9.1, the user's ask "VPN auto disconnects when disconnecting from
  windows library"): within seconds, after what was just sent (the play of the last song) is through. Songs that Play On
  plays on that computer keep it. An app cannot switch off another app's VPN (ZeroTier, Proton), so the app does not try.
- **Lyrics come with the songs** (2.55.1 and Android 1.9.1, the user's report "Cant swipe for lyrics though"). The PC sends
  those beside or inside the song that plays and of the one after it; they are shown, not saved on the phone, and are
  changed only on the PC.
- **The box for the code is where the message asks for it** (Android 1.9.2, the user's question "Where do I type the code"):
  a computer paired before without a code, that can't be reached, has it right under the message on the phone's Network page.
- **A weak signal makes no gaps** (Android 1.9.2, the user's "The songs a little choppy though, like not a hinderacne, any
  options?", on mobile data): a song of a paired computer is loaded ahead while it plays, up to 32 MB before the place that is
  heard (a whole song in CD quality, a minute and a half of a high-resolution one), and the beginning of the next song once
  this one needs nothing. When the connection is lost the music plays on with what is there, and the song goes on from the
  same byte once the computer is back; after a minute without a byte it ends as a song that cannot be read. What was loaded
  is a temporary file: at most four songs and 256 MB besides the ones in use, for a quarter of an hour, and nothing once the
  user disconnects. The songs are not kept on the phone by this; downloading them is an item of its own (issue #140).
- **⋯ on another computer's song in the full-screen player** (Android 1.9.2, "This is still a issue though"): Go to the album
  and Go to the artist, and one short line saying where its tags, lyrics and covers are edited.
- **Songs downloaded onto the phone** (Android 1.10, "When user is connected to their PC via APK, user should be allowed to
  download songs locally on their phone."): Download to This Phone in the menus of songs, albums, artists and playlists while
  the PC's library is in use. The original files are saved in the phone's music folder by artist and album, with their
  lyrics and cover, and are in the phone's own library after Disconnect. Songs that are there already are left out and
  nothing is overwritten. The songs only: a downloaded playlist does not become a playlist of the phone. The line above
  the pages shows it and stops it; Disconnect does not stop it. One song at a time, so that music that plays meanwhile
  keeps its share of the connection.
- **Moods are shared like likes and playlists** (2.58 and Android 1.11, "I would like mood changes to be transferred to pc"):
  the PC's songs show the PC's moods, the user's own ones too, and what is changed on the phone is saved on the PC. The
  phone does not analyse the PC's songs itself. A song the PC has not analysed yet has no mood on the phone either.
- **A profile of the PC is chosen on the phone** (2.58 and Android 1.11, "If there are profiles on PC, you should be able to
  select them"): asked once, when the PC's library is first opened there and the PC has more than one profile, and kept with
  the pairing; the picture beside Disconnect changes it. The phone's likes, playlists, moods and plays go to that profile,
  and the one in use on the PC stays in use. Closing the question keeps the one that is shown. The phone's own profiles are
  for its own library and stay as they are. **Add Profile** there makes a new one on the PC ("you should also be able to make
  accounts on phone or Mac book etc"), which is then the phone's; on a PC without profiles it turns them on, and what the PC
  has becomes its user's own profile. Renaming and deleting profiles stays on the PC.
- **Mobile data is saved** (2.58 and Android 1.11, "Let's implement that", about 115 MB an hour): on mobile data the PC sends
  Opus at 256 kbit/s, which it makes of the song in a second or two; on Wi-Fi, for downloads and for lossy songs the file
  itself. It is on from the start and has a setting on the phone. The song that plays stays what it is when the network
  changes; the next one follows the network. Bit-perfect playback is not possible with a smaller song, and Playback info
  says why.
- **The ⋯ menu of the PC's songs** (2.59 and Android 1.12, "limited options for ...", with a picture of the full-screen
  player's menu): everything the phone's own songs have there that leaves the PC's files alone, so Pin to Home, Properties…
  to read and Add to Audiobooks. Asked whether tags, lyrics and covers should be edited from the phone, the user said "No
  need to edit meta data from phone", so there is no such entry, only the line that says where they are edited. Home's pins
  are the phone's, one set for its own songs and one for each PC. An audiobook is one for every profile of the PC, as one
  marked there is.
- **One song per album in Home's grid** (Android 1.12, "For 3x3 one song per album"): the one played last. Pins stay,
  two of one album too, and stand for their album. Songs without an album are not one album together. Remove from Home
  takes the album off until one of its songs is played again, since another song of it has the same jacket. The rows of
  the Ethical and Skin Head layouts that show the same songs follow it; the Recently Played page keeps every song.
- **A tap in Home's grid plays songs like the one tapped** (Android 1.15, "When pressing 3x3, it should not only play songs
  on 3x3, it should play songs based on what user clicked on 3x3, like a sudo playlist if you will, curated when pressed"):
  the song, then 50 of the whole library that go with it, chosen at the tap and different each time. It is a queue and not
  a playlist: nothing is saved, and Up Next shows it. What goes with a song is what shuffle knows (2.39, 2.40), with that
  song alone as the sitting, and how songs sound. Shuffle's "All songs in the library" would play something else, so it
  gives way to "Songs in this list"; the kinds that are about the song (genre, artist, album) stay. The songs played last
  on the other layouts' Home follow it. Lists stay lists: the Recently Played page, My Library's Recently Played Songs and
  Forgotten Favourites play from the song tapped, as before. The desktop has no such grid.
- **The PC's instrumental songs** (2.59.1 and Android 1.15.1, "I selected no instrumentals for shuffle but I got it via apk
  accessing windows, is it the file's fault or a bug"): Leave out instrumental songs is this device's setting and holds for
  the songs of whichever library is in use, so the PC tells which of its songs are marked. The app does not listen for
  singing: a song without the mark is not left out. The marks are read on the PC only once a device uses its library. A song
  the user picks plays, and so does the first song of a shuffle when the PC is too old to tell the marks. Marking a PC's
  song stays on the PC ("No need to edit meta data from phone").
- **The phone's own place** (Android 1.15.1, "The location gets the main pc's location instead of phones"): what the user
  saw was the city their home's internet address is registered in, which the PC shows too. Android's approximate location is
  enough for a town, so the precise one is not asked for. The question comes once by itself while the setting is on and music
  plays, and again only when the user turns the setting on or taps Allow Location…. No location in the background, which
  would need a permission of its own: with the screen off the last place stands. Refused, everything is as before, and the
  page says that the place may be far off. The desktop keeps the internet address.
- **The mood of a PC's song when the PC is older** (Android 1.12.1, "Meta data view via smartphone displays mood not
  analysed yet"): a PC older than 2.58 does not tell its moods, so the phone cannot know whether a song was analysed. It
  names the version the PC needs and does not say that the song was not analysed.
- **The phone disconnects by itself** (Android 1.13, "After 5 minutes of not playing a song disconnect automatically"): five
  minutes after the last song, as with Disconnect. A touch in the last minute holds it back, so that the library does not go
  away while somebody looks through it, and so do downloads and Play On. The choice of the library stays: the app connects by
  itself when it is opened again, since the user wanted the PC's library by just opening the app, and the paused song waits
  where it was. While the app stays open, it says that it disconnected and has Connect. On the phone only: a computer's
  window stays open all day. "Add option to disable auto disconnect" and then "disconnect after X minute or
  never" (2026-12-27): Settings → Network → "Disconnect when no song plays", 5 minutes from the start, a list from 1 minute
  to 1 hour, and Never (Android 1.14).
- **When the phone connects by itself is a choice** (Android 1.14, "Add options to auto connect to desktop"): every time the
  app opens, unless the user disconnected, or only with a tap. The second is what the app did before and stays the first
  choice, so that Disconnect keeps meaning something. "Opens" is a start and each return from the background. The phone's
  own music is never interrupted: the PC's library waits until it stops, as before. With several computers it is the one
  used last.
- **One way to add a device** (2.58 and Android 1.11, "Current UI is kind of unintuitive"): the Network page begins with
  the devices and the code that pairs them. The code is what everybody needs, so the box for an address is behind a link
  under it. What is used now and then (copying songs, sharing, the music of other devices) is one row until it is opened on
  the phone, and stands below the devices on a computer. Everything the page had is still on it.

## 2.56: the rest of the player for add-ons (built on 2026-12-25)

The user: "I thought the open artitecture wouldn't need us to constantly update the app". Every add-on so far had brought
an update of the player with it (scenes, windows, stages, output devices, the idle screen). To the offer "I can go through
what add-ons still can't do and open up as much as possible in one release. New add-ons would then rarely need one" the
answer was "yes please".

### Settled while building

- **What was opened.** The library with its likes, plays and moods, the listening history, Up Next, playing and queueing,
  the settings of the playback bar and the theme, playlists, pages and search, web addresses, tags, lyrics and the deletion of
  songs; what is heard now; a page and a panel; all menus of albums, artists, playlists, moods and the player; keys; and
  the controls and shapes that go with it.
- **What stays closed on purpose.** Another tempo or pitch of the player's own, decoders for further formats, columns in the
  song lists, mixes in For You and languages: each would tie the inside of the player to a promise. An add-on can already
  come close to most of them with a page of its own.
- **The interface keeps its version 1**, and the messages keep their form: an add-on is sent nothing new unless its
  description or its answers ask for it. The Vinyl player, DJ transition, Karaoke and Idle screen work as they did.
- **The user's files.** An add-on is a program with the user's rights and could write files by itself; what it asks of the player
  goes by the player's rules. Tags, lyrics and deleted songs are asked about by the player, naming the add-on and the songs.
- **Playlists.** An add-on may add songs to any playlist (as the user does from a menu, without a question), and changes or
  deletes only those it made; which those are is kept in `addons.json`.
- **Web services.** LRCLIB is asked only by the player's one queue (`get_lyrics`), and add-ons are told not to ask it or
  MusicBrainz themselves. There is no request that fetches any web page for an add-on.
- **Where songs were played** is left out of `history`: it is private, and off at first.
- **Another computer's library**: its songs can be read and played, not changed.
- **On the phone** the requests work, while pages, panels, windows, stages and menu entries are the desktop's (the user's rule of
  2026-12-14).

## 2.57: the song plays, its music video goes with it (built on 2026-12-26)

The user on 2026-12-26, after 2.54: "Ok, what I was imagining was like the actual song file plays while the music video is
muted as default but you could play the music video with sound but the song will be muted. If the Music Video is shorter than
the song, it auto repeats.", "Song should not have captions and max video quality.", "Also, Music Video with or without audio
should not pause when I'm accessing other tabs", "How about this, besides URL and what not, you can add your own video file. So
when you right click the current video button, you can add URL/Code or video file from your computer." And for the Karaoke
add-on: "if you have a music video registered, the music video should be playing/looping in the background."

### Settled while building

- **The song is the clock**, heard or not. The video is told what the song does and follows it: it plays, pauses, moves and
  repeats with it, and is moved when it is more than a second off. A video that starts at a second of its own
  (`&t=43s`) keeps that distance.
- **Hear the Video / Hear the Song** is one button, above the video and in its small window. The song goes on in silence, so
  everything that shows or moves the song stays as it is, and the sound device is free for the video.
- **The end of the song** while its video is heard: the video plays to its end, then the next song comes. A video that is
  not heard never holds the next song back.
- **Captions off, best quality**: there is no public way to ask YouTube's player for either any more. The player uses what
  YouTube's own page uses, on the player's page and on YouTube's (tried on Windows and macOS: 2160p, no captions). When YouTube
  changes that, the video still plays, in the quality YouTube chooses.
- **Other pages**: a small window. YouTube's terms forbid a video that plays where it cannot be seen, and want 200 pixels
  or more. While nothing of it can be seen (Who's Listening?), it pauses, and the song is heard.
- **The page's own buttons** count: its sound button is Hear the Video, its Play and Pause those of the player while the video
  is heard.
- **A video file** goes before the song's address, and an address given later takes its place. The player draws it itself
  (`videofile.rs`), so it works on Linux too, and its sound goes to the songs' own output. A file is never copied or changed.
- **Play On** (a song on another device) cannot be made silent there, so it pauses while its video is heard.

### Behind Karaoke's notes and lyrics

A video file fills the screen behind Karaoke's notes and lyrics; a video of YouTube gets a place of its own between them, because YouTube forbids drawing anything over its player (the user chose this after both were explained). The player draws a file itself: FFmpeg reads its pictures in a thread, without the sound, no larger than they are shown and at most at 2560 × 1440 behind a stage, with the graphics card's help where it can give it. The picture shown is always the one of the song's second: it jumps with the song, stands while it is paused, and a video that is shorter goes on from its beginning without a gap. A music video that begins with a scene before the song is behind by that scene; nothing looks for where the song begins in it. An add-on asks for this with `"follow": true` in its stage's background, and learns the file from `video_file` in the message for each picture. Until the first picture is there, and when the file cannot be read (the log says why), the song's cover is there out of focus, as before.

## 2.60 and Android 1.16: the remote of an add-on (built on 2026-12-27)

The user on 2026-12-27, about the Karaoke add-on: "Smartphones, other computers can be used as remotes for main computer (IE
changing pitch of song skil instrumental etc", "Smartphone itself can use karaoke, sing song", and "Be able to reserve next song,
check list of reservations". This version has the first and the last; Karaoke on the phone itself comes after it.

### Settled while building

- **Any add-on can have a remote**, not only Karaoke: the add-on draws the screen for the device, as it draws its stage, so a new
  button there needs a new version of the add-on and none of the player or of the phone's app.
- **Who may use it**: a device that is paired, while the player has **Let paired computers control this player** on. It is part
  of the same remote as play and pause, also through the pairing by code from any network. There is no separate switch.
- **Nothing of the computer's files is sent**: songs and covers are named by their code, and pictures and videos of the add-on
  itself stay out. What the user types and taps goes to the add-on only.
- **One request at a time** from each device: it says what the user did since the last one and gets the picture back. After a
  tap it asks again after 0.3 and 1 second, when the tap has taken effect in the player, otherwise as often as the add-on says.
  A picture that has not changed is not sent again.
- **What a hand is on stays**: a slider keeps its place for 0.7 seconds after it was let go, a field keeps what is being typed.
- **Where it is found**: the Library page while that computer's library is in use (this is where a phone that uses the PC's
  library is most of the time), ⋯ beside the computer on a phone's Network page, and the page of what that player plays. In a
  phone's browser it is a tab beside Player; the page opens it by itself when the add-on's screen is open on the computer.
- **The player's window comes up** when a device opens the add-on's screen, also when it was minimised: the words are to be read
  there.
- **Karaoke's reservations** belong to the add-on, not to Up Next: Up Next stays the player's queue, and a reserved song is
  prepared while the one before it is sung.
- **Older versions**: a player before 2.60 ignores the flag, and a phone before 1.16 does not show the entry.

## Android 1.17: an add-on's screen on the phone, for Karaoke (built on 2026-12-27)

The other half of the user's ask of 2026-12-27 (see "2.60 and Android 1.16"): "Smartphone itself can use karaoke, sing song".
Karaoke 1.10.0 runs on the phone by itself, without a computer, and hears the singing with the phone's microphone. The app's part
is an add-on that says it is made for a phone too.

### Settled while building

- **Only an add-on that says so** (`"phone": true`) has its screen on a phone: a stage made for a window of 1,000 points is of no
  use at 400. Its entry is on the Library page, as on the desktop, and in Settings → Add-ons. The user's rule of 2026-12-14 stays:
  no menu of a phone has a line of an add-on, so a song is chosen in Karaoke itself.
- **The microphone is asked for when it is needed**, with Android's own question, when a song is about to be sung, once. After a
  "no" the song can be sung without a score, and a button on the screen asks again; when Android no longer shows its question, the
  button opens the app's page of the system's settings. The app itself records nothing and has no use for the permission without
  such an add-on. The add-on opens the microphone in its own library: the player only answers whether it may.
- **Nobody is listened to unseen**: a stage is asked for no picture while another app is shown or the display is off, and Karaoke
  closes the microphone 2 seconds later. It opens it again when the screen is back.
- **No headphones are needed.** A phone's microphone hears the song from the phone's own loudspeaker, often louder than the voice.
  Android's own echo canceller is made for calls and is not used by the sound library the add-on has, so Karaoke has one of its
  own: it knows what the player played to the sample and learns how that arrives at the microphone. In simulated rooms and
  loudspeakers with ten recorded songs the same singing got 94 points with headphones, 93 with the song as loud as the voice, 91
  with the song 10 dB louder and 84 with it 20 dB louder, and nobody singing got none; without it, 56 at 10 dB.
- **One's own voice is not played back** on a phone: from its loudspeaker it would howl, and the library that opens the outputs
  cannot name them there. There is no picture or video of one's own behind the words either.
- **The back gesture** goes one step back in Karaoke (from a sheet to the page, from the song to the list) and leaves it from the
  list.
- **The display stays on** while a song is prepared or sung and while a score or the next song's countdown is shown, not on the
  list and not while the song is paused.
- **Another computer's songs** can be sung on the phone while that library is in use: the song comes through the same address as
  for playing, its lyrics are asked of that computer.
- **Older apps**: one before 1.17 would install Karaoke and have no way to open it. The list of add-ons therefore names the app's
  version in the key of the phone's file, which older apps do not know, so they say that the add-on is not made for them.

## 2.63 and Android 1.18: pictures of artists and composers, and the composers' pages (built on 2026-12-27)

The user's asks of 2026-12-27: "For images for artist's in artist tab's page, you should be able to pick whether jacket image or wiki image", "default should be wiki image, no wiki image fall back is jacket image" and "Composer page should also be like artist page".

### Settled while building

- The ask can mean one choice for the page or one per artist, so there are both. The page's choice is the button **Pictures** beside Sort on Artists, Album Artists and Composers (Artists and Album Artists share theirs, since they are mostly the same people; Composers has its own); an artist's own choice is **Picture** in its menu, and it holds wherever the artist is shown (cards, the page, the search, a phone's lists), by name in any case.
- The photo is the default everywhere, also in the Skin Head layout, whose round artists had covers before. Where there is no photo, or while one is looked up on the internet, a card shows what it showed before: the mosaic, or one cover in a round picture. Only the moment in which the library's own store is asked shows a placeholder, so that a page whose photos are known does not flash covers first.
- "Your Photo" (Choose Photo…, 2.32) stays first unless another picture is chosen for that artist; choosing one keeps the file, so it can be chosen again. Use the Automatic Photo deletes the file and forgets the artist's own choice. A choice that equals the page's is kept as none, so the artist follows the page later.
- `player.json` has `card_pictures` (page → "cover"; per profile) and `own_pictures` (name → "photo" or "cover"; shared by the profiles, as the chosen photos are), written only once something was chosen.
- A composer with the name of an artist (album artist) of the library is that artist: the same photo, description and choice, and nothing is asked twice. Another is looked for by a song: MusicBrainz's works with that title whose composer, writer, lyricist or arranger has the name, else the only artist of that name. Two songs at most are tried, those without brackets or " - " first, because a work has the plain title.
- A composer's page has the artist page's head and album cards and, unlike an artist's, the list of songs under them: an album often holds songs of several composers, and the page was that list before. The page scrolls as a whole under its head. The songs without a composer keep their folder and plain list.
- Composers has Sort as Artists has; the folder stays last in every order.

## 2.63: two artists with the same name (built on 2026-12-27)

The user asked (2026-12-27), with a picture of the page of Eve, the Japanese singer, on which Doja Cat's "Planet Her (Deluxe)"
stood because the American rapper Eve is a guest on it: "Same name but different artist, how to fix?", and answered "Yes
please" to a proper "different artist with the same name" option that needs no tags edited.

### Settled while building

- **By hand, by album.** Nothing is guessed. The entry is where the wrong album is seen: in its menu on the artist's page. All
  of an album's songs that name the artist go with it; an album with songs of both artists of one name is very rare, and
  one entry for a whole album is less work than one for each song.
- **The other one gets a name of the app's own** ("Eve (2)" is filled in), because two cards that both say "Eve" could not be
  told apart, on the page, in the search or in Your Stats. Songs and albums go on showing the name in their tags.
- **They are two artists everywhere**, not only on the page (hiding an album, 2.42, changed the page alone): history,
  stats, shuffle, mixes, the photo and the description. What was played before counts for the right one too.
- **No tag is written** by telling them apart, by taking an album back, by renaming the other one or by making them one again.
  Renaming the first one, or merging into an artist of another name, writes tags as always, in their own songs only.
- **Photo and description**: the other one is looked up through their own albums and, since the album is often someone else's,
  through the recording of one of their songs, whose credit says which artist of that name it is. The name alone is never
  asked for, since it finds the better known one. When nothing is found, the page shows the latest album's cover.
- For every profile, as the hidden albums. Another computer's library that is in use here is grouped with this computer's own
  list; the list is not copied to a phone or another computer.
- **On a phone too** (Android 1.18.0, built from the same merge): a finger held on the album's card on the artist's page. The
  entry is **Different Artist, Same Name…** there after 1.18.0, because the last word of the desktop's did not fit the menu.

## 2.63: songs made from AAC, found and turned back into AAC (built on 2026-12-27)

The user, about an album of which 8 songs were called fake lossless and 5 lossless: "How is it possible that some songs in album
are lossless while other's aren't.", "Same album, official vender but some are fake while some are real.", and, told that all of
them were made from AAC: "If they are, let's have app convert to original format".

### Settled while building

- **What counts as made from AAC** is AAC's own steps in the samples, not only a cut-off in the spectrum. Songs whose cut-off was
  found before keep their verdict; the new test only adds songs and says more about them ("AAC/44.1").
- **Original format** means AAC with the values AAC had stored, not a new encoding, which would lose more of the sound. A song
  where fewer than 90 % of them can be read back stays as it is, and is told so.
- **The file changes its name** from .flac to .m4a, in the same folder. What the app knows of the song goes along, and so does a
  song that is playing.
- **The original** is kept, moved or deleted as the settings under Fixing say for every other fix, and the question before
  deleting says that a small part of the samples differs inaudibly.
- **Older results** cannot say whether a song was AAC, so a re-scan is offered, never forced.
- **Turning it off**: "Songs made from AAC" → "Keep their format", in Settings → Fixing and in the Fix window.
- **MP3** is not covered: its values are stored in another way. A song made from an MP3 stays marked as fake lossless.

## 2.64: Who's Listening? over the whole window (built on 2026-12-28)

The user: "Use full size for selecting profiles".

### Settled while building

- **What it means**: the page on which a profile is chosen, Who's Listening?, fills the app's window on the desktop, as it
  has filled the screen of a phone since Android 1.2. The app's window itself keeps its size.
- **Everywhere it is asked**: at the start, from Switch Profile… (Settings, the profile button, Profile Stats), and for the
  profiles of another computer whose library is in use.
- **Larger pictures**: they grow with the window; however many profiles there are, all of them fit without scrolling.
- **Leaving it**: Esc or the X at the top right, and the profile in use goes on, as with the small window's X before.

## 2.65 / Android 1.19: the genres albums have on Wikipedia (built on 2026-12-28)

The user: "Hey is it possible to add genre data for albums from wiki?", then "So if Album has multipe genre, add them but no
duplicates. Add some guardrail for that. Maybe only add genres that are on song map?" and "check for duplicates btw, add option
for on or off".

### Settled while building

- **Added to every album's own genres**, not only where an album has none: that is what "add them but no duplicates" asks for.
- **The guardrail is the Song Map**, as the user proposed: a genre of the article counts only when it is one of the map's 6,291
  (or one the user added to it). Hyphens, spaces, accents and a "music" at the end do not matter, and of the words an article
  shows and the article they link to the more exact one counts ("UK drill", which links to Drill). Genres the app placed on the
  map by sound do not count, since they are not the map's.
- **No duplicates, however written**: a song does not get a genre it has under another spelling, as a part of a genre kept whole
  ("Hip-Hop/Rap") or as one the user counts as that genre on the map. R&B, contemporary R&B and rhythm and blues, which the map
  has apart, count as one for this check, and so do hip hop and rap (`ONE_GENRE`); shown is the name the article shows. A genre the library has already is written as the library
  writes it, so that Genres does not get a second card for it.
- **The files are not changed.** The genres are kept apart (`Track::wiki_genre`), so turning the setting off takes them away again,
  and Properties shows what the file says.
- **Everywhere genres count**: the album's page, Genres, the Song Map, search, shuffle, For You, Moods, smart tabs, Your Stats
  (also for songs played before), add-ons, and the library shared with paired computers and phones.
- **Renaming and merging** a genre whose songs have it only from Wikipedia writes no file and asks nothing; the name is kept in
  player.json (`genre_names`). Where files have it too, they are asked about as always and the others follow.
- **On by default**, with one switch in Settings → Library. It needs the information from the internet, which has its own.
- The English article first, then the Japanese one, whatever the app's language, because the map's names are English; the links
  of a Japanese article are followed to the English articles' titles.
- **2.65.2: albums before artists and composers** in the background run (the user: "The wiki genre thing, will it automatically
  run after update?", with a log that showed composers only). The albums whose article is known, which need Wikipedia alone,
  come before everything else.
- **2.65.2: each composer of a list on their own**, also when none of them stands alone in another song. The user had asked for
  it in 2.9.1 (常田大希、中村佳穂); it was built now because such lists were looked up as one person. Who may be one person
  stays whole.
- **2.65.3: a slash separates composers** (the user: "Bug where composer's are not divided up like artists", with "Al
  Nichol/Howard Kaylan/Jim Pons/John Barbata/Mark Volman"). Nobody's name has a slash, so everyone between slashes is a composer
  of their own, known or not ("Lennon/McCartney" too), unless it is a name that is never split (AC/DC is one now), an artist of
  the library is called that, or it is no list of names ("N/A"). Artist fields stay as they were.
