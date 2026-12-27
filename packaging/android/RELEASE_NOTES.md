## What's new in <version>

- **Settings → Network → Connect to your computer automatically** decides when the phone connects to your PC's library by itself: **Every time the app opens** (also after you pressed **Disconnect**), **Unless I disconnected** (as before), or **Only when I tap Connect**.
- **Settings → Network → Disconnect when no song plays** now has a time: after 1, 3, 5, 10, 15 or 30 minutes, after 1 hour, or **Never**. It stays at 5 minutes until you change it; if you had turned it off, it is at **Never**.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
