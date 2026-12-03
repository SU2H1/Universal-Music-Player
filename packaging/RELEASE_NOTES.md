## What's new in 2.5.1

An update with the first items of the 2.6 to-do list. Everything below is in both the Python and the Rust version, except the search box on every page and deleting files permanently, which are in the Rust version only (new features are built in the Rust version from now on).

**The Lyrics switch hides the lyrics.** On Now Playing, clicking **Lyrics** in the Lyrics / Up Next / Details switch while the lyrics are shown now hides them and puts the cover in the middle, as the Lyrics button of the playback bar does; click it again to bring them back. The switch stays above the cover, with no part chosen while the lyrics are hidden.

**The current line beside the cover's centre.** Synced lyrics now keep the line being sung level with the middle of the cover beside them, instead of a third from the top. With Lyrics only, the line is in the middle of the page.

**Songs without lyrics.** A song that has no lyrics now gets the same layout as an instrumental one: the cover in the middle, the title and artist under it, and a **Get lyrics** button under the artist, instead of an empty lyrics column. The next song with lyrics shows them again without a click.

**Shuffle follows your newest choice.** The **Shuffle** button of an album, artist, playlist or any other page now always shuffles that page's songs, even when another shuffle mode (such as Same artist) was chosen before.

**A search box on every page (Rust version).** Every page that lists songs or cards (All Songs, Albums, Artists, Genres, a playlist, an album's or artist's page, For You, Most Played and the others) has its own search box at the top right. It narrows only that page as you type, the header says "12 of 340 songs", Esc or × clears it, Ctrl/Cmd+F jumps to it, each page keeps its text until you quit, and Play and Shuffle play the songs shown. Case, accents and punctuation are ignored, so "weeknd" finds "The Weeknd".

**Deleting songs, and Remove from Library.** The song menus have **Remove from Library** and **Delete Song…**, the album menus **Remove from Library** and **Delete Album…**, and the Delete key in a song list asks to delete the chosen song. Delete asks first, then moves the files to the Recycle Bin or Trash with their own lyrics files, and removes song folders left empty; the song playing moves on to the next one. In the Rust version the question has a **Delete the files permanently (skip the Trash)** box, unticked each time, for removing them for good. Remove from Library keeps the file but hides the song until you bring it back in Settings → Library.

**Recently Added keeps its order.** Recently Added, the Date added column and a tab's "Days since added" now use the date a song came into the library, so an album you only edited (Properties, a cover, lyrics, Fix) no longer jumps to the top.

**Get lyrics is never blocked by the scan's lyrics.** Get lyrics now starts at once even while "Download lyrics while scanning" is working: your songs go first and the scan's carry on afterwards. The sidebar shows the scan's lyrics download ("Downloading lyrics: 12 of 340") with a × to stop only the lyrics.

**An error log.** Settings has **Show Log…** (what went wrong, with FFmpeg's whole output, the network services' retries, and the start-up facts, filtered by Errors, Warnings or Everything, with Copy and Open Log Folder) and **Copy Diagnostic Information**. The log is kept for 14 days and at most 20 MB, and keys and passwords are never written. The command-line tools gained `--log FILE`.

**A playback error in one sentence.** A song that cannot be played says why in the playback bar (the file is missing, locked by another program, in a format that is not supported, damaged, or the sound device refused it), the next song follows, and a click on the sentence opens the log at the full message.

**Play and Shuffle centred, and the pointer hidden on Now Playing.** The icon and text of the Play and Shuffle buttons are centred in them, and on Now Playing the mouse pointer hides after it has rested for 3 seconds and comes back as soon as you move it.

**Security.** A test helper that imitates the Cover Art Archive no longer builds a response header from the text of a request (flagged by GitHub's code scanning as HTTP response splitting). The app itself was not affected.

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
