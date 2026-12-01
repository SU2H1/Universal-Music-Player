## What's new in 2.5.0

**For You.** The player now makes mixes for you from the songs you like, how much of each song you listen to, and the time you spend with it. Open **For You** on the Library page or in the sidebar (above Liked Songs). You get a **Favourites Mix**, **On Repeat** (what you played most in the last 30 days), **Rediscover** (songs you loved and have not played for two months), **New For You** (songs you have not played yet by artists, albums and genres you like) and a **Daily Mix** that changes every day. A song you keep skipping sinks, a song you hear to the end rises, recent listening counts more than old, disliked songs never appear, and no mix has more than a few songs by one artist. Open a mix to **Play** or **Shuffle** it, or **Save as Playlist** to keep it as an ordinary playlist. Everything is worked out on your computer; nothing is sent anywhere. A mix appears once it has at least five songs.

**The cover turns over.** On Now Playing, swipe the cover sideways, click one of the two dots under it, or press ← / → with the pointer over it: the jacket turns over like a record sleeve, and its back shows the album's songs, inside the cover's own square, over the cover mirrored and blurred. The song playing is bold; double-click a song to play it. A click on the cover now opens the album; right-click it for **Cover…**, **Change Cover…**, **Search Cover Online** and **Go to Album**.

**Covers from MusicBrainz.** **Search Cover Online** now offers **MusicBrainz…**, which finds the album on MusicBrainz and shows the covers of its releases from the Cover Art Archive (click one to see it large, then **Use this cover**), or **Google Images** as before. It is also in the menus of songs and albums.

**Your Stats and Most Played.** Every card of Your Stats now leads somewhere. Click Top song, Top artist, Top album or Top genre to open **Most Played** with that ranking; click Your biggest day to jump to that day in the calendar; the other cards open Details. Most Played has a new **Genres** ranking, a **Sort by** switch (Times played or Time listened; the number it is sorted by is highlighted), and its own period control: **Day**, **Week**, **Month**, **Year** or **All time**, with ‹ and › to step back and forward.

**Quality at a glance.** Hovering a song's Quality now shows its bit rate as well as its resolution ("24-bit/96 kHz · 2,304 kbps"), in every song list, on the playback bar's quality badge and on the Format line of Now Playing's Details.

**ReplayGain, resampling, output format and dither.** Settings → Playback has new choices for the sound. **ReplayGain** (Off, Track or Album, with a pre-amp of −12 to +12 dB and Prevent clipping) plays songs about equally loud. It reads the songs' ReplayGain tags (Opus' R128 tags too); for a song without them the player measures the loudness itself, in the background, and keeps the result in its library, and your files are never changed. **Resampling quality** (Standard, High or Very high) sets how carefully a song is converted when the device cannot play its rate, and **Resample to** can convert every song to one rate. **Output format** opens the device with 32-bit float (the default) or with 16-, 24- or 32-bit integers, the nearest format it offers otherwise, and **Dither** (Off, TPDF or Noise shaping) rounds the samples whenever the app itself converts them to integers. Dither is also used on sound devices without a float format, and bit-perfect playback dithers songs the device cannot hold.

**Playback info is a control panel.** In the Playback info window the rows **Device**, **Equalizer**, **Gapless**, **ReplayGain**, **Resampling quality**, **Output format**, **Dither** and **DSP** are controls that act at once; a control that cannot apply (the volume during bit-perfect playback, for example) is greyed out and says why.

