**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.55.0

### Your library on your phone, from anywhere

Your phone can open this computer's library from any network, at home or on mobile data, whenever the computer is on and the app is open. No VPN app, no addresses and no settings.

1. On the computer, open **Network** and choose **Show a Code…**. The first time, Windows asks once whether the app may be reached; choose **Yes**.
2. On the phone (Android app 1.9.0), open **☰ → Network**, type the code and tap **Connect**.

That is all. From then on the library is one tap away under **☰ → Network**, with your playlists and likes, and **Play On** can play your phone's songs on the computer.

- **It connects only while you use it**, and ends by itself about a minute later.
- **Hi-res plays too**, wherever the two find a direct way to each other. In a test with Proton VPN on the computer it carried 64 Mbit/s on Wi-Fi and 38 Mbit/s on mobile data; a 24-bit/192 kHz FLAC needs up to about 9.
- **Some networks let no direct way through.** Then connect **Proton VPN with port forwarding** on the computer, or turn on **UPnP** in the router; the app finds the port by itself. Without either, the library opens but its songs cannot play, and the app says so and what helps.
- **Only the devices you paired get in**, and everything is encrypted from device to device. Your library does not have to be shared on the local network for this. **Remove** on the Network page ends a pairing at once.
- Another computer with this app can be paired the same way.

The way of connecting was measured with a test program on a real PC and phone; the finished feature was tried with two running copies of the app.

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
