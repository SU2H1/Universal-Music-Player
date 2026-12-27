**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.61.0

### Photos or album covers for artists

The cards of the **Artists** and **Album Artists** pages now show the artist's photo from Wikipedia. Where no photo is found, they show album covers as before. You choose which:

- **For the whole page**: the **Pictures** button next to **Sort** switches between **Wikipedia Photos** and **Album Covers**.
- **For one artist**: **Picture** in the artist's menu (right-click the card, or **…** on the artist's page) has **Wikipedia Photo**, **Album Covers** and, once you chose one with **Choose Photo…**, **Your Photo**.

The photos are looked up in the background after each library update, one at a time, so in a large library it takes a while until all of them are there. **Settings → Library → Artist and album information from the internet** turns the lookup off.

### Composers like artists

The **Composers** page has the same pictures, the same two choices and the same **Sort** as Artists. A composer's page now opens with the photo, **Play**, **Shuffle** and a short description from Wikipedia, then the albums with the composer's songs, and those songs as a list under them.

To find a composer who is not an artist in your library, the app also sends the title of one or two of the composer's songs to MusicBrainz.

### Fixed

- **Windows:** the window no longer stops for some seconds while the first music video opens, and there is no white flash before YouTube's player.
- The hint in an add-on's text field can be read in light themes.
- In a narrow window, **Sort** no longer covers the text under the page's title while cards are selected.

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
