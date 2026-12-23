**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.43.0

### Copy your songs to your phone

Copy your songs to your phone from inside the app. The computer shows which songs are not on your Android phone yet and copies only those. It needs Universal Music Player for Android 1.6.0 or later on the phone.

- **See what is missing.** Open **Network** and choose your phone under **Phones**. Its page says how many of your songs are there and how much room the others take, lists them by album, and lets you choose. **Copy to Phone** then copies what is ticked, and copying again later takes only what is new.
- **Playlists, lyrics files, likes and dislikes go along.** A playlist brings its missing songs with it, and one that the phone has already gains the songs it lacks. Your likes and dislikes are added to the phone's, and a song you marked on the phone keeps its mark.
- **Nothing on the phone is changed or deleted.** Songs go from the computer to the phone only. A song that lies in another folder there, or in another format, is recognised and not copied twice.
- **A USB cable is the fastest way.** Turn on **USB tethering** on the phone, and the computer finds it by itself. The phone's Wi-Fi hotspot or a shared Wi-Fi network works too.

To begin, open **Network** on the phone, turn on **Receive songs from a computer**, choose **Pair a Computer…**, and type the code on the computer once.

### Also new

- **Moods that fit better.** The app now listens to the whole song instead of going by its key and loudness, so far fewer songs land in the wrong mood. After the update your library is analysed once more in the background, about a second per song, and each song keeps its old mood until then. The moods you chose yourself stay. The moods are still estimates, and sad songs are the hardest to find.
- **Your own mood changes stay.** Once you tick or untick a mood for a song, all its moods stay as you left them, the automatic ones too, until you choose **Back to the Analysis**. Songs you never changed still follow the songs like them.
- **Music videos play inside the player** on Windows and macOS. **Watch Music Video** (the button beside the title on Now Playing, or a song's menu) opens a Music Video window with YouTube's search for the song, or with the address you gave the song. The song pauses, you can move and resize the window, and **Open in Browser** hands the page over to your browser. On Linux it opens in your browser as before.
- **Leave out instrumental songs**, a new setting under Settings → Playback (off until you turn it on). Songs marked as instrumental then stay out of shuffle, Repeat album, the For You mixes and the month's playlist. A song you choose or queue yourself still plays, and so does the Instrumental playlist.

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
