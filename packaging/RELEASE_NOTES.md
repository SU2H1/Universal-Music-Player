## What's new in 2.5.2

The first release built from the Rust code only, with the next items of the 2.6 to-do list. The packages are now simply called `UniversalMusicPlayer-<version>-<platform>` (no `-Rust`), and there is no separate Python version any more (see Download below). Your library, likes, playlists, play history, themes, settings and saved results are kept.

**The back of the turned cover, cleaned up.** When you turn the cover on Now Playing over to see the album's songs, the hard line under the album's name, the band below it and the cut-off edge at the bottom are gone: the songs now fade into the blurred cover at the top and bottom of the list, and the song under the pointer no longer gets a lighter box. The album's name on the back opens the album, and each artist's name opens that artist, underlined under the pointer like the names under the cover.

**Songs without a composer or a genre come last.** On the Composers and Genres pages, the songs without a composer (or without a genre) are now a folder card at the very end, named **Songs without a composer** (**Songs without a genre**) with its number of songs, instead of an "Unknown Composer" card sorted among the names. A click opens those songs, the page's search box finds the card, and the songs without a genre can be dragged onto a genre to give them that genre.

**A new built-in theme: Mainstream.** A dark theme with a bright green accent, in Settings → Appearance → Theme, next to the eight earlier ones.

**Watch Music Video.** The song menus (also the playback bar's **…**, Your Stats and Most Played) and Up Next's right-click menu have **Watch Music Video**, and Now Playing has a small screen button right beside the title: it opens a YouTube search for the song's artist and title in your web browser. A song without a title has it greyed out.

**Refresh on the Quality Check page.** A circular-arrow button next to **Scan**, or F5 or Ctrl/Cmd+R, lists your folders again: files that are gone leave the list, new ones come in with their saved results, renamed or moved files keep theirs, and only new and changed files are scanned. Your filters, search, sorting, selection and scroll position stay, and the status line says what changed ("1 new file, 1 removed, 1 renamed, 2 changed" or "Nothing changed"). This also fixes a mix-up where the graphs of one file could be shown for another after a file was scanned twice.

**Merge into… narrows its list as you type.** The list under the name field of **Merge into…**, **Merge N genres…** (and dropping a genre onto another), and now also a composer's or year's **Rename…**, keeps only the names that contain what you type (case, accents and punctuation ignored): the exact name and the names starting with it first, then the others by number of songs, each with its number of songs. Up and Down move the highlight, Enter or a click takes it, and when no name matches exactly the first row is **New genre “…”** (**New composer**, **New year**). The name field's cursor now starts at the end of the name filled in.

Everything above also has its Japanese texts.

## Download

Pick the package for your computer, unpack it and run it. FFmpeg is bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\universal-music-player.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| macOS 10.15+ on Intel | `UniversalMusicPlayer-<version>-macos-x86_64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh`) |

Every package also contains the command-line tool, `realhires` (`realhires.exe`), next to the app. The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards) and OpenGL, which every desktop has. On Windows, keep the `ffmpeg` folder next to the two programs.

**One version, written in Rust.** Since 2.5.2 the app is built from its Rust code only. Until 2.5 every release also had a Python version; it is no longer released, and this version keeps everything it saved (library, likes, playlists, play history, themes, settings and saved results), because they are the same files. On Linux, `install.sh` replaces the Python version's menu entry and links the command-line tool as both `realhires` and `realhires-cli`.

**First launch.** The app is not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` once in Terminal.

## Credits

Synced lyrics come from [LRCLIB](https://lrclib.net) and the people who contribute to it, and the lyrics feature is modelled on LRCGET by tranxuanthang ([github.com/tranxuanthang/lrcget](https://github.com/tranxuanthang/lrcget)), who also makes LRCLIB. Both are MIT-licensed, and Real-Hi-Res's own lyrics code contains no code from either. The app credits them in the lyrics window and in the About box (Settings → About Universal Music Player). Thank you to them.

Song information comes from [MusicBrainz](https://musicbrainz.org) and the people who contribute to it (core data CC0, genres CC BY-NC-SA 3.0); the app's MusicBrainz code is its own, written against MusicBrainz's published web service, and contains no code from MusicBrainz or Picard. Covers found with Search Cover Online → MusicBrainz… come from the [Cover Art Archive](https://coverartarchive.org), a joint project of MusicBrainz and the Internet Archive; the pictures belong to their owners.

On Windows and Linux the app uses the [Inter](https://rsms.me/inter/) typeface by The Inter Project Authors (SIL Open Font License 1.1; its licence is in every package). It plays sound through [cpal](https://github.com/RustAudio/cpal) (Apache License 2.0). Its VST host is its own code, written against the VST 2.4 plugin interface, without Steinberg's SDK. VST is a trademark of Steinberg Media Technologies GmbH.

The bundled FFmpeg executables are licensed separately (LGPL on Windows and Linux, GPL on macOS). See `FFMPEG-NOTICE.txt` inside the package.
