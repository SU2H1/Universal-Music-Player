## What's new in <version>

This is the first release of Universal Music Player for Android: the desktop app's own code in a layout made for a phone. The phone app has its own version numbers, separate from the desktop's 2.x releases.

- **A layout for a phone.** Tabs at the foot (Home, Song Map, EQ and Search by default) with a mini player above them, and a side drawer (☰ beside Home's title) with every library page, the playlists, Quality Check and Settings. Home shows the albums played last, Made for You, Forgotten Favourites and Your Stats.
- **A full-screen player.** The cover fills the top of the screen and fades into its colour (or shows as a square jacket, in Settings → Appearance → Layout). Under the song there is one row: **+** (playlists and moods), the sleep timer, the song's quality (hold it for the Playback info card), Shuffle and Repeat. **Play On** and **Up Next** are at the foot. Tap the cover to open the album, hold it to turn it over to the album's songs, swipe up for the lyrics, swipe down to close, and swipe sideways to skip.
- **Album and artist pages.** The cover runs across the top, followed by Shuffle, Play and +, and then the numbered songs.
- **Menus that pop out.** Every ⋯, ⋮ and + opens a short menu beside its button, with an icon per option. The rarer options are under **More**. Tools made for computers (Burn to CD, Convert, Check its quality, the add-ons), music videos, colour labels and Pin to Top are left out; **Pin to Home** puts a song or an album on Home.
- **An EQ tab made for a finger.** It has graphic and parametric bands, the response curve, presets and a lock. There is a preset per output device, so your headphones' preset comes back when you plug them in.
- **Playing in the background.** A notification and the lock screen show the song with its controls, and the buttons of headphones, Bluetooth devices and cars work too. Unplugging headphones pauses the music.
- **Choosing songs and merging.** Hold a song or a card to choose it. Merge albums, artists and genres by choosing them and tapping **Merge…**; nothing is dragged.
- **Typing in Japanese** and every other language through the phone's keyboard.
- **The quality check, ReplayGain and the converter**, with FFmpeg built into the app.

Planned for 1.1: bit-perfect output to USB DACs, updates inside the app, add-ons, the themes' own phone layouts, a tag editor sheet, choosing the tabs in Settings, and Android Auto. Until then, new versions of the phone app are on the release pages: **Settings → Updates → Open the Release Page**.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
