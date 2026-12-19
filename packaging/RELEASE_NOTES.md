**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.37.0

**A Windows installer.** Windows now has an installer next to the portable zip: `UniversalMusicPlayer-<version>-windows-x64-setup.exe`. It installs the app into Program Files (`C:\Program Files\Universal Music Player`), adds **Universal Music Player** to the Start menu and, if you tick it, a shortcut on the desktop, and it can be removed again under **Settings → Apps** (or **Control Panel → Programs**) like any other program. You can delete the installer from your Downloads folder afterwards, and the app keeps working. Your library, likes, playlists, play history, settings and saved results are kept in your own data folder, not in Program Files, so installing, updating and uninstalling the app never touch them, and a copy you used from the zip before finds them all at once. When an installed copy updates itself (**Update now**), it downloads the newer installer, checks it the same way as before, and runs it: Windows asks once for permission, the installer closes the app, replaces it and starts the new version. If the installer is cancelled or not allowed, the app says so at its next start, and the old version stays as it was. The zip is still there for those who prefer to run the app from a folder of their own.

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