**DSP Manager.** Shape the sound with a chain of effects that runs after the equalizer. Open it from Settings → Playback, from the DSP row of Playback info, or by right-clicking the equalizer button. Thirteen effects come with the player: Crossfeed for headphones, Stereo width, Bass boost, Treble, Compressor, Limiter, Volume leveller, Mono, Swap left and right, Balance, Subsonic filter, Echo and Gain. Add them, switch each on or off, drag them into the order you like, and set them with sliders. Save chains as presets, and export or import them to share. Anyone can write new effects as small JSON files ([docs/components.md](https://github.com/SU2H1/Universal-Music-Player/blob/main/docs/components.md) explains how). Use **Import component…** or drop the file into the components folder; the player checks every file, and no file can run a program.

**VST plugins.** You can now add VST 2.4 effect plugins to the sound. Open the DSP Manager, choose **Add VST plugin…** and pick the plugin file (.dll on Windows, .vst or .dylib on macOS, .so on Linux). Because a plugin is a program, the player asks first and tests it in a separate process; a plugin that crashes, hangs or is not a stereo effect is refused with the reason. Added plugins run after the DSP chain, in the order you set; switch each on or off, drag or move them with Up and Down, and set their controls with sliders that show the plugin's own names and values. Settings are kept between starts. VST3 plugins, instruments and the plugins' own windows are not supported. VST is a trademark of Steinberg Media Technologies GmbH.

**Tag Tools.** Right-click a song (or an album, artist, genre, year or composer), or click **Tag Tools…** in Properties. Fill tags from file names, set a field from a pattern (such as Album artist from %artist%), find and replace, change case, number the tracks, or rename the files from their tags. A preview shows every change and how many files will change before anything is written. A song's menu can work on the whole list it stands in. Renamed files keep their lyrics files, likes, playlists, colour labels, play history, moods, loudness and saved quality results. The song that is playing is never renamed, and a name that is taken gets " (2)". **Properties → All Tags…** shows every tag a file holds; in FLAC, Ogg and Opus files any field, in MP3 files the free (TXXX) fields, can be added, edited and removed.

**Merge genres by dragging.** Genres can be merged by dragging, like making a folder on a phone. On the Genres page, press a genre and move it: a see-through copy follows the pointer, and the genre under it grows a little inside a coloured ring. Let go there, and the Merge dialog opens with both genres chosen and that genre's name filled in; the confirmation says how many files will change. Let go anywhere else, or press Esc, and nothing happens. To merge several at once, select them first (Select, or Ctrl-click; Cmd-click on a Mac) and drag one of them onto the target; a badge shows how many.

**A layout of your own.** Open Settings → Appearance → Layout, or right-click the sidebar and choose **Customize Layout…**. Put the sidebar on the left or the right and drag its edge to make it wider; put the playback bar at the top or the bottom; show Now Playing's cover on the left or the right; choose comfortable or compact rows for song lists; and choose the page the app opens on: Library, the page you had open last, or any entry. In Customize Layout, tick the entries the sidebar and the Library page should show, and drag them (or use Up and Down) into the order you like. **Reset layout** goes back to the default, and **Export layout…** / **Import layout…** share a layout as a file. New playlists, tabs and entries from later versions always appear next to their neighbours, so nothing can go missing.

**Windows taskbar buttons.** On Windows, rest the pointer on the player's taskbar button: the preview now has Previous, Play/Pause and Next buttons, so you can skip or pause without opening the window.

**Close buttons.** Every window now has a close button (X) at the right of its title bar, including Properties, Acquire Metadata, Tag Tools and All Tags, and while Properties waits for an answer you copied from the browser, a small X beside its note stops waiting.

**Fixes.** On Windows you can now change the cover or the information of the song that is playing or paused; before, that song was skipped with "Access is denied". In a small window the Rust app's playback bar no longer runs under its buttons.

Everything new is in Japanese too when Settings → Appearance → Language is set to 日本語.

## Download

Pick the package for your computer, unpack it and run it. Python, NumPy and FFmpeg are bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\UniversalMusicPlayer.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| macOS 10.15+ on Intel | `UniversalMusicPlayer-<version>-macos-x86_64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/UniversalMusicPlayer` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/UniversalMusicPlayer` (optional: `UniversalMusicPlayer/install.sh`) |

**Rust version.** The same music player and command-line tool, written in Rust, with FFmpeg bundled; it shares your library, likes, playlists, play history, themes and saved results with the version above:

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-Rust-<version>-windows-x64.zip` | `UniversalMusicPlayer-Rust\universal-music-player.exe` |
| macOS 12+ on Apple Silicon | `UniversalMusicPlayer-Rust-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer-Rust` to Applications |
| macOS 10.15+ on Intel | `UniversalMusicPlayer-Rust-<version>-macos-x86_64.dmg` | drag `UniversalMusicPlayer-Rust` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-Rust-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer-Rust/universal-music-player` (optional: `UniversalMusicPlayer-Rust/install.sh`) |
| Linux ARM64 | `UniversalMusicPlayer-Rust-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer-Rust/universal-music-player` (optional: `UniversalMusicPlayer-Rust/install.sh`) |

Its command-line tool is `realhires` (`realhires.exe`) next to the app, with the same options as `realhires-cli`.

The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards), and the Rust version's app also needs OpenGL, which every desktop has. Every package also contains the command-line tool. On Windows, keep the `.pkg` files and the `_internal` folder next to the `.exe` files of the Python version, and the `ffmpeg` folder next to those of the Rust version.

**First launch.** The apps are not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` (or `/Applications/UniversalMusicPlayer-Rust.app`) once in Terminal.

## Credits

Synced lyrics come from [LRCLIB](https://lrclib.net) and the people who contribute to it, and the lyrics feature is modelled on LRCGET by tranxuanthang ([github.com/tranxuanthang/lrcget](https://github.com/tranxuanthang/lrcget)), who also makes LRCLIB. Both are MIT-licensed, and Real-Hi-Res's own lyrics code contains no code from either. Both apps credit them in the lyrics window and in the About box (Settings → About Universal Music Player). Thank you to them.

Song information comes from [MusicBrainz](https://musicbrainz.org) and the people who contribute to it (core data CC0, genres CC BY-NC-SA 3.0); the app's MusicBrainz code is its own, written against MusicBrainz's published web service, and contains no code from MusicBrainz or Picard. Covers found with Search Cover Online → MusicBrainz… come from the [Cover Art Archive](https://coverartarchive.org), a joint project of MusicBrainz and the Internet Archive; the pictures belong to their owners.

On Windows and Linux the apps use the [Inter](https://rsms.me/inter/) typeface by The Inter Project Authors (SIL Open Font License 1.1; its licence is in every package). The Python app plays sound through [miniaudio](https://github.com/irmen/pyminiaudio) (Irmen de Jong and David Reid, MIT License), the Rust app through [cpal](https://github.com/RustAudio/cpal) (Apache License 2.0). The VST hosts of both apps are their own code, written against the VST 2.4 plugin interface, without Steinberg's SDK. VST is a trademark of Steinberg Media Technologies GmbH.

The bundled FFmpeg executables are licensed separately (LGPL on Windows and Linux, GPL on macOS). See `FFMPEG-NOTICE.txt` inside the package.
