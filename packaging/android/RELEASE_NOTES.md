## What's new in <version>

This update brings the fixes of a review of the whole code. Nothing looks different, and your library and settings stay as they are.

- **Safer updates.** Another app on the phone could have used this app's updater to open screens it should not reach. The updater now only follows the answer of Android's own installer.
- **Playlists, likes and settings survive a damaged file.** When one of the app's own files could not be read, the app started with an empty one and saved over it. It now uses the copy it made when it last started, keeps the damaged file, and tells you.
- **Songs on a memory card that is not there are remembered.** They return with the dates they were added, their moods and their loudness.
- **Editing tags keeps the other tags** of MP3 files made by old programs, and ReplayGain and other tags in M4A and WAV files.
- **A song that stops early says so,** when its file is damaged or cut off or the other device stopped sending it.
- **Scrobbling keeps your plays.** When a service refused one play, up to 50 plays sent with it were lost. Now only the refused one is dropped.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
