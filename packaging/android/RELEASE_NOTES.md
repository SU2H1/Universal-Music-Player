## What's new in <version>

- **A widget for the home screen.** Hold an empty place on the home screen, choose **Widgets** and add Universal Music Player's: a wide bar in the colour of the cover with the cover at its left, the song and its artist, and **Dislike**, **Previous**, **Play** / **Pause**, **Next** and **Like**. A tap on the cover or the title opens the app.
- **Other apps' sound comes first.** When another app starts to play (a YouTube video, a call, a voice message), the music pauses. After a short interruption, such as a notification or a navigation prompt, it goes on by itself.
- **The cover moves as you tilt the phone.** The full-screen player's cover shifts a little with the phone's angle, as if it lay under the glass. **Settings → Appearance → Move the cover when the phone tilts** turns it off. The motion sensor is used only while the full-screen player shows.
- **A waveform to seek with.** The full-screen player's progress is now the song's waveform, the part already played dimmed, with **Play** in its middle, the time played and the time left beside it, and **Previous** and **Next** at its two ends. **Settings → Appearance → Layout → Full-screen seek bar on a phone → Thin bar** brings back the old line.
- **Playing from** moved from the top of the full-screen player to the space between **Play On** and **Up Next** at its foot. A long name scrolls, and a tap opens the playlist, mood or page the songs play from.
- **Playback info leads somewhere.** Each stage of the card opens its page: the song opens its Properties, the decoder, ReplayGain, the resampling and the output open their settings (the setting lights up for a moment), the DSP opens the equalizer, and the volume shows the phone's volume control.
- **What a song is in, at a glance.** In the **+** menu, the playlists and moods a song is already in have a tick and are drawn in the theme's colour.
- **Artist pages.** An artist's page shows a photo of the artist from the internet and two lines about the artist under **Shuffle**, **Play** and **+**; **MORE** shows the rest.
- **When to download.** **Settings → Library → Download from the internet** decides when the app fetches what it looks up by itself (artist and album information and photos, song information and lyrics): **On Wi-Fi only**, **On Wi-Fi and mobile data** or **Never**.
- **Recently Played** on Home shows the songs played last, and a tap plays them from that song.

### Fixed since 1.2

- The Playback info's volume said 100 % while the phone's volume was at 50 %. It now shows the phone's media volume.
- The keyboard did not come up on some phones when a field of the tag sheet was tapped.
- Turning a jacket over left a hard line across the cover's colour, and the turned picture disappeared for a moment.
- The status bar stayed bright over the dimmed player while Playback info was open.
- Recently Played's second page sprang back instead of turning.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
