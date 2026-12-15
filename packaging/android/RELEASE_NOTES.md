## What's new in <version>

This update fixes what was reported on 1.3.0.

- **The keyboard comes up again** when a text box is tapped, such as on the Rename page and in the tag sheet. On some phones it had not come up since 1.2.
- **Songs on the back of the jacket play with one tap.** They needed a double tap.
- **The full-screen player uses its room.** On a tall phone the song now starts right where the cover ends, and the rows under it are spread over the space that stayed empty above the song.
- **A livelier waveform.** Each bar shows the average loudness of its part of the song, on the song's own scale, so verses, choruses and quiet parts look different, also in loud recordings whose bars were nearly all the same height. Songs already measured are drawn the new way without being measured again.
- **Artist pictures.** The round pictures of artists on the Artists page, in the **⋯** menu, in Mainstream's library and in the recent searches show the artist's photo from the internet, as the artist's page does, instead of the latest album's cover.
- **Finding the cause of louder music.** With **Settings → Log → Debug mode** on, the log now also records when another app takes or gives back the sound and which equalizer the output device uses, to find why the music became louder on Bluetooth when a video app was opened. If the keyboard still stays down, the log says what Android reported.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
