## What's new in 2.5.8

Five more items of the 2.6 to-do list. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Find lyrics under other names.** When LRCLIB does not find a song because it knows it under another title or artist name (a translated or romanised title, an artist spelt another way), select the song in the **Download synced lyrics** window: under its details, **Search with other names** has its title, artist and album filled in from the tags. Change them and click **Search again** (or press Enter). If LRCLIB has lyrics under exactly those names and the song's length, they are saved at once; otherwise its search results are listed, synced lyrics first, and **Use these lyrics** saves the one you choose. The names you type are only sent to LRCLIB: the song's tags are not changed.

**Albums of several discs on the back of the cover.** When you turn the cover on Now Playing over, an album of several discs now lists one disc at a time, at first the disc of the song playing, with its number next to the album's name. Click the number to choose another disc and see its songs; double-click a song to play it, with the whole album following.

**Play plays in order.** The **Play** button of an album, genre, playlist or any other page now plays its songs in their order from the first one and turns shuffle off, so the shuffle button in the bar shows it off. The page's **Shuffle** button still shuffles.

**Lyrics for a whole album.** An album's menu (right-click its cover anywhere, or **…** on its page) has **Get lyrics…**, which downloads synced lyrics for every song of the album; songs that already have lyrics are skipped as usual.

**Mark a song as instrumental.** **Mark as Instrumental** in a song's menu saves LRCGET's instrumental mark for it, so Now Playing keeps its cover in the middle and lyrics downloads leave it alone. A song that already has lyrics is never marked.

Everything above also has its Japanese texts.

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
