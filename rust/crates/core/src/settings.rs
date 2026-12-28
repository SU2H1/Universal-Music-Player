//! User-adjustable settings, shared by the GUI and the CLI, and by the Python
//! and the Rust version: both read and write the same `settings.json`.
//!
//! * Windows: %APPDATA%\RealHiRes\settings.json
//! * macOS:   ~/Library/Application Support/RealHiRes/settings.json
//! * Linux:   $XDG_CONFIG_HOME/realhires/settings.json (default ~/.config/realhires)
//!
//! Every field carries metadata (group, label, help, limits, kind) so the GUI
//! can build its Settings window from it.  Unknown keys are ignored and invalid
//! values fall back to the default, so an old or hand-edited file never stops
//! the program from starting.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::json::{self, Value};

pub const GROUPS: [&str; 13] = [
    "Library",
    "Playback",
    "Appearance",
    "Lyrics",
    "Scrobbling", // 2.8 (item 18)
    "Network",    // 2.13 (item 10)
    "Detection",
    "Scanning",
    "Saved results",
    "Display",
    "Fixing",
    "Log",     // APK 1.2: Debug mode
    "Updates", // 2.8 (item 15)
];
pub const LYRICS_SAVE_CHOICES: [&str; 4] = [
    "An .lrc file next to the song",
    "Inside the audio file (MP3, FLAC)",
    "Both: .lrc file and inside the audio file",
    "Plain lyrics inside the audio file (no timing)",
];
/// When the app may fetch from the internet what it looks up by itself (Android 1.3.0, the
/// user's ask of 2026-12-15: "Add option to download metadata/properties when on WiFi only, etc",
/// then their choice of the three ways). Shown on a phone only; a computer counts as on Wi-Fi.
pub const DOWNLOAD_CHOICES: [&str; 3] = ["On Wi-Fi and mobile data", "On Wi-Fi only", "Never"];
/// How strongly the full-screen player's cover follows the phone's tilt (Android 1.4.0, the
/// user's ask of 2026-12-16: "Make jacket with gyro dynamic or allow user to choose how reactive
/// it is"); Lively is the default, Gentle is Android 1.3.0's movement.
pub const TILT_CHOICES: [&str; 3] = ["Gentle", "Lively", "Strong"];
/// When a phone connects to its computer's library by itself (Android 1.14, the user's ask of
/// 2026-12-27: "Add options to auto connect to desktop"); the second is what it did before.
pub const CONNECT_CHOICES: [&str; 3] = ["Every time the app opens", "Unless I disconnected", "Only when I tap Connect"];
/// After how long without a song a phone leaves that library by itself (the user's asks of
/// 2026-12-26 and 27: "After 5 minutes of not playing a song disconnect automatically", "disconnect
/// after X minute or never"), and the minutes of each (`Settings::disconnect_minutes()`).
pub const DISCONNECT_CHOICES: [&str; 8] =
    ["After 1 minute", "After 3 minutes", "After 5 minutes", "After 10 minutes", "After 15 minutes", "After 30 minutes", "After 1 hour", "Never"];
const DISCONNECT_MINUTES: [u64; 7] = [1, 3, 5, 10, 15, 30, 60];
/// Settings shown on a phone only (Android 1.3.0): what the app downloads by itself, and the
/// cover moving as the phone tilts (and how strongly, 1.4.0); 2.43: receiving songs from a computer;
/// Android 1.11: smaller songs from it on mobile data; 1.13: leaving its library by itself; 1.14:
/// connecting to it by itself.
pub const PHONE_ONLY: [&str; 7] = ["internet_downloads", "tilt_cover", "tilt_strength", "receive_songs", "save_mobile_data", "connect_when", "disconnect_after"];
/// Settings the Android app does not show: Discord's own app on the same computer is asked.
pub const COMPUTER_ONLY: [&str; 1] = ["discord_status"];
/// The built-in theme names (2.0); with the user's own themes: `themes::names()`.
pub const THEMES: [&str; 12] = [
    "Match the system",
    "Light",
    "Dark",
    "Midnight",
    "Graphite",
    "Forest",
    "Ocean",
    "Sepia",
    "Rose",
    "Mainstream",
    "Ethical",
    "Skin Head",
];
pub const SETTINGS_VERSION: i64 = 160;
/// How the player's Library page shows its entries (2.3).
pub const LIBRARY_LAYOUTS: [&str; 2] = ["Tiles", "List"];

pub const ALL_VERDICTS: [&str; 7] =
    ["FAKE LOSSLESS", "FAKE HI-RES", "SUSPICIOUS", "REAL HI-RES", "NOT HI-RES", "LOSSY FORMAT", "ERROR"];
pub const COLORMAPS: [&str; 4] = ["inferno", "viridis", "magma", "gray"];
pub const DEFAULT_EXTENSIONS: &str = ".flac .wav .wave .w64 .rf64 .aif .aiff .aifc .caf .m4a .mp4 .alac .ape .wv \
                                      .tta .tak .dsf .dff .mka .ogg .oga .opus .mp3 .aac .wma .mpc .ac3 .dts";

/// What kind of value a setting holds (the GUI picks its widget from this).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Float,
    Int,
    Bool,
    Str,
    Choice,
    Multi,
    /// a list of folders (2.0: the library folders)
    Paths,
    /// a list of names the user types (2.6, 1ae: the artist names never split)
    Names,
}

/// A setting's value, independent of its Rust type.
#[derive(Clone, Debug, PartialEq)]
pub enum SValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Str(String),
    List(Vec<String>),
}

impl SValue {
    pub fn to_json(&self) -> Value {
        match self {
            SValue::Float(f) => Value::Float(*f),
            SValue::Int(i) => Value::Int(*i),
            SValue::Bool(b) => Value::Bool(*b),
            SValue::Str(s) => Value::Str(s.clone()),
            SValue::List(l) => Value::Array(l.iter().map(|s| Value::Str(s.clone())).collect()),
        }
    }

    /// The value as `--list-settings` prints it (Python's `repr`).
    pub fn repr(&self) -> String {
        match self {
            SValue::Float(f) => crate::pyfmt::repr_float(*f),
            SValue::Int(i) => i.to_string(),
            SValue::Bool(b) => if *b { "True" } else { "False" }.into(),
            SValue::Str(s) => py_str_repr(s),
            SValue::List(l) => format!("[{}]", l.iter().map(|s| py_str_repr(s)).collect::<Vec<_>>().join(", ")),
        }
    }
}

