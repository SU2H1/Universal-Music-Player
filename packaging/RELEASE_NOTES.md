## What's new in 2.9.1

Fixes to the genre map of 2.9.0. Your library, likes, playlists, play history, themes, settings, saved results and your changes to the genre map are kept.

**Hip Hop/Rap is on the map.** A genre kept whole whose parts are each a genre of the map, such as "Hip Hop/Rap" (hip hop and rap) or "R&B/Soul" (r&b and soul), no longer gets the warning sign: it counts at both places on the map for New For You, the mood pages and the shuffle, and stays one genre on the Genres page. A map genre's **Properties…** shows it as "By its parts". Only exact names count, so "Hip-Hop/Rap" still needs a rename or **+ Include a Genre…**, because the map has no "hip-hop".

**Letter case and typing.** Letter case never mattered, but nothing showed it: now a name you type that is on the map in another case, such as "Trip Hop" for the map's "trip hop", is marked **on the genre map** in the Rename and Merge windows and under the Genre field of a song's Properties. **Did you mean** shows as soon as the Rename window opens for a genre that looks like a typo, and the suggestions under the Genre field float over the rows below instead of pushing them down, so the **Only allow genres on the genre map** checkbox no longer moves away from the pointer.

**Hide the warning signs.** **Settings → Library → Mark genres that are not on the genre map** (on by default) hides or shows the warning signs on the Genres page.

**Composers of one song.** A composer field with several composers, such as "常田大希、中村佳穂" or "☆Taku Takahashi, TeddyLoid", is now split like an artist field, so the song shows on each composer's page instead of on a composer of its own. Renaming one of them changes only that name.

**More links and smaller fixes.** In the song lists (a genre's page, for example) the Artist and Album cells now open the artist's or the album's page, as the Genre cell already did. The **OK** button of Properties and every other accent-coloured button has its label centred. The Song Map follows the pointer at once when you drag it, opens with your biggest genre in the middle of the view, and stays centred when you zoom out.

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
