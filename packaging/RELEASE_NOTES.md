**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.38.2

This update fixes the smaller findings of the same code review that led to 2.38.1.

- **A song that stops early says so.** When a file is damaged or cut off, its drive is taken out, or the other computer goes away in the middle of a song, playback goes on with the next song as before, and the display now says that the last one ended early and why. A click on the message opens the log.
- **Sound after unplugging a device.** When a sound device was unplugged and plugged in again, songs could run without any sound afterwards. Play now opens the device again.
- **Exclusive mode on Windows** (bit-perfect playback) asks Windows for the priority it keeps for audio, so a busy computer is less likely to make the sound click. When the device stops taking audio, the song stops with a message instead of running on in silence.
- **Scrobbling keeps your plays.** When Last.fm, Libre.fm or ListenBrainz refused one play, up to 50 plays sent with it were lost. Now only the refused one is dropped, and the log names it.
- **Sharing on the local network** refuses oversized requests, which could fill the memory of the computer that shares its library.
- Small fixes: songs with lyrics are no longer taken for instrumentals because of an "(Instrumental)" line, and an odd web address in the add-on list or an update can no longer close the app.

## Download

Pick the package for your computer, unpack it and run it (on Windows, or run the installer). FFmpeg is bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit (installer) | `UniversalMusicPlayer-<version>-windows-x64-setup.exe` | run it, then **Universal Music Player** in the Start menu |
| Windows 10/11, 64-bit (portable) | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\universal-music-player.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh`) |

Every package also contains the command-line tool, `realhires` (`realhires.exe`), next to the app. The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards) and OpenGL, which every desktop has. On Windows, keep the `ffmpeg` folder next to the two programs.

**One version, written in Rust.** Since 2.5.2 the app is built from its Rust code only. Until 2.5 every release also had a Python version; it is no longer released, and this version keeps everything it saved (library, likes, playlists, play history, themes, settings and saved results), because they are the same files. On Linux, `install.sh` replaces the Python version's menu entry and links the command-line tool as both `realhires` and `realhires-cli`.

**First launch.** The app is not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` once in Terminal.
