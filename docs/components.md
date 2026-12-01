# Writing components for Universal Music Player

Universal Music Player can be extended with files: you write a small JSON file, put it into a folder, and the app
picks it up. Nothing you write is a program. A file can only describe something the app already knows how to do, and
the app checks every file before it uses it. This page describes the **DSP components** (sound processing, version
2.5), the **DSP chain presets** that hold a chain of them, and lists the app's other open extension points.

## The extension points

| What | File format (`"format"`) | Where the files go | How they are made |
| --- | --- | --- | --- |
| DSP components | `universal-music-player-component` | the components folder (below) | by hand, as this page describes |
| DSP chain presets | `universal-music-player-dsp-chain` | anywhere (imported into the player state) | DSP Manager → Export… |
| Custom tabs (2.3) | `universal-music-player-tab` | the tabs folder (`$REALHIRES_TABS`, else `tabs` in the data folder) | the tab window, or by hand |
| Colour themes (2.0) | `real-hi-res-theme` | the themes folder (`themes` next to `themes.json`) | Settings → Appearance → the theme editor |
| Layouts (2.5, item 11e) | `universal-music-player-layout` | anywhere (imported) | Settings → Appearance → Layout → Export layout… |
| VST plugins (2.5, item 11c) | VST 2.4 effect plugins (`.dll`, `.so`, `.vst`) | anywhere (registered in the DSP Manager) | by their makers; they are native code, so the app asks before it adds one |

The data folder is `%LOCALAPPDATA%\RealHiRes` on Windows, `~/Library/Application Support/RealHiRes` on macOS and
`$XDG_DATA_HOME/realhires` (usually `~/.local/share/realhires`) on Linux. Themes, tabs and components are read when
the app starts, after changes in the app, and when their page or window opens (the DSP Manager reads the components
folder every time it opens).

## DSP components

A **component** is one step of the DSP chain: a name, a description, parameters the user can set, and the FFmpeg
audio filters it runs, written with `{key}` placeholders for the parameters. Both versions of the player (the
Python app and the Rust app) run the chain inside the song's FFmpeg decode, so a component sounds the same in both.
The order of processing is: ReplayGain, the equalizer, the DSP chain (its entries from the top down), the VST
plugins, the volume, and dither.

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
