# Writing components for Universal Music Player

Universal Music Player can be extended in two ways. Most extension points are files: you write a small JSON file, put
it into a folder, and the app picks it up. Such a file is not a program: it can only describe something the app already
knows how to do, and the app checks every file before it uses it. **Add-ons** (2.7) are programs: native libraries that
run inside the player, as foobar2000's components do, and can do whatever their author writes. This page describes the
**DSP components** (sound processing, version 2.5), the **DSP chain presets** that hold a chain of them and the
**add-ons**, and lists the app's other open extension points.

## The extension points

| What | File format (`"format"`) | Where the files go | How they are made |
| --- | --- | --- | --- |
| DSP components | `universal-music-player-component` | the components folder (below) | by hand, as this page describes |
| DSP chain presets | `universal-music-player-dsp-chain` | anywhere (imported into the player state) | DSP Manager → Export… |
| Custom tabs (2.3) | `universal-music-player-tab` | the tabs folder (`$REALHIRES_TABS`, else `tabs` in the data folder) | the tab window, or by hand |
| Colour themes (2.0) | `real-hi-res-theme` | the themes folder (`themes` next to `themes.json`) | Settings → Appearance → the theme editor |
| Layouts (2.5, item 11e) | `universal-music-player-layout` | anywhere (imported) | Settings → Appearance → Layout → Export layout… |
| VST plugins (2.5, item 11c) | VST 2.4 effect plugins (`.dll`, `.so`, `.vst`) | anywhere (registered in the DSP Manager) | by their makers; they are native code, so the app asks before it adds one |
| Add-ons (2.7, item 6) | native libraries (`.dll`, `.dylib`, `.so`) exporting `ump_addon_main` | the add-ons folder (`$REALHIRES_ADDONS`, else `addons` in the data folder) | in Rust with the `ump-addon` crate, or in C/C++ with `ump_addon.h` (see "Add-ons" below); installed with Settings → Add-ons |

The data folder is `%LOCALAPPDATA%\RealHiRes` on Windows, `~/Library/Application Support/RealHiRes` on macOS and
`$XDG_DATA_HOME/realhires` (usually `~/.local/share/realhires`) on Linux. Themes, tabs and components are read when
the app starts, after changes in the app, and when their page or window opens (the DSP Manager reads the components
folder every time it opens).

A layout file holds the keys of `layout.rs`'s `Layout` (`sidebar_order`, `sidebar_hidden`, `sidebar_side`,
`sidebar_width`, `bar`, `library_order`, `library_hidden`, `cover`, `rows`, `start`) and, since 2.11.0, `style`:
"standard" (the default, left out of the file), "mainstream" (an icon rail instead of the sidebar, chips on the
Library page, the Mainstream theme when imported), "ethical" (the sidebar in the sections Music, Collection and
Playlists, Home of rows, full screen in the cover's colour, the Ethical theme when imported) or "skinhead" (a top bar
of Home, Library with its tabs and More instead of the sidebar, the Skin Head theme when imported).
`docs/layouts/mainstream.json`, `docs/layouts/ethical.json` and `docs/layouts/skinhead.json` in this repository are
the built-in layouts; tests keep them equal to the app's.

