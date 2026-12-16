## What's new in <version>

This update follows the reports on 1.3.1.

- **Pulling the full-screen player down follows your finger.** The pull can start anywhere on the player except the seek bar, also on a slant, and a quick short pull closes the player as well as a long one. Held still before you let go, it goes back up.
- **The swipe up for the lyrics answers at once.** The lyrics open while your finger is still going up, anywhere on the picture, instead of after you lift it.
- **No square outline around the lyrics.** The darker strips at the top and bottom of the full-screen lyrics are gone.
- **A livelier tilting cover, and your choice of how lively.** **Settings → Appearance → How strongly the cover moves** offers **Gentle** (as in 1.3), **Lively** (the new default: about twice as far for the same turn, and it stays moved longer) and **Strong**.
- **The EQ tab names the output device.** Its **This device → Output device** line said "Not known yet" while the line above named your headphones; it now asks the phone which output plays, as the Equalizer window did.
- **Finding the cause of louder music.** With **Settings → Log → Debug mode** on, the log now also records the phone's media volume each time it changes, which other apps are playing sound and of what kind, and whether the phone's spatial audio is on, to find why the music became louder on Bluetooth when Reddit's videos were opened.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
