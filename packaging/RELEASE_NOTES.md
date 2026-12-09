## What's new in 2.13.0

Your library, likes, playlists, pins, play history, themes, settings, saved results and your layout are kept.

**Music on the local network.** Play the songs of one computer on another one at home, such as a Windows PC's library on a Mac. On the computer with the songs, turn on **Settings → Network → Share my library on the local network**. On the other one, open **Network** on the Library page or in the sidebar, choose the computer, and play its albums, artists, genres, playlists or all its songs. Nothing is copied, and the songs stay the other computer's. If a computer does not show up, type the address its Settings → Network shows under **Add a computer by its address**. Other DLNA media servers on the network, such as a NAS, are listed there too, and DLNA players such as a TV can play your shared library.

**Play on a network player.** The new **Play On** button in the playback bar and the full-screen player sends the music to a network audio player at home (a UPnP / DLNA streamer, speaker, AV receiver or TV), and **This Computer** brings it back. Play, pause, seeking, Next, Previous and the volume work as usual, and songs in a format the player does not take are converted on the way. The equalizer, the DSP chain and ReplayGain are not applied on a network player.

**Control another computer's player.** One copy of the app can control another one, for example the PC connected to the stereo from a laptop. On the computer to control, turn on **Settings → Network → Let paired computers control this player** and choose **Pair a Computer…**; on the other one, open **Network**, choose it under **Players to control** and type the six-digit code it shows. Its page then shows what is playing there, with Previous, Play / Pause, Next, the position and the volume, its Up Next, and a search of its library to play, play next or add to the queue. **Remove** in Settings → Network ends a pairing at any time.

Only devices on your local network are answered, songs are named by a code instead of their file names, and all three features are off until you turn them on. The first time, your firewall may ask whether the app may accept connections: allow it on private networks.

**Fixes.** The theme tiles in **Settings → Appearance → Themes** no longer run under the scroll bar on the right. Updating the library no longer misses songs added while the app was writing other library data at the same moment.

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