Built-in themes may name fonts (2.11, `themes::THEME_FONTS`): Mainstream the system's sans-serif font
(`themes::SYSTEM_SANS`), then Helvetica Neue, Helvetica and Arial; Ethical Avenir Next LT Pro, Avenir Next, then the
same; Skin Head Amazon Ember, then the same. They are used only when installed and while Settings → Appearance → Font is empty; none of them is bundled,
because Avenir Next and Amazon Ember are proprietary (Amazon Ember was made for Amazon's own use). A theme file has no
font of its own.

## DSP components

A **component** is one step of the DSP chain: a name, a description, parameters the user can set, and the FFmpeg
audio filters it runs, written with `{key}` placeholders for the parameters. Both versions of the player (the
Python app and the Rust app) run the chain inside the song's FFmpeg decode, so a component sounds the same in both.
The order of processing is: ReplayGain, the equalizer, the DSP chain (its entries from the top down), the VST
plugins, the add-ons that process the sound (2.7, below), the volume, and dither.

The app comes with thirteen built-in components (Crossfeed for headphones, Stereo width, Bass boost, Treble,
Compressor, Limiter, Volume leveller, Mono, Swap left and right, Balance, Subsonic filter, Echo and Gain); their ids
start with `builtin.`, which is kept for them. Yours are listed under Installed in the DSP Manager.

### The components folder

`components` in the data folder, or the folder named by the environment variable `REALHIRES_COMPONENTS`. Every
`.json` file in it (not in subfolders, and not files whose names start with a dot) is read in file-name order. A file
that is not a valid component is skipped, and the DSP Manager says which file and why. When two components have the
same id or name, the later one gets "-2" or " 2". The DSP Manager's **Import component…** checks a file and writes a
clean copy into the folder (named after its id), **Open components folder** opens it, and **Remove…** deletes a
component's file.

### An example

```json
{
  "format": "universal-music-player-component",
  "version": 1,
  "type": "dsp",
  "id": "ann.presence",
  "name": "Vocal presence",
  "author": "Ann",
  "description": "Lifts voices a little.",
  "homepage": "https://example.org",
  "params": [
    {"key": "gain", "label": "Boost", "kind": "number", "min": 0, "max": 8, "step": 0.5, "default": 3, "unit": "dB"},
    {"key": "width", "label": "Width", "kind": "choice", "default": 1.2,
     "choices": [{"value": 0.7, "label": "Narrow"}, {"value": 1.2, "label": "Normal"}, {"value": 2, "label": "Wide"}]}
  ],
  "filter": "equalizer=f=3000:g={gain}:w={width}"
}
```

### The fields

| Field | What it holds |
| --- | --- |
| `format` | always `universal-music-player-component` |
| `version` | `1` (a file of a newer version is refused with a note to update the app) |
| `type` | `dsp` (may be left out) |
| `id` | lowercase letters and digits, with single dots, hyphens or underscores between them, at most 64 characters: `author.name` is a good form. Ids starting with `builtin.` are refused. The chain refers to a component by its id. |
| `name` | at most 60 characters, shown in the DSP Manager |
| `author`, `description` | texts (at most 80 and 400 characters) |
| `homepage` | an address starting with `https://` or `http://` (may be left out) |
| `params` | a list of at most 16 parameters (may be empty) |
| `filter` | the filter template, at most 1000 characters (below) |

A **parameter** has a `key` (a lowercase letter, then lowercase letters, digits or underscores, at most 24
characters), a `label` (at most 40 characters; the key when left out) and a `kind`:

* `number`: `min`, `max` and `default` (with `min` ≤ `default` ≤ `max`), an optional `step` (0 or left out: any
  value; else values snap to `min` + a whole number of steps) and an optional `unit` (at most 8 characters, shown after
  the value: `dB`, `Hz`, `ms`). The DSP Manager shows it as a slider.
* `choice`: `choices`, a list of at most 32 entries, each with a `value` (a number, or a word of lowercase letters,
  digits and underscores of at most 24 characters) and an optional `label`, and a `default` that is one of the values
  (the first one when left out). The DSP Manager shows it as a menu.

Numbers are kept with six decimals. Every value that reaches FFmpeg is a number the app writes itself or one of the
words the option knows: nothing of what a user types or a file holds is passed on as text.

### The filter template

The template is one or more FFmpeg audio filters separated by commas (at most 8), each written as
`name=option=value:option=value`. It may only contain lowercase letters, digits and the characters
`_ . - + * | < = : , { }`, and `dB` after a level. A value is

* a number (`-6`, `0.707`, `1000`; at most six decimals),
* a word the option takes (`tanh`, `rms`),
* a placeholder `{key}` for a parameter, which must be the whole value, or
* for a level (an option that takes a factor, marked "or in dB" below), a number or a placeholder followed by `dB`:
  `threshold={threshold}dB`, `volume=-6dB`.

The app checks the template against the table below: only these filters and these options can be used, and every
literal value and every value a parameter can take (its `min`, `max` and every choice) must lie within the limits.
No option can raise the level by more than 12 dB (a factor of 4). A frequency is never set above 45 % of the sample
rate the song is decoded at (the app lowers it there), where a filter would become unstable. A parameter that the
template does not use is refused, so is a placeholder without a parameter. The filter text FFmpeg gets is written
again by the app from the checked template, with the options the player always adds.

These are sample-processing filters that read no file, load no library, open no device or network and run no
command. None of them changes a song's timing; `aecho` is the only one that changes its length: the tail of its echo
(at most its delay, at most a second) is heard after the song's last sample, before the next song. Filters that
FFmpeg builds can leave out are shown as unavailable ("not in this FFmpeg") and left out of the chain.

| Filter | Options a component may set (FFmpeg's short names in brackets) | Added by the player |
| --- | --- | --- |
| `volume` | `volume`: factor 0 to 4, or in dB | `precision=double` |
| `bass` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -30 to 12; `width` (`w`): 0.1 to 0.71; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `lowshelf` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -30 to 12; `width` (`w`): 0.1 to 0.71; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `treble` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -30 to 12; `width` (`w`): 0.1 to 0.71; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `highshelf` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -30 to 12; `width` (`w`): 0.1 to 0.71; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `tiltshelf` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -12 to 12; `width` (`w`): 0.1 to 0.71; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `equalizer` | `frequency` (`f`): 10 to 20000 Hz; `gain` (`g`): -30 to 12; `width` (`w`): 0.1 to 30; `mix` (`m`): 0 to 1 |  |
| `highpass` | `frequency` (`f`): 10 to 20000 Hz; `width` (`w`): 0.1 to 1.5; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `lowpass` | `frequency` (`f`): 10 to 20000 Hz; `width` (`w`): 0.1 to 1.5; `poles` (`p`): 1 to 2, whole; `mix` (`m`): 0 to 1 |  |
| `bandpass` | `frequency` (`f`): 10 to 20000 Hz; `width` (`w`): 0.1 to 30; `mix` (`m`): 0 to 1 |  |
| `bandreject` | `frequency` (`f`): 10 to 20000 Hz; `width` (`w`): 0.1 to 30; `mix` (`m`): 0 to 1 |  |
| `allpass` | `frequency` (`f`): 10 to 20000 Hz; `width` (`w`): 0.1 to 10; `mix` (`m`): 0 to 1; `order` (`o`): 1 to 2, whole |  |
| `crossfeed` | `strength`: 0 to 1; `range`: 0 to 1; `slope`: 0.01 to 1; `level_in`: factor 0 to 1, or in dB; `level_out`: factor 0 to 1, or in dB |  |
| `extrastereo` | `m`: 0 to 4; `c`: 0 to 1, whole |  |
| `stereotools` | `level_in`: factor 0.015625 to 4, or in dB; `level_out`: factor 0.015625 to 4, or in dB; `balance_in`: -1 to 1; `balance_out`: -1 to 1; `softclip`: 0 to 1, whole; `mutel`: 0 to 1, whole; `muter`: 0 to 1, whole; `phasel`: 0 to 1, whole; `phaser`: 0 to 1, whole; `mode`: 0 to 10, whole; `slev`: factor 0.015625 to 4, or in dB; `sbal`: -1 to 1; `mlev`: factor 0.015625 to 4, or in dB; `mpan`: -1 to 1; `base`: -1 to 1; `phase`: 0 to 360; `bmode_in`: `balance` or `amplitude` or `power`; `bmode_out`: `balance` or `amplitude` or `power` |  |
| `acompressor` | `level_in`: factor 0.015625 to 4, or in dB; `threshold`: factor 0.000977 to 1, or in dB; `ratio`: 1 to 20; `attack`: 0.01 to 2000; `release`: 0.01 to 9000; `makeup`: factor 1 to 4, or in dB; `knee`: factor 1 to 8, or in dB; `link`: `average` or `maximum`; `detection`: `peak` or `rms`; `mix`: 0 to 1 |  |
| `alimiter` | `level_in`: factor 0.015625 to 4, or in dB; `level_out`: factor 0.015625 to 4, or in dB; `limit`: factor 0.0625 to 1, or in dB; `attack`: 0.1 to 80; `release`: 1 to 8000; `asc`: 0 to 1, whole; `asc_level`: 0 to 1 | `level=0`, `latency=1` |
| `dynaudnorm` | `framelen` (`f`): 10 to 8000, whole; `gausssize` (`g`): 3 to 301, whole; `peak` (`p`): factor 0.05 to 1, or in dB; `maxgain` (`m`): factor 1 to 4, or in dB; `targetrms` (`r`): 0 to 1; `coupling` (`n`): 0 to 1, whole; `correctdc` (`c`): 0 to 1, whole; `altboundary` (`b`): 0 to 1, whole; `compress` (`s`): 0 to 30; `threshold` (`t`): 0 to 1 | `maxgain=4` unless set |
| `asoftclip` | `type`: `hard` or `tanh` or `atan` or `cubic` or `exp` or `alg` or `quintic` or `sin` or `erf`; `threshold`: factor 0.01 to 1, or in dB; `output`: factor 0.01 to 4, or in dB; `param`: 0.01 to 3 |  |
| `aexciter` | `level_in`: factor 0 to 4, or in dB; `level_out`: factor 0 to 4, or in dB; `amount`: factor 0 to 4, or in dB; `drive`: 0.1 to 10; `blend`: -10 to 10; `freq`: 2000 to 12000 Hz |  |
| `deesser` | `i`: 0 to 1; `m`: 0 to 1; `f`: 0 to 1 |  |
| `aemphasis` | `level_in`: factor 0 to 4, or in dB; `level_out`: factor 0 to 4, or in dB; `type`: `cd` or `50fm` or `75fm` | `mode=reproduction` |
| `acrusher` | `level_in`: factor 0.015625 to 4, or in dB; `level_out`: factor 0.015625 to 4, or in dB; `bits`: 1 to 64; `mix`: 0 to 1; `mode`: `lin` or `log`; `dc`: 0.25 to 4; `aa`: 0 to 1; `samples`: 1 to 250; `lfo`: 0 to 1, whole; `lforange`: 1 to 250; `lforate`: 0.01 to 200 |  |
| `tremolo` | `f`: 0.1 to 20; `d`: 0 to 1 |  |
| `apulsator` | `level_in`: factor 0.015625 to 4, or in dB; `level_out`: factor 0.015625 to 4, or in dB; `mode`: `sine` or `triangle` or `square` or `sawup` or `sawdown`; `amount`: 0 to 1; `offset_l`: 0 to 1; `offset_r`: 0 to 1; `width`: 0 to 2; `timing`: `bpm` or `ms` or `hz`; `bpm`: 30 to 300; `ms`: 10 to 2000, whole; `hz`: 0.01 to 100 |  |
| `aecho` | `in_gain`: 0 to 1; `out_gain`: 0 to 1; `delays`: 1 to 1000; `decays`: 0.01 to 1 |  |
| `pan` | its own form, `pan=stereo\|c0=…\|c1=…` (see below) | |

`pan` takes exactly `pan=stereo|c0=…|c1=…`: each side (`c0` the left, `c1` the right) is `=` or `<` (`<` normalises
the gains so that they add up to 1) and a sum or difference of `c0` and `c1`, each once, each with an optional gain
from 0 to 4 or a placeholder in front: `pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1` (mono),
`pan=stereo|c0=c1|c1=c0` (swap), `pan=stereo|c0=c0-{mix}*c1|c1=c1-{mix}*c0`.

The chain's filters work on 64-bit floats in stereo: the app puts `aformat=sample_fmts=dbl:channel_layouts=stereo`
before them, so nothing is rounded or clipped between two components.

### Examples

The folder `docs/components/` of the source holds example components, each tested (it loads, every default and
extreme builds a filter text that FFmpeg accepts, and none raises the level above 12 dB or moves a sample):

* `vocal-presence.json`: a peak around 3 kHz (`equalizer`).
* `night-mode.json`: a compressor and a limiter for quiet listening (`acompressor`, `alimiter`).
* `tube-warmth.json`: a soft clipper (`asoftclip`) with a choice of curves.
* `vinyl-tilt.json`: warmer lows and softer highs, and a rumble filter (`lowshelf`, `highshelf`, `highpass`).
* `cd-de-emphasis.json`: the de-emphasis curve of pre-emphasised CDs (`aemphasis`).
* `centre-remover.json`: takes out what is in the middle of the stereo image, often the voice (`pan`).

Copy one into the components folder (or use Import component…) to try it.

## DSP chain presets

The DSP Manager keeps named chains in the player state (`player.json`, key `dsp`: `on`, `chain`, `presets`, and
`vst` for the VST plugins). **Export…** writes the chain as a file you can share, and **Import…** reads one (it is kept
as a preset; a taken name gets " 2"), leaving out components that are not installed and naming them:

```json
{
  "format": "universal-music-player-dsp-chain",
  "version": 1,
  "name": "Evening",
  "chain": [
    {"id": "builtin.bass", "on": true, "params": {"freq": 100.0, "gain": 4.0}},
    {"id": "ann.presence", "on": false, "params": {"gain": 3.0, "width": 1.2}}
  ]
}
```

A chain has at most 16 entries; `on` switches an entry off without removing it; `params` holds the values (missing
or wrong ones get the component's defaults, and values are kept within the parameter's range and on its step).

## Add-ons

An add-on is a program made for the player (2.7, issue #13 item 6, Rust app only): a native library for the computer
the player runs on, a `.dll` file on Windows, a `.dylib` file on macOS and a `.so` file on Linux, built for the same
processor as the player (x64 or arm64). It runs inside the player with the player's rights, so it can read and change
your files; install only add-ons you trust. An add-on can

* add **commands to the songs' menus** (Add-ons ▸ in a song's menu and in the menu of several chosen songs), which get
  the chosen songs and can answer with a notice, an error or text for the clipboard; and (2.56) to the menus of albums,
  artists, genres, playlists, moods and so on and of the player itself, each with a shortcut key if it wants one;
* have **a page of its own** in the sidebar and on the Library page, or **a panel beside the pages** (2.56): see "A page
  and a panel" below;
* **use the rest of the player** (2.56): read the library, the listening history and Up Next, play and queue songs, set
  the volume, shuffle, equalizer, sleep timer and theme, like songs, make playlists, play a web radio, open a page, and
  change tags or lyrics or delete songs once the user has said yes: see "The rest of the player" below;
* **hear what is heard now** (2.56), for a spectrum or a level meter, and draw pictures of its own;
* **follow what is played** (a message each time a song starts, pauses or stops) and ask what is playing now;
* **control playback** (play/pause, play, pause, next, previous) and show a notice;
* have **a window of its own** that the player draws (2.42): texts, songs, waveforms with a marker, numbers and buttons;
* **go over from the song playing to another** at a chosen second while both are heard (2.42);
* have **a screen of its own over the whole player** while a song plays (2.44), as the Karaoke add-on does: see "A stage"
  below;
* have **a remote on the user's phone or another computer** (2.60), as the Karaoke add-on does: see "A remote" below;
* have **settings that the player draws** in Settings → Add-ons from the add-on's description (text, number, on/off
  switch, a choice, and since 2.56 a file, a folder, a colour, a password, a note or a button), saved by the player and
  given to the add-on;
* **show a scene when the user clicks an album** (the player draws and animates it): see "Scenes" below;
* write lines into the player's log (Settings → Show Log…);
* **process the sound** like a VST plugin (an equalizer, a crossfeed, a meter...): see "Processing the sound" below.

**Settings → Add-ons → Browse add-ons…** lists the add-ons of their own repository and installs, updates and
removes them; see "The add-on list" below for how to list yours.

What each version of the player brought is marked with its number below. An add-on that needs one of these names the
version in its list entry (`player`), or asks with `version`, whose `can` (2.56) lists every request the player knows.
Kinds of controls, shapes and settings that a player does not know are left out by it, and requests it does not know are
answered with an `error`, so an add-on can also work with older players and do less there.

### On Android (APK 1.1)

The phone app takes add-ons too: a `.so` file built for Android on 64-bit ARM (Rust's target `aarch64-linux-android`,
or the NDK's clang for C/C++), linked only against the libraries every phone has (libc, libm, libdl, liblog; link
the C++ runtime statically). An add-on built for Linux is refused by the check, since it needs Linux's own C library.
On a phone an add-on follows what is played, controls playback, has its settings in Settings → Add-ons and can
process the sound, as on a computer. An add-on that is **made for a phone too** says so with `"phone": true` in its
description (Android app 1.17): then its stage has its entry on the Library page and **Open its screen** (see "A stage on a
phone"). Everything else is offered by the desktop version only: stages not made for a phone, windows, pages, panels, and
the lines an add-on has in menus, because a phone's menus hold no add-ons (the user's rule of 2026-12-14). The remote of an
add-on that runs on a paired computer opens on the
phone too (Android app 1.16, see "A remote"): the add-on itself stays on the computer. **Install from file…**
opens the app's own file browser on the phone's storage, Browse add-ons… installs the list's `android-arm64` file,
and there is no Open add-ons folder button, because the add-ons folder is the app's own storage, which other apps
cannot open. The check runs in `libaddonprobe.so`, a small program of its own in the APK (Android starts no second
copy of an app). Android loads a library only from the app's own storage, so a file from Download or another folder is
checked as a copy there (Android app 1.17; before, **Install from file…** refused every one of them). The copy in the
add-ons folder is made read-only before it is written, because Android 14 loads code an app loads itself only from files
the app can no longer change.

### Installing, switching off and removing

Settings → Add-ons → **Install from file…** asks first, then checks the file in a process of its own (the app's own
program started with `--addon-probe`): an add-on that crashes, hangs for 30 seconds, is built for another system or
processor, has no `ump_addon_main`, was made for another version of the interface or describes itself wrongly is
refused with a sentence saying why, and the player keeps running. Only then is the file copied into the add-ons folder
(as `<id>-<8 hex digits of its SHA-1>.<ext>`, so a new version never has the name of a library still loaded) and
switched on. Installing an add-on with the id of an installed one updates it. An add-on file can also be put into the
add-ons folder by hand, as themes go into theirs (any name but the `<id>-<8 hex digits>` copies the player makes): the
player asks once, at its next start, whether to install it (the same question and check), and Settings → Add-ons lists
it under **Found in the add-ons folder** with **Install…** until it is installed; installing it turns it into the
folder's own copy. `addons.json` remembers which of these files were asked about (`asked`), so the question comes once. Each add-on has a switch (off: it is
closed at once, leaves the menus and is not started again until switched on), what it is doing (starting, running, off, or why it did not
start) and **Remove…**, which deletes its file. At most 32 add-ons can be installed; `addons.json` in the folder lists
them with their switches and settings.

