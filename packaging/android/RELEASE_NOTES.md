## What's new in <version>

### Songs from your computer

The desktop app (2.43.0 or later) now shows which of its songs are not on your phone and copies only those, with your playlists, lyrics files, likes and dislikes.

- **How to begin.** On the phone, open **Network** and turn on **Receive songs from a computer**, then choose **Pair a Computer…**. On the computer, open **Network**, choose your phone under **Phones** and type the code. You pair them only once.
- **How to connect.** A USB cable with **USB tethering** turned on is the fastest. The phone's Wi-Fi hotspot or a shared Wi-Fi network works too.
- **Nothing on the phone is changed or deleted.** A playlist you have already only gains the songs it lacks, and a song you marked on the phone keeps its mark.
- **It goes on with the screen off.** A notification shows the song that is arriving, and copying again goes on where it stopped.

### Ethical and Skin Head on the phone

The **Ethical** and **Skin Head** themes now have phone layouts of their own. Until now they only changed the colours and the font. Choose them under **Settings → Appearance → Theme**.

- **Ethical.** The tabs are Home, Explore (the Song Map), Collection, EQ and Search, with your profile picture at the top left. Home starts with shortcuts to your liked songs, most played playlists, Daily Mix and latest albums, then rows of cards with **View all**. Collection shows the library's pages as cards and your playlists with their covers and number of songs.
- **Skin Head.** A bar at the top replaces the tabs: Home, Library, EQ, search, **⋯** for everything else, and your profile picture. Home has rows of songs that move sideways, with **See more**. Library has the tabs Recents, Playlists, Artists, Albums and Songs, and you can sort artists, albums and songs.
- **Every page stays within reach** in both, and the tabs you choose while using Ethical are kept for Ethical alone.

### Also new

- **Moods that fit better.** The app now listens to the whole song instead of going by its key and loudness. After the update your library is analysed once more in the background, and each song keeps its old mood until then. The moods you chose yourself stay.
- **Your own mood changes stay.** Once you tick or untick a mood for a song, all its moods stay as you left them, the automatic ones too, until you choose **Back to the Analysis**. Songs you never changed still follow the songs like them.
- **Leave out instrumental songs.** Turn it on in **Settings → Playback**, and songs marked instrumental stay out of shuffle, Repeat album, the For You mixes and the month's playlist. It is off by default.
- **Crossfade.** **Settings → Playback → Crossfade (seconds)** blends the end of each song into the start of the next one, over up to 12 seconds. It is off until you turn it on, and songs that follow each other on their album are never blended.
- **Hide an album from an artist's page**, for artists who share a name. Choose **Hide from This Artist's Page** in the album's menu there. The album stays in your library, and **Show on This Artist's Page** brings it back.
- **Fixed:** the Yearly Recap's text no longer runs past the edge of the screen.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
