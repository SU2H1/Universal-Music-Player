**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.54.0

### Music videos have sound, and play in place of the cover

On Windows and macOS. On Linux a video still opens in your web browser.

- **Videos have sound with bit-perfect playback.** With **Bit-perfect playback** (WASAPI's exclusive mode) or an ASIO driver the player had the sound device for itself, and a paused song kept it, so a music video played in silence. The song now gives the device back while a video is shown and takes it again when it plays on.
- **The video replaces the cover.** For a song with a video of its own, **Watch Music Video** shows the video on Now Playing where the cover is, beside the lyrics, and in the full-screen player too. **Back to the Cover**, **Esc** or **Play** brings the cover back.
- **Paste an address or an embed code.** Right-click the Watch Music Video button and choose the video: its web address, or the embed code that YouTube (**Share → Embed**), Vimeo, Niconico and other sites give.
- **Or pick it from the search.** For a song without a video of its own, Watch Music Video opens the YouTube search as before. Choose a video there, then press **Show in Place of the Cover**: the song keeps it.
- **Some videos play only on YouTube.** Their owners do not allow them in other apps. YouTube's own page of the video is then shown in the same place, smaller.
- **Where the sound comes from.** A video is heard on your computer's default output. When your songs go to another device, a line above the video names the one the video uses.

A video pauses when you go to another page, and playing a song closes it.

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
