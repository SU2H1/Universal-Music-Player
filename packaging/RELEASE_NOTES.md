**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.52.0

### Play songs on your PC from your phone

- **Play On lists your paired computers.** On your phone (Android app 1.8.0) or on another computer, open **Play On** and choose your PC: the songs you play there come out of the PC's speakers, with nothing to touch at the PC. Pause, Next, the seek bar and the volume work from where you are.
- **Songs the PC has are played from the PC**, with its own equalizer, DSP chain and output, bit-perfect too. A song it does not have is fetched from the phone while it plays; nothing is copied.
- **It plays on by itself.** The PC gets the song and up to 50 that follow, so it goes on when the phone sleeps. When somebody plays something else on the PC, the phone has its song back, paused where it was.
- To allow it, turn on **Settings → Network → Let paired computers control this player** on the PC and pair the two once. The PC needs this version.

### Your PC's library, without connecting by hand

- **It connects by itself.** When a computer whose library you use is off or not reachable yet, the app keeps asking for it and connects as soon as it answers. You no longer have to press **Try Again**. While a song plays it waits, or you choose **Open Now**.
- **A PC that has just started answers at once.** Until now its library could stay unavailable to other devices until somebody moved the mouse in the app.

### Fixed

- **Settings → Network** shows the complete address for a phone's browser, with its port (such as `http://192.168.1.20:52101/`). Without it the page did not open.
- A computer that cannot be reached is described in words, with what to check, instead of an address and a system error.

This was tried with two running copies of the app, not yet with a real phone and PC.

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
