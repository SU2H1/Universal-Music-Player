## What's new in <version>

### Songs from your computer with a normal USB cable

The desktop app (2.45.0 or later) can now copy songs, playlists, lyrics files, likes and dislikes to your phone over a plain USB cable. No Wi-Fi, USB tethering or pairing code is needed.

1. Open this version once on the phone, so that the desktop app can see which songs you have.
2. Connect the phone to the computer, tap the USB notification and choose **File transfer**.
3. In the desktop app, open the phone from the bottom of the sidebar or the **Network** page, and click **Copy to Phone**.
4. Open the app on the phone. It adds the new songs, playlists, likes and dislikes by itself.

Only songs that are not on the phone are copied, and nothing on the phone is changed or deleted. Copying over Wi-Fi still works: the switch on the **Network** page is now called **Receive songs over Wi-Fi**.

This has been tested with a simulated phone, not yet with a real one.

### Moods of your own

Make a mood such as "Night Drive" with **New Mood…**, on the Moods page or in a song's **Add to Mood**. Either the app adds songs that sound like the ones you put in, starting once there are three, or only the songs you add are in it.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
