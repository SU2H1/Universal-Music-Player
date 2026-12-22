**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.38.1

This update fixes seven ways in which the app could lose something of yours. Nothing looks different, and your library and settings stay as they are.

- **Playlists, likes and settings survive a damaged file.** When one of the app's own files (such as `player.json`, which holds your playlists and likes) was damaged or could not be read, for example after a power cut, the app started with an empty one and then saved over the old file. It now uses the copy it made when it last started, keeps the damaged file next to it, and tells you.
- **Songs on a drive that is not connected are remembered.** Starting the app without the drive that holds your music removed its songs from the library's index, so all of them were "Recently Added" again once the drive was back. They now return with their dates, moods and loudness.
- **Editing an MP3 keeps all its tags.** In some MP3 files, for example ones tagged by old versions of iTunes, changing one field could remove the artist, the album or the cover.
- **Editing an M4A or WAV file keeps ReplayGain and other tags.** Saving one field used to remove every tag that FFmpeg does not know.
- **Playlists edited from another computer keep all their songs.** When you changed a playlist of a PC from another computer that uses its library, songs that the other computer had not been shown were removed from it.
- **A CD taken out while it is being ripped** no longer leaves silent files marked as ripped: the track and the ones after it fail, and the window says why.
- **Files are written fully to the disk before they replace the old ones,** so a crash or a power cut cannot leave an empty or half-written song, playlist file or settings file.

Also fixed: while another computer's library was in use, trying to change a song's tags or lyrics skipped the song playing five seconds later.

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
