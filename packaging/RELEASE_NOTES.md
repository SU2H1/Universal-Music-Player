**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.62.0

### Two artists with the same name

When two artists share a name, their albums were on one page: Doja Cat's "Planet Her" on the page of Eve, the Japanese singer, because the American rapper Eve is a guest on it. Now each of them can have a page, and you do not have to edit any tags.

- **Tell them apart:** open the artist's page, right-click the album that is not theirs and choose **Different Artist with the Same Name…**. The app asks what it should call the other artist ("Eve (2)" is filled in), and the album moves to that artist's own page. If you had hidden the album, **Show 1 hidden album** under the page's counts brings it into view first.
- **They are two artists everywhere:** on Artists, Album Artists and Composers, in the search, Your Stats, shuffle and For You, each with their own photo and description.
- **Your files stay as they are:** only the app uses the new name, and your songs and albums go on showing the name in their tags.
- **Changed your mind?** **Same Artist as “Eve”** in the album's menu takes it back. **Rename artist…** changes what the app calls the other one, and choosing both artists and **Merge…** makes them one again.

To find the photo and description of the other artist, the app may also send the title and the album of one or two of their songs to MusicBrainz, together with the artist's name in the tags.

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
