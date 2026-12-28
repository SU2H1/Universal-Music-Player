## What's new in <version>

**Albums get their genres from Wikipedia.** An album's Wikipedia page names its genres, and the app now adds them to the genres in your files. If an album has several, all of them are added. They count everywhere: on the album's page, on **Genres**, on the **Song Map**, in the mixes and shuffle, and in **Your Stats**.

- **Only genres of the Song Map are added.** Anything else that a page calls a genre is left out.
- **No duplicates.** A genre that a song has already is not added again, also when it is written differently: "Hip-hop" and "hip hop", or "Hip-Hop/Rap". R&B and contemporary R&B count as one genre, and so do rap and hip hop.
- **Your files are not changed.**
- **On or off:** **Settings → Library → Add the genres albums have on Wikipedia**. It is on by default. **Download from the internet**, there too, decides when the app looks anything up.

When you use your computer's library, its albums bring their genres with them, if the computer has version 2.65.0 or later.

**A shorter menu entry.** The entry for another artist with the same name in an album's menu is now **Different Artist, Same Name…**, so it fits the menu.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
