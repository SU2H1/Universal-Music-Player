## What's new in 2.9.0

The app now knows how genres relate, through the genre map of [Every Noise at Once](https://everynoise.com/) by Glenn McDonald: 6,291 genres, each at its place on the map. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Playlists and mixes by the map.** New For You no longer needs exactly the genre of the songs you like: the closer a song's genre lies on the map to the genres you play and like, and the more songs you know there, the higher it ranks. A mood or tempo card's page lists the songs near your genres first (a click on a column heading still sorts it). Shuffle has a new option under **Settings → Playback → Shuffle: keep to the same**, **Nearby genres (genre map)**, which keeps to the songs whose genres lie near the starting song's, so a jazz song can be followed by your bebop, cool jazz, hard bop and big band. Everything is worked out on your computer, and nothing is sent anywhere.

**Song Map.** A new page after Genres (Library page and sidebar) shows the whole map to explore: your genres in colour (a click opens a genre's page), the others in grey, or only yours with **Only genres in my library**. It has a search box with suggestions and **Did you mean** for typos, and zoom buttons.

**Exact names only.** A genre is on the map only when its name is exactly one of the map's; nothing is matched automatically. The Genres page marks every genre without an exact match with a warning sign that explains why. A field such as "rap/hip hop" is split into Rap and Hip Hop only when your library also has plain Rap or Hip Hop; "Hip-Hop/Rap" is always one genre.

**Fit the map to your library.** Right-click a genre on the Song Map to rename it on the map to your library's name, or an empty place to add a genre of your own there. **Properties…** shows the jackets of your genres that count as that genre of the map, and its **+** button includes another of yours: the map's rap can also hold your "Hip-Hop/Rap", which then loses its warning sign and counts at rap's place. **×** takes an included genre out again. The ⋯ menu exports and imports these changes (`genremap.json`).

**One Check for Updates.** Settings had the button twice; the one under About is gone, and **Check for Updates…** is on the **Settings → Updates** page.

**Typing a genre.** The Genre field of a song's Properties and the genre Rename and Merge windows suggest the map's names while you type and offer **Did you mean** for a typo. The optional **Only allow genres on the genre map** (off by default; also under **Settings → Library**) refuses genres that are not on the map.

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

The genre map of New For You, the Moods pages, the shuffle option Nearby genres and the Song Map is that of [Every Noise at Once](https://everynoise.com/) by Glenn McDonald: the 6,291 genres of its genre map page, with their places and colours, as the page stood on 2026-12-08.

On Windows and Linux the app uses the [Inter](https://rsms.me/inter/) typeface by The Inter Project Authors (SIL Open Font License 1.1; its licence is in every package). It plays sound through [cpal](https://github.com/RustAudio/cpal) (Apache License 2.0). Its VST host is its own code, written against the VST 2.4 plugin interface, without Steinberg's SDK. VST is a trademark of Steinberg Media Technologies GmbH.

The bundled FFmpeg executables are licensed separately (LGPL on Windows and Linux, GPL on macOS). See `FFMPEG-NOTICE.txt` inside the package.
