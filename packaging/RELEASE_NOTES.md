**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.41.0

The first add-on made for the player takes a record out of its jacket when you click an album, the app's logo can be any picture you like, your Discord profile can show what you are playing, and a mini player stays on top of your other programs.

- **The Vinyl player add-on.** With it installed, clicking an album takes its record out: the jacket with the album's own cover appears, the record slides out of it onto a turntable, and the album starts to play when the needle comes down. **Show album** or Esc opens the track list at any time. It is not part of this download: install it with **Settings → Add-ons → Browse add-ons…** once it is listed there, and switch it off there whenever you like.
- **Add-ons have a repository of their own.** **Browse add-ons…** lists the add-ons of [Universal-Music-Player-Addons](https://github.com/SU2H1/Universal-Music-Player-Addons), and says when an add-on needs a newer player. For authors, an add-on can now show an animated scene when an album is clicked (`docs/components.md`, "Scenes").
- **Your own app logo.** Open **Settings → Appearance → App logo** and press **Choose a Picture…**; **Use the Original Logo** goes back at any time. The window and the taskbar or Dock change at once, and so does what you start the app with: the app's shortcuts on Windows, the app in Finder and Launchpad on macOS, and the entry in the applications menu that `install.sh` makes on Linux. The installer's shortcuts on Windows belong to every user, so **Change Them Too…** asks for Windows' permission, and the program file itself keeps the original icon. If macOS does not let the app change its icon in Finder, the page says so.
- **What you are playing on Discord.** Turn on **Settings → Scrobbling → Show what I'm playing on Discord**, and your profile shows the song's title, artist, album and cover while it plays. It is off until you turn it on, and each profile decides for itself. The Discord app has to run on the same computer. For the cover, the album's title and artist are looked up on MusicBrainz and Discord gets the picture's address at the Cover Art Archive; your own pictures are never uploaded.
- **Mini player.** A small window stays on top of your other programs, with the cover, the title, Previous, Play/Pause and Next, the position and the lyric line being sung. Open it with the new button next to **Full screen**, in every theme. Drag it by an empty part, and click the cover to bring the big window back. On Linux with Wayland, use your desktop's **Always on Top** for it.
- **Nothing but the lyrics.** The line "Synced lyrics .lrc file" above the lyrics is gone from Now Playing and full screen, in every layout. The **Lyrics** tab of a song's **Properties** still says whether its lyrics are synced and where they are saved.
- **Linux on Wayland.** The window shows the app's icon there when `install.sh` was run. It showed none before.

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
