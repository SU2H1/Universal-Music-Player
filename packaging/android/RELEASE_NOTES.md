## What's new in <version>

- **Bit-perfect output to USB DACs.** On Android 14 and later, a USB DAC or headset can get each song exactly as it is in the file, at the song's own sample rate, in Android's bit-perfect USB mode (**Settings → Playback**). The equalizer, the volume control and ReplayGain are left out while it is on, and Playback info says when Android could not open the device that way.
- **Updates inside the app.** **Settings → Updates → Update now** downloads the new `.apk` and Android installs it over this copy after you confirm it. Your library, playlists, settings and other data are kept. The first time, Android asks you to allow the app to install apps.
- **Mainstream's own phone layout.** With the Mainstream theme, the tabs are Home, Search, My Library, EQ and Create. Home has All, Music and Audiobooks, with your most played playlists, recent songs and recent artists. Search has a box and the Songs and Audiobooks buttons. My Library shows Liked Songs, Recently Added, Recently Played Artists and Recently Played Songs, with Playlists, Albums and Artists at the top. **+** makes a playlist or opens the moods, and your picture at the top left opens the side drawer with every page. Its player shows the picture behind the controls and the line being sung; tap the picture to see only it, and scroll down for the Lyrics card and full-screen lyrics.
- **A tag sheet.** **Properties…** opens a sheet over the song's cover: Title, Track, Disc, Year, Genre (with the library's genres), Artist, Album, Album Artist, Composer and Comment, with Previous and Next for the songs around it.
- **Choosing the tabs.** **Settings → Appearance → Layout → Tabs at the foot** sets up to five tabs and their order. Home, Library or More always stays among them, so every page can be reached.
- **Android Auto.** Recently Played, Playlists, Albums and Artists appear on the car's screen with their covers, and voice search plays what you ask for. The app has to be open on the phone to play. A copy installed from an `.apk` shows in Android Auto only after **Unknown sources** is turned on in Android Auto's developer settings.
- **Add-ons.** An add-on for the phone is a `.so` file built for Android on a 64-bit ARM processor. Add-ons follow what is played, have their settings and can process the sound; their song commands stay on the desktop.
- **Smoother to use.** Pages slide in and out, the player slides up from the mini player and down again, and taps and holds give a short vibration.
- **Playback info as a card.** Holding the quality shows only the card over the player, now with the fidelity and DSP scores, the quality check and **Copy** at its foot. Its gear opens **Settings → Playback**.

### Fixed since 1.0

- The empty band at the top of every page is gone, and the player's cover reaches up under the status bar.
- **Allow Access** opens Android's storage setting again instead of showing an error.
- About and the other sheets fit the phone's screen instead of running off its right edge.
- A turned jacket (hold the cover) shows its song list across the whole cover, without the front behind it.
- Album and artist pages start their cover at the top edge of the screen, without the empty band above it, and the cover is no longer cut off as the page scrolls.
- **Copy** (in the log, Playback info and Settings) puts the text on Android's clipboard, so other apps can paste it.
- The log is a full-screen page whose lines wrap to the screen. **Share Log…** takes the place of **Open Log Folder** and sends the log's files through Android's share sheet, to Files, Drive or an email.
- The lock screen's controls, the notification and the wake lock that keeps the music going with the screen off now start. 1.0 could not start them and filled the log with "mediaState" errors.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
