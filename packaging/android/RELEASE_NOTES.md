## What's new in <version>

**Sing karaoke on your phone, without a computer.** Karaoke 1.10.0 runs in this app by itself: you sing into the phone, and it gives you the score.

- Install it under **Settings → Add-ons → Browse add-ons…**. **Karaoke** is then on the Library page (**☰**).
- When the first song is about to be sung, Android asks whether the app may record audio. The microphone's sound never leaves the phone, and Karaoke listens only while it is on the display.
- You need no headphones: Karaoke takes the song from the phone's own loudspeaker out of what the microphone hears, so only your voice counts.
- The key, the original singer, **Skip instrumental**, reservations and **Your scores** are there as on the computer. While your PC's library is in use, you can sing its songs too.

The app itself uses the microphone for nothing else, and never without such an add-on.

**Also new:** an add-on that is made for a phone has its own screen on the Library page. Menus stay free of add-ons, as before.

**Fixed:** **Install from file…** under **Settings → Add-ons** could not install an add-on from the phone's folders, such as Download.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
