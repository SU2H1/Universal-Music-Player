## What's new in 2.29.0

**Control the player from your phone.** A phone or tablet (Android, iPhone or iPad) can now be the player's remote in its own browser, with nothing to install. Turn on **Settings → Network → Let paired computers control this player**, open the address shown there (such as `http://192.168.1.20/`) in the phone's browser, choose **Pair a Computer…** on the player and type the code on the phone. The phone then shows the song playing with its cover, lets you seek, skip, pause and change the volume, shows **Up Next** (tap a song to play it now) and searches the library (play an album or a song, **Play Next** or **Add to Queue**). The phone stays paired until you choose **Forget This Player** on it or **Remove** in the player's Settings → Network. Only devices on your local network are answered, and each phone has its own key.

**Fixed.** On a Mac, a job such as measuring loudness could stop for good at one song when the player started another program (for example the next song) at the same moment. The player no longer waits for a program that has already finished.

## Download

Pick the package for your computer, unpack it and run it. FFmpeg is bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\universal-music-player.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| macOS 10.15+ on Intel | `UniversalMusicPlayer-<version>-macos-x86_64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh`) |

Every package also contains the command-line tool, `realhires` (`realhires.exe`), next to the app. The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards) and OpenGL, which every desktop has. On Windows, keep the `ffmpeg` folder next to the two programs.

**One version, written in Rust.** Since 2.5.2 the app is built from its Rust code only. Until 2.5 every release also had a Python version; it is no longer released, and this version keeps everything it saved (library, likes, playlists, play history, themes, settings and saved results), because they are the same files. On Linux, `install.sh` replaces the Python version's menu entry and links the command-line tool as both `realhires` and `realhires-cli`.

**First launch.** The app is not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` once in Terminal.
