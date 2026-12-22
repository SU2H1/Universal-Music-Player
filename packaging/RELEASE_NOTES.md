**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.42.0

Songs can now blend into each other, on their own or exactly where you choose, and an album that isn't really by an artist can be hidden from their page.

- **Crossfade.** Settings → Playback → **Crossfade (seconds)** blends the end of each song into the start of the next one, over up to 12 seconds. It is off until you turn it on. Songs that follow each other on their album are never blended, so gapless albums stay as they are, and nothing is blended while bit-perfect playback is on, because a blend is not the samples of the file.
- **Ready for the DJ transition add-on.** The add-on lets you pick the song to go to, the second at which the song playing is left and the second at which the next one comes in, on the waveforms of both songs, and how long they blend. Your queue goes on after it. It is a separate download for this version or a newer one.
- **Add-ons can have a window of their own**, drawn by the player in your theme, with songs, waveforms, sliders and buttons. Open it with **Open…** in Settings → Add-ons. [How to write an add-on](https://github.com/SU2H1/Universal-Music-Player/blob/main/docs/components.md) describes it.
- **Hide an album from an artist's page**, for artists who share a name and for songs credited to the wrong artist. Right-click the album on the artist's page and choose **Hide from This Artist's Page**. It stays in your library and everywhere else, and your files are not changed. The page's numbers, Play, Shuffle, picture and description then follow the albums that are left. **Show 1 hidden album** under the numbers lists what is hidden, and **Show on This Artist's Page** in its menu brings it back.
- **The mini player's window shows the app's logo**, your own if you chose one.
- **Fixed:** after you moved to another place in a song, the next song of a gapless album started with a short pause. It now follows without a gap again.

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
