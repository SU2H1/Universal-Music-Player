**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.61.0

### Songs made from AAC are found, and go back to AAC

A lossless file that was made from an AAC file is not lossless, but **Quality Check** could only tell when AAC's encoder had left a clear cut-off in the sound. Songs of one album were called fake and genuine side by side, although all of them came from AAC. It now looks for the steps to which AAC had rounded the sound, which are still in the samples, and finds them in every song of such an album.

**Fix to real resolution** then turns such a song back into what it was: an AAC file (`.m4a`), about a fifth of the size. This is no new encoding. The values that AAC had stored are read back out of the samples and written into the new file, which is compared with the song before it takes its place. Tags, picture, lyrics, likes, playlists and plays stay with the song.

- **Your songs have to be checked again once**, because older versions did not look for this: click **Re-scan them** in the status bar of **Quality Check**. Until then the **After fix** column says so.
- What happens to the original is your choice under **Settings → Fixing**, as for every other fix. **Songs made from AAC → Keep their format** there leaves such songs lossless files.
- This is for AAC at 44.1 and 48 kHz with one or two channels. It does not work for MP3, or for songs whose volume or sound was changed after AAC; Fix leaves those as they are and says why.

How it works, and what it cannot do, is in the [README](https://github.com/SU2H1/Universal-Music-Player#songs-made-from-aac).

### Fixed

- Opening the first linked music video no longer stops the window for some seconds on Windows, and no white page flashes before it.
- The search field of an add-on can be read in a light theme.
- Add-ons that ask for a song's lyrics get those of another computer's songs too, for example Karaoke.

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
