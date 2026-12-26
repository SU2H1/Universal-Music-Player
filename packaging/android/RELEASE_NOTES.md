## What's new in <version>

- The phone **disconnects from your PC's library by itself** when no song has played for 5 minutes. Your phone's own library is back then, and the notification of the paused song is gone.
- Open the app again, and it connects by itself, with the paused song where you left it. If the app was open all the time, tap **Connect** at the top.
- It stays connected while you use the app, while songs are being downloaded from the PC, and while the PC itself plays for you with **Play On**.
- To stay connected all the time, turn off **Settings → Network → Disconnect when no song plays**.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
