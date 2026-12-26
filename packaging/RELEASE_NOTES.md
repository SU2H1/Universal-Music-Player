**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.58.0

### For your phone, and other computers that use this library

These need Android 1.11.0 on the phone (or 2.58.0 on the other computer).

- **Moods are shared.** This computer's songs show their moods there too. A mood that is changed there, or one of your own that is made, renamed or deleted, is saved here.
- **Everyone has their own profile.** When this computer has several profiles, the phone asks whose likes, playlists, moods and history it should use. That can be a different profile from the one in use here, and both stay apart. **Add Profile** makes a new one here from the phone or the other computer.
- **Less mobile data.** While the phone is on mobile data, this computer sends lossless songs in a smaller version (Opus, 256 kbps), about 115 MB an hour. On Wi-Fi the songs go out exactly as they are.
- A like, or a song that was played, no longer sends the whole library list again.

### A simpler Network page

- **Your devices** is at the top, with both ways to pair: **Show a Code…** for a phone or computer that should open this library, and **Add a Computer…** for one whose library you want here.
- Under it are **Copy songs to a phone** and **Music on the local network**. Everything the page had before is still there.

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
