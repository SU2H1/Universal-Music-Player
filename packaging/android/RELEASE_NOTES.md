## What's new in <version>

### Your PC's library on your phone

Open **☰** (the side menu), tap **Network**, and tap your PC's library. That is all: every page, search and playlist then shows the PC's songs, and they play on the phone. **This phone's library** on the same page brings your phone's own back.

- **Opening the app is enough.** The choice is kept, and the app connects by itself as soon as the PC can be reached. A line at the top says how it stands.
- **The first time**, pair the two once: on the PC, turn on **Settings → Network → Share my library on the local network** and choose **Pair a Computer…**. On the phone, tap the PC on the Network page, or type the address the PC shows, and type the code.
- Phone and PC must be on the same network, or joined by a VPN such as ZeroTier.

### Play songs on your PC

**Play On** in the full-screen player lists your PC beside **This Phone**. Choose it, and your songs come out of the PC's speakers, controlled from the phone. The PC plays its own copy of a song it has, and fetches one it does not have from the phone. When somebody plays something else on the PC, or it stops answering, your song is back on the phone, paused where it was.

The PC needs the desktop app 2.52.0 or later, with **Settings → Network → Let paired computers control this player** turned on.

### Fixed

- Text typed into **Play from its library**, the address box and the pairing code did not appear, although the keyboard came up.
- The page of a paired PC ran off the right edge of the screen, and its Up Next was centred.
- A PC that cannot be reached is described in words, with what to check.

### Also new since 1.7.0

- Genres the Song Map does not have are placed on it by how their songs sound, and names on the map no longer cover each other.
- Synced lyrics that race ahead of the song are recognised, and a better version is preferred.
- A song found to be made from an MP3 is called **Fake lossless** instead of "Hi-Res Lossless", and the automatic check can fix fake songs by itself (**After a scan** in Settings).

This was tried with two running copies of the app, one in a phone's size, not yet on a real phone.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
