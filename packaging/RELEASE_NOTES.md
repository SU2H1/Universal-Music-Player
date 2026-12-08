## What's new in 2.8.0

Updates, your library on another computer, and scrobbling. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Updates.** The app now tells you when a new version is out and updates itself where it is, so no second copy appears. At each start it asks GitHub once whether a newer version is out (**Settings → Updates** turns this off), and **Check for Updates…** under About in Settings asks at any time. The Updates window shows what is new, with **Update now**, **Later** and **Skip this version**; nothing is installed until you choose Update now, which downloads the package for your computer, checks it against the checksum GitHub lists, replaces this copy of the app where it is and starts the new version. Your library, playlists, settings and other data are kept. This works from 2.8.0 on, so 2.8.0 itself is installed by hand once.

**Your library on another computer.** Likes, playlists and history now travel with your library folder, for example on a USB drive. The app keeps the likes, dislikes, playlists, colour labels, play history and the analysis of each library folder's songs in a hidden folder inside it, so another computer that opens the folder finds them, even under another drive letter. Nothing is merged until you choose **Bring Them In** in the window that lists what the other computer adds, which also asks about songs liked on one computer and disliked on the other and about playlists of the same name. **Settings → Library → Export My Data…** saves all your data, presets, themes, tabs, layout and settings in one file, as a backup or for a new computer, and **Import My Data…** brings it in the same way. **Keep likes, playlists and history with the library** in Settings → Library turns this off.

**Scrobbling.** The app can now send the songs you listen to to **Last.fm**, **Libre.fm**, **ListenBrainz** and **Pleroma**, and to servers that work like Last.fm or ListenBrainz (such as GNU FM, Maloja and Koito). **Settings → Scrobbling → Add a Service…** signs you in: through the service's page in your browser for Last.fm and Libre.fm (the app never sees your password), with your user token for ListenBrainz, or with a code from the server's page for Pleroma. If the window asks for a Last.fm API key, it links to Last.fm's page where you make one in a minute. A song is sent once you have heard half of it or 4 minutes, whichever comes first, as these services ask, and shows as playing now while it plays; only its title, artist, album, length and track number are sent. Plays made while you are offline, or while a service is busy, wait and are sent later in order, and a service that needs you to sign in again says so at the bottom of the sidebar. **Listening History…** in Your Stats shows each service's latest plays, top artists and top songs and your play count, and plays the songs of your library from there.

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
