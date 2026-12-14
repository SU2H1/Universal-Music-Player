**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.33.0

**Artist photos and album information, ready before you open a page.** After each library update (at start, after an update or a Refresh), the app now looks up the photos and descriptions of all your albums and artists in the background, so most album and artist pages already show them when you open them. It still sends only the album's or artist's name, one request at a time, and a page you open is looked up first. Each album and artist is looked up once; what is found is kept, so later starts ask nothing again.

**Shown at the bottom of the sidebar.** While it runs, the bottom of the sidebar says "Getting artist photos and album information: 12 of 340" with a thin progress bar. Its **×** stops it until the next library update, and so does turning off **Settings → Library → Artist and album information from the internet**. Without the internet it stops by itself after a few failed lookups and tries again after the next update.

**The app slows itself down.** When MusicBrainz says it is busy, the app now spaces all its requests further apart and only slowly speeds up again, so the "the server asked to slow down" warnings in the log stop repeating. Wikipedia and Wikimedia Commons are paced the same way. A page you open while its lookup is still waiting goes first again.

**No package for Intel Macs any more.** Apple no longer makes Intel Macs, so from this version on the app is built for Macs with Apple silicon (M1 and later) only. The packages of earlier versions stay on their release pages.

## Download

Pick the package for your computer, unpack it and run it. FFmpeg is bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\universal-music-player.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh`) |

Every package also contains the command-line tool, `realhires` (`realhires.exe`), next to the app. The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards) and OpenGL, which every desktop has. On Windows, keep the `ffmpeg` folder next to the two programs.

**One version, written in Rust.** Since 2.5.2 the app is built from its Rust code only. Until 2.5 every release also had a Python version; it is no longer released, and this version keeps everything it saved (library, likes, playlists, play history, themes, settings and saved results), because they are the same files. On Linux, `install.sh` replaces the Python version's menu entry and links the command-line tool as both `realhires` and `realhires-cli`.

**First launch.** The app is not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` once in Terminal.
