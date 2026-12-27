## What's new in <version>

Two faults are fixed:

- **Leave out instrumental songs works with your PC's library.** Songs marked instrumental on the PC still came up in shuffle on the phone, because the phone never learned which songs are marked. With version 2.59.1 or newer on the PC they are left out of shuffle and the mixes, and the **Instrumental** playlist shows them. With an older version on the PC, a marked song that would come next is passed over before it begins. The mark is made on the PC: **⋯ → Mark as Instrumental**, or by the lyrics download when LRCLIB lists the song as instrumental.
- **Remember where songs were played uses the phone's own location.** Until now the place came from the internet address, which on Wi-Fi is often a city far away. Android asks you once whether the app may know the phone's approximate location. If you do not allow it, everything stays as it was, and **Settings → Playback → Allow Location…** asks again. This matters only while **Remember where songs were played** is on.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
