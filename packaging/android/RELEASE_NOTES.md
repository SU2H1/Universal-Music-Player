## What's new in <version>

**Genres from Wikipedia come first.** Since 1.19.0 the app adds the genres that albums have on Wikipedia, but it looked up all artists and composers before the first album. In a large library that took hours. Albums now come first. For albums whose Wikipedia page the app knows already, one short request is enough, so most of your genres should be there within minutes after the update. The other albums follow, then the artists, then the composers.

**Each composer has their own card.** A song by "Isaac Hayes, David Porter" was on one card with both names, without a photo, unless one of them also stood alone in another song. It is now on the page of each of them. Names written the other way round, such as "Bach, Johann Sebastian", stay one composer. Your files are not changed.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
