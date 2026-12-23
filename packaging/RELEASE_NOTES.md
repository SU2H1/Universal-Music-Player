**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.45.0

### Copy songs to your phone with a normal USB cable

The app now copies songs, playlists, lyrics files, likes and dislikes to your Android phone over a plain USB cable. No Wi-Fi, USB tethering or pairing code is needed.

1. Install **Universal Music Player 1.7.0 or later** on the phone and open it once.
2. Connect the phone with a USB cable, tap the USB notification on the phone and choose **File transfer**.
3. In the desktop app, click **Copy songs to** your phone at the bottom of the sidebar, or open **Network** and choose the phone.
4. Choose what to copy and click **Copy to Phone**. Only songs that are not on the phone are listed.

When you next open the app on the phone, it adds the songs, playlists, likes and dislikes by itself. As before, nothing on the phone is changed or deleted.

- **Without a cable,** copying over Wi-Fi still works. On the phone, the switch is now called **Receive songs over Wi-Fi**.
- **On a Mac,** the app stops the system's own photo import when you open the phone's page, because it would keep the phone to itself. macOS starts it again when needed.
- **On Linux,** eject the phone in the file manager first if it is open there.

This has been tested with a simulated phone, not yet with a real one.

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
