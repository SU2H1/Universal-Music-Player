## What's new in 2.6.0

The small changes of the 2.6 to-do list, in one update. Your library, likes, playlists, play history, themes, settings and saved results are kept.

**Properties in tabs.** The Properties window now has four tabs in the player's own look: **Song info**, **Cover**, **File** and **Lyrics**, with **OK** and **Cancel**. A song's right-click menu is shorter, because everything about one song lives in its Properties now: its cover (change, search online, save, convert or remove it), its lyrics (get, paste, edit, or mark it instrumental), Acquire Metadata…, Tag Tools… and Show in folder. The **File** tab shows where the song is, its format, bit rate, sample rate, bit depth, size, the day it was added, how often and when it was last played, its ReplayGain, its mood, its **Proprietor**, **Distributor** and **Copyright** tags, and its quality check with **Check Quality**.

**Step through songs in Properties.** **Properties…** opened from a song list (an album, a genre, a playlist, search results…) has **Previous** and **Next** buttons. They show the song's place in the list ("3 of 12") and keep the tab you are on, so you can go through the songs one by one without closing the window. Songs that have left the library are skipped. When the song has changes that are not saved yet, the window asks first: **Save and Go On**, **Discard Changes** or **Stay Here**.

**An equalizer for each song.** On the Song info tab a song can keep the player's equalizer (the default), play with the equalizer **Off**, or have any preset of its own, built-in or yours. It is used from the song's first sample, and the Equalizer window says when the song playing has its own.

**Convert cover art.** **Convert…** saves a song's embedded cover again as JPEG or PNG at the largest size you choose, for players, car stereos and devices that cannot show large or PNG covers. The music is not touched.

**Paste, type and edit lyrics.** **Paste Lyrics…** on the Lyrics tab opens a window with the song's lyrics, or an empty one when it has none. Paste lyrics from anywhere, type them, or correct the ones it has. Text with time stamps such as `[01:23.45]` is saved as synced lyrics, and any other text as plain lyrics. **Edit Lyrics…** opens the lyrics as a list of lines, each with the time it is sung at and its words. Change either, add a line with **+** or **Add Line**, remove one with **×**, and while the song plays, the clock beside a line sets its time to where the song is, so you can time the lyrics as you listen. You can also switch between synced lyrics and plain text. Lyrics are written back where they came from; the audio is never changed and no lyrics file is deleted.

**Choose several songs.** In any song list, Ctrl-click (Cmd-click on a Mac) adds or takes away a song, Shift-click chooses everything from the last song clicked, and Ctrl+A (Cmd+A) chooses the whole list; Esc lets go. Right-click one of the chosen songs to play, queue, like, label, add to a playlist or a mood, get lyrics for, check, show or delete all of them at once. **Properties…** of several songs shows the values they share and "Several values" where they differ, and writes only the fields you change. Up Next works the same way: choose several rows and press Delete to take them out together.

**Column widths.** Drag the line between two column headings of a song list to make a column wider or narrower; the widths are remembered for each kind of list. Double-click the line to fit the column to its longest text, and **Reset Columns** in the headings' menu goes back to the automatic widths.

**Rename and merge artists and albums.** Artists and album artists have **Rename artist…** and **Merge into…** in their menus, and the Artists, Album Artists and Albums pages choose several cards with **Select** (or Ctrl-click; Cmd-click on a Mac) to merge or rename them, or merge two by dragging one card onto the other, as the Genres page does. A renamed artist changes wherever a song's artist or album artist names it, and in a duet only that artist changes. An album's menu has **Rename Album…** and **Merge into…**; merged albums become one album, and when their track numbers clash (two discs that were two albums) the app offers to number the discs 1, 2, … for you. Composers can now be merged like genres too. A question always says first how many songs change, and only their tags are written.

**Your own moods.** If the player guessed a song's mood wrong, put it right: **Add to Mood** in a song's menu puts it into Happy, Sad, Chill or Intense, and **Remove from this mood** on a mood's page takes it out. The mood analysis learns from your choices: songs that sound like the ones you chose follow them, so it gets closer to what each mood means to you the more songs you choose. **Back to the Analysis** forgets a choice, and Details shows whether a mood is the analysis's, yours, or learned from yours.

**Shuffle your way.** The shuffle button's menu has new options under its modes. **Keep to the same** Mood, Genre, Artist or Era (decade): while shuffling, the songs that come next share every ticked one with the song the shuffle started from, so Mood and Era together play songs of the same mood from the same decade. **No repeats within** 10, 25, 50 or 100 songs keeps the songs you just heard for the end, so they come again only when nothing else is left. Up Next follows at once, and the choices are remembered.

**Artists in Search as tiles.** The artists that Search finds are now tiles as large as the album covers below them. Each tile shows up to four of the artist's album covers, the name, and the number of albums and songs, as on the Artists page. Click a tile to open the artist's page, or right-click it for the artist's menu.

**See what runs in the background.** Whatever the player is doing in the background now shows at the bottom left, on every page: updating the library, downloading lyrics (from Get lyrics, an album or the whole library), the lyrics of a quality scan, the MusicBrainz lookup, the mood analysis and the loudness measurement. The most important one has a thin progress bar and **×** to stop it; when more run at once, **+2 more** opens a small panel with each of them and its own **Cancel**. Closing the Download synced lyrics window no longer stops the download: it goes on, its row shows how far it is, and a click on the row brings the window back. On Now Playing, a song without lyrics says **Looking for lyrics…** while they are being looked up, and **No lyrics found** when LRCLIB has none.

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

## Credits

Synced lyrics come from [LRCLIB](https://lrclib.net) and the people who contribute to it, and the lyrics feature is modelled on LRCGET by tranxuanthang ([github.com/tranxuanthang/lrcget](https://github.com/tranxuanthang/lrcget)), who also makes LRCLIB. Both are MIT-licensed, and Real-Hi-Res's own lyrics code contains no code from either. The app credits them in the lyrics window and in the About box (Settings → About Universal Music Player). Thank you to them.

Song information comes from [MusicBrainz](https://musicbrainz.org) and the people who contribute to it (core data CC0, genres CC BY-NC-SA 3.0); the app's MusicBrainz code is its own, written against MusicBrainz's published web service, and contains no code from MusicBrainz or Picard. Covers found with Search Cover Online → MusicBrainz… come from the [Cover Art Archive](https://coverartarchive.org), a joint project of MusicBrainz and the Internet Archive; the pictures belong to their owners.

On Windows and Linux the app uses the [Inter](https://rsms.me/inter/) typeface by The Inter Project Authors (SIL Open Font License 1.1; its licence is in every package). It plays sound through [cpal](https://github.com/RustAudio/cpal) (Apache License 2.0). Its VST host is its own code, written against the VST 2.4 plugin interface, without Steinberg's SDK. VST is a trademark of Steinberg Media Technologies GmbH.

The bundled FFmpeg executables are licensed separately (LGPL on Windows and Linux, GPL on macOS). See `FFMPEG-NOTICE.txt` inside the package.
