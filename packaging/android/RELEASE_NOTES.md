## What's new in <version>

Songs from your computer. The desktop app (2.43.0 or later) now shows which of its songs are not on your phone and copies only those, with your playlists, lyrics files, likes and dislikes.

- **How to begin.** On the phone, open **Network** and turn on **Receive songs from a computer**, then choose **Pair a Computer…**. On the computer, open **Network**, choose your phone under **Phones** and type the code. You pair them only once.
- **How to connect.** A USB cable with **USB tethering** turned on is the fastest. The phone's Wi-Fi hotspot or a shared Wi-Fi network works too.
- **Nothing on the phone is changed or deleted.** A playlist you have already only gains the songs it lacks, and a song you marked on the phone keeps its mark.
- **It goes on with the screen off.** A notification shows the song that is arriving, and copying again goes on where it stopped.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
