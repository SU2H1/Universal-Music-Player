## What's new in <version>

### Disconnect ends the connection to your PC

Tap **Disconnect** and the app's own connection to your PC ends within a few seconds. Before, it stayed open for about a minute after its last use. Tap the PC's library again and it is back.

This is the connection the app makes itself, after you paired with a code from the PC (**☰ → Network**). It needs no VPN app on the phone, and the app can't switch off a VPN app such as ZeroTier.

### Lyrics with your PC's songs

Swipe up on the full-screen player and the lyrics of a song from your PC's library are there, as for the songs on the phone. Until now the PC did not send them, so the swipe did nothing.

- The lyrics are the PC's own: those beside the song (`.lrc`, `.txt`) or inside it.
- The next song's lyrics are fetched ahead, so they are there when it begins.
- **The PC needs desktop version 2.55.1 or later for this.**
- The ⋯ menu of the full-screen player no longer begins with an empty line for these songs.

This version also brings everything of 1.9.0, whose page describes how to open your PC's library from any network.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
