## What's new in <version>

### Your PC's songs play without gaps on a weak signal

On mobile data, songs from your PC could stutter: the phone kept only about two seconds of a song ready. It now loads a song ahead while it plays, up to the whole song, so the music goes on when the signal drops for a moment.

- If the connection is lost, the song goes on loading from where it stopped as soon as your PC is back.
- The beginning of the next song is loaded too, so the change to it does not wait for the network.
- Each song crosses the network once. Until now the phone fetched it a second time to draw its waveform.
- What was loaded is temporary and goes away by itself. It takes at most about 256 MB besides the song that plays.

### The box for the code is where you need it

When your PC can't be reached, the **Network** page asked you to type a code "here", but the box was hidden behind **Add a Computer…**. It is now right under the message. On the PC, open **Network** in the player, choose **Show a Code…**, and type the code on the phone once. From then on the phone opens your PC's library from any network with one tap.

### The ⋯ menu of your PC's songs

In the full-screen player, **⋯** on a song from your PC held only a note. It now has **Go to the album** and **Go to the artist**.

This version also brings what was new in 1.9.1: **Disconnect** ends the connection to your PC within seconds, and your PC's songs show their lyrics (the PC needs desktop version 2.55.1 for the lyrics).

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
