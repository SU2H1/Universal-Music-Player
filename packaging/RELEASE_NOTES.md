## What's new in 2.7.0

Add-ons: the player can now be extended with programs made for it, as foobar2000 can with its components. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Add-ons.** An add-on is a program made for this player that runs inside it (a .dll file on Windows, a .dylib file on macOS, a .so file on Linux). An add-on can add commands to the songs' menus (**Add-ons ▸** in a song's menu and in the menu of several chosen songs), follow what is played, play, pause or skip songs, show notices and have settings of its own, which the player shows. **Settings → Add-ons → Install from file…** asks first, because an add-on can read and change your files, then checks it in a separate process, so a broken add-on is refused with the reason instead of crashing the player. You can also drop an add-on file into the add-ons folder (**Open add-ons folder**), as with themes: the player asks once at its next start whether to install it, and Settings → Add-ons lists it until it is installed. Each add-on can be switched off or removed, and if an add-on ever crashes the player while it starts, the next start switches add-ons off. How to write one is in docs/components.md, with an example add-on in the repository.

**Add-ons as sound effects.** An add-on can also process the sound, like a VST plugin: it changes every song's samples after the VST plugins, Settings → Add-ons says so under its name, and Playback info's Bit-perfect line names it. Changing one of its settings, or switching it on or off, is heard at once.

**Browse add-ons.** **Settings → Add-ons → Browse add-ons…** lists the add-ons of the list kept in the player's repository on GitHub, with a search box. Each one shows its description and what can be done: **Install**, **Update to** a newer version, **Remove…**, or why it cannot be installed on your computer. An add-on is downloaded only when you install it, checked against the list (its size and SHA-256), asked about first, and then checked like any other add-on before it is installed. The list is read only when you open the window or press **Refresh**. No add-ons are listed yet; authors can add theirs to the list (see docs/components.md).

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
