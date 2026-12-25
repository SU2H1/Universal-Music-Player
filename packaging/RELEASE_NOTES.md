**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.56.0

### Add-ons can use nearly all of the player

Until now most new add-ons needed a new version of the app first. This version opens up as much of the player to them as makes sense in one go, so that a new add-on will rarely need another. The add-ons you have keep working as they are.

- **A page of their own.** An add-on can have a page in the sidebar and on the Library page, or a panel beside the pages, with lists, album cards, pictures, buttons, switches and fields. **Edit Layout** moves or hides it like any other page.
- **More menus and a shortcut.** Add-ons can put their commands in the menus of albums, artists, genres, playlists and moods, and in **•••** in the playback bar, and give each a shortcut (Ctrl+Alt and a letter, on a Mac Cmd+Option and a letter). **Settings → Add-ons** names the shortcut.
- **Your music.** They can read your library, listening history and Up Next, play and queue songs, make playlists, like songs, change the playback bar's settings and the theme, and play web radio.
- **What you hear.** They can show the sound that plays: levels, spectrum and waveform, for visualizers. Bit-perfect output stays bit-perfect.
- **Better screens and settings.** Pictures, longer texts and areas that follow the pointer on their screens, and settings with a file, folder, colour or password.

### Your files stay protected

- Before an add-on changes tags or lyrics, or deletes songs, **the player itself asks you**, naming the add-on and the songs. Deleted songs go to the trash as always.
- An add-on changes only the playlists it made. To yours it can only add songs.
- Lyrics are fetched through the player's own queue, so the lyrics service is asked no faster than before.
- An add-on that asks for your history is not told where songs were played.

If you make add-ons: everything new is in [docs/components.md](https://github.com/SU2H1/Universal-Music-Player/blob/main/docs/components.md), and the example add-on has a page that finds and plays songs.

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
