## What's new in <version>

### Your PC's library, from anywhere

Your phone now reaches your PC's library from any network, at home or on mobile data, whenever the PC is on and the app is open there. No VPN app is needed on the phone.

1. On the PC (desktop app 2.55.0 or later), open **Network** and choose **Show a Code…**.
2. On the phone, open **☰ → Network**, type the code and tap **Connect**.

The library opens, and from then on it is one tap away under **☰ → Network**.

- **It connects only while you use it**, and ends by itself about a minute later.
- **Hi-res plays too**, wherever phone and PC find a direct way to each other. In a test with Proton VPN on the PC it carried 64 Mbit/s on Wi-Fi and 38 Mbit/s on mobile data; a 24-bit/192 kHz FLAC needs up to about 9.
- **When the music can't get through**, the app says so and what helps: Proton VPN with port forwarding on the PC, or UPnP in the PC's router.
- **Play On** plays the phone's songs on the PC from anywhere too.
- Everything is encrypted from device to device, and only devices you paired get in.

A PC paired before keeps working on the same network. To use it from anywhere, tap **Add a Computer…** on the Network page and type its new code.

The way of connecting was measured with a test app on a real phone and PC; the finished feature was tried with two running copies of the app.

## Download and install

`UniversalMusicPlayer-<version>-android-arm64.apk` is for 64-bit ARM phones and tablets with Android 8.0 or later.

1. Open the `.apk` on the phone. If Android asks, allow your browser or file manager to install unknown apps.
2. On the first start, the app asks for access to the phone's storage. It reads your songs where they are and saves tags, lyrics and covers beside them. **Not Now** lets you play without saving beside the songs.
3. The library starts with the phone's **Music** folder. **Settings → Library → Add Folder…** adds more.

If you installed a preview build from GitHub's Actions page, this release installs over it. A copy signed with a different key cannot be updated in place; remove it first. Your library, playlists and settings are kept in the app's own data, so removing the app removes them.

The source code, the licence (GPL-3.0-only) and the desktop versions are on [GitHub](https://github.com/SU2H1/Universal-Music-Player).
