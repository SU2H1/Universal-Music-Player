**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.39.0

Shuffle and the playlists made for you now learn from how you listen, after what is publicly known about YouTube Music, but on your computer only: nothing about your listening is sent anywhere.

- **Shuffle follows you.** Songs you like and hear to the end come sooner, songs you keep skipping later, and songs you just heard wait a while. Skip a few songs and similar ones move back in Up Next at once; hear one to the end or like it and similar ones move forward. Every song still comes once, and songs you queued or moved yourself stay where you put them.
- **Artists and albums are kept apart** in a shuffle, so the same artist no longer plays twice in a row unless the list has little else.
- **New For You picks better.** It also looks at the mood, the tempo and the decade of your favourites, and an artist you have loved for years counts for more than one lucky song. New For You and Rediscover change every Monday.
- **The Daily Mix stays the same all day**, even while you play it. The monthly For You playlist and the Moods pages use the new ranking too.
- **Fixes:** a shuffle no longer starts with a song you dislike, "no repeats within" remembers the songs played before the app was restarted, Same genre finds every song that shares one of the song's genres, and a shuffled Repeat album no longer starts again with the song that just ended.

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