If the player closes (or crashes) while it is starting add-ons, the next start switches every add-on off and says so,
so an add-on that crashes the player at start cannot keep it from opening. A file changed after it was installed is
not started ("install it again"). Each add-on that is on runs in a thread of its own, so a slow add-on never holds up
the window or another add-on.

### The interface

Everything an add-on exchanges with the player is JSON text, through two functions; new messages and requests can be
added without changing the interface, and its version (`api_version`, now 1) changes only when the structures change.
The C header is [`rust/crates/addon-api/include/ump_addon.h`](../rust/crates/addon-api/include/ump_addon.h):

```c
typedef struct UmpHost {
    uint32_t api_version;
    void *ctx;
    char *(*call)(void *ctx, const char *request);   /* a request to the player; the answer is JSON or NULL */
    void (*free_string)(void *ctx, char *text);      /* gives back the player's answers */
    void (*log)(void *ctx, int32_t level, const char *message); /* 0 info, 1 warning, 2 error */
} UmpHost;

typedef struct UmpAddon {
    uint32_t api_version;   /* UMP_ADDON_API_VERSION */
    void *state;            /* the add-on's own data, passed back on every call */
    const char *info;       /* the add-on's description as JSON, valid until close */
    char *(*handle)(void *state, const char *message); /* a message from the player; the answer is JSON or NULL */
    void (*free_string)(void *state, char *text);      /* gives back the add-on's answers */
    void (*process)(void *state, float *samples, uint32_t frames, uint32_t channels, uint32_t rate); /* "dsp": true */
    void (*close)(void *state);
} UmpAddon;

UMP_ADDON_EXPORT const UmpAddon *ump_addon_main(const UmpHost *host);
```

The player calls `ump_addon_main` once with its `UmpHost`; the add-on returns its `UmpAddon` (or NULL to refuse to
start). Text is UTF-8 with a NUL at the end; a string returned by `handle` belongs to the add-on and is given back
through its `free_string`, a string returned by the host's `call` belongs to the player and is given back through the
host's `free_string`. `handle` is called from one thread at a time, never from the window's thread, so an add-on may
take its time. `close` is the last call: the player never calls the add-on after it, and the library stays loaded until
the player quits. The host's functions may be called from any thread between `ump_addon_main` and `close`.

For Rust, the crate `ump-addon` ([`rust/crates/addon-api`](../rust/crates/addon-api)) has the same structures and a kit:
implement the `Addon` trait (`info`, `handle`, and optionally `process` and `close`) and export it with
`export_addon!(|host| MyAddon::new(host));` in a `cdylib` crate. The kit catches panics, so a panic in `handle` gives no
answer instead of ending the player. [`rust/crates/addon-example`](../rust/crates/addon-example) is a complete add-on
("Song info (example)": copies the title and artist of the chosen songs, counts the songs played, and has a page that
finds songs in the library and plays them); build it with
`cargo build --release -p ump-addon-example` and install `target/release/libump_song_info.so` (`.dylib` on macOS,
`ump_song_info.dll` on Windows). [`tests/addons/test_addon.c`](../tests/addons/test_addon.c) is the same in C, the add-on
of the player's own tests.

### The description (`info`)

```json
{
  "id": "example.song-info",
  "name": "Song info (example)",
  "version": "1.0",
  "author": "Universal Music Player",
  "description": "Copies the title and artist of songs, and counts the songs played.",
  "homepage": "https://github.com/SU2H1/Universal-Music-Player",
  "commands": [
    {"id": "copy", "title": "Copy title and artist", "for": ["songs", "albums", "playlists"]},
    {"id": "count", "title": "How many songs played?", "for": "player", "key": "N"}
  ],
  "page": true,
  "icon": "note",
  "follows": ["library"],
  "settings": [
    {"key": "separator", "label": "Separator", "kind": "text", "default": " – "},
    {"key": "limit", "label": "At most", "kind": "number", "default": 10, "min": 1, "max": 100, "help": "Songs at most."},
    {"key": "loud", "label": "Log every song", "kind": "toggle"},
    {"key": "style", "label": "Style", "kind": "choice", "choices": ["Short", "Long"]}
  ],
  "dsp": false,
  "window": false,
  "stage": false,
  "remote": false
}
```

