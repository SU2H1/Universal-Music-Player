## What's new in 2.11.0

Three new layouts with their own themes, a full-screen player and playlist covers. Your library, likes, playlists, pins, play history, themes, settings, saved results and your layout are kept, and every page and action stays reachable in every layout.

**Choose a style.** **Settings → Appearance → Layout → Style** (or **Customize Layout…**) now offers **Standard** (the layout you know), **Mainstream**, **Ethical** and **Skin Head**. Choosing a style also chooses its theme and puts the playback bar at the bottom; you can pick any other theme afterwards. Each style is also in the repository as a layout file under `docs/layouts`, ready for **Import layout…**.

**Mainstream.** The sidebar becomes a narrow rail: Library, Search and Folders at the top, a **+** that makes a playlist with a name and a cover of its own, your pinned albums, artists and playlists and then the ones you play most (artists are round), and Quality Check and Settings at the foot. A bar at the top holds the search box and the jobs under way, and the Library page gets the chips All, Music, Albums, Artists and Audiobook.

**Ethical.** The sidebar comes in sections: Music (Home, **Explore**, which opens the Song Map, For You, Moods, Recently Played, Your Stats), Collection (the library's pages, Liked and Disliked Songs, your tabs) and Playlists, each playlist with its cover and number of songs. Home shows rows of your For You mixes, the albums you played lately and the albums added lately, then your whole collection. In full screen the background takes the colour of the album cover.

**Skin Head.** No sidebar: a bar at the top holds Home, Library, the search box and **More**, which lists every other page and action. Library has the tabs Recents, Playlists, Artists, Albums and Songs (with a **Sort** menu), artists are round, song lists show each album's cover before the title, and each row of Home has **See more**.

**Full screen, in every layout.** The new button at the right of the playback bar, or at the top right of Now Playing, fills the screen with the cover (or the lyrics, with the microphone button), where the song is playing from, the title and artists as links, the controls, Up Next, Playback info and the volume. **Esc** leaves it.

**A playlist's own cover.** **Playlist Cover…** in a playlist's menu, or a click on its cover, chooses a picture of its own or goes back to the covers of its songs.

**Fonts for the themes.** While no font is chosen in Settings → Appearance, Mainstream uses your system's sans-serif font (or Helvetica Neue, Helvetica, Arial), Ethical uses Avenir Next LT Pro and Skin Head Amazon Ember when they are installed, and otherwise the same as Mainstream. These fonts are not included with the app.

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
