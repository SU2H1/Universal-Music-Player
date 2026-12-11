## What's new in 2.28.0

**Themes that change the whole window.** Clicking **Mainstream**, **Ethical** or **Skin Head** under **Settings → Appearance → Themes** now brings that theme's layout too, not only its colours, and any other built-in theme brings back the standard layout. In Mainstream the bar at the top has **Home** and the search box in the middle and your profile at the right, and the song playing is shown in a **Now Playing view** at the right of the page (the **Now Playing View** button of the playback bar hides and shows it).

**Profile pictures and each profile's stats.** Each profile can have a picture of its own or one of twelve pictures drawn by the app (or the first letter of its name, as before). **Settings → Profiles** shows how much each profile has listened, and **Stats…** opens its stats. The **profile button** (Mainstream: top right; Ethical: top left of the sidebar; Skin Head: next to the search box) opens Your Stats, Switch Profile…, Change Picture… and Manage Profiles.

**Audiobooks and the Instrumental playlist.** **Add to Audiobooks** in the menu of a song (or of several chosen songs) moves it out of All Songs, the For You mixes, Moods and whole-library shuffle onto its own **Audiobooks** page, where songs with the genre Audiobook or Spoken Word and `.m4b` files already are. The new **Instrumental** playlist always holds every song marked instrumental. **Mark as Instrumental** now works on several chosen songs at once, and on a song that is already marked it takes the mark off.

**More accurate Fidelity and a clearer Playback info.** The equalizer, the DSP chain and VST plugins now cost Fidelity points by how much they really change the sound (a gentle equalizer costs a point or two) instead of a flat 10 each. Playback info opens with the song, the path its sound takes from the file to the device, and both scores as cards.

**Smaller changes and fixes.** Settings has fewer tabs: **Profiles** comes first, and the scanning, detection, fixing and lyrics settings share one tab. Featured artists such as "feat. Kandaka Moore, Nikki Cislyn" are now each an artist of their own. The lists of names that are never split are a list you can click to remove a name. **Rename Album…** left the album menu, since **Album Properties…** does the same. Measuring loudness no longer stops at a song that FFmpeg cannot finish: such a song is skipped after a while, and the log names it.

## Download

Pick the package for your computer, unpack it and run it. FFmpeg is bundled, so nothing else has to be installed.

| System | Download | Start the app |
| --- | --- | --- |
| Windows 10/11, 64-bit | `UniversalMusicPlayer-<version>-windows-x64.zip` | `UniversalMusicPlayer\universal-music-player.exe` |
| macOS 12+ on Apple Silicon (M1 and later) | `UniversalMusicPlayer-<version>-macos-arm64.dmg` | drag `UniversalMusicPlayer` to Applications |
| macOS 10.15+ on Intel | `UniversalMusicPlayer-<version>-macos-x86_64.dmg` | drag `UniversalMusicPlayer` to Applications |
| Linux x86-64 | `UniversalMusicPlayer-<version>-linux-x64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh` adds a menu entry) |
| Linux ARM64 (e.g. Raspberry Pi 4/5 with 64-bit OS) | `UniversalMusicPlayer-<version>-linux-arm64.tar.gz` | `UniversalMusicPlayer/universal-music-player` (optional: `UniversalMusicPlayer/install.sh`) |

Every package also contains the command-line tool, `realhires` (`realhires.exe`), next to the app. The `.zip` files for macOS contain the same app as the `.dmg` files. The Linux packages need glibc 2.28 or newer (any distribution from 2018 onwards) and OpenGL, which every desktop has. On Windows, keep the `ffmpeg` folder next to the two programs.

**One version, written in Rust.** Since 2.5.2 the app is built from its Rust code only. Until 2.5 every release also had a Python version; it is no longer released, and this version keeps everything it saved (library, likes, playlists, play history, themes, settings and saved results), because they are the same files. On Linux, `install.sh` replaces the Python version's menu entry and links the command-line tool as both `realhires` and `realhires-cli`.

**First launch.** The app is not code-signed. On Windows, SmartScreen may ask you to confirm with **More info → Run anyway**. On macOS 15 and later, open **System Settings → Privacy & Security** and click **Open Anyway**. On older macOS, right-click the app and choose **Open**, or run `xattr -dr com.apple.quarantine /Applications/UniversalMusicPlayer.app` once in Terminal.
