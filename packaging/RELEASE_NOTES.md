## What's new in 2.6.1

Fixes for 2.6.0 and a few small changes. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Playback on Windows works again.** On some Windows computers no song could be played after a while: each one failed with "the sound device refused its format" and "Cannot change thread mode after it is set". The player now opens the default sound device in a way this cannot happen to, and when you choose another default device in Windows (for example by plugging in headphones), the song playing moves to it where it is.

**Typing in the rename window.** Renaming an artist, album, genre, composer or playlist let you delete letters but not type new ones with a Japanese input method. Every letter now arrives.

**Show in folder on Windows** now opens the song's folder with the song selected, also when its path holds a space or a comma (such as "D:\My Music\Earth, Wind & Fire").

**Lyrics after editing a song.** After you changed a song's title, artist or album, Download synced lyrics (and its **Search with other names**) still used the old names until the app was restarted. It now uses the names the song has.

**Japanese separators between artists.** An artist field such as "X、Y" (or with the full-width "，", "＆" or "／") counts as two artists when one of them is an artist of your library on their own, just as "X, Y" does.

**macOS "._" files are skipped.** A Mac writes a hidden "._" file beside every file it copies to a USB drive or memory card (exFAT or FAT32). It has the song's name but holds no audio, so it showed in the library as a song that could not be played. The library and the quality check now leave these files out, and the next library update removes them from your library (the files themselves are not touched).

**Shuffle options in Settings.** The shuffle options of 2.6.0 moved from the shuffle button's menu to the last two rows of **Settings → Playback**, and the shuffle button is back to its modes alone. **Shuffle: keep to the same** has **Mood** and **Era (decade)**: the songs that come next share every ticked one with the song the shuffle started from. Genre and Artist are no longer there, because the shuffle modes **Same genre** and **Same artist** do the same. **Shuffle: no repeats within** 10, 25, 50 or 100 songs keeps the songs you just heard for the end. Up Next follows at once, and **Restore the defaults of this group** turns them all off.

**A song can be in several moods.** **Add to Mood** in a song's menu now puts the song into that mood as well, so it stays in the moods it was in, and the menu ticks every mood the song is in; a ticked mood takes it out of that one, as **Remove from this mood** on a mood's page does. Songs that sound like the ones you choose follow every choice, mood by mood.

**Mark a whole album as instrumental.** An album's menu (its card and the "…" on its page) has **Mark as Instrumental**, which marks every song of the album that has no lyrics, as the song menu's entry does; songs with lyrics keep them, and a message says how many were marked.

**Genre names that are never split.** **Settings → Library → Genre names that are never split** keeps a genre with "/", "&" or "," in it whole, such as "Funk & Soul", as **Artist names that are never split** does for artists. The library is grouped again at once.

**Composers in Search.** Search results have a **Composers** row, beside Artists, Albums and Genres.

**Every rename window lists the names.** Renaming an artist, album artist or genre now lists the other names of that kind under the field, as Rename composer did, so you can pick one to merge into.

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

## Credits

Synced lyrics come from [LRCLIB](https://lrclib.net) and the people who contribute to it, and the lyrics feature is modelled on LRCGET by tranxuanthang ([github.com/tranxuanthang/lrcget](https://github.com/tranxuanthang/lrcget)), who also makes LRCLIB. Both are MIT-licensed, and Real-Hi-Res's own lyrics code contains no code from either. The app credits them in the lyrics window and in the About box (Settings → About Universal Music Player). Thank you to them.

Song information comes from [MusicBrainz](https://musicbrainz.org) and the people who contribute to it (core data CC0, genres CC BY-NC-SA 3.0); the app's MusicBrainz code is its own, written against MusicBrainz's published web service, and contains no code from MusicBrainz or Picard. Covers found with Search Cover Online → MusicBrainz… come from the [Cover Art Archive](https://coverartarchive.org), a joint project of MusicBrainz and the Internet Archive; the pictures belong to their owners.

On Windows and Linux the app uses the [Inter](https://rsms.me/inter/) typeface by The Inter Project Authors (SIL Open Font License 1.1; its licence is in every package). It plays sound through [cpal](https://github.com/RustAudio/cpal) (Apache License 2.0). Its VST host is its own code, written against the VST 2.4 plugin interface, without Steinberg's SDK. VST is a trademark of Steinberg Media Technologies GmbH.

The bundled FFmpeg executables are licensed separately (LGPL on Windows and Linux, GPL on macOS). See `FFMPEG-NOTICE.txt` inside the package.
