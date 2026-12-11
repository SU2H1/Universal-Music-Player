## What's new in 2.30.0

**Sleep timer.** The clock after **Repeat** on the playback bar (and in the full-screen player) pauses the music after 15 minutes to 2 hours, after the number of minutes you type, or at the end of the song playing. Its tooltip says when the music stops, and **Turn the sleep timer off** cancels it.

**Your own music video for a song.** Right-click the music video button on Now Playing, or choose **Music Video Address…** in a song's menu, and paste the address of the song's video. **Watch Music Video** then opens that address instead of a YouTube search. Leave it empty to search again.

**Your library on another computer.** When a library folder comes from another computer (for example a portable drive moved from Windows to a Mac), its likes, playlists, play history and the rest are now brought in by themselves as soon as the library has been read, keeping this computer's choice where both changed the same thing. Your layout (what **Customize Layout** shows in the sidebar and on the Library page) comes along too, when the other computer still has the default layout. You can turn this off in **Settings → Library → Bring in another computer's data by itself**. The moods and loudness that the other computer analysed are taken in before anything is analysed, so the songs are no longer analysed all over again.

**New songs are checked.** With **Settings → Library → Check new songs automatically** on, songs that the library finds new or changed while the app runs are now checked for fake hi-res and fake lossless too, not only at start-up.

**Audiobooks** are shown as album covers, like the Albums page, with **Play** and **Shuffle** for all of them.

**Quality Check.** After a refresh, the counts in the status line ("2 new files, 1 changed") can be clicked to see which files they are and to select one in the list.

**Ripping a CD.** The Rip Audio CD window uses its whole width for the track names and can be minimized while it rips (the row at the bottom of the sidebar opens it again). A track that AccurateRip has no checksum for now says **Ripped; not in AccurateRip** instead of **Not accurate**, and the log lists each track's checksums and AccurateRip's.

**Fixed.** On a Mac, a short hiccup of the sound output ("A buffer underrun or overrun occurred") no longer stops the song; it is written to the log and the music plays on. The score deductions in Playback info stand level with their reasons, the boxes and arrows of the signal path line up, the search results page scrolls as a whole, and on a Mac the last sidebar items no longer run under the notes at the bottom of the sidebar.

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
