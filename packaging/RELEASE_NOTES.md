**Desktop version.** This release is the desktop app for Windows, macOS and Linux. The Android app is separate and is not part of this release.

## What's new in 2.63.0

### Songs made from AAC are found, and go back to AAC

A lossless file that was made from an AAC file is not lossless, but **Quality Check** could only tell when AAC's encoder had left a clear cut-off in the sound. Songs of one album were called fake and genuine side by side, although all of them came from AAC. It now looks for the steps to which AAC had rounded the sound, which are still in the samples, and finds them in every song of such an album.

**Fix to real resolution** then turns such a song back into what it was: an AAC file (`.m4a`), about a fifth of the size. This is no new encoding. The values that AAC had stored are read back out of the samples and written into the new file, which is compared with the song before it takes its place. Tags, picture, lyrics, likes, playlists and plays stay with the song.

- **Your songs have to be checked again once**, because older versions did not look for this: click **Re-scan them** in the status bar of **Quality Check**. Until then the **After fix** column says so.
- What happens to the original is your choice under **Settings → Fixing**, as for every other fix. **Songs made from AAC → Keep their format** there leaves such songs lossless files.
- This is for AAC at 44.1 and 48 kHz with one or two channels. It does not work for MP3, or for songs whose volume or sound was changed after AAC; Fix leaves those as they are and says why.

How it works, and what it cannot do, is in the [README](https://github.com/SU2H1/Universal-Music-Player#songs-made-from-aac).

### Photos or album covers for artists

The cards of the **Artists** and **Album Artists** pages now show the artist's photo from Wikipedia. Where no photo is found, they show album covers as before. You choose which:

- **For the whole page**: the **Pictures** button next to **Sort** switches between **Wikipedia Photos** and **Album Covers**.
- **For one artist**: **Picture** in the artist's menu (right-click the card, or **…** on the artist's page) has **Wikipedia Photo**, **Album Covers** and, once you chose one with **Choose Photo…**, **Your Photo**.

The photos are looked up in the background after each library update, one at a time, so in a large library it takes a while until all of them are there. **Settings → Library → Artist and album information from the internet** turns the lookup off.

### Composers like artists

The **Composers** page has the same pictures, the same two choices and the same **Sort** as Artists. A composer's page now opens with the photo, **Play**, **Shuffle** and a short description from Wikipedia, then the albums with the composer's songs, and those songs as a list under them.

To find a composer who is not an artist in your library, the app also sends the title of one or two of the composer's songs to MusicBrainz.

### Two artists with the same name

When two artists share a name, their albums were on one page: Doja Cat's "Planet Her" on the page of Eve, the Japanese singer, because the American rapper Eve is a guest on it. Now each of them can have a page, and you do not have to edit any tags.

- **Tell them apart:** open the artist's page, right-click the album that is not theirs and choose **Different Artist with the Same Name…**. The app asks what it should call the other artist ("Eve (2)" is filled in), and the album moves to that artist's own page. If you had hidden the album, **Show 1 hidden album** under the page's counts brings it into view first.
- **They are two artists everywhere:** on Artists, Album Artists and Composers, in the search, Your Stats, shuffle and For You, each with their own photo and description.
- **Your files stay as they are:** only the app uses the new name, and your songs and albums go on showing the name in their tags.
- **Changed your mind?** **Same Artist as “Eve”** in the album's menu takes it back. **Rename artist…** changes what the app calls the other one, and choosing both artists and **Merge…** makes them one again.

To find the photo and description of the other artist, the app may also send the title and the album of one or two of their songs to MusicBrainz, together with the artist's name in the tags.

### Fixed

- **Windows:** the window no longer stops for some seconds while the first music video opens, and there is no white flash before YouTube's player.
- The hint in an add-on's text field can be read in light themes.
- In a narrow window, **Sort** no longer covers the text under the page's title while cards are selected.
- Add-ons that ask for a song's lyrics get those of another computer's songs too, for example Karaoke.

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
