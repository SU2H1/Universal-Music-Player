**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.65.0

**Albums get their genres from Wikipedia.** An album's Wikipedia page names its genres, and the app now adds them to the genres in your files. If an album has several, all of them are added. They count everywhere: on the album's page, on **Genres**, on the **Song Map**, in the mixes and shuffle, and in **Your Stats**.

- **Only genres of the Song Map are added.** Anything else that a page calls a genre is left out.
- **No duplicates.** A genre that a song has already is not added again, also when it is written differently: "Hip-hop" and "hip hop", or "Hip-Hop/Rap". R&B and contemporary R&B count as one genre, and so do rap and hip hop.
- **Your files are not changed.** Properties still shows the genre in the file.
- **On or off:** Settings → Library → **Add the genres albums have on Wikipedia**. It is on by default, and it needs **Artist and album information from the internet**.

After the update, the app looks up the genres of the albums in your library one after another in the background, so a large library takes a while. An album without a Wikipedia page keeps the genres in its files.

**The Profiles page of Settings shows its texts in full lines again.** What stands under a profile's name (whether it is in use, its plays and minutes) was squeezed into a very narrow column and broke over many lines, although the window had plenty of room. Each text now stands in one line.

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
