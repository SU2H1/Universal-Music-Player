**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.50.4

### Fake songs are fixed by themselves, and called what they are

- **The automatic check now fixes songs too.** With **Settings → Library → Check new songs automatically** and **Settings → Fixing → After a scan: Fix them automatically**, new songs are checked and the fake ones are fixed in the background. Until now the automatic check only found them, and only a scan you started yourself fixed them. The first check after this update also fixes the fake songs that earlier checks found. The bottom of the sidebar shows how far it is, and a click on "Fake songs fixed" shows what was done and where the originals are.
- **You are still asked before anything is deleted.** If **Original file** is set to **Delete it (no backup)**, the Fix window opens and asks first, once for each song.
- **The badge says Fake lossless.** A song that Quality Check found to be made from an MP3 or AAC no longer shows "Hi-Res Lossless" because its file is 24-bit. It says **Fake lossless** (or **Fake hi-res**) in the playback bar, in Playback info, in Properties, on its album's page and in the Quality column. This stays after a fix too, because nothing can bring back what the MP3 removed.
- **The new quality shows at once.** After a fix the player reads the song again, so you see 16-bit where the file is now 16-bit.
- **A clearer reason.** When **Target bit depth** is "As detected", a 24-bit file made from an MP3 stays 24-bit. The Fix window called it "already at CD resolution"; it now names the setting, and so does the status line of a scan that fixed nothing.
- Closing the app while songs are being fixed no longer risks leaving one half finished.

Your Stats and the Hi-Res tabs still sort songs by their file's format.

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
