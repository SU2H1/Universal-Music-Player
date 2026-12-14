## What's new in <version>

- **Every window is a page.** Everything that opened as a window or a sheet from the bottom (ReplayGain Scan, Updates, Who's Listening?, the equalizer's windows, About and the rest) now opens over the whole screen with **Back** and its title at the top. Back, Android's back gesture and a swipe to the right from the screen's left edge close it.
- **Menus that pop out.** Every **⋯**, every hold and the EQ page's menu pop out of their button as icon rows, and they hold only what a phone uses: no Burn to CD, Convert, Check quality, Tag Tools, add-on commands, Pin to Top, colour labels, music videos or Merge into…. Albums are no longer dragged by touch.
- **The player.** The title has "artist - album" under it, and a line too long for the screen scrolls. Swipe the cover to change songs: the picture follows your finger, the next one slides in, and a short swipe springs back. In the lyrics, **A−** and **A+** sit at the left and **✕** at the right goes back to the cover.
- **The queue under the player.** **Queue** scrolls the player up to the Up Next page, and the arrow at its top scrolls back to the cover. Swipe a song to the left to take it out of the queue, and hold its handle to move it, with a tick at each new place.
- **Smoother to touch.** Rows that move sideways (Recently Played, Made for You, Forgotten Favourites, the EQ pages and the rest) follow your finger and keep the page still while they move. Pages no longer stretch at the top when you pull them down, and the thin scroll bars no longer catch taps meant for the buttons beside them. Swipe from the left edge to go back.
- **Home.** Recently Played's jackets show their names at the bottom left, and a turned jacket's song list reaches down to its title, with a button to turn it back.
- **The Search tab.** With nothing typed, it shows a card for every page, Songs and Audiobooks first. Tap the search box for your recent searches and what you opened from them, with **Clear all**. **✕** in a search box empties it, and the keyboard comes up only when you tap a box.
- **Song Map and EQ.** Pinch the Song Map to zoom in and out. The parametric equalizer starts with ten flat bands from 32 Hz to 16 kHz.
- **Quality Check for a phone.** One page that scrolls, with the files as rows; a tap opens a file's details as their own page.
- **Settings for a phone.** Buttons are rows a finger can hit and settings that are on or off have a switch at their right. The CD ripper and the tabs folder are left out. A library folder that could not be written to before **All files access** was turned on is written to again once it is on.
- **Log.** **Save to Downloads** puts the log into the phone's Downloads folder as one text file. **Settings → Log → Debug mode** makes the log record each song played, how the sound output opens, every hiccup of the output, what the media controls are told and each question to a service on the internet.

### Fixed since 1.1

- The media controls showed a pause sign as the app's icon while the music was paused. They now show the app's music note.
- The app's own volume stays at 100 %, since the phone's buttons set the volume and the app has no slider.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
