## What's new in 2.5.6

More items of the 2.6 to-do list. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Artist names with a comma or "&" stay whole.** An artist such as Tyler, the Creator is no longer cut into "Tyler" and "the Creator" when one of their songs names them together with another artist (for example "Tyler, the Creator & Kali Uchis"). Well-known names such as Earth, Wind & Fire or Simon & Garfunkel are kept whole already, and **Settings → Library → Artist names that are never split** lets you add your own: type a name, press **Add** or Enter, and the Artists page groups your library again at once. **Remove** takes a name off the list.

**Search lists the closest match first.** In the Artists, Albums and Genres rows of the Search page, the name exactly as you typed it comes first, then the names that start with it, then those that hold it as a word, and then the rest, the ones with more songs first.

**Genre fields are split at commas too.** A song tagged "Country Pop, Dance" now shows up under Country Pop and under Dance, while genres whose own name holds a comma, such as "Folk, World, & Country", stay one genre. On an album's page a long list of genres wraps onto the next line instead of being cut off.

**Long page titles no longer push the buttons away.** On a genre's, artist's, composer's or year's page, a long title now ends with "…" before **Play**, **Shuffle** and **…**, and shows in full when you point at it. Titles beside a page's search box are cut the same way.

**Lyrics start at the top for a new song.** When the next song begins, its lyrics on Now Playing and on the Quality Check page's Lyrics tab start at their first line instead of where the last song's lyrics had been scrolled to.

**Watch Music Video finds the video.** It now searches YouTube for the artist, the title and the words "music video", so the search asks for the video itself rather than any upload of the song.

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
