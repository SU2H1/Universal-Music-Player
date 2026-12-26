**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.57.0

**The song plays, and its music video goes with it (Windows and macOS).** Watch Music Video now leaves your song playing, and the video runs beside it without a sound: it starts where the song is, pauses, plays and moves with it, and begins again when it is shorter than the song. No captions, and the best quality the video has (YouTube may lower it on a slow connection).

**Hear the Video.** The button above the video turns it around: the video is heard, and the song goes on in silence, so the seek bar, Play, the volume and the lyrics still work. **Hear the Song** turns it back. When the video is longer than the song, it plays to its end before the next song.

**The video goes on while you look at other pages**, in a small window that you can move and close.

**Your own video files.** Right-click **Watch Music Video** on Now Playing and choose **Music Video File…** (or **Music Video Address…** for an address or an embed code). A video file works on Linux too.

**For add-ons:** a stage can show the song's music video, which the Karaoke add-on will use.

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