`id` (1 to 64 lower-case letters, digits, dots, hyphens or underscores, starting with a letter or digit) and `name`
are required; `version`, `author`, `description` and `homepage` are shown in Settings → Add-ons. `commands` (at most
16, each with its own `id` of the same form and a `title`) are the entries of the Add-ons ▸ menu. `for` (2.56, a text or
a list) says whose menus: `songs` (the default), `albums`, `artists`, `album_artists`, `genres`, `years`, `composers`,
`playlists`, `moods` or `player`, the last of which are in the playback bar's **More** and are offered without a song
too. `key` (2.56, a letter, a digit or `F1` to `F12`) runs the command with Ctrl+Alt and that key (Cmd+Option on a Mac)
for the songs selected, else for the song playing; Settings → Add-ons names it. `settings` (at most
32, each with its own `key`, a `label` and a `kind` of `text`, `number`, `toggle`, `choice` or, since 2.56, `file`,
`folder`, `colour` (`#rrggbb`), `secret` (a password, whose letters are not shown), `note` (its `label` is a text to
read) or `button` (its message is an `input` with `"in": "settings"`); `choice` needs
`choices`, `number` may have `min` and `max`, any may have `default` and `help`) are drawn by the player; a value that
does not suit its setting falls back to the default. The settings are kept as they are in `addons.json`, passwords
too. `dsp` (default `false`) set to `true` says that the add-on
processes the sound, so the player calls its `process` (see below). `scene` (default `false`) set to `true` says that it
answers the `album` message with a scene (see "Scenes"). `window` (2.42, default `false`) set to `true` says that it has a
window of its own, which Settings → Add-ons opens with **Open…** (see below). `stage` (2.44, default `false`) set to
`true` says that it has a screen of its own, which its own entry in the sidebar and on the Library page (2.46, named as the add-on) and Settings → Add-ons ▸ **Open its screen** open (see "A stage"). `icon` (2.52) names what that entry wears, one of the icons listed under "Icons" (`clock`, `flame`, `note`, `sparkle` and `video` before 2.56; without one a microphone, or a note for an add-on that has a page and no screen). `page` and `side` (2.56, default
`false`) set to `true` say that it has a page of its own, which its entry in the sidebar then opens instead of a stage,
or a panel beside the pages (see "A page and a panel"). `remote` (2.60, default `false`) set to `true` says that paired
phones and computers can work it from afar (see "A remote"). `phone` (Android app 1.17, default `false`) set to `true` says
that its stage suits a phone too (see "A stage on a phone"). `follows` (2.56) lists what it is told changes of: `library`,
`queue`, `likes`, `playlists`, `history`, `player`, `theme`, `page` and `seek` (see `changed` below). A description that breaks these rules is refused
at install with the reason.

### The player's messages (`handle`)