fn py_str_repr(s: &str) -> String {
    if s.contains('\'') && !s.contains('"') {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

trait SettingType: Sized {
    fn to_value(&self) -> SValue;
    fn from_value(v: SValue) -> Option<Self>;
}

impl SettingType for f64 {
    fn to_value(&self) -> SValue {
        SValue::Float(*self)
    }
    fn from_value(v: SValue) -> Option<Self> {
        match v {
            SValue::Float(f) => Some(f),
            SValue::Int(i) => Some(i as f64),
            _ => None,
        }
    }
}
impl SettingType for i64 {
    fn to_value(&self) -> SValue {
        SValue::Int(*self)
    }
    fn from_value(v: SValue) -> Option<Self> {
        match v {
            SValue::Int(i) => Some(i),
            _ => None,
        }
    }
}
impl SettingType for bool {
    fn to_value(&self) -> SValue {
        SValue::Bool(*self)
    }
    fn from_value(v: SValue) -> Option<Self> {
        match v {
            SValue::Bool(b) => Some(b),
            _ => None,
        }
    }
}
impl SettingType for String {
    fn to_value(&self) -> SValue {
        SValue::Str(self.clone())
    }
    fn from_value(v: SValue) -> Option<Self> {
        match v {
            SValue::Str(s) => Some(s),
            _ => None,
        }
    }
}
impl SettingType for Vec<String> {
    fn to_value(&self) -> SValue {
        SValue::List(self.clone())
    }
    fn from_value(v: SValue) -> Option<Self> {
        match v {
            SValue::List(l) => Some(l),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub name: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub help: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub choices: &'static [&'static str],
    pub kind: Kind,
    pub default: SValue,
}

fn s(v: &str) -> String {
    v.to_string()
}

fn cpu_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

macro_rules! settings {
    ($( $name:ident : $ty:ty = $default:expr, $group:expr, $label:expr, $help:expr, $kind:ident,
        $min:expr, $max:expr, $choices:expr; )*) => {
        /// Every setting (the same names and meanings as the Python version).
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings { $( pub $name: $ty, )* }

        impl Default for Settings {
            fn default() -> Self { Settings { $( $name: $default, )* } }
        }

        impl Settings {
            /// Metadata of every field, in declaration order.
            pub fn field_info() -> Vec<FieldInfo> {
                vec![ $( FieldInfo {
                    name: stringify!($name), group: $group, label: $label, help: $help,
                    min: $min, max: $max, choices: $choices, kind: Kind::$kind,
                    default: <$ty as SettingType>::to_value(&$default),
                }, )* ]
            }

            pub fn get(&self, name: &str) -> Option<SValue> {
                match name { $( stringify!($name) => Some(self.$name.to_value()), )* _ => None }
            }

            fn put(&mut self, name: &str, v: SValue) -> bool {
                match name {
                    $( stringify!($name) => match <$ty as SettingType>::from_value(v) {
                        Some(x) => { self.$name = x; true }
                        None => false
                    }, )*
                    _ => false,
                }
            }
        }
    };
}

const NUMS: &[&str] = &[];
const VERDICTS: &[&str] = &ALL_VERDICTS;
const MAPS: &[&str] = &COLORMAPS;

settings! {
    // ---- Library (2.0, the player) -----------------------------------------
    library_folders: Vec<String> = vec![], "Library", "Library folders",
        s("The folders whose songs make up your music library. Every audio file in them and in their sub-folders \
           is listed in the player, with the title, artist, album and genre from its tags. On the command line, \
           separate several folders with ';' on Windows and ':' elsewhere."), Paths, None, None, NUMS;
    scan_library_on_start: bool = false, "Library", "Check new songs automatically",
        s("When the app starts, and whenever the library finds new or changed songs, analyse the library songs \
           that have not been checked for fake hi-res and fake lossless yet, in the background. Songs checked \
           before are answered from the saved results at once. What happens to the fakes it finds is set under \
           Fixing → After a scan."), Bool, None, None, NUMS;
    lyrics_while_scanning: bool = false, "Library", "Download lyrics while scanning",
        s("While a scan runs, look each song up on LRCLIB as soon as it has been analysed and save its lyrics as \
           set on the Lyrics tab (one request at a time, as LRCLIB asks)."), Bool, None, None, NUMS;
    analyse_moods: bool = true, "Library", "Analyse moods and tempo",
        s("Listen to each song of the library on this computer, one at a time in the background, for its tempo \
           (BPM), energy, brightness and key, and give it the estimated labels of the Moods page: Happy, Sad, Chill \
           or Intense, and Up-tempo, Mid-tempo or Slow. Nothing is sent anywhere, and a song is analysed again only \
           when its file changes. The labels are a guess from the sound, not a fact about the song."), Bool, None,
        None, NUMS;
    // 2.8 (issue #13 item 13): `librarydata`
    library_data: bool = true, "Library", "Keep likes, playlists and history with the library",
        s("Also keep the likes, dislikes, playlists, colour labels and play history of each library folder's songs \
           in a hidden folder .universal-music-player at the top of the library folder, with their Quality Check \
           results, moods and loudness, so they come along when the folder is used on another computer or under \
           another drive letter. A folder that cannot be written to is only read."), Bool, None, None, NUMS;
    library_data_auto: bool = true, "Library", "Bring in another computer's data by itself",
        s("When a library folder holds likes, playlists, play history and other data from another computer, bring \
           them in as soon as the library has been read, keeping this computer's choice where both changed the \
           same thing; the foot of the sidebar says what came in. Off: a row there asks first."), Bool, None, None, NUMS;

    // 2.6 (1ae): names kept whole by `musiclib::split_artists()`, as `COMMON_ARTISTS` are
    artist_whole_names: Vec<String> = vec![], "Library", "Artist names that are never split",
        s("Names with a comma, & or / that are one artist, such as Tyler, the Creator. Fields of several artists \
           are split at ', ', ' & ', ' x ' and ' / ', but never inside a name of this list; well-known names \
           such as Earth, Wind & Fire are kept whole already. Letter case does not matter. On the command line, \
           separate several names with ';'."), Names, None, None, NUMS;
    // 2.6.1 (1bc): genre names kept whole by `musiclib::split_genres()`, as `COMMON_GENRES` are
    genre_whole_names: Vec<String> = vec![], "Library", "Genre names that are never split",
        s("Names with a comma, & or / that are one genre, such as Funk & Soul. Genre fields are split at ';' and \
           ',', and at '/' and '&' where a part is a genre of its own, but never inside a name of this list; \
           common names such as R&B and Drum & Bass are kept whole already. Letter case does not matter. On the \
           command line, separate several names with ';'."), Names, None, None, NUMS;
    // 2.9 (item 11): Edit Info and Rename… of a genre take only names of the genre map
    genre_map_only: bool = false, "Library", "Only allow genres on the genre map",
        s("When you change a song's genre or rename a genre, accept only names that are on the Every Noise at \
           Once genre map (with your own renames and added genres). Whether or not this is on, typing a genre \
           suggests names from the map and offers \"Did you mean\" for a typo."), Bool, None, None, NUMS;
    // 2.9.1: the user asked to be able to hide or show the warning sign of genres not on the map
    genre_map_warning: bool = true, "Library", "Mark genres that are not on the genre map",
        s("Show a warning sign at the top right of each genre on the Genres page whose name the Every Noise at \
           Once genre map does not have (hover over the sign to see why), and before \
           such a genre on the Song Map. Turn this off to hide the signs; the genre map's playlists and the \
           Song Map work the same either way."), Bool, None, None, NUMS;
    song_map_mine_only: bool = false, "Library", "Song Map shows only the genres of my library",
        s("Show only the genres your library has on the Song Map page, instead of the whole genre map with the \
           others in grey."), Bool, None, None, NUMS;
    // the user's ask of 2026-12-23: "map should have option to only display default labelings too"
    song_map_original: bool = false, "Library", "Song Map shows only the map's own genres",
        s("Show the genre map as Every Noise at Once made it: without the genres you added and those placed by \
           how their songs sound, and with the map's own names for genres you renamed. Nothing of yours is \
           lost; turn this off to see it again."), Bool, None, None, NUMS;
    // 2.10: the user asked for a For You playlist every month, with an option to turn it off
    monthly_mix: bool = true, "Library", "Make a For You playlist every month",
        s("Once a month, save a mix of up to 50 songs as a playlist named after the month, such as For You · \
           December 2026: favourites, songs you have not played for a while and new songs close to what you like, \
           chosen as the Daily Mix chooses them. The playlists of past months stay until you delete them. Turn this \
           off to stop making them; the playlists already made are kept."), Bool, None, None, NUMS;
    musicbrainz_auto: bool = false, "Library", "Add song information from MusicBrainz automatically",
        s("When new songs come into the library, look those that miss some information (artist, album, album \
           artist, release date, track number or genre) up on MusicBrainz and fill in what is missing. Only a \
           certain match is used, and information already in a tag is never replaced. Each song is looked up once, \
           one request per second, as MusicBrainz asks. Off: use Acquire Metadata… in a song's or an album's \
           right-click menu."), Bool, None, None, NUMS;
    // 2.32: the user asked for artist photos and album descriptions from MusicBrainz and Wikipedia;
    // 2.33: looked up in the background after each library update (the user's ask)
    online_info: bool = true, "Library", "Artist and album information from the internet",
        s("Show the photos of artists and composers, a short description of them on their pages and a short \
           description of the album on album pages, from Wikipedia and Wikimedia Commons, found through \
           MusicBrainz. After each library update, the albums, artists and composers not looked up yet are looked \
           up in the background, one request at a time (a page you open comes first), so that their pages are \
           ready. Only the names of the artist, the composer and the album are sent, and for a composer the titles \
           of up to two songs; what is found is kept, so each is looked up once. Off: artists and composers show \
           album covers (or the photo you chose), and no page shows a description."), Bool, None, None, NUMS;
    // 2.65: the user asked for the genres of albums on Wikipedia, without duplicates and only those
    // of the Song Map, and for "option for on or off"
    wiki_genres: bool = true, "Library", "Add the genres albums have on Wikipedia",
        s("Give every album the genres its Wikipedia page names, beside those in your files: on the album's page, on \
           Genres, on the Song Map, in the mixes and wherever else genres count. Only genres of the Song Map are \
           added, and none twice, also when it is written differently (Hip-Hop, hip hop). Your files are not changed. \
           This needs \"Artist and album information from the internet\", which looks the albums up. Off: only the \
           genres in your files count."), Bool, None, None, NUMS;
    musicbrainz_server: String = s("https://musicbrainz.org"), "Library", "MusicBrainz server",
        s("Address of the MusicBrainz server the song information comes from. Change it only for a mirror of your \
           own."), Str, None, None, NUMS;
    // Android 1.3.0 (the user's ask of 2026-12-15, then their choice of three ways); a phone's only
    internet_downloads: String = s(DOWNLOAD_CHOICES[0]), "Library", "Download from the internet",
        s("When the app may fetch what it looks up by itself: artist and album information and photos, song \
           information from MusicBrainz and lyrics while scanning. On Wi-Fi only, it waits while the phone uses \
           mobile data and goes on once it is on Wi-Fi again; Never stops it. What was found before is still shown, \
           and what you start yourself (Acquire Metadata…, Get lyrics…) is not held back."), Choice, None, None, &DOWNLOAD_CHOICES;

    // ---- Playback (2.0) ---------------------------------------------------
    output_device: String = s(""), "Playback", "Output device",
        s("The sound device the player plays through. Empty = the system's default device. On Windows the \
           ASIO drivers installed are listed too, as \"ASIO: …\": they take the sound without the Windows mixer."), Str, None, None, NUMS;
    // 2.14 (issue #13 item 7): which equalizer a song with one of its own plays with while the
    // output device has a paired preset (`deviceeq::WINS`)
    device_eq_wins: String = s(crate::deviceeq::WINS[0]), "Playback", "When a song has its own equalizer",
        s("What a song with an equalizer of its own (chosen in its Properties) plays with while the output device \
           has a paired preset (chosen in the Equalizer window): the device's paired preset, or the song's own \
           equalizer. Songs without one of their own always play with the device's paired preset."),
        Choice, None, None, &crate::deviceeq::WINS;
    gapless: bool = true, "Playback", "Gapless playback",
        s("Start the next song without a pause, so albums that flow from track to track play as one."), Bool, None,
        None, NUMS;
    // 2.42 (the user's ask of 2026-12-22): `Player::blend()`
    crossfade_s: f64 = 0.0, "Playback", "Crossfade (seconds)",
        s("Blend the end of each song into the start of the next one over this many seconds; 0 turns it off. Songs \
           that follow each other on their album are not blended, so albums that flow from track to track stay as \
           they are. The sound device keeps its sample rate while songs are blended, so a song of another rate is \
           converted to it. With bit-perfect playback on, songs are never blended."), Float, Some(0.0), Some(12.0), NUMS;
    bit_perfect: bool = false, "Playback", "Bit-perfect playback",
        s("Send each song's samples to the sound device exactly as they are in the file: at the song's own sample \
           rate, without the equalizer, the volume control or resampling, and with the device to this app alone \
           where the system allows it (exclusive mode or an ASIO driver on Windows, the ALSA hardware device on Linux, a USB DAC's \
           bit-perfect mode on Android 14 and later; on macOS the device is switched to the song's rate). Set the \
           volume on your amplifier or DAC. While a song plays this way, other programs may not be heard."), Bool, None, None, NUMS;
    // 2.5: ReplayGain, resampling, the output format and dither (`replaygain`, `audioout`, `dither`)
    replaygain: String = s("Off"), "Playback", "ReplayGain",
        s("Play every song (Track) or every album (Album) about as loud as the others. The gain comes from the \
           song's ReplayGain tags; for a song without them the player measures the loudness itself, in the \
           background, one song at a time, and keeps the result in its library (your files are never changed). \
           Album keeps the differences between the songs of an album and falls back to the track's gain."),
        Choice, None, None, &crate::replaygain::MODES;
    replaygain_preamp_db: f64 = 0.0, "Playback", "ReplayGain pre-amp (dB)",
        s("Added to every ReplayGain gain: above 0 plays everything louder, below 0 quieter."), Float, Some(-12.0),
        Some(12.0), NUMS;
    replaygain_prevent_clipping: bool = true, "Playback", "ReplayGain: prevent clipping",
        s("Lower a song's gain as far as needed so that its loudest peak stays within full scale."), Bool, None,
        None, NUMS;
    resampler_quality: String = s("High"), "Playback", "Resampling quality",
        s("How carefully a song is converted when it cannot play at its own sample rate: Standard, High or Very \
           high (soxr with a precision of 20, 28 or 33 bits; an FFmpeg without soxr uses its own resampler with a \
           32-, 64- or 128-tap filter). Higher takes a little more processor time."), Choice, None, None,
        &crate::audioout::QUALITIES;
    resample_to: String = s("Only when the device needs it"), "Playback", "Resample to",
        s("Convert every song to one sample rate, when the device runs at it. \"Only when the device needs it\" \
           plays each song at its own rate wherever the device can. A TV or monitor connected to a Mac stays at \
           the rate it runs at instead, because changing it between songs can leave it without sound."), Choice, None, None,
        &crate::audioout::RESAMPLE_CHOICES;
    output_format: String = s("32-bit float"), "Playback", "Output format",
        s("The sample format the sound device is opened with: 32-bit float, or 16-, 24- or 32-bit integers. When \
           the device does not offer it, the nearest format it has is used, and Playback info says so. With \
           bit-perfect playback the format follows the song instead."), Choice, None, None,
        &crate::audioout::OUTPUT_FORMATS;
    dither: String = s("TPDF"), "Playback", "Dither",
        s("How samples are rounded when the app itself converts them to integers (for a device opened with \
           integers: an integer output format, or a device without a float format; with bit-perfect playback \
           too, for a song the device's format does not hold or while the equalizer, ReplayGain or a fixed rate \
           changes it): Off, TPDF (a tiny triangular noise that turns rounding errors into a steady, very quiet \
           hiss) or Noise shaping (the same, with the hiss moved to the highest frequencies, where the ear hardly \
           hears it). A song that already fits the format and is not changed is never \
           dithered."), Choice, None, None, &crate::dither::MODES;
    // issue #13 item 35 (the user's ask of 2026-12-13): "add option to skip/not include instrumental
    // songs in shuffle/replay or automatically made playlists"
    leave_out_instrumental: bool = false, "Playback", "Leave out instrumental songs",
        s("Songs marked as instrumental are left out of shuffle, of Repeat album, of the For You mixes and of the \
           month's For You playlist. A list with nothing but instrumental songs, such as the Instrumental playlist, \
           still plays as it is, and so does a song you choose or queue yourself. Mark a song with Mark as \
           Instrumental in its menu; songs LRCLIB lists as instrumental are marked by the lyrics download."), Bool,
        None, None, NUMS;
    // 2.4: where songs were played (`places`); off until the user turns it on
    play_location: bool = false, "Playback", "Remember where songs were played",
        s("Store the approximate place (city, region and country) with each song in the play history, for Your \
           Stats. The place is asked from the location service below when the app starts and again at most every 2 \
           hours while music plays: only that request goes out, and the service sees this device's IP address and \
           the app's name, never a song, path or tag. A phone that is allowed to know its approximate location \
           uses that instead. The places are kept only with the play history. Off: nothing is asked and no place \
           is stored."), Bool, None, None, NUMS;
    location_server: String = s(crate::places::DEFAULT_SERVER), "Playback", "Location service",
        s("Address the approximate place is asked from: FreeIPAPI's free service, which needs no account or key \
           (terms: freeipapi.com/terms). Another service that answers with the same kind of JSON can be used."), Str,
        None, None, NUMS;

    // ---- Appearance (2.0)---------------------------------------------------
    language: String = s(crate::i18n::DEFAULT_LANGUAGE), "Appearance", "Language",
        s("The language of the app's menus, pages and windows: English or 日本語 (Japanese). The information of your \
           songs is shown as it is in their tags, and the command-line tool always writes English."), Choice, None,
        None, &crate::i18n::LANGUAGES;
    font_family: String = s(""), "Appearance", "Font",
        // 2.11: the themes' own fonts (`themes::THEME_FONTS`)
        s("The font of the app. Empty = the theme's font when it has one and it is installed (Mainstream: the \
           system's sans-serif font, Helvetica Neue, Helvetica or Arial; Ethical: Avenir Next LT Pro, then as \
           Mainstream; Skin Head: Amazon Ember, then as Mainstream), else SF Pro, the system font, on macOS and \
           Inter on Windows and Linux (SF Pro may only be used on Apple systems). Any font installed on your \
           computer can be chosen."), Str, None, None, NUMS;
    // 2.20 (issue #13 item 17): the size of the app's text, with the controls around it
    text_size: i64 = 100, "Appearance", "Text size (%)",
        s("How large the app's text is, in percent of the normal size (100). The buttons, rows and windows around \
           it grow or shrink with it, so nothing is cut off."), Int, Some(80.0), Some(130.0), NUMS;
    // 2.21 (issue #13 item 19): the flames of listening streaks
    show_streaks: bool = true, "Appearance", "Show listening streaks",
        s("A flame at the top right of the songs, albums and artists you have played on 3 or more days in a row, up \
           to today or yesterday, and on the days of your listening streaks in Your Stats' calendar. Off hides them \
           everywhere."), Bool, None, None, NUMS;
    // Android 1.3.0 (the user's ask of 2026-12-15, "where I tilt my phone, the jacket also looks
    // like moving"): the full-screen player's cover follows the phone's tilt (phone only)
    tilt_cover: bool = true, "Appearance", "Move the cover when the phone tilts",
        s("On a phone: the full-screen player's cover moves a little as you tilt the phone, as if it lay under the \
           glass. The phone's motion sensor is used only while the full-screen player shows. Off: the cover stays \
           still."), Bool, None, None, NUMS;
    // Android 1.4.0 (the user's ask of 2026-12-16, "Make jacket with gyro dynamic or allow user
    // to choose how reactive it is"): how strongly it moves (phone only)
    tilt_strength: String = s(TILT_CHOICES[1]), "Appearance", "How strongly the cover moves",
        s("On a phone, with \"Move the cover when the phone tilts\" on: how far the full-screen player's cover moves \
           for a turn of the phone and how long it stays moved. Gentle moves it a little; Lively moves it about \
           twice as far; Strong moves it the farthest, so a little more of the picture's edges is cut off."), Choice, None, None, &TILT_CHOICES;
    library_layout: String = s("Tiles"), "Appearance", "Library page",
        s("How the Library page shows All Songs, Folders, Albums and its other entries: as tiles, several side by \
           side, or as a list with one entry per row. The two buttons at the right of the Library page's title \
           switch it too."), Choice, None, None, &LIBRARY_LAYOUTS;
    theme: String = s("Match the system"), "Appearance", "Theme",
        // 2.6 (1u): "Mainstream" is the Rust app's alone, so the text differs from Python's (2.11: Ethical too)
        s("The colours of the app: \"Match the system\" (light or dark as the system is), a built-in theme (Light, \
           Dark, Midnight, Graphite, Forest, Ocean, Sepia, Rose, Mainstream, Ethical, Skin Head), one of your own \
           themes, or a theme file put into the themes folder."), Str, None, None, NUMS;

    // ---- Detection ------------------------------------------------------
    cliff_db: f64 = 25.0, "Detection", "Upsampling cliff (dB)",
        s("Minimum level drop at the Nyquist frequency of a lower sample rate (22.05 kHz for 44.1 kHz, 24 kHz for \
           48 kHz, ...) that marks a file as upsampled. Lower = stricter, more files flagged."),
        Float, Some(5.0), Some(150.0), NUMS;
    cliff_strong_db: f64 = 40.0, "Detection", "High-confidence cliff (dB)",
        s("A cliff at least this deep is reported with high confidence."), Float, Some(5.0), Some(200.0), NUMS;
    lossy_cliff_db: f64 = 25.0, "Detection", "Lossy cut-off drop (dB)",
        s("Minimum drop within ~1 kHz that counts as an MP3/AAC encoder low-pass (the sign of a fake FLAC/WAV made \
           from a lossy file)."), Float, Some(5.0), Some(150.0), NUMS;
    lossy_min_khz: f64 = 11.0, "Detection", "Lossy cut-off search from (kHz)",
        s("Lowest frequency at which a lossy encoder low-pass is searched for."), Float, Some(4.0), Some(22.0), NUMS;
    lossy_max_khz: f64 = 20.3, "Detection", "Lossy cut-off search up to (kHz)",
        s("Highest frequency at which a lossy low-pass is searched for. Raising it towards 21 kHz also catches \
           320 kbps MP3s but may flag genuine CD masters with a steep filter."), Float, Some(10.0), Some(23.0), NUMS;
    ultrasonic_khz: f64 = 24.5, "Detection", "Ultrasonic content expected above (kHz)",
        s("A high-sample-rate file with no content above this frequency (and no cliff) is reported as SUSPICIOUS."),
        Float, Some(15.0), Some(60.0), NUMS;
    steep_drop_db: f64 = 20.0, "Detection", "Brick-wall edge (dB)",
        s("Drop across the bandwidth edge that counts as a brick-wall filter."), Float, Some(5.0), Some(150.0), NUMS;
    content_margin_db: f64 = 10.0, "Detection", "Content above noise floor (dB)",
        s("How far above the noise floor a frequency band must be to count as real content."),
        Float, Some(1.0), Some(60.0), NUMS;
    relevant_range_db: f64 = 110.0, "Detection", "Ignore content below peak by (dB)",
        s("Content more than this far below the loudest part of the spectrum is ignored (removes resampler \
           artefacts)."), Float, Some(40.0), Some(200.0), NUMS;
    bit_threshold_pct: f64 = 0.5, "Detection", "Bit-usage threshold (%)",
        s("A bit position counts as used when at least this share of samples uses it. Real 24-bit audio uses its \
           lowest bit in ~50 % of samples."), Float, Some(0.001), Some(25.0), NUMS;
    deep_cliff_db: f64 = 45.0, "Detection", "Deep upsampling cliff (dB)",
        s("Minimum drop from just below a lower Nyquist frequency to the quietest part of the band above it \
           (104-130 % of that frequency). Catches soft resamplers such as FFmpeg's default one, whose cliff is too \
           gradual for the narrow test."), Float, Some(10.0), Some(200.0), NUMS;
    deep_cliff_strong_db: f64 = 60.0, "Detection", "High-confidence deep cliff (dB)",
        s("A deep cliff at least this large is reported with high confidence."), Float, Some(10.0), Some(250.0), NUMS;
    mid_ratio: f64 = 0.975, "Detection", "Resampler mid-point ratio",
        s("Expert: where resamplers put their -6 dB point relative to the source Nyquist (about 0.955 for soxr, 1.0 \
           for FFmpeg's default); used to choose between neighbouring source rates (44.1 vs 48 kHz)."),
        Float, Some(0.8), Some(1.1), NUMS;
    analog_floor_db: f64 = 15.0, "Detection", "Converter noise above rounding noise (dB)",
        s("A dull high-rate file counts as really recorded at its rate when its 26-40 kHz band holds an even noise \
           floor at least this far above the rounding noise (real converters leave 25-40 dB; an upsample leaves \
           about 0-5 dB)."), Float, Some(6.0), Some(60.0), NUMS;
    grid_strength: f64 = 0.35, "Detection", "Value-grid strength",
        s("Expert: how strongly the sample values must line up on an even grid before a file counts as a scaled or \
           dithered 16-bit master (0-1; real 24-bit audio stays below 0.05, a scaled 16-bit master reaches \
           0.85-1.0)."), Float, Some(0.1), Some(0.95), NUMS;

    // ---- Scanning -------------------------------------------------------
    jobs: i64 = 0, "Scanning", "Parallel jobs (0 = automatic)",
        format!("How many files are analysed at the same time. 0 uses one job per CPU core ({} on this computer), \
                 which is the fastest setting: more jobs than cores do not scan faster, they only use more memory. \
                 Up to 512 are allowed.", cpu_count()),
        Int, Some(0.0), Some(512.0), NUMS;
    max_seconds: f64 = 0.0, "Scanning", "Analyse at most (seconds, 0 = whole file)",
        s("Analysing only the start of each file is faster but can miss content."), Float, Some(0.0), Some(36000.0), NUMS;
    quick_scan_seconds: f64 = 90.0, "Scanning", "Quick scan length (seconds)",
        s("Length analysed when 'Quick scan' is ticked in the toolbar."), Float, Some(5.0), Some(3600.0), NUMS;
    recursive: bool = true, "Scanning", "Include sub-folders", s("Scan folders recursively."), Bool, None, None, NUMS;
    extensions: String = s(DEFAULT_EXTENSIONS), "Scanning", "File extensions",
        s("Space- or comma-separated list of file extensions to scan."), Str, None, None, NUMS;

    // ---- Saved results --------------------------------------------------
    save_results: bool = true, "Saved results", "Save results and reuse them",
        s("Remember the result of every scanned file, so a file that has not changed since is not analysed again: on \
           the next scan, after restarting and after updating Real-Hi-Res. Changing a Detection setting analyses the \
           files again."), Bool, None, None, NUMS;
    rescan_outdated: bool = false, "Saved results", "Re-scan results of older detection rules",
        s("When an update of Real-Hi-Res improves the detection rules, results saved by the older rules are kept and \
           marked. Turn this on to analyse those files again automatically during the next scan; otherwise use \
           'Re-scan files checked by older rules'."), Bool, None, None, NUMS;
    saved_graphs_mb: i64 = 500, "Saved results", "Space for saved graphs (MB, 0 = none)",
        s("Each file's spectrogram and spectrum take about 30-90 KB. Above this size the graphs viewed longest ago are \
           dropped (their results stay) and drawn again when the file is selected."),
        Int, Some(0.0), Some(100000.0), NUMS;

    // ---- Display --------------------------------------------------------
    shown_verdicts: Vec<String> = vec![s("FAKE LOSSLESS"), s("FAKE HI-RES"), s("SUSPICIOUS")], "Display",
        "Verdicts listed by default", s("Which verdicts the result list shows when the app starts."),
        Multi, None, None, VERDICTS;
    show_summary_popup: bool = true, "Display", "Show summary after each scan",
        s("Pop up the percentage breakdown when a scan finishes."), Bool, None, None, NUMS;
    double_click: String = s("Open folder"), "Display", "Double-click / Enter opens",
        s("What double-clicking a row (or pressing Enter) does."), Choice, None, None, &["Open folder", "Open file"];
    view_mode: String = s("Files"), "Display", "Start in view",
        s("Which view the result area shows when the app starts."), Choice, None, None,
        &["Files", "By album", "By artist"];
    card_label: String = s("Percentage"), "Display", "Album/artist rings show",
        s("What the ring on each album/artist card shows: the share of fake or suspicious songs, or how many songs \
           out of the total."), Choice, None, None, &["Percentage", "Songs (x of n)"];
    group_sort: String = s("Most fake first"), "Display", "Sort albums/artists by",
        s("Order of the album and artist cards."), Choice, None, None, &["Most fake first", "Name"];
    colormap: String = s("inferno"), "Display", "Spectrogram colours", s("Colour map of the spectrogram."),
        Choice, None, None, MAPS;
    spectrogram_range_db: f64 = 120.0, "Display", "Spectrogram range (dB)",
        s("Dynamic range shown in the spectrogram; quieter detail is drawn black."), Float, Some(40.0), Some(200.0), NUMS;

    // ---- Fixing ---------------------------------------------------------
    fix_output: String = s("Replace the file"), "Fixing", "Fix files by",
        s("'Replace the file' rewrites the file itself at its real resolution, keeping its name, folder, tags and \
           cover art, so its properties (sample rate, bit depth) show the actual values. The other choices write a \
           corrected copy instead and leave the file alone."), Choice, None, None,
        &["Replace the file", "Saving a copy next to it", "Saving a copy into a folder"];
    fix_backup: String = s("Move the original to a backup folder"), "Fixing", "Original when replacing",
        s("What happens to the original file when it is replaced. The backup folder is 'Real-Hi-Res backups' inside \
           the file's folder unless a folder is set below."), Choice, None, None,
        &["Move the original to a backup folder", "Keep it as <name>.bak next to the file", "Delete it (no backup)"];
    fix_backup_folder: String = s(""), "Fixing", "Backup folder",
        s("Where originals are moved when replacing. Empty = a 'Real-Hi-Res backups' folder next to each file."),
        Str, None, None, NUMS;
    fix_folder: String = s(""), "Fixing", "Folder for copies",
        s("Used with 'Saving a copy into a folder'. Empty = a 'Fixed' folder next to each original."),
        Str, None, None, NUMS;
    fix_format: String = s("Same as the original"), "Fixing", "Output format",
        s("'Same as the original' keeps FLAC as FLAC, WAV as WAV, ALAC as ALAC, AIFF as AIFF, WavPack as WavPack \
           (others become FLAC). 'FLAC' always writes FLAC."), Choice, None, None, &["Same as the original", "FLAC"];
    fix_bits: String = s("16-bit for CD-sourced files"), "Fixing", "Target bit depth",
        s("'As detected' keeps the bit depth actually found in the file. Resampling a 16-bit CD master to 96 kHz \
           fills the low bits, so such files are detected as 24-bit; '16-bit for CD-sourced files' restores 16-bit \
           when the file was upsampled from 44.1/48 kHz or made from a lossy file. 'Always 16-bit' converts \
           everything to 16-bit."), Choice, None, None,
        &["As detected", "16-bit for CD-sourced files", "Always 16-bit"];
    fix_aac: String = s("Turn them back into AAC"), "Fixing", "Songs made from AAC",
        s("A lossless file that was made from AAC still holds the exact values that AAC had stored. 'Turn them back into \
           AAC' reads them back and writes the song as an AAC file (.m4a), its original format, without encoding it a \
           second time: it sounds the same, takes much less space and no longer looks lossless. 'Keep their format' \
           treats them as songs made from MP3, which stay lossless files."), Choice, None, None,
        &["Turn them back into AAC", "Keep their format"];
    fix_suffix: String = s(" [{bits}-{rate}]"), "Fixing", "File name suffix",
        s("Added to the file name of fixed copies; {bits} and {rate} are replaced, e.g. 'Song [16-44.1].flac'. Only \
           used for copies; a replaced file keeps its name."), Str, None, None, NUMS;
    fix_verify: bool = true, "Fixing", "Re-check fixed files", s("Analyse every fixed file again and show its new verdict."),
        Bool, None, None, NUMS;
    fix_after_scan: String = s("Do nothing"), "Fixing", "After a scan",
        s("What happens when a scan finds fake hi-res or fake lossless files that can be fixed. 'Ask whether to fix \
           them' asks once after the scan; 'Fix them automatically' opens the Fix window and starts at once, with the \
           options above (originals still go to the backup folder; if you chose to delete originals, you are still \
           asked first). After the automatic check (Library → Check new songs automatically) the songs are fixed in \
           the background, without the window, and you are asked only once about each song. Only the desktop app does \
           this; the command-line tool fixes with --fix."),
        Choice, None, None, &["Do nothing", "Ask whether to fix them", "Fix them automatically"];

    // ---- Lyrics (synced lyrics from LRCLIB, as LRCGET) ------------------
    lyrics_existing: String = s("Skip songs that have synced lyrics"), "Lyrics", "Songs that already have lyrics",
        s("Which songs are looked up. A song has synced lyrics when <name>.lrc is next to it, and plain lyrics when \
           <name>.txt is. 'Skip songs that have synced lyrics' still looks up songs that only have a .txt, to add an \
           .lrc (the .txt is kept). Lyrics files are never deleted; 'Download again and replace them' overwrites \
           them."), Choice, None, None,
        &["Skip songs that have synced lyrics", "Skip songs that have any lyrics", "Download again and replace them"];
    lyrics_plain: bool = true, "Lyrics", "Save plain lyrics as .txt",
        s("When LRCLIB has only plain (unsynced) lyrics for a song, save them as <name>.txt next to it. Off: such \
           songs are left without lyrics."), Bool, None, None, NUMS;
    lyrics_instrumental: bool = true, "Lyrics", "Mark instrumental songs",
        s("Save an .lrc holding '[au: instrumental]' for songs LRCLIB lists as instrumental, as LRCGET does, so they \
           are not looked up again."), Bool, None, None, NUMS;
    lyrics_search: bool = true, "Lyrics", "Search when there is no exact match",
        s("When LRCLIB has no record with the song's exact title, artist, album and length, search by title and \
           artist and take a result with the same title, the same artist and a length within 2 seconds. This finds \
           songs whose album is named differently on LRCLIB. Off: exact matches only (one request per song instead \
           of up to two)."), Bool, None, None, NUMS;
    lyrics_save_as: String = s(LYRICS_SAVE_CHOICES[0]), "Lyrics", "Save lyrics as",
        s("Where downloaded lyrics go. An .lrc file next to the song works with every player and never changes the \
           audio file. 'Inside the audio file' writes synced lyrics into the file's tag, as LRCGET does (MP3: SYLT and \
           USLT; FLAC: LYRICS and UNSYNCEDLYRICS); only the tag is rewritten, the audio itself is not changed, and \
           other formats get an .lrc file instead. 'Plain lyrics inside the audio file' stores the text without \
           timing, which more players show."), Choice, None, None, &LYRICS_SAVE_CHOICES;
    lyrics_server: String = s("https://lrclib.net"), "Lyrics", "LRCLIB server",
        s("Address of the LRCLIB server the lyrics come from. Change it only for a self-hosted LRCLIB."),
        Str, None, None, NUMS;

    // ---- Scrobbling (2.8, issue #13 item 18) ---------------------------------
    scrobble: bool = true, "Scrobbling", "Send the songs I listen to to my listening services",
        s("Send each song you listen to to the services you sign in to below (Last.fm, Libre.fm, ListenBrainz, \
           Pleroma and servers that work like them). A song counts when it is longer than 30 seconds and you have \
           heard half of it or 4 minutes, whichever comes first, as these services ask. Only its title, artist, \
           album, length and track number are sent, never the file's name or folder. Plays made while the computer \
           is offline wait and are sent in order later."), Bool, None, None, NUMS;
    scrobble_now_playing: bool = true, "Scrobbling", "Show the song playing now on my services",
        s("Tell the services which song is playing as soon as it starts, for their \"now playing\" line (Pleroma \
           has none)."), Bool, None, None, NUMS;

    discord_status: bool = false, "Scrobbling", "Show what I'm playing on Discord",
        s("While a song plays, your Discord profile shows its title, artist, album, cover and how far it is, to \
           everyone who can see your profile. It goes away when you pause or close the app. The Discord app must be \
           running on this computer; Discord in a browser cannot show it. A song without a title tag is not shown. \
           Covers come from the Cover Art Archive: each album is looked up once on MusicBrainz by its artist and \
           title, and your own pictures and files are never sent."), Bool, None, None, NUMS;

    // ---- Network (2.13, issue #13 item 10): music on the local network -------------
    share_library: bool = false, "Network", "Share my library on the local network",
        s("Let other devices on the same network (another computer with this app, a phone app, a TV or any \
           DLNA player) browse your library and play its songs, as a UPnP / DLNA media server. Only devices on \
           your local network are answered, only the songs of your library are offered, and nothing is changed. \
           The first time, your firewall may ask whether the app may accept connections: allow it on private \
           networks."), Bool, None, None, NUMS;
    share_name: String = s(""), "Network", "Name other devices show",
        s("The name your library has on other devices. Empty: the computer's name followed by (Universal Music \
           Player)."), Str, None, None, NUMS;
    remote_control: bool = false, "Network", "Let paired computers control this player",
        s("Let another computer with this app control what this one plays: play, pause, skip, seek, set the \
           volume, change Up Next and play songs of this library, from its Network page. A computer must first be \
           paired with the code this one shows under Pair a Computer…, and a pairing can be removed here at any time. \
           Only computers on your local network are answered."), Bool, None, None, NUMS;
    receive_songs: bool = false, "Network", "Receive songs over Wi-Fi",
        s("Let the desktop app copy songs, their lyrics files, playlists, likes and dislikes to this phone, from its \
           Network page. A computer must first be paired with the code shown under Pair a Computer…, and it adds only \
           what is not here: nothing on this phone is changed or deleted. Only computers on the same network (this \
           phone's hotspot and USB tethering count too) are answered."), Bool, None, None, NUMS;

    // Android 1.11 (the user's ask of 2026-12-26: a data saver); a phone's only
    save_mobile_data: bool = true, "Network", "Save mobile data",
        s("While the phone uses mobile data, the songs of your computer's library come in a smaller version that \
           the computer makes of them (Opus, 256 kbps: about 115 MB an hour, where lossless songs take 300 MB to more \
           than 1 GB). On Wi-Fi they come as they are, and songs you download always do. Songs in a lossy format \
           are sent as they are. The computer needs version 2.58.0 or newer."), Bool, None, None, NUMS;
    // Android 1.14 (the user's asks of 2026-12-27): when it connects, and disconnects, by itself
    connect_when: String = s(CONNECT_CHOICES[1]), "Network", "Connect to your computer automatically",
        s("When this phone connects to your computer's library by itself. Every time the app opens: also after you \
           pressed Disconnect. Unless I disconnected: until you press Disconnect or choose this phone's library. Only \
           when I tap Connect: the app opens with this phone's own library, and Connect is at the top. With several \
           computers it is the one you used last. While music plays on this phone, the computer's library waits until \
           it stops."), Choice, None, None, &CONNECT_CHOICES;
    disconnect_after: String = s(DISCONNECT_CHOICES[2]), "Network", "Disconnect when no song plays",
        s("How long no song has played when this phone leaves your computer's library by itself, as with Disconnect. \
           It connects again as chosen above, with the paused song where you left it. It stays connected while you use \
           the app, while songs are being downloaded from the computer, and while the computer plays them. Never: \
           only Disconnect goes back to this phone's library."), Choice, None, None, &DISCONNECT_CHOICES;

    // ---- Log (APK 1.2) ---------------------------------------------------------
    debug_log: bool = false, "Log", "Debug mode",
        s("The log also records what the app does step by step: each song it plays and how the sound \
           output is opened, every hiccup of the output, what it tells the phone's media controls, and each \
           question it asks a service on the internet. This helps to find a problem; the log grows much \
           faster, so turn it off again afterwards."), Bool, None, None, NUMS;

    // ---- Updates (2.8, issue #13 item 15) ------------------------------------
    check_updates: bool = true, "Updates", "Check for updates when the app starts",
        s("When the app starts, ask GitHub once whether a newer version of the app is out, and tell you if \
           there is one. Nothing is installed until you choose Update now, and nothing about you or your music is \
           sent. Check for Updates… asks at any time."), Bool, None, None, NUMS;
}

/// Validate/convert a JSON value for a field (Python `_coerce`); None = invalid.
fn coerce(f: &FieldInfo, v: &Value) -> Option<SValue> {
    let num = match f.kind {
        Kind::Bool => return Some(SValue::Bool(v.truthy())),
        Kind::Str => {
            return Some(SValue::Str(match v {
                Value::Str(s) => s.clone(),
                Value::Int(i) => i.to_string(),
                Value::Float(x) => crate::pyfmt::repr_float(*x),
                Value::Bool(b) => if *b { "True" } else { "False" }.into(),
                Value::Null => "None".into(),
                other => json::dumps(other, json::Style::DEFAULT),
            }))
        }
        Kind::Choice => {
            let s = v.as_str()?;
            return f.choices.contains(&s).then(|| SValue::Str(s.to_string()));
        }
        Kind::Multi => {
            let items = v.as_array()?;
            return Some(SValue::List(
                items.iter().filter_map(Value::as_str).filter(|s| f.choices.contains(s)).map(str::to_string).collect(),
            ));
        }
        Kind::Paths => {
            let mut out: Vec<String> = vec![];
            for item in v.as_array()? {
                if let Some(p) = item.as_str().map(crate::pyunicode::strip).filter(|p| !p.is_empty()) {
                    if !out.iter().any(|o| o == p) {
                        out.push(p.to_string());
                    }
                }
            }
            return Some(SValue::List(out));
        }
        Kind::Names => {
            // one line each, single spaces, repeats (case ignored) once
            let mut out: Vec<String> = vec![];
            for item in v.as_array()? {
                if let Some(name) = item.as_str() {
                    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !name.is_empty() && !out.iter().any(|o| crate::pyunicode::casefold(o) == crate::pyunicode::casefold(&name)) {
                        out.push(name);
                    }
                }
            }
            return Some(SValue::List(out));
        }
        Kind::Int => match v {
            Value::Int(i) => *i as f64,
            Value::Float(x) if x.is_finite() => x.trunc(),
            Value::Bool(b) => *b as i64 as f64,
            Value::Str(s) => s.trim().parse::<i64>().ok()? as f64,
            _ => return None,
        },
        Kind::Float => match v {
            Value::Int(i) => *i as f64,
            Value::Float(x) => *x,
            Value::Bool(b) => *b as i64 as f64,
            Value::Str(s) => s.trim().parse::<f64>().ok()?,
            _ => return None,
        },
    };
    if !num.is_finite() {
        return None;
    }
    if f.min.is_some_and(|m| num < m) || f.max.is_some_and(|m| num > m) {
        return None;
    }
    Some(if f.kind == Kind::Int { SValue::Int(num as i64) } else { SValue::Float(num) })
}

impl Settings {
    pub fn extension_set(&self) -> BTreeSet<String> {
        self.extensions
            .replace(',', " ")
            .split_whitespace()
            .filter(|p| !p.trim_matches('.').is_empty())
            .map(|p| format!(".{}", p.trim_start_matches('.')).to_lowercase())
            .collect()
    }

    pub fn field(name: &str) -> Option<FieldInfo> {
        Self::field_info().into_iter().find(|f| f.name == name)
    }

    pub fn to_json(&self) -> Value {
        let mut items: Vec<(String, Value)> =
            Self::field_info().iter().map(|f| (f.name.to_string(), self.get(f.name).unwrap().to_json())).collect();
        items.push(("_version".into(), Value::Int(SETTINGS_VERSION)));
        Value::Object(items)
    }

    pub fn from_json(data: &Value) -> Settings {
        let mut s = Settings::default();
        let Some(items) = data.as_object() else {
            return s;
        };
        let mut items = items.clone();
        let get = |items: &Vec<(String, Value)>, k: &str| items.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let set = |items: &mut Vec<(String, Value)>, k: &str, v: Value| {
            if let Some(slot) = items.iter_mut().find(|(n, _)| n == k) {
                slot.1 = v;
            } else {
                items.push((k.to_string(), v));
            }
        };
        let fix_output = get(&items, "fix_output").and_then(|v| v.as_str().map(str::to_string));
        if fix_output.as_deref() == Some("Replace the original (keep .bak)") && get(&items, "fix_backup").is_none() {
            set(&mut items, "fix_backup", "Keep it as <name>.bak next to the file".into());
        }
        let migrated = match fix_output.as_deref() {
            Some("Next to the original") | Some("Replace the original (keep .bak)") => Some("Replace the file"),
            Some("Into a folder") => Some("Saving a copy into a folder"),
            _ => None,
        };
        if let Some(m) = migrated {
            set(&mut items, "fix_output", m.into());
        }
        // Files saved before 1.6.0 stored every field, so "Saving a copy next to it" there is just the
        // migrated old default, not a choice: switch them to the new default (replace the file).
        let version = get(&items, "_version").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if version < SETTINGS_VERSION as f64
            && get(&items, "fix_output").and_then(|v| v.as_str().map(str::to_string)).as_deref()
                == Some("Saving a copy next to it")
        {
            set(&mut items, "fix_output", "Replace the file".into());
        }
        // Android 1.13.0 had a switch in place of the minutes
        if get(&items, "idle_disconnect").and_then(|v| v.as_bool()) == Some(false) && get(&items, "disconnect_after").is_none() {
            set(&mut items, "disconnect_after", DISCONNECT_CHOICES[7].into());
        }
        for f in Self::field_info() {
            if let Some(v) = get(&items, f.name) {
                if let Some(x) = coerce(&f, &v) {
                    s.put(f.name, x);
                }
            }
        }
        s
    }

    /// After how many minutes without a song a phone leaves its computer's library (None: never).
    pub fn disconnect_minutes(&self) -> Option<u64> {
        DISCONNECT_CHOICES.iter().position(|c| *c == self.disconnect_after).and_then(|i| DISCONNECT_MINUTES.get(i).copied())
    }

    /// Set one field from text (CLI `--set name=value`).
    pub fn set_value(&mut self, name: &str, raw: &str) -> Result<(), String> {
        let Some(f) = Self::field(name) else {
            let known: Vec<&str> = Self::field_info().iter().map(|f| f.name).collect();
            return Err(format!("unknown setting '{name}' (known: {})", known.join(", ")));
        };
        let v = match f.kind {
            Kind::Multi => Value::Array(
                raw.split(',').map(str::trim).filter(|v| !v.is_empty()).map(|v| Value::Str(v.to_uppercase())).collect(),
            ),
            Kind::Bool => Value::Bool(["1", "true", "yes", "on"].contains(&raw.trim().to_lowercase().as_str())),
            Kind::Names => Value::Array(raw.split(';').map(|v| Value::Str(v.to_string())).collect()),
            Kind::Paths => Value::Array(
                raw.split(if cfg!(windows) { ';' } else { ':' })
                    .map(crate::pyunicode::strip)
                    .filter(|v| !v.is_empty())
                    .map(|v| Value::Str(v.to_string()))
                    .collect(),
            ),
            _ => Value::Str(raw.to_string()),
        };
        match coerce(&f, &v) {
            Some(x) => {
                self.put(name, x);
                Ok(())
            }
            None => Err(format!("invalid value for {name}: {}", py_str_repr(raw))),
        }
    }

    /// Set a field from an already typed value (the GUI's Settings window).
    pub fn set(&mut self, name: &str, v: SValue) -> Result<(), String> {
        let f = Self::field(name).ok_or_else(|| format!("unknown setting '{name}'"))?;
        match coerce(&f, &v.to_json()) {
            Some(x) => {
                self.put(name, x);
                Ok(())
            }
            None => Err(format!("invalid value for {}", f.label)),
        }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn config_dir() -> PathBuf {
    if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_else(|| home().join("AppData").join("Roaming")).join("RealHiRes")
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support").join("RealHiRes")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")).join("realhires")
    }
}

pub fn default_path() -> PathBuf {
    env_dir("REALHIRES_SETTINGS").unwrap_or_else(|| config_dir().join("settings.json"))
}

pub fn load(path: Option<&Path>) -> Settings {
    let path = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    // 2.38.1: a damaged file is kept beside it and the copy of the last start is used
    crate::keepfile::load(&path).value().map(|v| Settings::from_json(&v)).unwrap_or_default()
}

pub fn save(settings: &Settings, path: Option<&Path>) -> std::io::Result<PathBuf> {
    let path = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    crate::keepfile::save(&path, &json::dumps(&settings.to_json(), json::Style { ensure_ascii: true, ..json::Style::PRETTY }))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_validation() {
        let mut s = Settings::default();
        s.cliff_db = 30.0;
        s.shown_verdicts = vec!["ERROR".into()];
        let back = Settings::from_json(&s.to_json());
        assert_eq!(back, s);
        let bad = json::parse(r#"{"cliff_db": 1, "jobs": "x", "colormap": "nope", "recursive": 0}"#).unwrap();
        let t = Settings::from_json(&bad);
        assert_eq!(t.cliff_db, 25.0);
        assert_eq!(t.jobs, 0);
        assert_eq!(t.colormap, "inferno");
        assert!(!t.recursive);
    }

    #[test]
    fn migrates_old_fix_output() {
        let v = json::parse(r#"{"fix_output": "Replace the original (keep .bak)"}"#).unwrap();
        let s = Settings::from_json(&v);
        assert_eq!(s.fix_output, "Replace the file");
        assert_eq!(s.fix_backup, "Keep it as <name>.bak next to the file");
        let v = json::parse(r#"{"fix_output": "Saving a copy next to it", "_version": 150}"#).unwrap();
        assert_eq!(Settings::from_json(&v).fix_output, "Replace the file");
        let v = json::parse(r#"{"fix_output": "Saving a copy next to it", "_version": 160}"#).unwrap();
        assert_eq!(Settings::from_json(&v).fix_output, "Saving a copy next to it");
    }

    /// Android 1.14: the minutes without a song, or Never, in place of 1.13.0's switch.
    #[test]
    fn a_phone_leaves_a_library_after_the_chosen_minutes_or_never() {
        let mut s = Settings::default();
        assert_eq!((s.connect_when.as_str(), s.disconnect_minutes()), ("Unless I disconnected", Some(5)), "as before");
        let minutes: Vec<Option<u64>> = DISCONNECT_CHOICES
            .iter()
            .map(|c| {
                s.set_value("disconnect_after", c).unwrap();
                s.disconnect_minutes()
            })
            .collect();
        assert_eq!(minutes, [Some(1), Some(3), Some(5), Some(10), Some(15), Some(30), Some(60), None]);
        let read = |t: &str| Settings::from_json(&json::parse(t).unwrap()).disconnect_after;
        assert_eq!(read(r#"{"idle_disconnect": false}"#), "Never", "it was switched off in 1.13.0");
        assert_eq!(read(r#"{"idle_disconnect": true}"#), "After 5 minutes");
        assert_eq!(read(r#"{"idle_disconnect": false, "disconnect_after": "After 1 hour"}"#), "After 1 hour");
    }

    #[test]
    fn library_layout_is_an_appearance_choice() {
        // 2.3: "Tiles" (the default) or "List"; not a Detection setting, so saved results stay valid
        let s = Settings::default();
        assert_eq!(s.library_layout, "Tiles");
        let info = Settings::field_info().into_iter().find(|f| f.name == "library_layout").unwrap();
        assert_eq!((info.group, info.label, info.kind, info.choices), ("Appearance", "Library page", Kind::Choice, &LIBRARY_LAYOUTS[..]));
        let mut list = s.clone();
        list.set_value("library_layout", "List").unwrap();
        assert_eq!(Settings::from_json(&list.to_json()).library_layout, "List");
        assert!(list.set_value("library_layout", "Grid").is_err());
        let bad = json::parse(r#"{"library_layout": "Grid"}"#).unwrap();
        assert_eq!(Settings::from_json(&bad).library_layout, "Tiles");
        assert_eq!(crate::store::settings_key(&list), crate::store::settings_key(&s));
    }

    #[test]
    fn set_value_from_text() {
        let mut s = Settings::default();
        s.set_value("cliff_db", "30").unwrap();
        s.set_value("shown_verdicts", "error, real hi-res").unwrap();
        s.set_value("recursive", "no").unwrap();
        assert_eq!(s.cliff_db, 30.0);
        assert_eq!(s.shown_verdicts, vec!["ERROR".to_string(), "REAL HI-RES".to_string()]);
        assert!(!s.recursive);
        assert!(s.set_value("cliff_db", "1").is_err());
        assert!(s.set_value("nope", "1").is_err());
        assert!(s.extension_set().contains(".flac"));
    }
}
