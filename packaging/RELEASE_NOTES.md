**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.52.0

### A fireplace while your music plays

- **For the new add-on Idle screen.** When a song plays and nobody has touched the player for three minutes, a fireplace fills its window, with the time and the song. Move the mouse, click or press a key and the player is back as it was. Install it with **Settings → Add-ons → Browse add-ons…**; it needs this version and is listed there shortly after this release.
- **Set it up as you like.** Click **Idle screen** in the sidebar: choose a picture or a video of your own or the song's cover instead of the fireplace, and where a clock, a timer, the song and its synced lyrics stand. You also choose after how many minutes it comes, and whether it fills the whole display.
- **It stays out of the way.** It does not come while a window or a menu of the player is open, and it goes when the music ends. The display stays on while it is shown and a song plays.
- **Add-ons have icons of their own** in the sidebar and on the Library page. Until now each of them had a microphone, which is Karaoke's.

For authors of add-ons: "A stage that comes by itself" in `docs/components.md` describes what is new.

### New versions are announced in a pop-up

- **A pop-up instead of a line at the bottom left.** When the app starts and a newer version is out, a pop-up in the middle of the window says so. It shows what is new and has **Update now**, **Later** and **Skip this version**. If you missed several versions, it lists them all and you choose the one to update to.
- **It does not interrupt you.** It waits while a window or a menu is open, while you type, and while the full-screen player or an add-on's screen is on.
- **You can keep using the app while an update downloads.** Close the window and the bottom of the sidebar shows how far it is. If the download fails, the pop-up comes back and says why.

You will see the pop-up for the first time when the next version after this one comes out. To turn the check off, use **Settings → Updates → Check for updates when the app starts**.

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