| `type` | Sent | Other fields |
| --- | --- | --- |
| `start` | once, first | `settings` (the add-on's settings), `player` (the player's version), `language` (the player's language: `en` or `ja`) |
| `settings` | when the user changes one of its settings | `settings` |
| `playback` | when a song starts, pauses or stops, or another song starts | `state` (`playing`, `paused`, `stopped`), `song` (a song, or null), `position` (seconds) |
| `command` | when the user chooses one of its commands | `id` (the command's id), `songs` (the chosen songs), and in the menu of an album and so on (2.56) `of`: `{"of": "albums", "id", "name"}`, as `library` names them |
| `page`, `side` (2.56) | when its page or panel opens, gets another size, wants to be told (`every`) or is closed | `event` (`open`, `size`, `tick`, `closed`), `width` and `height` (the room it has, in points) |
| `changed` (2.56) | when something it `follows` has changed, at most four times a second | `what`: a list of the names; `position` (the new second) for `seek`, when the user moved in the song |
| `key` (2.56) | when a key is pressed or let go of that its stage, page, panel or window asked for (`keys`) | `key` (its name), `in` (`stage`, `page`, `side` or `window`), `down` (`false`: let go of), `again` (it is held) |
| `done` (2.56) | when the user has answered the player's question for `change_tags` or `save_lyrics`, and it is carried out | `call`, `saved` and `failed` (how many songs; both 0: the user said no) |
| `album` | when the user clicks an album's cover (only to the first running add-on with `"scene": true`, on the desktop) | `title`, `artist`, `songs` (the album's songs, in order) |
| `window` (2.42) | when the user presses Open… in Settings → Add-ons, or closes the window | `event` (`open` or `closed`; 2.56, only for a window with `every` or a `picture`: also `size` and `tick`, with `width` and `height`) |
| `stage` (2.44) | for every picture of its screen while that is open, and when the user closes it | `event` (`frame` or `closed`) and the fields under "A stage" |
| `remote` (2.60) | when a paired phone or computer shows its remote: for each picture there, with what the user did | the fields under "A remote" |
| `input` (2.42) | when the user does something in its window or on its screen | `key` (the control's), `value` (below), `moving` (2.47, only of a `slider` in a picture: `true` while it is dragged), `in` (2.56: `page`, `side` or `settings`, when it was not in the window or on the stage) |
| `idle` (2.52) | when a song has played for as long as the add-on asked with `idle_after` and nobody has touched the player (see "A stage that comes by itself") | `seconds` (those it asked for) |
| `transition` (2.42) | when a transition it asked for is set, begins to be heard, is dropped or cannot be made | `state` (`set`, `started`, `cancelled`, `refused`, `failed`), `song` (the one gone over to), `error` (why, in the player's language, for the last two) |

A song is `{"path", "title", "artist", "album", "album_artist", "genre", "composer", "year", "track", "disc",
"duration"}` (a file that is not in the library has only `path` and `title`; since 2.65 `genre` also has the genres its
album has on Wikipedia, unless the user turned that off, so do not write it back with `change_tags`). The answer to `album` is a scene (see
"Scenes"). The answers to `command`, `window` and `input` are read too: an object with `notice` or `error` (a sentence shown in a message box with the add-on's name) and/or `clipboard` (text
put on the clipboard) and/or `window` (below). Of an add-on with a window the answers to `playback`, `settings` and
`transition` are read too, but only for `window`, and only while it is open. The answers to `command`, `input` and `idle` may also
hold `stage` (see "A stage") and `play`: a song's path or a list of them, which the player plays from the first on.
Other answers can be NULL.

Since 2.56 the answer to any message may hold `page` and `side` (below), `note` (a short text at the top of the window
that goes by itself) and `progress`: `{"text": "Fetching covers", "value": 0.3, "stop": "enough"}` puts a row into the
list of what the player does in the background, with a × when there is a `stop` (an `input` with that key tells that it was
clicked), and `false` takes it away. An answer to a message that the user did not cause (`changed`, `playback`, `tick`
and so on) changes what is open, but opens nothing. To show something at another time, from a thread of its own for
instance, an add-on makes the request `show`.

### The add-on's requests (`UmpHost::call`)

A request is `{"call": "<name>", ...}`; the answer is JSON (an object with `error` when the request was wrong).

| `call` | Answer |
| --- | --- |
| `version` | `{"api": 1, "player": "2.7.0", "language": "en" or "ja", "system": "windows", "macos", "linux" or "android", "can": […]}` (`can`, 2.56: every request this player knows) |
| `now_playing` | `{"state", "song", "position"}`, as the `playback` message |
| `settings` | the add-on's settings |
| `play_pause`, `play`, `pause`, `next`, `previous` | `{"ok": true}`; the player carries it out at its next frame |
| `transition` (2.42, with `path`, `at`, `from`, `fade` and `leaving`) | `{"ok": true}`; a `transition` message says whether it was set (below) |
| `cancel_transition` (2.42) | `{"ok": true}`; the transition set is dropped |
| `play_song` (2.44, with `path`) | `{"ok": true}`; the song is played from its beginning |
| `song_data` (2.44, with `path`) | `{"lyrics", "ffmpeg"}`: the song's synced lyrics as LRC text (from its `.lrc` file, else from inside it; empty without any) and the path of the player's FFmpeg, for an add-on that reads the sound itself. A song of another computer's library (since Android app 1.17 and the desktop version after 2.60) has an `http` address as its `path`, which FFmpeg reads like a file; its lyrics are asked of that computer, so ask from a thread of your own, and `lyrics_error` then says why it could not be asked |
| `microphone` (Android app 1.17, with `ask`) | `{"allowed": true or false}`: whether the phone lets the player hear its microphone, which an add-on's own library can then open. `ask`: `"once"` asks the user for it unless they were asked before, `true` asks again (for a button; where Android no longer asks, its settings of the app open), and without `ask` nobody is asked. The answer does not wait for the user's: ask again a moment later. A computer always answers `true` |
| `sound_position` (2.44) | `{"path", "position"}`: the song and the second of the first sample given to `process` in the call going on |
| `sound_active` (2.44, with `active`) | `{"ok": true}`; `false` leaves the add-on out of the sound until it says `true` (see "Processing the sound") |
| `seek` (2.47, with `position`) | `{"ok": true}`; the song that plays or is paused goes to that second |
| `full_screen` (2.47, with `on`) | `{"ok": true}`; the window fills the screen, or is a window again (only while the add-on's screen is open) |
| `idle_after` (2.52, with `seconds`) | `{"ok": true}`; an `idle` message comes when a song has played for so long (1 to 86,400) without a touch. 0 ends it, and so does the add-on's end; ask again at every `start` |
| `sound_outputs` (2.50) | `{"outputs", "output"}`: the names of the output devices there are now, `""` (the system's default) first, and the one chosen (`""`: the system's default; one that is not in the list is not connected). Listing them can take a moment: ask from a thread of your own rather than for every picture |
| `sound_output` (2.50, with `output`) | `{"ok": true}`; the sound comes out of that device from now on: one of `outputs`, as if the user had chosen it under Settings → Playback → Output device |
| `restart_sound` (2.44) | `{"ok": true}`; the song goes on at its second with the sound processed anew, so that a change is heard at once instead of after the two seconds decoded ahead |
| `save_settings` (2.44, with `settings`) | `{"ok": true}`; the add-on's settings are saved as if the user had changed them |
| `notify` (with `text`) | `{"ok": true}`; the text is shown in a message box with the add-on's name |
| `folders` (2.56) | `{"data", "addons"}`: a folder for the add-on's own files, which stays when the add-on is updated or removed, and the add-ons folder |
| `cover` (2.56, with `path` and `size`, 16 to 1,024) | `{"file"}`: a PNG picture of the song's cover (empty: it has none), in the add-on's own folder. It is read from the song each time: ask from a thread of your own for many |
| `pixels` (2.56, with `name`, `width`, `height` and `address`) | `{"ok": true}`; hands over a picture for the shape `image`. `address` is that of `width` × `height` × 4 bytes in memory (red, green, blue, opacity), as a number; the player copies them before it answers. At most 4,096 points a side and 32 pictures; the same name again changes it, the width 0 takes it back. In Rust: `host.pixels(name, width, height, &bytes)` |
| `sound_now` (2.56, with `bands`, at most 256, and/or `samples`, at most 8,192) | `{"path", "position", "rate", "peak", "rms", "bands", "left", "right"}`: what is heard at this moment, before the equalizer and the volume: how loud each side is (0 to 1), how loud each of the `bands` from 30 Hz to 18 kHz is (in dB, 0 to -100), and the last `samples` of each side. `rate` is 0 when nothing is heard |

These answer at once. The following ones go through the player's window.

#### The rest of the player (2.56)

These requests are carried out by the player's window between two of its pictures, and the add-on waits for them, as a
rule for some hundredths of a second. They are answered with an `error` when the window does not take them on within five
seconds, when they are made while the player starts, and within `process`, which must not wait. An add-on that processes the
sound makes them from a thread of its own, or from `handle` without holding what `process` needs: with the Rust kit
`process` waits while `handle` runs.

| `call` | What it does, and its answer |
| --- | --- |
| `library` | a part of the library. `of`: `songs` (the default), `albums`, `artists`, `album_artists`, `genres`, `years`, `composers`, `playlists` or `moods`; `query`: words that must occur in the names; `in`: `{"of": "albums", "id": …}`, only the songs (or albums) of that album, genre, playlist and so on, or of `liked` or `disliked` without an id; `sort` (songs): `title`, `artist`, `album`, `year`, `added`, `plays`, `duration` or `path` (else the library's own order), `down`: `true` for the other way round; `from` and `count` (100, at most 1,000). Answer: `{"of", "total", "from", "items", "revision"}`; `revision` is another number once the library has changed |
| `songs` (with `songs`) | `{"items"}`: these songs with all the library knows of them |
| `history` (with `since`, `until`, `from`, `count`) | `{"total", "from", "items"}`: what was played, the newest first: `path`, `title`, `artist`, `album`, `started` (seconds since 1970), `seconds` (how long it was heard), `duration` and `counted` (it counts as a play in Your Stats) |
| `queue` (with `from`, `count`) | `{"name", "song", "total", "from", "up_next"}`: the song playing and those that follow |
| `player` | how the player is set: `volume`, `muted`, `shuffle` (`off`, `songs`, `library`, `genre`, `artist` or `album`), `repeat` (`off`, `song`, `album` or `stop`), `sleep` (minutes, `"song"` for the end of this one, or null), `equalizer` (`on`, `preset`, `presets`), `output`, `bit_perfect`, `page`, `theme` (`name`, `names`, `colours`), `width` and `height` of the window, `songs` (how many) and the library's `folders` |
| `play_songs` (with `songs`) | plays them in this order; `start`: from this one on, `shuffle`: `true` or `false` (else as the player is set), `name`: what Up Next calls the list |
| `queue_songs` (with `songs`) | puts them at the end of Up Next, or with `"next": true` right after the song playing |
| `change_queue` | `do`: `jump` or `remove` with `at` (a place in `up_next`), `move` with `at` and `to`, or `clear` |
| `set_player` | any of `volume` (0 to 1), `muted`, `shuffle`, `repeat`, `sleep`, `equalizer` (`{"preset", "on"}`) and `theme`, as `player` gives them; the answer is how the player is set then |
| `rate` (with `songs`) | `as`: `like`, `dislike` or `none` |
| `playlist` | `do`: `create` (with `name` and `songs`; the answer has its `id`), `add` (with `id` and `songs`), and only for playlists the add-on made itself `remove`, `set` (these songs instead of the others), `rename` and `delete` |
| `go_to` | opens a page: `of` and `id` as in `library` (`songs`: the song's album), or `page`: `now_playing`, `back` or a name `player` gives as `page`; or searches for `search` |
| `play_address` (with `address`) | plays an `http(s)` address or a file outside the library, such as a web radio, with the `title`, `artist`, `album`, `cover` (an address or a file) and `duration` given; `"queue": true` puts it at the end of Up Next |
| `address_info` (with `address`) | what is played from that address now: any of `title`, `artist`, `album`, `cover` and `duration` |
| `show` | shows what an answer of the add-on can hold (`page`, `side`, `window`, `stage`, `note`, `progress`, `notice`, `clipboard`) |
| `ask` (with `key`, `text`, `yes`, `no`) | asks the user in the player's own window; an `input` message with that key brings `true` or `false` |
| `change_tags` (with `changes`: `[{"path", "tags": {"title": "…"}}]`) | asks the user, then writes the tags as Edit Info does, never the sound. The tags: `title`, `artist`, `album`, `album_artist`, `genre`, `date`, `track`, `disc`, `composer` and `comment` (an empty text removes one). A `done` message tells the end |
| `save_lyrics` (with `path` and `text`, plain or LRC) | asks the user, then saves the lyrics as Paste Lyrics does. A `done` message tells the end |
| `get_lyrics` (with `songs`) | puts the songs into the player's own queue for lyrics |
| `delete_songs` (with `songs`) | asks the question of Delete Song…, whose answer moves the files to the bin |

A song in these answers is what the messages hold, and from `library` and `songs` also `codec`, `sample_rate`, `bits`,
`channels`, `bit_rate`, `lossy`, `size`, `added` (seconds since 1970), `album_id`, `liked`, `disliked`, `plays` and
`moods`. An album is `{"id", "title", "artist", "year", "genre", "songs", "duration", "cover"}` and the others are `{"id",
"name", "songs", "duration", "cover"}`, where `cover` is a song whose cover it wears. `songs` in a request are paths, or
songs as the player gives them.

The player's rules hold for add-ons too. It asks the user before it writes into a song's file or deletes one, in its own
words and with its own buttons, and an add-on has at most three questions waiting. Songs of another computer's library
are not changed. A web service that the player already asks must not be asked by an add-on as well, because their limits
are for all of a user's requests together: **LRCLIB** through `get_lyrics`, and **MusicBrainz** and the Cover Art
Archive not at all. For any other service an add-on keeps that service's rules, waits when it is told to, names itself in
its `User-Agent`, and sends neither paths nor file names. Where a song was played (Settings → Privacy) is not given to add-ons.

#### A page and a panel (2.56)

A page stands where the player's own pages do, between the sidebar and the playback bar; a panel stands at the right of
whatever page is open, as Up Next does. Both are made of the controls of a window (next section), in an answer's
`page` or `side`: `{"page": {"title": "Radio", "controls": […]}}`. The add-on keeps neither: it is told `open` with the room
there is, answers with all of it, and answers every `input` and `size` again with all of it as it is then.

* `"page": true` in an answer to something the user did opens the page, `false` leaves it; `side` the same. A page that is
  answered with at once is opened as it is. The user opens the page from the sidebar or the Library page, and the panel
  from Settings → Add-ons ▸ **Show its panel** and closes it with its ✕.
* `width` (of a panel or a window): how wide it would like to be, in points. The user can drag the panel's edge.
* `every`: the seconds (up to 60) after which it is told `tick`, for something that moves; the next one waits for the answer. Leave it
  out when nothing moves.
* `keys`: the keys it is told of while it is open and nothing is being typed: `"Space"`, `"Enter"`, `"ArrowLeft"`, `"A"`, `"F5"` and
  so on, without Ctrl, Alt, Shift or Cmd. The player does not act on them meanwhile. Esc stays the player's. A stage and
  a window may have `keys` as well.

### A window of its own (2.42)

An answer may hold `"window"`: what the add-on's window shows now. The player opens the window (one add-on's at a
time), draws it in the user's theme and keeps the rest of the app usable. `"window": false` closes it. The add-on keeps
no window itself: it answers every `input` message with the whole window as it is then.

```json
{"window": {"title": "Decks", "controls": [
  {"kind": "text", "text": "Next song", "style": "heading"},
  {"kind": "song", "key": "next", "song": null, "empty": "No song chosen yet", "choose": "Choose a song…"},
  {"kind": "waveform", "key": "leave", "song": "/music/a.flac", "label": "Leave it at", "value": 61.5, "length": 8, "fade": "out"},
  {"kind": "number", "key": "fade", "label": "Blend over", "value": 8, "min": 0, "max": 30, "unit": "seconds"},
  {"kind": "buttons", "buttons": [{"key": "set", "title": "Set transition"}, {"key": "cancel", "title": "Cancel", "on": false}]}
]}}
```

| `kind` | What it is | The `value` of its `input` message |
| --- | --- | --- |
| `text` | `text`, with an optional `style`: `heading`, `weak` or `error` | none is sent |
| `song` | the `song` (its path, or null) with its cover, title and artist; `empty` is shown without one. With `choose`, a button of that name opens the player's list of songs with a search box. | the song chosen |
| `waveform` | the waveform of `song` with a marker at the second `value`, which the user clicks, drags or types; `length` seconds from the marker on are drawn as a fade that falls (`"fade": "out"`) or rises (`"in"`). While the song plays, a line shows where it is. | the second |
| `number` | a slider from `min` to `max`, by `step` (2.56) at a time | the number |
| `choice` (2.44) | a list to choose from: `choices` and the chosen `value` | the text chosen |
| `file` (2.44) | a file on the computer: `value` (its path, or empty), a button named `choose` for the system's dialog, `types` (the endings it offers, such as `["jpg", "mp4"]`) and `none`, the name of no file | the path, or an empty text |
| `buttons` | a row of at most 8 `buttons`, each with `key` and `title`; `"on": false` greys one out | `true`, with the button's key |
| `toggle` (2.56) | a switch that is on or off (`value`) | `true` or `false` |
| `field` (2.56) | a text to type (`value`), `hint` while it is empty, `lines` high (1), `secret` (its letters are not shown), `focus` (ready to type in when it appears) | the text at every letter; Enter sends it once more with `"entered": true` |
| `colour` (2.56) | a colour, `#rrggbb` | the colour |
| `folder`, `save` (2.56) | as `file`: a folder, or a file to be written under a name (`name`: the one offered) | the path |
| `list` (2.56) | rows, each with its `key`, a `title`, a `line` below it, an `end` at its right, the `song` or `image` file whose picture it shows, and `selected`; at most 10,000, of which only those in sight are drawn. `height` makes it scroll by itself; `menu` holds buttons for a row's right-click menu | `{"row": key, "do": "click"}`, `"open"` (a double click, after a `click`) or the key of the menu's button |
| `cards` (2.56) | the same as cards with a large picture, `width` points wide (160) | as `list` |
| `picture` (2.56) | a picture `height` points high and as wide as there is room, made of a stage's `shapes` (below); what they send comes as it does from a stage | none itself |
| `progress` (2.56) | a `label` and how far it is: `value` from 0 to 1 (left out: it is not known) | none is sent |
| `line`, `space` (2.56) | a line across, or `height` points of room | none is sent |
| `row` (2.56) | at most 8 `controls` side by side (no further `row`); `shares`: how wide each is beside the others, such as `[1, 2]` | those of its controls |

A window holds at most 200 controls (40 before 2.56). A control of a kind the player does not know is left out, so an add-on can use kinds
of newer players. A value the user drags is sent once they let go. A window is 620 points wide or as wide as its `width` says (2.56).

### A stage (2.44)

A stage is a picture over the whole player that the add-on composes while a song plays, with a bar below that the player
draws: play and pause, the position, the song, full screen, ✕ and the add-on's own controls. The Karaoke add-on's screen
is one. A phone offers the stage of an add-on made for one too (see "A stage on a phone").

`"stage": true` in the answer to a `command` or an `input` opens it, `"stage": false` closes it, and so do Esc and ✕. The
user can also open it from the sidebar or the Library page (2.46), with or without a song playing: without one the
message below has no `song`.
Until then the player asks for one picture after the other, at most one at a time, with the message

`{"type": "stage", "event": "frame", "width": 1280, "height": 702, "song": {…}, "state": "playing", "position": 61.52, "duration": 243.1, "ended": false}`

(sizes in points, `position` the second that is heard now) and draws the `stage` of the answer:

```json
{"stage": {"hold": true, "background": {"file": "/videos/sea.mp4", "dim": 0.3}, "shapes": [
  {"kind": "rect", "x": 40, "y": 30, "w": 1200, "h": 190, "round": 10, "fill": "#101226c0"},
  {"kind": "path", "points": [60, 120, 90, 118, 120, 96], "line": "#4fd8ff", "thick": 3},
  {"kind": "text", "x": 640, "y": 60, "w": 400, "size": 20, "align": "center", "fill": "#ffffff", "text": "Section 1"},
  {"kind": "lyric", "x": 80, "y": 420, "w": 1100, "size": 60, "from": "#ffffff", "to": "#2f9bff", "edge": "#101226", "runs": [
    {"text": "空", "ruby": "そら", "fill": 1}, {"text": "に", "fill": 0.4}]}
], "controls": [{"kind": "number", "key": "vocals", "label": "Vocals", "value": 0, "min": 0, "max": 100, "unit": "%"}]}}
```

| `kind` | Fields |
| --- | --- |
| `rect` | `x`, `y`, `w`, `h`, `round` (the corners), `fill` and/or `line` with `thick` |
| `circle` | `x`, `y` (its middle), `r`, `fill` and/or `line` with `thick` |
| `path` | `points` (x and y in turn, at least two points), `line`, `thick` |
| `text` | one line of `text`: `x` (where it begins, its middle or its end, as `align` says: `left`, `center` or `right`), `y` (its middle), `w` (it is made smaller to fit), `size`, `fill` |
| `lyric` | a line with outlined letters, placed as `text`: `runs`, each with its `text`, the small reading above it (`ruby`) and how much of it is filled (`fill`, 0 to 1), from the colour `from` to `to`, outlined in `edge` |
| `words` (2.56) | text over several lines: `x`, `y` (its top), `w`, `size`, `align`, `fill`, `bold`, `lines` (at most so many, the last one ends with …) and `turn` (degrees) |
| `fade` (2.56) | a rectangle that goes from the colour `from` at its top to `to`; with `across` from its left |
| `image` (2.56) | a picture in `x`, `y`, `w`, `h`, `round`: the `file`, or the `pixels` handed over under that name; `fit`: `contain` (whole, the default), `cover` (cut to fill) or `stretch`, `alpha` (0 to 1) and `turn` (degrees around its middle). A file is read once: give a changed one another name |
| `icon` (2.56) | one of the player's icons around `x` and `y`: its `name` (see "Icons"), `size`, `fill`. Over a `button` it makes one that looks like the player's own |
| `area` (2.56) | a part where the add-on follows the pointer itself: `key`, `x`, `y`, `w`, `h`, `hand` (the pointer is a hand there) and `wheel` (the wheel too). Its `input` is `{"do", "x", "y"}` from its top left corner: `down`, `move`, `up`, `leave`, or `wheel` with `by` |
| `video` (2.57) | the place of the song's own music video: `x`, `y`, `w`, `h` (see "The song's music video"). On a stage only |

Positions are points from the top left corner, colours `#rrggbb` or `#rrggbbaa`, and later shapes lie over earlier ones
(at most 2,000, a path at most 4,000 points). A window's or page's `picture` (2.56) is made of the same shapes, those of the next section too. `background` is a picture or a video (played without its sound, over and
over), made darker by `dim`; without a `file` it is the song's cover out of focus. With `"follow": true` (2.57) the video is where the
song is: at the song's own second, also after a jump, standing while the song is paused, and from its beginning again where
it is shorter than the song (the cover stays until its first picture is there). It is for the song's own music video: when the
user has given the song a video file, the message for each picture names it as `video_file` (2.57). `controls` are those of a window (at
most 200, 40 before 2.56), without `song` and `waveform`, and what the user does with them comes as `input`. `hold` keeps the stage at the
end of a song (`ended` is then `true`) instead of going on to the next. Shapes of a kind the player does not know are left
out. `"songs": {"key": "song", "title": "Choose a song to sing"}` (2.46) shows the player's own list of the library's songs
with its search box over the picture, under that title; the song clicked comes as `input` with that key and the song as
its value (as a window's `song` control sends it), and the add-on plays it with `play_song` when it is ready. A player
before 2.46 leaves it out. Answer quickly: the picture is as smooth as the answers.

#### Icons

The names for an add-on's `icon` and for the shape `icon` (2.56): `play`, `pause`, `next`, `previous`, `shuffle`, `repeat`, `repeat_one`, `heart`, `heart_filled`, `thumb_down`, `speaker`, `speaker_muted`, `lyrics`, `up_next`, `equalizer`, `clock`, `person`, `people`, `albums`, `note`, `genres`, `gear`, `check`, `search`, `back`, `more`, `folder`, `playlist`, `calendar`, `composer`, `chart`, `library`, `chevron_up`, `chevron_down`, `close`, `tiles`, `list_view`, `filter`, `mood`, `tempo`, `sparkle`, `video`, `refresh`, `map`, `pin`, `full_screen`, `exit_full_screen`, `plus`, `microphone`, `network`, `phone`, `computer`, `info`, `book`, `home`, `lock`, `unlock`, `trash`, `flame`.

#### A screen that is all the add-on's own (2.47)

With `"bar": false` in the `stage` the player draws neither the bar nor the `controls`: the picture fills the window, and the
add-on puts in it what the user works with, in its own look. The Karaoke add-on does this. These shapes are for it
(they also work above a bar):

| `kind` | Fields | Its `input` message |
| --- | --- | --- |
| `button` | `key`, `x`, `y`, `w`, `h`, `round`, `fill`, `over` (the colour laid on it under the pointer), `tip` (what it does, shown there and read by screen readers). Draw its text or sign after it. With `files` (endings such as `["jpg", "mp4"]`) it opens the system's dialog for a file | `value` `true`, or the file's path |
| `slider` | `key`, `x`, `y`, `w`, `h` (the line's), `value` (0 to 1), `fill` (up to the value), `back` (after it), `tip` | `value` (0 to 1) and `moving` |
| `field` | a line to type in: `key`, `x`, `y`, `w`, `h`, `size`, `fill` (the letters), `value`, `hint` (shown while it is empty), `focus` (ready to type in when it appears) | the text as it is typed |
| `scroll` | a part that scrolls: `key`, `x`, `y`, `w`, `h`, `long` (how high all of it is) and its own `shapes`, measured from its top left corner; not inside another `scroll` | none; the next picture's message says how far it was moved |
| `cover` | `x`, `y`, `w`, `h`, `round` and `song` (a path): the song's cover | none |

#### The song's music video (2.57)

A song can have a music video of its own, which the user gives it with a right-click on **Watch Music Video**: an address, for
one of YouTube or another site, or a video file. The message for each picture says so in `video`:

| `video` | |
| --- | --- |
| `none` | the song has no address of a video, or this computer cannot show one inside the player (Linux) |
| `ready` | it has one; the shape `video` shows it |
| `loading`, `shown` | it is on the picture, and does not run yet, or runs |
| `failed` | it could not be shown; go on without it (until the stage is opened again) |

The shape `video` gives it its place, and the player does the rest: it plays, pauses, moves and repeats with the song, always
without its sound. It is a view of the system that lies **over** every other shape, so leave its place free, and it has to be
200 points high or more and wholly inside the picture (YouTube wants both; a smaller one is left out). A picture without
the shape pauses and hides the video. Whatever the player draws over it, such as a menu or a tooltip, hides it meanwhile.

A `path` with `fill` is a filled shape (without dents), and `text` with `"cut": true` ends with … instead of becoming smaller.
Every `key` may stand only once in a picture. The message for each picture then also holds `full_screen` and, for the parts
that scroll, `"scroll": {"songs": 320}`.

A list of songs in the add-on's own look: `"find": {"query": "sea", "from": 30, "count": 40}` in the `stage` asks for the
library's songs that match the words, by title (all of them without words), and the next message brings them as
`"songs": {"query": "sea", "from": 30, "total": 96, "list": […]}`, at most 200 at a time. Ask only for those in sight and
make the `scroll` as long as `total` needs.

Esc always closes the screen. Give it a button that closes it too (answer its `input` with `"stage": false`); if the add-on
stays silent for five seconds, the player shows a button of its own.

#### A stage that comes by itself (2.52)

An add-on with a stage can show it while a song plays and nobody uses the player, as the Idle screen add-on does. It asks
with `{"call": "idle_after", "seconds": 180}` and is sent `{"type": "idle", "seconds": 180}` once nobody has moved the
pointer over the player, clicked, scrolled or typed there for so long while a song played. `"stage": true` in its answer opens the
stage; any other answer leaves the player as it is until it was touched again. The message does not come while one of
the player's windows or menus or another stage is open, or while the player's window is hidden or minimised. When
several add-ons ask, the one with the shortest time is told.

Such a stage goes at any touch, which does nothing else in the player, and three seconds after the music has ended. It
stays while the song is paused. Opened by the user, the same stage stays until it is closed, as every other.

The message for each picture says how it came and what the user does:

| Field | |
| --- | --- |
| `by_idle` | `true` when it came by itself |
| `untouched` | the seconds since the user last moved the pointer, clicked, scrolled or typed. Show what can be clicked only while this is small |
| `in_front` | whether the player's window is the one the user works in. Ask for `full_screen` only then, or the picture covers the window of another program they are looking at. The window is as before once the stage is closed |

Three fields of the `stage` are for a picture that stays for a long time:

| Field | |
| --- | --- |
| `every` | the seconds until the next picture is asked for (0 to 60; without it, at once). A touch, another song, a pause or another size of the window asks sooner. A video in the `background` goes on by itself in between |
| `awake` | `true`: the display does not switch itself off, and the screen saver stays away, while a song plays |
| `pointer` | `false`: the pointer is not shown over the picture |

#### A stage on a phone (Android app 1.17)

With `"phone": true` in the description a phone offers the stage too, from the Library page and Settings → Add-ons. It is
the same stage with the same messages; what differs is the phone:

* `width` and `height` are the place between the phone's status bar and its own buttons, about 360 to 450 points wide and
  700 to 900 high, or the other way round when the phone lies on its side. The picture is drawn on beyond its edges, so a
  background that begins at -200 and is 400 points larger fills the whole display. While the keyboard is up, the `height`
  is what it leaves free.
* A finger is larger than a pointer: make what is tapped 44 points high or more. There is no Esc and no keyboard; `tip`s are
  read by screen readers only.
* The phone's back gesture closes the stage. With `"back": "a key"` in the `stage` the add-on is told instead, with the
  `input` of that key: say so while something of its own is open, such as a sheet or a page after the first.
* `"awake": true` keeps the display on also while no song plays (a phone's goes off after some seconds). Say it only while
  the user looks and does not touch, such as while a song is sung.
* The player asks for no picture while it is not on the display (another app is open, or the display is off): stop
  listening to the microphone then.
* `full_screen`, `idle_after` and the shape `video` do nothing on a phone, and `controls` have little room: draw your own.

### A remote (2.60)

A remote is a screen of the add-on's on a paired phone or another computer, with which the user works the add-on on the
computer it runs on: with the Karaoke add-on they choose and reserve songs, change the key and skip an instrumental part
while the lyrics are on the computer. `"remote": true` in the description says that the add-on has one. Nothing is
installed on the phone: the add-on runs on the computer only, and draws there what the phone shows.

The user opens it in the Android app and in another computer's player (on the Network page and, while that computer's
library is in use, on the Library page), and in any browser on the page that **Settings → Network → Let paired computers
control this player** names, where a row above the player's own buttons names it. Only devices that were paired with the
code can open it, and only while that setting is on.

For each picture the add-on is sent

`{"type": "remote", "device": {"id": "3f…", "name": "Pixel 8"}, "width": 412, "height": 780, "language": "en", "open": true, "song": {…}, "state": "playing", "position": 61.52, "duration": 243.1, "input": [{"key": "up", "value": true}], "scroll": {"songs": 320}, "songs": {…}}`

| Field | |
| --- | --- |
| `device` | the device that asks: an `id` that stays the same for it and the `name` it was paired under. Several can be open at once, each with a picture of its own |
| `width`, `height` | the room it has, in points. Draw for a phone (about 360 to 430 wide) and for a computer's window |
| `language` | the device's language (`en` or `ja`), which may be another than the player's |
| `open` | whether the add-on's stage is open on the computer now |
| `song`, `state`, `position`, `duration` | what the player on the computer plays, as in the message `stage` |
| `input` | what the user did there since the last picture, in order: a list of `key`, `value` and `moving`, as the messages `input` of a stage. Not sent when there is nothing |
| `scroll`, `songs` | as in the message `stage` ("A screen that is all the add-on's own"): how far each part was moved there, and the songs it asked for with `find`, which are put in before the picture goes to the device |

and answers

```json
{"remote": {"background": "#0f1429", "every": 1, "notice": "Reserved", "find": {"query": "sea", "from": 0, "count": 40}, "shapes": [
  {"kind": "button", "key": "up", "x": 16, "y": 60, "w": 120, "h": 48, "round": 24, "fill": "#ffffff20", "tip": "Raise the key"},
  {"kind": "text", "x": 76, "y": 84, "w": 100, "size": 18, "align": "center", "fill": "#ffffff", "text": "Key +1"}
]}}
```

`shapes` are those of a stage. A device draws `rect`, `circle`, `path`, `text`, `words`, `fade`, `cover`, `button`, `slider`,
`field` and `scroll`; the apps draw `lyric` and `icon` too, which a browser leaves out, and what only the computer can show or do
is left out everywhere (`image`, `video`, `area` and a `button` with `files`). Nothing of the computer's files is sent but the covers
of the songs in the picture. `every` (0.2 to 60 seconds, 1 without it) is when the device asks again by itself; it also asks at once
after every touch, and nothing is sent again that has not changed. `notice` is a short text that shows there for a moment.

Beside `remote` the answer may hold what the answer to an `input` may: `play`, `notice` (then on the computer) and `stage`, whose `true`
opens the add-on's stage on the computer and brings the player's window up, also when it was minimised. The requests
(`UmpHost::call`) work on the computer as always.

* Answer within four seconds, or the device is told that the add-on is silent. The add-on is asked in turn with its other
  messages, so nothing in `handle` may take long.
* Several devices and the computer's own stage can work the add-on at the same time. Keep what a device looks at (a search, an
  open card) by its `id`, and everything else in one place for all.
* A field keeps what is typed in it while its `key` stays the same; give it another key to empty it.

### Going over to another song (2.42)

`{"call": "transition", "path": "/music/b.flac", "at": 61.5, "from": 30, "fade": 8, "leaving": "/music/a.flac"}` makes the
player go over from the song playing, at its second `at`, to `path` from its second `from`, while the one fades out and
the other in over `fade` seconds (0: at once). `leaving` (may be left out) is the song meant to be left: the transition is refused when
another one plays by then. A second request replaces the first, so a marker can still be moved. In the middle of the
fade the other song becomes the current one, and the queue goes on after it. It is refused with the reason when nothing plays, the second
has passed, the song is not in the library, or the music plays on a network player.

### Processing the sound (`process`)

An add-on whose description says `"dsp": true` and whose `UmpAddon` has a `process` function processes the sound of
every song while it is switched on: Settings → Add-ons says "Processes the sound, after the VST plugins." under its
name, and Playback info's Bit-perfect line names it, because the samples are changed. The player calls `process`
with each block of decoded samples, after ReplayGain, the equalizer, the DSP chain and the VST plugins, and before the
volume and dither; the add-ons that process the sound run in the order they were installed.

* `samples` holds `frames` × `channels` interleaved 32-bit floats (full scale is ±1.0), which `process` changes in
  place; `channels` is 2 today and `rate` is the rate the song is played at (it can change from one call to the next,
  when the next song has another rate). The block size varies.
* `process` is called from the player's decoding thread, one call at a time, possibly while `handle` runs on another
  thread. The player decodes about two seconds ahead of what is heard, so `process` must be quick and must not wait
  for long. The Rust kit makes `handle` and `process` take turns, so an add-on made with it should answer `handle`
  quickly.
* `sound_position`, asked from within `process`, says which second of which song the block is (2.44), for an add-on that
  works with a song's own data. It is ahead of what is heard.
* An add-on that only processes the sound at times (2.44) says `sound_active` `false` while it does not: the player then
  leaves it out, and Playback info's Bit-perfect line no longer names it. Every start of the player begins with `true`.
* A NaN that `process` leaves becomes silence and an infinity full scale, as for the VST plugins.
* When the user changes one of its settings, switches it on or off, or installs or removes one, the song restarts at
  its position, so the change is heard at once. Switched off or removed, the player stops calling `process` before
  `close`, and it never calls `process` before the `start` message.

### Scenes (`"scene": true`)

A scene stands where the album's page would, so the sidebar and the playback bar stay in reach; **Show album** and Esc
show the page, and another page ends the scene. The add-on answers the `album` message with `{"scene": {…}}` within
0.4 seconds (else, or without a scene, the page is shown). It draws nothing itself: a scene is made of groups of simple
shapes with key frames, and the player draws and moves them. The Vinyl player in the
[add-ons' own repository](https://github.com/SU2H1/Universal-Music-Player-Addons) is a complete example.

```json
{"scene": {
  "width": 1000, "height": 540, "play_at": 3.1,
  "groups": [
    {"keys": [{"t": 0, "x": 500, "y": 262, "alpha": 0}, {"t": 0.4, "alpha": 1}, {"t": 2.2, "x": 655}],
     "spin": {"rpm": 33.3, "from": 2.2},
     "items": [
       {"shape": "circle", "r": 148, "color": "#1b1b1d", "color2": "#0c0c0d"},
       {"shape": "cover", "size": 104, "round": true}
     ]}
  ]
}}
```

`width` and `height` are the scene's own measures, which the player fits into the room it has. `play_at` is the second at
which the player starts the album from its first song (a song of the album that plays or is paused goes on instead; left
out, nothing is played). `groups` (at most 32, drawn in their order) each have

* `keys` (at most 32, in the order of their time `t`, up to 20 seconds): where the group's origin is (`x`, `y`), its
  `scale`, `rotate` (degrees, clockwise) and `alpha` (0 to 1). A key keeps what it leaves out from the key before; between
  two keys the group moves slowly at both ends. A group that does not move can have these fields itself, without `keys`;
* `spin` (optional): the group turns with `rpm` from second `from` on, and once the album has started only while a song
  of it plays;
* `needle` (optional): from second `at` on the group turns to `from` degrees and moves on to `to` by the album's end, as a
  tonearm does; it goes back when the album is no longer played;
* `items` (at most 256 in the whole scene, drawn in their order), each a `shape` with `x` and `y` from the group's
  origin (0 when left out); `"still": true` keeps it from turning with the `spin`.

| `shape` | Fields |
| --- | --- |
| `rect` | `w`, `h`, `corner`, `color` (top), `color2` (bottom; `color` when left out) |
| `circle` | `r`, `color` (middle), `color2` (edge) |
| `ring` | `r`, `width`, `color` |
| `rings` | `r`, `inner`, `count` (at most 80), `width`, `color`: rings from `inner` to `r` |
| `sheen` | `r`, `inner`, `angle`, `width` (degrees), `color`: two opposite beams of light that fade out to their sides |
| `line` | `points` (2 to 64 pairs `[x, y]`), `width`, `color` |
| `cover` | `size`, `corner`, `round`: the album's cover, a square or a disc |
| `text` | `text`, `size`, `width` (cut off with … there), `bold`, `color`: one centred line |
| `shadow` | `w` and `h`, or `r` for a disc, `blur`, `alpha` |

A colour is `#rrggbb`, `#rrggbbaa` or one of the theme's: `text`, `secondary`, `accent`, `background`. A scene that breaks
these rules is not shown, and the log says why; numbers beyond their limits are brought back into them.

### The add-on list

Browse add-ons… (Settings → Add-ons) reads `index.json` of the repository just for add-ons,
[Universal-Music-Player-Addons](https://github.com/SU2H1/Universal-Music-Player-Addons)
(`https://raw.githubusercontent.com/SU2H1/Universal-Music-Player-Addons/main/index.json`; players up to 2.40 read
`addons/index.json` here, which stays empty), only when the window opens
or Refresh is pressed, and shows each add-on with Install, Update to … (when an older version is installed), Installed
and Remove…, or why it cannot be installed on this computer. To list an add-on, add its
source to that repository, whose README says how: its workflow builds the files and writes the entry, which looks like
this:

```json
{
  "format": "universal-music-player-addons",
  "version": 1,
  "addons": [
    {
      "id": "example.song-info",
      "name": "Song info (example)",
      "version": "1.0",
      "author": "Universal Music Player",
      "description": "Copies the title and artist of songs, and counts the songs played.",
      "homepage": "https://github.com/SU2H1/Universal-Music-Player",
      "api": 1,
      "player": "2.41.0",
      "files": {
        "windows-x64": {"url": "https://…/ump_song_info.dll", "sha256": "<64 hex digits>", "size": 123456},
        "linux-x64": {"url": "https://…/libump_song_info.so", "sha256": "<64 hex digits>", "size": 123456}
      }
    }
  ]
}
```

`id` must be the id the add-on gives in its own description, `api` the version of the add-on interface it is made
for (an add-on for another version is shown but cannot be installed), `player` the oldest version of the player it works in
(optional; an older player shows it with "Needs version …" and does not install it), and `files` has one file per computer:
`windows-x64`, `windows-arm64`, `macos-arm64`, `macos-x86_64`, `linux-x64`, `linux-arm64` or `android-arm64` (the
names of the player's packages; `android-arm64` is the phone app's, APK 1.1), each an https address with the file's exact `size` (at most 192 MB; before 2.50 at most 64 MB, and those players leave out an add-on with a larger file) and its SHA-256. `name`, `version`,
`author`, `description` and `homepage` are shown in the browser; a higher `version` than the installed one (numbers
compared as numbers) offers an update. An entry that breaks these rules is left out and counted, so one bad entry
never hides the others.

The phone's app has versions of its own, so `player`, which is the desktop's version there too, cannot say which one an
add-on needs. Its file can name the oldest version of the app it works in after the platform (Android app 1.17):
`"android-arm64 1.17.0"`. An app between 1.17 and that version shows "Needs version …"; one before 1.17 does not know
such a name and says that the add-on is not made for it, so nobody installs an add-on whose screen their app cannot
open.

Installing from the list asks the same question as Install from file…, then downloads the file for this computer,
refuses it unless its size and SHA-256 are the ones listed, checks it in a process of its own as any add-on, and
refuses it if it calls itself by another id. To try an entry before sending it, point `REALHIRES_ADDON_INDEX` at a
list of your own: an https address, or a file on your computer, whose `url`s may then also be paths relative to it.
