**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.32.0

**Album pages with a description.** The top of an album page now stands on the colour of its cover, the line under the artist also says the album's quality (such as Hi-Res Lossless), and under the buttons is a short description of the album from its Wikipedia article: three lines, **Read more** for the rest, and a link to the article.

**Artist pages with a photo and a description.** An artist's page opens with a round photo of the artist beside the name, with **Play** and **Shuffle** and a short description of the artist from Wikipedia under them (three lines, **Read more**, a link to the article), on the photo's colour, and the artist's albums below. The photo comes from Wikimedia Commons (rest the pointer on it for the photographer and the licence; a click opens its page). An artist without a photo there shows the cover of their latest album instead, which opens that album. Album Artists pages look the same.

**Your own artist photo.** Right-click the artist's picture, or open the page's **…** menu, and choose **Choose Photo…** to use a JPEG or PNG of your own instead. **Use the Automatic Photo** in the same menu goes back.

**How it is looked up.** The app finds the album or artist on MusicBrainz and follows its links to Wikipedia and Wikimedia Commons, when a page is first shown. Only the album's or artist's name is sent, one request at a time, and what is found is kept, so each page is looked up once and works without the internet afterwards. When the app is in Japanese, the Japanese article is used where there is one. **Settings → Library → Artist and album information from the internet** turns it off.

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
