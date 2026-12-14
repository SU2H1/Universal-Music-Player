**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.31.0

**Arrow keys.** ← and → play the previous and next song, and ↑ and ↓ turn the volume up and down, on every page and in full screen (Quality Check keeps them for its list). Holding ← or → skips one song. They do nothing while you type in a text field or a menu is open, and with the pointer over the cover of Now Playing or full screen they turn the cover over instead.

**The cover turns over in full screen.** Drag or scroll the cover sideways, or press ← / → with the pointer over it, to see the album's songs on its back, as on Now Playing. Double-click a song to play it; the album's and the artists' names open their pages. A click on the cover still opens the cover window.

**Featured artists.** "feat." is now found without spaces around it, in full-width letters and inside brackets, as in "Song (feat. Artist)", "[feat. …]", "（feat. …）" or "【feat. …】", and the featured artists are split at "&" even without spaces. So "25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&初音ミク" now shows four artists, each a link and each with the song on their page. Names such as "R&B" are never split, and the names that are never split stay whole. In Your Stats, Most Played and the calendar each artist of a song is now a link of its own.

**Fixed.** Synced lyrics start at the top again after the song changes, also when the change came while the lyrics were still scrolling, in full screen, when the same song is played again, and when Previous goes back to the start of the song.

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
