## What's new in <version>

### Less mobile data

While your phone is on mobile data, your PC sends its lossless songs in a smaller version (Opus, 256 kbps): about 115 MB an hour, where a CD-quality song collection takes about 300 to 450 MB and hi-res more than 1 GB.

- On Wi-Fi the songs come exactly as they are, and downloads always do.
- **Playback info** says when a song came in its smaller version.
- **Settings → Network → Save mobile data** turns it off.
- A like, or a song you played, no longer makes the phone load the whole library list again.

### Your own profile of the PC

If your PC has several profiles, the phone asks **Who's Listening on** your PC the first time you open its library. From then on it uses that profile's likes, playlists, moods and history, whichever profile is in use on the PC. The picture beside **Disconnect** changes it.

**Add Profile** makes a new profile on the PC right from the phone, also when the PC has none yet (**⋯** beside the PC on the Network page).

### Moods are saved on the PC

The PC's songs show their moods on the phone. A mood you change there, or one of your own that you make, rename or delete, is saved on the PC.

**Your PC needs 2.58.0 or newer** for these three.

### A simpler Network page

**☰ → Network** now shows your libraries and **Add a Computer…** first. Copying songs from a computer, sharing this phone's library and the music of other devices are one row each, which open with a tap.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
