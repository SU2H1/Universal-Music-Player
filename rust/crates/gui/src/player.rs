//! The music player window (2.0), as `docs/player-spec.md` describes it: a
//! sidebar with the library, a playback bar with the "LCD", the pages
//! (`pages.rs`), the Up Next panel and the Playback info and Equalizer windows.
//! The 1.x scanner (`app::App`) lives on as the Quality check page.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_name, tr_text};
use realhires::musiclib::{self, Album, Group, Library, Track};
use realhires::playerstate::PlayerState;
use crate::phone::PhonePage;
#[cfg(test)]
use realhires::playerstate;
use realhires::playqueue::{repeat_label, shuffle_label, PlayQueue, Song, REPEAT_MODES, SHUFFLE_MODES};
use realhires::pyunicode::casefold;
use realhires::settings::Settings;
use realhires::{n_, tr};

use crate::app::App;
use crate::audio::{Engine, Event};
use crate::cover_cache::Covers;
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::videowin::Where;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// the start page with the fifteen entries
    Library,
    AllSongs,
    /// a library folder or one of its subfolders (None: the library folders)
    Folders(Option<String>),
    Albums,
    Album(String),
    Artists,
    AlbumArtists,
    Genres,
    Years,
    Composers,
    /// one artist, album artist, genre, year or composer (a card of a grouping page)
    Group(&'static str, String),
    Playlists,
    Playlist(String),
    Liked,
    Disliked,
    RecentlyPlayed,
    Recent,
    /// a place of Your Stats (2.4), by `places::place_key()`
    Place(String),
    Stats,
    StatsDetails,
    /// the leaderboard of Your Stats as a page of its own (2.4)
    MostPlayed,
    /// one genre's ranking (2.6.2, 1bf): the songs of the genre (named as the Genres
    /// leaderboard names it) played in Most Played's period, with each one's share
    GenrePlays(String),
    Search,
    NowPlaying,
    Settings,
    Quality,
    /// a custom tab (2.3), by its name
    Tab(String),
    /// the Moods page (2.4): a card per mood and per tempo
    Moods,
    /// a card's songs (2.4): ("mood" or "tempo", its label in English)
    Mood(&'static str, String),
    /// For You (2.5): a card per mix
    ForYou,
    /// a mix of For You, by its id (`recommend::MIXES`)
    Mix(String),
    /// 2.9 (issue #13 item 11): the Every Noise at Once genre map to explore (`songmap.rs`)
    SongMap,
    /// 2.13 (issue #13 item 10): music on the local network (`netpage.rs`): "" the devices
    /// found, else a folder of one of them (`netpage::page_key()`)
    Network(String),
    /// 2.28 (the user's ask of 2026-12-10): the audiobooks, kept out of the music's lists
    /// (`autolists.rs`)
    Audiobooks,
    /// 2.28: the automatic playlist of the songs marked instrumental (`autolists.rs`)
    Instrumental,
    /// issue #13 item 9: a phone's Home (`phonehome.rs`): Your Stats, Recently Played, the mixes
    /// made for you, then the library's pages and the rest
    Home,
    /// issue #13 item 9: the Equalizer as a page, for a phone's EQ tab (`eqwin::eq_page()`)
    Equalizer,
    /// 2.46: the screen of an add-on (its id), which covers the window: `go()` opens it over the
    /// page shown (`addonstage.rs`), so it is never the page itself
    Addon(String),
}

impl Page {
    /// The page's name in English (also used as an id and as the queue's
    /// name); `shown_title()` is the name in the language in use.
    pub fn title(&self) -> &'static str {
        match self {
            Page::Library => n_!("Library"),
            Page::AllSongs => n_!("All Songs"),
            Page::Folders(_) => n_!("Folders"),
            Page::Albums | Page::Album(_) => n_!("Albums"),
            Page::Artists => n_!("Artists"),
            Page::AlbumArtists => n_!("Album Artists"),
            Page::Genres => n_!("Genres"),
            Page::Years => n_!("Years"),
            Page::Composers => n_!("Composers"),
            Page::Group(kind, _) => GROUPINGS.iter().find(|g| g.0 == *kind).map(|g| g.1).unwrap_or(n_!("Artists")),
            Page::Playlists | Page::Playlist(_) => n_!("Playlists"),
            Page::Liked => n_!("Liked Songs"),
            Page::Disliked => n_!("Disliked Songs"),
            Page::RecentlyPlayed => n_!("Recently Played"),
            Page::Recent => n_!("Recently Added"),
            Page::Stats | Page::StatsDetails => n_!("Your Stats"),
            Page::MostPlayed | Page::GenrePlays(_) => n_!("Most Played"),
            Page::Search => n_!("Search"),
            Page::NowPlaying => n_!("Now Playing"),
            Page::Settings => n_!("Settings"),
            Page::Quality => n_!("Quality check"),
            Page::Tab(_) => n_!("Tabs"),
            Page::Place(_) => crate::places::PLACES_TITLE,
            Page::Moods | Page::Mood(..) => n_!("Moods"),
            Page::ForYou | Page::Mix(_) => n_!("For You"),
            Page::SongMap => n_!("Song Map"),
            Page::Network(_) => n_!("Network"),
            Page::Audiobooks => n_!("Audiobooks"),
            Page::Instrumental => n_!("Instrumental"),
            Page::Home => n_!("Home"),
            Page::Equalizer => n_!("Equalizer"),
            Page::Addon(_) => n_!("Add-ons"),
        }
    }

    /// The page's name in the language in use.
    pub fn shown_title(&self) -> &'static str {
        i18n::tr(self.title())
    }
}

/// The names a queue gets from a page rather than from the library (see
/// `Page::title()`; "Songs" is the queue of a single song).
const PAGE_QUEUE_NAMES: [&str; 25] = [
    "Library", "All Songs", "Folders", "Albums", "Artists", "Album Artists", "Genres", "Years", "Composers",
    "Playlists", "Liked Songs", "Disliked Songs", "Recently Played", "Recently Added", "Your Stats", "Search",
    "Now Playing", "Settings", "Quality check", n_!("Songs"), "Most Played",
    // 2.11: the Library page's chips (Mainstream)
    "Music", "Audiobook",
    // 2.28
    "Audiobooks", "Instrumental",
];

/// The queue's name as "Playing from …" shows it: the queue keeps the English
/// name of a page (or "Search: …"), shown in the language in use; an album,
/// artist or playlist name stays as it is.
pub fn shown_queue_name(name: &str) -> String {
    if PAGE_QUEUE_NAMES.contains(&name) || ["composers", "genres"].iter().any(|k| folder_label(k) == Some(name)) {
        // (2.6, 1t: also "Songs without a composer" and "Songs without a genre")
        return i18n::tr(name).to_string();
    }
    if let Some(q) = name.strip_prefix("Search: ") {
        return tr!("Search: {query}", query = q);
    }
    if let Some(title) = name.strip_prefix(crate::songslike::QUEUE) {
        return tr!("Songs like {title}", title = title); // Android 1.15
    }
    tr_name(name).to_string()
}

/// A count in the language in use, with thousands separators:
/// `count(n, n_!("1 song"), n_!("{n} songs"))` ("1 song", "1,234 songs").
pub fn count(n: usize, one: &'static str, many: &'static str) -> String {
    if n == 1 {
        i18n::tr(one).to_string()
    } else {
        i18n::fill(i18n::tr(many), &[("n", realhires::stats::thousands(n as i64))])
    }
}

/// A count of a noun of the pages ("1 song", "12 songs", "3 albums") in the language in
/// use, as the Python app's `player_pages.plural()` (its `COUNTS`).
pub fn plural(n: usize, noun: &str) -> String {
    let (one, many) = match noun {
        "song" => (n_!("1 song"), n_!("{n} songs")),
        "album" => (n_!("1 album"), n_!("{n} albums")),
        "minute" => (n_!("1 minute"), n_!("{n} minutes")),
        "artist" => (n_!("1 artist"), n_!("{n} artists")),
        "album artist" => (n_!("1 album artist"), n_!("{n} album artists")),
        "genre" => (n_!("1 genre"), n_!("{n} genres")),
        "year" => (n_!("1 year"), n_!("{n} years")),
        "composer" => (n_!("1 composer"), n_!("{n} composers")),
        "folder" => (n_!("1 folder"), n_!("{n} folders")),
        "playlist" => (n_!("1 playlist"), n_!("{n} playlists")),
        "play" => (n_!("1 play"), n_!("{n} plays")),
        _ => {
            let k = realhires::stats::thousands(n as i64);
            return if n == 1 { format!("{k} {noun}") } else { format!("{k} {noun}s") };
        }
    };
    count(n, one, many)
}

/// The texts of Rename… for each grouping that has it, whole sentences for the
/// translations (the Python app's `RENAME_TEXTS`): (menu entry, title, prompt for the
/// songs without one, prompt, question for the songs without one, question, nothing to
/// change).
pub struct RenameTexts {
    pub menu: &'static str,
    pub title: &'static str,
    pub prompt_unknown: &'static str,
    pub prompt: &'static str,
    pub ask_unknown: &'static str,
    pub ask: &'static str,
    pub same: &'static str,
}

pub fn rename_texts(kind: &str) -> RenameTexts {
    match kind {
        "genres" => RenameTexts {
            menu: n_!("Rename genre…"),
            title: n_!("Rename genre"),
            prompt_unknown: n_!("Give the songs without a genre this genre:"),
            prompt: n_!("New name of the genre “{name}”:"),
            ask_unknown: n_!("Give {n} without a genre the genre “{new}”?"),
            ask: n_!("Rename the genre “{name}” to “{new}”? The genre of {n} changes."),
            same: n_!("Every song already has the genre “{new}”: nothing to change."),
        },
        "composers" => RenameTexts {
            menu: n_!("Rename composer…"),
            title: n_!("Rename composer"),
            prompt_unknown: n_!("Give the songs without a composer this composer:"),
            prompt: n_!("New name of the composer “{name}”:"),
            ask_unknown: n_!("Give {n} without a composer the composer “{new}”?"),
            ask: n_!("Rename the composer “{name}” to “{new}”? The composer of {n} changes."),
            same: n_!("Every song already has the composer “{new}”: nothing to change."),
        },
        // 2.6 (1o): artists, album artists and albums (`renaming.rs`)
        "artists" => RenameTexts {
            menu: n_!("Rename artist…"),
            title: n_!("Rename artist"),
            prompt_unknown: n_!("Give the songs without an artist this artist:"),
            prompt: n_!("New name of the artist “{name}”:"),
            ask_unknown: n_!("Give {n} without an artist the artist “{new}”?"),
            ask: n_!("Rename the artist “{name}” to “{new}”? Where the artist or album artist of {n} names it, it becomes “{new}”."),
            same: n_!("Every song already has the artist “{new}”: nothing to change."),
        },
        "album_artists" => RenameTexts {
            menu: n_!("Rename album artist…"),
            title: n_!("Rename album artist"),
            prompt_unknown: n_!("Give the songs without an artist this artist:"),
            prompt: n_!("New name of the album artist “{name}”:"),
            ask_unknown: n_!("Give {n} without an artist the artist “{new}”?"),
            ask: n_!(
                "Rename the album artist “{name}” to “{new}”? Where the artist or album artist of {n} names it, it becomes “{new}”."
            ),
            same: n_!("Every song already has the artist “{new}”: nothing to change."),
        },
        "albums" => RenameTexts {
            menu: n_!("Rename Album…"),
            title: n_!("Rename album"),
            prompt_unknown: n_!("New name of the album “{name}”:"),
            prompt: n_!("New name of the album “{name}”:"),
            ask_unknown: n_!("Rename the album “{name}” to “{new}”? The album of {n} changes."),
            ask: n_!("Rename the album “{name}” to “{new}”? The album of {n} changes."),
            same: n_!("Every song already has the album “{new}”: nothing to change."),
        },
        _ => RenameTexts {
            menu: n_!("Rename year…"),
            title: n_!("Rename year"),
            prompt_unknown: n_!("Give the songs without a year this year:"),
            prompt: n_!("Change the year {name} of these songs to:"),
            ask_unknown: n_!("Give {n} without a year the year “{new}”?"),
            ask: n_!("Change the year {name} to {new}? The release date of {n} changes (only its year)."),
            same: n_!("Every song already has the year “{new}”: nothing to change."),
        },
    }
}

/// The quality badge of a song ("Hi-Res Lossless", "Lossless" or the codec
/// with its bit rate: the core's text) in the language in use; "Fake lossless" or
/// "Fake hi-res" for a song Quality Check found to be that (2.50.4).
pub fn quality_label(t: &Track) -> String {
    match crate::checked::fake_of(t) {
        Some(v) => crate::style::verdict_label(v).to_string(),
        None => tr_text(&musiclib::quality(t)),
    }
}

/// "Artist — Album" under a song's title, with the names of missing tags translated.
pub fn artist_album(t: &Track) -> String {
    format!("{} — {}", tr_name(&t.display_artist()), tr_name(&t.display_album()))
}

/// A small window that asks for a name (new playlist, preset, theme...).
pub struct NameDialog {
    pub title: String,
    pub text: String,
    pub action: NameAction,
    pub error: String,
    /// what the field is for ("Name" when empty)
    pub prompt: String,
    /// names to choose from (Merge into…); the field can still be typed into
    pub choices: Vec<String>,
    /// 2.6 (1n, `mergelist.rs`): the songs of each choice, shown beside it in the list
    pub counts: Vec<usize>,
    /// 2.6 (1n): the highlighted row of the list, which Enter, OK or a click takes
    pub row: Option<usize>,
    /// 2.6 (1n): whether the field was typed into; until then the list shows every choice
    pub typed: bool,
    /// 2.6 (1n): the rows for (text, typed), worked out only when either changes
    pub(crate) list: Option<(String, bool, Vec<crate::mergelist::NameRow>)>,
    /// 2.6 (1n): each row of the list as drawn last, its text and where (tests)
    pub drawn: Vec<(String, Rect)>,
    /// not drawn yet: the field's cursor goes to the end of its text (egui keeps the
    /// cursor of the dialog before, which left typing in the middle of the name)
    pub(crate) fresh: bool,
    /// 2.9 (item 11, `mergelist.rs`): the genre map's names for the text typed and Did you
    /// mean (renaming or merging genres)
    pub map_choices: Vec<String>,
    pub did_you_mean: Option<String>,
    /// 2.9.1: the field's name is on the genre map (any letter case, its parts, Properties' +)
    pub text_on_map: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NameAction {
    NewPlaylist(Vec<String>),
    RenamePlaylist(String),
    SaveEqPreset,
    RenameEqPreset(String),
    NewTheme(String),
    RenameTheme(String),
    /// rename a genre, composer or year (the kind, its name)
    RenameGroup(&'static str, String),
    /// merge genres into the name typed or chosen (the kind, their names)
    MergeGroups(&'static str, Vec<String>),
    /// 2.9 (item 11, the Song Map page): give the genre map's genre of this name another name
    RenameMapGenre(String),
    /// 2.9 (item 11): add a genre of the user's own to the map at this place (left, top)
    AddMapGenre(i64, i64),
    /// 2.9 (item 11): count a library genre as this genre of the map too (Properties' +)
    IncludeInMapGenre(String),
    /// 2.24 (item 8): Add Profile…, Rename… of a profile (its id)
    NewProfile,
    RenameProfile(String),
    /// 2.58: Add Profile on the computer whose library is in use
    NewConnectedProfile,
    /// 2.30 (issue #13 item 31): the address of this song's music video
    VideoUrl(String),
    /// 2.62: what the app calls the artist of this album (its key), who only shares the name of
    /// the artist whose page is shown
    SameName { artist: String, album: String },
    /// 2.44: New Mood… (these songs go into it) and Edit Mood… (its name), and whether the app
    /// adds songs to it, which the dialog asks too
    NewMood { songs: Vec<String>, auto: bool },
    EditMood { name: String, auto: bool },
}

/// A question before something is deleted.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfirmAction {
    DeletePlaylist(String),
    /// 2.24 (item 8): Delete… of a profile, by its id
    DeleteProfile(String),
    /// Delete Tab… (2.3), by its name
    DeleteTab(String),
    /// 2.44: Delete Mood…, by its name
    DeleteMood(String),
    DeleteEqPreset(String),
    DeleteTheme(String),
    ClearHistory,
    /// Forget play locations… (2.4)
    ForgetPlaces,
    /// Up Next's Clear (2.6, 1h), with the number of songs it takes out
    ClearUpNext(usize),
    /// write a new genre, composer or year into these files (the question, the kind, the
    /// paths, the new name, the groups it came from)
    /// `values`: for genres, each song's new genre field (2.6, 1d)
    RetagGroup { title: String, text: String, kind: &'static str, paths: Vec<String>, values: Vec<String>, name: String, from: Vec<String> },
    /// 2.6 (1o, `renaming.rs`): artists, album artists or albums renamed or merged, each song
    /// with its own changes; `from` the names (album keys) they came from, `follow` the name
    /// (album key) their page moves to; `renumbered`, when the merged albums' track numbers
    /// clash: the checkbox (ticked) and the changes with the discs numbered on
    RetagItems {
        title: String,
        text: String,
        kind: &'static str,
        from: Vec<String>,
        name: String,
        follow: String,
        items: Vec<(String, Vec<(String, String)>)>,
        renumbered: Option<(bool, Vec<(String, Vec<(String, String)>)>)>,
    },
    /// 2.6 (1ab): Delete Song… / Delete Album…: move these songs to the Recycle Bin or Trash
    /// (the question's title and text, made by `delete::question()`), or, while the
    /// question's checkbox `permanent` is ticked, delete them for good (`permanent_text` is
    /// shown then; Rust app only)
    DeleteSongs { title: String, text: String, permanent_text: String, paths: Vec<String>, permanent: bool },
    /// a message with only OK (2.6: the songs the system did not move)
    Notice { title: String, text: String },
    /// 2.7 (item 6): install the add-on file (its path), which is then checked
    InstallAddon(String),
    /// 2.7 (item 6): remove the add-on (its id and name)
    RemoveAddon(String, String),
    /// 2.7 (item 6, third batch): download and install the add-on of the browser's list (its
    /// id, and its name and version for the question)
    InstallListed(String, String),
    /// 2.7.0: install the add-on file the user put into the add-ons folder (its path)
    InstallFound(String),
    /// 2.56: an add-on's question, or what it wants to change (`addoncalls.rs`)
    Addon(Box<crate::addoncalls::Question>),
}

/// The song being listened to, for the play history.
struct Listening {
    token: u64,
    path: String,
    started: f64,
    seconds: f64,
    last_pos: f64,
    /// 2.8 (item 18): the play was queued for the listening services
    scrobbled: bool,
    /// 2.8 (item 18): the services were told it plays (once it really plays: a song cued at
    /// the start is not announced)
    announced: bool,
}

pub(crate) fn wall_clock() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// What the automatic MusicBrainz lookup posts (2.1).
enum MbMsg {
    Progress(usize, usize),
    /// None when it was stopped
    Done(Option<Vec<realhires::musicbrainz::AutoOutcome>>),
}

enum LibMsg {
    Progress(usize, usize),
    Done(Vec<Track>),
    /// 2.38.1: the library's index could not be opened, and why
    Failed(String),
}

/// The library, grouped for the pages.
#[derive(Default)]
pub struct LibView {
    pub tracks: Vec<Track>,
    pub by_path: HashMap<String, usize>,
    pub albums: Vec<Album>,
    pub album_index: HashMap<String, usize>,
    pub artists: Vec<Group>,
    pub album_artists: Vec<Group>,
    pub genres: Vec<Group>,
    pub years: Vec<Group>,
    pub composers: Vec<Group>,
    /// album indices, newest first
    pub recent: Vec<usize>,
    pub songs: Vec<Song>,
    /// the first four songs of each album (what its cover is made from), made once
    pub album_paths: Vec<Vec<String>>,
    /// per grouping ("artists"...), each group's albums (indices, in album order), made once
    pub group_albums: HashMap<&'static str, Vec<Vec<usize>>>,
    /// 2.42: the albums hidden from the artists' and album artists' pages, as `group_albums`
    /// lists the others (no entry while none is hidden); their songs are not in the groups
    pub hidden_albums: HashMap<&'static str, Vec<Vec<usize>>>,
    /// the artists that stand on their own (`musiclib::known_artists`), for split artist fields
    pub known: std::collections::HashSet<String>,
    /// the known genres (`musiclib::known_genres`), for split genre fields (2.6, 1d)
    pub known_genres: std::sync::Arc<std::collections::HashSet<String>>,
    /// the composers that stand on their own (`musiclib::known_composers`), for split
    /// composer fields (2.9.1)
    pub known_composers: std::collections::HashSet<String>,
    /// a new number for each library read, so that the pages' caches know when to start again
    pub gen: u64,
    /// 2.13 (item 10): songs of other computers on the network seen on the Network page, by
    /// their address, so the player shows them like songs of the library (they are in no
    /// page of the library); kept when the library is read again
    pub remote: HashMap<String, Track>,
}

static LIB_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The groupings of the pages: (page kind, title, noun).
/// The key that selects with a click, as the Genres page's hint names it (Ctrl-click
/// is a right-click on macOS).
pub const MOD_NAME: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

pub const GROUPINGS: [(&str, &str, &str); 5] = [
    ("artists", n_!("Artists"), "artist"),
    ("album_artists", n_!("Album Artists"), "album artist"),
    ("genres", n_!("Genres"), "genre"),
    ("years", n_!("Years"), "year"),
    ("composers", n_!("Composers"), "composer"),
];

impl LibView {
    pub fn new(mut tracks: Vec<Track>) -> LibView {
        musiclib::sort_songs(&mut tracks);
        let by_path = tracks.iter().enumerate().map(|(i, t)| (t.path.clone(), i)).collect();
        let albums = musiclib::albums(&tracks);
        let album_index: HashMap<String, usize> = albums.iter().enumerate().map(|(i, a)| (a.key.clone(), i)).collect();
        let recent = musiclib::recently_added(&albums); // 2.6: by the date added
        let album_paths = albums.iter().map(|a| a.tracks.iter().take(4).map(|t| t.path.clone()).collect()).collect();
        let mut lib = LibView {
            artists: musiclib::artists(&tracks),
            album_artists: musiclib::album_artists(&tracks),
            // 2.6 (1t): the songs without a genre (composer) at the end of their page
            genres: folder_last("genres", musiclib::genres(&tracks)),
            years: musiclib::years(&tracks),
            composers: folder_last("composers", musiclib::composers(&tracks)),
            songs: tracks.iter().map(Track::song).collect(),
            known: musiclib::known_artists(&tracks),
            known_genres: std::sync::Arc::new(musiclib::known_genres(&tracks)),
            known_composers: musiclib::known_composers(&tracks),
            tracks,
            by_path,
            albums,
            album_index,
            recent,
            album_paths,
            group_albums: HashMap::new(),
            hidden_albums: HashMap::new(),
            gen: LIB_GEN.fetch_add(1, Ordering::Relaxed),
            remote: HashMap::new(),
        };
        let album_of_path: HashMap<&str, usize> =
            lib.albums.iter().enumerate().flat_map(|(i, a)| a.tracks.iter().map(move |t| (t.path.as_str(), i))).collect();
        for (kind, _, _) in GROUPINGS {
            let per: Vec<Vec<usize>> = lib
                .groups(kind)
                .iter()
                .map(|g| {
                    let mut idx: Vec<usize> = g.tracks.iter().filter_map(|t| album_of_path.get(t.path.as_str()).copied()).collect();
                    idx.sort_unstable();
                    idx.dedup();
                    idx
                })
                .collect();
            lib.group_albums.insert(kind, per);
        }
        drop(album_of_path);
        lib
    }

    /// This library with the songs of other computers that `old` knew (2.13).
    pub fn keeping(mut self, old: &mut LibView) -> LibView {
        self.remote = std::mem::take(&mut old.remote);
        self
    }

    /// Whether a song can be played: one of the library, or (2.13) of another computer seen
    /// on the Network page.
    pub fn has(&self, path: &str) -> bool {
        self.by_path.contains_key(path) || self.remote.contains_key(path)
    }

    pub fn track(&self, path: &str) -> Option<&Track> {
        match self.by_path.get(path) {
            Some(i) => Some(&self.tracks[*i]),
            None => self.remote.get(path),
        }
    }

    pub fn album_of(&self, path: &str) -> Option<&Album> {
        let key = self.track(path)?.song().album_key();
        self.album_index.get(&key).map(|i| &self.albums[*i])
    }

    /// The artists of a song's artist field (`musiclib::split_artists()`), each a link: the
    /// names of their pages (2.62: two artists with the same name have a page each, and
    /// `samenames::shown_name()` is what a song shows).
    pub fn artists_of(&self, t: &Track) -> Vec<String> {
        self.artist_pages_of(t).into_iter().map(|(_, page)| page).collect()
    }

    /// The genres of a genre field with the field's own separators (2.6, 1d): (what comes
    /// before it, genre), each genre a link to its page; none for an empty field.
    pub fn genre_parts(&self, field: &str) -> Vec<(String, String)> {
        let mut last = None;
        musiclib::genre_spans(field, &self.known_genres)
            .into_iter()
            .map(|(a, b)| {
                let sep = last.map(|e| field[e..a].to_string()).unwrap_or_default();
                last = Some(b);
                (sep, field[a..b].to_string())
            })
            .collect()
    }

    /// The groups of a grouping page ("artists", "album_artists", "genres", "years", "composers").
    pub fn groups(&self, kind: &str) -> &Vec<Group> {
        match kind {
            "artists" => &self.artists,
            "album_artists" => &self.album_artists,
            "genres" => &self.genres,
            "years" => &self.years,
            _ => &self.composers,
        }
    }

    /// The index of a group by its name (in any case).
    pub fn find_group(&self, kind: &str, name: &str) -> Option<usize> {
        let key = casefold(name.trim());
        self.groups(kind).iter().position(|g| casefold(g.name.trim()) == key)
    }
}

/// Where Now Playing drew what can be clicked, and what it showed (for the tests).
#[derive(Default)]
pub struct NpHits {
    pub cover: Option<Rect>,
    /// the back link at the top left and the name of the page it returns to (2.3)
    pub back_page: Option<(Rect, String)>,
    /// Lyrics only (2.3)
    pub wide_button: Option<Rect>,
    /// where the lyrics are drawn
    pub lyrics_rect: Option<Rect>,
    /// Where the current synced line's middle is kept, in screen pixels (2.6, 1j: level with the
    /// cover's centre)
    pub lyrics_mid: Option<f32>,
    /// the album's songs on the back of the jacket (2.3, 2.5): (row, path, drawn bold as the song playing)
    pub album_songs: Vec<(Rect, String, bool)>,
    /// the two dots under the left half: the cover, the album's songs (2.3)
    pub dots: Vec<Rect>,
    /// "Instrumental" under the centred block (2.3)
    pub instrumental: Option<Rect>,
    /// the Details block (2.3), and the view it is centred in
    pub details_block: Option<Rect>,
    pub details_view: Option<Rect>,
    /// the artist and album name links under the cover
    pub links: Vec<(Rect, crate::pages::Link)>,
    /// Watch Music Video beside the title (2.6, 1q), and whether it can be clicked
    pub video: Option<(Rect, bool)>,
    pub get_lyrics: Option<Rect>,
    /// A− and A+
    pub size_buttons: Vec<Rect>,
    /// APK 1.2: the ✕ over the phone's full-screen lyrics (back to the cover)
    pub lyrics_close: Option<Rect>,
    /// "Back to the current line"
    pub back: Option<Rect>,
    pub up_next: Vec<String>,
    /// Details as "Label: value" lines
    pub details: Vec<String>,
    pub detail_links: Vec<(Rect, String)>,
    /// the genres of Details' Genre row, each a link (2.6, 1d)
    pub genre_links: Vec<(Rect, String)>,
}

/// 2.30 (issue #13 item 30): the sleep timer, for this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepTimer {
    /// playback pauses at this time (so it can go on where it stopped)
    At(Instant),
    /// playback stops when the song playing ends
    EndOfSong,
}

/// 2.30 (item 30): the sleep timer's choices, in minutes.
pub const SLEEP_MINUTES: [u64; 6] = [15, 30, 45, 60, 90, 120];

/// 2.31 (issue #13 item 32): how far ↑ or ↓ moves the volume slider (of 0 to 1).
pub const VOLUME_STEP: f64 = 0.05;

/// Now Playing's right half (2.1): the switch Lyrics | Up Next | Details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpTab {
    Lyrics,
    UpNext,
    Details,
}

impl NpTab {
    pub const ALL: [(NpTab, &'static str); 3] =
        [(NpTab::Lyrics, n_!("Lyrics")), (NpTab::UpNext, n_!("Up Next")), (NpTab::Details, n_!("Details"))];
}

/// How Now Playing is laid out (2.3): nothing plays; only the block in the middle (the
/// lyrics hidden; 2.6 1j: with the switch above it, no segment chosen); an instrumental
/// song's Lyrics (the block in the middle, the switch above it); a song without lyrics
/// (2.6 1v: the same, with Get lyrics under the artist); Lyrics only (the lyrics fill the
/// page); or the two halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpMode {
    Nothing,
    Centred,
    Instrumental,
    NoLyrics,
    Wide,
    Halves,
}

/// Where the lookup of a song's lyrics stands (2.6, 1al; `Player::lyrics_lookup()`).
#[derive(Clone, Debug, PartialEq)]
pub enum LyricsLookup {
    None,
    Looking,
    NotFound,
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShownLyrics {
    Synced(Vec<(u32, String)>),
    Plain(String),
    Instrumental,
}

/// What the Playback info window shows of the saved Real-Hi-Res verdict
/// (the verdict and its summary, shown in the language in use).
pub struct InfoWindow {
    pub path: String,
    pub verdict: Option<(realhires::verdict::Verdict, String)>,
    /// 2.6 (1d): the shown part of each genre link of the Track section (for tests; a link
    /// scrolled out of the window's list has an empty rectangle)
    pub genre_links: Vec<(Rect, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SongCol {
    Num,
    Title,
    Artist,
    Album,
    AlbumArtist,
    Composer,
    Genre,
    Year,
    Disc,
    Time,
    Quality,
    Format,
    BitRate,
    /// the estimated tempo and mood (2.4, `moodpages.rs`)
    Bpm,
    Mood,
    Added,
    File,
    /// the heart (not sortable)
    Like,
    /// Recently Played's "Played" column
    Played,
}

impl SongCol {
    /// The column of a name in player.json's "columns" (`playerstate::SONG_COLUMNS`).
    pub fn from_name(name: &str) -> Option<SongCol> {
        Some(match name {
            "num" => SongCol::Num,
            "title" => SongCol::Title,
            "artist" => SongCol::Artist,
            "album" => SongCol::Album,
            "album_artist" => SongCol::AlbumArtist,
            "composer" => SongCol::Composer,
            "genre" => SongCol::Genre,
            "year" => SongCol::Year,
            "disc" => SongCol::Disc,
            "time" => SongCol::Time,
            "quality" => SongCol::Quality,
            "format" => SongCol::Format,
            "bit_rate" => SongCol::BitRate,
            "bpm" => SongCol::Bpm,
            "mood" => SongCol::Mood,
            "added" => SongCol::Added,
            "file" => SongCol::File,
            "like" => SongCol::Like,
            _ => return None,
        })
    }

    /// The column's name in player.json (`from_name()` the other way; "played" for Recently
    /// Played's column, which is not one of `playerstate::SONG_COLUMNS`).
    pub fn name(self) -> &'static str {
        match self {
            SongCol::Num => "num",
            SongCol::Title => "title",
            SongCol::Artist => "artist",
            SongCol::Album => "album",
            SongCol::AlbumArtist => "album_artist",
            SongCol::Composer => "composer",
            SongCol::Genre => "genre",
            SongCol::Year => "year",
            SongCol::Disc => "disc",
            SongCol::Time => "time",
            SongCol::Quality => "quality",
            SongCol::Format => "format",
            SongCol::BitRate => "bit_rate",
            SongCol::Bpm => "bpm",
            SongCol::Mood => "mood",
            SongCol::Added => "added",
            SongCol::File => "file",
            SongCol::Like => "like",
            SongCol::Played => "played",
        }
    }

    /// (heading, menu label, width weight, right-aligned); the texts are English,
    /// shown with `i18n::tr()`
    pub fn info(self) -> (&'static str, &'static str, f32, bool) {
        match self {
            SongCol::Num => ("#", n_!("# (track number)"), 0.35, true),
            SongCol::Title => (n_!("Title"), n_!("Title"), 3.0, false),
            SongCol::Artist => (n_!("Artist"), n_!("Artist"), 2.0, false),
            SongCol::Album => (n_!("Album"), n_!("Album"), 2.2, false),
            SongCol::AlbumArtist => (n_!("Album Artist"), n_!("Album Artist"), 1.8, false),
            SongCol::Composer => (n_!("Composer"), n_!("Composer"), 1.6, false),
            SongCol::Genre => (n_!("Genre"), n_!("Genre"), 1.1, false),
            SongCol::Year => (n_!("Year"), n_!("Year"), 0.55, false),
            SongCol::Disc => (n_!("Disc"), n_!("Disc"), 0.45, true),
            SongCol::Time => (n_!("Time"), n_!("Time"), 0.6, true),
            SongCol::Quality => (n_!("Quality"), n_!("Quality"), 1.15, false),
            SongCol::Format => (n_!("Format"), n_!("Format"), 0.7, false),
            SongCol::BitRate => (n_!("Bit rate"), n_!("Bit rate"), 0.9, true),
            SongCol::Bpm => (n_!("BPM"), n_!("BPM (estimated)"), 0.55, true),
            SongCol::Mood => (n_!("Mood"), n_!("Mood (estimated)"), 0.9, false),
            SongCol::Added => (n_!("Date added"), n_!("Date added"), 1.0, false),
            SongCol::File => (n_!("File"), n_!("File"), 1.8, false),
            SongCol::Like => ("", n_!("Heart (like)"), 0.0, false),
            SongCol::Played => (n_!("Played"), n_!("Played"), 1.1, false),
        }
    }
}

/// The Format column: the codec ("FLAC", "MP3"; PCM for WAV and AIFF samples).
pub fn format_label(t: &Track) -> String {
    let c = t.codec.to_lowercase();
    if c.starts_with("pcm_") {
        "PCM".into()
    } else {
        c.to_uppercase()
    }
}

/// A song table's cell (Python `track_value`).
pub fn cell_text(t: &Track, col: SongCol) -> String {
    match col {
        SongCol::Num => if t.track > 0 { t.track.to_string() } else { String::new() },
        SongCol::Title => t.display_title(),
        // "Unknown Artist" and "Unknown Album" in the language in use
        SongCol::Artist => tr_name(&t.display_artist()).to_string(),
        SongCol::Album => tr_name(&t.display_album()).to_string(),
        SongCol::AlbumArtist => t.album_artist.clone(),
        SongCol::Composer => t.composer.clone(),
        SongCol::Genre => t.genre_field().into_owned(),
        SongCol::Year => t.year.clone(),
        SongCol::Disc => if t.disc > 0 { t.disc.to_string() } else { String::new() },
        SongCol::Time => fmt_time(t.duration),
        SongCol::Quality => quality_label(t),
        SongCol::Format => format_label(t),
        SongCol::BitRate => {
            if t.bit_rate > 0 {
                format!("{} kbps", realhires::stats::thousands(realhires::pyfmt::round_int(t.bit_rate as f64 / 1000.0)))
            } else {
                String::new()
            }
        }
        SongCol::Added => {
            // 2.6: the date the song came into the library (musiclib::added_of)
            let added = musiclib::added_of(t);
            if added <= 0 {
                return String::new();
            }
            let p = realhires::stats::local_parts(added as f64 / 1e9);
            tr_text(&realhires::stats::day_label(&format!("{:04}-{:02}-{:02}", p.year, p.month, p.day)))
        }
        SongCol::File => realhires::paths::file_name(&t.path),
        SongCol::Bpm => crate::moodpages::cell(&t.path, false),
        SongCol::Mood => crate::moodpages::cell(&t.path, true),
        SongCol::Like | SongCol::Played => String::new(),
    }
}

/// What a click on a column heading sorts by (Python `track_sort`; numbers padded).
pub fn sort_key(t: &Track, col: SongCol) -> (String, String, String) {
    let title = casefold(&t.display_title());
    let n = |x: i64| if x == 0 { 9999 } else { x };
    match col {
        SongCol::Artist => (casefold(&t.display_artist()), casefold(&t.display_album()), format!("{:04}{:04}", t.disc, t.track)),
        SongCol::Num | SongCol::Disc => (format!("{:05}{:05}", n(t.disc), n(t.track)), title, t.path.clone()),
        SongCol::Time => (format!("{:012.3}", t.duration), title, t.path.clone()),
        SongCol::Quality => {
            let (bits, rate, float, kbps) = musiclib::quality_sort(t);
            (format!("{bits:04}{rate:09}{}{kbps:012}", float as u8), title, t.path.clone())
        }
        SongCol::BitRate => (format!("{:012}", t.bit_rate), title, t.path.clone()),
        SongCol::Added => (format!("{:020}", musiclib::added_of(t)), title, t.path.clone()),
        SongCol::Bpm => (crate::moodpages::bpm_sort(&t.path), title, t.path.clone()),
        SongCol::Title => (title, casefold(&t.display_artist()), t.path.clone()),
        other => (casefold(&cell_text(t, other)), title, t.path.clone()),
    }
}

#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub token: u64,
    pub path: String,
    /// false once the queue ended or playback was stopped
    pub active: bool,
}

pub struct Player {
    pub scanner: App,
    pub ctx: egui::Context,
    pub state: PlayerState,
    pub(crate) state_dirty: bool,
    state_saved: Instant,
    pub lib: LibView,
    lib_rx: Option<Receiver<LibMsg>>,
    pub lib_progress: Option<(usize, usize)>,
    pub(crate) lib_stop: Arc<AtomicBool>,
    pub page: Page,
    pub back: Vec<Page>,
    /// the pages left with Back (the mouse's back button, Alt+Left), for Forward (2.1)
    pub forward: Vec<Page>,
    pub search: String,
    pub(crate) search_due: Option<Instant>,
    pub search_query: String,
    pub(crate) search_from: Option<Page>,
    pub engine: Engine,
    pub queue: Option<PlayQueue>,
    /// 2.39: what shuffle knows about the listener (`shuffletaste.rs`)
    pub(crate) shuffle_ranks: Option<crate::shuffletaste::Ranks>,
    /// 2.40: how much each part of a song matters to the listener (`strengths()`)
    pub(crate) learned: crate::shuffletaste::Learned,
    /// 2.40: the songs of the list drawn last that are on the screen (indexes into it)
    pub(crate) rows_on_screen: std::ops::Range<usize>,
    pub queue_name: String,
    pub now: Option<NowPlaying>,
    /// a message for the LCD's second line, and when playback moves on after it
    pub message: Option<(String, Option<Instant>)>,
    /// 2.6 (1z): the time of the message's log entry ("" when it has none), which a click on
    /// the message opens in Show Log
    pub message_entry: String,
    /// 2.38.1: a note for the LCD's second line that says something and changes nothing (a
    /// `message` with a time moves playback on to the next song): its text, until when it is
    /// shown, and the time of its log entry ("" without one)
    pub lcd_note: Option<(String, Instant, String)>,
    /// where the LCD drew the message (tests)
    pub lcd_message: Option<Rect>,
    pub(crate) fail_streak: usize,
    /// the lyrics of the song playing: (path, lyrics_gen, lyrics)
    pub(crate) lyrics: Option<(String, u64, Option<ShownLyrics>)>,
    pub covers: Covers,
    pub show_up_next: bool,
    /// Now Playing without its lyrics column (the Lyrics button on that page, 2.1)
    pub lyrics_hidden: bool,
    /// The song without lyrics whose empty lyrics half (with Get lyrics) the user opened with
    /// the Lyrics button (2.6, 1al); every other song without lyrics shows 1v's centred cover
    pub lyrics_opened: Option<String>,
    /// Now Playing's right half: Lyrics, Up Next or Details (for the session)
    pub np_tab: NpTab,
    /// Now Playing's Lyrics only (2.3): no cover, the lyrics fill the page (for the session)
    pub lyrics_wide: bool,
    /// Now Playing's left half shows the album's songs instead of the cover (2.3, for the session)
    pub np_songs: bool,
    /// the press that turned the left half already (one turn per drag)
    pub(crate) np_swiped: bool,
    /// sideways scrolling over the left half since it last turned
    pub(crate) np_hscroll: f32,
    /// the album whose songs the left half showed last (scrolled to the song playing when it changes)
    pub(crate) np_songs_album: String,
    /// the disc the back of a several-disc album shows (2.6, 1an): the album, the disc of the
    /// song playing when it was chosen (a new disc playing shows its own again), the disc chosen
    pub(crate) np_disc: Option<(String, i64, i64)>,
    /// Now Playing's cover as a record sleeve (2.5): the turn and the backs of the covers
    pub jacket: crate::jacket::Jacket,
    /// 2.21 (item 19): the listening streaks, worked out once per new play or day
    pub streak_cache: crate::streaks::StreakCache,
    /// where the album page drew its cover (2.5: a click opens the Cover window; for the tests)
    pub album_cover_rect: Option<Rect>,
    /// A genre's (artist's, composer's, year's) page: where its title and its Play button
    /// were drawn last (2.6, 1ag, for tests).
    pub group_title_rect: Option<Rect>,
    pub group_play_rect: Option<Rect>,
    /// 2.32: artist photos and album descriptions (`webinfo.rs`)
    pub(crate) webinfo: crate::webinfo::WebInfo,
    /// 2.65: the genres albums have on Wikipedia (`albumgenres.rs`)
    pub(crate) album_genres: crate::albumgenres::AlbumGenres,
    /// where the album page drew its "…" (the album's menu; 2.6, 1r: for the tests)
    pub album_more_rect: Option<Rect>,
    /// Details: per song its comment tag (None while ffprobe reads it) and saved verdict
    details_extra: HashMap<String, (Option<String>, Option<(String, String)>)>,
    pub(crate) details_song: String,
    details_tx: Sender<(String, String)>,
    details_rx: Receiver<(String, String)>,
    pub eq_open: bool,
    pub eq_tab: usize,
    /// the Equalizer window's outer rectangle and its content's, as drawn last (2.3: the
    /// content must lie inside the window in every language)
    pub eq_rects: Option<(Rect, Rect)>,
    pub info: Option<InfoWindow>,
    pub settings_group: usize,
    settings_draft: Option<Settings>,
    settings_due: Option<Instant>,
    /// the user scrolled the current line of synced lyrics out of view: no following, and
    /// the "Back to the current line" button shows (2.1)
    pub lyrics_away: bool,
    /// the Back button was pressed: the current line is scrolled to at once
    pub lyrics_back: bool,
    /// the user scrolled the lyrics: whether the current line is in view is checked again
    pub lyrics_check: bool,
    /// 2.31 (issue #13 item 32): the arrow keys are the player's this frame (no text field,
    /// menu or Quality Check has them), unless something drawn uses them first
    arrows_free: bool,
    pub np_hits: NpHits,
    /// 2.6 (1y): the sidebar's lyrics row as drawn last: its text and its × (tests click them)
    pub lyrics_row_hits: Option<(Rect, Option<Rect>)>,
    /// 2.6 (1s): the background jobs' rows and "+N more" as drawn last (`jobs.rs`)
    pub job_hits: crate::jobs::JobHits,
    /// the LCD's links: the title and the album name (the album), each artist
    pub lcd_links: Vec<(Rect, crate::pages::Link)>,
    /// the line followed last
    pub lyrics_line: Option<usize>,
    pub song_sort: (SongCol, bool),
    applied_look: Option<(Vec<String>, String, u64)>,
    /// 2.20 (item 17): the text size in use (setting `text_size`, as egui's zoom)
    applied_text_size: i64,
    /// the `language` setting in use (egui draws every frame, so a new
    /// language shows at once, whichever window changed the setting)
    applied_language: String,
    pub font_used: String,
    pub selected_song: Option<String>,
    /// 2.6 (1k, `songselect.rs`): the songs chosen in the song list shown (Ctrl/Cmd-click,
    /// Shift-click, Ctrl/Cmd+A); empty when only `selected_song` is
    pub selected_songs: HashSet<String>,
    /// 2.6 (1k): where a Shift-click's range starts
    pub song_anchor: Option<String>,
    /// "Check new songs when the app starts": scan once the library is read
    pub(crate) check_after_update: bool,
    /// 2.30 (issue #13 1bi): a library update found new or changed songs, which "Check new
    /// songs automatically" checks (`App::check_library_again()`)
    pub(crate) check_again: bool,
    /// An update was asked for while one was running: run it again when that one ends
    /// (Python's `lib_again`), so a change made meanwhile is not lost.
    pub(crate) lib_again: bool,
    /// 2.28: an album page and the songs a window saved while it was open: the page follows
    /// their album to its new name (`remember_album_page()`, `follow_album_page()`)
    pub(crate) album_follow: Option<(String, Vec<String>)>,
    /// the genres selected (Select, or Ctrl/Cmd-click) on the Genres page, to be merged or renamed
    pub group_selected: Vec<String>,
    /// the Genres page's select mode (2.3): a click on a card selects it
    pub group_select_mode: bool,
    /// a genre card being dragged onto another to merge them (2.5)
    pub genre_drag: crate::genredrag::GenreDrag,
    /// where the grouping page's cards were drawn in the last frame: the group's stored
    /// name, the part of the card the page shows (cover and names), and whether it was drawn
    /// as the folder of the songs without a composer or genre (2.6, 1t; for the tests)
    pub group_cards: Vec<(String, Rect, bool)>,
    /// Previous, Play/Pause and Next on the Windows taskbar (2.5; main.rs attaches it)
    pub taskbar: crate::taskbar::Taskbar,
    /// 2.41: the app's logo (Settings → Appearance; main.rs attaches it)
    pub logo: crate::applogo::Logo,
    /// 2.6 (1w): the pointer hidden on Now Playing when the mouse rests (pointer.rs)
    pub pointer: crate::pointer::PointerIdle,
    /// 2.6 (1ac): the search box of every page that lists things (pagesearch.rs)
    pub page_search: crate::pagesearch::PageSearch,
    /// 2.6 (2): the Search page's results, worked out once per words, library and language
    pub search_memo: crate::pagesearch::SearchMemo,
    /// the sort of album pages (None: track order) and the album it is for
    pub album_sort: Option<(SongCol, bool)>,
    album_sort_for: String,
    /// sorted song lists, made again only when the library, the sort or the likes change
    list_cache: HashMap<String, ((u64, Option<(SongCol, bool)>, u64, u64, u64), Arc<Vec<String>>)>,
    /// 2.28: the audiobooks and the songs marked instrumental (`autolists.rs`)
    pub autolists: crate::autolists::AutoLists,
    /// counts likes and dislikes, for the lists made of them
    pub likes_gen: u64,
    /// 2.10: counts pins and unpins, for the pages that put the pinned first (`pins.rs`)
    pub pins_gen: u64,
    /// 2.10: each page's items in their order with the pinned first, by page id:
    /// ((library, pins, number of items), the order)
    /// 2.42: the artist whose hidden albums their page shows now ("" none; `hidealbums.rs`)
    pub hidden_shown: String,
    pub pin_memo: HashMap<String, ((u64, u64, usize), Arc<Vec<usize>>)>,
    /// 2.35: the Albums and Artists pages' cards in the order chosen (`cardorder235.rs`), by page
    pub card_memo: HashMap<String, (crate::cardorder235::CardKey, Arc<Vec<usize>>)>,
    /// 2.35: the play counts the card pages sort by: ((plays, profile), path -> plays)
    pub card_plays: Option<((u64, String), Arc<HashMap<String, i64>>)>,
    /// renaming a genre, composer or year, or merging genres (one at a time)
    pub tag_job: Option<crate::editinfo::RenameJob>,
    pub(crate) seed: u64,
    // 2.0 additions
    pub custom_themes: Vec<realhires::themes::Theme>,
    /// the themes of the files in the themes folder (read again every 2 s on the Settings page)
    pub file_themes: Vec<realhires::themes::FileTheme>,
    pub file_themes_read: Instant,
    /// 2.12 (`themeswitch.rs`): the theme seen in use last frame (a change keeps the one
    /// before as the previous theme), and where the theme tiles and their buttons were drawn
    pub theme_seen: String,
    pub theme_tiles: Vec<(String, egui::Rect)>,
    pub theme_buttons: Vec<(&'static str, egui::Rect)>,
    /// (2.13) where the Settings page's scroll area shows its content (its scroll bar floats
    /// inside the right edge)
    pub settings_view: egui::Rect,
    themes_gen: u64,
    /// the Edit Info window (one at a time)
    pub edit_info: Option<crate::editinfo::EditInfo>,
    /// the Cover window (one at a time)
    pub cover_win: Option<crate::coverwin::CoverWin>,
    /// 2.5: the Tag Tools window and the All Tags window (one of each at a time)
    pub tagtools: Option<crate::tagtools::TagTools>,
    /// 2.18 (item 5): the ReplayGain Scan window (`rgscanwin.rs`)
    pub rg_scan: Option<crate::rgscanwin::RgScan>,
    /// 2.19 (item 4): the Convert window (`convertwin.rs`)
    pub convert_win: Option<crate::convertwin::ConvertWin>,
    /// 2.26 (issue #13 item 3): the Rip Audio CD window
    pub rip_win: Option<crate::ripwin::RipWin>,
    /// 2.27 (issue #13 item 3b): the Burn Audio CD window
    pub burn_win: Option<crate::burnwin::BurnWin>,
    /// 2.22 (item 20): the yearly recaps (`recapwin.rs`) and the Yearly Recap window
    pub recaps: crate::recapwin::Recaps,
    pub recap_win: Option<crate::recapwin::RecapWin>,
    /// 2.24 (issue #13 item 8): the profiles, the one to switch to and Who's Listening?
    pub profiles: crate::profilewin::ProfileUi,
    /// where the shuffle button was drawn last (for the tests of its menu)
    pub shuffle_button: egui::Rect,
    pub alltags: Option<crate::tagtools::AllTagsWin>,
    /// the MusicBrainz window (2.1, one at a time)
    pub mb_win: Option<crate::mbwin::MbWindow>,
    /// the automatic MusicBrainz lookup (2.1): its messages, stop flag, progress and last summary
    mb_rx: Option<Receiver<MbMsg>>,
    /// 2.6.1 (1bb): Mark as Instrumental of an album, under way: what each song came to
    /// 2.28: (true when the marks were taken off, what each song came to)
    pub(crate) instrumental_rx: Option<Receiver<(bool, bool, Vec<(String, Marked)>)>>,
    pub(crate) mb_stop: Arc<AtomicBool>,
    pub mb_progress: Option<(usize, usize)>,
    /// `musicbrainz::auto_summary()` of the last run (English, translated when drawn)
    pub mb_summary: String,
    pub mb_last: Option<Vec<realhires::musicbrainz::AutoOutcome>>,
    mb_forced: bool,
    /// the play history (`library.sqlite`)
    pub history: Option<Library>,
    pub history_gen: u64,
    listening: Option<Listening>,
    pub stats_period: String,
    stats_cache: Option<(String, u64, realhires::stats::Stats)>,
    /// 2.4: the leaderboard's switch ("songs", "artists", "albums"), kept for the session, and
    /// the period's leaderboards (made again when the period or the plays change)
    pub leaderboard_kind: &'static str,
    pub boards_cache: Option<(String, u64, crate::leaderboard::Boards)>,
    /// 2.5: the leaderboard's "Sort by" and Most Played's own period
    pub most: crate::leaderboard::MostState,
    /// the calendar of Your Stats (2.1)
    pub calendar: crate::library_pages::Calendar,
    recent_cache: Option<(u64, Vec<(String, f64)>)>,
    pub name_dialog: Option<NameDialog>,
    pub confirm: Option<ConfirmAction>,
    /// Colour Label → Custom… (2.3): the colour picker window
    pub label_picker: Option<crate::labels::LabelPicker>,
    /// what the last EQ import said
    pub eq_notes: Vec<String>,
    /// the playlist whose page is shown (its songs get Remove/Move)
    pub table_playlist: Option<String>,
    /// 2.4: the subfolders (path, name, songs) the next song table shows above its songs,
    /// in the same scrolling list (the Folders page); taken by the table
    pub table_folders: Vec<(String, String, usize)>,
    /// 2.30 (issue #13 1bq): the next song table is part of a page that scrolls as a whole
    /// (the Search page): no scrolling list of its own; taken by the table
    pub table_in_page: bool,
    /// 2.30 (issue #13 item 30): the sleep timer (None: off), the minutes of its Other choice,
    /// and where its button was drawn last
    pub sleep: Option<SleepTimer>,
    pub sleep_minutes: u64,
    pub sleep_button: egui::Rect,
    /// 2.6 (1i): the column whose edge is being dragged: (kind, column, its width when the
    /// drag began)
    pub col_drag: Option<(&'static str, SongCol, f32)>,
    /// where the last song table drew each column's heading and the draggable edge at its
    /// right (none for the last column): (column, heading, edge); for the tests
    pub col_heads: Vec<(SongCol, Rect, Option<Rect>)>,
    /// the custom tabs of the tabs folder (2.3), the files there that are not tabs (and
    /// why), the tab window, and a number that changes with the tabs
    pub tabs: Vec<realhires::smarttabs::Tab>,
    pub tab_problems: Vec<(String, String)>,
    pub tab_win: Option<crate::tabs::TabWindow>,
    /// Paste Lyrics… (2.6, 1g)
    pub paste_win: Option<crate::pastelyrics::PasteLyrics>,
    /// Edit Lyrics… (2.6, 1ap)
    pub edit_lyrics_win: Option<crate::editlyrics::EditLyrics>,
    /// 2.6 (1e): what the Properties window's Cover, File and Lyrics tabs read (`proptabs.rs`)
    pub prop_view: Option<crate::proptabs::PropView>,
    /// 2.6 (1e): the songs' own equalizers (and the presets) the audio engine was given last
    /// (2.14: and whether the output device's paired preset silences them)
    pub song_eq_sent: (std::collections::BTreeMap<String, String>, Vec<realhires::playerstate::EqPreset>, bool),
    pub tabs_gen: u64,
    pub tab_hits: crate::tabs::TabHits,
    /// where songs were played (2.4): the place the plays are stored with, and its lookup
    pub places: crate::places::PlacesState,
    /// the songs' moods and their background analysis (2.4, `moodpages.rs`)
    pub moods: crate::moodpages::MoodState,
    /// the mixes of For You (2.5, `foryou.rs`)
    pub foryou: crate::foryou::ForYouState,
    /// 2.9 (item 11): the Song Map page
    pub song_map: crate::songmap::SongMapState,
    /// 2.13 (item 10): sharing the library, and the Network page (`netpage.rs`)
    pub net: crate::netpage::Net,
    /// 2.13 (item 10, batch 2): the Play On menu: the network players found
    pub play_on: crate::playon::PlayOn,
    /// 2.13 (item 10, batch 3): the paired remote, controlled and controlling
    pub remote: crate::remotectl::RemoteCtl,
    /// 2.55: the connection from any network (`linkctl.rs`)
    pub link: crate::linkctl::LinkCtl,
    /// 2.43: a phone's receiving of songs from a computer (`phonereceive.rs`), and the computer's
    /// pages of the phones it copies songs to (`phonesend.rs`)
    pub receiving: crate::phonereceive::Receiving,
    pub downloading: crate::phonedownload::Downloading, // Android 1.10
    pub phones: crate::phonesend::Phones,
    /// Android 1.7: what a computer reads and leaves over a USB cable (`phonetray.rs`)
    pub tray: crate::phonetray::PhoneTray,
    /// 2.14 (item 7): the equalizer chosen by the output device (`deviceeq.rs`)
    pub device_eq: crate::deviceeq::DeviceEq,
    /// 2.15 (item 14): the DSP score's measurement (`scores.rs`)
    pub dsp_score: crate::scores::DspScore,
    /// 2.16: another computer's library in use (`connlib.rs`)
    pub connlib: crate::connlib::ConnLib,
    /// 2.17: what plays, told to the system's media controls (`mediacontrols.rs`)
    pub media: crate::mediacontrols::MediaControls,
    /// what plays, shown on the user's Discord profile (`discordstatus.rs`)
    pub discord: crate::discordstatus::DiscordStatus,
    /// APK 1.1: Android Auto's tree and messages (`androidauto.rs`)
    pub auto: crate::androidauto::AutoState,
    /// 2.5: ReplayGain's measurements and job (`audioinfo.rs`)
    pub audio: crate::audioinfo::AudioState,
    /// 2.5: the DSP chain's components, FFmpeg's filters and the DSP Manager (`dspwin.rs`)
    pub dsp: crate::dspwin::Dsp,
    /// 2.7 (item 6): the add-ons (`addonwin.rs`)
    pub addons: crate::addonwin::AddonsUi,
    /// the scene an add-on shows for the album clicked (`addonscene.rs`)
    pub scene: crate::addonscene::SceneUi,
    /// 2.42: the transition to another song that is set (`transitions.rs`)
    pub transition: Option<crate::transitions::Planned>,
    /// 2.8 (item 15): the check for a newer version and Update now (`updatewin.rs`)
    pub updates: crate::updatewin::UpdatesUi,
    /// 2.8 (item 13): the library data kept with each library folder, Export/Import My Data (`librarydatawin.rs`)
    pub libdata: crate::librarydatawin::LibDataUi,
    /// 2.8 (item 18): the listening services, their queues, the sign-in and history windows
    pub scrobble: crate::scrobblewin::ScrobbleUi,
    /// where the playback bar's equalizer button was drawn (its right click opens the DSP Manager; tests)
    pub eq_button: Option<egui::Rect>,
    /// 2.5: a layout of your own: the Customize Layout window and what the layout needs (`layoutwin.rs`)
    pub layout_ui: crate::layoutwin::LayoutUi,
    /// 2.6 (12): the Show Log window (`logwin.rs`), and when Copy Diagnostic Information was clicked
    pub log_win: Option<crate::logwin::LogWindow>,
    /// issue #13 item 31: the Music Video window (Windows and macOS)
    pub video_win: Option<crate::videowin::VideoWindow>,
    /// 2.57: the song whose video an add-on's stage could not show
    pub video_failed: Option<String>,
    pub diag_copied: Option<Instant>,
    /// where Settings' About, Show Log… and Copy Diagnostic Information were drawn (tests)
    pub about_buttons: Vec<(&'static str, egui::Rect)>,
    /// 2.6 (1ab): a deletion running (`delete.rs`), the outcome of the last one (tests), the
    /// songs taken out with Remove from Library (paths, and the songs as the index knows
    /// them, for Settings → Library), and where Settings drew their Bring Back buttons (tests)
    pub delete_job: Option<crate::delete::DeleteJob>,
    pub delete_last: Option<realhires::trash::DeleteOutcome>,
    pub hidden: std::collections::HashSet<String>,
    pub hidden_songs: Vec<Track>,
    pub hidden_rects: Vec<(String, egui::Rect)>,
    /// 2.11 (issue #13 item 16): the full-screen player (None: not in full screen), and where
    /// its buttons on the playback bar and Now Playing were drawn last (tests)
    pub full_screen: Option<crate::fullscreen::FullScreen>,
    pub fs_buttons: crate::fullscreen::FsButtons,
    /// 2.41: the mini player, a small window on top of the others (`miniplayer.rs`)
    pub mini: crate::miniplayer::Mini,
    /// 2.11: the page the queue was started from (the full-screen player's "Playing from" opens it)
    pub queue_page: Option<Page>,
    /// 2.53: how many queues there were (whether the queue is still the one made for the songs a
    /// paired computer sent, `playhere.rs`)
    pub(crate) queue_gen: u64,
    /// 2.53: the songs of a paired copy that play here
    pub(crate) play_here: Option<crate::playhere::Here>,
    /// 2.11: the Mainstream layout's icon rail, top bar and Library chips (`rail.rs`)
    pub rail: crate::rail::RailState,
    /// 2.11: the playlists' own covers and the New Playlist / Playlist Cover window (`plcover.rs`)
    pub pl_covers: crate::plcover::PlCovers,
    /// 2.11: the Ethical layout's sidebar sections and Home (`ethical.rs`)
    pub ethical: crate::ethical::EthicalState,
    /// 2.11: the Skin Head layout's Library tab and top bar (`skinhead.rs`)
    pub skinhead: crate::skinhead::SkinHeadState,
    /// 2.28: the Mainstream layout's Now Playing view at the right (`nowpanel.rs`)
    pub now_panel: crate::nowpanel::NowPanel,
    /// issue #13 item 9: the phone layout (`phone.rs`)
    pub phone: crate::phone::Phone,
    /// issue #13 item 9: where a phone's Playback info card was drawn (tests)
    pub phone_info: crate::phoneinfo::CardHits,
    /// issue #13 item 9: Choose a Folder, the Android version's folder browser (`folderbrowse.rs`)
    pub folder_browser: Option<crate::folderbrowse::FolderBrowser>,
}

fn seed_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
}

pub fn gain_of(state: &PlayerState) -> f32 {
    if state.muted {
        0.0
    } else {
        (state.volume * state.volume) as f32
    }
}

/// APK 1.2 (issue #96, the user's report of 2026-12-14: "Volume is constantly 80%"): the phone
/// app has no volume of its own (the phone's buttons set Android's, the user's ask of
/// 2026-12-14 on 1.0: no volume slider), so its volume stays at 100% instead of the 80% a new
/// player.json starts at, which nothing on the phone could change and which turned every song
/// down by 2 dB (and kept it from being bit-perfect).
pub fn phone_volume(state: &mut PlayerState) {
    if cfg!(target_os = "android") {
        state.volume = 1.0;
    }
}

/// The gain the engine gets: exactly 1 (0 when muted) with bit-perfect playback,
/// which keeps the saved volume for when it is turned off.
pub fn engine_gain(state: &PlayerState, bit_perfect: bool) -> f32 {
    if bit_perfect && !state.muted {
        1.0
    } else {
        gain_of(state)
    }
}

/// What bit-perfect playback needs to know about a library song (rate 0: the engine reads the file).
/// Settings → Playback's two shuffle rows (2.6.1, the user's choice of 2026-12-07; 2.6.0 had
/// them in the shuffle button's menu), drawn in the settings grid: which options shuffle keeps
/// to, the mood, genre, artist or era of the song it starts from (every one ticked holds), and
/// no repeats within N songs.  The caller applies a change (`Player::set_shuffle_keep()`, ...).
pub(crate) fn shuffle_setting_rows(ui: &mut Ui, keep: &mut Vec<String>, gap: &mut usize) {
    let note = tr!("While shuffling, the next songs share every ticked trait with the song the shuffle starts from, and a song played within the last N comes again only when no other is left.");
    ui.label(tr!("Shuffle: keep to the same")).on_hover_text(note);
    // (wrapped, for a phone's width)
    ui.horizontal_wrapped(|ui| {
        for k in realhires::playqueue::KEEP_OPTIONS {
            let mut on = keep.iter().any(|x| x == k);
            if ui.checkbox(&mut on, i18n::tr(realhires::playqueue::keep_label(k))).changed() {
                keep.retain(|x| x != k);
                if on {
                    keep.push(k.to_string());
                }
            }
        }
    });
    ui.end_row();
    ui.label(tr!("Shuffle: no repeats within")).on_hover_text(note);
    ui.horizontal_wrapped(|ui| {
        for n in realhires::playqueue::GAP_CHOICES {
            let text = if n == 0 { tr!("Off").to_string() } else { plural(n, "song") };
            if ui.radio(*gap == n, text).clicked() {
                *gap = n;
            }
        }
    });
    ui.end_row();
}

pub fn song_of(t: Option<&Track>) -> realhires::bitperfect::Song {
    match t {
        Some(t) => realhires::bitperfect::Song {
            rate: t.sample_rate.max(0) as u32,
            channels: t.channels.max(0) as u32,
            bits: t.bits.max(0) as u32,
            is_float: t.is_float,
            is_lossy: t.is_lossy,
        },
        None => Default::default(),
    }
}

impl Player {
    pub fn new(ctx: &egui::Context, cfg: Settings, initial: Vec<String>) -> Player {
        realhires::i18n::set_language(&cfg.language);
        realhires::applog::set_debug(cfg.debug_log); // APK 1.2: Debug mode
        // 2.6 (1ae): the user's artist names that are never split, before the library is grouped
        musiclib::set_whole_artist_names(&cfg.artist_whole_names);
        musiclib::set_whole_genre_names(&cfg.genre_whole_names); // 2.6.1 (1bc)
        realhires::genremap::reload(); // 2.9 (item 11): the user's genre map, read from its file
        let quality_first = !initial.is_empty();
        let scanner = App::new(ctx, cfg, initial);
        // 2.24 (item 8): the profile in use: its player.json, plays, recaps and services
        let profile_list = realhires::profiles::Profiles::load(None);
        realhires::profiles::set_active(profile_list.in_use());
        let mut state = realhires::profiles::load_state();
        // 2.62: the artists that share a name, before the library is grouped
        realhires::samename::use_names(&state.same_names);
        phone_volume(&mut state);
        let mut tracks = Library::open(None).map(|l| l.tracks()).unwrap_or_default();
        // 2.65: with the genres their albums have on Wikipedia
        let mut album_genres = crate::albumgenres::AlbumGenres::default();
        album_genres.give(&mut tracks, &state.genre_names, crate::albumgenres::turned_on(&scanner.cfg));
        let mut engine = Engine::new();
        let (details_tx, details_rx) = mpsc::channel();
        engine.set_gain(engine_gain(&state, scanner.cfg.bit_perfect));
        engine.set_eq(&state.eq);
        engine.set_gapless(scanner.cfg.gapless);
        engine.set_bit_perfect(scanner.cfg.bit_perfect);
        // 2.5: a write that made the engine let go of a song wakes the window, whose `poll_engine()`
        // takes the song up again
        let waker = ctx.clone();
        engine.set_waker(Arc::new(move || waker.request_repaint()));
        let mut p = Player {
            covers: Covers::new(ctx),
            ctx: ctx.clone(),
            lib: LibView::new(tracks).hiding(&state.hidden_albums),
            lib_rx: None,
            lib_progress: None,
            lib_stop: Arc::new(AtomicBool::new(false)),
            page: if quality_first { Page::Quality } else { Page::Library },
            back: vec![],
            forward: vec![],
            search: String::new(),
            search_due: None,
            search_query: String::new(),
            search_from: None,
            engine,
            queue: None,
            queue_name: String::new(),
            now: None,
            message: None,
            message_entry: String::new(),
            lcd_note: None,
            lcd_message: None,
            fail_streak: 0,
            lyrics: None,
            show_up_next: false,
            lyrics_hidden: false,
            lyrics_opened: None,
            np_tab: NpTab::Lyrics,
            lyrics_wide: false,
            np_songs: false,
            np_swiped: false,
            np_hscroll: 0.0,
            np_songs_album: String::new(),
            np_disc: None,
            jacket: Default::default(),
            streak_cache: Default::default(),
            album_cover_rect: None,
            group_title_rect: None,
            group_play_rect: None,
            webinfo: Default::default(),
            album_genres,
            album_more_rect: None,
            details_extra: HashMap::new(),
            details_song: String::new(),
            details_tx,
            details_rx,
            eq_open: false,
            eq_tab: 0,
            eq_rects: None,
            info: None,
            settings_group: 0,
            settings_draft: None,
            settings_due: None,
            lyrics_away: false,
            lyrics_back: false,
            lyrics_check: false,
            arrows_free: false,
            np_hits: NpHits::default(),
            lyrics_row_hits: None,
            job_hits: Default::default(),
            lcd_links: vec![],
            lyrics_line: None,
            song_sort: (SongCol::Artist, false),
            applied_look: None,
            applied_text_size: 100,
            applied_language: scanner.cfg.language.clone(),
            font_used: String::new(),
            selected_song: None,
            selected_songs: HashSet::new(),
            song_anchor: None,
            check_after_update: false,
            check_again: false,
            lib_again: false,
            album_follow: None,
            group_selected: vec![],
            group_select_mode: false,
            genre_drag: Default::default(),
            group_cards: vec![],
            taskbar: Default::default(),
            logo: Default::default(),
            pointer: Default::default(),
            page_search: Default::default(),
            search_memo: Default::default(),
            album_sort: None,
            album_sort_for: String::new(),
            list_cache: HashMap::new(),
            autolists: Default::default(),
            likes_gen: 0,
            pins_gen: 0,
            hidden_shown: String::new(),
            pin_memo: HashMap::new(),
            card_memo: HashMap::new(),
            card_plays: None,
            tag_job: None,
            custom_themes: realhires::themes::load_custom(None),
            file_themes: vec![],
            file_themes_read: Instant::now(),
            theme_seen: String::new(),
            theme_tiles: vec![],
            theme_buttons: vec![],
            settings_view: egui::Rect::NOTHING,
            themes_gen: 0,
            edit_info: None,
            tagtools: None,
            rg_scan: None,
            convert_win: None,
            rip_win: None,
            burn_win: None,
            recaps: Default::default(),
            recap_win: None,
            profiles: crate::profilewin::ProfileUi::new(profile_list),
            shuffle_button: egui::Rect::NOTHING,
            shuffle_ranks: None,
            learned: Default::default(),
            rows_on_screen: 0..0,
            alltags: None,
            cover_win: None,
            mb_win: None,
            mb_rx: None,
            instrumental_rx: None,
            mb_stop: Arc::new(AtomicBool::new(false)),
            mb_progress: None,
            mb_summary: String::new(),
            mb_last: None,
            mb_forced: false,
            history: Library::open(None).ok(),
            history_gen: 0,
            listening: None,
            stats_period: realhires::stats::DEFAULT_PERIOD.to_string(),
            stats_cache: None,
            leaderboard_kind: "songs",
            boards_cache: None,
            most: Default::default(),
            calendar: Default::default(),
            recent_cache: None,
            name_dialog: None,
            confirm: None,
            label_picker: None,
            eq_notes: vec![],
            table_playlist: None,
            table_folders: vec![],
            table_in_page: false,
            sleep: None,
            sleep_minutes: 20,
            sleep_button: egui::Rect::NOTHING,
            col_drag: None,
            col_heads: vec![],
            tabs: vec![],
            tab_problems: vec![],
            tab_win: None,
            paste_win: None,
            edit_lyrics_win: None,
            prop_view: None,
            song_eq_sent: Default::default(),
            tabs_gen: 0,
            tab_hits: Default::default(),
            places: Default::default(),
            moods: Default::default(),
            foryou: Default::default(),
            song_map: Default::default(),
            net: Default::default(),
            play_on: Default::default(),
            remote: Default::default(),
            link: Default::default(),
            receiving: Default::default(),
            downloading: Default::default(),
            phones: Default::default(),
            tray: Default::default(),
            connlib: Default::default(),
            media: Default::default(),
            auto: Default::default(),
            device_eq: Default::default(),
            dsp_score: Default::default(),
            audio: Default::default(),
            dsp: crate::dspwin::Dsp::new(),
            addons: Default::default(),
            scene: Default::default(),
            transition: None,
            updates: Default::default(),
            libdata: Default::default(),
            scrobble: Default::default(),
            discord: Default::default(),
            eq_button: None,
            layout_ui: Default::default(),
            log_win: None,
            video_win: None,
            video_failed: None,
            diag_copied: None,
            about_buttons: Vec::new(),
            delete_job: None,
            delete_last: None,
            hidden: Default::default(),
            hidden_songs: vec![],
            hidden_rects: vec![],
            full_screen: None,
            fs_buttons: Default::default(),
            mini: Default::default(),
            queue_page: None,
            queue_gen: 0,
            play_here: None,
            rail: Default::default(),
            pl_covers: Default::default(),
            ethical: Default::default(),
            skinhead: Default::default(),
            now_panel: Default::default(),
            phone: Default::default(),
            phone_info: Default::default(),
            folder_browser: None,
            seed: seed_now(),
            state,
            state_dirty: false,
            state_saved: Instant::now(),
            scanner,
        };
        p.file_themes = realhires::themes::load_folder(&p.custom_themes, None);
        p.reload_tabs(); // 2.3: the tabs folder
        if !quality_first {
            p.page = p.start_page(); // 2.5: Library, the page open last or a chosen entry (the layout)
        }
        p.load_moods(); // 2.4: the moods analysed before
        p.init_audio(); // 2.5: ReplayGain, resampling, the output format and dither
        p.apply_dsp(); // 2.5: the DSP chain (dspwin.rs)
        p.covers.library_changed(&p.lib.albums);
        p.fill_choices();
        p.reload_hidden(); // 2.6 (1ab): the songs taken out with Remove from Library
        p.engine.set_device(&p.scanner.cfg.output_device.clone());
        p.update_library();
        p.check_after_update = p.scanner.cfg.scan_library_on_start && p.lib_rx.is_some();
        // the song of last time, paused where it was
        let last = p.state.last_path.clone();
        if !last.is_empty() && p.lib.by_path.contains_key(&last) && std::path::Path::new(&last).is_file() {
            let pos = p.state.last_position;
            p.queue_its_album(&last);
            let song = song_of(p.lib.track(&last));
            let token = p.engine.cue(&last, pos, song);
            p.now = Some(NowPlaying { token, path: last, active: true });
            p.update_next();
        }
        p
    }

    // ------------------------------------------------------------ library ---

    /// Whether a library update is running (for tests in other modules).
    #[cfg(test)]
    pub(crate) fn library_updating(&self) -> bool {
        self.lib_rx.is_some()
    }

    /// Whether the library is being read again (2.6, 1o: a renamed album's page waits for it).
    pub(crate) fn reading_library(&self) -> bool {
        self.lib_rx.is_some()
    }

    /// Read the tags of new and changed files in the library folders.
    pub fn update_library(&mut self) {
        if self.connlib.is_connected() {
            return; // 2.16: another computer's library is in use; Disconnect reads this one's again
        }
        if self.lib_rx.is_some() {
            self.lib_again = true;
            return;
        }
        let cfg = self.scanner.cfg.clone();
        if cfg.library_folders.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.lib_stop = stop.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("library-update".into())
            .spawn(move || {
                realhires::background_thread(); // issue #13 item 9: below the screen on a phone
                let found = musiclib::library_files(&cfg);
                let _ = tx.send(LibMsg::Progress(0, found.files.len()));
                let mut lib = match Library::open(None) {
                    Ok(lib) => lib,
                    Err(e) => {
                        let _ = tx.send(LibMsg::Failed(e.to_string())); // 2.38.1: the songs shown stay
                        ctx.request_repaint();
                        return;
                    }
                };
                let jobs = realhires::effective_jobs(cfg.jobs).min(8);
                let mut last = Instant::now();
                let tracks = lib.refresh(
                    &found,
                    jobs,
                    &mut |done, total| {
                        if last.elapsed() > Duration::from_millis(200) || done == total {
                            last = Instant::now();
                            let _ = tx.send(LibMsg::Progress(done, total));
                            ctx.request_repaint();
                        }
                    },
                    Some(&stop),
                );
                let _ = tx.send(LibMsg::Done(tracks));
                ctx.request_repaint();
            })
            .expect("library thread");
        self.lib_rx = Some(rx);
        self.lib_progress = Some((0, 0));
    }

    /// The library grouped again from the songs it holds (2.6, 1ae: the artist names that are
    /// never split changed): artists, albums and every page's lists follow.
    pub fn regroup_library(&mut self) {
        let tracks = self.with_wiki_genres(self.lib.tracks.clone());
        self.regroup_with(tracks);
    }

    /// ... from these songs.
    pub(crate) fn regroup_with(&mut self, tracks: Vec<Track>) {
        self.lib = LibView::new(tracks).keeping(&mut self.lib).hiding(&self.state.hidden_albums);
        self.covers.library_changed(&self.lib.albums);
        if let Some(q) = self.queue.as_mut() {
            q.set_library(self.lib.songs.clone());
        }
    }

    fn poll_library(&mut self) {
        let Some(rx) = &self.lib_rx else { return };
        let mut done = None;
        let mut failed = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                LibMsg::Progress(d, t) => self.lib_progress = Some((d, t)),
                LibMsg::Done(tracks) => done = Some(tracks),
                LibMsg::Failed(why) => failed = Some(why),
            }
        }
        if let Some(why) = failed {
            // 2.38.1: the library stays as it is shown (it was replaced by an empty one)
            self.lib_rx = None;
            self.lib_progress = None;
            self.lib_again = false;
            realhires::applog::warning("library", &format!("The library's index could not be opened: {why}"));
            self.show_note(tr!("The library could not be updated: {why}", why = why).to_string(), String::new());
            return;
        }
        if let Some(tracks) = done {
            self.lib_rx = None;
            self.lib_progress = None;
            if self.connlib.is_connected() {
                return; // 2.16: read before another computer's library was taken into use
            }
            // 2.30 (issue #13 1bi): new or changed songs, which "Check new songs automatically"
            // checks after every update (it used to check only after the one at start)
            let fresh = !self.lib.tracks.is_empty()
                && tracks.iter().any(|t| self.lib.track(&t.path).is_none_or(|o| o.size != t.size || o.mtime_ns != t.mtime_ns));
            if fresh && self.scanner.cfg.scan_library_on_start && !self.check_after_update {
                self.check_again = true;
            }
            self.scanner.load_fakes(); // 2.50.4: the badges, for the files as they are now
            // 2.6.1: the quality check's results (and the lyrics window) take the names edited here
            self.scanner.library_tags(&tracks);
            let mut read = LibView::new(self.with_wiki_genres(tracks));
            self.hidden_albums_follow(&read); // 2.42
            if self.same_names_follow(&read) {
                read = LibView::new(read.tracks); // 2.62: grouped again with the albums' new keys
            }
            self.lib = read.keeping(&mut self.lib).hiding(&self.state.hidden_albums);
            self.follow_album_page();
            // covers stay unless an album's songs changed; then the grid covers not on disk yet
            self.covers.library_changed(&self.lib.albums);
            self.covers.prefetch(&self.lib.albums);
            if let Some(q) = self.queue.as_mut() {
                q.set_library(self.lib.songs.clone());
            }
            if std::mem::take(&mut self.lib_again) {
                // read the files changed while that update ran; the check waits for this one
                self.update_library();
                return;
            }
            // 2.8 (item 13): data kept in the library folders (from another computer?).  2.30
            // (issue #13 1bs): the analyses wait for it, so that the Quality Check results, moods
            // and loudness another computer measured are taken in first and not redone here
            if self.libdata_check() {
                self.libdata.analyses_wait = true;
            } else {
                self.after_library_update();
            }
        }
    }

    /// The library was read again (and another computer's analysis taken in): the Quality
    /// Check of new songs, their moods, loudness, MusicBrainz look-ups and (2.33) the artists'
    /// photos and the albums' and artists' descriptions, in the background.
    pub(crate) fn after_library_update(&mut self) {
        self.libdata.analyses_wait = false;
        if self.lib_rx.is_some() {
            return; // another update runs; these follow it
        }
        if std::mem::take(&mut self.check_after_update) && !self.scanner.scanning {
            let page = self.page.clone();
            self.check_library();
            self.scanner.quiet_scan = true;
            self.page = page;
        } else if self.check_again {
            // a scan, listing or Refresh running now: tried again after the next update
            let folders = self.scanner.cfg.library_folders.clone();
            self.check_again = !self.scanner.check_library_again(&folders);
        }
        self.analyse_moods(false); // 2.4: the new and changed songs' moods, in the background
        self.measure_loudness(false); // 2.5: while ReplayGain is on, songs without its tags
        self.lookup_library(false);
        self.webinfo_background(); // 2.33: artist photos and album information, in the background
    }

    /// 2.28 (the user's ask: Rename Album… left the album menu, since Album Properties renames
    /// the album too): a window saved these songs while their album's page is open, so the
    /// page follows their album to its new name once the library has read them again.
    pub(crate) fn remember_album_page(&mut self, paths: &[String]) {
        if let Page::Album(k) = &self.page {
            if paths.iter().any(|p| self.lib.album_of(p).is_some_and(|a| a.key == *k)) {
                self.album_follow = Some((k.clone(), paths.to_vec()));
            }
        }
    }

    /// The library was read again: an album page `remember_album_page()` noted whose album
    /// is gone (renamed, or merged into another) moves to the album its songs are in now.
    fn follow_album_page(&mut self) {
        let Some((key, paths)) = self.album_follow.take() else { return };
        if self.page != Page::Album(key.clone()) {
            return;
        }
        if self.lib.album_index.contains_key(&key) {
            if self.lib_again {
                self.album_follow = Some((key, paths)); // the files saved may be read next time
            }
            return;
        }
        if let Some(a) = paths.iter().find_map(|p| self.lib.album_of(p)) {
            self.page = Page::Album(a.key.clone());
        }
    }

    // ------------------------------------------------- MusicBrainz (2.1) ---

    /// Open the MusicBrainz window for every song of an album.
    pub fn musicbrainz_album(&mut self, album: &Album) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let n = album.tracks.len();
        let count = count(n, n_!("1 song"), n_!("{n} songs"));
        let sub = [tr_name(&album.artist), count.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let paths = album.tracks.iter().map(|t| t.path.clone()).collect();
        self.open_musicbrainz(paths, true, album.title.clone(), sub);
    }

    pub fn open_musicbrainz(&mut self, paths: Vec<String>, album: bool, heading: String, subheading: String) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let paths: Vec<String> = paths.into_iter().filter(|p| std::path::Path::new(p).is_file()).collect();
        if self.mb_win.is_some() || paths.is_empty() {
            return;
        }
        let cfg = self.scanner.cfg.clone();
        self.mb_win = Some(crate::mbwin::MbWindow::new(&self.ctx, &cfg, paths, album, heading, subheading));
    }

    pub fn musicbrainz_busy(&self) -> bool {
        self.mb_rx.is_some()
    }

    /// Look the library's songs that miss information up on MusicBrainz in a
    /// thread: after each library update when `musicbrainz_auto` is on, or by
    /// hand (`force`, Settings → Library).  False when it did not start.
    pub fn lookup_library(&mut self, force: bool) -> bool {
        let cfg = self.scanner.cfg.clone();
        // (Android 1.3.0: by itself only when the internet may be used, `netpolicy.rs`)
        if self.mb_rx.is_some() || self.lib.tracks.is_empty() || (!force && (!cfg.musicbrainz_auto || !crate::netpolicy::allowed(&cfg))) {
            return false;
        }
        use realhires::musicbrainz as mb;
        self.mb_forced = force;
        let known: HashMap<String, (Vec<(String, String)>, f64)> =
            self.lib.tracks.iter().map(|t| (t.path.clone(), (mb::index_tags(t), t.duration))).collect();
        let paths: Vec<String> = self.lib.tracks.iter().map(|t| t.path.clone()).collect();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.mb_stop = stop.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new().name("musicbrainz-auto".into()).spawn(move || {
            let out = match mb::LookupLog::open(None) {
                Err(e) => Some(vec![mb::AutoOutcome { status: mb::FAILED.into(), message: e.to_string(), ..Default::default() }]),
                Ok(log) => {
                    let mut client = mb::MusicBrainzClient::new(&cfg.musicbrainz_server).with_stop(stop);
                    let p = tx.clone();
                    let c = ctx.clone();
                    match mb::run_auto(&mut client, &paths, Some(&cfg), &log, &|path| known.get(path).cloned(), move |i, n| {
                        let _ = p.send(MbMsg::Progress(i, n));
                        c.request_repaint();
                    }) {
                        Ok(o) => Some(o),
                        Err(mb::MbError::Stopped) => None,
                        Err(mb::MbError::Failed(m)) => {
                            Some(vec![mb::AutoOutcome { status: mb::FAILED.into(), message: m, ..Default::default() }])
                        }
                    }
                }
            };
            let _ = tx.send(MbMsg::Done(out));
            ctx.request_repaint();
        });
        self.mb_rx = Some(rx);
        self.mb_progress = Some((0, 0));
        self.mb_summary.clear();
        true
    }

    fn poll_musicbrainz(&mut self) {
        let Some(rx) = &self.mb_rx else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                MbMsg::Progress(i, n) => self.mb_progress = Some((i, n)),
                MbMsg::Done(o) => done = Some(o),
            }
        }
        let Some(out) = done else { return };
        self.mb_rx = None;
        self.mb_progress = None;
        let Some(out) = out else {
            self.mb_summary.clear();
            return;
        };
        // after an automatic run that asked nothing the status stays quiet; a run by hand always answers
        let quiet = out.is_empty() && !self.mb_forced;
        self.mb_summary = if quiet { String::new() } else { realhires::musicbrainz::auto_summary(&out) };
        let filled = out.iter().any(|o| o.status == realhires::musicbrainz::FILLED);
        self.mb_last = Some(out);
        if filled {
            self.update_library();
        }
    }

    /// The sidebar's status line: the library update, else the MusicBrainz lookup.
    pub fn status_line(&self) -> Option<String> {
        if let Some(s) = self.library_status() {
            return Some(s);
        }
        match self.mb_progress {
            Some((i, n)) if i < n => {
                Some(tr!("Getting song information from MusicBrainz: {i} of {n} albums", i = realhires::stats::thousands(i as i64 + 1), n = realhires::stats::thousands(n as i64)))
            }
            Some(_) => None,
            None if !self.mb_summary.is_empty() => Some(tr_text(&self.mb_summary)),
            // 2.4: the mood analysis's progress, the least important text
            None => self.mood_status_line().or_else(|| self.loudness_status_line()), // 2.5: the loudness job's too
        }
    }

    pub fn library_status(&self) -> Option<String> {
        let (done, total) = self.lib_progress?;
        Some(if total == 0 {
            tr!("Updating the library: looking for songs…").into()
        } else {
            tr!("Updating the library: {done} of {total} songs", done = done, total = total)
        })
    }

    // ---------------------------------------------------------- playback ---

    fn make_queue(&mut self, list: Vec<String>, start: Option<&str>, name: &str) {
        let list_first = list.first().cloned().unwrap_or_default();
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut q = PlayQueue::new(self.lib.songs.clone(), list, &self.state.shuffle, &self.state.repeat, self.seed);
        q.disliked = self.state.disliked.iter().cloned().collect();
        // 2.6 (1ar): shuffle's options, the moods as shown, and the songs played last
        q.keep = realhires::playqueue::clean_keep(&self.state.shuffle_keep);
        q.gap = self.state.shuffle_gap;
        q.moods = self.queue_moods();
        q.recent = match self.queue.take() {
            Some(old) => old.recent,
            None => self.recent_from_history(), // 2.39: what was played before the app started
        };
        q.known_genres = Some(self.lib.known_genres.clone());
        q.set_left_out(self.songs_left_out()); // issue #13 item 35
        if self.state.shuffle != "off" {
            q.taste = Some(self.weigher(start.map(|p| (p, realhires::taste::CHOSEN)))); // 2.39
        }
        self.queue = Some(q);
        self.queue_gen += 1;
        self.queue_name = name.to_string();
        self.queue_page = self.queue_source(name, &list_first);
    }

    /// The queue of a song that was paused earlier: it goes on with the song's album, as after
    /// playing it from there.
    pub(crate) fn queue_its_album(&mut self, path: &str) {
        let (list, name) = match self.lib.album_of(path) {
            Some(a) => (a.tracks.iter().map(|t| t.path.clone()).collect(), a.title.clone()),
            None => (vec![path.to_string()], "Songs".to_string()),
        };
        self.make_queue(list, Some(path), &name);
        if let Some(q) = self.queue.as_mut() {
            q.start(path);
        }
    }

    /// Play `list` (paths) from `start` (None: from the first song, or a random
    /// one when shuffle is on); `name` is shown as "Playing from …".
    pub fn play_list(&mut self, list: Vec<String>, start: Option<&str>, name: &str) {
        // songs whose files are gone (in a playlist) are skipped
        // (2.13: and songs of other computers seen on the Network page)
        let list: Vec<String> = list.into_iter().filter(|p| self.lib.has(p)).collect();
        if list.is_empty() {
            return;
        }
        self.make_queue(list.clone(), start, name);
        let first = match start {
            Some(p) => p.to_string(),
            // 2.39: drawn as the songs after it are, never a disliked one unless all are
            None if self.state.shuffle != "off" => self.queue.as_mut().unwrap().pick_first(&list).unwrap_or_else(|| list[0].clone()),
            None => list[0].clone(),
        };
        let path = self.queue.as_mut().unwrap().start(&first);
        self.fail_streak = 0;
        self.play_path(&path);
    }

    /// 2.54: a queue of this song alone, which does not play yet.
    pub(crate) fn start_queue(&mut self, path: &str) {
        self.make_queue(vec![path.to_string()], Some(path), "Queue");
        if let Some(q) = self.queue.as_mut() {
            q.start(path);
        }
    }

    /// The Play button of a page (2.6, 1at): the list in its order from its first song, with
    /// shuffle turned off (the shuffle button of the bar shows it); the page's Shuffle still
    /// shuffles.
    pub fn play_in_order(&mut self, list: Vec<String>, name: &str) {
        if self.state.shuffle != "off" {
            self.state.shuffle = "off".into();
            self.state_dirty = true;
        }
        let first = list.iter().find(|p| self.lib.has(p)).cloned();
        if let Some(first) = first {
            self.play_list(list, Some(&first), name);
        }
    }

    /// The Shuffle button of a page: shuffle on (songs of the list) and play.
    /// A page's Shuffle: always "Songs in this list", replacing any mode chosen before (2.6, 1x).
    pub fn shuffle_list(&mut self, list: Vec<String>, name: &str) {
        if self.state.shuffle != "songs" {
            self.state.shuffle = "songs".into();
            self.state_dirty = true;
        }
        self.play_list(list, None, name);
    }

    /// Says `text` on the LCD for a few seconds, whatever plays; `entry` is its log entry's time.
    pub(crate) fn show_note(&mut self, text: String, entry: String) {
        self.lcd_note = Some((text, Instant::now() + Duration::from_secs(8), entry));
        self.ctx.request_repaint_after(Duration::from_secs(8));
    }

    pub(crate) fn play_path(&mut self, path: &str) {
        self.play_path_at(path, 0.0, false);
    }

    /// `play_path()` from second `at`; `paused`: it waits there.
    pub(crate) fn play_path_at(&mut self, path: &str, at: f64, paused: bool) {
        realhires::applog::debug("playback", &format!("Playing {path} (from \"{}\").", self.queue_name));
        // 2.54: another song has its cover's place (2.57: the video of this one begins again)
        if self.video_win.as_ref().is_some_and(|w| w.path != path) {
            if self.engine.is_silent() {
                self.engine.stop(); // (it need not be heard again for a moment)
            }
            self.close_video();
        }
        self.video_song_goes_on();
        if let Some(q) = self.queue.as_mut() {
            q.played(path); // 2.6 (1ar): No repeats within N songs
        }
        let song = song_of(self.lib.track(path));
        self.engine.tell_track(self.lib.track(path).cloned()); // 2.13: a network player shows them
        let token = if paused { self.engine.cue(path, at, song) } else { self.engine.play(path, at, song) };
        self.now = Some(NowPlaying { token, path: path.to_string(), active: true });
        self.message = None;
        self.update_next();
        // 2.13 (item 10): a song of another computer is not the song to come back to
        if !realhires::upnp::is_network_path(path) {
            self.state.last_path = path.to_string();
            self.state.last_position = at;
            self.state_dirty = true;
        }
    }

    /// Play Next (`first`) / Add to Queue (2.1): the songs come after the current one (Play
    /// Next before songs queued earlier, Add to Queue after them); with nothing playing they
    /// start playing.
    pub fn queue_songs(&mut self, paths: &[String], first: bool) {
        let paths: Vec<String> = paths.iter().filter(|p| self.lib.track(p).is_some()).cloned().collect();
        if paths.is_empty() {
            return;
        }
        let playing = self.now.as_ref().is_some_and(|n| n.active);
        match self.queue.as_mut() {
            Some(q) if playing && q.current().is_some() => {
                if first {
                    q.play_next(&paths);
                } else {
                    q.add_to_queue(&paths);
                }
                self.update_next();
            }
            _ => self.play_list(paths, None, "Queue"),
        }
    }

    /// Tell the engine which song follows gaplessly.
    pub fn update_next(&mut self) {
        if self.engine.on_computer() {
            // 2.53: a paired computer gets the songs that follow, so it goes on by itself
            let stops = self.sleep == Some(SleepTimer::EndOfSong) || self.stage_holds();
            if let Some(token) = self.now.as_ref().filter(|n| n.active).map(|n| n.token) {
                self.engine.set_following(token, if stops { vec![] } else { self.following() });
            }
            return;
        }
        let Some(q) = self.queue.as_ref() else {
            self.engine.set_next(None);
            return;
        };
        // 2.30 (item 30): the sleep timer stops the playback at the end of this song
        // (and an add-on's stage shows the song's result there, `addonstage.rs`)
        // (2.57: or its music video, which is heard, goes on to its own end, `videosound.rs`)
        if self.sleep == Some(SleepTimer::EndOfSong) || self.stage_holds() || self.video_holds() {
            self.engine.set_next(None);
            return;
        }
        // what the queue plays when the current song ends by itself, asked of a copy (as the
        // Python app does), so repeat, the album rules and queued songs all count
        let next = q.clone().next(true);
        match next {
            Some(p) => {
                let song = song_of(self.lib.track(&p));
                let blend = self.blend(&p); // 2.42: the setting Crossfade
                let plays = self.now.as_ref().is_some_and(|n| n.active);
                self.save_mobile_data();
                self.link.load_next(plays.then_some(&p)); // Android 1.9.2: ahead of the music
                self.engine.set_next_blended(Some((&p, song)), blend);
            }
            None => {
                self.link.load_next(None);
                self.engine.set_next(None);
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        if let Some(going) = self.video_apart() {
            return going; // 2.57: its video is heard while the song waits on another device
        }
        self.now.as_ref().is_some_and(|n| n.active) && !self.engine.is_paused()
    }

    pub fn toggle_play(&mut self) {
        if self.video_apart_toggled() {
            return; // 2.57
        }
        if self.now.is_none() && self.play_paused_there() {
            return; // Android 1.13: the song paused in the library that was left by itself
        }
        match &self.now {
            None => {
                let list = self.page_songs();
                let name = self.page.title().to_string();
                self.play_list(list, None, &name);
            }
            Some(n) if !n.active => {
                let p = n.path.clone();
                self.play_path(&p);
            }
            Some(_) => {
                if self.engine.is_paused() {
                    self.engine.resume();
                } else {
                    self.engine.pause();
                    self.remember_position();
                }
            }
        }
    }

    pub fn next(&mut self) {
        let n = self.queue.as_mut().and_then(|q| q.next(false));
        match n {
            Some(p) => self.play_path(&p),
            None => self.stop_at_end(),
        }
    }

    pub fn previous(&mut self) {
        if self.engine.position().unwrap_or(0.0) > 3.0 {
            self.engine.seek(0.0);
            return;
        }
        match self.queue.as_mut().and_then(|q| q.previous()) {
            Some(p) => self.play_path(&p),
            None => self.engine.seek(0.0),
        }
    }

    /// APK 1.2: the song before this one, however far this one has played (the phone's
    /// picture swiped to the right shows that song's picture); the start of this one when
    /// there is none.
    pub(crate) fn previous_song_now(&mut self) {
        match self.queue.as_mut().and_then(|q| q.previous()) {
            Some(p) => self.play_path(&p),
            None => self.engine.seek(0.0),
        }
    }

    pub(crate) fn stop_at_end(&mut self) {
        self.engine.stop();
        if let Some(n) = self.now.as_mut() {
            n.active = false;
        }
        self.state.last_position = 0.0;
        self.state_dirty = true;
    }

    /// 2.30 (issue #13 item 30): sets the sleep timer (None: off).  At the end of the song,
    /// nothing follows that song, gaplessly or not.
    pub fn set_sleep(&mut self, timer: Option<SleepTimer>) {
        self.sleep = timer;
        self.update_next();
    }

    /// 2.30 (item 30): the time is up: the playback pauses, so it can go on where it stopped.
    fn poll_sleep(&mut self) {
        let Some(SleepTimer::At(t)) = self.sleep else { return };
        if Instant::now() < t {
            return;
        }
        self.sleep = None;
        if self.is_playing() {
            self.engine.pause();
            self.remember_position();
        }
    }

    /// 2.30 (item 30): what the sleep timer will do, as its button's tip and its menu say it.
    pub fn sleep_text(&self) -> Option<String> {
        match self.sleep? {
            SleepTimer::EndOfSong => Some(tr!("Playback stops at the end of this song.").to_string()),
            SleepTimer::At(t) => {
                let secs = t.saturating_duration_since(Instant::now()).as_secs();
                let minutes = secs.div_ceil(60);
                Some(match minutes {
                    0 | 1 => tr!("Playback pauses in less than a minute.").to_string(),
                    m if m < 60 => tr!("Playback pauses in {minutes} minutes.", minutes = m),
                    m => tr!("Playback pauses in {hours} h {minutes} min.", hours = m / 60, minutes = m % 60),
                })
            }
        }
    }

    /// 2.30 (item 30): the sleep timer's menu (its button beside Repeat, in the playback bar
    /// and the full-screen player, so in every theme and layout).
    pub(crate) fn sleep_menu(&mut self, ui: &mut Ui) {
        // (on a phone the rows of its other menus, APK 1.2)
        use crate::popmenu::{choice, heading, item, note, sep};
        let phone = crate::phone::is_phone(ui.ctx());
        heading(ui, tr!("Sleep timer"));
        match self.sleep_text() {
            Some(t) if phone => note(ui, &t),
            None if phone => note(ui, tr!("Stop the music after a while.")),
            Some(t) => {
                ui.label(t);
            }
            None => {
                ui.label(tr!("Stop the music after a while."));
            }
        };
        sep(ui);
        for m in SLEEP_MINUTES {
            let label = match m {
                15 => tr!("Pause in 15 minutes"),
                30 => tr!("Pause in 30 minutes"),
                45 => tr!("Pause in 45 minutes"),
                60 => tr!("Pause in 1 hour"),
                90 => tr!("Pause in 1 hour 30 minutes"),
                _ => tr!("Pause in 2 hours"),
            };
            if item(ui, Icon::Clock, label, true) {
                self.set_sleep(Some(SleepTimer::At(Instant::now() + Duration::from_secs(m * 60))));
                ui.close();
            }
        }
        let margin = if phone { egui::Margin { left: 12, right: 12, top: 6, bottom: 6 } } else { egui::Margin::ZERO };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| ui.horizontal(|ui| {
            ui.label(tr!("Pause in"));
            ui.add(egui::DragValue::new(&mut self.sleep_minutes).range(1..=720).speed(1.0));
            ui.label(tr!("minutes"));
            if ui.button(tr!("Start")).clicked() {
                let m = self.sleep_minutes.clamp(1, 720);
                self.set_sleep(Some(SleepTimer::At(Instant::now() + Duration::from_secs(m * 60))));
                ui.close();
            }
        }));
        let playing = self.now.as_ref().is_some_and(|n| n.active);
        let at_end = self.sleep == Some(SleepTimer::EndOfSong);
        let end = if phone {
            choice(ui, Icon::Note, tr!("At the end of this song"), at_end, playing)
        } else {
            let end = ui.add_enabled(playing, egui::Button::selectable(at_end, tr!("At the end of this song")));
            end.on_disabled_hover_text(tr!("Nothing is playing.")).clicked()
        };
        if end {
            self.set_sleep(Some(SleepTimer::EndOfSong));
            ui.close();
        }
        if self.sleep.is_some() {
            sep(ui);
            if item(ui, Icon::Close, tr!("Turn the sleep timer off"), true) {
                self.set_sleep(None);
                ui.close();
            }
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.now.as_ref().is_some_and(|n| !n.active) {
            let p = self.now.as_ref().unwrap().path.clone();
            self.play_path(&p);
        }
        self.video_song_goes_on(); // 2.57
        self.engine.seek(seconds);
    }

    pub fn set_shuffle(&mut self, mode: &str) {
        self.state.shuffle = mode.to_string();
        // 2.39: it goes on from the song playing
        let from = self.queue.as_ref().and_then(|q| q.current()).map(str::to_string);
        let taste = (mode != "off" && from.is_some()).then(|| self.weigher(from.as_deref().map(|p| (p, realhires::taste::CHOSEN))));
        if let Some(q) = self.queue.as_mut() {
            q.taste = taste;
            q.known_genres = Some(self.lib.known_genres.clone());
            q.set_shuffle(mode);
        }
        self.update_next();
        self.state_dirty = true;
    }

    /// 2.6 (1ar): shuffle keeps to the mood, genre, artist or era (`option`) of the song it
    /// starts from, or not; the songs to come follow at once.
    pub fn set_shuffle_keep(&mut self, option: &str, on: bool) {
        let mut keep = self.state.shuffle_keep.clone();
        keep.retain(|k| k != option);
        if on {
            keep.push(option.to_string());
        }
        self.state.shuffle_keep = realhires::playqueue::clean_keep(&keep);
        self.shuffle_options_changed();
    }

    /// 2.23 (issue #13 item 25): the moods (as shown) of the song shuffle goes on from, the
    /// queue's current one, when it has two or more: the shuffle menu offers each of them alone
    /// (with one mood, the Mood option of Settings → Playback is the choice, as before).
    pub fn shuffle_mood_choices(&self) -> Vec<String> {
        let Some(path) = self.queue.as_ref().and_then(|q| q.current()) else { return vec![] };
        let moods: Vec<String> = self.moods.map.get(path).map(|m| m.moods().map(str::to_string).collect()).unwrap_or_default();
        if moods.len() >= 2 {
            moods
        } else {
            vec![]
        }
    }

    /// 2.23 (item 25): the one mood shuffle keeps to, if one was picked.
    pub fn shuffle_mood_only(&self) -> Option<&str> {
        self.queue.as_ref().and_then(|q| q.mood_only.as_deref())
    }

    /// 2.23 (item 25): keep shuffle to `mood` alone (None: as the Mood option says); the songs
    /// to come follow at once.  It belongs to the queue: a new list played starts without it,
    /// and so does turning shuffle off.
    pub fn set_shuffle_mood(&mut self, mood: Option<&str>) {
        let moods = mood.is_some().then(|| self.queue_moods());
        if let Some(q) = self.queue.as_mut() {
            if let Some(m) = moods {
                q.moods = m;
            }
            q.set_mood_only(mood.map(str::to_string));
        }
        self.update_next();
    }

    /// 2.6 (1ar): No repeats within `n` songs (0: off).
    pub fn set_shuffle_gap(&mut self, n: usize) {
        self.state.shuffle_gap = realhires::playqueue::clean_gap(n as i64);
        self.shuffle_options_changed();
    }

    fn shuffle_options_changed(&mut self) {
        let (keep, gap) = (self.state.shuffle_keep.clone(), self.state.shuffle_gap);
        if let Some(q) = self.queue.as_mut() {
            q.set_keep(&keep, gap);
        }
        self.update_next();
        self.state_dirty = true;
    }

    /// The moods as shown, for shuffle's Mood option (2.6, 1ar; 2.6.1, 1bd: every mood of a song).
    pub(crate) fn queue_moods(&self) -> HashMap<String, Vec<String>> {
        self.moods.map.iter().filter(|(_, m)| !m.mood.is_empty()).map(|(p, m)| (p.clone(), m.moods().map(str::to_string).collect())).collect()
    }

    pub fn set_repeat(&mut self, mode: &str) {
        self.state.repeat = mode.to_string();
        if let Some(q) = self.queue.as_mut() {
            q.set_repeat(mode);
        }
        self.update_next();
        self.state_dirty = true;
    }

    pub fn toggle_like(&mut self, path: &str) {
        if self.foreign(path) {
            return; // 2.13 (item 10): a song of another computer is not this library's
        }
        let liked = self.state.is_liked(path);
        self.state.set_liked(path, !liked);
        self.likes_gen += 1;
        self.save_state();
        self.shuffle_adapts((!liked).then_some((path, 1.0)));
    }

    pub fn set_volume(&mut self, v: f64) {
        if let Some(r) = self.engine.remote().filter(|r| r.is_computer()) {
            r.set_volume_there(v.clamp(0.0, 1.0)); // 2.53: the volume of the computer that plays
            return;
        }
        if self.scanner.cfg.bit_perfect {
            return; // the volume is not used then: it is set on the amplifier or DAC
        }
        self.state.volume = v.clamp(0.0, 1.0);
        phone_volume(&mut self.state);
        self.engine.set_gain(engine_gain(&self.state, false));
        self.state_dirty = true;
    }

    pub fn toggle_mute(&mut self) {
        if let Some(r) = self.engine.remote().filter(|r| r.is_computer()) {
            // 2.53: the computer that plays, back to the volume it had
            match r.volume() {
                Some((v, false)) if v > 0.0 => {
                    self.play_on.before_mute = v;
                    r.set_volume_there(0.0);
                }
                Some((_, false)) => r.set_volume_there(if self.play_on.before_mute > 0.0 { self.play_on.before_mute } else { 0.5 }),
                _ => {}
            }
            return;
        }
        self.state.muted = !self.state.muted;
        self.engine.set_gain(engine_gain(&self.state, self.scanner.cfg.bit_perfect));
        self.state_dirty = true;
    }

    pub fn set_eq(&mut self) {
        self.engine.set_eq(&self.state.eq);
        self.state_dirty = true;
    }

    pub(crate) fn remember_position(&mut self) {
        if let (Some(n), Some(pos)) = (&self.now, self.engine.position()) {
            if realhires::upnp::is_network_path(&n.path) {
                return;
            }
            self.state.last_path = n.path.clone();
            self.state.last_position = if n.active { pos } else { 0.0 };
            self.state_dirty = true;
        }
    }

    pub fn save_state(&mut self) {
        self.remember_position();
        // 2.16: while another computer's library is in use, this computer's own likes,
        // dislikes and playlists are kept, and the changes go to the other computer
        if let Err(e) = realhires::profiles::save_state(&self.state_to_save()) {
            eprintln!("Real-Hi-Res: cannot save the player state: {e}");
            realhires::applog::warning("files", &format!("The playlists, likes and layout could not be saved: {e}"));
        }
        if self.connlib.is_connected() {
            self.connlib_changed();
        } else {
            self.libdata.dirty = true; // 2.8 (item 13): the library folders' own data follow
        }
        self.state_dirty = false;
        self.state_saved = Instant::now();
    }

    fn poll_engine(&mut self) {
        self.poll_sleep();
        // 2.6 (1e): the songs' own equalizers, whenever they (or the presets) changed
        self.sync_song_eq();
        // 2.5: a ReplayGain change of the song playing, worked out in the engine's thread
        self.engine.poll();
        // bit-perfect playback may also be switched in the Quality check page's Settings window
        if self.engine.bit_perfect() != self.scanner.cfg.bit_perfect {
            let on = self.scanner.cfg.bit_perfect;
            self.engine.set_gain(engine_gain(&self.state, on));
            self.engine.set_bit_perfect(on);
            self.update_next();
        }
        for ev in self.engine.take_events() {
            match ev {
                Event::Started { token, path } => {
                    if self.now.as_ref().is_some_and(|n| n.token == token) {
                        continue;
                    }
                    if self.went_over(token) {
                        continue; // 2.42: a transition to another song
                    }
                    if self.engine.on_computer() {
                        self.followed_there(token, path); // 2.53
                        continue;
                    }
                    // a song that followed gaplessly (or that the song before faded into)
                    let want = self.queue.as_mut().and_then(|q| q.next(true));
                    if want.as_deref() == Some(path.as_str()) {
                        self.now = Some(NowPlaying { token, path: path.clone(), active: true });
                        self.fail_streak = 0;
                        if !realhires::upnp::is_network_path(&path) {
                            self.state.last_path = path;
                            self.state_dirty = true;
                        }
                        self.update_next();
                    } else if let Some(p) = want {
                        self.play_path(&p);
                    } else {
                        self.stop_at_end();
                    }
                }
                Event::Ended { token, path, chained, end } => {
                    if !self.now.as_ref().is_some_and(|n| n.token == token) {
                        continue;
                    }
                    self.tell_cut(&path, &end);
                    if chained {
                        continue;
                    }
                    self.fail_streak = 0;
                    if self.sleep == Some(SleepTimer::EndOfSong) {
                        self.sleep = None; // 2.30 (item 30): the sleep timer's end of the song
                        self.stop_at_end();
                        continue;
                    }
                    if self.stage_holds() {
                        self.stage_song_ended();
                        self.stop_at_end();
                        continue;
                    }
                    if self.video_holds() {
                        self.video_goes_on(); // 2.57: its music video is heard to its end
                        continue;
                    }
                    match self.queue.as_mut().and_then(|q| q.next(true)) {
                        Some(p) => self.play_path(&p),
                        None => self.stop_at_end(),
                    }
                }
                Event::Failed { token, message, entry, .. } => {
                    if !self.now.as_ref().is_some_and(|n| n.token == token) {
                        continue;
                    }
                    self.play_here_trouble(&message); // 2.53: the phone whose song it is hears it
                    self.fail_streak += 1;
                    let total = self.queue.as_ref().map(|q| q.order.len()).unwrap_or(1).max(1);
                    let go_on = self.fail_streak < total.min(50);
                    // 2.6 (1z): one sentence (`playerror`), translated when it is drawn; a click on it
                    // opens its log entry, which holds what FFmpeg said
                    self.message = Some((message, go_on.then(|| Instant::now() + Duration::from_secs(2))));
                    self.message_entry = entry;
                    if !go_on {
                        self.stop_at_end();
                    }
                }
                Event::TransitionFailed { token, message, entry } => self.transition_failed(token, message, entry),
                Event::OutputDevice { chosen, to, missing } => self.tell_device(&chosen, &to, missing),
                Event::OutputError(m) => {
                    self.message = Some((m, None));
                    self.message_entry.clear();
                    self.stop_at_end();
                }
            }
        }
        self.transition_tick();
        if let Some((_, Some(at))) = &self.message {
            if Instant::now() >= *at {
                self.message.as_mut().unwrap().1 = None;
                // a manual next, so "repeat song" does not loop over a file that fails
                match self.queue.as_mut().and_then(|q| q.next(false)) {
                    Some(p) => {
                        let keep = self.message.take();
                        self.play_path(&p);
                        // the failure stays visible until the next song plays
                        if self.engine.last_error.is_empty() {
                            let _ = keep;
                        }
                    }
                    None => self.stop_at_end(),
                }
            }
        }
    }

    /// 2.38.2: a song that ended before its end (a damaged or cut off file, a drive taken out,
    /// another computer that went away) says so on the LCD while the queue goes on, with what
    /// FFmpeg said in the log.
    fn tell_cut(&mut self, path: &str, end: &crate::audio::End) {
        use realhires::playerror as pe;
        let (length, lossy) = self.lib.track(path).map_or((0.0, false), |t| (t.duration, t.is_lossy));
        if !pe::cut_short(end.at, length, lossy, end.ok, &end.errors, end.effects) {
            return;
        }
        let sentence = if realhires::upnp::is_network_path(path) {
            pe::CUT_NETWORK_SENTENCE
        } else if std::fs::File::open(path).is_ok() {
            pe::CUT_SENTENCE
        } else {
            pe::CUT_GONE_SENTENCE
        };
        let said = end.errors.trim();
        let said = if said.is_empty() { String::new() } else { format!("\n{}\n{said}", pe::said(pe::DECODE)) };
        let text = format!("{path}: {sentence} It played up to {:.1} s of {length:.1} s.{said}", end.at);
        let entry = realhires::applog::log_entry(realhires::applog::WARNING, "playback", &text);
        self.show_note(sentence.to_string(), entry);
    }

    /// 2.50.2 (the user's report of 2026-12-24): the output device chosen in Settings isn't
    /// connected, so the sound goes to the system's default (`to`), or is there again: said on the
    /// LCD and in the log, because music that plays somewhere else looks like music that doesn't.
    fn tell_device(&mut self, chosen: &str, to: &str, missing: bool) {
        use realhires::applog::{log_entry, INFO, WARNING};
        // (the log is English)
        let entry = if missing {
            log_entry(WARNING, "playback", &format!("The output device chosen in Settings, {chosen}, isn't connected, so the sound goes to {to}."))
        } else {
            log_entry(INFO, "playback", &format!("The output device chosen in Settings, {chosen}, is connected again, so the sound goes to it."))
        };
        let note = if missing {
            tr!("{device} isn't connected, so {to} is used.", device = chosen, to = to)
        } else {
            tr!("The sound goes to {to} again.", to = to)
        };
        self.show_note(note, entry);
    }

    /// The songs of the page shown (for Play with nothing playing): those its search box
    /// keeps (2.6, 1ac).
    pub fn page_songs(&self) -> Vec<String> {
        let list = self.page_songs_all();
        self.page_songs_shown(list)
    }

    /// Every song of the page shown, whatever its search box holds.
    fn page_songs_all(&self) -> Vec<String> {
        // 2.28: the whole library without the audiobooks (the user's ask: kept out of shuffling)
        let all = || self.music_songs().iter().map(|t| t.path.clone()).collect::<Vec<_>>();
        match &self.page {
            Page::Album(key) => self
                .lib
                .album_index
                .get(key)
                .map(|i| self.lib.albums[*i].tracks.iter().map(|t| t.path.clone()).collect())
                .unwrap_or_default(),
            Page::Liked => self.liked_songs().iter().map(|t| t.path.clone()).collect(),
            // 2.28: without the audiobooks
            Page::AllSongs => self.sorted_songs(self.music_songs()).iter().map(|t| t.path.clone()).collect(),
            Page::Playlist(id) => self.playlist_songs(id),
            Page::Tab(name) => self
                .tab(name)
                .map(|t| realhires::smarttabs::tab_songs(t, &self.lib.tracks, &self.tab_context()))
                .unwrap_or_default(),
            Page::Group(kind, name) => self
                .lib
                .find_group(kind, name)
                .map(|i| self.lib.groups(kind)[i].tracks.iter().map(|t| t.path.clone()).collect())
                .unwrap_or_default(),
            Page::Disliked => self.lib.tracks.iter().filter(|t| self.state.is_disliked(&t.path)).map(|t| t.path.clone()).collect(),
            Page::Audiobooks => self.audiobook_songs(), // 2.28
            Page::Instrumental => self.instrumental_songs(),
            Page::Mood(kind, label) => self.mood_page_songs(kind, label), // 2.9: as the page shows them
            Page::ForYou => self.foryou_page_songs(None), // 2.5
            Page::Mix(id) => self.foryou_page_songs(Some(id)),
            _ => all(),
        }
    }

    pub fn liked_songs(&self) -> Vec<&Track> {
        self.lib.tracks.iter().filter(|t| self.state.is_liked(&t.path)).collect()
    }

    pub fn sorted_songs<'a>(&self, v: Vec<&'a Track>) -> Vec<&'a Track> {
        sort_tracks(v, Some(self.song_sort))
    }

    /// A song list of a page, sorted, made again only when the library, the sort or the
    /// likes changed: sorting thousands of songs every frame made scrolling lag.
    pub fn cached_list(
        &mut self,
        id: &str,
        sort: Option<(SongCol, bool)>,
        make: impl FnOnce(&Player) -> Vec<String>,
    ) -> Arc<Vec<String>> {
        let key = (self.lib.gen, sort, self.likes_gen, self.pins_gen, self.autolists.gen);
        if let Some((k, v)) = self.list_cache.get(id) {
            if *k == key {
                return v.clone();
            }
        }
        let v = Arc::new(make(self));
        if self.list_cache.len() > 64 {
            self.list_cache.clear();
        }
        self.list_cache.insert(id.to_string(), (key, v.clone()));
        v
    }

    /// Forget every sorted list (2.4: the moods changed, which the BPM and Mood columns
    /// and the tabs' mood rules use).
    pub fn forget_lists(&mut self) {
        self.list_cache.clear();
    }

    pub fn album_sort_for(&self) -> &str {
        &self.album_sort_for
    }

    /// Another album page is shown: in track order again.
    pub fn set_album_sort_for(&mut self, key: &str) {
        self.album_sort_for = key.to_string();
        self.album_sort = None;
    }

    /// The sort of a kind of song list: album pages have their own (track order at first).
    pub fn sort_of(&self, kind: &str) -> Option<(SongCol, bool)> {
        if kind == "album" {
            self.album_sort
        } else if kind == "songs" && matches!(self.page, Page::Mood(..)) {
            self.moods.sort // 2.9 (item 11): a mood's page has its own (the genre map's order at first)
        } else {
            Some(self.song_sort)
        }
    }

    pub fn set_sort(&mut self, kind: &str, col: SongCol) {
        let cur = self.sort_of(kind);
        let next = match cur {
            Some((c, rev)) if c == col => (col, !rev),
            _ => (col, false),
        };
        if kind == "album" {
            self.album_sort = Some(next);
        } else if kind == "songs" && matches!(self.page, Page::Mood(..)) {
            self.moods.sort = Some(next);
        } else {
            self.song_sort = next;
        }
    }

    /// The page of an artist (Artists, else Album Artists).  Each artist of a field such
    /// as "Mariah Carey, Michael Bublé" has a page of its own; a name that is not an
    /// artist of the library opens the first artist `split_artists()` gives.
    pub fn open_artist(&mut self, name: &str) {
        let mut names = vec![name.to_string()];
        names.extend(self.state.same_names_of(name)); // 2.62: all of their songs may be another's
        names.extend(musiclib::split_artists(name, &self.lib.known).into_iter().take(1));
        for n in &names {
            for kind in ["artists", "album_artists"] {
                if let Some(i) = self.lib.find_group(kind, n) {
                    let name = self.lib.groups(kind)[i].name.clone();
                    self.go(Page::Group(kind, name));
                    return;
                }
            }
        }
        self.go(Page::Artists);
    }

    /// The page of a genre named on the album page, in Now Playing's Details, in Playback
    /// info or in a song list (2.6, 1d), as the Genres page groups it; the Genres page when
    /// the library has no such genre.
    pub fn open_genre(&mut self, name: &str) {
        match self.lib.find_group("genres", name) {
            Some(i) => {
                let name = self.lib.genres[i].name.clone();
                self.go(Page::Group("genres", name));
            }
            None => self.go(Page::Genres),
        }
    }

    // --------------------------------------------- renaming and merging ---

    /// Rename… a genre, composer or year: asks for the new name.
    pub fn ask_rename_group(&mut self, kind: &'static str, name: &str) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        if kind == "albums" {
            return self.ask_rename_album(name); // 2.6 (1o): by the album's key
        }
        let texts = rename_texts(kind);
        let unknown = name == unknown_name(kind);
        let prompt = if unknown {
            i18n::tr(texts.prompt_unknown).to_string()
        } else {
            i18n::fill(i18n::tr(texts.prompt), &[("name", name.to_string())])
        };
        let initial = if unknown { "" } else { name };
        // 2.62: an artist the app calls by a name of its own: no tag is written
        if let Some(tag) = realhires::samename::tag_name(name).filter(|_| kind != "genres" && kind != "years") {
            let prompt = tr!("What should the app call “{name}”? The files keep the name “{tag}”.", name = name, tag = tag);
            return self.ask_name_with(i18n::tr(texts.title), &prompt, initial, NameAction::RenameGroup(kind, name.to_string()), vec![]);
        }
        // 2.6 (1n): the dialog lists the others, so renaming into one merges them; 2.6.1 (1az,
        // the user's choice): for genres, artists and album artists too (they also have Merge…)
        let others = self.other_groups(kind, name);
        self.ask_name_choosing(i18n::tr(texts.title), &prompt, initial, NameAction::RenameGroup(kind, name.to_string()), others);
    }

    /// Done (or Esc) on the Genres page: out of select mode, nothing selected (2.3).
    pub fn done_selecting(&mut self) {
        self.group_select_mode = false;
        self.group_selected.clear();
    }

    /// Merge… with two or more genres selected: their name is asked for in one dialog
    /// (the selected genres, the biggest first, or a new name), then the files are confirmed.
    pub fn merge_selected(&mut self) {
        let kind = crate::renaming::select_kind(&self.page).unwrap_or("genres"); // 2.6 (1o): the page's kind
        if self.group_selected.len() >= 2 {
            self.ask_merge_groups(kind, self.group_selected.clone());
        }
    }

    /// Rename… with exactly one genre selected.
    pub fn rename_selected(&mut self) {
        let kind = crate::renaming::select_kind(&self.page).unwrap_or("genres");
        if let [name] = self.group_selected.as_slice() {
            let name = name.clone();
            self.ask_rename_group(kind, &name);
        }
    }

    /// Merge into… (one genre) or Merge N genres… (several): asks for the genre they become.
    pub fn ask_merge_groups(&mut self, kind: &'static str, names: Vec<String>) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        if kind == "albums" {
            return self.ask_merge_albums(names); // 2.6 (1o): by the albums' keys
        }
        let texts = crate::renaming::merge_texts(kind);
        let groups: Vec<&Group> = names.iter().filter_map(|n| self.lib.find_group(kind, n)).map(|i| &self.lib.groups(kind)[i]).collect();
        if groups.is_empty() {
            return;
        }
        if groups.len() == 1 {
            let others = self.other_groups(kind, &groups[0].name);
            let prompt = crate::renaming::fill(texts.into, &[("name", tr_name(&groups[0].name).to_string())]);
            self.ask_name_choosing(tr!("Merge into"), &prompt, "", NameAction::MergeGroups(kind, names), others);
        } else {
            let mut biggest = groups.clone();
            biggest.sort_by_key(|g| std::cmp::Reverse(g.tracks.len()));
            let choices: Vec<(String, usize)> =
                biggest.iter().filter(|g| g.name != unknown_name(kind)).map(|g| (g.name.clone(), g.tracks.len())).collect();
            let first = choices.first().map(|c| c.0.clone()).unwrap_or_default();
            let k = groups.len().to_string();
            self.ask_name_choosing(
                &crate::renaming::fill(texts.many_title, &[("count", k.clone())]),
                &crate::renaming::fill(texts.many_prompt, &[("count", k)]),
                &first,
                NameAction::MergeGroups(kind, names),
                choices,
            );
        }
    }

    /// Check the new name, find the songs that do not have it yet and ask before
    /// changing their files (`ConfirmAction::RetagGroup`); Err keeps the name dialog open.
    pub fn retag_group(&mut self, kind: &'static str, names: &[String], text: &str, merge: bool) -> Result<(), String> {
        // 2.6 (1o): artists and albums are written per song (`renaming.rs`)
        if crate::renaming::per_song(kind) && self.tag_job.as_ref().is_some_and(|j| !j.done()) {
            return Err(tr!("Songs are still being changed; try again when that has finished.").into());
        }
        // 2.62: artists with the same name, renamed or made one again only in the app
        if matches!(kind, "artists" | "album_artists" | "composers") {
            if let Some(done) = self.same_names_only(names, text, merge) {
                return done;
            }
        }
        match kind {
            "albums" => return self.retag_albums(names, text, merge),
            "artists" | "album_artists" => return self.retag_artists(kind, names, text, merge),
            _ => {}
        }
        // the core's message, in the language in use
        let new = realhires::tagedit::check_group_name(kind, text).map_err(|e| tr_text(&e.0))?;
        if self.tag_job.as_ref().is_some_and(|j| !j.done()) {
            return Err(tr!("Songs are still being changed; try again when that has finished.").into());
        }
        let texts = rename_texts(kind);
        let groups: Vec<usize> = names.iter().filter_map(|n| self.lib.find_group(kind, n)).collect();
        let from: Vec<String> = groups.iter().map(|&g| self.lib.groups(kind)[g].name.clone()).collect();
        let mut seen = HashSet::new();
        let (mut paths, mut values) = (vec![], vec![]);
        for &g in &groups {
            for t in &self.lib.groups(kind)[g].tracks {
                // 2.6 (1d): in a field of several genres only the genres renamed change
                let value = if kind == "genres" {
                    realhires::tagedit::clean_value(&musiclib::renamed_genres(&t.genre, &from, &new, &self.lib.known_genres))
                } else if kind == "composers" && !realhires::pyunicode::strip(&t.composer).is_empty() {
                    // 2.9.1: in a field of several composers only the composers renamed change
                    let from = realhires::samename::in_tags(&from, t); // 2.62
                    realhires::tagedit::clean_value(&musiclib::renamed_artists(&t.composer, &from, &new, &self.lib.known_composers))
                } else {
                    new.clone()
                };
                if group_value(kind, t) != value && seen.insert(t.path.clone()) {
                    paths.push(t.path.clone());
                    values.push(value);
                }
            }
        }
        if paths.is_empty() {
            // 2.65: genres that only Wikipedia names are renamed in the app
            if kind == "genres" && from.iter().any(|f| f.trim() != new) && self.wiki_genres_only(&from, &new) {
                return Ok(());
            }
            return Err(i18n::fill(i18n::tr(texts.same), &[("new", new.clone())]));
        }
        if kind != "genres" && kind != "composers" {
            values.clear();
        }
        let n = plural(paths.len(), "song");
        let old = from.first().cloned().unwrap_or_default();
        let m = crate::renaming::merge_texts(kind);
        let (title, what) = if merge && from.len() > 1 {
            let listed: Vec<String> = from.iter().map(|f| tr!("“{name}”", name = tr_name(f))).collect();
            (
                i18n::tr(m.title).to_string(),
                crate::renaming::fill(
                    m.ask_many,
                    &[("count", from.len().to_string()), ("listed", listed.join(tr!(", "))), ("target", new.clone()), ("n", n.clone())],
                ),
            )
        } else if merge {
            (
                i18n::tr(m.title).to_string(),
                crate::renaming::fill(m.ask_one, &[("name", tr_name(&old).to_string()), ("target", new.clone()), ("n", n.clone())]),
            )
        } else if old == unknown_name(kind) {
            (i18n::tr(texts.title).to_string(), i18n::fill(i18n::tr(texts.ask_unknown), &[("n", n.clone()), ("new", new.clone())]))
        } else {
            (
                i18n::tr(texts.title).to_string(),
                i18n::fill(i18n::tr(texts.ask), &[("name", old.clone()), ("new", new.clone()), ("n", n.clone())]),
            )
        };
        self.confirm = Some(ConfirmAction::RetagGroup {
            title,
            text: tr!(
                "{question} Only the information in the files is changed; the music itself is not touched.",
                question = what
            ),
            kind,
            paths,
            values,
            name: new,
            from,
        });
        Ok(())
    }

    /// The Equalizer's Delete…: the preset named (chosen from its menu), else the one the
    /// equalizer is set to; asks first (`ConfirmAction::DeleteEqPreset`).
    pub fn eq_delete(&mut self, name: Option<String>) -> bool {
        let name = name.or_else(|| Some(self.state.matching_eq_preset()).filter(|n| !n.is_empty()));
        match name {
            Some(n) if self.state.eq_preset(&n).is_some() => {
                self.confirm = Some(ConfirmAction::DeleteEqPreset(n));
                true
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------ lyrics ---

    /// The lyrics of the song playing, read again when lyrics were saved.
    pub fn lyrics_of_now(&mut self) -> Option<ShownLyrics> {
        use realhires::lyrics::Status;
        let path = self.now.as_ref()?.path.clone();
        let gen = self.scanner.lyrics_gen;
        if let Some((p, g, l)) = &self.lyrics {
            if *p == path && *g == gen {
                return l.clone();
            }
        }
        // 2.55.1: a song of another computer's library: the lyrics that computer sent
        let read = if self.connlib.owns(&path) {
            self.connlib.lyrics.of(&path)
        } else {
            realhires::lyrics::read_lyrics_file(&path).map(|(kind, text, _)| (kind, text))
        };
        let shown = read.and_then(|(kind, text)| {
            match kind {
                Status::Instrumental => Some(ShownLyrics::Instrumental),
                Status::Synced => {
                    let lines = realhires::embed::lrc_entries(&text);
                    if lines.is_empty() {
                        let plain = realhires::lyrics::strip_timestamps(&text);
                        (!plain.trim().is_empty()).then_some(ShownLyrics::Plain(plain))
                    } else {
                        Some(ShownLyrics::Synced(lines))
                    }
                }
                _ => (!text.trim().is_empty()).then(|| ShownLyrics::Plain(text)),
            }
        });
        self.lyrics = Some((path, gen, shown.clone()));
        self.lyrics_line = None;
        self.lyrics_away = false;
        shown
    }

    /// A+ (+1) / A− (-1) on Now Playing: the lyrics larger or smaller, saved at once.
    pub fn lyrics_size_step(&mut self, steps: i64) {
        let before = self.state.lyrics_size;
        if self.state.step_lyrics_size(steps) != before {
            self.save_state();
        }
    }

    /// Get lyrics (Now Playing, a song's menu): the lyrics window for these songs, which
    /// starts downloading at once; Now Playing shows the lyrics when they are saved.
    pub fn get_lyrics(&mut self, paths: Vec<String>) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        self.scanner.download_lyrics_now(paths);
    }

    /// Choose Lyrics… on the Lyrics tab of a song's Properties (2.12): every lyrics LRCLIB
    /// has for the song, listed in the lyrics window to pick the ones it uses.
    pub fn choose_lyrics(&mut self, path: &str) {
        self.scanner.choose_lyrics(path);
    }

    /// Mark as Instrumental in a song's menu (2.6, 1m): LRCGET's mark `[au: instrumental]`
    /// saved as lyrics are (an .lrc next to the song, or inside it, per Settings → Lyrics),
    /// so Now Playing keeps its centred cover and no lookup asks for its lyrics again.  A song
    /// that has lyrics is never marked (they are never replaced or deleted); it says so.
    /// 2.28: on a song marked already it takes the mark off (`unmark_one_instrumental()`).
    pub fn mark_instrumental(&mut self, path: &str) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let title = tr!("Mark as Instrumental").to_string();
        let said = match mark_one_instrumental(path, &self.scanner.cfg) {
            Marked::Saved => {
                self.scanner.lyrics_saved(path);
                return;
            }
            Marked::Already => match unmark_one_instrumental(path, &self.scanner.cfg) {
                Marked::Failed(message) => tr_text(&message),
                _ => {
                    self.scanner.lyrics_saved(path);
                    tr!("This song was marked instrumental, so the mark was taken off.").to_string()
                }
            },
            Marked::Unmarked => tr!("This song was marked instrumental, so the mark was taken off.").to_string(),
            Marked::HasLyrics => {
                tr!("This song has lyrics, so it was not marked instrumental; its lyrics stay as they are.").to_string()
            }
            Marked::Failed(message) => tr_text(&message),
        };
        self.scanner.info = Some((title, said));
    }

    /// Mark as Instrumental in an album's menu (2.6.1, 1bb): every song of the album that
    /// has no lyrics gets the mark a song's Mark as Instrumental gives it, and songs with
    /// lyrics keep them.  The songs are marked in a thread (lyrics kept inside the songs
    /// rewrite the files), and a message then says what was done.
    /// 2.28: when every song of the album is marked already, the marks are taken off; also
    /// for several chosen songs (`album` false; the user's ask).
    pub fn mark_songs_instrumental(&mut self, paths: Vec<String>, album: bool) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        if self.instrumental_rx.is_some() {
            return;
        }
        let cfg = self.scanner.cfg.clone();
        let ctx = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            use realhires::lyrics::{read_lyrics_file, Status};
            let all_marked = !paths.is_empty()
                && paths.iter().all(|p| matches!(read_lyrics_file(p), Some((Status::Instrumental, _, _))));
            let out: Vec<(String, Marked)> = if all_marked {
                paths.into_iter().map(|p| (p.clone(), unmark_one_instrumental(&p, &cfg))).collect()
            } else {
                paths.into_iter().map(|p| (p.clone(), mark_one_instrumental(&p, &cfg))).collect()
            };
            let _ = tx.send((album, all_marked, out));
            ctx.request_repaint();
        });
        self.instrumental_rx = Some(rx);
    }

    /// The album's songs marked (2.6.1, 1bb): their lyrics are read again, and the message.
    fn poll_instrumental(&mut self) {
        let Some(rx) = &self.instrumental_rx else { return };
        let (album, unmarked, out) = match rx.try_recv() {
            Ok(out) => out,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => (true, false, vec![]),
        };
        self.instrumental_rx = None;
        for (path, m) in &out {
            if matches!(m, Marked::Saved | Marked::Unmarked) {
                self.scanner.lyrics_saved(path);
            }
        }
        if !out.is_empty() {
            let said = if unmarked { album_unmarked_summary(&out, album) } else { album_marked_summary(&out, album) };
            self.scanner.info = Some((tr!("Mark as Instrumental").to_string(), said));
        }
    }

    /// Where the lookup of a song's lyrics stands, as the Download synced lyrics window
    /// (opened by Get lyrics) knows it (2.6, 1al): LRCLIB is being asked, it had none, it
    /// ended otherwise without lyrics (its sentence, in the language in use), or nothing
    /// was asked (or the window was closed).
    /// 2.6 (1s): also while the scan's lyrics download has the song queued or looks it up,
    /// and "not found" for a song LRCLIB had none for earlier in the session (either download).
    pub fn lyrics_lookup(&self, path: &str) -> LyricsLookup {
        use realhires::lyrics::Status;
        if let Some(w) = self.scanner.lyrics_win.as_ref() {
            match w.outcomes.iter().rev().find(|o| o.path == path) {
                Some(o) if o.status == Status::NotFound => return LyricsLookup::NotFound,
                Some(o) if matches!(o.status, Status::NoTags | Status::Failed | Status::PlainOnly) => {
                    return LyricsLookup::Other(tr_text(&o.message))
                }
                Some(_) => return LyricsLookup::None,
                None => {}
            }
        }
        if self.scanner.lyrics_waiting(path) {
            LyricsLookup::Looking
        } else if self.scanner.lyrics_missing.contains(path) {
            LyricsLookup::NotFound
        } else {
            LyricsLookup::None
        }
    }

    /// Now Playing's Details for the song playing: the comment tag (read by ffprobe in a
    /// thread) and the saved Quality check verdict, read again when the song changes.
    pub fn details_extra(&mut self, path: &str) -> (String, Option<(String, String)>) {
        while let Ok((p, comment)) = self.details_rx.try_recv() {
            if let Some(e) = self.details_extra.get_mut(&p) {
                e.0 = Some(comment);
            }
        }
        if self.details_song != path {
            self.details_song = path.to_string();
            self.details_extra.retain(|_, e| e.0.is_none()); // still being read: the answer is on its way
            self.details_extra.remove(path);
        }
        if !self.details_extra.contains_key(path) {
            let verdict = self
                .scanner
                .known_result(path)
                .map(|r| (crate::style::verdict_style(r.verdict).0.to_string(), r.summary.clone()));
            self.details_extra.insert(path.to_string(), (None, verdict));
            let (tx, p, ctx) = (self.details_tx.clone(), path.to_string(), self.ctx.clone());
            std::thread::spawn(move || {
                let comment = read_comment(&p);
                let _ = tx.send((p, comment));
                ctx.request_repaint();
            });
        }
        let e = &self.details_extra[path];
        (e.0.clone().unwrap_or_default(), e.1.clone())
    }

    // ------------------------------------------------------------ settings ---

    fn apply_look(&mut self, ctx: &egui::Context) {
        if self.scanner.cfg.language != self.applied_language {
            self.applied_language = self.scanner.cfg.language.clone();
            i18n::set_language(&self.applied_language);
            ctx.request_repaint();
        }
        // 2.11: the font chosen in Settings, else the theme's (Mainstream, Ethical, Skin Head)
        let fonts = realhires::themes::fonts_for(&self.scanner.cfg.font_family, &self.scanner.cfg.theme);
        let want = (fonts, self.scanner.cfg.theme.clone(), self.themes_gen);
        if self.applied_look.as_ref() != Some(&want) {
            if self.applied_look.as_ref().is_none_or(|a| a.0 != want.0) {
                self.font_used = look::install_fonts(ctx, &want.0);
            }
            look::install_theme(ctx, &want.1, &self.all_themes());
            self.applied_look = Some(want);
        }
        // 2.20 (item 17): the text size, as egui's zoom, so the controls grow with the text
        let size = crate::customize::clean_text_size(self.scanner.cfg.text_size);
        if size != self.applied_text_size {
            self.applied_text_size = size;
            ctx.set_zoom_factor(size as f32 / 100.0);
        }
    }

    /// The user's themes changed: save them and draw with them.
    pub fn themes_changed(&mut self) {
        if let Err(e) = realhires::themes::save_custom(&self.custom_themes, None) {
            self.scanner.info = Some((tr!("Themes").into(), tr!("The themes could not be saved: {e}.", e = e)));
        }
        self.file_themes = realhires::themes::load_folder(&self.custom_themes, None);
        self.themes_gen += 1;
        self.fill_choices();
    }

    /// The user's own themes, then those of the themes folder.
    pub fn all_themes(&self) -> Vec<realhires::themes::Theme> {
        let mut all = self.custom_themes.clone();
        all.extend(self.file_themes.iter().map(|f| f.theme.clone()));
        all
    }

    /// The file a theme of the themes folder comes from.
    pub fn theme_file(&self, name: &str) -> Option<&std::path::Path> {
        self.file_themes.iter().find(|f| f.theme.name == name).map(|f| f.file.as_path())
    }

    /// Read the themes folder again; true when its themes changed.
    pub fn reload_file_themes(&mut self) -> bool {
        self.file_themes_read = Instant::now();
        let now = realhires::themes::load_folder(&self.custom_themes, None);
        if now == self.file_themes {
            return false;
        }
        self.file_themes = now;
        self.themes_gen += 1;
        self.fill_choices();
        true
    }

    /// Import a theme file into the user's own themes and use it (Import theme…,
    /// or a .json dropped onto the window).
    pub fn import_theme_path(&mut self, path: &std::path::Path) {
        let all = self.all_themes();
        match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| {
            realhires::themes::import_theme(&String::from_utf8_lossy(&b), &all).map_err(|e| e.0)
        }) {
            Ok(t) => {
                let name = t.name.clone();
                self.custom_themes.push(t);
                self.themes_changed();
                self.set_theme(&name);
            }
            Err(e) => self.scanner.info = Some((tr!("Import theme").into(), tr_text(&e))),
        }
    }

    /// Open the Edit Info window for one song (one at a time).
    pub fn edit_song_info(&mut self, path: &str) {
        self.edit_song_info_in(path, &[]);
    }

    /// The Properties window of a song of the list `list` (2.6, 1as: as the list shows the
    /// songs; with Previous and Next through it).
    pub fn edit_song_info_in(&mut self, path: &str, list: &[String]) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let (heading, sub) = match self.lib.track(path) {
            Some(t) => (
                t.display_title(),
                [t.artist.as_str(), t.album.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · "),
            ),
            None => (realhires::paths::file_name(path), String::new()),
        };
        if self.edit_info(vec![path.to_string()], heading, sub) && list.len() > 1 {
            if let Some(e) = self.edit_info.as_mut() {
                e.set_list(list.to_vec());
            }
        }
    }

    /// Previous or Next in the Properties window (2.6, 1as): the first song from `at` on in
    /// the direction `dir` that is still in the library (songs that left it are skipped).
    fn step_target(&self, list: &[String], at: usize, dir: i32) -> Option<String> {
        let mut i = at as i64;
        while i >= 0 && (i as usize) < list.len() {
            let p = &list[i as usize];
            if self.lib.by_path.contains_key(p) && std::path::Path::new(p).is_file() {
                return Some(p.clone());
            }
            i += dir as i64;
        }
        None
    }

    /// Open the Edit Info window for every song of an album.
    pub fn edit_album_info(&mut self, album: &Album) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let n = album.tracks.len();
        let count = count(n, n_!("1 song"), n_!("{n} songs"));
        let sub = [tr_name(&album.artist), count.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        self.edit_info(album.tracks.iter().map(|t| t.path.clone()).collect(), tr_name(&album.title).to_string(), sub);
        if let Some(e) = self.edit_info.as_mut() {
            e.album = true; // Acquire Metadata… looks the album up
        }
    }

    /// Open the Edit Info window for these songs; while one is open nothing happens (false).
    pub fn edit_info(&mut self, paths: Vec<String>, heading: String, subheading: String) -> bool {
        let paths: Vec<String> = paths.into_iter().filter(|p| std::path::Path::new(p).is_file()).collect();
        if self.edit_info.is_some() || paths.is_empty() {
            return false;
        }
        let mut e = crate::editinfo::EditInfo::new(&self.ctx, paths, heading, subheading, false);
        // APK 1.1: the phone's tag sheet shows the file and its format, and lists the genres
        if crate::phone::is_phone(&self.ctx) {
            let tracks: Vec<&Track> = e.paths.iter().filter_map(|p| self.lib.track(p)).collect();
            e.facts = crate::editinfo::phonetags::facts(&tracks, &e.paths);
            e.genres = self.lib.genres.iter().map(|g| g.name.clone()).filter(|g| !g.trim().is_empty()).collect();
        }
        self.edit_info = Some(e);
        true
    }

    /// Open the Cover window of this song's cover (a click on Now Playing's
    /// cover, Change Cover… in the song and album menus); one at a time, and not
    /// while it works.
    pub fn open_cover_window(&mut self, path: &str) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        if self.cover_win.as_ref().is_some_and(|w| w.busy || w.path == path) {
            return;
        }
        if !std::path::Path::new(path).is_file() {
            return;
        }
        let album = self.lib.album_of(path).cloned();
        let track = self.lib.track(path).cloned();
        self.cover_win = Some(crate::coverwin::CoverWin::new(&self.ctx, path, album.as_ref(), track.as_ref(), &self.scanner.cfg));
    }

    /// Use the theme called `name` (saved in the settings at once).
    pub fn set_theme(&mut self, name: &str) {
        let mut cfg = self.scanner.cfg.clone();
        cfg.theme = name.to_string();
        self.scanner.apply_settings(cfg.clone());
        if let Some(d) = self.settings_draft.as_mut() {
            d.theme = name.to_string();
        }
    }

    // ----------------------------------------------- history and stats ---

    /// Follow what is heard, and log a song to the play history when it stops
    /// being the current one.
    fn track_listening(&mut self) {
        // 2.13 (item 10): songs of other computers are kept out of this library's history
        // (and so are not scrobbled); 2.16: but the songs of another computer's library in
        // use go to its history (`connected_play()`)
        let cur = self
            .now
            .as_ref()
            .filter(|n| n.active && !self.foreign(&n.path) && !self.counted_there())
            .map(|n| (n.token, n.path.clone()));
        let pos = self.engine.position().unwrap_or(0.0);
        let same = match (&self.listening, &cur) {
            (Some(l), Some((token, _))) => l.token == *token,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.flush_listening();
            if let Some((token, path)) = cur {
                self.listening =
                    Some(Listening { token, path, started: wall_clock(), seconds: 0.0, last_pos: pos, scrobbled: false, announced: false });
            }
            return;
        }
        let playing = self.is_playing();
        let mut counted = None;
        let mut announce = None;
        if let Some(l) = self.listening.as_mut() {
            if playing && !l.announced {
                l.announced = true;
                announce = Some(l.path.clone());
            }
            if playing {
                let d = pos - l.last_pos;
                if d > 0.0 && d < 2.0 {
                    l.seconds += d;
                }
            }
            l.last_pos = pos;
            // 2.8 (item 18): the play goes to the listening services as soon as it counts
            if !l.scrobbled {
                let duration = self.lib.track(&l.path).map(|t| t.duration).unwrap_or(0.0);
                if realhires::scrobble::counts(duration, l.seconds) {
                    l.scrobbled = true;
                    counted = Some((l.path.clone(), l.started));
                }
            }
        }
        if let Some(path) = announce {
            self.scrobble_started(&path); // 2.8 (item 18): "now playing"
        }
        if let Some((path, started)) = counted {
            self.scrobble_play(&path, started);
        }
    }

    pub(crate) fn flush_listening(&mut self) {
        let Some(l) = self.listening.take() else { return };
        let track = self.lib.track(&l.path).cloned().unwrap_or_else(|| Track { path: l.path.clone(), ..Default::default() });
        let mut logged = false;
        if let Some(h) = &self.history {
            if h.add_play_at(&track, l.started, l.seconds, self.play_place()) {
                self.history_gen += 1;
                logged = true;
            }
        }
        if logged {
            self.connected_play(&track, l.started, l.seconds); // 2.16: to the other computer too
            self.shuffle_adapts(None); // 2.39: heard or skipped, the songs to come follow
        }
    }

    /// (stats of the chosen period), computed again when there are new plays.
    pub fn stats(&mut self) -> realhires::stats::Stats {
        let key = (self.stats_period.clone(), self.history_gen);
        if let Some((p, g, st)) = &self.stats_cache {
            if *p == key.0 && *g == key.1 {
                return st.clone();
            }
        }
        let (since, until) = realhires::stats::period_range(&self.stats_period, wall_clock());
        let plays = self.plays_with_genres(since, until);
        let st = realhires::stats::compute(&plays, &realhires::stats::local_parts);
        self.stats_cache = Some((key.0, key.1, st.clone()));
        st
    }

    /// The songs played last, newest first, with when.
    pub fn recently_played(&mut self) -> Vec<(String, f64)> {
        if let Some((g, v)) = &self.recent_cache {
            if *g == self.history_gen {
                return v.clone();
            }
        }
        let mut v = vec![];
        if let Some(h) = &self.history {
            let paths = h.recently_played(200);
            let plays = h.plays(0.0, None);
            let mut last: HashMap<&str, f64> = HashMap::new();
            for p in &plays {
                last.insert(p.path.as_str(), p.started);
            }
            v = paths.into_iter().map(|p| {
                let t = last.get(p.as_str()).copied().unwrap_or(0.0);
                (p, t)
            }).collect();
        }
        self.recent_cache = Some((self.history_gen, v.clone()));
        v
    }

    pub fn clear_history(&mut self) {
        if let Some(h) = &self.history {
            h.clear_history();
        }
        self.history_gen += 1;
        self.shuffle_ranks = None;
        self.learned.forget();
    }

    // ------------------------------------------- playlists and dislikes ---

    pub fn playlist_songs(&self, id: &str) -> Vec<String> {
        self.state.playlist(id).map(|p| p.songs.clone()).unwrap_or_default()
    }

    pub fn new_playlist(&mut self, name: &str, songs: &[String]) -> String {
        let id = self.state.create_playlist(name, songs, wall_clock());
        self.save_state();
        id
    }

    pub fn add_to_playlist(&mut self, id: &str, songs: &[String]) {
        let n = self.state.add_to_playlist(id, songs);
        self.save_state();
        if let Some(p) = self.state.playlist(id) {
            self.message_info(&tr!(
                "{songs} added to “{name}”.",
                songs = crate::style::count(n, n_!("1 song"), n_!("{n} songs")),
                name = p.name
            ));
        }
    }

    fn message_info(&mut self, text: &str) {
        self.scanner.status = text.to_string();
    }

    pub fn toggle_dislike(&mut self, path: &str) {
        if self.foreign(path) {
            return;
        }
        let d = self.state.is_disliked(path);
        self.state.set_disliked(path, !d);
        self.likes_gen += 1;
        self.save_state();
        if let Some(q) = self.queue.as_mut() {
            q.disliked = self.state.disliked.iter().cloned().collect();
        }
        self.shuffle_adapts((!d).then_some((path, -1.0)));
        self.update_next();
    }

    /// Run what a name dialog was opened for; Err keeps it open with the message.
    pub fn apply_name(&mut self, action: NameAction, text: &str) -> Result<(), String> {
        match action {
            NameAction::NewPlaylist(songs) => {
                if realhires::playerstate::clean_name(text).is_empty() {
                    return Err(tr!("Give the playlist a name.").into());
                }
                let id = self.new_playlist(text, &songs);
                if songs.is_empty() {
                    self.go(Page::Playlist(id));
                }
            }
            NameAction::RenamePlaylist(id) => {
                self.state.rename_playlist(&id, text).map_err(|e| e.0)?;
                self.save_state();
            }
            NameAction::SaveEqPreset => {
                let eq = self.state.eq.clone();
                self.state.save_eq_preset(text, &eq, false).map_err(|e| e.0)?;
                self.save_state();
            }
            NameAction::RenameEqPreset(old) => {
                self.state.rename_eq_preset(&old, text).map_err(|e| e.0)?;
                self.save_state();
            }
            NameAction::NewTheme(base) => {
                let all = self.all_themes();
                let name = realhires::themes::check_name(text, &all, "").map_err(|e| e.0)?;
                let mut t = realhires::themes::resolve(&base, self.ctx.global_style().visuals.dark_mode, &all);
                t.name = name.clone();
                self.custom_themes.push(t);
                self.themes_changed();
                self.set_theme(&name);
            }
            NameAction::RenameGroup(kind, name) => self.retag_group(kind, &[name], text, false)?,
            NameAction::MergeGroups(kind, names) => self.retag_group(kind, &names, text, true)?,
            NameAction::RenameMapGenre(name) => self.rename_map_genre(&name, text)?,
            NameAction::AddMapGenre(left, top) => self.add_map_genre(text, left, top)?,
            NameAction::IncludeInMapGenre(genre) => self.include_in_map_genre(&genre, text)?,
            NameAction::NewProfile => {
                self.add_profile(text)?;
            }
            NameAction::RenameProfile(id) => self.rename_profile(&id, text)?,
            NameAction::NewConnectedProfile => self.new_connected_profile(text)?,
            NameAction::VideoUrl(path) => self.set_video_url(&path, text)?,
            NameAction::SameName { artist, album } => self.same_name_given(&artist, &album, text)?, // 2.62
            NameAction::NewMood { songs, auto } => self.new_mood(text, auto, &songs)?, // 2.44
            NameAction::EditMood { name, auto } => self.edit_mood(&name, text, auto)?,
            NameAction::RenameTheme(old) => {
                let name = realhires::themes::check_name(text, &self.all_themes(), &old).map_err(|e| e.0)?;
                if let Some(t) = self.custom_themes.iter_mut().find(|t| t.name == old) {
                    t.name = name.clone();
                }
                self.themes_changed();
                if self.scanner.cfg.theme == old {
                    self.set_theme(&name);
                }
            }
        }
        Ok(())
    }

    pub fn confirmed(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::DeleteTab(name) => self.delete_tab(&name),
            ConfirmAction::DeleteMood(name) => self.delete_mood(&name), // 2.44
            ConfirmAction::DeleteProfile(id) => self.delete_profile(&id), // 2.24 (item 8)
            ConfirmAction::DeletePlaylist(id) => {
                self.state.delete_playlist(&id);
                self.save_state();
                self.forget_playlist_cover(&id); // 2.11: its own cover goes with it
                let gone = Page::Playlist(id);
                self.back.retain(|p| *p != gone);
                self.forward.retain(|p| *p != gone);
                if self.page == gone {
                    self.page = Page::Playlists;
                }
            }
            ConfirmAction::DeleteEqPreset(name) => {
                self.state.delete_eq_preset(&name);
                self.save_state();
            }
            ConfirmAction::DeleteTheme(name) => {
                self.custom_themes.retain(|t| t.name != name);
                self.themes_changed();
                if self.scanner.cfg.theme == name {
                    self.set_theme(realhires::themes::SYSTEM);
                }
            }
            ConfirmAction::ClearHistory => self.clear_history(),
            ConfirmAction::ForgetPlaces => self.forget_places(),
            ConfirmAction::ClearUpNext(_) => self.clear_up_next(),
            ConfirmAction::DeleteSongs { paths, permanent, .. } => {
                let how = if permanent { realhires::trash::How::Permanent } else { realhires::trash::How::Trash };
                self.delete_songs(paths, how);
            }
            ConfirmAction::Notice { .. } => {}
            ConfirmAction::InstallAddon(path) => self.install_addon(&path),
            ConfirmAction::RemoveAddon(id, _) => self.remove_addon(&id),
            ConfirmAction::InstallListed(id, _) => self.install_listed(&id),
            ConfirmAction::InstallFound(path) => self.install_addon(&path),
            ConfirmAction::Addon(q) => self.addon_allowed(*q), // 2.56
            a @ ConfirmAction::RetagItems { .. } => self.retag_items_confirmed(a),
            ConfirmAction::RetagGroup { title, kind, paths, values, name, from, .. } => {
                if self.tag_job.as_ref().is_none_or(|j| j.done()) {
                    // the page of the group follows it to its new name
                    if let Page::Group(k, n) = &self.page {
                        if *k == kind && from.iter().any(|f| casefold(f.trim()) == casefold(n.trim())) {
                            self.page = Page::Group(kind, name.clone());
                        }
                    }
                    self.done_selecting();
                    if kind == "genres" {
                        self.wiki_genres_renamed(&from, &name); // 2.65: and those from Wikipedia follow
                    }
                    let cfg = self.scanner.cfg.clone();
                    self.tag_job = Some(crate::editinfo::RenameJob::new(&self.ctx, title, kind, paths, values, name, cfg));
                }
            }
        }
    }

    pub fn ask_name(&mut self, title: &str, text: &str, action: NameAction) {
        self.ask_name_with(title, "", text, action, vec![]);
    }

    pub fn ask_name_with(&mut self, title: &str, prompt: &str, text: &str, action: NameAction, choices: Vec<String>) {
        self.name_dialog = Some(NameDialog {
            title: title.into(),
            text: text.into(),
            action,
            error: String::new(),
            prompt: prompt.into(),
            choices,
            counts: vec![],
            row: None,
            typed: false,
            list: None,
            drawn: vec![],
            fresh: true,
            map_choices: vec![],
            did_you_mean: None,
            text_on_map: false,
        });
    }

    /// The name dialog with a list of names to choose from, each with its number of songs
    /// (2.6, 1n: Merge into…, Merge N genres…, renaming a composer or a year).
    pub fn ask_name_choosing(&mut self, title: &str, prompt: &str, text: &str, action: NameAction, choices: Vec<(String, usize)>) {
        let (names, counts): (Vec<String>, Vec<usize>) = choices.into_iter().unzip();
        self.ask_name_with(title, prompt, text, action, names);
        if let Some(d) = self.name_dialog.as_mut() {
            d.counts = counts;
        }
    }

    /// The genres, composers or years other than `mine` (case ignored) and the songs without
    /// one, with their numbers of songs, in the library's order (2.6, 1n).
    pub fn other_groups(&self, kind: &str, mine: &str) -> Vec<(String, usize)> {
        let mine = casefold(mine.trim());
        self.lib
            .groups(kind)
            .iter()
            .filter(|g| casefold(g.name.trim()) != mine && g.name != unknown_name(kind))
            .map(|g| (g.name.clone(), g.tracks.len()))
            .collect()
    }

    /// Import an equalizer preset file's text: applied and kept under its name.
    pub fn import_eq_text(&mut self, text: &str, file_name: &str) -> Result<String, String> {
        let (name, st, notes) = realhires::eq::import_eq(text, file_name).map_err(|e| e.0)?;
        let mut candidate = name.clone();
        let mut n = 2;
        while let Err(e) = self.state.check_preset_name(&candidate, "") {
            if candidate.is_empty() || e.0.contains("built-in") {
                candidate = format!("{name} (imported)");
                if self.state.check_preset_name(&candidate, "").is_ok() {
                    break;
                }
            }
            candidate = format!("{name} {n}");
            n += 1;
            if n > 999 {
                return Err(e.0);
            }
        }
        let saved = self.state.save_eq_preset(&candidate, &st, false).map_err(|e| e.0)?;
        self.state.eq = st;
        self.set_eq();
        self.save_state();
        self.eq_notes = notes;
        Ok(saved)
    }

    /// The Settings page edits a draft that is applied after a short pause.
    pub fn settings_draft(&mut self) -> &mut Settings {
        if self.settings_draft.is_none() {
            self.settings_draft = Some(self.scanner.cfg.clone());
        }
        self.settings_draft.as_mut().unwrap()
    }

    /// The Settings page's draft, when one is being edited (2.20: read by Customize).
    pub fn settings_draft_ref(&self) -> Option<&Settings> {
        self.settings_draft.as_ref()
    }

    /// The Settings page's draft, when one is being edited (2.5: Playback info's controls change it too).
    pub fn settings_draft_mut(&mut self) -> Option<&mut Settings> {
        self.settings_draft.as_mut()
    }

    /// A Settings page being edited follows the Library page's layout buttons (2.3).
    pub fn set_draft_library_layout(&mut self, layout: &str) {
        if let Some(draft) = self.settings_draft.as_mut() {
            draft.library_layout = layout.to_string();
        }
    }

    pub fn settings_changed(&mut self) {
        self.settings_due = Some(Instant::now() + Duration::from_millis(400));
    }

    fn apply_settings_due(&mut self, ctx: &egui::Context) {
        let Some(at) = self.settings_due else { return };
        if Instant::now() < at || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        self.settings_due = None;
        let Some(new) = self.settings_draft.clone() else { return };
        let old = self.scanner.cfg.clone();
        if new == old {
            return;
        }
        self.scanner.apply_settings(new.clone());
        self.places_settings_changed(&old, &new); // 2.4: turned on, off, or another location service
        if new.language != old.language {
            // the next frame is drawn in the new language (no restart needed)
            self.applied_language = new.language.clone();
            i18n::set_language(&new.language);
            ctx.request_repaint();
        }
        if new.debug_log != old.debug_log {
            // APK 1.2: Debug mode, said in the log either way
            realhires::applog::info("app", if new.debug_log { "Debug mode is on: the log records more detail." } else { "Debug mode is off." });
            realhires::applog::set_debug(new.debug_log);
        }
        if new.gapless != old.gapless {
            self.engine.set_gapless(new.gapless);
        }
        if new.output_device != old.output_device {
            self.engine.set_device(&new.output_device);
        }
        if new.bit_perfect != old.bit_perfect {
            // the song playing restarts where it is, the device opened the new way
            self.engine.set_gain(engine_gain(&self.state, new.bit_perfect));
            self.engine.set_bit_perfect(new.bit_perfect);
        }
        if new.crossfade_s != old.crossfade_s || new.bit_perfect != old.bit_perfect {
            self.update_next(); // 2.42: how the next song follows
        }
        if new.analyse_moods != old.analyse_moods {
            self.moods_setting_changed(new.analyse_moods); // 2.4
        }
        if new.online_info != old.online_info
            || new.wiki_genres != old.wiki_genres // 2.65: the albums looked up before without their genres
            || new.language != old.language
            || new.musicbrainz_server != old.musicbrainz_server
        {
            self.webinfo_setting_changed(); // 2.33: the background run stops, or starts again
        }
        self.audio_settings_changed(&old, &new); // 2.5: ReplayGain, resampling, the output format, dither
        if new.artist_whole_names != old.artist_whole_names || new.genre_whole_names != old.genre_whole_names {
            // 2.6 (1ae), 2.6.1 (1bc): the library is grouped again at once, without reading the files
            musiclib::set_whole_artist_names(&new.artist_whole_names);
            musiclib::set_whole_genre_names(&new.genre_whole_names);
            self.regroup_library();
        }
        if new.library_folders != old.library_folders || new.extension_set() != old.extension_set() {
            self.lib_stop.store(true, Ordering::Relaxed);
            self.lib_rx = None;
            self.update_library();
        }
    }

    pub fn fill_choices(&mut self) {
        if !self.scanner.choices.contains_key("font_family") {
            let mut fonts = vec![String::new()];
            fonts.extend(look::installed_families());
            self.scanner.choices.insert("font_family", fonts);
        }
        let mut devices = vec![String::new()];
        devices.extend(crate::audio::output_devices());
        self.scanner.choices.insert("output_device", devices);
        self.scanner.choices.insert("theme", realhires::themes::names(&self.all_themes()));
    }

    pub fn add_library_folder(&mut self) {
        // issue #13 item 9: Android has no folder dialog that gives a path: the app's own browser
        if crate::folderbrowse::in_app() {
            self.open_folder_browser(crate::folderbrowse::Purpose::LibraryFolder);
            return;
        }
        if let Some(dir) = crate::filepick::FileDialog::new().pick_folder() {
            self.add_library_folder_path(dir.to_string_lossy().into_owned());
        }
    }

    /// Adds `d` to the library folders (Settings → Library), unless it is one already.
    pub fn add_library_folder_path(&mut self, d: String) {
        let draft = self.settings_draft();
        if !draft.library_folders.contains(&d) {
            draft.library_folders.push(d);
        }
        self.settings_due = Some(Instant::now());
    }

    /// Settings → Library → Check the library for fake files.
    pub fn check_library(&mut self) {
        let folders = self.scanner.cfg.library_folders.clone();
        if folders.is_empty() {
            self.scanner.info =
                Some((tr!("Check the library").into(), tr!("Add your music folder under Settings → Library first.").into()));
            return;
        }
        self.scanner.clear();
        for f in folders {
            self.scanner.add_source(&f);
        }
        self.scanner.start_scan(None, false);
        self.go(Page::Quality);
    }

    pub fn lyrics_for_library(&mut self) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let paths: Vec<String> = self.lib.tracks.iter().map(|t| t.path.clone()).collect();
        if paths.is_empty() {
            self.scanner.info = Some((
                tr!("Download synced lyrics").into(),
                tr!("The library is empty; add your music folder under Settings → Library first.").into(),
            ));
            return;
        }
        self.scanner.download_lyrics(paths);
    }

    // -------------------------------------------------------------- pages ---

    /// Open a page (a new page clears the Forward list, as in a browser).
    pub fn go(&mut self, page: Page) {
        if let Page::Addon(id) = &page {
            // 2.56: its page when it has one, else its screen
            if !self.addon_has_page(id) {
                return self.open_addon_stage(id);
            }
        }
        if self.page != page {
            self.forward.clear();
            self.enter(page);
        }
    }

    /// Show `page`, remembering the page left for Back (not Now Playing, Search,
    /// the Quality check or Settings).
    fn enter(&mut self, page: Page) {
        let old = std::mem::replace(&mut self.page, page);
        self.page_shown(&old);
        // a search page is remembered while it has a query (2.3: Now Playing's back link
        // returns to the results)
        let remember = match old {
            Page::NowPlaying | Page::Quality | Page::Settings => false,
            Page::Search => !self.search_query.is_empty(),
            _ => true,
        };
        if remember {
            self.back.push(old);
            if self.back.len() > 20 {
                self.back.remove(0);
            }
        }
        if self.page == Page::Settings {
            self.settings_draft = None;
            self.fill_choices();
        }
    }

    pub fn go_back(&mut self) {
        if let Some(p) = self.back.pop() {
            let left = std::mem::replace(&mut self.page, p);
            self.page_shown(&left);
            self.forward.push(left);
        }
    }

    /// Another page is shown: the Genres page starts again without a selection (2.3).
    fn page_shown(&mut self, old: &Page) {
        // 2.6 (1o): so do the other pages whose cards can be chosen
        if crate::renaming::select_kind(&self.page).is_some() && *old != self.page {
            self.done_selecting();
        }
        if *old != self.page {
            self.forget_chosen_songs(); // 2.6 (1k): the songs chosen belong to their page
        }
        self.genre_drag.cancel(); // 2.5: a drag of genre cards ends with its page
        // 2.3: tab files copied into the tabs folder appear when these pages are shown (and
        // Settings → Library names the files there that are not tabs)
        if matches!(self.page, Page::Library | Page::Tab(_) | Page::Settings) {
            self.reload_tabs();
        }
    }

    /// Forward (the mouse's forward button, Alt+Right, Cmd+] on macOS): the page
    /// left last with Back (2.1).
    pub fn go_forward(&mut self) {
        if let Some(p) = self.forward.pop() {
            self.enter(p);
        }
    }

    pub fn open_info(&mut self) {
        let Some(n) = &self.now else { return };
        let path = n.path.clone();
        let verdict = self.scanner.known_result(&path).map(|r| (r.verdict, r.summary.clone()));
        self.info = Some(InfoWindow { path, verdict, genre_links: vec![] });
        // issue #13 item 9: a phone's outputs come and go (Bluetooth, USB), so its menu of
        // output devices is listed again whenever the Playback info opens
        #[cfg(target_os = "android")]
        {
            let mut devices = vec![String::new()];
            devices.extend(crate::audio::output_devices());
            self.scanner.choices.insert("output_device", devices);
        }
    }

    // ----------------------------------------------------------------- UI ---

    pub fn ui(&mut self, ui: &mut Ui) {
        // 2.41: this window is hidden and the mini player is not (`logic()` has done the rest)
        if self.mini_alone(ui.ctx()) {
            self.mini_show(&ui.ctx().clone());
            return;
        }
        // issue #13 item 9 (the user's report of 2026-12-11: the top clipped by the camera): on
        // a phone the status bar, the camera and the navigation bar lie over the window's edges;
        // egui's content rect leaves them out (`RawInput::safe_area_insets`, filled from
        // Android's content rect by `GuiApp::raw_input_hook()`), so the app is laid out in it,
        // windows included (egui keeps them in it), over the page's colour
        let safe = ui.ctx().content_rect();
        if safe != ui.max_rect() && safe.is_positive() && ui.max_rect().contains_rect(safe) {
            ui.painter().rect_filled(ui.max_rect(), 0.0, look::current(ui.ctx()).bg);
            ui.scope_builder(egui::UiBuilder::new().max_rect(safe).id_salt("safe-area"), |ui| self.ui_in_safe_area(ui));
        } else {
            self.ui_in_safe_area(ui);
        }
        self.tilt_tick(); // Android 1.3.0: the motion sensor only while the player wants it
    }

    fn ui_in_safe_area(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| crate::app::is_theme_file(p)).collect()
        });
        for p in dropped {
            // a .json dropped onto the window: a tab file (2.3) or a theme
            if realhires::smarttabs::is_tab_file(&p) {
                self.import_tab_path(&p);
            } else {
                self.import_theme_path(&p);
            }
        }
        self.apply_look(&ctx);
        self.scanner.background(&ctx);
        self.covers.poll(&ctx);
        self.fixes_tick(); // 2.50.4: the library reads the songs a fix has replaced
        self.poll_library();
        self.poll_delete(); // 2.6 (1ab): Delete Song… has moved the files
        self.poll_musicbrainz();
        self.poll_instrumental(); // 2.6.1 (1bb)
        self.autolists_tick(); // 2.28: the songs marked instrumental
        self.poll_moods(); // 2.4
        self.place_genres();
        self.poll_loudness(); // 2.5
        self.poll_engine();
        self.taskbar_tick(); // 2.5: the Windows taskbar's state and clicks
        self.media_controls_tick(); // 2.17: the system's media controls
        self.discord_tick(); // what plays, on the user's Discord profile
        self.track_listening();
        self.places_tick(); // 2.4: the place the plays are stored with
        self.dsp_tick(); // 2.5: FFmpeg's filters for the DSP chain, once known
        self.kept_files_tick(); // 2.38.1: a damaged player.json and the like, told once
        self.addons_tick(); // 2.7 (item 6): the add-ons start, hear what plays, are answered
        self.scene_tick(); // the record of a clicked album (`addonscene.rs`)
        self.updates_tick(); // 2.8 (item 15): the check for a newer version, Update now
        // 2.16: neither the library folders' own data nor the month's playlist while another
        // computer's library is in use (that computer keeps its own)
        if !self.connlib.is_connected() {
            self.libdata_tick(); // 2.8 (item 13): the library folders' own data, written when due
        }
        self.scrobble_tick(); // 2.8 (item 18): one request of the listening services at a time
        if !self.connlib.is_connected() {
            self.monthly_tick(); // 2.10: the month's For You playlist
        }
        self.recap_tick(&ctx); // 2.22 (item 20): the year's recap on 2 December
        self.apply_settings_due(&ctx);
        self.theme_tick(); // 2.12: the theme used before the one in use
        self.link_tick(); // 2.55: the devices and computers paired by a code
        self.net_tick(); // 2.13 (item 10): sharing the library, the Network page's answers
        self.play_on_tick(); // 2.13 (batch 2): the network players found, one given up
        self.remote_tick(); // 2.13 (batch 3): the paired remote
        self.connlib_tick(); // 2.16: another computer's library in use
        self.device_eq_tick(); // 2.14 (item 7): the equalizer paired with the output device
        self.dsp_score_tick(); // 2.15 (item 14): the DSP score of Playback info, measured
        self.webinfo_tick(); // 2.32: artist photos and album descriptions found
        self.wiki_genres_tick(); // 2.65: albums' genres found, or the setting changed
        if let Some(at) = self.search_due {
            if Instant::now() >= at {
                self.search_due = None;
                self.search_query = self.search.trim().to_string();
                if self.search_query.is_empty() {
                    // the results are gone: Back no longer returns to them (2.3)
                    self.back.retain(|p| *p != Page::Search);
                    self.forward.retain(|p| *p != Page::Search);
                    // (a phone's Search tab stays, showing the recent searches, APK 1.2)
                    if self.page == Page::Search && !crate::phone::is_phone(&ctx) {
                        let back = self.search_from.take().unwrap_or(Page::Albums);
                        self.page = back;
                    }
                } else if self.page != Page::Search {
                    self.search_from = Some(self.page.clone());
                    self.page = Page::Search;
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.state_dirty && self.state_saved.elapsed() > Duration::from_secs(10) {
            self.save_state();
        }
        // 2.6 (1ac): Esc closes a menu open when the frame began, and only then clears a page's search box
        self.page_search.popup_open = egui::Popup::is_any_open(&ctx);
        self.page_search.box_rect = None;
        self.idle_tick(&ctx); // 2.52: an add-on's stage that comes when nobody uses the player
        self.addon_keys(&ctx); // 2.56
        self.keys(&ctx);
        let pal = look::current(&ctx);

        // 2.5: the sidebar on the left or the right at its width (its edge can be dragged, and the
        // width is kept when the pointer lets go), the playback bar at the top or the bottom (layoutwin.rs)
        self.layout_tick();
        let lay = self.state.layout.clone();
        // 2.11 (issue #13 item 16): the full-screen player covers the window, in every layout
        self.full_screen_tick(&ctx);
        // APK 1.1 (the user's report on 1.0: "No animations"): on a phone the full-screen player
        // slides up over the page when it opens and down when it is left (`phoneanim.rs`)
        // APK 1.2: a finger pulling it down moves it along over the page (`player_pull()`)
        crate::phone::phone_scrolling(&ctx, crate::phone::is_phone(&ctx)); // APK 1.2: stiff ends, thin bars
        // (APK 1.2: the full-screen player in place, unless Up Next moves it this frame, `phonequeue.rs`)
        ctx.set_transform_layer(egui::LayerId::background(), egui::emath::TSTransform::IDENTITY);
        // (Android 1.17: not while an add-on's screen covers it: a finger there is that screen's)
        let moves = crate::phone::is_phone(&ctx) && self.addons.stage.is_none();
        let pull = if moves && self.full_screen.is_some() { self.player_pull(&ctx) } else { 0.0 };
        let slide = if moves { self.player_slide(&ctx) } else { None };
        let slide = slide.or_else(|| (pull > 0.0).then(|| pull / ctx.viewport_rect().height().max(1.0)));
        if self.addons.stage.is_some() {
            crate::addonstage::stage_ui(self, ui, &pal); // an add-on's stage covers the window
        } else if self.full_screen.is_some() && slide.is_none() {
            let bg = self.full_screen_background(&pal);
            egui::CentralPanel::default().frame(Frame::new().fill(bg)).show(ui, |ui| self.full_screen_ui(ui, &pal));
        } else if let Some(hidden) = slide {
            self.profiles.button = None;
            self.rail.rect = None;
            self.now_panel.rect = None;
            self.layout_ui.sidebar_rect = None;
            self.layout_ui.force_width = true;
            self.phone_ui(ui, &pal);
            self.player_over(&ctx, &pal, hidden);
        } else if crate::phone::is_phone(&ctx) {
            // issue #13 item 9: a phone held upright gets the phone layout in every theme (`phone.rs`)
            self.profiles.button = None;
            self.rail.rect = None;
            self.now_panel.rect = None;
            self.layout_ui.sidebar_rect = None;
            self.layout_ui.force_width = true;
            self.phone_ui(ui, &pal);
        } else {
            self.profiles.button = None; // 2.28: drawn again by the layouts that have it
            if lay.skinhead() {
                // 2.11: the Skin Head layout: a top bar instead of the sidebar (`skinhead.rs`); the
                // sidebar gets the layout's width back when the style changes again
                egui::Panel::top("player-topbar")
                    .resizable(false)
                    .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin { left: 20, right: 20, top: 8, bottom: 6 }))
                    .show(ui, |ui| self.skinhead_bar(ui, &pal));
                self.rail.rect = None;
                self.ethical.headings.clear();
                self.ethical.list = None;
                self.layout_ui.sidebar_rect = None;
                self.layout_ui.force_width = true;
            } else if lay.mainstream() {
                // 2.11: the Mainstream layout's icon rail instead of the sidebar (`rail.rs`); the
                // sidebar gets the layout's width back when the style changes again
                let rail = if lay.sidebar_right() { egui::Panel::right("player-rail") } else { egui::Panel::left("player-rail") };
                let shown = rail
                    .exact_size(realhires::layout::RAIL_WIDTH as f32)
                    .resizable(false)
                    .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(8, 14)))
                    .show(ui, |ui| self.rail_ui(ui, &pal));
                self.rail.rect = Some(shown.response.rect);
                self.layout_ui.sidebar_rect = None;
                self.layout_ui.force_width = true;
            } else {
                self.rail.rect = None;
                let want = lay.sidebar_width as f32;
                let side = if lay.sidebar_right() { egui::Panel::right("player-sidebar") } else { egui::Panel::left("player-sidebar") };
                let side = side
                    .resizable(true)
                    .default_size(want)
                    .size_range(realhires::layout::SIDEBAR_MIN_WIDTH as f32..=realhires::layout::SIDEBAR_MAX_WIDTH as f32)
                    .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(12, 14)));
                // only a drag of its edge changes the width that is kept; any other difference (a window
                // too narrow for it, a reset or an import) gives the layout's width back
                let down = ctx.input(|i| i.pointer.any_down());
                let drawn = self.layout_ui.sidebar_rect.map(|r| r.width().round() as i64);
                let force = std::mem::take(&mut self.layout_ui.force_width)
                    || (!down && !self.layout_ui.edge_dragged && drawn.is_some_and(|w| w != lay.sidebar_width));
                let side = if force { side.exact_size(want) } else { side };
                // 2.11: the Ethical layout's sidebar in sections (`ethical.rs`)
                let shown = if lay.ethical() {
                    side.show(ui, |ui| self.ethical_sidebar(ui, &pal))
                } else {
                    self.ethical.headings.clear();
                    self.ethical.list = None;
                    side.show(ui, |ui| self.sidebar(ui, &pal))
                };
                self.layout_ui.sidebar_rect = Some(shown.response.rect);
                let width = shown.response.rect.width().round() as i64;
                if down && !force && drawn.is_some_and(|w| w != width) {
                    self.layout_ui.edge_dragged = true;
                }
                if !down && std::mem::take(&mut self.layout_ui.edge_dragged) && width != lay.sidebar_width {
                    self.change_layout("sidebar_width", realhires::json::Value::Int(width));
                }
            }
            let bar = if lay.bar_bottom() { egui::Panel::bottom("player-bar") } else { egui::Panel::top("player-bar") };
            bar.exact_size(70.0)
                .resizable(false)
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::symmetric(14, 8)))
                .show(ui, |ui| self.playback_bar(ui, &pal));
            // 2.28: the Mainstream layout's Now Playing view, at the right of the page
            if self.now_panel_shown(&ctx) {
                let shown = egui::Panel::right("player-now-panel")
                    .exact_size(crate::nowpanel::WIDTH)
                    .resizable(false)
                    .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::same(14)))
                    .show(ui, |ui| self.now_panel_ui(ui, &pal));
                self.now_panel.rect = Some(shown.response.rect);
            } else {
                self.now_panel.rect = None;
                self.now_panel.hits.clear();
            }
            if self.show_up_next {
                egui::Panel::right("player-up-next")
                    .default_size(300.0)
                    .resizable(true)
                    .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::same(14)))
                    .show(ui, |ui| self.up_next(ui, &pal));
            }
            self.addon_side_ui(ui, &pal); // 2.56
            if lay.mainstream() {
                // 2.11: the search box and the background jobs above the page (`rail.rs`)
                egui::Panel::top("player-topbar")
                    .resizable(false)
                    .frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 28, right: 20, top: 10, bottom: 2 }))
                    .show(ui, |ui| self.top_bar_ui(ui, &pal));
            }
            // 2.16: another computer's library in use: its name and Disconnect, above the page
            // in every layout
            self.connected_panel(ui, &pal);
            egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
                if self.page == Page::Quality {
                    self.scanner.page(ui);
                } else {
                    // (2.60: the remote of an add-on fills the page to its edges)
                    let margin = if self.on_addon_remote() { Margin::ZERO } else { Margin::symmetric(28, 18) };
                    Frame::new().inner_margin(margin).show(ui, |ui| self.content(ui, &pal));
                }
            });
        }
        self.page_search.frame_end(); // 2.6 (1ac): Ctrl/Cmd+F for a page that drew no box is dropped
        if crate::phone::is_phone(&ctx) {
            self.phone_note(&ctx, &pal);
        }
        self.windows(&ctx, &pal);
        self.arrow_keys(&ctx); // 2.31 (issue #13 item 32)
        self.pointer_tick(&ctx); // 2.6 (1w): last, after everything that sets a cursor
        self.mini_tick(&ctx); // 2.41: the mini player
        self.mini_show(&ctx);
        self.ask_for_frames(&ctx);
    }

    /// The next frame (or, while the window is hidden, the next `logic()`) the player needs:
    /// often while a song plays, soon while the engine has work for `poll()`.
    fn ask_for_frames(&self, ctx: &egui::Context) {
        if self.is_playing() {
            let fast = self.page == Page::NowPlaying || self.full_screen.is_some();
            ctx.request_repaint_after(Duration::from_millis(if fast { 50 } else { 200 }));
        } else if self.engine.regain_pending() || self.engine.retake_pending() || self.engine.restart_pending() {
            // a paused song's new ReplayGain, a song a write let go of, or a change of the DSP chain (`Engine::poll`)
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.message.as_ref().is_some_and(|m| m.1.is_some()) || self.lib_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// 2.12 (the user's report of 2026-12-09, "if im tabbed out, song stops playing"): while
    /// the window is hidden (minimised, or covered by other windows where the system says so),
    /// eframe 0.37 runs only `App::logic()` and never `ui()`, so nothing started the next song
    /// when one ended, and the play history, scrobbling, the add-ons and the Windows taskbar's
    /// buttons stood still.  This does the playback part of `ui()`'s work then, and asks to be
    /// called again as `ui()` asks for frames.  A shown window is left to `ui()`.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().visible()) != Some(false) {
            return;
        }
        self.poll_engine();
        self.taskbar_tick();
        self.media_controls_tick();
        self.discord_tick();
        self.track_listening();
        self.places_tick();
        self.dsp_tick();
        self.addons_tick();
        self.scrobble_tick();
        self.link_tick();
        self.net_tick();
        self.play_on_tick();
        self.remote_tick();
        self.connlib_tick();
        self.autolists_tick(); // 2.59.1: the next song may be one to leave out
        self.device_eq_tick();
        self.video_tick(ctx); // 2.57
        self.keep_awake(false); // 2.52
        if self.mini.open {
            self.covers.poll(ctx); // 2.41: the next song's cover, for the mini player
            self.mini_tick(ctx);
        }
        if self.state_dirty && self.state_saved.elapsed() > Duration::from_secs(10) {
            self.save_state();
        }
        self.ask_for_frames(ctx);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        // the mouse's back and forward buttons, on every page; Alt+Left / Alt+Right
        // (Cmd+[ / Cmd+] on macOS) when no text field has the keyboard (2.1)
        let typing = ctx.egui_wants_keyboard_input();
        let (back, forward) = ctx.input(|i| {
            let mac = cfg!(target_os = "macos");
            let key = |arrow, bracket| {
                if mac {
                    i.modifiers.mac_cmd && i.key_pressed(bracket)
                } else {
                    i.modifiers.alt && !i.modifiers.ctrl && i.key_pressed(arrow)
                }
            };
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1)
                    || (!typing && key(egui::Key::ArrowLeft, egui::Key::OpenBracket)),
                i.pointer.button_pressed(egui::PointerButton::Extra2)
                    || (!typing && key(egui::Key::ArrowRight, egui::Key::CloseBracket)),
            )
        });
        if back {
            self.go_back();
        } else if forward {
            self.go_forward();
        }
        // 2.31 (item 32): ← → ↑ ↓ are read once the page and the windows have drawn (`arrow_keys()`);
        // a widget given the keyboard with Tab moves it on with them (egui), and a slider steps
        let tabbed = ctx.memory(|m| m.focused().is_some());
        self.arrows_free =
            !typing && !tabbed && !self.page_search.popup_open && (self.page != Page::Quality || self.full_screen.is_some());
        if (self.page == Page::Quality && self.addons.stage.is_none()) || typing {
            return;
        }
        let (space, right, left, cmd_f, cmd_l) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.modifiers.command && i.key_pressed(egui::Key::ArrowRight),
                i.modifiers.command && i.key_pressed(egui::Key::ArrowLeft),
                i.modifiers.command && i.key_pressed(egui::Key::F),
                i.modifiers.command && i.key_pressed(egui::Key::L),
            )
        });
        if cmd_l {
            self.lyrics_button();
        }
        if space {
            self.toggle_play();
        }
        if right && self.now.is_some() {
            self.next();
        }
        if left && self.now.is_some() {
            self.previous();
        }
        if cmd_f && !self.focus_page_search() {
            // 2.6 (1ac): the page's own search box, else (a page without one) the sidebar's
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("player-search")));
        }
    }

    /// 2.31 (issue #13 item 32, the user's ask of 2026-12-12): ← and → (without Ctrl, Cmd, Alt
    /// or Shift) play the previous or the next song, ↑ and ↓ turn the volume up or down a step
    /// (held down, they go on), in every layout and in full screen.  They are left alone while
    /// a text field, a menu or the Quality Check page has the keys (`keys()`), and when
    /// something drawn this frame took them (the jacket under the pointer turns with ← and →,
    /// a list of a window chooses with ↑ and ↓): read last, only what is left is the player's.
    fn arrow_keys(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.arrows_free) {
            return;
        }
        let [left, right, up, down] = ctx.input_mut(|i| {
            let mut n = [0usize; 4];
            i.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, modifiers, repeat, .. } = e else { return true };
                let k = match key {
                    egui::Key::ArrowLeft => 0,
                    egui::Key::ArrowRight => 1,
                    egui::Key::ArrowUp => 2,
                    egui::Key::ArrowDown => 3,
                    _ => return true,
                };
                if !modifiers.is_none() {
                    return true;
                }
                // a held ← or → skips one song, not one per repeat
                if !(k < 2 && *repeat) {
                    n[k] += 1;
                }
                false
            });
            n
        });
        if self.now.is_some() {
            if right > 0 {
                self.next();
            } else if left > 0 {
                self.previous();
            }
        }
        let steps = up as f64 - down as f64;
        if steps != 0.0 {
            self.set_volume(self.state.volume + steps * VOLUME_STEP);
        }
    }

    pub(crate) fn sidebar(&mut self, ui: &mut Ui, pal: &Palette) {
        // 2.5: a right click on the sidebar where there is no entry: Customize Layout…
        let bg = ui.interact(ui.max_rect(), ui.scope_id().with("sidebar-background"), egui::Sense::click());
        bg.context_menu(|ui| self.layout_menu_item(ui));
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            // cut to the sidebar's width (2.28): a wider row (the name in a wide font, such as
            // macOS's) made the panel grow and shrink in turns, every frame
            ui.add(egui::Label::new(RichText::new(realhires::APP_NAME).font(look::title(17.0)).color(pal.text)).truncate());
        });
        ui.add_space(10.0);
        let search = egui::TextEdit::singleline(&mut self.search)
            .id(egui::Id::new("player-search"))
            .hint_text(tr!("Search"))
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(8, 5));
        if ui.add(search).changed() {
            self.search_due = Some(Instant::now() + Duration::from_millis(200));
        }
        ui.add_space(10.0);
        // room at the bottom for Quality Check, Settings and the library status (2.30, 1br: as
        // much as they took, so the list above ends where they begin)
        let height = ui.available_height() - sidebar_foot_room(ui, "standard");
        // 2.5: the entries the layout shows, in its order (layoutwin.rs); a right click: Customize Layout…
        egui::ScrollArea::vertical().id_salt("sidebar").max_height(height.max(100.0)).auto_shrink([false, true]).show(ui, |ui| {
            self.sidebar_entries_ui(ui, pal);
        });
        let foot = ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            // 2.6 (1s, jobs.rs): what runs in the background (the library update, lyrics,
            // MusicBrainz, moods, loudness), the most important at the very bottom with its bar
            // and ×, and "+N more" opening a panel with the rest
            self.jobs_area(ui, pal);
            // Settings, and Quality Check above it (always there unless the layout hides it, 2.1)
            self.sidebar_foot_ui(ui, pal);
        });
        remember_sidebar_foot(ui, "standard", foot.response.rect.height());
    }

    fn playback_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let has = self.now.is_some();
        let full = ui.available_rect_before_wrap();
        ui.allocate_ui_with_layout(full.size(), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // left: transport
            self.transport_buttons(ui, 1.0);
            // right part is laid out from the right edge
            // (2.5: the LCD gets narrower in a 1024-pixel window instead of running under the
            // buttons at its right, where its quality badge could not be seen or hovered)
            // (2.11: room for the full-screen button too; the LCD may be 180 wide then)
            let mainstream = self.state.layout.mainstream();
            // (2.30: the sleep timer after Repeat took 32 pixels, and in a 1024-pixel window the
            // buttons at the right then ran over the LCD's quality badge. The buttons' width
            // without the volume slider is measured as they are drawn (`fixed`, an estimate in the
            // first frame), and where the LCD would be narrower than 180 the volume slider gives
            // up the pixels, down to 48)
            let fixed_key = ui.scope_id().with("bar-right-fixed");
            let fixed: f32 = ui.data(|d| d.get_temp(fixed_key)).unwrap_or(if mainstream { 330.0 } else { 300.0 });
            // 2.41: the mini player's button, where the others leave room for it
            let mini = crate::miniplayer::bar_has_room(ui.available_width(), fixed);
            let fixed = if mini { fixed + 32.0 } else { fixed };
            let vol_w = (ui.available_width() - 16.0 - 180.0 - fixed).clamp(48.0, 96.0);
            let right_w = fixed + vol_w;
            let lcd_w = (ui.available_width() - right_w - 16.0).clamp(180.0, 720.0);
            let gap = ((ui.available_width() - right_w - lcd_w) / 2.0).max(8.0);
            ui.add_space(gap);
            self.lcd(ui, pal, lcd_w);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // (2.30: the slider takes exactly `vol_w`; egui's Slider is `slider_width` wide
                // whatever size it is added with)
                ui.spacing_mut().slider_width = vol_w;
                let right_edge = ui.max_rect().right();
                // 2.11 (issue #13 item 16): the full-screen player, in every layout
                let fs = icons::button(ui, Icon::FullScreen, 28.0, false, true, tr!("Full screen"));
                self.fs_buttons.bar = Some(fs.rect);
                if fs.clicked() {
                    self.toggle_full_screen();
                }
                self.mini.bar = None;
                if mini {
                    let r = icons::button(ui, Icon::MiniPlayer, 28.0, self.mini.open, true, tr!("Mini player"));
                    self.mini.bar = Some(r.rect);
                    if r.clicked() {
                        self.toggle_mini();
                    }
                }
                // 2.28: the Mainstream layout's Now Playing view at the right of the page
                if mainstream {
                    let on = !self.now_panel.hidden;
                    let r = icons::button(ui, Icon::SidePanel, 28.0, on && self.now.is_some(), true, tr!("Now Playing View"));
                    self.fs_buttons.now_panel = Some(r.rect);
                    if r.clicked() {
                        self.toggle_now_panel();
                    }
                }
                self.volume_controls(ui, vol_w);
                // 2.13 (item 10, batch 2): play on a network player
                self.play_on_button(ui, pal, 28.0);
                ui.add_space(6.0);
                let eq = icons::button(ui, Icon::Equalizer, 28.0, self.state.eq.enabled, true, tr!("Equalizer (right-click: DSP Manager)"));
                if eq.clicked() {
                    self.eq_open = !self.eq_open;
                }
                if eq.secondary_clicked() {
                    self.open_dsp(); // 2.5: a right click opens the DSP Manager
                }
                self.eq_button = Some(eq.rect);
                if icons::button(ui, Icon::UpNext, 28.0, self.show_up_next, true, tr!("Up Next")).clicked() {
                    self.show_up_next = !self.show_up_next;
                }
                let lyrics_on = self.page == Page::NowPlaying && self.np_switch_value() == Some(NpTab::Lyrics);
                if icons::button(ui, Icon::Lyrics, 28.0, lyrics_on, true, tr!("Lyrics")).clicked() {
                    self.lyrics_button();
                }
                let now_path = self.now.as_ref().map(|n| n.path.clone());
                // (2.56: the add-ons' commands for the player are there without a song too)
                let more = has || !self.addons.list.commands_for("player").is_empty();
                let r = icons::button(ui, Icon::More, 28.0, false, more, tr!("More"));
                egui::Popup::menu(&r).show(|ui| {
                    if let Some(p) = now_path.clone() {
                        self.song_menu(ui, &p);
                    }
                    self.addon_player_menu(ui);
                });
                let disliked = now_path.as_ref().is_some_and(|p| self.state.is_disliked(p));
                if icons::button(ui, Icon::ThumbDown, 28.0, disliked, has, if disliked { tr!("Remove dislike") } else { tr!("Dislike") }).clicked() {
                    if let Some(p) = now_path.clone() {
                        self.toggle_dislike(&p);
                    }
                }
                let liked = now_path.as_ref().is_some_and(|p| self.state.is_liked(p));
                let heart = if liked { Icon::HeartFilled } else { Icon::Heart };
                let hb = icons::button(ui, heart, 28.0, liked, has, if liked { tr!("Unlike") } else { tr!("Like") });
                // (2.30) what the buttons took without the slider, for the next frame
                let measured = right_edge - hb.rect.left() - vol_w;
                if (measured - fixed).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(fixed_key, if mini { measured - 32.0 } else { measured }));
                    ui.ctx().request_repaint();
                }
                if hb.clicked() {
                    if let Some(p) = now_path {
                        self.toggle_like(&p);
                    }
                }
            });
        });
    }

    /// Shuffle, Previous, Play/Pause, Next and Repeat, left to right (the playback bar's, and
    /// 2.11's full-screen player's at `scale` times the size).
    pub(crate) fn transport_buttons(&mut self, ui: &mut Ui, scale: f32) {
        self.shuffle_button(ui, scale);
        self.previous_button(ui, scale);
        self.play_button(ui, scale);
        self.next_button(ui, scale);
        self.repeat_button(ui, scale);
        self.sleep_timer_button(ui, scale);
    }

    /// Shuffle and its menu of modes (the transport's first button).
    pub(crate) fn shuffle_button(&mut self, ui: &mut Ui, scale: f32) {
        let shuffle_on = self.state.shuffle != "off";
        let tip = tr!("Shuffle: {mode}", mode = i18n::tr(shuffle_label(&self.state.shuffle)));
        let r = icons::button(ui, Icon::Shuffle, 30.0 * scale, shuffle_on, true, &tip);
        self.shuffle_button = r.rect;
        egui::Popup::menu(&r).show(|ui| self.shuffle_menu(ui));
    }

    /// Shuffle's menu: its modes, and keeping to one of the playing song's moods (the
    /// transport's Shuffle on a click, the phone's full-screen Shuffle when held).
    pub(crate) fn shuffle_menu(&mut self, ui: &mut Ui) {
        // (on a phone the rows of its other menus, APK 1.2)
        use crate::popmenu::{choice, heading, sep};
        let shuffle_on = self.state.shuffle != "off";
        heading(ui, tr!("Shuffle"));
        for m in SHUFFLE_MODES {
            if choice(ui, Icon::Shuffle, i18n::tr(shuffle_label(m)), self.state.shuffle == m, true) {
                self.set_shuffle(m);
                ui.close();
            }
        }
        // 2.23 (issue #13 item 25): one of the playing song's moods alone, when it has several
        let picked = self.shuffle_mood_only().map(str::to_string);
        let mut choices = self.shuffle_mood_choices();
        if let Some(p) = picked.as_ref().filter(|p| !choices.contains(p)) {
            choices.push(p.clone()); // still kept to it, so it can be turned off here
        }
        if !choices.is_empty() {
            sep(ui);
            heading(ui, tr!("Keep to one mood"));
            for m in &choices {
                let selected = picked.as_deref() == Some(m.as_str());
                if crate::phone::is_phone(ui.ctx()) {
                    if choice(ui, Icon::Mood, &tr!("Only {mood}", mood = crate::moodpages::label_name("mood", m)), selected, shuffle_on) {
                        self.set_shuffle_mood(if selected { None } else { Some(m) });
                        ui.close();
                    }
                    continue;
                }
                let r = ui.add_enabled(shuffle_on, egui::Button::selectable(selected, tr!("Only {mood}", mood = crate::moodpages::label_name("mood", m))));
                let r = if shuffle_on {
                    r.on_hover_text(tr!("While shuffling, only songs in this mood come next. Click it again to go back."))
                } else {
                    r.on_disabled_hover_text(tr!("Turn shuffle on to keep to one mood."))
                };
                if r.clicked() {
                    self.set_shuffle_mood(if selected { None } else { Some(m) });
                    ui.close();
                }
            }
        }
    }

    pub(crate) fn previous_button(&mut self, ui: &mut Ui, scale: f32) {
        let has = self.now.is_some();
        if icons::button(ui, Icon::Previous, 34.0 * scale, false, has, tr!("Previous")).clicked() {
            self.previous();
        }
    }

    pub(crate) fn play_button(&mut self, ui: &mut Ui, scale: f32) {
        let play_icon = if self.is_playing() { Icon::Pause } else { Icon::Play };
        if icons::button(ui, play_icon, 42.0 * scale, false, true, if self.is_playing() { tr!("Pause") } else { tr!("Play") }).clicked() {
            self.toggle_play();
        }
    }

    pub(crate) fn next_button(&mut self, ui: &mut Ui, scale: f32) {
        let has = self.now.is_some();
        if icons::button(ui, Icon::Next, 34.0 * scale, false, has, tr!("Next")).clicked() {
            self.next();
        }
    }

    /// Repeat and its menu of modes.
    pub(crate) fn repeat_button(&mut self, ui: &mut Ui, scale: f32) {
        let rep = self.state.repeat.as_str();
        let rep_icon = match rep {
            "song" => Icon::RepeatOne,
            "stop" => Icon::RepeatStop,
            _ => Icon::Repeat,
        };
        let tip = tr!("Repeat: {mode}", mode = i18n::tr(repeat_label(rep)));
        let r = icons::button(ui, rep_icon, 30.0 * scale, rep != "off", true, &tip);
        egui::Popup::menu(&r).show(|ui| self.repeat_menu(ui));
    }

    /// Repeat's menu of modes (the transport's Repeat on a click, the phone's full-screen
    /// Repeat when held).
    pub(crate) fn repeat_menu(&mut self, ui: &mut Ui) {
        crate::popmenu::heading(ui, tr!("Repeat"));
        for m in REPEAT_MODES {
            let icon = match m {
                "song" => Icon::RepeatOne,
                "stop" => Icon::RepeatStop,
                _ => Icon::Repeat,
            };
            if crate::popmenu::choice(ui, icon, i18n::tr(repeat_label(m)), self.state.repeat == m, true) {
                self.set_repeat(m);
                ui.close();
            }
        }
    }

    pub(crate) fn sleep_timer_button(&mut self, ui: &mut Ui, scale: f32) {
        // 2.30 (issue #13 item 30): the sleep timer
        let tip = match self.sleep_text() {
            Some(t) => tr!("Sleep timer: {what}", what = t),
            None => tr!("Sleep timer").to_string(),
        };
        if let Some(SleepTimer::At(t)) = self.sleep {
            // the tip's minutes go on, and the time up is noticed while nothing else happens
            let left = t.saturating_duration_since(Instant::now());
            ui.ctx().request_repaint_after(left.min(Duration::from_secs(30)));
        }
        let r = icons::button(ui, Icon::Clock, 26.0 * scale, self.sleep.is_some(), true, &tip);
        self.sleep_button = r.rect;
        // its minutes can be typed in, so a click inside it leaves it open
        crate::popmenu::show(&r, egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside), |ui| self.sleep_menu(ui));
    }

    /// The volume slider (`width` pixels) and the mute button, laid out from the right (the
    /// playback bar's, and the full-screen player's).
    pub(crate) fn volume_controls(&mut self, ui: &mut Ui, width: f32) {
        // bit-perfect playback: the gain is exactly 1, so the slider shows full volume and cannot move
        // 2.53: while the songs play on a paired computer, the volume is that computer's
        let there = self.engine.remote().filter(|r| r.is_computer()).map(|r| r.volume().unwrap_or((1.0, true)));
        let bit_perfect = there.map_or(self.scanner.cfg.bit_perfect, |t| t.1);
        let volume = there.map_or(self.state.volume, |t| t.0);
        let muted = if there.is_some() { volume <= 0.0 } else { self.state.muted };
        let mut v = if bit_perfect { 1.0 } else { volume as f32 };
        let slider = ui
            .add_enabled_ui(!bit_perfect, |ui| {
                ui.add_sized([width, 20.0], egui::Slider::new(&mut v, 0.0..=1.0).show_value(false))
            })
            .inner;
        let slider = if there.is_some() {
            slider.on_disabled_hover_text(tr!("Its volume is set on its amplifier or DAC (bit-perfect playback)."))
        } else if bit_perfect {
            slider.on_disabled_hover_text(tr!("Bit-perfect playback is on: set the volume on your amplifier or DAC"))
        } else {
            slider
        };
        if slider.changed() {
            self.set_volume(v as f64);
        }
        let vol_icon = if muted || volume <= 0.0 { Icon::SpeakerMuted } else { Icon::Speaker };
        if icons::button(ui, vol_icon, 28.0, false, true, if muted { tr!("Unmute") } else { tr!("Mute") }).clicked() {
            self.toggle_mute();
        }
    }

    fn go_back_from_now(&mut self) {
        let back = self.back.pop().unwrap_or(Page::Albums);
        self.page = back;
    }

    /// The Lyrics button and Ctrl/Cmd+L: elsewhere they open Now Playing with the lyrics; on
    /// Now Playing they hide or show the lyrics (hidden, the cover is in the middle) and the
    /// page stays (2.1, as the user asked).
    pub fn lyrics_button(&mut self) {
        if self.page == Page::NowPlaying {
            if self.np_tab != NpTab::Lyrics {
                self.show_np_lyrics();
            } else {
                self.toggle_np_lyrics();
            }
        } else {
            self.show_np_lyrics();
            self.go(Page::NowPlaying);
        }
    }

    /// Now Playing's switch: Lyrics, Up Next or Details (kept for the session).  2.6 (1j):
    /// Lyrics chosen again while it is chosen hides or shows the lyrics, as the Lyrics button
    /// does; Up Next and Details always show their view.
    pub fn set_np_tab(&mut self, tab: NpTab) {
        if tab == NpTab::Lyrics && self.np_tab == NpTab::Lyrics && self.page == Page::NowPlaying {
            self.toggle_np_lyrics();
        } else if tab == NpTab::Lyrics {
            self.show_np_lyrics();
        } else {
            self.np_tab = tab;
            self.lyrics_hidden = false;
        }
    }

    /// The Lyrics view, asked for: the lyrics shown, and for a song without lyrics its lyrics
    /// half with Get lyrics opened (2.6, 1al).
    pub(crate) fn show_np_lyrics(&mut self) {
        self.np_tab = NpTab::Lyrics;
        self.lyrics_hidden = false;
        self.lyrics_opened = self.now.as_ref().map(|n| n.path.clone());
    }

    /// The Lyrics view chosen again: the lyrics hidden or shown (2.6, 1j); for a song without
    /// lyrics its empty lyrics half closed or opened instead (1al), so the cover is in the
    /// middle with Get lyrics under it, or on its side with Get lyrics in the lyrics half.
    fn toggle_np_lyrics(&mut self) {
        let path = self.now.as_ref().map(|n| n.path.clone());
        if path.is_some() && self.lyrics_of_now().is_none() {
            if !self.lyrics_hidden && self.lyrics_opened == path {
                self.lyrics_opened = None;
            } else {
                self.lyrics_hidden = false;
                self.lyrics_opened = path;
            }
        } else {
            self.lyrics_hidden = !self.lyrics_hidden;
        }
    }

    /// The segment Now Playing's switch draws chosen: Lyrics only while the lyrics are shown
    /// (2.6, 1j), so not for a song without lyrics whose lyrics half is closed (1al).
    pub fn np_switch_value(&mut self) -> Option<NpTab> {
        if self.lyrics_hidden || self.np_mode() == NpMode::NoLyrics {
            None
        } else {
            Some(self.np_tab)
        }
    }

    /// How Now Playing is laid out now (2.3).
    pub fn np_mode(&mut self) -> NpMode {
        if self.now.is_none() {
            return NpMode::Nothing;
        }
        if self.lyrics_hidden {
            return NpMode::Centred;
        }
        if self.np_tab == NpTab::Lyrics {
            match self.lyrics_of_now() {
                Some(ShownLyrics::Instrumental) => return NpMode::Instrumental,
                // 2.6 (1v): the cover in the middle, Get lyrics under it; 1al: the halves, with Get
                // lyrics in the lyrics half, once the Lyrics button opened them for this song
                None if self.lyrics_opened.as_ref().is_some_and(|p| self.now.as_ref().is_some_and(|n| n.path == *p)) => {
                    return NpMode::Halves
                }
                None => return NpMode::NoLyrics,
                Some(_) if self.lyrics_wide => return NpMode::Wide,
                _ => {}
            }
        }
        NpMode::Halves
    }

    /// Now Playing's Lyrics only (2.3): the cover goes and the lyrics fill the page, one step
    /// larger; pressed again (or Esc) the cover comes back.  Kept for the session.
    /// 2.54: a music video in the cover's place goes with it.
    pub fn toggle_lyrics_wide(&mut self) {
        if self.video_win.as_ref().is_some_and(|w| w.place == Where::Cover) {
            self.close_video();
            self.lyrics_wide = true;
            return;
        }
        self.lyrics_wide = !self.lyrics_wide;
    }

    /// Now Playing's jacket (2.3, 2.5): the cover (false) or its back, the album's songs
    /// (true), from the dots; kept for the session.  The jacket turns over (`turn_jacket()`).
    pub fn set_np_side(&mut self, songs: bool) {
        self.turn_jacket(songs, 0);
    }

    /// A page's name as Now Playing's back link shows it (2.3): an album's, playlist's,
    /// folder's, artist's (genre's…) own name, else the page's title.
    pub fn page_label(&self, page: &Page) -> String {
        match page {
            Page::Album(key) => {
                if let Some(&i) = self.lib.album_index.get(key) {
                    return tr_name(&self.lib.albums[i].title).to_string();
                }
            }
            Page::Playlist(id) => {
                if let Some(p) = self.state.playlist(id) {
                    return p.name.clone();
                }
            }
            Page::Group(kind, name) => return group_label(kind, name), // 2.6 (1t): the folder's label
            Page::Tab(name) => return name.clone(),
            Page::Place(key) => {
                let name = self.place_name(key);
                if !name.is_empty() {
                    return name;
                }
            }
            Page::Mood(kind, label) => return crate::moodpages::label_name(kind, label).to_string(), // 2.4
            Page::GenrePlays(genre) => return tr_name(genre).to_string(), // 2.6.2 (1bf)
            Page::Mix(id) => return i18n::tr(crate::foryou::mix_name(id)).to_string(), // 2.5
            Page::Network(key) => {
                if let Some(location) = crate::remotectl::is_remote_key(key) {
                    return self.remote_name(location); // 2.13 (batch 3): a player to control
                }
                if let Some(location) = crate::phonesend::is_phone_key(key) {
                    return self.remote_name(location); // 2.43
                }
                if let Some((addon, location)) = crate::addonremote::is_addon_key(key) {
                    return self.far_addon_name(addon, location); // 2.60
                }
                if let Some((_, _, title)) = crate::netpage::parse_key(key) {
                    if !title.is_empty() {
                        return title.to_string();
                    }
                }
            }
            Page::Folders(folder) => {
                // with one library folder, Folders shows that folder (as Python's page does)
                let roots: Vec<String> = self.scanner.cfg.library_folders.iter().map(|f| realhires::paths::abspath(f)).collect();
                let shown = folder.clone().or_else(|| (roots.len() == 1).then(|| roots[0].clone()));
                if let Some(f) = shown {
                    let name = realhires::paths::file_name(&f);
                    return if name.is_empty() { f } else { name };
                }
            }
            _ => {}
        }
        page.shown_title().to_string()
    }

    /// The name of the page Back returns to, when there is one (2.3).
    pub fn back_label(&self) -> Option<String> {
        self.back.last().map(|p| self.page_label(p))
    }

    /// The album page of a song's album.
    pub fn open_album_of(&mut self, path: &str) {
        if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()) {
            self.go(Page::Album(key));
        }
    }

    /// Up Next (Now Playing): play that song now; the queue continues after it.
    pub fn jump_up_next(&mut self, i: usize) {
        // PlayQueue::jump() also handles the songs queued with Play Next / Add to Queue
        if let Some(p) = self.queue.as_mut().and_then(|q| q.jump(i)) {
            self.play_path(&p);
        }
    }

    /// A click on the LCD's cover opens Now Playing, or leaves it when it is shown.
    pub fn cover_clicked(&mut self) {
        if self.page == Page::NowPlaying {
            self.go_back_from_now();
        } else {
            self.go(Page::NowPlaying);
        }
    }

    /// The panel in the middle of the playback bar.
    fn lcd(&mut self, ui: &mut Ui, pal: &Palette, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 54.0), Sense::hover());
        let p = ui.painter_at(rect.expand(2.0));
        p.rect(rect, CornerRadius::same(8), pal.lcd, Stroke::new(1.0, pal.separator), egui::StrokeKind::Inside);
        let Some((now_path, now_active)) = self.now.as_ref().map(|n| (n.path.clone(), n.active)) else {
            p.text(rect.center(), Align2::CENTER_CENTER, realhires::APP_NAME, look::title(15.0), pal.secondary);
            return;
        };
        let path = now_path;
        let track = self.lib.track(&path).cloned().unwrap_or_else(|| Track { path: path.clone(), ..Default::default() });
        // cover
        let cover_rect = Rect::from_min_size(rect.min + vec2(5.0, 5.0), vec2(44.0, 44.0));
        let key = track.song().album_key();
        let paths: Vec<String> = self.lib.album_of(&path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
        let tex = self.covers.get(&key, &paths);
        cover(&p, cover_rect, tex.as_ref(), &track.display_album(), 5);
        let cover_resp = ui.interact(cover_rect, ui.id().with("lcd-cover"), Sense::click());
        if cover_resp.on_hover_text(tr!("Now Playing")).clicked() {
            self.cover_clicked();
        }
        // texts
        let badge = quality_label(&track);
        let badge_font = look::title(10.0);
        let badge_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(badge.clone(), badge_font.clone(), pal.text).size().x) + 12.0;
        let text_left = cover_rect.right() + 10.0;
        let text_right = rect.right() - badge_w - 14.0;
        let mid = (text_left + text_right) / 2.0;
        let clip = Rect::from_x_y_ranges(text_left..=text_right, rect.y_range());
        let tp = ui.painter_at(clip);
        // the title and the album name open the album, each artist name that artist (2.1)
        let has_album = self.lib.album_of(&path).is_some();
        let mut open = None;
        let title = crate::pages::elided(ui, &track.display_title(), look::title(13.0), pal.text, clip.width());
        let trect = Rect::from_center_size(pos2(mid, rect.top() + 13.0), title.size());
        tp.galley(trect.min, title, pal.text);
        self.lcd_links.clear();
        if has_album {
            let r = ui.interact(trect, ui.scope_id().with("lcd-title"), Sense::click());
            if r.hovered() {
                tp.line_segment([pos2(trect.left(), trect.bottom() - 1.0), pos2(trect.right(), trect.bottom() - 1.0)], Stroke::new(1.0, pal.text));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                open = Some(crate::pages::Link::Album);
            }
            self.lcd_links.push((trect, crate::pages::Link::Album));
        }
        self.lcd_message = None;
        let mut show_error = None;
        if self.lcd_note.as_ref().is_some_and(|n| Instant::now() >= n.1) {
            self.lcd_note = None;
        }
        let said = match (&self.message, &self.lcd_note) {
            (Some((m, _)), _) => Some((m, &self.message_entry)),
            (None, Some((m, _, entry))) => Some((m, entry)),
            (None, None) => None,
        };
        match said {
            Some((m, entry)) => {
                // 2.6 (1z): one sentence, shortened to the LCD's width; a click opens its log entry
                // (its cause alone when the whole sentence does not fit; the tooltip holds it)
                let full = tr_text(m).to_string();
                let wide = ui.ctx().fonts_mut(|f| f.layout_no_wrap(full.clone(), look::text(11.5), pal.accent).size().x);
                let shown = if wide <= clip.width() { full.clone() } else { tr_text(realhires::playerror::cause_of(m)).to_string() };
                let galley = crate::pages::elided(ui, &shown, look::text(11.5), pal.accent, clip.width());
                let mrect = Rect::from_center_size(pos2(mid, rect.top() + 29.0), galley.size());
                tp.galley(mrect.min, galley, pal.accent);
                let r = ui.interact(mrect, ui.scope_id().with("lcd-message"), Sense::click());
                if r.hovered() {
                    tp.line_segment([pos2(mrect.left(), mrect.bottom() - 1.0), pos2(mrect.right(), mrect.bottom() - 1.0)], Stroke::new(1.0, pal.accent));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.on_hover_text(format!("{full}\n{}", tr!("Show Log…"))).clicked() {
                    show_error = Some(entry.clone());
                }
                self.lcd_message = Some(mrect);
            }
            None => {
                let artists = self.lib.artists_of(&track);
                let pieces = crate::pages::artist_line(ui, look::text(11.5), pal.secondary, &artists, &track.display_album(), has_album, clip.width());
                let (rects, clicked) = crate::pages::paint_links(ui, &tp, pieces, pos2(mid, rect.top() + 29.0), pal.secondary, ui.scope_id().with("lcd-links"));
                self.lcd_links.extend(rects);
                open = open.or(clicked);
            }
        }
        // seek bar
        let bar = Rect::from_x_y_ranges(text_left + 34.0..=text_right - 38.0, rect.top() + 41.0..=rect.top() + 45.0);
        self.position_bar(ui, &p, pal, bar, ui.id().with("seek"), track.duration, now_active, 10.0);
        // quality badge: a click opens the Playback info
        let brect = Rect::from_center_size(pos2(rect.right() - badge_w / 2.0 - 8.0, rect.center().y), vec2(badge_w, 18.0));
        let bresp = ui.interact(brect, ui.id().with("quality-badge"), Sense::click());
        // 2.3: in the quality's colour (gold for Hi-Res Lossless, the accent for Lossless...)
        let qcol = pal.quality_of(&track);
        let bcol = if bresp.hovered() { look::mix(qcol, pal.text, 0.35) } else { qcol };
        p.rect_stroke(brect, CornerRadius::same(4), Stroke::new(1.0, bcol), egui::StrokeKind::Inside);
        p.text(brect.center(), Align2::CENTER_CENTER, badge, badge_font, bcol);
        // 2.5: hovering it shows the bit rate and sample rate
        if bresp.on_hover_text(format!("{}\n{}", crate::leaderboard::quality_tip(&track), tr!("Playback info"))).clicked() {
            self.open_info();
        }
        match open {
            Some(crate::pages::Link::Artist(name)) => self.open_artist(&name),
            Some(crate::pages::Link::Album) => self.open_album_of(&path),
            None => {}
        }
        if let Some(entry) = show_error {
            self.show_playback_error(&entry);
        }
    }

    /// The position bar in `bar` (a thin line; a click or a drag seeks), with the time played
    /// at its left and the time left at its right in `font` points (the LCD's, and 2.11's
    /// full-screen player's).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn position_bar(&mut self, ui: &Ui, p: &egui::Painter, pal: &Palette, bar: Rect, id: egui::Id, duration: f64, active: bool, font: f32) {
        let dur = duration.max(0.0);
        let pos = if active { self.engine.position().unwrap_or(0.0) } else { 0.0 };
        let resp = ui.interact(bar.expand2(vec2(0.0, 5.0)), id, Sense::click_and_drag());
        let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let shown = if resp.dragged() || resp.clicked() {
            resp.interact_pointer_pos().map(|q| ((q.x - bar.left()) / bar.width()).clamp(0.0, 1.0)).unwrap_or(frac)
        } else {
            frac
        };
        p.rect_filled(bar, CornerRadius::same(2), pal.separator);
        p.rect_filled(Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * shown, bar.bottom())), CornerRadius::same(2), pal.secondary);
        if resp.hovered() || resp.dragged() {
            p.circle_filled(pos2(bar.left() + bar.width() * shown, bar.center().y), 5.0, pal.text);
        }
        if (resp.drag_stopped() || resp.clicked()) && dur > 0.0 {
            self.seek(shown as f64 * dur);
        }
        let t_font = look::text(font);
        p.text(pos2(bar.left() - 6.0, bar.center().y), Align2::RIGHT_CENTER, fmt_time(shown as f64 * dur), t_font.clone(), pal.secondary);
        p.text(pos2(bar.right() + 6.0, bar.center().y), Align2::LEFT_CENTER, format!("-{}", fmt_time((dur - shown as f64 * dur).max(0.0))), t_font, pal.secondary);
    }

    pub(crate) fn up_next(&mut self, ui: &mut Ui, pal: &Palette) {
        let any = self.queue.as_ref().is_some_and(|q| q.upcoming_count() > 0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Up Next")).font(look::title(18.0)).color(pal.text));
            // 2.6 (1h): Clear, asking first
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::upnext::clear_button(ui, "panel", any) {
                    self.ask_clear_up_next();
                }
            });
        });
        if !self.queue_name.is_empty() {
            let from = tr!("Playing from {name}", name = shown_queue_name(&self.queue_name));
            ui.label(RichText::new(from).color(pal.secondary));
        }
        ui.add_space(8.0);
        let Some(q) = &self.queue else {
            ui.label(RichText::new(tr!("Nothing is queued.")).color(pal.secondary));
            return;
        };
        let upcoming = q.up_next(50);
        if upcoming.is_empty() {
            ui.label(RichText::new(tr!("Nothing comes after this song.")).color(pal.secondary));
        }
        // 2.3: a song can be dragged to another place or removed with a right click
        let rows: Vec<(String, String, Option<Color32>)> = upcoming
            .iter()
            .map(|path| {
                let t = self.lib.track(path);
                let title = t.map(|t| t.display_title()).unwrap_or_else(|| path.clone());
                (title, t.map(|t| tr_name(&t.display_artist()).to_string()).unwrap_or_default(), self.label_of("song", path))
            })
            .collect();
        let titled: Vec<bool> = upcoming.iter().map(|p| self.can_watch_video(p)).collect();
        let action = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::upnext::rows(ui, pal, "panel", rows.len(), 38.0, 0.0, &titled, |p, rect, i| {
                    let (title, artist, label) = &rows[i];
                    let dx = if let Some(c) = label {
                        crate::labels::paint_dot(p, rect.left_top() + vec2(8.0 + crate::labels::DOT / 2.0, 12.0), *c, None);
                        crate::labels::DOT + 6.0
                    } else {
                        0.0
                    };
                    p.text(rect.left_top() + vec2(8.0 + dx, 4.0), Align2::LEFT_TOP, title, look::text(13.0), pal.text);
                    p.text(rect.left_top() + vec2(8.0, 21.0), Align2::LEFT_TOP, artist, look::text(11.0), pal.secondary);
                })
            })
            .inner;
        self.up_next_action(action);
    }

    /// What the user did with a row of Up Next (the panel's or Now Playing's).
    pub(crate) fn up_next_action(&mut self, action: Option<crate::upnext::UpNextAction>) {
        use crate::upnext::UpNextAction;
        match action {
            Some(UpNextAction::Jump(i)) => self.jump_up_next(i),
            Some(UpNextAction::Move(src, dst)) => self.move_in_up_next(src, dst),
            Some(UpNextAction::Remove(i)) => self.remove_from_up_next(i),
            // 2.6 (1k): the chosen rows, the last first so the others keep their places
            Some(UpNextAction::RemoveMany(mut rows)) => {
                rows.sort_unstable();
                let mut gone = false;
                for i in rows.into_iter().rev() {
                    gone |= self.queue.as_mut().and_then(|q| q.remove_upcoming(i)).is_some();
                }
                if gone {
                    self.update_next();
                }
            }
            // 2.6 (1k): a row of Up Next was chosen: the song tables' choice is forgotten
            Some(UpNextAction::Chose) => {
                self.selected_song = None;
                self.selected_songs.clear();
            }
            // 2.6 (1q): the song's YouTube search
            Some(UpNextAction::WatchVideo(i)) => {
                if let Some(path) = self.queue.as_ref().and_then(|q| q.up_next(50).get(i).cloned()) {
                    self.watch_music_video(&path);
                }
            }
            None => {}
        }
    }

    /// Up Next's Clear (2.6, 1h): ask before every song is taken out of Up Next.
    pub(crate) fn ask_clear_up_next(&mut self) {
        let n = self.queue.as_ref().map_or(0, |q| q.upcoming_count());
        if n > 0 {
            self.confirm = Some(ConfirmAction::ClearUpNext(n));
        }
    }

    /// Up Next's Clear (2.6, 1h), once asked: every song comes out of Up Next as Remove from
    /// Up Next takes one (the list's songs stay out until something new is played); the song
    /// playing goes on, and nothing follows it gaplessly any more.
    pub fn clear_up_next(&mut self) {
        if self.queue.as_mut().is_some_and(|q| q.clear_upcoming() > 0) {
            self.update_next();
        }
    }

    /// Up Next (2.3): its song number `src` was dragged to place `dst`; the song that
    /// follows gaplessly is set again.
    pub fn move_in_up_next(&mut self, src: usize, dst: usize) {
        if self.queue.as_mut().is_some_and(|q| q.move_upcoming(src, dst)) {
            self.update_next();
        }
    }

    /// Up Next (2.3): take its song number `index` out of the queue (right click → Remove
    /// from Up Next); the song that follows gaplessly is set again.
    pub fn remove_from_up_next(&mut self, index: usize) {
        if self.queue.as_mut().and_then(|q| q.remove_upcoming(index)).is_some() {
            self.update_next();
        }
    }

    fn windows(&mut self, ctx: &egui::Context, pal: &Palette) {
        // 2.6 (12): Show in Log beside a failure in the lyrics or Fix windows
        if let Some((at, source)) = self.scanner.log_request.take() {
            self.show_log_before(&at, source);
        }
        // 2.24 (item 8): Who's Listening?, at the start while profiles are on; its Add Profile
        // and the questions are drawn over it, and Esc is its own while they are closed
        if crate::profilewin::picker_window(self, ctx, pal) || crate::profilewin::connected_picker(self, ctx, pal) {
            self.dialogs(ctx, pal);
            return;
        }
        self.video_window(ctx, pal); // issue #13 item 31: the page plays on under every other window
        // issue #13 item 9: what a file dialog that Android lacks did instead
        if let Some(n) = crate::filepick::take_notice() {
            self.scanner.info = Some(n);
        }
        // issue #13 item 9: Choose a Folder (Android), over everything else
        if crate::folderbrowse::folder_browser_window(self, ctx, pal) {
            self.dialogs(ctx, pal);
            return;
        }
        let had_dialog = self.name_dialog.is_some() || self.confirm.is_some() || self.tag_job.is_some();
        // 2.7 (item 6, third batch): Browse add-ons, under its questions (drawn before them)
        let browser_open = crate::addonbrowser::addon_browser_window(self, ctx, pal);
        crate::addonpanel::addon_window(self, ctx, pal); // 2.42: an add-on's window
        let updates_open = !browser_open && crate::updatewin::update_window(self, ctx, pal); // 2.8 (item 15)
        // 2.8 (item 13): data from another computer, Import My Data
        let data_open = !browser_open && !updates_open && crate::librarydatawin::library_data_window(self, ctx, pal);
        // 2.8 (item 18): Add a Listening Service, Listening History
        let service_open = !browser_open && !updates_open && !data_open && crate::scrobblewin::add_service_window(self, ctx, pal);
        let history_open = !browser_open && !updates_open && !data_open && !service_open && crate::scrobblewin::history_window(self, ctx, pal);
        self.dialogs(ctx, pal);
        if browser_open || updates_open || data_open || service_open || history_open {
            return; // Esc belongs to the add-on browser, the Updates, Library Data, Add a Listening Service or Listening History window while it is open
        }
        let picker_open = self.label_picker.is_some();
        self.label_picker_window(ctx, pal);
        if picker_open {
            return; // Esc belongs to the Colour Label window while it is open (2.3)
        }
        let cover_open = crate::coverwin::cover_window(self, ctx, pal);
        if crate::plcover::plcover_window(self, ctx, pal) {
            return; // Esc and Enter belong to New Playlist / Playlist Cover while it is open (2.11)
        }
        // 2.28: Profile Picture over Profile Stats; Esc belongs to them while one is open
        let picture_open = self.profiles.picture_win.is_some();
        let stats_open = crate::profilestats::stats_window(self, ctx, pal);
        if crate::profilepic::picture_window(self, ctx, pal) || stats_open || picture_open {
            return;
        }
        if crate::tabs::tab_window(self, ctx, pal) {
            return; // Esc and Enter belong to the tab window while it is open (2.3)
        }
        if crate::connsong::connected_song_window(self, ctx, pal) {
            return; // Esc belongs to the Properties of another computer's song while they are open (2.59)
        }
        if crate::pastelyrics::paste_window(self, ctx, pal) {
            return; // Esc belongs to the Paste Lyrics window while it is open (2.6, 1g)
        }
        if crate::editlyrics::edit_lyrics_window(self, ctx, pal) {
            return; // Esc belongs to the Edit Lyrics window while it is open (2.6, 1ap)
        }
        // 2.5: the Tag Tools and All Tags windows; Esc and Enter belong to them while they are open
        let tools_open = crate::tagtools::windows(self, ctx, pal);
        // 2.18 (item 5): the ReplayGain Scan window; Esc belongs to it when no other window has it
        let rg_keys = !tools_open && self.edit_info.is_none() && self.confirm.is_none() && self.name_dialog.is_none();
        let rg_open = crate::rgscanwin::rg_scan_window(self, ctx, pal, rg_keys);
        // 2.19 (item 4): the Convert window; Esc belongs to the ReplayGain Scan window when both are open
        let convert_open = crate::convertwin::convert_window(self, ctx, pal, rg_keys && !rg_open);
        // 2.26 (item 3): the Rip Audio CD window; Esc belongs to the two above when one is open
        let rip_open = crate::ripwin::rip_window(self, ctx, pal, rg_keys && !rg_open && !convert_open);
        // 2.27 (item 3b): the Burn Audio CD window; Esc belongs to the windows above when one is open
        let burn_open = crate::burnwin::burn_window(self, ctx, pal, rg_keys && !rg_open && !convert_open && !rip_open);
        // 2.22 (item 20): the Yearly Recap window; Esc belongs to the windows above when one is open
        crate::recapwin::recap_window(self, ctx, pal, rg_keys && !rg_open && !convert_open && !rip_open && !burn_open);
        // 2.6 (1e): a cover change the Cover tab of a closed Properties window started
        if self.edit_info.is_none() && self.prop_view.is_some() {
            self.poll_prop_view();
        }
        if let Some(mut w) = self.edit_info.take() {
            let cfg = self.scanner.cfg.clone();
            // Esc and Enter belong to the MusicBrainz window when Acquire Metadata… opened it over this one
            // (2.6, 1e: and to the Cover tab's cover search while it is open)
            let searching = self.prop_view.as_ref().is_some_and(crate::proptabs::PropView::searching);
            let keys = self.mb_win.is_none() && !tools_open && !searching;
            // 2.6 (1e): the player draws the Cover, File and Lyrics tabs and Song info's equalizer
            let (paths, heading, sub, album) = (w.paths.clone(), w.heading.clone(), w.subheading.clone(), w.album);
            // APK 1.1: the phone's tag sheet rises over the song's cover (not while a window it
            // opened is up, which would go under the backdrop when it is tapped)
            let backdrop = crate::phone::is_phone(ctx) && w.editing_or_reading() && keys;
            if backdrop {
                self.tag_sheet_backdrop(ctx, pal, &paths);
            }
            let outcome = w.show(ctx, pal, &cfg, keys, &mut |ui, tab| self.prop_tab(ui, pal, tab, &paths, &heading, &sub, album));
            // 2.3: Acquire Metadata… at the bottom left: the MusicBrainz window for the same songs
            if backdrop {
                ctx.move_to_top(crate::editinfo::phonetags::sheet_layer());
            }
            let acquire = std::mem::take(&mut w.acquire).then(|| (w.paths.clone(), w.album, w.heading.clone(), w.subheading.clone()));
            let all_tags = std::mem::take(&mut w.all_tags);
            // 2.9 (item 11): the checkbox under the Genre field is the setting itself
            if let Some(on) = w.set_map_only.take() {
                self.change_settings(|c| c.genre_map_only = on);
            }
            // (2.6, 1e: Tag Tools… of a song opened from a list keeps the list, as the song menu's did)
            let tools = (all_tags || std::mem::take(&mut w.tag_tools)).then(|| (w.paths.clone(), w.heading.clone(), w.list.clone()));
            // 2.6 (1as): Previous or Next: the song asked for replaces this window
            let step = w.step_to.take().and_then(|(at, dir)| self.step_target(&w.list, at, dir)).map(|p| (p, w.list.clone()));
            let tab = w.tab;
            match outcome {
                crate::editinfo::Outcome::Open if step.is_none() => self.edit_info = Some(w),
                crate::editinfo::Outcome::Open | crate::editinfo::Outcome::Closed => {}
                crate::editinfo::Outcome::Saved { close } => {
                    self.remember_album_page(&paths);
                    self.update_library();
                    if !close && step.is_none() {
                        self.edit_info = Some(w);
                    }
                }
            }
            if let Some((path, list)) = step {
                self.edit_info = None;
                self.edit_song_info_in(&path, &list);
                // 2.6 (1e): the next song opens on the same tab
                if let Some(e) = self.edit_info.as_mut() {
                    e.tab = tab;
                }
            }
            if self.edit_info.is_none() {
                self.prop_closed();
            }
            if let Some((paths, album, heading, sub)) = acquire {
                self.open_musicbrainz(paths, album, heading, sub);
            }
            // 2.5: All Tags… and Tag Tools… beside it
            if let Some((paths, heading, list)) = tools {
                if all_tags {
                    self.all_tags(&paths[0]);
                } else {
                    self.tag_tools(paths, heading, &list);
                }
            }
            if self.edit_info.is_some() && self.mb_win.is_none() {
                return; // Esc belongs to the Edit Info window while it is open
            }
        }
        if let Some(mut job) = self.tag_job.take() {
            let (open, finished) = job.show(ctx, pal);
            if finished {
                self.addon_tags_saved(&job); // 2.56
                self.update_library();
                // an open Properties window shows the new genre, composer or year (as in Python)
                if let Some(e) = self.edit_info.as_mut() {
                    e.files_changed(&job.paths);
                }
            }
            if open {
                self.tag_job = Some(job);
            }
        }
        if let Some(mut w) = self.mb_win.take() {
            match w.show(ctx, pal) {
                crate::mbwin::Outcome::Open => self.mb_win = Some(w),
                crate::mbwin::Outcome::Closed => {}
                crate::mbwin::Outcome::Saved { close } => {
                    self.remember_album_page(&w.paths);
                    self.update_library();
                    // an open Properties window shows what was written (2.3: Acquire Metadata… there)
                    if let Some(e) = self.edit_info.as_mut() {
                        e.files_changed(&w.paths);
                    }
                    if !close {
                        self.mb_win = Some(w);
                    }
                }
            }
            if self.mb_win.is_some() {
                return; // Esc belongs to the MusicBrainz window while it is open
            }
        }
        // Esc closes the topmost of the player's windows
        // (2.5: Esc belongs to the DSP Manager while it is open, `dspwin.rs`, and to Customize Layout)
        let dsp_open = self.dsp.win.is_some() || self.layout_ui.win.is_some();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.egui_wants_keyboard_input() && !cover_open && !tools_open && !dsp_open {
            if self.log_win.is_some() {
                self.log_win = None; // 2.6 (12): the log window is the newest of them
            } else if self.video_win.as_ref().is_some_and(|w| w.place == Where::Window) {
                self.close_video(); // issue #13 item 31
            } else if self.eq_open {
                self.eq_open = false;
                self.save_state();
            } else if self.info.is_some() {
                self.info = None;
            } else if !had_dialog && self.video_win.as_ref().is_some_and(|w| w.page.is_some() && !w.corner) {
                self.close_video(); // 2.54: the cover comes back
            } else if !had_dialog && self.full_screen.is_some() {
                self.leave_full_screen(); // 2.11: Esc leaves the full-screen player
            } else if crate::renaming::select_kind(&self.page).is_some()
                && (self.group_select_mode || !self.group_selected.is_empty())
                && self.name_dialog.is_none()
                && self.confirm.is_none()
            {
                self.done_selecting(); // as Done (2.3)
            } else if !had_dialog && self.page == Page::NowPlaying && self.lyrics_wide && self.np_mode() == NpMode::Wide {
                self.lyrics_wide = false; // Lyrics only: Esc brings the cover back (2.3)
            } else if !had_dialog && self.scene.close() {
                // an add-on's scene: Esc shows the album's page (`addonscene.rs`)
            } else if !had_dialog && self.selected_songs.len() > 1 {
                self.forget_chosen_songs(); // 2.6 (1k): several chosen songs
            } else if !had_dialog {
                self.esc_clears_page_search(); // 2.6 (1ac): the page's search box (pagesearch.rs)
            }
        }
        // (the card's places are this frame's, phoneinfo.rs; when Copy was tapped and how often the
        // volume panel was asked for are kept)
        self.phone_info = crate::phoneinfo::CardHits { copied: self.phone_info.copied, volume_panels: self.phone_info.volume_panels, ..Default::default() };
        if self.info.is_some() {
            crate::eqwin::info_window(self, ctx, pal);
        }
        if self.eq_open {
            crate::eqwin::eq_window(self, ctx, pal);
        }
        crate::dspwin::dsp_window(self, ctx, pal); // 2.5: the DSP Manager
        if self.dsp.win.is_none() {
            crate::layoutwin::layout_window(self, ctx, pal); // 2.5: Customize Layout
        }
        if self.song_map.props.is_some() {
            crate::songmap::props_window(self, ctx, pal); // 2.9 (item 11): a map genre's Properties
        }
        crate::logwin::log_window(self, ctx, pal); // 2.6 (12): Show Log…
    }

    /// The name and confirmation dialogs.
    fn dialogs(&mut self, ctx: &egui::Context, pal: &Palette) {
        if let Some(mut d) = self.name_dialog.take() {
            let mut open = true;
            let mut done: Option<bool> = None;
            let mut map_only = self.scanner.cfg.genre_map_only;
            egui::Window::new(d.title.clone())
                .id(egui::Id::new("player-name-dialog"))
                
                .collapsible(false)
                .resizable(false)
                .pivot(Align2::CENTER_CENTER)
                .default_pos(ctx.content_rect().center())
                .phone_page(ctx, &mut open, d.title.clone())
                .show(ctx, |ui| {
                    crate::phone::max_width(ui, 420.0);
                    ui.label(if d.prompt.is_empty() { tr!("Name") } else { d.prompt.as_str() });
                    // 2.6 (1n): Up and Down move through the list, not the field's cursor
                    let keys = crate::mergelist::take_keys(ui, &d);
                    let r = ui.add(egui::TextEdit::singleline(&mut d.text).desired_width(320.0));
                    // only when it lacks the focus: every request interrupts the input method's
                    // composition, so asking in every frame let Backspace work but no letter
                    // typed with a Japanese input method arrive (2.6.1)
                    if !r.has_focus() {
                        r.request_focus();
                    }
                    if std::mem::take(&mut d.fresh) {
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                            let end = egui::text::CCursor::new(d.text.chars().count());
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                            st.store(ui.ctx(), r.id);
                        }
                    }
                    if r.changed() {
                        d.typed = true;
                    }
                    if d.has_list() && crate::mergelist::choice_list(ui, &mut d, keys) {
                        done = Some(true); // a click takes the row
                    }
                    // 2.9 (item 11): renaming or merging genres, the optional rule to take only
                    // genres on the map (the setting itself)
                    if d.map_help() {
                        let mut on = map_only;
                        if ui.checkbox(&mut on, tr!("Only allow genres on the genre map")).changed() {
                            map_only = on;
                        }
                    }
                    // 2.44: who puts songs into a mood of the user's own
                    if let NameAction::NewMood { auto, .. } | NameAction::EditMood { auto, .. } = &mut d.action {
                        crate::moodpages::who_adds(ui, pal, auto);
                    }
                    if !d.error.is_empty() {
                        // the core's messages (a taken name...) are English: translated here
                        ui.label(RichText::new(tr_text(&d.error)).color(pal.accent));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(tr!("OK")).strong()).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            done = Some(true);
                        }
                        if ui.button(tr!("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            done = Some(false);
                        }
                    });
                });
            if map_only != self.scanner.cfg.genre_map_only {
                self.change_settings(|c| c.genre_map_only = map_only);
            }
            match (open, done) {
                (false, _) | (_, Some(false)) => {}
                (_, Some(true)) => {
                    // 2.6 (1n): the highlighted row of the list, else the field
                    d.text = d.taken();
                    // 2.9 (item 11): with "Only allow genres on the genre map", a genre the map
                    // does not have under exactly that name is refused
                    let off = if d.map_help() && map_only { crate::genretyping::off_map(&d.text) } else { vec![] };
                    if !off.is_empty() {
                        d.error = crate::genretyping::refusal(&off);
                        self.name_dialog = Some(d);
                    } else if let Err(e) = self.apply_name(d.action.clone(), &d.text) {
                        d.error = e;
                        self.name_dialog = Some(d);
                    }
                }
                _ => self.name_dialog = Some(d),
            }
        }
        if let Some(mut action) = self.confirm.clone() {
            // 2.6 (1ab): Delete Song…'s "Delete the files permanently" checkbox
            let mut permanent = match &action {
                ConfirmAction::DeleteSongs { permanent, .. } => Some(*permanent),
                _ => None,
            };
            // 2.6 (1o): merged albums whose track numbers clash: number the discs on
            let mut renumber = match &action {
                ConfirmAction::RetagItems { renumbered: Some((on, _)), .. } => Some(*on),
                _ => None,
            };
            let addon_texts: (String, String);
            let (title, text, button) = match &action {
                ConfirmAction::DeletePlaylist(id) => (
                    tr!("Delete playlist"),
                    tr!(
                        "Delete the playlist “{name}”? Its songs stay in your library.",
                        name = self.state.playlist(id).map(|p| p.name.as_str()).unwrap_or("")
                    ),
                    tr!("Delete"),
                ),
                ConfirmAction::DeleteProfile(id) => (
                    tr!("Delete Profile"),
                    tr!(
                        "Delete the profile “{name}”? Its likes, playlists, play history, recaps, listening services and \
                         settings are deleted. The songs stay in the library.",
                        name = self.profiles.list.get(id).map(|p| p.name.as_str()).unwrap_or("")
                    ),
                    tr!("Delete"),
                ),
                ConfirmAction::DeleteTab(n) => (
                    tr!("Delete Tab"),
                    tr!("Delete the tab “{name}”? Its file is deleted from the tabs folder; the songs are not.", name = n),
                    tr!("Delete"),
                ),
                ConfirmAction::DeleteMood(n) => (
                    tr!("Delete Mood"),
                    tr!("Delete the mood “{name}”? Its songs stay in your library, with their other moods.", name = n),
                    tr!("Delete"),
                ),
                ConfirmAction::DeleteEqPreset(n) => (
                    tr!("Delete preset"),
                    tr!("Delete your preset “{name}”? The equalizer keeps its current settings.", name = n),
                    tr!("Delete"),
                ),
                ConfirmAction::DeleteTheme(n) => {
                    (tr!("Delete theme"), tr!("Delete the theme “{name}”?", name = i18n::tr(n)), tr!("Delete"))
                }
                // the title and text are made (translated) by `retag_group()`
                ConfirmAction::RetagGroup { title, text, .. } => (title.as_str(), text.clone(), tr!("Change")),
                ConfirmAction::RetagItems { title, text, .. } => (title.as_str(), text.clone(), tr!("Change")), // 2.6 (1o)
                // 2.6 (1ab): made by `delete::question()` and `delete::refused_text()`
                ConfirmAction::DeleteSongs { title, permanent: true, permanent_text, .. } => {
                    (title.as_str(), permanent_text.clone(), crate::delete::permanent_button())
                }
                ConfirmAction::DeleteSongs { title, text, .. } => (title.as_str(), text.clone(), tr!("Delete")),
                ConfirmAction::Notice { title, text } => (title.as_str(), text.clone(), tr!("OK")),
                // 2.7 (item 6): `addonwin::question()`
                a @ (ConfirmAction::InstallAddon(_) | ConfirmAction::RemoveAddon(..) | ConfirmAction::InstallListed(..) | ConfirmAction::InstallFound(_)) => {
                    let (t, x, b) = crate::addonwin::question(a).unwrap_or_default();
                    addon_texts = (t, b);
                    (addon_texts.0.as_str(), x, addon_texts.1.as_str())
                }
                ConfirmAction::Addon(q) => (q.title.as_str(), q.text.clone(), q.yes.as_str()), // 2.56
                ConfirmAction::ForgetPlaces => (
                    tr!("Forget play locations"),
                    tr!("Forget where your songs were played? The plays stay in the play history and in Your Stats, only \
                         their places are removed.")
                    .to_string(),
                    tr!("Forget"),
                ),
                ConfirmAction::ClearUpNext(n) => (
                    tr!("Clear Up Next"),
                    if *n == 1 {
                        tr!("Take the song out of Up Next? The song playing goes on, and no file is deleted.").to_string()
                    } else {
                        tr!("Take the {n} songs out of Up Next? The song playing goes on, and no file is deleted.", n = n)
                    },
                    tr!("Clear"),
                ),
                ConfirmAction::ClearHistory => (
                    tr!("Clear the play history"),
                    tr!("Forget every song played so far? Recently Played and Your Stats start again from nothing.").to_string(),
                    tr!("Clear"),
                ),
            };
            let mut open = true;
            let mut done: Option<bool> = None;
            egui::Window::new(title.clone())
                .id(egui::Id::new("player-confirm"))
                
                .collapsible(false)
                .resizable(false)
                .pivot(Align2::CENTER_CENTER)
                .default_pos(ctx.content_rect().center())
                .phone_page(ctx, &mut open, title)
                .show(ctx, |ui| {
                    crate::phone::max_width(ui, 380.0);
                    ui.label(text);
                    if let Some(on) = permanent.as_mut() {
                        ui.add_space(8.0);
                        ui.checkbox(on, crate::delete::permanent_label());
                    }
                    if let Some(on) = renumber.as_mut() {
                        Player::renumber_checkbox(ui, on);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(button).strong().color(pal.accent)).clicked() {
                            done = Some(true);
                        }
                        let notice = matches!(action, ConfirmAction::Notice { .. });
                        let no = match &action {
                            ConfirmAction::Addon(q) if !q.no.is_empty() => q.no.as_str(), // 2.56
                            _ => tr!("Cancel"),
                        };
                        if (!notice && ui.button(no).clicked()) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            done = Some(false);
                        }
                    });
                });
            if let (Some(now), ConfirmAction::DeleteSongs { permanent: was, .. }) = (permanent, &mut action) {
                if *was != now {
                    // the text and the button follow in the next frame
                    *was = now;
                    self.confirm = Some(action.clone());
                    ctx.request_repaint();
                }
            }
            if let (Some(now), ConfirmAction::RetagItems { renumbered: Some((was, _)), .. }) = (renumber, &mut action) {
                if *was != now {
                    *was = now;
                    self.confirm = Some(action.clone());
                }
            }
            if !open || done.is_some() {
                self.confirm = None;
            }
            if done == Some(true) {
                self.confirmed(action);
            } else if let (true, ConfirmAction::Addon(q)) = (!open || done.is_some(), &action) {
                self.addon_refused(q); // 2.56
            }
        }
    }

    pub fn on_exit(&mut self) {
        self.close_fixes(); // 2.50.4: no song is left half replaced
        self.link.close(); // 2.55
        self.flush_listening();
        self.save_state();
        self.libdata_exit(); // 2.8 (item 13): the library folders' own data, if anything changed
        // 2.8 (item 18): the play queues are saved as they change; a request still running is
        // answered into nothing, and its plays are sent at the next start
        self.lib_stop.store(true, Ordering::Relaxed);
        self.mb_stop.store(true, Ordering::Relaxed);
        crate::places::stop(&self.places);
        self.stop_moods();
        self.stop_loudness();
        self.engine.stop();
        self.addons.list.shutdown(Duration::from_secs(1)); // 2.7 (item 6)
    }
}

pub fn fmt_time(sec: f64) -> String {
    crate::style::fmt_duration(Some(sec.floor()))
}

/// A sidebar entry with its colour label's dot after the name (2.3: playlists; 2.5: every
/// entry is drawn through it, `layoutwin.rs`).
/// 2.30 (issue #13 1br): the room a sidebar keeps at its bottom for its foot (Quality Check,
/// Settings and the jobs running under them): what the foot took in the last frame, with a
/// gap.  A fixed 96 pixels was too little for macOS's taller rows and a status of two lines,
/// so the foot was drawn over the end of the scrolling list.
pub(crate) fn sidebar_foot_room(ui: &Ui, which: &str) -> f32 {
    ui.data(|d| d.get_temp::<f32>(egui::Id::new(("sidebar-foot", which)))).map(|h| h + 8.0).unwrap_or(96.0)
}

/// ... and the height the foot took in this frame (the next frame, asked for at once, uses
/// it).  Not `request_discard()`: a discarded pass is run again with the same input, so a
/// click in it was handled twice (a genre chosen and unchosen in the same frame, on CI).
pub(crate) fn remember_sidebar_foot(ui: &Ui, which: &str, height: f32) {
    let id = egui::Id::new(("sidebar-foot", which));
    let before = ui.data(|d| d.get_temp::<f32>(id));
    if before.is_none_or(|b| (b - height).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, height));
        ui.ctx().request_repaint();
    }
}

pub(crate) fn sidebar_item_dot(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, selected: bool, dot: Option<Color32>) -> egui::Response {
    // issue #13 item 9: rows a finger can hit in the phone layout's More
    let phone = crate::phone::is_phone(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if phone { 44.0 } else { 28.0 }), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
    }
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(18.0, 18.0)), icon, pal.accent);
    let room = rect.width() - 40.0 - if dot.is_some() { crate::labels::DOT + 8.0 } else { 0.0 };
    let g = crate::pages::elided(ui, label, look::text(if phone { 16.0 } else { 13.0 }), pal.text, room.max(10.0));
    let w = g.size().x;
    ui.painter().galley(pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    if let Some(c) = dot {
        crate::labels::paint_after_text(ui.painter(), rect.left() + 32.0, w, rect.center().y, c);
    }
    resp
}

/// The name of the group of songs without a genre, composer or year.
pub fn unknown_name(kind: &str) -> &'static str {
    match kind {
        "genres" => "Unknown Genre",
        "composers" => "Unknown Composer",
        "years" => "Unknown Year",
        "artists" | "album_artists" => "Unknown Artist", // 2.6 (1o)
        _ => "",
    }
}

/// 2.6 (1t, Rust app only): the songs without a composer (genre) are a folder card at the
/// end of the Composers (Genres) page, named by what they lack.  Their group keeps its
/// stored name ("Unknown Composer"), so renaming, colour labels and tabs work as before.
pub fn folder_label(kind: &str) -> Option<&'static str> {
    match kind {
        "composers" => Some(n_!("Songs without a composer")),
        "genres" => Some(n_!("Songs without a genre")),
        _ => None,
    }
}

/// Whether `name` is the group of the songs without a composer (genre) of its page (1t).
pub fn is_folder_group(kind: &str, name: &str) -> bool {
    folder_label(kind).is_some() && casefold(name.trim()) == casefold(unknown_name(kind))
}

/// A group's name as its card, its page and the back link show it: the folder's label for
/// the songs without a composer or genre (1t), else the name ("Unknown Year" and the like
/// in the language in use).
pub fn group_label(kind: &str, name: &str) -> String {
    match folder_label(kind) {
        Some(label) if is_folder_group(kind, name) => i18n::tr(label).to_string(),
        _ => tr_name(name).to_string(),
    }
}

/// The groups of a page with the songs without a composer (genre) moved to the end (1t),
/// as "Unknown Year" ends the Years page.  The core's `musiclib::composers()` and
/// `genres()` keep sorting the group by its name, as Python's, whose vectors check them;
/// the place is the Rust app's alone (new features are built only in `rust/` since
/// 2026-12-03).
fn folder_last(kind: &str, mut groups: Vec<Group>) -> Vec<Group> {
    if let Some(i) = groups.iter().position(|g| is_folder_group(kind, &g.name)) {
        let g = groups.remove(i);
        groups.push(g);
    }
    groups
}

/// A song's genre, composer or year, as a rename compares it with the new name.
pub fn group_value(kind: &str, t: &Track) -> String {
    match kind {
        "years" => t.year.clone(),
        "composers" => realhires::tagedit::clean_value(&t.composer),
        _ => realhires::tagedit::clean_value(&t.genre),
    }
}

/// Songs sorted by a column (None: as they are).
pub fn sort_tracks(mut v: Vec<&Track>, sort: Option<(SongCol, bool)>) -> Vec<&Track> {
    let Some((col, rev)) = sort else { return v };
    v.sort_by_cached_key(|t| sort_key(t, col));
    if rev {
        v.reverse();
    }
    v
}

/// A cover, or a coloured square with a note when the album has none.
/// The comment tag of a song ("" when it has none, or the file cannot be read); ffprobe,
/// so call it off the window's thread.
pub fn read_comment(path: &str) -> String {
    let out = realhires::probe::command(realhires::probe::tool("ffprobe"))
        .args(["-v", "error", "-show_entries", "format_tags:stream_tags", "-of", "json", path])
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return String::new() };
    let Ok(data) = realhires::json::parse(&String::from_utf8_lossy(&out.stdout)) else { return String::new() };
    let mut sources: Vec<&realhires::json::Value> = data.get("format").into_iter().collect();
    if let Some(realhires::json::Value::Array(streams)) = data.get("streams") {
        sources.extend(streams.iter());
    }
    for src in sources {
        if let Some(realhires::json::Value::Object(tags)) = src.get("tags") {
            for (k, v) in tags {
                if realhires::tagedit::is_comment_key(k) {
                    if let Some(v) = v.as_str().map(str::trim).filter(|v| !v.is_empty()) {
                        return v.to_string();
                    }
                }
            }
        }
    }
    String::new()
}

pub fn cover(p: &egui::Painter, rect: Rect, tex: Option<&egui::TextureHandle>, title: &str, radius: u8) {
    match tex {
        Some(t) => {
            let shape = egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::WHITE)
                .with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
            p.add(shape);
        }
        None => {
            // 2.3: a missing cover in the theme's "Missing cover" colours, as the Python app
            let pal = look::current(p.ctx());
            let _ = title;
            p.rect_filled(rect, CornerRadius::same(radius), pal.placeholder);
            icons::paint(p, Rect::from_center_size(rect.center(), rect.size() * 0.36), Icon::Note, pal.placeholder_icon);
        }
    }
}

/// What Mark as Instrumental did with one song (2.6, 1m; 2.6.1, 1bb for an album's songs).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Marked {
    Saved,
    Already,
    HasLyrics,
    /// 2.28: the mark was taken off
    Unmarked,
    /// the outcome's sentence (English, translated when shown)
    Failed(String),
}

/// Marks `path` as instrumental with LRCGET's mark, saved as lyrics are (Settings → Lyrics),
/// unless it has lyrics or the mark already; lyrics are never replaced or deleted.
pub(crate) fn mark_one_instrumental(path: &str, cfg: &Settings) -> Marked {
    use realhires::lyrics::{read_lyrics_file, save_lyrics, Lyrics, Status};
    match read_lyrics_file(path).map(|(kind, _, _)| kind) {
        Some(Status::Instrumental) => return Marked::Already,
        Some(_) => return Marked::HasLyrics,
        None => {}
    }
    let mut cfg = cfg.clone();
    cfg.lyrics_instrumental = true;
    let o = save_lyrics(path, &Lyrics { instrumental: true, ..Default::default() }, &cfg, None, false);
    if o.saved() {
        Marked::Saved
    } else {
        Marked::Failed(o.message)
    }
}

/// Takes LRCGET's instrumental mark off `path` (2.28, the user's ask: Mark as Instrumental on
/// a song marked already unmarks it): an .lrc or .txt beside the song that holds the mark
/// goes to the Recycle Bin or Trash (it holds no lyrics), and a mark inside the song is taken
/// out of its tag, other lyrics there kept.  `Unmarked`, or `Failed` with the sentence.
pub(crate) fn unmark_one_instrumental(path: &str, cfg: &Settings) -> Marked {
    use realhires::lyrics::{is_instrumental_lrc, read_lyrics_file, Status};
    // the mark can be in an .lrc, inside the song and in a .txt: each one in turn
    for _ in 0..4 {
        let Some((Status::Instrumental, _, file)) = read_lyrics_file(path) else {
            return Marked::Unmarked;
        };
        let name = realhires::paths::file_name(&file);
        if file == path {
            let (synced, plain) = realhires::embed::embedded_lyrics(path);
            let keep = |t: &str| if is_instrumental_lrc(t) { String::new() } else { t.to_string() };
            let before = realhires::store::stat(path).ok();
            if let Err(e) = realhires::embed::embed_lyrics(path, &keep(&synced), &keep(&plain)) {
                return Marked::Failed(format!("Could not take the mark out of {name}: {e}"));
            }
            if let Some((size, mtime)) = before {
                realhires::lyrics::keep_analyses(path, size, mtime, cfg);
            }
        } else if let Err(e) = realhires::trash::move_to_trash(&file) {
            return Marked::Failed(format!("Could not move {name} to the {}: {}", realhires::trash::bin_name(), realhires::trash::reason(&e)));
        }
    }
    Marked::Failed(format!("The instrumental mark of {} could not be taken off.", realhires::paths::file_name(path)))
}

/// The message after the marks of an album's songs (`album`) or of chosen songs were taken
/// off (2.28), in the language in use: how many, and the first failure's sentence.
pub(crate) fn album_unmarked_summary(out: &[(String, Marked)], album: bool) -> String {
    use crate::style::count;
    let done = out.iter().filter(|(_, m)| *m == Marked::Unmarked).count();
    let failed: Vec<&String> = out.iter().filter_map(|(_, m)| if let Marked::Failed(s) = m { Some(s) } else { None }).collect();
    if done == out.len() {
        return if album {
            tr!("Every song of this album was marked instrumental, so the marks were taken off.")
        } else {
            tr!("Every chosen song was marked instrumental, so the marks were taken off.")
        }
        .to_string();
    }
    let mut parts = vec![if album {
        count(done, n_!("Took the instrumental mark off 1 song of this album."), n_!("Took the instrumental mark off {n} songs of this album."))
    } else {
        count(done, n_!("Took the instrumental mark off 1 song."), n_!("Took the instrumental mark off {n} songs."))
    }];
    if let Some(first) = failed.first() {
        parts.push(count(failed.len(), n_!("1 song kept its mark:"), n_!("{n} songs kept their marks; the first:")));
        parts.push(tr_text(first));
    }
    parts.join(" ")
}

/// The message after an album's songs were marked (2.6.1, 1bb), in the language in use:
/// how many were marked, were marked already, kept their lyrics, or failed (with the first
/// failure's sentence).  2.28: `album` false for chosen songs.
pub(crate) fn album_marked_summary(out: &[(String, Marked)], album: bool) -> String {
    use crate::style::count;
    let n = |m: fn(&Marked) -> bool| out.iter().filter(|(_, x)| m(x)).count();
    let saved = n(|m| *m == Marked::Saved);
    let already = n(|m| *m == Marked::Already);
    let lyrics = n(|m| *m == Marked::HasLyrics);
    let failed: Vec<&String> = out.iter().filter_map(|(_, m)| if let Marked::Failed(s) = m { Some(s) } else { None }).collect();
    if already == out.len() && album {
        return tr!("Every song of this album is already marked instrumental.").to_string();
    }
    let mut parts = vec![match (saved > 0, album) {
        (true, true) => count(saved, n_!("Marked 1 song of this album as instrumental."), n_!("Marked {n} songs of this album as instrumental.")),
        (true, false) => count(saved, n_!("Marked 1 song as instrumental."), n_!("Marked {n} songs as instrumental.")),
        (false, true) => tr!("No song of this album was marked as instrumental.").to_string(),
        (false, false) => tr!("No chosen song was marked as instrumental.").to_string(),
    }];
    if already > 0 {
        parts.push(count(already, n_!("1 song was marked already."), n_!("{n} songs were marked already.")));
    }
    if lyrics > 0 {
        parts.push(count(
            lyrics,
            n_!("1 song has lyrics, so it was not marked; its lyrics stay as they are."),
            n_!("{n} songs have lyrics, so they were not marked; their lyrics stay as they are."),
        ));
    }
    if let Some(first) = failed.first() {
        parts.push(count(failed.len(), n_!("1 song could not be marked:"), n_!("{n} songs could not be marked; the first:")));
        parts.push(tr_text(first));
    }
    parts.join(" ")
}

#[cfg(test)]
pub(crate) mod tests {
    //! Drives the whole player headlessly with the null audio output: the
    //! library index, playback, a gapless song change with the queue, lyrics,
    //! likes, shuffle and repeat, the EQ and info windows, search, Settings,
    //! the Quality check page, and the state saved for the next start.
    use super::*;
    use std::process::Command;

    fn ffmpeg(args: &[&str]) {
        let st = Command::new(realhires::probe::tool("ffmpeg")).args(["-v", "error", "-y"]).args(args).status().unwrap();
        assert!(st.success(), "{args:?}");
    }

    fn song(dir: &std::path::Path, album: &str, title: &str, artist: &str, genre: &str, n: u32, rate: u32, secs: f64) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(format!("{n:02} {title}.flac"));
        let src = format!("sine=frequency={}:sample_rate={rate}:duration={secs}", 300 + 40 * n);
        let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={n}"), format!("genre={genre}")];
        let mut args: Vec<&str> = vec!["-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        let out = f.to_string_lossy().into_owned();
        args.push(&out);
        ffmpeg(&args);
        realhires::paths::abspath(&out)
    }

    fn frame(ctx: &egui::Context, p: &mut Player) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| p.ui(ui)).drop_without_applying_deltas();
    }

    /// A frame with these input events; a key's modifiers are held during the frame
    /// and let go in the next one.
    fn frame_with(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) {
        let held = events.iter().find_map(|e| if let egui::Event::Key { modifiers, .. } = e { Some(*modifiers) } else { None });
        let run = |p: &mut Player, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| p.ui(ui)).drop_without_applying_deltas();
        };
        match held {
            Some(m) => {
                run(p, std::iter::once(egui::Event::ModifiersChanged(m)).chain(events).collect());
                run(p, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
            }
            None => run(p, events),
        }
    }

    /// A few frames (a new window takes some to reach its size), and every text the last one drew.
    fn texts(ctx: &egui::Context, p: &mut Player) -> String {
        fn walk(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        for _ in 0..3 {
            frame(ctx, p);
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| p.ui(ui));
        let mut out = String::new();
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            frame(ctx, p);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn library_playback_lyrics_likes_modes_windows_and_state() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 2.0);
        let a2 = song(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", 2, 44_100, 1.5);
        let b1 = song(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", 1, 48_000, 1.5);
        std::fs::write(
            realhires::lyrics::sidecar(&a1, ".lrc"),
            "[00:00.20]Lanterns over water\n[00:01.00]Paper in the rain\n[00:01.60]Folded stars\n",
        )
        .unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();

        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        assert_eq!(p.page, Page::Library);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.lib_rx.is_none());
        assert_eq!(p.lib.albums.len(), 2);
        assert_eq!((p.lib.artists.len(), p.lib.genres.len()), (2, 2));
        // the Library page and every one of its entries
        let music_dir = realhires::paths::abspath(&music.to_string_lossy());
        for page in [
            Page::Library,
            Page::AllSongs,
            Page::Folders(None),
            Page::Folders(Some(music_dir.clone())),
            Page::Folders(Some(format!("{music_dir}{}Paper Lanterns", std::path::MAIN_SEPARATOR))),
            Page::Albums,
            Page::Artists,
            Page::AlbumArtists,
            Page::Genres,
            Page::Years,
            Page::Composers,
            Page::Playlists,
            Page::Liked,
            Page::Disliked,
            Page::RecentlyPlayed,
            Page::Recent,
            Page::Stats,
            Page::StatsDetails,
        ] {
            p.go(page);
            frame(&ctx, &mut p);
        }
        assert_eq!(p.lib.album_artists.len(), 2);
        let (subs, songs) = musiclib::folder_view(&p.lib.tracks, &music_dir);
        assert_eq!((subs.len(), songs.len()), (2, 0));

        // Back and Forward between pages (2.1): the mouse's side buttons and Alt+Left/Right
        // (Cmd+[ / Cmd+] on macOS); a new page clears the Forward list
        p.go(Page::Albums);
        p.go(Page::Genres);
        // a click of a side button: pressed and let go
        let side = |button| {
            [true, false]
                .map(|pressed| egui::Event::PointerButton { pos: pos2(700.0, 500.0), button, pressed, modifiers: egui::Modifiers::NONE })
                .to_vec()
        };
        frame_with(&ctx, &mut p, side(egui::PointerButton::Extra1));
        assert_eq!((&p.page, &p.forward), (&Page::Albums, &vec![Page::Genres]));
        frame_with(&ctx, &mut p, side(egui::PointerButton::Extra2));
        assert_eq!(p.page, Page::Genres);
        assert!(p.forward.is_empty() && p.back.last() == Some(&Page::Albums));
        let key = |key, mac_key| {
            let (key, modifiers) =
                if cfg!(target_os = "macos") { (mac_key, egui::Modifiers::MAC_CMD) } else { (key, egui::Modifiers::ALT) };
            egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
        };
        frame_with(&ctx, &mut p, vec![key(egui::Key::ArrowLeft, egui::Key::OpenBracket)]);
        assert_eq!((&p.page, &p.forward), (&Page::Albums, &vec![Page::Genres]));
        p.go(Page::Years);
        assert!(p.forward.is_empty(), "a new page: nothing to go forward to");
        p.go_back();
        frame_with(&ctx, &mut p, vec![key(egui::Key::ArrowRight, egui::Key::CloseBracket)]);
        assert_eq!(p.page, Page::Years);

        // play the album from its first song; the next song follows gaplessly
        let key = p.lib.track(&a1).unwrap().song().album_key();
        p.go(Page::Album(key.clone()));
        frame(&ctx, &mut p);
        let album: Vec<String> = p.page_songs();
        assert_eq!(album, vec![a1.clone(), a2.clone()]);
        p.play_list(album.clone(), Some(&a1), "Paper Lanterns");
        assert_eq!(p.now.as_ref().unwrap().path, a1);
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().unwrap_or(0.0) > 0.3);
        assert!(p.is_playing());
        assert_eq!(p.engine.info().unwrap().device, "Null output (no sound)");

        // Now Playing reads the synced lyrics
        p.go(Page::NowPlaying);
        frame(&ctx, &mut p);
        match p.lyrics_of_now() {
            Some(ShownLyrics::Synced(lines)) => assert_eq!(lines.len(), 3),
            other => panic!("no synced lyrics: {other:?}"),
        }
        // 2.1: on Now Playing the Lyrics button hides the lyrics and the page stays; pressed
        // again it shows them; the LCD's cover leaves the page and opens it again
        p.lyrics_button();
        frame(&ctx, &mut p);
        assert!(p.page == Page::NowPlaying && p.lyrics_hidden);
        p.lyrics_button();
        frame(&ctx, &mut p);
        assert!(p.page == Page::NowPlaying && !p.lyrics_hidden);
        p.cover_clicked();
        assert!(p.page != Page::NowPlaying);
        p.cover_clicked();
        frame(&ctx, &mut p);
        assert_eq!(p.page, Page::NowPlaying);
        // 2.1: Play Next from a song's menu comes first; the gapless look-ahead leaves the queue alone
        p.queue_songs(&[b1.clone()], true);
        assert_eq!(p.queue.as_ref().unwrap().up_next(2), vec![b1.clone(), a2.clone()]);
        assert_eq!(p.queue.as_ref().unwrap().queued, vec![b1.clone()]);
        p.queue.as_mut().unwrap().queued.clear();
        p.update_next();

        // likes are saved at once
        p.toggle_like(&a1);
        assert!(playerstate::load(None).is_liked(&a1));
        p.go(Page::Liked);
        frame(&ctx, &mut p);
        assert_eq!(p.page_songs(), vec![a1.clone()]);

        // the song ends and the next one of the album plays, without a gap
        run_until(&ctx, &mut p, "the second song", |p| p.now.as_ref().is_some_and(|n| n.path == a2));
        assert_eq!(p.queue.as_ref().unwrap().current(), Some(a2.as_str()));
        // then the album ends: playback stops (repeat off)
        run_until(&ctx, &mut p, "the end of the album", |p| p.now.as_ref().is_some_and(|n| !n.active));
        frame(&ctx, &mut p);
        // both songs are in the play history, the newest first
        let recent: Vec<String> = p.recently_played().into_iter().map(|(x, _)| x).collect();
        assert_eq!(recent, vec![a2.clone(), a1.clone()]);
        let st = p.stats();
        assert_eq!((st.logged, st.songs), (2, 2), "{st:?}");
        assert!(!realhires::stats::cards(&st).is_empty());
        for page in [Page::Library, Page::RecentlyPlayed, Page::Stats, Page::StatsDetails] {
            p.go(page);
            frame(&ctx, &mut p);
        }
        // the calendar of Your Stats (2.1): the month of the plays, the day's plays newest
        // first, and a song of the list plays the day's songs from it
        p.go(Page::Stats);
        frame(&ctx, &mut p);
        let first = realhires::stats::local_parts(p.history.as_ref().unwrap().plays(0.0, None)[0].started);
        p.calendar.month = (first.year, first.month);
        frame(&ctx, &mut p);
        let today = first.day as usize - 1;
        assert!(p.calendar.minutes[today] > 0.0 && p.calendar.levels[today] >= 1, "{:?}", p.calendar.minutes);
        p.calendar_choose(first.day);
        frame(&ctx, &mut p);
        let rows: Vec<(&str, &str, &str)> =
            p.calendar.rows.iter().map(|r| (r.title.as_str(), r.artist.as_str(), r.minutes.as_str())).collect();
        assert_eq!(rows, vec![("Paper in the Rain", "Mira Calloway", "<1 min"), ("Lanterns Over Water", "Mira Calloway", "<1 min")]);
        let lp = realhires::stats::local_parts(p.calendar.rows[1].started);
        assert_eq!(p.calendar.rows[1].time, format!("{:02}:{:02}", lp.hour, lp.minute));
        p.calendar_play(1);
        assert_eq!(p.now.as_ref().unwrap().path, a1);
        assert_eq!(p.queue.as_ref().unwrap().context, vec![a2.clone(), a1.clone()]);
        p.engine.stop();
        p.calendar_choose(first.day);
        frame(&ctx, &mut p);
        assert!(p.calendar.day.is_none() && p.calendar.rows.is_empty(), "the chosen day again hides the list");

        // playlists: make one, add, play from it, rename, delete
        p.apply_name(NameAction::NewPlaylist(vec![b1.clone()]), "Road Trip").unwrap();
        let pid = p.state.playlists[0].id.clone();
        p.add_to_playlist(&pid, &[a2.clone(), "/gone/song.flac".to_string()]);
        assert_eq!(p.playlist_songs(&pid), vec![b1.clone(), a2.clone(), "/gone/song.flac".to_string()]);
        p.go(Page::Playlist(pid.clone()));
        frame(&ctx, &mut p);
        p.play_list(p.playlist_songs(&pid), None, "Road Trip");
        assert_eq!(p.queue.as_ref().unwrap().context, vec![b1.clone(), a2.clone()], "missing files are skipped");
        p.engine.stop();
        p.apply_name(NameAction::RenamePlaylist(pid.clone()), "Night Drive").unwrap();
        assert_eq!(playerstate::load(None).playlists[0].name, "Night Drive");
        assert!(p.apply_name(NameAction::NewPlaylist(vec![]), "   ").is_err());
        p.confirmed(ConfirmAction::DeletePlaylist(pid));
        assert!(playerstate::load(None).playlists.is_empty());

        // a disliked song is left out of a shuffle
        p.toggle_dislike(&a2);
        assert!(playerstate::load(None).is_disliked(&a2));
        p.set_shuffle("library");
        p.play_list(vec![a1.clone(), a2.clone(), b1.clone()], Some(&a1), "Shuffle");
        assert!(!p.queue.as_ref().unwrap().order.contains(&a2), "{:?}", p.queue.as_ref().unwrap().order);
        p.set_shuffle("off");
        p.toggle_dislike(&a2);
        p.engine.stop();

        // EQ presets: save, rename, import an AutoEQ file, export both ways
        p.state.eq.apply_preset("Jazz");
        p.apply_name(NameAction::SaveEqPreset, "My Jazz").unwrap();
        assert!(p.apply_name(NameAction::SaveEqPreset, "rock").is_err());
        p.apply_name(NameAction::RenameEqPreset("My Jazz".into()), "Late Jazz").unwrap();
        assert_eq!(p.state.matching_eq_preset(), "Late Jazz");
        let auto = "Preamp: -6.2 dB\nFilter 1: ON PK Fc 105 Hz Gain 3.5 dB Q 0.70\nFilter 2: ON LSC Fc 105 Hz Gain 4.1 dB Q 0.71\n";
        assert_eq!(p.import_eq_text(auto, "HD 600").unwrap(), "HD 600");
        assert_eq!(p.import_eq_text(auto, "HD 600").unwrap(), "HD 600 2");
        assert!(p.state.eq.parametric_enabled && p.state.eq.bands.len() == 2);
        assert!(realhires::eq::export_apo("HD 600", &p.state.eq).contains("Filter 2: ON LSC Fc 105.0 Hz Gain 4.1 dB Q 0.71"));
        assert!(realhires::eq::import_eq(&realhires::eq::export_json("x", &p.state.eq), "y").is_ok());
        assert_eq!(playerstate::load(None).eq_presets.len(), 3);
        p.eq_open = true;
        frame(&ctx, &mut p);
        p.eq_open = false;

        // a theme of one's own: made from Midnight, a colour changed, in use
        p.set_theme("Midnight");
        frame(&ctx, &mut p);
        assert!(ctx.global_style().visuals.dark_mode);
        p.apply_name(NameAction::NewTheme("Midnight".into()), "My Night").unwrap();
        assert_eq!(p.scanner.cfg.theme, "My Night");
        let mine = p.custom_themes.iter().position(|t| t.name == "My Night").unwrap();
        p.custom_themes[mine].colors[5] = "#00ff00".into();
        p.themes_changed();
        frame(&ctx, &mut p);
        assert_eq!(crate::look::current(&ctx).accent, crate::look::parse_hex("#00ff00"));
        assert_eq!(realhires::themes::load_custom(None)[mine].colors[5], "#00ff00");
        p.go(Page::Settings);
        p.settings_group = crate::pages::settings_tab_of("Appearance");
        frame(&ctx, &mut p);
        p.confirmed(ConfirmAction::DeleteTheme("My Night".into()));
        assert_eq!(p.scanner.cfg.theme, realhires::themes::SYSTEM);
        p.set_theme("Light");
        frame(&ctx, &mut p);

        // shuffle and repeat modes go to the queue and the saved state
        p.play_list(album.clone(), Some(&a1), "Paper Lanterns");
        let first = p.now.as_ref().unwrap().token;
        p.set_shuffle("library");
        p.set_repeat("song");
        assert_eq!((p.queue.as_ref().unwrap().shuffle.as_str(), p.queue.as_ref().unwrap().repeat.as_str()), ("library", "song"));
        // the same song again, gaplessly, as a new play of it
        run_until(&ctx, &mut p, "repeat song", |p| p.now.as_ref().is_some_and(|n| n.token != first));
        assert_eq!(p.now.as_ref().unwrap().path, a1);
        p.set_repeat("off");
        p.set_shuffle("off");
        // paused from here on: the song lasts 2 s, and the quality scan below took longer on
        // the Windows runner, so the next song had started before quitting
        p.toggle_play();
        assert!(!p.is_playing());

        // the windows
        p.open_info();
        p.eq_open = true;
        p.state.eq = realhires::eq::EqState::default();
        p.state.eq.enabled = true;
        p.state.eq.apply_preset("Rock");
        p.set_eq();
        frame(&ctx, &mut p);
        let t = p.lib.track(&a1).unwrap().clone();
        let secs = crate::eqwin::info_sections(&t, 2, p.engine.info().as_ref(), &p.state, &p.scanner.cfg, None, None);
        let flat: Vec<String> = secs.iter().flat_map(|(_, r)| r.iter().map(|(k, v)| format!("{k}={v}"))).collect();
        assert!(flat.contains(&"Sample rate=44.1 kHz".to_string()), "{flat:?}");
        assert!(flat.contains(&"Track=1 of 2".to_string()), "{flat:?}");
        assert!(flat.iter().any(|x| x.starts_with("Equalizer=Graphic: Rock")), "{flat:?}");
        assert!(flat.contains(&"Verdict=Not checked yet".to_string()), "{flat:?}");

        // search
        p.search = "tidewater".into();
        p.search_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert_eq!(p.page, Page::Search);
        p.search.clear();
        p.search_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert_ne!(p.page, Page::Search);

        // Settings: the menus that depend on the computer are filled
        p.go(Page::Settings);
        frame(&ctx, &mut p);
        assert!(p.scanner.choices.contains_key("font_family") && p.scanner.choices.contains_key("output_device"));
        p.settings_draft().gapless = false;
        p.settings_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert!(!p.scanner.cfg.gapless && !realhires::settings::load(None).gapless);

        // Quality check: the 1.x scanner on the library folders
        p.check_library();
        assert_eq!(p.page, Page::Quality);
        run_until(&ctx, &mut p, "the quality scan", |p| !p.scanner.scanning && p.scanner.results.len() == 3);
        p.open_info();
        assert!(p.info.as_ref().unwrap().verdict.is_some());

        // quitting remembers the song; the next start shows it paused there
        p.on_exit();
        drop(p);
        let st = playerstate::load(None);
        assert_eq!(st.last_path, a1);
        assert_eq!((st.eq.preset.as_str(), st.eq.enabled), ("Rock", true));
        let mut again = Player::new(&ctx, realhires::settings::load(None), vec![]);
        frame(&ctx, &mut again);
        assert_eq!(again.now.as_ref().map(|n| n.path.clone()), Some(a1.clone()));
        assert!(!again.is_playing() && again.engine.is_paused());
        assert!(again.state.is_liked(&a1));
        drop(again);
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = b1;
    }

    #[test]
    fn edit_info_and_theme_files() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 1.0);
        let a2 = song(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", 2, 44_100, 1.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());

        // a theme file put into the themes folder appears in the menu, as it is
        let folder = realhires::themes::folder(None);
        assert_eq!(folder, tmp.join("themes"));
        std::fs::create_dir_all(&folder).unwrap();
        let neon = realhires::themes::normalize(&realhires::json::parse(
            r##"{"name": "Neon", "dark": true, "colors": {"accent": "#39ff14"}}"##).unwrap()).unwrap();
        std::fs::write(folder.join("neon.json"), realhires::themes::export_theme(&neon)).unwrap();
        std::fs::write(folder.join("broken.json"), "{").unwrap();
        assert!(p.reload_file_themes());
        assert!(p.scanner.choices["theme"].contains(&"Neon".to_string()));
        p.set_theme("Neon");
        p.go(Page::Settings);
        frame(&ctx, &mut p);
        assert_eq!(p.theme_file("Neon"), Some(folder.join("neon.json").as_path()));
        assert_eq!(look::current(&ctx).accent, look::parse_hex("#39ff14"));
        assert!(realhires::themes::load_custom(None).is_empty(), "a folder theme is not copied into themes.json");
        // a dropped (or imported) theme file becomes one of the user's own themes
        let sunset = tmp.join("sunset.json");
        let mut t = neon.clone();
        t.name = "Sunset".into();
        std::fs::write(&sunset, realhires::themes::export_theme(&t)).unwrap();
        assert!(crate::app::is_theme_file(&sunset) && !crate::app::is_theme_file(&tmp.join("missing.json")));
        p.import_theme_path(&sunset);
        assert_eq!(p.scanner.cfg.theme, "Sunset");
        assert_eq!(realhires::themes::load_custom(None)[0].name, "Sunset");
        // a second file called Neon gets a free name
        std::fs::write(folder.join("other.json"), realhires::themes::export_theme(&neon)).unwrap();
        p.reload_file_themes();
        assert!(p.scanner.choices["theme"].contains(&"Neon 2".to_string()));

        // Properties (2.0 "Edit Info") on one song: the composer and the release date
        p.go(Page::AllSongs);
        p.edit_song_info(&a1);
        run_until(&ctx, &mut p, "the tags", |p| !p.edit_info.as_ref().unwrap().reading());
        assert_eq!(p.edit_info.as_ref().unwrap().text[0], "Lanterns Over Water");
        // the window can be made bigger by its corner (2.1), and keeps that size for the next one
        frame(&ctx, &mut p);
        let window = || ctx.memory(|m| m.area_rect(egui::Id::new(crate::editinfo::WINDOW_ID))).unwrap();
        let before = window();
        assert!(before.width() >= 420.0, "{before:?}");
        let corner = before.max - vec2(3.0, 3.0);
        let wider = corner + vec2(200.0, 0.0);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(corner)]);
        frame_with(&ctx, &mut p, vec![button(corner, true)]);
        for i in 1..=4 {
            frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(corner + vec2(50.0 * i as f32, 0.0))]);
        }
        frame_with(&ctx, &mut p, vec![button(wider, false)]);
        frame(&ctx, &mut p);
        let after = window();
        assert!(after.width() >= before.width() + 150.0, "{before:?} → {after:?}");
        {
            let cfg = p.scanner.cfg.clone();
            let w = p.edit_info.as_mut().unwrap();
            w.set("composer", "Lena Frost");
            w.set("date", "2004-05-28");
            assert!(w.save(&ctx, &cfg));
        }
        run_until(&ctx, &mut p, "saving", |p| p.edit_info.is_none());
        run_until(&ctx, &mut p, "the library", |p| {
            p.lib_rx.is_none() && p.lib.track(&a1).is_some_and(|t| t.composer == "Lena Frost")
        });
        let tags = realhires::probe::probe(&a1).unwrap().tags;
        assert_eq!(realhires::probe::tag(&tags, "date"), Some("2004-05-28"));
        assert_eq!(realhires::probe::tag(&tags, "title"), Some("Lanterns Over Water"), "an unchanged field stays");

        // a bad track number is refused and nothing is written
        p.edit_song_info(&a2);
        run_until(&ctx, &mut p, "the tags", |p| !p.edit_info.as_ref().unwrap().reading());
        frame(&ctx, &mut p);
        assert_eq!(window().width(), after.width(), "the size is kept for the session");
        {
            let cfg = p.scanner.cfg.clone();
            let w = p.edit_info.as_mut().unwrap();
            w.set("track", "two");
            assert!(w.save(&ctx, &cfg));
            assert!(w.error.contains("must be a number"), "{}", w.error);
        }
        frame(&ctx, &mut p);
        assert!(p.edit_info.is_some());
        assert_eq!(realhires::probe::tag(&realhires::probe::probe(&a2).unwrap().tags, "track"), Some("2"));
        p.edit_info = None;

        // Edit album info: the album artist and the genre of every song of the album
        let key = p.lib.track(&a1).unwrap().song().album_key();
        p.go(Page::Album(key));
        frame(&ctx, &mut p);
        let album = p.lib.album_of(&a1).unwrap().clone();
        p.edit_album_info(&album);
        assert_eq!(p.edit_info.as_ref().unwrap().subheading, "Mira Calloway · 2 songs");
        run_until(&ctx, &mut p, "the tags", |p| !p.edit_info.as_ref().unwrap().reading());
        {
            let w = p.edit_info.as_ref().unwrap();
            assert_eq!(w.text[2], "Paper Lanterns");
            assert_eq!(w.text[0], "", "the titles differ, so the field starts empty");
            assert!(w.changes().is_empty());
        }
        frame(&ctx, &mut p);
        {
            let cfg = p.scanner.cfg.clone();
            let w = p.edit_info.as_mut().unwrap();
            w.set("genre", " Jazz ");
            w.set("album_artist", "Various Lanterns");
            assert_eq!(
                w.changes(),
                vec![("album_artist".to_string(), "Various Lanterns".to_string()), ("genre".to_string(), " Jazz ".to_string())]
            );
            assert!(w.save(&ctx, &cfg));
        }
        run_until(&ctx, &mut p, "saving the album", |p| p.edit_info.is_none());
        run_until(&ctx, &mut p, "the library", |p| {
            p.lib_rx.is_none()
                && [&a1, &a2].iter().all(|a| p.lib.track(a).is_some_and(|t| t.genre == "Jazz" && t.album_artist == "Various Lanterns"))
        });
        assert_eq!(p.lib.album_of(&a1).unwrap().tracks.len(), 2, "the album stays one album");
        // 2.28: the album's page follows it to its new key (its album artist changed)
        assert_eq!(p.page, Page::Album(p.lib.album_of(&a1).unwrap().key.clone()), "the page follows the album");
        assert_eq!(p.lib.track(&a2).unwrap().title, "Paper in the Rain");
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bit_perfect_playback_controls() {
        // Settings, Playback, Bit-perfect playback (2.1): the song restarts where it was in its own
        // format, the gain is exactly 1 (the saved volume is kept), the equalizer is heard (2.3; it
        // was bypassed before), and the Playback info has the Bit-perfect line and the device's real
        // format
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-bitperfect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        let a = song(&music, "Night Train", "Coastline", "Ada Lux", "Pop", 1, 96_000, 3.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 1 && p.lib_rx.is_none());
        p.set_volume(0.5);
        p.state.eq.enabled = true;
        p.state.eq.apply_preset("Rock");
        p.set_eq();
        p.play_list(vec![a.clone()], Some(&a), "Night Train");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().unwrap_or(0.0) > 0.5);
        assert_eq!(p.engine.gain(), 0.25);
        assert_eq!(p.engine.info().unwrap().bit_perfect, "Off");
        let before = p.engine.position().unwrap();
        p.settings_draft().bit_perfect = true;
        p.settings_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert!(p.scanner.cfg.bit_perfect && realhires::settings::load(None).bit_perfect);
        assert!(p.engine.bit_perfect() && p.engine.gain() == 1.0 && p.state.volume == 0.5);
        run_until(&ctx, &mut p, "the restart", |p| p.engine.position().unwrap_or(0.0) > before + 0.1);
        assert_eq!(p.now.as_ref().unwrap().path, a, "the same song goes on");
        let info = p.engine.info().unwrap();
        assert_eq!((info.rate, info.sample_format), (96_000, realhires::bitperfect::Format::I16));
        let t = p.lib.track(&a).unwrap().clone();
        let secs = crate::eqwin::info_sections(&t, 1, Some(&info), &p.state, &p.scanner.cfg, None, None);
        let flat: Vec<String> = secs.iter().flat_map(|(_, r)| r.iter().map(|(k, v)| format!("{k}={v}"))).collect();
        for want in [
            "Output=96 kHz, 16-bit integer, stereo",
            "Bit-perfect=No: The equalizer is on, so the samples are changed. The device still runs at 96 kHz.",
            "Volume=0.0 dB", // 2.5: followed by why the volume is not used
        ] {
            assert!(flat.iter().any(|x| x.starts_with(want)), "{want}: {flat:?}");
        }
        assert!(flat.iter().any(|x| x.starts_with("Equalizer=Graphic: Rock")), "{flat:?}");
        p.eq_open = true;
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("Bit-perfect playback is on: with the equalizer on"), "{shown}");
        // the equalizer off: bit-perfect again
        p.state.eq.enabled = false;
        p.set_eq();
        let info = p.engine.info().unwrap();
        assert_eq!(info.bit_perfect, "Yes: 16-bit, 96 kHz, Null output (no sound)");
        p.set_volume(0.1); // the slider is disabled, and nothing else changes the volume either
        assert_eq!(p.state.volume, 0.5);
        p.settings_draft().bit_perfect = false;
        p.settings_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert!(!p.engine.bit_perfect() && p.engine.gain() == 0.25);
        run_until(&ctx, &mut p, "the normal path", |p| {
            p.engine.info().is_some_and(|i| i.sample_format == realhires::bitperfect::Format::F32)
        });
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Album covers are made ahead once the library is read, stay when the
    /// library is read again, and only a changed album's cover is made again.
    #[test]
    fn covers_are_made_ahead_and_kept() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 0.5);
        song(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", 1, 48_000, 0.5);
        for (album, name, colour) in [("Paper Lanterns", "cover.png", "red"), ("Harbour Lights", "folder.png", "blue")] {
            let img = music.join(album).join(name).to_string_lossy().into_owned();
            ffmpeg(&["-f", "lavfi", "-i", &format!("color=c={colour}:s=96x96"), "-frames:v", "1", &img]);
        }
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());
        let paths = |a: &Album| -> Vec<String> { a.tracks.iter().map(|t| t.path.clone()).collect() };
        assert_eq!(p.covers.grid_px(), crate::cover_cache::GRID_PX);
        run_until(&ctx, &mut p, "the covers made ahead", |p| {
            p.covers.prefetching() == 0
                && p.lib.albums.iter().all(|a| realhires::covers::is_cached(&paths(a), crate::cover_cache::GRID_PX))
        });
        p.go(Page::Albums);
        let shown = |p: &Player| -> Vec<(String, egui::TextureId)> {
            let mut v: Vec<(String, egui::TextureId)> = p
                .lib
                .albums
                .iter()
                .filter_map(|a| {
                    let t = p.covers.tex.get(&a.key)?.iter().find(|(s, _)| *s == crate::cover_cache::GRID_PX)?;
                    Some((a.key.clone(), t.1.as_ref()?.id()))
                })
                .collect();
            v.sort();
            v
        };
        run_until(&ctx, &mut p, "the covers on screen", |p| shown(p).len() == 2);
        let before = shown(&p);

        // the library is read again: the textures stay
        p.update_library();
        run_until(&ctx, &mut p, "the second update", |p| p.lib_rx.is_none());
        frame(&ctx, &mut p);
        assert_eq!(shown(&p), before);

        // a song changes: only its album's cover is made again
        let f = std::fs::File::options().write(true).open(&a1).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(86_400)).unwrap();
        drop(f);
        let key_a = p.lib.track(&a1).unwrap().song().album_key();
        p.update_library();
        run_until(&ctx, &mut p, "the third update", |p| p.lib_rx.is_none());
        let now = shown(&p);
        assert_eq!(now.len(), 1, "{now:?}");
        assert!(now[0].0 != key_a && before.contains(&now[0]));
        run_until(&ctx, &mut p, "the new cover", |p| shown(p).len() == 2);
        let after = shown(&p);
        assert!(after.iter().any(|(k, id)| *k == key_a && !before.contains(&(k.clone(), *id))));
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// An update asked for while one runs is not dropped: it runs once that one ends
    /// (Python's `lib_again`), so a song changed meanwhile is read. Before 2.5 the
    /// request was lost, which the jacket test hit on the slow Windows runner.
    #[test]
    fn an_update_asked_for_while_one_runs_runs_afterwards() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 0.5);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 1 && p.lib_rx.is_none());
        let old = p.lib.track(&a1).unwrap().mtime_ns;
        p.update_library();
        assert!(p.lib_rx.is_some() && !p.lib_again, "an update runs");
        // the song changes while that update may already have read it
        let f = std::fs::File::options().write(true).open(&a1).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * 86_400)).unwrap();
        drop(f);
        p.update_library();
        assert!(p.lib_again, "asked again while it runs: remembered");
        run_until(&ctx, &mut p, "both updates", |p| p.lib_rx.is_none() && !p.lib_again);
        let new = p.lib.track(&a1).unwrap().mtime_ns;
        assert!(new != old, "the change made meanwhile was read ({old} -> {new})");
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6 (1aa): Recently Added keeps the date a song was added.  The library's first
    /// reading dates its songs by their files, an album copied in later is dated when it is
    /// first seen, and an album edited in Properties (new tags and a new cover: new
    /// modification times) keeps its place on the Library page and the Recently Added page; a
    /// song renamed by the app keeps its date; the Date added column follows it.
    #[test]
    fn date_added_26_recently_added_keeps_an_edited_album_in_its_place() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-added26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let o1 = song(&music, "Older Album", "Old One", "Ann Older", "Pop", 1, 44_100, 0.5);
        let o2 = song(&music, "Older Album", "Old Two", "Ann Older", "Pop", 2, 44_100, 0.5);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());
        // the first reading: the files' creation times where the system records them, else their modification times
        for path in [&o1, &o2] {
            let meta = std::fs::metadata(path).unwrap();
            let mtime = realhires::store::stat(path).unwrap().1;
            let want = musiclib::date_added(musiclib::created_ns(&meta), mtime, musiclib::now_ns(), true);
            assert_eq!(p.lib.track(path).unwrap().added, want, "{path}");
        }
        // an album copied in later is dated when it is first seen
        std::thread::sleep(Duration::from_millis(50));
        let n1 = song(&music, "Newer Album", "New One", "Bo Newer", "Jazz", 1, 44_100, 0.5);
        let n2 = song(&music, "Newer Album", "New Two", "Bo Newer", "Jazz", 2, 44_100, 0.5);
        let before = musiclib::now_ns();
        p.update_library();
        run_until(&ctx, &mut p, "the new album", |p| p.lib.tracks.len() == 4 && p.lib_rx.is_none());
        let after = musiclib::now_ns();
        for path in [&n1, &n2] {
            let added = p.lib.track(path).unwrap().added;
            assert!(before <= added && added <= after, "{path}: {before} <= {added} <= {after}");
        }
        let recent = |p: &Player| p.lib.recent.iter().map(|i| p.lib.albums[*i].title.clone()).collect::<Vec<_>>();
        assert_eq!(recent(&p), ["Newer Album", "Older Album"]);
        let added: HashMap<String, i64> = p.lib.tracks.iter().map(|t| (t.path.clone(), t.added)).collect();
        let mtimes: HashMap<String, i64> = p.lib.tracks.iter().map(|t| (t.path.clone(), t.mtime_ns)).collect();
        // the Library page and the Recently Added page show the new album first
        let order = |text: &str| (text.find("Newer Album"), text.find("Older Album"));
        p.enter(Page::Library);
        let (new_at, old_at) = order(&texts(&ctx, &mut p));
        assert!(new_at.is_some() && old_at.is_some() && new_at < old_at, "{new_at:?} {old_at:?}");
        // Properties writes the older album's tags and a new cover
        std::thread::sleep(Duration::from_millis(50));
        let older = vec![o1.clone(), o2.clone()];
        let changes: realhires::tagedit::Changes =
            vec![("genre".into(), "Glacial".into()), ("date".into(), "2002".into())];
        let out = realhires::tagedit::save_tags(&older, &changes, None, |_, _, _| {});
        assert!(out.iter().all(|o| o.ok), "{:?}", out.iter().map(|o| o.message.clone()).collect::<Vec<_>>());
        let png = tmp.join("cover.png");
        ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=32x32:d=1", "-frames:v", "1", &png.to_string_lossy()]);
        let out = realhires::tagedit::set_cover(&older, &std::fs::read(&png).unwrap(), "image/png", None, |_, _, _| {});
        assert!(out.iter().all(|o| o.ok), "{:?}", out.iter().map(|o| o.message.clone()).collect::<Vec<_>>());
        p.update_library();
        run_until(&ctx, &mut p, "the edited album", |p| {
            p.lib_rx.is_none() && older.iter().all(|s| p.lib.track(s).is_some_and(|t| t.genre == "Glacial"))
        });
        for path in &older {
            let t = p.lib.track(path).unwrap();
            assert!(t.mtime_ns != mtimes[path] && t.mtime_ns > added[&n1], "{path}: the file changed after the new album");
            assert_eq!(t.added, added[path], "{path}: its date added stays");
            assert_eq!(sort_key(t, SongCol::Added).0, format!("{:020}", t.added));
        }
        let now: HashMap<String, i64> = p.lib.tracks.iter().map(|t| (t.path.clone(), t.added)).collect();
        assert_eq!(now, added);
        assert_eq!(recent(&p), ["Newer Album", "Older Album"], "the edited album keeps its place");
        let (new_at, old_at) = order(&texts(&ctx, &mut p));
        assert!(new_at.is_some() && new_at < old_at, "the Library page: {new_at:?} {old_at:?}");
        p.enter(Page::Recent);
        let (new_at, old_at) = order(&texts(&ctx, &mut p));
        assert!(new_at.is_some() && old_at.is_some() && new_at < old_at, "Recently Added: {new_at:?} {old_at:?}");
        // a song the app renames (Tag Tools) keeps its date added
        let items = vec![realhires::tagformat::read_item(&n1)];
        let existing = realhires::tagformat::folder_paths(&[n1.clone()]);
        let plans = realhires::tagformat::plan_rename(&items, "%title% renamed", &existing, "").unwrap();
        let out = realhires::tagformat::rename_files(&plans, |_, _, _| {}, &String::new, None);
        assert!(out[0].ok, "{}", out[0].message);
        let moved = out[0].new_path.clone();
        crate::tagtools::paths_renamed(&mut p, &[(n1.clone(), moved.clone())]);
        run_until(&ctx, &mut p, "the renamed song", |p| p.lib_rx.is_none() && p.lib.track(&moved).is_some());
        assert!(p.lib.track(&n1).is_none());
        assert_eq!(p.lib.track(&moved).unwrap().added, added[&n1]);
        assert_eq!(recent(&p), ["Newer Album", "Older Album"]);
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6 (1ab): Delete Song… on the song playing (from its menu): the question names it,
    /// playback moves on to the next song, the file and its own lyrics go to the test trash
    /// (the cover stays), the library forgets it, its like and colour label go, its playlist
    /// keeps it as missing and the play history keeps its play; the Delete key on a chosen
    /// song asks too; Delete Album… from an album card empties the album's folder, which
    /// goes too; a song the system refuses is named in a message; Remove from Library hides
    /// a song until Settings → Library brings it back.
    #[test]
    fn delete_26_delete_song_album_and_remove_from_library() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-delete26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let bin = tmp.join("trash");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::trash::TRASH_ENV, &bin);
        let neon = song(&music, "Night Drive", "Neon Streets", "The Example Band", "Pop", 1, 8_000, 3.0);
        let midnight = song(&music, "Night Drive", "Midnight Signal", "The Example Band", "Pop", 2, 8_000, 3.0);
        let exit = song(&music, "Night Drive", "Last Exit", "The Example Band", "Pop", 3, 8_000, 3.0);
        let one = song(&music, "Quiet Room", "One", "Ann Quiet", "Jazz", 1, 8_000, 1.0);
        let two = song(&music, "Quiet Room", "Two", "Ann Quiet", "Jazz", 2, 8_000, 1.0);
        let stay = song(&music, "Keep", "Stay", "Bo Keep", "Rock", 1, 8_000, 1.0);
        let refused = song(&music, "Keep", "Locked", "Bo Keep", "Rock", 2, 8_000, 1.0);
        let lrc = midnight.replace(".flac", ".lrc");
        std::fs::write(&lrc, "[00:00.50] A line\n").unwrap();
        let cover = music.join("Night Drive").join("cover.jpg");
        std::fs::write(&cover, b"not a picture").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 7 && p.lib_rx.is_none());
        p.toggle_like(&midnight);
        p.toggle_like(&neon);
        p.set_label("song", &midnight, Some("#ff3b30"));
        let pid = p.state.create_playlist("Keep these", &[midnight.clone(), neon.clone()], 1.0);
        let night = p.lib.albums.iter().find(|a| a.title == "Night Drive").cloned().unwrap();
        let list: Vec<String> = night.tracks.iter().map(|t| t.path.clone()).collect();
        p.play_list(list, Some(&midnight), "Night Drive");
        run_until(&ctx, &mut p, "a second of the song", |p| p.engine.position().unwrap_or(0.0) > 1.2);

        // 1. the song menu of the song playing: Remove from Library and Delete Song… last
        p.go(Page::Album(night.key.clone()));
        let before = placed_texts(&ctx, &mut p);
        // the lowest of the texts: the playback bar above shows the song playing too
        let row_of = |texts: &[(String, Rect)], name: &str| {
            texts.iter().filter(|(t, _)| t == name).map(|(_, r)| *r).max_by(|a, b| a.top().total_cmp(&b.top())).expect("the row").center()
        };
        let row = row_of(&before, "Midnight Signal");
        right_click(&ctx, &mut p, row);
        let after = placed_texts(&ctx, &mut p);
        let items = new_texts(&before, &after);
        assert_eq!(items[items.len() - 2..], ["Remove from Library", "Delete Song…"], "{items:?}");
        click(&ctx, &mut p, last_text(&after, "Delete Song…"));
        match &p.confirm {
            Some(ConfirmAction::DeleteSongs { title, text, paths, permanent, .. }) => {
                assert_eq!(title, "Delete Song");
                assert!(!permanent, "the checkbox starts unticked");
                assert!(text.contains("Midnight Signal") && text.contains(realhires::trash::bin_name()), "{text}");
                assert_eq!(paths, &[midnight.clone()]);
            }
            other => panic!("{other:?}"),
        }
        let shown = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&shown, "Delete"));
        assert!(p.confirm.is_none());
        // the player let go of it and moved on to the next song, still playing
        assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(exit.clone()));
        assert!(p.is_playing() && !p.queue.as_ref().unwrap().order.contains(&midnight));
        run_until(&ctx, &mut p, "the deletion", |p| p.delete_last.is_some());
        let out = p.delete_last.take().unwrap();
        assert_eq!((out.moved, out.sidecars, out.refused), (vec![midnight.clone()], vec![lrc.clone()], vec![]));
        assert!(!std::path::Path::new(&midnight).exists() && !std::path::Path::new(&lrc).exists());
        assert!(cover.exists(), "the folder's cover stays");
        let mut files: Vec<String> =
            std::fs::read_dir(bin.join("files")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        assert_eq!(files, ["02 Midnight Signal.flac", "02 Midnight Signal.lrc"]);
        assert!(p.lib.track(&midnight).is_none() && !p.state.is_liked(&midnight) && p.state.is_liked(&neon));
        assert!(p.label_of("song", &midnight).is_none());
        assert_eq!(p.state.playlist(&pid).unwrap().songs, [midnight.clone(), neon.clone()], "a playlist shows it as missing");
        let plays = p.history.as_ref().unwrap().plays(0.0, None);
        assert!(plays.iter().any(|pl| pl.path == midnight), "the play history stays");
        assert!(Library::open(None).unwrap().tracks().iter().all(|t| t.path != midnight));

        // 2. the Delete key on a song chosen in a list asks too (Esc: nothing happens)
        let shown = placed_texts(&ctx, &mut p);
        let row = row_of(&shown, "Neon Streets");
        click(&ctx, &mut p, row);
        assert_eq!(p.selected_song.as_deref(), Some(neon.as_str()));
        let key = |k| egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame_with(&ctx, &mut p, vec![key(egui::Key::Delete)]);
        match &p.confirm {
            Some(ConfirmAction::DeleteSongs { text, paths, .. }) => assert!(text.contains("Neon Streets") && paths == &[neon.clone()]),
            other => panic!("{other:?}"),
        }
        frame_with(&ctx, &mut p, vec![key(egui::Key::Escape)]);
        frame(&ctx, &mut p);
        assert!(p.confirm.is_none() && std::path::Path::new(&neon).exists());

        // 3. Delete Album… from an album card: the folder left empty goes too
        let (items, after) = album_card_menu(&ctx, &mut p, "Quiet Room");
        assert!(items.ends_with(&["Remove from Library".to_string(), "Delete Album…".to_string()]), "{items:?}");
        click(&ctx, &mut p, last_text(&after, "Delete Album…"));
        match &p.confirm {
            Some(ConfirmAction::DeleteSongs { title, text, .. }) => {
                assert_eq!(title, "Delete Album");
                assert!(text.contains("Quiet Room") && text.contains("“One”") && text.contains("“Two”"), "{text}");
            }
            other => panic!("{other:?}"),
        }
        let shown = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&shown, "Delete"));
        run_until(&ctx, &mut p, "the album", |p| p.delete_last.is_some());
        let out = p.delete_last.take().unwrap();
        let quiet = realhires::paths::parent(&one);
        assert_eq!((out.moved, out.folders), (vec![one.clone(), two.clone()], vec![quiet.clone()]));
        assert!(!std::path::Path::new(&quiet).exists() && bin.join("files").join("Quiet Room").is_dir());
        assert!(!p.lib.albums.iter().any(|a| a.title == "Quiet Room"));

        // 4. a song the system refuses (here: held by another program for the whole wait) is
        // named in a message, and the other song still goes
        let held = refused.clone();
        let check = realhires::embed::add_in_use_check(std::sync::Arc::new(move |path: &str| path == held));
        p.confirmed(ConfirmAction::DeleteSongs {
            title: String::new(),
            text: String::new(),
            permanent_text: String::new(),
            paths: vec![refused.clone(), exit.clone()],
            permanent: false,
        });
        run_until(&ctx, &mut p, "the refusal", |p| p.delete_last.is_some());
        realhires::embed::remove_in_use_check(check);
        let out = p.delete_last.take().unwrap();
        assert_eq!(out.moved, [exit.clone()]);
        assert_eq!(out.refused.iter().map(|r| r.0.clone()).collect::<Vec<_>>(), [refused.clone()]);
        match &p.confirm {
            Some(ConfirmAction::Notice { text, .. }) => assert!(text.contains("Locked") && !text.contains("Last Exit"), "{text}"),
            other => panic!("{other:?}"),
        }
        let shown = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&shown, "OK"));
        assert!(p.confirm.is_none() && std::path::Path::new(&refused).exists() && p.lib.track(&refused).is_some());

        // 5. Remove from Library: the file stays, the song is hidden until Settings brings it back
        let keep = p.lib.albums.iter().find(|a| a.title == "Keep").cloned().unwrap();
        p.go(Page::Album(keep.key.clone()));
        let before = placed_texts(&ctx, &mut p);
        let row = row_of(&before, "Stay");
        right_click(&ctx, &mut p, row);
        let after = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&after, "Remove from Library"));
        assert!(p.lib.track(&stay).is_none() && std::path::Path::new(&stay).exists());
        assert_eq!(p.history.as_ref().unwrap().hidden_paths(), [stay.clone()]);
        assert!(Library::open(None).unwrap().tracks().iter().all(|t| t.path != stay));
        p.settings_group = crate::pages::settings_tab_of("Library");
        p.go(Page::Settings);
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("Hidden songs") && shown.contains("“Stay” — Bo Keep"), "{shown}");
        assert_eq!(p.hidden_rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>(), [stay.clone()]);
        p.bring_back(&[stay.clone()]);
        run_until(&ctx, &mut p, "Bring Back", |p| p.lib.track(&stay).is_some() && p.lib_rx.is_none());
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("No songs are hidden."), "{shown}");
        std::env::remove_var(realhires::trash::TRASH_ENV);
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A click as a person makes it: the pointer moves there, presses, releases.
    /// 2.6 (1j, 1v, 1x): Lyrics chosen again hides and shows the lyrics with the switch kept
    /// above the cover; the current synced line is level with the cover's centre; a song
    /// without lyrics gets the centred cover with Get lyrics under it; a page's Shuffle is
    /// always "Songs in this list".
    #[test]
    fn now_playing_26_lyrics_switch_line_level_no_lyrics_and_shuffle() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-np26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var(realhires::jacket::NO_ANIMATION_ENV, "1");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let first = song(&music, "Northern Lights", "First Light", "Aurora Fields", "Ambient", 1, 44_100, 20.0);
        let glacier = song(&music, "Northern Lights", "Glacier Song", "Aurora Fields", "Ambient", 2, 44_100, 20.0);
        let lines: Vec<String> = (0..12).map(|i| format!("[00:{:02}.00]Line number {i}", 1 + i)).collect();
        std::fs::write(realhires::lyrics::sidecar(&glacier, ".lrc"), lines.join("\n") + "\n").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());
        let album = vec![first.clone(), glacier.clone()];
        p.play_list(album.clone(), Some(&glacier), "Northern Lights");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        p.lyrics_button();
        assert_eq!(p.np_mode(), NpMode::Halves);

        // the current line (Line number 4 at 5.5 s) stands level with the cover's centre
        p.seek(5.5);
        for _ in 0..40 {
            frame(&ctx, &mut p);
            std::thread::sleep(Duration::from_millis(15)); // the scroll takes 0.35 s
        }
        let texts = placed_texts(&ctx, &mut p);
        let cover = p.np_hits.cover.expect("the cover");
        let line = texts.iter().find(|t| t.0 == "Line number 4").expect("the current line").1;
        assert!((line.center().y - cover.center().y).abs() < 10.0, "level with the cover's centre: {line:?} {cover:?}");
        assert!((p.np_hits.lyrics_mid.unwrap() - cover.center().y).abs() < 1.0);

        // 1j: Lyrics clicked again hides the lyrics; the switch stays above the centred cover
        // with no segment chosen; clicked again, the lyrics come back
        let seg = texts.iter().filter(|t| t.0 == "Lyrics" && t.1.top() < 140.0).map(|t| t.1).next().expect("the Lyrics segment");
        click(&ctx, &mut p, seg.center());
        assert!(p.lyrics_hidden && p.np_mode() == NpMode::Centred && p.np_switch_value().is_none());
        let texts = placed_texts(&ctx, &mut p);
        assert!(texts.iter().any(|t| t.0 == "Up Next"), "the switch stays");
        let cover = p.np_hits.cover.expect("the cover");
        let side = p.layout_ui.sidebar_rect.expect("the sidebar").right();
        assert!((cover.center().x - (side + 1280.0) / 2.0).abs() < 2.0, "in the middle of the page: {cover:?}");
        let seg2 = texts.iter().filter(|t| t.0 == "Lyrics" && t.1.top() < 140.0).map(|t| t.1).next().expect("the Lyrics segment");
        assert!(seg2.bottom() < cover.top(), "the switch is above the cover");
        click(&ctx, &mut p, seg2.center());
        assert!(!p.lyrics_hidden && p.np_mode() == NpMode::Halves && p.np_switch_value() == Some(NpTab::Lyrics));
        // Up Next and Details always show their view
        p.set_np_tab(NpTab::UpNext);
        p.set_np_tab(NpTab::UpNext);
        assert!(!p.lyrics_hidden && p.np_tab == NpTab::UpNext);
        p.set_np_tab(NpTab::Lyrics);

        // 1v: a song without lyrics: the cover in the middle; 2.11.1: no Get lyrics under the
        // artist while the lyrics half is closed (the Lyrics button opens it, with Get lyrics)
        p.play_list(album.clone(), Some(&first), "Northern Lights");
        run_until(&ctx, &mut p, "playback", |p| p.now.as_ref().is_some_and(|n| n.path == first));
        if p.is_playing() {
            p.toggle_play();
        }
        assert_eq!(p.np_mode(), NpMode::NoLyrics);
        let texts = placed_texts(&ctx, &mut p);
        let cover = p.np_hits.cover.expect("the cover");
        assert!((cover.center().x - (side + 1280.0) / 2.0).abs() < 2.0, "in the middle of the page: {cover:?}");
        assert!(p.np_hits.get_lyrics.is_none() && !texts.iter().any(|t| t.0 == "Get lyrics"), "no Get lyrics under the cover");
        assert!(p.np_hits.lyrics_rect.is_none() && !texts.iter().any(|t| t.0 == "No lyrics for this song."));
        assert!(texts.iter().any(|t| t.0 == "Up Next"), "the switch stays");
        p.toggle_lyrics_wide(); // Lyrics only has no lyrics to fill the page with
        assert_eq!(p.np_mode(), NpMode::NoLyrics);
        p.toggle_lyrics_wide();

        // 1x: Shuffle on a page means "Songs in this list", whatever mode was on
        for mode in ["album", "artist", "genre", "library", "off"] {
            p.state.shuffle = mode.into();
            p.shuffle_list(album.clone(), "Northern Lights");
            assert_eq!(p.state.shuffle, "songs", "after {mode}");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6, 1c: the pill buttons (Play and Shuffle on All Songs and an album page, Select on
    /// Genres, New Playlist… on Playlists) show their icon and text together in the middle
    /// of the button, in English and in Japanese, at the CI runners' 1024 x 768.  Measured
    /// on what the frame draws: the button's background and every shape inside it (the
    /// icon's strokes and the text's glyphs).  `tests/test_buttons_26.py` checks the Tk app.
    #[test]
    fn buttons_26_icon_and_text_centred_in_pill_buttons() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-buttons26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let first = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 1.0);
        song(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", 2, 44_100, 1.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());
        let album = p.lib.track(&first).unwrap().song().album_key();

        /// Every shape a frame drew, flattened: (the shape's visual rectangle, its text if
        /// it is one, whether it is a rectangle).
        fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, Option<String>, bool)>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                egui::Shape::Text(t) => out.push((t.visual_bounding_rect(), Some(t.galley.text().to_string()), false)),
                egui::Shape::Noop => {}
                s => out.push((s.visual_bounding_rect(), None, matches!(s, egui::Shape::Rect(_)))),
            }
        }
        let shapes_at = |p: &mut Player| {
            let mut out = vec![];
            for i in 0..4 {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), ..Default::default() };
                let output = ctx.run_ui(raw, |ui| p.ui(ui));
                if i == 3 {
                    output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
                }
                output.drop_without_applying_deltas();
            }
            out
        };

        for lang in ["English", "日本語"] {
            realhires::i18n::set_thread_language(lang);
            let pages: [(Page, &[&str]); 4] = [
                (Page::AllSongs, &["Play", "Shuffle"]),
                (Page::Album(album.clone()), &["Play", "Shuffle"]),
                (Page::Genres, &["Select"]),
                (Page::Playlists, &["New Playlist…"]),
            ];
            for (page, labels) in pages {
                p.go(page.clone());
                let shapes = shapes_at(&mut p);
                for english in labels {
                    let label = realhires::i18n::tr(english);
                    // the button: the smallest 32-pixel-high rectangle around the text (the
                    // sidebar's New Playlist… has none)
                    let button_of = |text: Rect| {
                        shapes
                            .iter()
                            .filter(|s| s.2 && (s.0.height() - 32.0).abs() < 0.5 && s.0.contains_rect(text))
                            .map(|s| s.0)
                            .min_by(|a, b| a.area().total_cmp(&b.area()))
                    };
                    let (text, button) = shapes
                        .iter()
                        .filter(|s| s.1.as_deref() == Some(label))
                        .find_map(|s| button_of(s.0).map(|b| (s.0, b)))
                        .unwrap_or_else(|| panic!("{lang} {page:?}: no button {label:?}"));
                    // what is seen in it: every shape inside but its background
                    let seen = shapes
                        .iter()
                        .filter(|s| s.0 != button && button.expand(0.5).contains_rect(s.0))
                        .fold(Rect::NOTHING, |r, s| r.union(s.0));
                    assert!(seen.width() >= text.width() + 10.0, "{lang} {page:?} {label:?}: the icon is drawn: {seen:?} {text:?}");
                    let off = seen.center().x - button.center().x;
                    assert!(off.abs() <= 1.0, "{lang} {page:?} {label:?}: icon and text {seen:?} are {off:+.1} px off the centre of {button:?}");
                    assert!((seen.center().y - button.center().y).abs() <= 2.0, "{lang} {page:?} {label:?}: {seen:?} in {button:?}");
                    assert!(seen.left() - button.left() >= 8.0 && button.right() <= 1024.0, "{lang} {page:?} {label:?}: {seen:?} in {button:?}");
                }
            }
        }
        p.on_exit();
        drop(p);
        realhires::i18n::set_thread_language("en");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6, 12: Settings has About, Show Log… and Copy Diagnostic Information under its
    /// group list, on the CI runners' 1024 x 768 screen.  Copy Diagnostic Information puts
    /// the version, the system, FFmpeg, the sound output, the log folder and the last errors
    /// on the clipboard and says "Copied"; Show Log… shows the log's entries, follows what
    /// is written since, filters by level, copies the entries shown, opens the log folder
    /// and closes with Esc; and in Japanese.  `tests/test_applog_26.py` checks the Tk app.
    #[test]
    fn log_26_show_log_and_copy_diagnostic_information() {
        use realhires::applog;
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-log26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let logs = tmp.join("logs");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(applog::LOGS_ENV, &logs);
        applog::use_folder(None);
        applog::error("playback", "/music/a.flac: FFmpeg could not decode this file.\nFFmpeg said:\n[flac] invalid sync code");
        applog::warning("lyrics", "/api/get: the server is busy; trying again in 1.0 s");
        applog::info("vst", "The VST plugin /x.so passed the check: Gain by SU2H1");
        let mut cfg = Settings::default();
        cfg.output_device = "Test Device".into();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);

        /// A frame at 1024 x 768 with these events: every text drawn with its place, and what
        /// it put on the clipboard.
        fn run(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> (Vec<(String, Rect)>, Vec<String>) {
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    _ => {}
                }
            }
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| p.ui(ui));
            let mut texts = vec![];
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
            let copied = out
                .platform_output
                .commands
                .iter()
                .filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None })
                .collect();
            out.drop_without_applying_deltas();
            (texts, copied)
        }
        let settle = |p: &mut Player| (0..4).map(|_| run(&ctx, p, vec![])).last().unwrap().0;
        // a click on the drawn text `label`: what it copied
        let click = |p: &mut Player, label: &str| -> Vec<String> {
            let texts = settle(p);
            let at = texts.iter().rev().find(|(t, _)| t == label).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("no {label:?}"));
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut copied = run(&ctx, p, vec![egui::Event::PointerMoved(at)]).1;
            copied.extend(run(&ctx, p, vec![press(true)]).1);
            copied.extend(run(&ctx, p, vec![press(false)]).1);
            copied.extend(run(&ctx, p, vec![egui::Event::PointerMoved(pos2(1000.0, 760.0))]).1);
            copied
        };

        // Settings: About, Show Log… and Copy Diagnostic Information under the group list (2.9: Check
        // for Updates… is only on the Updates page, as the user asked)
        p.go(Page::Settings);
        settle(&mut p);
        let names: Vec<&str> = p.about_buttons.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["About", "Show Log…", "Copy Diagnostic Information"]);
        let rects: Vec<Rect> = p.about_buttons.iter().map(|(_, r)| *r).collect();
        assert!(rects.windows(2).all(|w| w[0].bottom() <= w[1].top()), "one under the other: {rects:?}");
        assert!(rects.iter().all(|r| r.bottom() <= 768.0 && r.right() <= 1024.0), "on the screen: {rects:?}");
        // Copy Diagnostic Information
        let copied = click(&mut p, "Copy Diagnostic Information");
        assert_eq!(copied.len(), 1, "{copied:?}");
        let text = &copied[0];
        assert!(text.starts_with(&format!("{} {} (Rust version)\nSystem: ", realhires::APP_NAME, realhires::VERSION)), "{text}");
        assert!(text.contains("\nFFmpeg: ") && text.contains("\nSound output: Test Device\n"), "{text}");
        assert!(text.contains(&format!("Log folder: {}", logs.display())), "{text}");
        // (tests running beside this one may write errors of their own into the log meanwhile)
        assert!(text.contains("Last errors (") && text.contains("ERROR   playback: /music/a.flac: FFmpeg could not decode this file.\n    FFmpeg said:\n    [flac] invalid sync code\n"), "{text}");
        assert!(settle(&mut p).iter().any(|(t, _)| t == "Copied"), "it says so for a moment");

        // Show Log…: the entries as the files hold them
        click(&mut p, "Show Log…");
        let w = p.log_win.as_ref().expect("the log window");
        assert_eq!(w.filter(), "Everything");
        let all = applog::read_entries(&logs, 100, |_| true);
        assert!(all.len() >= 3);
        let texts = settle(&mut p);
        let shown = texts.iter().find(|(t, _)| t.contains("ERROR   playback:")).map(|(t, _)| t.clone()).expect("the entries");
        assert!(shown.contains("    FFmpeg said:\n    [flac] invalid sync code\n"), "{shown}");
        assert!(shown.contains("WARNING lyrics: ") && shown.contains("INFO    vst: "), "{shown}");
        assert!(texts.iter().any(|(t, _)| t == "Log"), "the window's title");
        // it follows the log as it grows (either app writes to the same files)
        applog::error("scan", "/music/b.flac could not be analysed: ffmpeg decode failed: one\ntwo");
        std::thread::sleep(crate::logwin::POLL + Duration::from_millis(50));
        let texts = settle(&mut p);
        let shown = texts.iter().find(|(t, _)| t.contains("ERROR   playback:")).map(|(t, _)| t.clone()).unwrap();
        assert!(shown.contains("ERROR   scan: /music/b.flac could not be analysed: ffmpeg decode failed: one\n    two\n"), "{shown}");
        // the level filter
        click(&mut p, "Errors");
        assert_eq!(p.log_win.as_ref().unwrap().filter(), "Errors");
        let texts = settle(&mut p);
        let shown = texts.iter().find(|(t, _)| t.contains("ERROR   playback:")).map(|(t, _)| t.clone()).unwrap();
        assert!(!shown.contains("WARNING") && !shown.contains("INFO") && shown.contains("ERROR   scan:"), "{shown}");
        // Copy: the entries shown, as the log holds them
        let copied = click(&mut p, "Copy");
        let want = applog::entries_text(&applog::shown(&p.log_win.as_ref().unwrap().entries, "Errors"));
        assert_eq!(copied, [want]);
        assert!(settle(&mut p).iter().any(|(t, _)| t == "Copied"));
        // Open Log Folder
        click(&mut p, "Open Log Folder");
        assert_eq!(crate::logwin::OPENED.with(|o| o.borrow().clone()), [logs.to_string_lossy().into_owned()]);
        // Esc closes it
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        run(&ctx, &mut p, vec![esc]);
        assert!(p.log_win.is_none());
        // in Japanese
        realhires::i18n::set_thread_language("日本語");
        p.diag_copied = None; // (the button would still say "Copied")
        p.show_log();
        let texts = settle(&mut p);
        for want in ["ログ", "エラー", "警告", "すべて", "コピー", "ログフォルダを開く", "ログを表示…", "診断情報をコピー"] {
            assert!(texts.iter().any(|(t, _)| t == want), "{want}");
        }
        realhires::i18n::set_thread_language("en");
        applog::stop();
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6, 1z: a song that cannot be played shows one sentence in the LCD (not FFmpeg's
    /// last line), in English and in Japanese; a click on it opens Show Log at its entry,
    /// which holds FFmpeg's whole output, marked and in view; the next song plays after it as
    /// before; a song whose file is gone says so.  At 1024 x 768.
    /// `tests/test_playback_errors_26.py` checks the Tk app.
    #[test]
    fn playback_errors_26_a_sentence_in_the_lcd_opens_its_log_entry() {
        use realhires::{applog, playerror as pe};
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-1z-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let logs = tmp.join("logs");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(applog::LOGS_ENV, &logs);
        applog::use_folder(None);
        // many log entries before it, so the window has to scroll to it
        for i in 0..150 {
            applog::info("app", &format!("an earlier entry {i}"));
        }
        let broken = song(&music, "That Old Album", "That Old Feeling", "Old Band", "Jazz", 1, 44_100, 2.0);
        let next = song(&music, "That Old Album", "Next Song", "Old Band", "Jazz", 2, 44_100, 2.0);
        let gone = song(&music, "That Old Album", "Gone Song", "Old Band", "Jazz", 3, 44_100, 2.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.lib_rx.is_none());
        // the file is damaged after it was indexed: FFmpeg reads no audio from it
        std::fs::write(&broken, b"this is not audio, only text".repeat(200)).unwrap();

        fn run(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    _ => {}
                }
            }
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| p.ui(ui));
            let mut texts = vec![];
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
            out.drop_without_applying_deltas();
            texts
        }
        let wait = |p: &mut Player, what: &str, done: &dyn Fn(&Player) -> bool| {
            let t0 = Instant::now();
            while !done(p) {
                assert!(
                    t0.elapsed() < Duration::from_secs(30),
                    "timed out waiting for {what}: now {:?}, message {:?}",
                    p.now.as_ref().map(|n| (&n.path, n.active)),
                    p.message
                );
                run(&ctx, p, vec![]);
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // the LCD shows the sentence, or its cause alone when the sentence does not fit (cut
        // to the width when even that is too long)
        let shows = |texts: &[(String, Rect)], sentence: &str| {
            let tr = |s: &str| realhires::i18n::tr_text(s).to_string();
            [tr(sentence), tr(pe::cause_of(sentence))].iter().any(|want| {
                texts.iter().any(|(t, _)| t == want || t.strip_suffix('…').is_some_and(|head| head.chars().count() > 6 && want.starts_with(head)))
            })
        };

        p.play_list(vec![broken.clone(), next.clone(), gone.clone()], Some(&broken), "That Old Album");
        wait(&mut p, "the error", &|p| p.message.is_some());
        let sentence = pe::sentence(pe::DAMAGED);
        assert_eq!(p.message.as_ref().unwrap().0, sentence);
        let entry = p.message_entry.clone();
        assert!(!entry.is_empty(), "it was logged");
        let texts = run(&ctx, &mut p, vec![]);
        assert!(shows(&texts, sentence), "{:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>());
        assert!(texts.iter().any(|(t, _)| t == sentence || t == pe::cause(pe::DAMAGED)), "whole, at 1024 x 768");
        assert!(!texts.iter().any(|(t, _)| t.contains("Task finished") || t.contains("pcm_f32le") || t.contains("FFmpeg said")));
        let at = p.lcd_message.expect("the message's place").center();
        assert!(at.x < 1024.0 && at.y < 768.0);
        // its log entry: FFmpeg's whole output
        let logged = applog::read_entries(&logs, 1000, |_| true);
        let i = applog::find_entry(&logged, &entry, "playback").expect("the entry");
        assert!(logged[i].message.starts_with(&format!("{broken}: {sentence}\nFFmpeg said:\n")), "{:?}", logged[i]);
        for i in 0..150 {
            applog::info("app", &format!("a later entry {i}")); // so it is in the middle
        }
        // a click on it: Show Log at that entry, marked and in view
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        run(&ctx, &mut p, vec![egui::Event::PointerMoved(at)]);
        run(&ctx, &mut p, vec![press(true)]);
        run(&ctx, &mut p, vec![press(false)]);
        let w = p.log_win.as_ref().expect("Show Log is open");
        assert_eq!(w.mark, Some((entry.clone(), "playback".to_string())));
        let shown = w.shown();
        let m = w.marked.expect("the entry is among those shown");
        assert_eq!(shown[m].message, logged[i].message);
        for _ in 0..5 {
            run(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(1000.0, 10.0))]);
        }
        let texts = run(&ctx, &mut p, vec![]);
        let list = texts.iter().find(|(t, _)| t.contains("an earlier entry 0")).map(|(_, r)| *r).expect("the entries");
        let marked = p.log_win.as_ref().unwrap().marked_rect.expect("drawn");
        assert!(list.height() > 768.0, "the entries are taller than the screen: {list:?}");
        assert!(marked.top() >= 0.0 && marked.bottom() <= 768.0 && marked.height() > 30.0, "in view: {marked:?}");
        assert!(list.top() < -200.0 && list.bottom() > 968.0, "scrolled to the middle: {list:?}");
        // the next song plays after the 2 s the message is shown, as before
        wait(&mut p, "the next song", &|p| p.now.as_ref().is_some_and(|n| n.path == next) && p.message.is_none());
        p.log_win = None;

        // a file that is gone, in Japanese
        realhires::i18n::set_thread_language("日本語");
        std::fs::remove_file(&gone).unwrap();
        p.play_list(vec![gone.clone(), next.clone()], Some(&gone), "That Old Album");
        wait(&mut p, "the missing file's error", &|p| p.message.is_some());
        assert_eq!(p.message.as_ref().unwrap().0, pe::sentence(pe::MISSING));
        let texts = run(&ctx, &mut p, vec![]);
        let ja = realhires::i18n::tr_text(pe::sentence(pe::MISSING)).to_string();
        assert!(ja.starts_with("この曲を再生できませんでした"), "{ja}");
        assert!(shows(&texts, pe::sentence(pe::MISSING)), "{:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>());
        assert!(texts.iter().any(|(t, _)| t == "ファイルが見つかりません。" || t == &ja), "the cause, in Japanese");
        realhires::i18n::set_thread_language("en");
        applog::stop();
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6, 1w: on Now Playing, in every layout, the pointer is hidden once it has rested for
    /// 3 seconds over the window (with a repaint asked for at that mark), and a movement, a
    /// key, a scroll or a click shows it again at once, a link with its hand.  It is never
    /// hidden on another page, while a menu, a window or a tooltip is open, while a button is
    /// held, or with the pointer outside the window.  The frames carry their own time.
    /// `tests/test_pointer_26.py` checks the Tk app.
    #[test]
    fn pointer_26_hidden_on_now_playing_when_the_mouse_rests() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-pointer26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var(realhires::jacket::NO_ANIMATION_ENV, "1");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let first = song(&music, "Northern Lights", "First Light", "Aurora Fields", "Ambient", 1, 44_100, 20.0);
        let glacier = song(&music, "Northern Lights", "Glacier Song", "Aurora Fields", "Ambient", 2, 44_100, 20.0);
        let midnight = song(&music, "Northern Lights", "Midnight Sun", "Aurora Fields", "Ambient", 3, 44_100, 20.0);
        std::fs::write(realhires::lyrics::sidecar(&glacier, ".lrc"), "[00:01.00]Line one\n[00:03.00]Line two\n").unwrap();
        std::fs::write(realhires::lyrics::sidecar(&midnight, ".lrc"), "[au: instrumental]\n").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        // no background work that asks for repaints of its own while the repaints are measured
        // (on a slow Windows runner the mood analysis or the library data file finished within
        // a measured frame, which then asked for one at once)
        cfg.analyse_moods = false;
        cfg.library_data = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.lib_rx.is_none());
        let album = vec![first.clone(), glacier.clone(), midnight.clone()];
        let play = |p: &mut Player, path: &str| {
            p.play_list(album.clone(), Some(path), "Northern Lights");
            run_until(&ctx, p, "playback", |p| p.now.as_ref().is_some_and(|n| n.path == path) && p.engine.position().is_some());
            if p.is_playing() {
                p.toggle_play();
            }
        };
        const NONE: egui::CursorIcon = egui::CursorIcon::None;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0));
        let mut t = 0.0f64;
        // one frame `dt` seconds after the last, with these events: the cursor it shows and
        // the repaint it asks for
        let mut step = |p: &mut Player, dt: f64, events: Vec<egui::Event>| {
            t = t.max(ctx.input(|i| i.time)) + dt;
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| p.ui(ui));
            let cursor = out.platform_output.cursor_icon;
            let repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
            out.drop_without_applying_deltas();
            (cursor, repaint)
        };
        let moved = |at: egui::Pos2| vec![egui::Event::PointerMoved(at)];
        // not before the 3-second mark, at it
        macro_rules! hides {
            ($what:expr) => {{
                let (c, repaint) = step(&mut p, 2.9, vec![]);
                assert!(c != NONE && !p.pointer.hidden, "{}: not before 3 s", $what);
                assert!(repaint <= Duration::from_millis(101), "{}: a repaint at the 3-second mark, not {repaint:?}", $what);
                let (c, _) = step(&mut p, 0.15, vec![]);
                assert!(c == NONE && p.pointer.hidden, "{}: hidden at 3 s", $what);
            }};
        }

        p.lyrics_button(); // Now Playing with the lyrics
        play(&mut p, &glacier);
        assert_eq!((p.page.clone(), p.np_mode()), (Page::NowPlaying, NpMode::Halves));
        step(&mut p, 0.1, vec![]);
        // the album's covers asked for by Now Playing have come (their arrival asks for a repaint)
        let t0 = Instant::now();
        while p.covers.busy() {
            assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the covers");
            step(&mut p, 0.0, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
        let cover = p.np_hits.cover.expect("the cover").center();
        let (c, _) = step(&mut p, 0.1, moved(cover));
        assert_eq!(c, egui::CursorIcon::PointingHand, "the cover is a link");
        step(&mut p, 0.1, vec![]); // (the frame after a movement is asked for at once)
        let (c, repaint) = step(&mut p, 0.9, vec![]);
        assert!(c != NONE && repaint > Duration::from_millis(1900) && repaint <= Duration::from_millis(2001), "a repaint asked for at the 3-second mark: {repaint:?}");
        step(&mut p, 0.1, moved(cover + vec2(1.0, 0.0)));
        hides!("the two halves, on the cover");
        assert_eq!(step(&mut p, 5.0, vec![]).0, NONE, "every frame while the mouse rests");
        let (c, _) = step(&mut p, 0.1, moved(cover + vec2(2.0, 0.0)));
        assert!(c == egui::CursorIcon::PointingHand && !p.pointer.hidden, "a movement shows it at once, with the link's hand");

        // a key, a scroll and a click show it at once; never while a button is held
        hides!("before a key");
        let key = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        assert!(step(&mut p, 0.1, vec![key]).0 != NONE && !p.pointer.hidden, "a key");
        hides!("before a scroll");
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, -1.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() };
        assert!(step(&mut p, 0.1, vec![wheel]).0 != NONE && !p.pointer.hidden, "a scroll");
        let spot = pos2(5.0, 835.0); // the sidebar's empty corner
        let press = |down| egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed: down, modifiers: Default::default() };
        step(&mut p, 0.1, moved(spot));
        hides!("before a click");
        assert!(step(&mut p, 0.1, vec![press(true)]).0 != NONE && !p.pointer.hidden, "a press");
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "never while a button is held");
        assert!(step(&mut p, 0.1, vec![press(false)]).0 != NONE);
        hides!("after the release");

        // every layout of Now Playing
        let mut x = 0.0;
        macro_rules! in_layout {
            ($what:expr, $mode:expr) => {{
                assert_eq!(p.np_mode(), $mode, "{}", $what);
                x += 3.0;
                assert!(step(&mut p, 0.1, moved(cover + vec2(x, 0.0))).0 != NONE, "{}: shown after a move", $what);
                hides!($what);
                assert!(step(&mut p, 0.1, moved(cover + vec2(x, 1.0))).0 != NONE, "{}: a movement shows it", $what);
            }};
        }
        in_layout!("the two halves", NpMode::Halves);
        p.toggle_lyrics_wide();
        in_layout!("Lyrics only", NpMode::Wide);
        p.toggle_lyrics_wide();
        p.lyrics_button(); // Lyrics again: the lyrics hidden, the cover centred
        in_layout!("the lyrics hidden", NpMode::Centred);
        p.lyrics_button();
        p.set_np_tab(NpTab::UpNext);
        in_layout!("Up Next", NpMode::Halves);
        p.set_np_tab(NpTab::Details);
        in_layout!("Details", NpMode::Halves);
        p.set_np_tab(NpTab::Lyrics);
        play(&mut p, &midnight);
        in_layout!("an instrumental song", NpMode::Instrumental);
        play(&mut p, &first);
        in_layout!("a song without lyrics", NpMode::NoLyrics);
        play(&mut p, &glacier);
        step(&mut p, 0.1, moved(cover));

        // never on another page: leaving Now Playing shows it at once
        hides!("before leaving");
        p.go(Page::AllSongs);
        assert!(step(&mut p, 0.1, vec![]).0 != NONE && !p.pointer.hidden, "another page shows it");
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "never on another page");
        p.go(Page::NowPlaying);
        step(&mut p, 0.1, moved(cover));

        // never with the pointer outside the window
        assert!(step(&mut p, 0.1, vec![egui::Event::PointerGone]).0 != NONE);
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "not over the window");
        step(&mut p, 0.1, moved(cover));
        hides!("back over the window");

        // never while a menu is open (the cover's)
        right_click(&ctx, &mut p, cover);
        assert!(egui::Popup::is_any_open(&ctx), "the cover's menu");
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "never while a menu is open");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        step(&mut p, 0.1, vec![esc]);
        step(&mut p, 0.1, moved(cover + vec2(1.0, 1.0)));
        assert!(!egui::Popup::is_any_open(&ctx), "the menu closed");
        hides!("after the menu");

        // never while a window is open; one opening shows it
        step(&mut p, 0.1, moved(cover));
        p.open_info();
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "never while Playback info is open");
        p.info = None;
        hides!("after Playback info");
        p.eq_open = true;
        assert!(step(&mut p, 0.1, vec![]).0 != NONE && !p.pointer.hidden, "the Equalizer opening shows it");
        p.eq_open = false;
        step(&mut p, 0.1, vec![]);

        // never while a tooltip is open (A+'s)
        assert_eq!(p.np_mode(), NpMode::Halves);
        let bigger = p.np_hits.size_buttons[1].center();
        step(&mut p, 0.1, moved(bigger));
        for _ in 0..12 {
            step(&mut p, 0.1, vec![]);
        }
        let tooltip = || ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Tooltip));
        assert!(tooltip(), "A+'s tooltip");
        assert!(step(&mut p, 10.0, vec![]).0 != NONE && !p.pointer.hidden, "never while a tooltip is open");
        step(&mut p, 0.1, moved(cover));
        step(&mut p, 0.1, moved(cover + vec2(1.0, 1.0)));
        assert!(!tooltip(), "the tooltip closed");
        hides!("the tooltip closed");

        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame_with(ctx, p, vec![button(true)]);
        frame_with(ctx, p, vec![button(false)]);
        frame_with(ctx, p, vec![egui::Event::PointerMoved(pos2(5.0, 835.0))]);
    }

    /// A click that leaves the pointer where it is and draws no frame after the release,
    /// so a window it opens can be given a test client before it searches.
    fn click_only(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame_with(ctx, p, vec![e]);
        }
    }

    /// A right click (press, then the release in a later frame), which opens a context menu.
    fn right_click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() };
            frame_with(ctx, p, vec![e]);
        }
    }

    /// Every text the last of a few frames drew and where, in drawing order (menus and
    /// windows come after the page).
    fn placed_texts(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        for _ in 0..3 {
            frame(ctx, p);
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    /// Where the last text `text` was drawn (a menu's item comes after the page's own).
    fn last_text(texts: &[(String, Rect)], text: &str) -> egui::Pos2 {
        let names: Vec<&str> = texts.iter().map(|(t, _)| t.as_str()).collect();
        texts.iter().rev().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?} in {names:?}")).1.center()
    }

    /// The texts of `after` that `before` did not have: what a menu opened in between shows.
    fn new_texts(before: &[(String, Rect)], after: &[(String, Rect)]) -> Vec<String> {
        let mut rest: Vec<&str> = before.iter().map(|(t, _)| t.as_str()).collect();
        let mut out = vec![];
        for (t, r) in after {
            // the moods' background analysis (2.4) changes the sidebar's status at any frame
            if t.starts_with("Analysing moods") || t.starts_with("ムードを解析中") {
                continue;
            }
            // since 2.30 the sidebar's list ends above its measured foot, so its last entries
            // come and go as background jobs show or leave their lines there
            if r.right() <= realhires::layout::SIDEBAR_WIDTH as f32 {
                continue;
            }
            match rest.iter().position(|b| b == t) {
                Some(i) => {
                    rest.remove(i);
                }
                None => out.push(t.clone()),
            }
        }
        out
    }

    /// Right-click an album card (found by its title) and open its menu; the menu's items
    /// and the texts drawn with it open.
    fn album_card_menu(ctx: &egui::Context, p: &mut Player, title: &str) -> (Vec<String>, Vec<(String, Rect)>) {
        p.go(Page::Albums);
        let before = placed_texts(ctx, p);
        let names: Vec<&str> = before.iter().map(|(t, _)| t.as_str()).collect();
        // the lowest of the texts: the playback bar above may show the album's name too
        let card = before
            .iter()
            .filter(|(t, _)| t == title)
            .map(|(_, r)| *r)
            .max_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("no card {title:?} in {names:?}"));
        // on the cover, above the title
        let at = pos2(card.left() + 60.0, card.top() - 80.0);
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        let before = placed_texts(ctx, p);
        right_click(ctx, p, at);
        let after = placed_texts(ctx, p);
        (new_texts(&before, &after), after)
    }

    /// The mouse wheel over `at` (a negative `dy` moves the content up: scrolls down).
    fn wheel(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, dy: f32) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        frame_with(
            ctx,
            p,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            }],
        );
        for _ in 0..30 {
            frame_with(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn link_at(links: &[(Rect, crate::pages::Link)], want: &crate::pages::Link) -> egui::Pos2 {
        links.iter().find(|(_, l)| l == want).unwrap_or_else(|| panic!("no link {want:?} in {links:?}")).0.center()
    }

    /// One song on a fake LRCLIB: /api/get answers "Midnight Sun" with synced lyrics.
    fn fake_lrclib() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut req = vec![];
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
                let (status, body) = if line.starts_with("GET /api/get?") && line.contains("track_name=Midnight") {
                    (
                        "200 OK",
                        r#"{"id": 7, "trackName": "Midnight Sun", "artistName": "Aurora Fields", "albumName": "Northern Lights", "duration": 20.0, "instrumental": false, "plainLyrics": "Midnight sun\nOver the bay", "syncedLyrics": "[00:00.50] Midnight sun\n[00:03.00] Over the bay"}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"message": "Failed to find specified track"}"#)
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    /// Now Playing's 2.3 requests (docs/player-spec.md, "2.3"): the back link at the top left
    /// naming the page it returns to (5), Lyrics only and Esc (10), an instrumental song's
    /// cover in the centre (4), swiping the cover to the album's songs (11) and Details in the
    /// centre (14).
    #[test]
    fn now_playing_back_wide_instrumental_swipe_and_details() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-np23-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        // 2.5: the cover turns over to the album's songs; here the turn takes no time
        // (`jacket::tests` has the turn itself)
        std::env::set_var(realhires::jacket::NO_ANIMATION_ENV, "1");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let first = song(&music, "Northern Lights", "First Light", "Aurora Fields", "Ambient", 1, 44_100, 20.0);
        let glacier = song(&music, "Northern Lights", "Glacier Song", "Aurora Fields", "Ambient", 2, 44_100, 20.0);
        let sun = song(&music, "Northern Lights", "Midnight Sun", "Aurora Fields", "Ambient", 3, 44_100, 20.0);
        let drift = song(&music, "Northern Lights", "Polar Drift", "Aurora Fields", "Ambient", 4, 44_100, 20.0);
        let taxi = song(&music, "City Rain", "Taxi Lights", "The Paper Boats", "Indie Pop", 1, 44_100, 20.0);
        let lines: Vec<String> = (0..12).map(|i| format!("[00:{:02}.00]Line number {i}", 1 + i)).collect();
        std::fs::write(realhires::lyrics::sidecar(&glacier, ".lrc"), lines.join("\n") + "\n").unwrap();
        // LRCGET's mark for an instrumental song
        std::fs::write(realhires::lyrics::sidecar(&sun, ".lrc"), "[au: instrumental]\n").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 5 && p.lib_rx.is_none());
        let album_songs = vec![first.clone(), glacier.clone(), sun.clone(), drift.clone()];
        let play = |ctx: &egui::Context, p: &mut Player, list: Vec<String>, at: &str, name: &str| {
            p.play_list(list, Some(at), name);
            run_until(ctx, p, "playback", |p| p.engine.position().is_some());
            if p.is_playing() {
                p.toggle_play(); // paused: the songs must not end during the checks
            }
            for _ in 0..3 {
                frame(ctx, p);
            }
        };
        let press = |ctx: &egui::Context, p: &mut Player, at: egui::Pos2, pressed: bool| {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame_with(ctx, p, vec![e]);
        };
        // a press, a move in two steps, and the release
        let drag = |ctx: &egui::Context, p: &mut Player, from: egui::Pos2, dx: f32| {
            frame_with(ctx, p, vec![egui::Event::PointerMoved(from)]);
            press(ctx, p, from, true);
            frame_with(ctx, p, vec![egui::Event::PointerMoved(from + vec2(dx / 2.0, 2.0))]);
            frame_with(ctx, p, vec![egui::Event::PointerMoved(from + vec2(dx, 3.0))]);
            press(ctx, p, from + vec2(dx, 3.0), false);
            for _ in 0..2 {
                frame(ctx, p);
            }
        };
        let sideways = |ctx: &egui::Context, p: &mut Player, at: egui::Pos2, dx: f32| {
            frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
            let e = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(dx, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            };
            frame_with(ctx, p, vec![e]);
            for _ in 0..20 {
                frame_with(ctx, p, vec![]);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // every text the last frame drew, with its rectangle and font
        fn fonts(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect, egui::FontId)> {
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect, egui::FontId)>) {
                match shape {
                    egui::Shape::Text(t) => {
                        let font = t.galley.job.sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default();
                        out.push((t.galley.text().to_string(), t.visual_bounding_rect(), font));
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for _ in 0..2 {
                frame(ctx, p);
            }
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))), ..Default::default() };
            let output = ctx.run_ui(input, |ui| p.ui(ui));
            let mut out = vec![];
            output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
            output.drop_without_applying_deltas();
            out
        }

        // 5. the back link names the page Now Playing returns to, and goes there
        p.go(Page::AllSongs);
        play(&ctx, &mut p, album_songs.clone(), &glacier, "Northern Lights");
        p.cover_clicked();
        frame(&ctx, &mut p);
        assert_eq!(p.page, Page::NowPlaying);
        let (back, label) = p.np_hits.back_page.clone().expect("the back link");
        assert_eq!(label, "All Songs");
        assert!(back.left() < 260.0 && back.top() < 110.0, "at the top left: {back:?}");
        click(&ctx, &mut p, back.center());
        assert_eq!(p.page, Page::AllSongs);
        assert_eq!(p.forward.last(), Some(&Page::NowPlaying));
        p.go_forward();
        let city = p.lib.album_of(&taxi).unwrap().key.clone();
        p.go(Page::Album(city));
        p.lyrics_button();
        frame(&ctx, &mut p);
        assert_eq!(p.np_hits.back_page.as_ref().map(|b| b.1.as_str()), Some("City Rain"));
        // a search page comes back with its results
        p.search = "glacier".into();
        p.search_due = Some(Instant::now());
        frame(&ctx, &mut p);
        assert_eq!(p.page, Page::Search);
        p.cover_clicked();
        frame(&ctx, &mut p);
        let (back, label) = p.np_hits.back_page.clone().expect("the back link");
        assert_eq!(label, "Search");
        click(&ctx, &mut p, back.center());
        assert_eq!((p.page.clone(), p.search_query.as_str()), (Page::Search, "glacier"));
        p.cover_clicked();
        p.back.clear();
        frame(&ctx, &mut p);
        assert!(p.np_hits.back_page.is_none(), "no page to go back to: no link");

        // 10. Lyrics only: no cover, the lyrics fill the page, centred and 4 px larger; Esc
        assert_eq!(p.np_mode(), NpMode::Halves);
        let half = p.np_hits.lyrics_rect.expect("the lyrics");
        assert!(half.left() > 700.0, "{half:?}");
        let wide = p.np_hits.wide_button.expect("the Lyrics only button");
        click(&ctx, &mut p, wide.center());
        assert!(p.lyrics_wide && p.np_mode() == NpMode::Wide);
        let texts = fonts(&ctx, &mut p);
        assert!(p.np_hits.cover.is_none() && p.np_hits.dots.is_empty(), "no cover");
        let lrect = p.np_hits.lyrics_rect.expect("the lyrics");
        assert!(lrect.left() < 300.0 && lrect.width() > 900.0, "the lyrics use the whole page: {lrect:?}");
        let line = texts.iter().find(|t| t.0 == "Line number 0").expect("a lyrics line");
        assert_eq!(line.2.size, (p.state.lyrics_size + crate::pages::LYRICS_WIDE_EXTRA) as f32);
        assert!((line.1.center().x - lrect.center().x).abs() < 12.0, "centred: {:?} in {lrect:?}", line.1);
        assert!(texts.iter().any(|t| t.0 == "Up Next"), "the switch stays");
        p.set_np_tab(NpTab::UpNext); // Up Next keeps the two halves
        frame(&ctx, &mut p);
        assert!(p.np_mode() == NpMode::Halves && p.np_hits.cover.is_some());
        p.set_np_tab(NpTab::Lyrics);
        frame(&ctx, &mut p);
        assert_eq!(p.np_mode(), NpMode::Wide);
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame_with(&ctx, &mut p, vec![esc]);
        frame(&ctx, &mut p);
        assert!(!p.lyrics_wide && p.np_mode() == NpMode::Halves && p.np_hits.cover.is_some(), "Esc brings the cover back");
        let line = fonts(&ctx, &mut p).into_iter().find(|t| t.0 == "Line number 0").expect("a lyrics line");
        assert_eq!(line.2.size, p.state.lyrics_size as f32);
        p.toggle_lyrics_wide();
        p.toggle_lyrics_wide(); // pressed again: the cover is back
        assert_eq!(p.np_mode(), NpMode::Halves);

        // 4. an instrumental song: the cover in the centre with "Instrumental", the switch above
        play(&ctx, &mut p, album_songs.clone(), &sun, "Northern Lights");
        assert_eq!(p.np_mode(), NpMode::Instrumental);
        let texts = fonts(&ctx, &mut p);
        assert!(p.np_hits.instrumental.is_some() && texts.iter().any(|t| t.0 == "Instrumental"));
        assert!(texts.iter().any(|t| t.0 == "Up Next"), "the switch stays");
        assert!(p.np_hits.lyrics_rect.is_none() && p.np_hits.get_lyrics.is_none() && p.np_hits.wide_button.is_none());
        let cover = p.np_hits.cover.expect("the cover");
        let side = p.layout_ui.sidebar_rect.expect("the sidebar").right(); // (2.5: the layout's width, 220 by default)
        assert!((cover.center().x - (side + 1280.0) / 2.0).abs() < 2.0, "in the middle of the page: {cover:?}");
        p.toggle_lyrics_wide(); // Lyrics only does not apply to an instrumental song
        assert_eq!(p.np_mode(), NpMode::Instrumental);
        p.toggle_lyrics_wide();
        p.set_np_tab(NpTab::Details); // Details keeps the two halves
        frame(&ctx, &mut p);
        assert!(p.np_mode() == NpMode::Halves && p.np_hits.cover.unwrap().center().x < 640.0);
        p.set_np_tab(NpTab::Lyrics);

        // 11. a sideways drag turns the cover to the album's songs; a click is still a click
        // (2.5: it opens the album, and the Cover window is Cover… of the cover's right-click menu)
        play(&ctx, &mut p, album_songs.clone(), &glacier, "Northern Lights");
        let cover = p.np_hits.cover.expect("the cover");
        click(&ctx, &mut p, cover.center());
        assert!(matches!(p.page, Page::Album(_)) && p.cover_win.is_none(), "a click opens the album: {:?}", p.page);
        p.go(Page::NowPlaying);
        frame(&ctx, &mut p);
        let before = placed_texts(&ctx, &mut p);
        right_click(&ctx, &mut p, cover.center());
        let after = placed_texts(&ctx, &mut p);
        assert_eq!(new_texts(&before, &after), ["Cover…", "Change Cover…", "Search Cover Online", "Go to Album"]);
        click_only(&ctx, &mut p, last_text(&after, "Cover…"));
        assert!(p.cover_win.is_some(), "Cover… opens the Cover window");
        p.cover_win = None;
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 835.0))]);
        for _ in 0..30 {
            frame(&ctx, &mut p); // (a pause, or egui counts the next press with these clicks)
        }
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(cover.center())]);
        press(&ctx, &mut p, cover.center(), true);
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(cover.center() - vec2(30.0, 0.0))]);
        assert!(!p.np_songs, "30 px is not a swipe yet");
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(cover.center() - vec2(90.0, -3.0))]);
        press(&ctx, &mut p, cover.center() - vec2(90.0, -3.0), false);
        frame(&ctx, &mut p);
        assert!(p.np_songs, "the swipe turned the left half");
        assert!(p.cover_win.is_none(), "a drag is not a click");
        let texts = fonts(&ctx, &mut p);
        let rows = p.np_hits.album_songs.clone();
        assert_eq!(rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>(), album_songs);
        assert_eq!(rows.iter().map(|r| r.2).collect::<Vec<_>>(), vec![false, true, false, false]);
        let shown = |title: &str| texts.iter().find(|t| t.0 == title && t.1.center().x < 752.0).cloned().unwrap_or_else(|| panic!("{title} is not listed"));
        assert_eq!(shown("Glacier Song").2.family, look::title(13.0).family, "the song playing in bold");
        assert_eq!(shown("Polar Drift").2.family, look::text(13.0).family);
        assert_eq!(p.np_hits.dots.len(), 2);
        // a double-click plays a song with the album as the list (after a pause, or egui counts
        // it with the click on the cover as a triple click)
        for _ in 0..30 {
            frame(&ctx, &mut p);
        }
        let row = rows[3].0.center();
        frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(row)]);
        for pressed in [true, false, true, false] {
            press(&ctx, &mut p, row, pressed);
        }
        run_until(&ctx, &mut p, "Polar Drift", |p| p.now.as_ref().is_some_and(|n| n.path == drift));
        assert_eq!(p.queue_name, "Northern Lights");
        if p.is_playing() {
            p.toggle_play();
        }
        frame(&ctx, &mut p);
        assert_eq!(p.np_hits.album_songs.iter().filter(|r| r.2).map(|r| r.1.clone()).collect::<Vec<_>>(), vec![drift.clone()]);
        // it follows the song: another album's songs
        play(&ctx, &mut p, vec![taxi.clone()], &taxi, "City Rain");
        assert_eq!(p.np_hits.album_songs.iter().map(|r| r.1.clone()).collect::<Vec<_>>(), vec![taxi.clone()]);
        // the dots switch, and a drag either way turns the half again
        let dot = p.np_hits.dots[0].center();
        click(&ctx, &mut p, dot);
        assert!(!p.np_songs && p.np_hits.album_songs.is_empty());
        let cover = p.np_hits.cover.expect("the cover");
        drag(&ctx, &mut p, cover.center(), 80.0);
        assert!(p.np_songs);
        drag(&ctx, &mut p, cover.center(), 80.0);
        assert!(!p.np_songs);
        // a sideways scroll: the content moving left shows the songs, to the right the cover
        sideways(&ctx, &mut p, cover.center(), -120.0);
        assert!(p.np_songs);
        sideways(&ctx, &mut p, cover.center(), 120.0);
        assert!(!p.np_songs);
        assert!(p.cover_win.is_none());

        // 14. Details: one block in the middle of the right half
        play(&ctx, &mut p, album_songs.clone(), &glacier, "Northern Lights");
        p.set_np_tab(NpTab::Details);
        for _ in 0..4 {
            frame(&ctx, &mut p);
        }
        let block = p.np_hits.details_block.expect("the Details block");
        let view = p.np_hits.details_view.expect("the Details view");
        assert!(block.width() > 100.0 && block.height() > 100.0, "{block:?}");
        assert!((block.center().x - view.center().x).abs() < 14.0, "centred across: {block:?} in {view:?}");
        assert!((block.center().y - view.center().y).abs() < 14.0, "centred down: {block:?} in {view:?}");
        assert!(view.contains_rect(block), "a long path wraps within it");
        std::env::remove_var(realhires::jacket::NO_ANIMATION_ENV);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Now Playing (2.1): the label above the lyrics, A− / A+ saved in player.json, "Back to
    /// the current line" while the current line is scrolled away, the switch Lyrics | Up Next
    /// | Details, one link per artist (also in the LCD and Details), the cover's hook, and Get
    /// lyrics, which downloads at once (the user's "Get lyrics button doesn't work": it opened
    /// the lyrics window, which waited for its own Download lyrics button).
    #[test]
    fn now_playing_switch_links_lyrics_size_and_get_lyrics() {
        use crate::pages::Link;
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-np-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
        let glacier = song(&music, "Northern Lights", "Glacier Song", "Aurora Fields", "Ambient", 1, 44_100, 20.0);
        let sun = song(&music, "Northern Lights", "Midnight Sun", "Aurora Fields", "Ambient", 2, 44_100, 20.0);
        let kettle = song(&music, "Small Hours", "Blue Kettle", "June Harbor", "Jazz", 1, 44_100, 1.0);
        // a duet with a comment tag
        let duet_dir = music.join("Duets");
        std::fs::create_dir_all(&duet_dir).unwrap();
        let duet = realhires::paths::abspath(&duet_dir.join("01 Together.flac").to_string_lossy());
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=500:sample_rate=44100:duration=2", "-metadata", "title=Together",
                 "-metadata", "artist=June Harbor, Aurora Fields", "-metadata", "album=Duets", "-metadata",
                 "comment=Recorded live", &duet]);
        let lines: Vec<String> = (0..40).map(|i| format!("[00:{:02}.{:02}]Line number {i}", i / 2, (i % 2) * 50)).collect();
        std::fs::write(realhires::lyrics::sidecar(&glacier, ".lrc"), lines.join("\n") + "\n").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.lyrics_server = fake_lrclib();
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && p.lib_rx.is_none());
        p.play_list(vec![glacier.clone(), sun.clone()], Some(&glacier), "Northern Lights");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().unwrap_or(0.0) > 0.3);
        p.toggle_play(); // paused, so the current line stays
        p.lyrics_button();
        for _ in 0..3 {
            frame(&ctx, &mut p);
        }
        assert_eq!((p.page.clone(), p.np_tab), (Page::NowPlaying, NpTab::Lyrics));
        // the cover with the title and "Artist — Album": one block in the middle of the left half
        let cover = p.np_hits.cover.expect("the cover");
        let links = p.np_hits.links.clone();
        let line = links.iter().map(|(r, _)| r.center().x).fold(0.0, f32::max);
        assert!(cover.center().x < 640.0 && cover.left() < line && line < cover.right(), "{cover:?} {links:?}");
        // A− / A+: 26 px by default, 2 px a step, saved at once
        assert_eq!(p.state.lyrics_size, 26);
        let sizes = p.np_hits.size_buttons.clone();
        click(&ctx, &mut p, sizes[1].center());
        assert_eq!((p.state.lyrics_size, playerstate::load(None).lyrics_size), (28, 28));
        click(&ctx, &mut p, sizes[0].center());
        assert_eq!((p.state.lyrics_size, playerstate::load(None).lyrics_size), (26, 26));
        // scrolled away from the current line: following stops and the Back button shows
        let lyrics_at = pos2(1000.0, 600.0);
        wheel(&ctx, &mut p, lyrics_at, -3000.0);
        assert!(p.lyrics_away, "scrolled away");
        let back = p.np_hits.back.expect("the Back to the current line button");
        for _ in 0..5 {
            frame(&ctx, &mut p);
        }
        assert!(p.lyrics_away && p.np_hits.back.is_some(), "no automatic scrolling while it shows");
        click(&ctx, &mut p, back.center());
        for _ in 0..5 {
            frame(&ctx, &mut p);
        }
        assert!(!p.lyrics_away && p.np_hits.back.is_none());
        wheel(&ctx, &mut p, lyrics_at, -3000.0);
        assert!(p.lyrics_away);
        wheel(&ctx, &mut p, lyrics_at, 3000.0); // scrolled back into view: the button goes
        assert!(!p.lyrics_away && p.np_hits.back.is_none());
        // the switch: Up Next lists the rest of the album, Details describes the song
        p.set_np_tab(NpTab::UpNext);
        frame(&ctx, &mut p);
        assert_eq!(p.np_hits.up_next, vec![sun.clone()]);
        p.set_np_tab(NpTab::Details);
        frame(&ctx, &mut p);
        for needed in ["Title: Glacier Song", "Artist: Aurora Fields", "Track: 1 of 2", "Format: FLAC · 16-bit/44.1 kHz", "Quality check: Not checked yet"] {
            assert!(p.np_hits.details.iter().any(|l| l.starts_with(needed)), "{needed}: {:?}", p.np_hits.details);
        }
        p.lyrics_button(); // the Lyrics button chooses Lyrics again
        assert!(p.np_tab == NpTab::Lyrics && !p.lyrics_hidden);
        frame(&ctx, &mut p);
        // the album name opens the album, the artist the artist, and (2.5) the cover the album too
        let links = p.np_hits.links.clone();
        click(&ctx, &mut p, link_at(&links, &Link::Album));
        assert!(matches!(p.page, Page::Album(_)), "{:?}", p.page);
        p.go(Page::NowPlaying);
        frame(&ctx, &mut p);
        click(&ctx, &mut p, link_at(&links, &Link::Artist("Aurora Fields".into())));
        assert_eq!(p.page, Page::Group("artists", "Aurora Fields".into()));
        p.go(Page::NowPlaying);
        frame(&ctx, &mut p);
        click(&ctx, &mut p, cover.center());
        assert!(matches!(p.page, Page::Album(_)) && p.cover_win.is_none(), "the Now Playing cover opens the album: {:?}", p.page);
        p.go(Page::NowPlaying);
        frame(&ctx, &mut p);
        p.open_cover_window(&glacier); // (Cover… of the cover's right-click menu, 2.5)
        assert!(p.cover_win.is_some());
        p.cover_win = None;
        frame(&ctx, &mut p);
        // the LCD: the title and the album name open the album, the artist the artist
        let lcd = p.lcd_links.clone();
        assert_eq!(lcd.iter().filter(|(_, l)| *l == Link::Album).count(), 2, "{lcd:?}");
        click(&ctx, &mut p, lcd[0].0.center());
        assert!(matches!(p.page, Page::Album(_)));
        click(&ctx, &mut p, link_at(&lcd, &Link::Artist("Aurora Fields".into())));
        assert_eq!(p.page, Page::Group("artists", "Aurora Fields".into()));

        // several artists in one field: each its own link, on Now Playing, in the LCD and in Details
        p.play_list(vec![duet.clone()], Some(&duet), "Duets");
        p.toggle_play();
        p.go(Page::NowPlaying);
        for _ in 0..3 {
            frame(&ctx, &mut p);
        }
        let artists: Vec<Link> = p.np_hits.links.iter().map(|(_, l)| l.clone()).filter(|l| *l != Link::Album).collect();
        assert_eq!(artists, vec![Link::Artist("June Harbor".into()), Link::Artist("Aurora Fields".into())]);
        let links = p.np_hits.links.clone();
        click(&ctx, &mut p, link_at(&links, &Link::Artist("June Harbor".into())));
        assert_eq!(p.page, Page::Group("artists", "June Harbor".into()));
        assert!(p.lcd_links.iter().any(|(_, l)| *l == Link::Artist("Aurora Fields".into())), "{:?}", p.lcd_links);
        p.go(Page::NowPlaying);
        p.set_np_tab(NpTab::Details);
        run_until(&ctx, &mut p, "the comment tag", |p| p.np_hits.details.iter().any(|l| l == "Comment: Recorded live"));
        assert!(p.np_hits.details.iter().any(|l| l == "Artist: June Harbor, Aurora Fields"), "{:?}", p.np_hits.details);
        for _ in 0..3 {
            frame(&ctx, &mut p); // the grid settles its column widths
        }
        let names: Vec<String> = p.np_hits.detail_links.iter().map(|(_, n)| n.clone()).collect();
        assert_eq!(names, vec!["June Harbor".to_string(), "Aurora Fields".to_string()]);
        let second = p.np_hits.detail_links[1].0.center();
        click(&ctx, &mut p, second);
        assert_eq!(p.page, Page::Group("artists", "Aurora Fields".into()));

        // Get lyrics: the download starts at once, and Now Playing shows the lyrics, staying
        p.play_list(vec![sun.clone()], Some(&sun), "Northern Lights");
        p.toggle_play();
        p.lyrics_button();
        for _ in 0..3 {
            frame(&ctx, &mut p);
        }
        assert!(p.lyrics_of_now().is_none());
        let get = p.np_hits.get_lyrics.expect("the Get lyrics button");
        click(&ctx, &mut p, get.center());
        assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running), "the download started at once");
        run_until(&ctx, &mut p, "the lyrics", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running));
        assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().status, "1 with synced lyrics.");
        frame(&ctx, &mut p);
        assert_eq!(p.page, Page::NowPlaying);
        match p.lyrics_of_now() {
            Some(ShownLyrics::Synced(lines)) => assert_eq!(lines[0].1, "Midnight sun"),
            other => panic!("no synced lyrics: {other:?}"),
        }
        assert!(std::path::Path::new(&realhires::lyrics::sidecar(&sun, ".lrc")).is_file());
        // a song's menu has Get lyrics… too (get_lyrics): this one is not on LRCLIB
        p.get_lyrics(vec![kettle.clone()]);
        assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running));
        run_until(&ctx, &mut p, "the second lookup", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running));
        assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().outcomes[0].status, realhires::lyrics::Status::NotFound);
        p.scanner.lyrics_win = None;
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A song with a composer and a release date too.
    #[allow(clippy::too_many_arguments)]
    fn tagged(dir: &std::path::Path, album: &str, title: &str, artist: &str, genre: &str, composer: &str, date: &str, n: u32) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(format!("{n:02} {title}.flac"));
        let src = format!("sine=frequency={}:sample_rate=44100:duration=1", 300 + 40 * n);
        let meta = [
            format!("title={title}"),
            format!("artist={artist}"),
            format!("album_artist={artist}"),
            format!("album={album}"),
            format!("track={n}"),
            format!("genre={genre}"),
            format!("composer={composer}"),
            format!("date={date}"),
        ];
        let mut args: Vec<&str> = vec!["-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        let out = f.to_string_lossy().into_owned();
        args.push(&out);
        ffmpeg(&args);
        realhires::paths::abspath(&out)
    }

    fn tag_of(path: &str, key: &str) -> String {
        realhires::probe::probe(path).unwrap().tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// Run a confirmed rename until its files are written and the library was read again.
    fn rename(ctx: &egui::Context, p: &mut Player, what: &str, check: impl Fn(&Player) -> bool) {
        let action = p.confirm.take().expect("a confirmation");
        p.confirmed(action);
        run_until(ctx, p, what, |p| p.tag_job.as_ref().is_some_and(|j| j.done()) && p.lib_rx.is_none() && check(p));
        assert!(p.tag_job.as_ref().unwrap().outcomes.as_ref().unwrap().iter().all(|o| o.ok));
    }

    #[test]
    fn grids_renames_columns_quality_and_preset_delete() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-grids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        let a1 = tagged(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", "Ann", "2001-05-03", 1);
        let a2 = tagged(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", "Ann", "2001", 2);
        let b1 = tagged(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", "", "1999", 1);
        let c1 = tagged(&music, "Two Rivers", "Where the Rivers Meet", "Mira Calloway, The Northern Quay", "Folk", "Ann", "2005", 1);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && p.lib_rx.is_none());

        // the grouping pages are card grids: each group with its albums (a duet on both artists)
        let names: Vec<&str> = p.lib.artists.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Mira Calloway", "The Northern Quay"]);
        assert_eq!(p.lib.group_albums["artists"][0].len(), 2, "Paper Lanterns and Two Rivers");
        assert_eq!(p.lib.group_albums["composers"].len(), 2);
        for page in [Page::Artists, Page::AlbumArtists, Page::Genres, Page::Years, Page::Composers] {
            p.go(page);
            frame(&ctx, &mut p);
        }
        // open_artist(): an artist, or the first artist of a field that is not one
        p.open_artist("Mira Calloway & Somebody New");
        assert_eq!(p.page, Page::Group("artists", "Mira Calloway".into()));
        frame(&ctx, &mut p);
        p.open_artist("The Northern Quay");
        assert_eq!(p.page, Page::Group("artists", "The Northern Quay".into()));
        // the album page: track order at first, sortable, the album columns (# first)
        let key = p.lib.track(&a1).unwrap().song().album_key();
        p.go(Page::Album(key.clone()));
        frame(&ctx, &mut p);
        assert_eq!(p.album_sort, None);
        assert_eq!(p.state.columns_of("album")[0], "num");
        p.set_sort("album", SongCol::Title);
        p.set_sort("album", SongCol::Title);
        assert_eq!(p.album_sort, Some((SongCol::Title, true)));
        frame(&ctx, &mut p);
        let duet = p.lib.track(&c1).unwrap().song().album_key();
        p.go(Page::Album(duet));
        frame(&ctx, &mut p);
        assert_eq!(p.album_sort, None, "another album starts in track order");
        // the Quality column: quality() in the cell, the resolution as its tooltip; sorted by bits, then rate
        let t = p.lib.track(&a1).unwrap();
        // (2.5: the tooltip also names the bit rate, "16-bit/44.1 kHz · 123 kbps")
        let detail = musiclib::quality_detail(t);
        assert_eq!(cell_text(t, SongCol::Quality), "Lossless");
        assert!(detail.starts_with("16-bit/44.1 kHz · ") && detail.ends_with(" kbps"), "{detail}");
        p.song_sort = (SongCol::Quality, false);
        p.go(Page::AllSongs);
        frame(&ctx, &mut p);
        // the columns of song lists: chosen per kind, kept in player.json
        p.state.toggle_column("songs", "year");
        p.save_state();
        frame(&ctx, &mut p);
        assert!(playerstate::load(None).columns_of("songs").contains(&"year".to_string()));
        assert!(!p.state.columns_of("album").contains(&"year".to_string()));
        p.state.reset_columns("songs");

        // rename a genre from its page: the files change, the page follows the new name
        p.go(Page::Group("genres", "Jazz".into()));
        frame(&ctx, &mut p);
        p.ask_rename_group("genres", "Jazz");
        assert_eq!(p.name_dialog.as_ref().unwrap().text, "Jazz");
        assert!(p.apply_name(NameAction::RenameGroup("genres", "Jazz".into()), "  ").is_err());
        p.name_dialog = None;
        p.retag_group("genres", &["Jazz".into()], "Smooth Jazz", false).unwrap();
        match &p.confirm {
            Some(ConfirmAction::RetagGroup { text, paths, .. }) => {
                assert!(text.starts_with("Rename the genre “Jazz” to “Smooth Jazz”? The genre of 1 song changes."), "{text}");
                assert_eq!(paths, &vec![b1.clone()]);
            }
            other => panic!("{other:?}"),
        }
        rename(&ctx, &mut p, "the genre renamed", |p| p.lib.track(&b1).is_some_and(|t| t.genre == "Smooth Jazz"));
        assert_eq!(tag_of(&b1, "genre"), "Smooth Jazz");
        assert_eq!(p.page, Page::Group("genres", "Smooth Jazz".into()));
        // merge two genres: only the songs that do not have the name yet are written
        p.go(Page::Genres);
        frame(&ctx, &mut p);
        p.group_selected = vec!["Pop".into(), "Folk".into()];
        p.ask_merge_groups("genres", p.group_selected.clone());
        assert_eq!(p.name_dialog.as_ref().unwrap().choices, vec!["Pop".to_string(), "Folk".to_string()], "the biggest first");
        p.name_dialog = None;
        p.retag_group("genres", &["Pop".into(), "Folk".into()], "Pop", true).unwrap();
        rename(&ctx, &mut p, "the genres merged", |p| p.lib.genres.len() == 2);
        assert_eq!(tag_of(&c1, "genre"), "Pop");
        assert!(p.group_selected.is_empty());
        assert!(p.retag_group("genres", &["Pop".into()], "Pop", true).is_err(), "nothing to change");
        // a year: only the year of each release date changes
        p.retag_group("years", &["2001".into()], "2004", false).unwrap();
        rename(&ctx, &mut p, "the year renamed", |p| p.lib.track(&a2).is_some_and(|t| t.year == "2004"));
        assert_eq!((tag_of(&a1, "date"), tag_of(&a2, "date")), ("2004-05-03".to_string(), "2004".to_string()));
        assert!(p.retag_group("years", &["2004".into()], "04", false).is_err());
        // a composer
        p.retag_group("composers", &["Ann".into()], "Ann Lind", false).unwrap();
        rename(&ctx, &mut p, "the composer renamed", |p| p.lib.track(&c1).is_some_and(|t| t.composer == "Ann Lind"));
        p.tag_job = None;

        // the Equalizer: a preset saved while the equalizer was off, chosen with it on, deleted
        p.state.eq.apply_preset("Rock");
        p.state.eq.enabled = false;
        p.apply_name(NameAction::SaveEqPreset, "Quiet Rock").unwrap();
        p.state.eq.enabled = true;
        assert_eq!(p.state.matching_eq_preset(), "Quiet Rock");
        let before = p.state.eq.clone();
        p.eq_open = true;
        frame(&ctx, &mut p);
        assert!(p.eq_delete(None), "the Delete… button");
        assert_eq!(p.confirm, Some(ConfirmAction::DeleteEqPreset("Quiet Rock".into())));
        frame(&ctx, &mut p);
        let action = p.confirm.take().unwrap();
        p.confirmed(action);
        assert!(p.state.eq_presets.is_empty() && playerstate::load(None).eq_presets.is_empty());
        assert_eq!(p.state.eq, before, "the equalizer keeps its settings");
        assert_eq!(p.state.matching_eq_preset(), "");
        // set to none of the user's presets: Delete… lists them
        p.apply_name(NameAction::SaveEqPreset, "Mine").unwrap();
        p.state.eq.apply_preset("Jazz");
        assert!(!p.eq_delete(None));
        frame(&ctx, &mut p);
        assert!(p.eq_delete(Some("Mine".into())));
        let action = p.confirm.take().unwrap();
        p.confirmed(action);
        assert!(playerstate::load(None).eq_presets.is_empty());
        p.eq_open = false;
        let _ = a2;
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A click with Ctrl (Cmd on macOS) held: selects a genre card without select mode.
    fn command_click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        let m = egui::Modifiers::COMMAND;
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        frame_with(ctx, p, vec![egui::Event::ModifiersChanged(m)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: m };
            frame_with(ctx, p, vec![egui::Event::ModifiersChanged(m), e]);
        }
        frame_with(ctx, p, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE), egui::Event::PointerMoved(pos2(5.0, 835.0))]);
    }

    /// Every text drawn and where, after a few frames of a window `width` wide.
    fn placed_texts_at(ctx: &egui::Context, p: &mut Player, width: f32, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 840.0)));
        let mut events = Some(events);
        let mut out = vec![];
        for i in 0..4 {
            let input = egui::RawInput { screen_rect: screen, events: if i == 0 { events.take().unwrap() } else { vec![] }, ..Default::default() };
            let output = ctx.run_ui(input, |ui| p.ui(ui));
            if i == 3 {
                output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
            }
            output.drop_without_applying_deltas();
        }
        out
    }

    /// The texts equal to `text`, where they were drawn.
    fn all_texts(texts: &[(String, Rect)], text: &str) -> Vec<Rect> {
        texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect()
    }

    /// 2.3: the Library page as a list (the setting, the buttons by the title), choosing
    /// genres to merge or rename (Select, "N selected", Merge…, Rename…, Done, Esc,
    /// Ctrl/Cmd-click), and Your Stats with the day's plays beside the calendar.
    #[test]
    fn library_list_choosing_genres_and_the_day_beside_the_calendar() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-player-23-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        let a1 = tagged(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", "Ann", "2001", 1);
        let a2 = tagged(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", "Ann", "2001", 2);
        let b1 = tagged(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", "", "1999", 1);
        let c1 = tagged(&music, "Two Rivers", "Where the Rivers Meet", "Mira Calloway", "Folk", "Ann", "2005", 1);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && p.lib_rx.is_none());

        // ---- the Library page: tiles by default, the entries in their order
        assert_eq!(p.library_layout(), "Tiles");
        let pages: Vec<Page> = p.library_entries().into_iter().map(|e| e.page).collect();
        assert_eq!(
            pages,
            [
                Page::AllSongs, Page::Folders(None), Page::Network(String::new()), Page::Albums, Page::Artists, Page::AlbumArtists, Page::Genres,
                Page::SongMap, Page::Years, Page::Composers, Page::Moods, Page::Audiobooks, Page::Playlists, Page::ForYou, Page::Liked,
                Page::Disliked, Page::Instrumental, Page::RecentlyPlayed, Page::Recent, Page::Stats,
            ]
        );
        p.go(Page::Library);
        let t = placed_texts(&ctx, &mut p);
        let (songs, folders) = (last_text(&t, "All Songs"), last_text(&t, "Folders"));
        assert!(folders.x > songs.x + 100.0 && (folders.y - songs.y).abs() < 4.0, "tiles side by side: {songs:?} {folders:?}");
        // the list button: one row per entry, 44 px each, saved at once
        let list = ctx.read_response(crate::library_pages::layout_button_id("List")).expect("the list button").rect;
        let tiles = ctx.read_response(crate::library_pages::layout_button_id("Tiles")).expect("the tiles button").rect;
        assert!(tiles.right() <= list.left() && list.right() > 1100.0, "{tiles:?} {list:?}");
        click(&ctx, &mut p, list.center());
        assert_eq!(p.scanner.cfg.library_layout, "List");
        assert_eq!(realhires::settings::load(None).library_layout, "List", "saved at once");
        let t = placed_texts(&ctx, &mut p);
        let names = ["All Songs", "Folders", "Network", "Albums", "Artists", "Album Artists", "Genres", "Song Map", "Years", "Composers", "Moods", "Audiobooks", "Playlists", "For You", "Liked Songs", "Disliked Songs", "Instrumental", "Recently Played", "Recently Added", "Your Stats"];
        // the row (the page's first such text: "Recently Added" is also the albums' heading under the list)
        let rows: Vec<egui::Pos2> = names
            .iter()
            .map(|n| all_texts(&t, n).into_iter().filter(|r| r.left() > 240.0).map(|r| r.center()).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap())
            .collect();
        for w in rows.windows(2) {
            assert!((w[1].y - w[0].y - crate::library_pages::LIST_ROW_H).abs() < 4.0 && w[1].x < w[0].x + 60.0, "{rows:?}");
        }
        assert!(t.iter().any(|(s, r)| s == "4 songs" && r.right() > 1100.0), "the count on the right");
        // a row opens its page
        click(&ctx, &mut p, last_text(&t, "Genres"));
        assert_eq!(p.page, Page::Genres);
        // a Settings page being edited follows the buttons
        p.go(Page::Settings);
        frame(&ctx, &mut p);
        let _ = p.settings_draft();
        p.set_library_layout("Tiles");
        assert_eq!(p.settings_draft().library_layout, "Tiles");
        assert_eq!(p.scanner.cfg.library_layout, "Tiles");
        assert_eq!(realhires::settings::load(None).library_layout, "Tiles");
        p.set_library_layout("Grid");
        assert_eq!(p.scanner.cfg.library_layout, "Tiles", "not a layout");

        // ---- Genres: Select, then a click selects instead of opening
        p.go(Page::Genres);
        let t = placed_texts(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s.contains("Press Select or Ctrl-click genres to merge or rename them") || s.contains("Cmd-click")));
        click(&ctx, &mut p, last_text(&t, "Select"));
        assert!(p.group_select_mode && p.group_selected.is_empty());
        let t = placed_texts(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s == "0 selected") && t.iter().any(|(s, _)| s.contains("Click genres to select them")));
        let card = |t: &[(String, Rect)], name: &str| last_text(t, name) - vec2(0.0, 80.0); // on the cover above the name
        click(&ctx, &mut p, card(&t, "Jazz"));
        assert_eq!((p.page.clone(), p.group_selected.clone()), (Page::Genres, vec!["Jazz".to_string()]));
        let t = placed_texts(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s == "1 selected"));
        click(&ctx, &mut p, last_text(&t, "Merge…")); // one genre: Merge… is off
        assert!(p.name_dialog.is_none());
        click(&ctx, &mut p, card(&t, "Pop"));
        click(&ctx, &mut p, card(&t, "Folk"));
        click(&ctx, &mut p, card(&t, "Folk")); // again: unselected
        assert_eq!(p.group_selected, vec!["Jazz".to_string(), "Pop".to_string()]);
        let t = placed_texts(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s == "2 selected"));
        click(&ctx, &mut p, last_text(&t, "Rename…")); // two genres: Rename… is off
        assert!(p.name_dialog.is_none());
        // Merge…: the name in one dialog, the selected genres to choose from (the biggest first)
        click(&ctx, &mut p, last_text(&t, "Merge…"));
        let d = p.name_dialog.as_ref().expect("the name dialog");
        assert_eq!((d.choices.clone(), d.text.as_str()), (vec!["Pop".to_string(), "Jazz".to_string()], "Pop"));
        p.name_dialog = None;
        // Done: out of select mode, nothing selected
        let t = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&t, "Done"));
        assert!(!p.group_select_mode && p.group_selected.is_empty());
        // Esc leaves select mode as Done does
        p.group_select_mode = true;
        p.group_selected = vec!["Jazz".into()];
        frame_with(&ctx, &mut p, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        assert!(!p.group_select_mode && p.group_selected.is_empty());
        // Ctrl/Cmd-click selects without select mode, and the title row shows the selection's buttons
        let t = placed_texts(&ctx, &mut p);
        command_click(&ctx, &mut p, card(&t, "Folk"));
        command_click(&ctx, &mut p, card(&t, "Jazz"));
        assert!(!p.group_select_mode && p.page == Page::Genres);
        assert_eq!(p.group_selected, vec!["Folk".to_string(), "Jazz".to_string()]);
        let t = placed_texts(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s == "2 selected") && !t.iter().any(|(s, _)| s == "Select"));
        // the merge itself: the files change, the selection goes
        click(&ctx, &mut p, last_text(&t, "Merge…"));
        assert!(p.name_dialog.is_some());
        p.name_dialog = None;
        p.apply_name(NameAction::MergeGroups("genres", p.group_selected.clone()), "Jazz").unwrap();
        rename(&ctx, &mut p, "the genres merged", |p| p.lib.genres.len() == 2);
        assert_eq!(tag_of(&c1, "genre"), "Jazz");
        assert!(p.group_selected.is_empty() && !p.group_select_mode);
        p.tag_job = None;
        // Rename… with one genre
        let t = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&t, "Select"));
        let t = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, card(&t, "Pop"));
        let t = placed_texts(&ctx, &mut p);
        click(&ctx, &mut p, last_text(&t, "Rename…"));
        let d = p.name_dialog.as_ref().expect("the rename dialog");
        assert_eq!((d.title.as_str(), d.text.as_str()), ("Rename genre", "Pop"));
        p.name_dialog = None;
        // the page shown again starts without a selection
        p.go(Page::Library);
        p.go(Page::Genres);
        assert!(!p.group_select_mode && p.group_selected.is_empty());

        // ---- Your Stats: the day's plays to the right of the calendar, scrolling inside it
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let today = realhires::stats::local_parts(now);
        let (day_start, _) = realhires::stats::day_bounds(today.year, today.month, today.day);
        for i in 0..30 {
            let path = [&a1, &a2, &b1, &c1][i % 4];
            let track = p.lib.track(path).unwrap().clone();
            // between midnight and now: today, and in this year's stats
            let started = day_start + (now - day_start) * (i as f64 + 1.0) / 32.0;
            assert!(p.history.as_ref().unwrap().add_play(&track, started, 30.0 + i as f64));
        }
        p.history_gen += 1;
        p.calendar.month = (today.year, today.month);
        p.calendar.day = None;
        p.go(Page::Stats);
        let t = placed_texts(&ctx, &mut p);
        let month = last_text(&t, &realhires::stats::month_title(today.year, today.month));
        let hint = last_text(&t, "Click a day to see the songs you played on it.");
        assert!(hint.x > month.x + 7.0 * 62.0 && (hint.y - month.y).abs() < 20.0, "the hint beside the calendar: {month:?} {hint:?}");
        p.calendar_choose(today.day);
        let t = placed_texts(&ctx, &mut p);
        let title = last_text(&t, &realhires::stats::day_title(today.year, today.month, today.day));
        assert!(title.x > month.x + 7.0 * 62.0 && (title.y - month.y).abs() < 20.0, "{month:?} {title:?}");
        assert_eq!(p.calendar.rows.len(), 30);
        // the cards start under the calendar, not under the 30 plays
        let weeks = realhires::stats::month_grid(today.year, today.month).len() as f32;
        let cards = last_text(&t, "Minutes listened");
        assert!(cards.y < month.y + 64.0 + 44.0 * weeks + 80.0, "{month:?} {cards:?}");
        // the newest play is the first row; a wheel step over the list moves it, not the calendar
        let first = &p.calendar.rows[0].title.clone();
        let row = all_texts(&t, first).into_iter().filter(|r| r.left() > month.x + 7.0 * 62.0).map(|r| r.center()).next().unwrap();
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        let t = placed_texts_at(&ctx, &mut p, 1280.0, vec![egui::Event::PointerMoved(row), wheel]);
        let month2 = last_text(&t, &realhires::stats::month_title(today.year, today.month));
        let row2 = all_texts(&t, first).into_iter().filter(|r| r.left() > month.x + 7.0 * 62.0).map(|r| r.center()).next().unwrap();
        assert!((month2.y - month.y).abs() < 0.5 && row2.y < row.y - 50.0, "{month:?} {month2:?} {row:?} {row2:?}");
        // a page narrower than the calendar plus 360 px: the list goes under the calendar
        let t = placed_texts_at(&ctx, &mut p, 900.0, vec![]);
        let month = all_texts(&t, &realhires::stats::month_title(today.year, today.month))[0];
        let title = all_texts(&t, &realhires::stats::day_title(today.year, today.month, today.day))[0];
        assert!(title.top() > month.top() + 64.0 + 44.0 * (weeks - 1.0) && (title.left() - month.left()).abs() < 10.0, "{month:?} {title:?}");
        assert!(crate::library_pages::calendar_side_by_side(7.0 * 62.0 + 360.0) && !crate::library_pages::calendar_side_by_side(7.0 * 62.0 + 359.0));
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 5,000 invented songs on 500 albums (no files: the tracks are made directly).
    pub fn invented_tracks() -> Vec<Track> {
        let genres = ["Ambient", "Indie Pop", "Jazz", "Electronic", "Rock", "Classical", "Folk", "Soul", "Hip-Hop", "Metal"];
        let mut out = vec![];
        for a in 0..500usize {
            let artist = format!("Invented Artist {}", a % 120);
            let album = format!("Invented Album {a}");
            let lossy = a % 7 == 0;
            for n in 0..10usize {
                out.push(Track {
                    path: format!("/invented/Music/{artist}/{album}/{:02} Song {a}-{n}.{}", n + 1, if lossy { "mp3" } else { "flac" }),
                    title: format!("Song {a}-{n} of the invented library"),
                    artist: artist.clone(),
                    album: album.clone(),
                    album_artist: artist.clone(),
                    genre: genres[a % genres.len()].to_string(),
                    composer: format!("Composer {}", (a + n) % 60),
                    disc: 1,
                    track: n as i64 + 1,
                    year: (1970 + a % 45).to_string(),
                    duration: 120.0 + ((a * 7 + n * 13) % 200) as f64,
                    codec: if lossy { "mp3".into() } else { "flac".into() },
                    sample_rate: [44_100, 48_000, 96_000, 192_000][a % 4],
                    bits: if lossy { 0 } else { [16, 24, 24, 32][a % 4] },
                    is_lossy: lossy,
                    channels: 2,
                    bit_rate: if lossy { 320_000 } else { 900_000 },
                    size: 1000,
                    mtime_ns: (a * 1000 + n) as i64,
                    ..Default::default()
                });
            }
        }
        out
    }

    /// One frame with a mouse-wheel step over the page, tessellated as the window would.
    fn scroll_frame(ctx: &egui::Context, p: &mut Player, dy: f32) {
        let mut events = vec![egui::Event::PointerMoved(pos2(760.0, 520.0))];
        if dy != 0.0 {
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| p.ui(ui));
        let shapes = std::mem::take(&mut out.shapes);
        let ppp = out.pixels_per_point;
        out.drop_without_applying_deltas();
        let _ = ctx.tessellate(shapes, ppp);
    }

    /// Frame times while scrolling the pages of a big library (run with
    /// `cargo test --release -p realhires-gui profile_big_library -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn profile_big_library() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var("REALHIRES_COVERS", tmp.join("covers"));
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, Settings::default(), vec![]);
        let t0 = Instant::now();
        p.lib = LibView::new(invented_tracks());
        println!("LibView::new (5,000 songs, 500 albums): {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
        let pages = [
            ("Library", Page::Library),
            ("All Songs", Page::AllSongs),
            ("Albums", Page::Albums),
            ("Artists", Page::Artists),
            ("Genres", Page::Genres),
            ("Composers", Page::Composers),
            ("Years", Page::Years),
        ];
        for (name, page) in pages {
            p.go(page);
            for _ in 0..5 {
                scroll_frame(&ctx, &mut p, 0.0);
            }
            let mut ms = vec![];
            for i in 0..60 {
                let t = Instant::now();
                scroll_frame(&ctx, &mut p, if i % 20 < 10 { -60.0 } else { 60.0 });
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let mean = ms.iter().sum::<f64>() / ms.len() as f64;
            let max = ms.iter().cloned().fold(0.0, f64::max);
            println!("{name:>10}: frame while scrolling: mean {mean:6.2} ms, max {max:6.2} ms");
        }
        // 2.6 (1ac): the page's search box: the frame after each key typed (its list is worked
        // out again then), and frames while scrolling the narrowed page
        for (name, page) in [("All Songs", Page::AllSongs), ("Albums", Page::Albums), ("Artists", Page::Artists)] {
            p.go(page);
            scroll_frame(&ctx, &mut p, 0.0);
            let mut keys = vec![];
            let mut typed = String::new();
            for c in "artist 1".chars() {
                typed.push(c);
                p.set_page_text(&typed);
                let t = Instant::now();
                scroll_frame(&ctx, &mut p, 0.0);
                keys.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let mut ms = vec![];
            for i in 0..60 {
                let t = Instant::now();
                scroll_frame(&ctx, &mut p, if i % 20 < 10 { -60.0 } else { 60.0 });
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let key_max = keys.iter().cloned().fold(0.0, f64::max);
            let mean = ms.iter().sum::<f64>() / ms.len() as f64;
            let max = ms.iter().cloned().fold(0.0, f64::max);
            println!("{name:>10} filtered: frame after a key: max {key_max:6.2} ms; scrolling: mean {mean:6.2} ms, max {max:6.2} ms");
        }
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn musicbrainz_window_from_the_album_page() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-mb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        let titles = [("Neon Streets", 201.0), ("Midnight Signal", 245.0), ("Harbour Lights", 187.0), ("Last Train Home", 263.0)];
        let paths: Vec<String> = titles
            .iter()
            .enumerate()
            .map(|(i, (t, secs))| song(&music, "Night Drive", t, "The Example Band", "Pop", i as u32 + 1, 8_000, *secs))
            .collect();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && p.lib_rx.is_none());
        // the switch is off by default: a library update asks MusicBrainz nothing
        assert!(!p.scanner.cfg.musicbrainz_auto);
        assert!(!p.lookup_library(false) && !p.musicbrainz_busy());
        // never musicbrainz.org: each window gets the test client right after the click
        // that opens it, and this server (nothing listens there) would only fail
        p.scanner.cfg.musicbrainz_server = "http://127.0.0.1:9".into();
        let album = p.lib.albums.iter().find(|a| a.title == "Night Drive").cloned().unwrap();
        let album_paths: Vec<String> = album.tracks.iter().map(|t| t.path.clone()).collect();
        assert_eq!(album_paths, paths, "in track order");

        // 2.2: an album card's right-click menu, as the user asked ("right click songs/album
        // and press acquire metadata")
        let (items, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        assert_eq!(items, ["Play", "Shuffle", "Play Next", "Add to Queue", "Album Properties…", "Acquire Metadata…", "Merge into…", "Get lyrics…", "Mark as Instrumental", "Change Cover…", "Search Cover Online", "Tag Tools…", "ReplayGain Scan…", "Convert…", "Burn to CD…", "Pin to Top", "Colour Label", "Remove from Library", "Delete Album…"]);
        click_only(&ctx, &mut p, last_text(&after, "Acquire Metadata…"));
        p.mb_win.as_mut().expect("Acquire Metadata… opens the MusicBrainz window").set_client(crate::mbwin::test_client());
        {
            let w = p.mb_win.as_ref().unwrap();
            assert!(w.album, "for the album");
            assert_eq!((w.paths.clone(), w.heading.as_str()), (paths.clone(), "Night Drive"));
        }
        run_until(&ctx, &mut p, "the release from the card", |p| p.mb_win.as_ref().is_some_and(|w| w.detail.is_some() && !w.busy));
        assert_eq!(p.mb_win.as_ref().unwrap().query_title, "Night Drive");
        assert_eq!(p.mb_win.as_ref().unwrap().detail.as_ref().unwrap().release.id, "rel-night-2001");
        p.mb_win = None;
        frame(&ctx, &mut p);
        // Album Properties… opens Properties for all of the album's songs
        let (_, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        click_only(&ctx, &mut p, last_text(&after, "Album Properties…"));
        {
            let e = p.edit_info.as_ref().expect("Album Properties… opens Properties");
            assert_eq!((e.paths.clone(), e.heading.as_str()), (paths.clone(), "Night Drive"));
        }
        p.edit_info = None;
        frame(&ctx, &mut p);

        // a song's right-click menu: Properties…, whose Acquire Metadata… looks that song up (song
        // tables select one song; 2.6, 1e: the menu itself no longer has Acquire Metadata…)
        p.go(Page::Album(album.key.clone()));
        let before = placed_texts(&ctx, &mut p);
        let row = before.iter().find(|(t, _)| t == "Harbour Lights").expect("the song's row").1.center();
        right_click(&ctx, &mut p, row);
        let after = placed_texts(&ctx, &mut p);
        let items = new_texts(&before, &after);
        assert!(!items.contains(&"Acquire Metadata…".to_string()) && items.contains(&"Properties…".to_string()), "{items:?}");
        assert!(!items.iter().any(|t| t.contains("MusicBrainz")), "the old label is gone: {items:?}");
        click_only(&ctx, &mut p, last_text(&after, "Properties…"));
        let shown = placed_texts(&ctx, &mut p);
        click_only(&ctx, &mut p, last_text(&shown, "Acquire Metadata…"));
        p.mb_win.as_mut().expect("the song's MusicBrainz window").set_client(crate::mbwin::test_client());
        {
            let w = p.mb_win.as_ref().unwrap();
            assert!(!w.album, "for one song");
            assert_eq!((w.paths.clone(), w.heading.as_str()), (vec![paths[2].clone()], "Harbour Lights"));
        }
        // one MusicBrainz window at a time
        p.musicbrainz_album(&album);
        assert!(!p.mb_win.as_ref().unwrap().album, "still the song's window");
        p.mb_win = None;
        p.edit_info = None;
        frame(&ctx, &mut p);

        // the album page's button, Acquire Metadata… (as "Get album info from MusicBrainz…" did)
        p.go(Page::Album(album.key.clone()));
        let shown = placed_texts(&ctx, &mut p);
        assert!(!shown.iter().any(|(t, _)| t.contains("MusicBrainz")), "the old label is gone");
        click_only(&ctx, &mut p, last_text(&shown, "Acquire Metadata…"));
        p.mb_win.as_mut().expect("the MusicBrainz window").set_client(crate::mbwin::test_client());
        run_until(&ctx, &mut p, "the release", |p| p.mb_win.as_ref().is_some_and(|w| w.detail.is_some() && !w.busy));
        {
            let w = p.mb_win.as_mut().unwrap();
            assert!(w.album && w.query_title == "Night Drive");
            assert_eq!(w.detail.as_ref().unwrap().release.id, "rel-night-2001");
            assert_eq!(w.changes().len(), 4);
            w.only_empty = true;
            w.update_preview();
            assert!(!w.lines.iter().any(|(l, _)| l.contains("Genre:")), "the genre is filled");
            assert!(w.save());
        }
        run_until(&ctx, &mut p, "saving and the library update", |p| p.mb_win.is_none() && p.lib_rx.is_none());
        let tags = realhires::probe::probe(&paths[2]).unwrap().tags;
        let tag = |k: &str| realhires::probe::tag(&tags, k).unwrap_or("").to_string();
        assert_eq!((tag("album_artist").as_str(), tag("date").as_str(), tag("genre").as_str()), ("The Example Band", "1999-05-28", "Pop"));
        let t = p.lib.track(&paths[2]).unwrap();
        assert_eq!((t.album_artist.as_str(), t.year.as_str()), ("The Example Band", "1999"));

        // the card menu's Play, Add to Queue and Play Next: the album's songs in track order
        let (_, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        click_only(&ctx, &mut p, last_text(&after, "Play"));
        assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(paths[0].clone()), "Play starts with the first song");
        assert_eq!(p.queue_name, "Night Drive");
        let (_, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        click_only(&ctx, &mut p, last_text(&after, "Add to Queue"));
        assert_eq!(p.queue.as_ref().unwrap().queued, paths);
        p.queue.as_mut().unwrap().queued = vec![paths[3].clone()];
        let (_, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        click_only(&ctx, &mut p, last_text(&after, "Play Next"));
        let want: Vec<String> = paths.iter().chain([&paths[3]]).cloned().collect();
        assert_eq!(p.queue.as_ref().unwrap().queued, want, "Play Next comes before the songs queued earlier");
        p.engine.stop();
        frame(&ctx, &mut p);
        p.on_exit();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.3: Change Cover… in an album card's menu and the album page's "…" menu (a song's
    /// is its Properties' Cover tab since 2.6), Search Cover Online there, and the Properties window's
    /// Acquire Metadata… and Search buttons with the clipboard watch (the browser and the
    /// clipboard are `crate::web`'s fakes: nothing is opened, nothing real is read).
    #[test]
    fn change_cover_search_online_and_properties_search() {
        use crate::web::fake;
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-player-web-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var("REALHIRES_COVERS", tmp.join("covers"));
        let paths: Vec<String> = [("Neon Streets", 2.0), ("Midnight Signal", 2.0)]
            .iter()
            .enumerate()
            .map(|(i, (t, secs))| song(&music, "Night Drive", t, "The Example Band", "Pop", i as u32 + 1, 8_000, *secs))
            .collect();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib_rx.is_none());
        p.scanner.cfg.musicbrainz_server = "http://127.0.0.1:9".into(); // never musicbrainz.org
        let album = p.lib.albums.iter().find(|a| a.title == "Night Drive").cloned().unwrap();
        fake::copy("what was copied before");

        // 1. a song's menu: Properties…, whose Cover tab is the Cover window of the song's album
        // (2.6, 1e: Change Cover… and Acquire Metadata… left the song's menu for Properties)
        p.go(Page::Album(album.key.clone()));
        let before = placed_texts(&ctx, &mut p);
        let row = before.iter().find(|(t, _)| t == "Midnight Signal").expect("the song's row").1.center();
        right_click(&ctx, &mut p, row);
        let after = placed_texts(&ctx, &mut p);
        let items = new_texts(&before, &after);
        assert!(items.iter().any(|t| t == "Properties…"), "{items:?}");
        assert!(!items.iter().any(|t| ["Cover…", "Change Cover…", "Acquire Metadata…"].contains(&t.as_str())), "{items:?}");
        click_only(&ctx, &mut p, last_text(&after, "Properties…"));
        p.edit_info.as_mut().expect("Properties").tab = crate::editinfo::PropTab::Cover;
        run_until(&ctx, &mut p, "the Cover tab", |p| p.prop_view.as_ref().is_some_and(|v| v.cover.as_ref().is_some_and(|c| c.idle())));
        {
            let w = p.prop_view.as_ref().and_then(|v| v.cover.as_ref()).expect("the Cover tab");
            assert_eq!((w.path.as_str(), w.target_paths()), (paths[1].as_str(), paths.clone()));
        }
        // Search Cover Online, right after Change cover…: Google Images for the album
        let shown = placed_texts(&ctx, &mut p);
        let (change, search) = (last_text(&shown, "Change cover…"), last_text(&shown, "Search Cover Online"));
        assert!(search.x > change.x && (search.y - change.y).abs() < 2.0, "right after Change cover…");
        assert!(!shown.iter().any(|(t, r)| t == "Save image as…" && r.center().x < search.x), "before Save image as…");
        // 2.5: a menu button: MusicBrainz… and Google Images
        click_only(&ctx, &mut p, search);
        let menu = placed_texts(&ctx, &mut p);
        assert_eq!(new_texts(&shown, &menu), ["MusicBrainz…", "Google Images"]);
        click_only(&ctx, &mut p, last_text(&menu, "Google Images"));
        assert_eq!(fake::opened(), ["https://www.google.com/search?tbm=isch&q=The+Example+Band+Night+Drive"]);
        p.edit_info = None;
        p.prop_closed();
        frame(&ctx, &mut p);
        assert!(p.prop_view.is_none(), "the tab's view goes with Properties");
        // an album card's menu and the album page's "…" menu
        let (items, after) = album_card_menu(&ctx, &mut p, "Night Drive");
        assert_eq!(items, ["Play", "Shuffle", "Play Next", "Add to Queue", "Album Properties…", "Acquire Metadata…", "Merge into…", "Get lyrics…", "Mark as Instrumental", "Change Cover…", "Search Cover Online", "Tag Tools…", "ReplayGain Scan…", "Convert…", "Burn to CD…", "Pin to Top", "Colour Label", "Remove from Library", "Delete Album…"]);
        click_only(&ctx, &mut p, last_text(&after, "Change Cover…"));
        assert_eq!(p.cover_win.as_ref().map(|w| w.target_paths()), Some(paths.clone()));
        p.cover_win = None;
        p.go(Page::Album(album.key.clone()));
        let before = placed_texts(&ctx, &mut p);
        let props = before.iter().rev().find(|(t, _)| t == "Acquire Metadata…").expect("the page's button").1;
        // the "…" button right after the page's buttons
        let mut after = vec![];
        for dx in (8..90).step_by(6) {
            click_only(&ctx, &mut p, pos2(props.right() + dx as f32, props.center().y));
            after = placed_texts(&ctx, &mut p);
            if new_texts(&before, &after).iter().any(|t| t == "Change Cover…") {
                break;
            }
            // still on the Acquire Metadata… button (its padding): that opened MusicBrainz
            p.mb_win = None;
            frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 835.0))]);
        }
        assert_eq!(new_texts(&before, &after), ["Play", "Shuffle", "Play Next", "Add to Queue", "Album Properties…", "Acquire Metadata…", "Merge into…", "Get lyrics…", "Mark as Instrumental", "Change Cover…", "Search Cover Online", "Tag Tools…", "ReplayGain Scan…", "Convert…", "Burn to CD…", "Pin to Top", "Colour Label", "Remove from Library", "Delete Album…"]);
        click_only(&ctx, &mut p, last_text(&after, "Change Cover…"));
        assert!(p.cover_win.is_some(), "the page's menu opens the Cover window");
        p.cover_win = None;
        frame(&ctx, &mut p);

        // 12. Properties of one song: the Search buttons and Acquire Metadata…
        p.edit_song_info(&paths[1]);
        run_until(&ctx, &mut p, "the tags", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
        let e = p.edit_info.as_ref().unwrap();
        assert_eq!(e.search_url("composer"), "https://www.google.com/search?q=%22Midnight+Signal%22+The+Example+Band+composer");
        assert_eq!(e.search_url("date"), "https://www.google.com/search?q=%22Midnight+Signal%22+The+Example+Band+release+date");
        // the composer's Search button, at the right end of its field
        let shown = placed_texts(&ctx, &mut p);
        let composer = last_text(&shown, "Composer");
        let button = p.edit_info.as_ref().unwrap().search_rects[FIELDS_COMPOSER];
        assert!((button.center().y - composer.y).abs() < 12.0, "on the composer's row");
        click_only(&ctx, &mut p, button.center());
        assert_eq!(fake::opened().last().unwrap(), "https://www.google.com/search?q=%22Midnight+Signal%22+The+Example+Band+composer");
        {
            let e = p.edit_info.as_mut().unwrap();
            assert_eq!(e.watch.as_ref().map(|w| (w.field, w.start.as_str())), Some((FIELDS_COMPOSER, "what was copied before")));
            assert_eq!(e.note, crate::editinfo::WATCHING);
            assert_eq!(e.watch_step(Instant::now()), None, "nothing new copied yet");
        }
        assert!(texts(&ctx, &mut p).contains("Copy the answer in your browser and it will be filled in here."));
        fake::copy("  \n ");
        assert_eq!(p.edit_info.as_mut().unwrap().watch_step(Instant::now()), None, "an empty copy is not an answer");
        fake::copy("  John   Williams \nfilm composer");
        run_until(&ctx, &mut p, "the copied text filled in", |p| p.edit_info.as_ref().unwrap().watch.is_none());
        {
            let e = p.edit_info.as_ref().unwrap();
            assert_eq!(e.text[FIELDS_COMPOSER], "John Williams");
            assert_eq!(e.filled.map(|(f, _)| f), Some(FIELDS_COMPOSER));
            assert_eq!(e.changes(), vec![("composer".to_string(), "John Williams".to_string())]);
        }
        assert!(texts(&ctx, &mut p).contains("Filled in from the clipboard."));
        let tags = realhires::probe::probe(&paths[1]).unwrap().tags;
        assert_eq!(realhires::probe::tag(&tags, "composer"), None, "not saved before Save");
        // another field's Search replaces the watch, which ends by itself after two minutes
        {
            let e = p.edit_info.as_mut().unwrap();
            e.search(5);
            assert_eq!(e.watch.as_ref().map(|w| w.field), Some(5));
            e.search(4);
            assert_eq!(e.watch.as_ref().map(|w| w.field), Some(4));
            fake::copy("Jazz");
            let later = Instant::now() + Duration::from_secs(realhires::tagedit::WATCH_SECONDS + 1);
            assert_eq!(e.watch_step(later), None);
            assert!(e.watch.is_none() && e.note.is_empty() && e.text[4] == "Pop", "nothing after two minutes");
        }
        // in Japanese the tooltips and the searches name the field in Japanese
        realhires::i18n::set_thread_language("ja");
        assert!(p.edit_info.as_ref().unwrap().search_url("composer").ends_with("+%E4%BD%9C%E6%9B%B2%E8%80%85"));
        realhires::i18n::set_thread_language("");
        // MusicBrainz (or anyone) writes into the song: the fields nothing was typed into follow
        p.edit_info.as_mut().unwrap().text[0] = "Midnight Signal (typed)".into();
        let changes = vec![("genre".to_string(), "Synthwave".to_string())];
        let out = realhires::tagedit::save_tags(&paths[1..], &changes, None, |_, _, _| {});
        assert!(out.iter().all(|o| o.ok));
        p.edit_info.as_mut().unwrap().files_changed(&paths[1..]);
        run_until(&ctx, &mut p, "the fields read again", |p| p.edit_info.as_ref().unwrap().text[4] == "Synthwave");
        {
            let e = p.edit_info.as_ref().unwrap();
            assert_eq!((e.text[0].as_str(), e.text[8].as_str()), ("Midnight Signal (typed)", "John Williams"));
            assert_eq!(e.changes().len(), 2, "{:?}", e.changes());
        }
        // Acquire Metadata… at the bottom left: the MusicBrainz window for the same song, over this one
        p.edit_info.as_mut().unwrap().search(1);
        let shown = placed_texts(&ctx, &mut p);
        let acquire = last_text(&shown, "Acquire Metadata…");
        let ok = last_text(&shown, "OK");
        assert!(acquire.x < ok.x - 200.0 && acquire.y > composer.y, "at the bottom left, under the fields");
        click_only(&ctx, &mut p, acquire);
        p.mb_win.as_mut().expect("Acquire Metadata… opens the MusicBrainz window").set_client(crate::mbwin::test_client());
        {
            let w = p.mb_win.as_ref().unwrap();
            assert!(!w.album && w.paths == paths[1..], "{:?}", w.paths);
        }
        assert!(p.edit_info.is_some(), "Properties stays open");
        // Esc closes the MusicBrainz window only, then Properties (which ends the watch)
        let esc = || egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame_with(&ctx, &mut p, vec![esc()]);
        assert!(p.mb_win.is_none() && p.edit_info.is_some());
        frame_with(&ctx, &mut p, vec![esc()]);
        assert!(p.edit_info.is_none());
        let tags = realhires::probe::probe(&paths[1]).unwrap().tags;
        assert_eq!(realhires::probe::tag(&tags, "composer"), None, "Cancel wrote nothing");

        // Album Properties…: the album is searched for, Acquire Metadata… looks the album up
        p.edit_album_info(&album);
        run_until(&ctx, &mut p, "the album's tags", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
        assert_eq!(
            p.edit_info.as_ref().unwrap().search_url("date"),
            "https://www.google.com/search?q=%22Night+Drive%22+The+Example+Band+release+date"
        );
        let shown = placed_texts(&ctx, &mut p);
        click_only(&ctx, &mut p, last_text(&shown, "Acquire Metadata…"));
        p.mb_win.as_mut().expect("the album's MusicBrainz window").set_client(crate::mbwin::test_client());
        assert!(p.mb_win.as_ref().unwrap().album && p.mb_win.as_ref().unwrap().paths == paths);
        p.mb_win = None;
        p.edit_info = None;
        p.engine.stop();
        frame(&ctx, &mut p);
        p.on_exit();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The composer's index in `tagedit::FIELDS`.
    const FIELDS_COMPOSER: usize = 8;

    /// The player in Japanese (2.1): every page, every Settings group and the
    /// windows draw Japanese texts.  Only this thread uses Japanese, so the
    /// tests that run at the same time keep English.
    #[test]
    fn japanese_pages_and_windows() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("日本語");
        let tmp = std::env::temp_dir().join(format!("rhr-player-ja-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        // long enough to be logged in the play history (`musiclib::MIN_LOGGED_SECONDS`)
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 2.0);
        let a2 = song(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", 2, 44_100, 1.5);
        let b1 = song(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", 1, 48_000, 1.0);
        // the setting stays English: `set_language()` would switch every thread of the test run
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.lib_rx.is_none());
        let has = |text: &str, want: &[&str], what: &str| {
            for w in want {
                assert!(text.contains(w), "{what}: no {w:?} in\n{text}");
            }
        };

        // the start page and the sidebar
        let t = texts(&ctx, &mut p);
        // (2.13: with Network the sidebar's History heading is below its view at 840 px)
        has(&t, &["ライブラリ", "すべての曲", "ネットワーク", "お気に入りの曲", "新規プレイリスト…", "あなたの統計", "設定", "3曲", "アルバム2枚"], "Library");
        for english in ["All Songs", "Recently Played", "Liked Songs", "Settings", "3 songs"] {
            assert!(!t.contains(english), "English {english:?} on the Library page:\n{t}");
        }
        // every page before anything was played
        let music_dir = realhires::paths::abspath(&music.to_string_lossy());
        let key = p.lib.track(&a1).unwrap().song().album_key();
        let pages: Vec<(Page, Vec<&str>)> = vec![
            (Page::AllSongs, vec!["すべての曲", "タイトル", "アーティスト", "音質", "再生", "シャッフル", "ロスレス"]),
            (Page::Folders(None), vec!["Music", "再生"]),
            (Page::Folders(Some(music_dir.clone())), vec!["Paper Lanterns", "2曲"]),
            (Page::Albums, vec!["アルバム", "Harbour Lights"]),
            (Page::Album(key.clone()), vec!["戻る", "アルバムのプロパティ…", "メタデータを取得…", "2曲、"]),
            (Page::Artists, vec!["アーティスト", "Mira Calloway"]),
            (Page::AlbumArtists, vec!["アルバムアーティスト"]),
            (Page::Genres, vec!["ジャンル", "Jazz"]),
            (Page::Years, vec!["年", "不明な年"]),
            (Page::Composers, vec!["作曲者", "作曲者のない曲"]), // 2.6 (1t): the folder card of the songs without a composer
            (Page::Playlists, vec!["プレイリスト", "まだプレイリストがありません"]),
            (Page::Liked, vec!["お気に入りの曲", "お気に入りにした曲がここに表示されます"]),
            (Page::Disliked, vec!["好きじゃない曲", "シャッフルでは再生されなくなります"]),
            (Page::RecentlyPlayed, vec!["最近再生した項目", "再生した曲がここに表示されます。"]),
            (Page::Recent, vec!["最近追加した項目"]),
            (Page::Stats, vec!["あなたの統計", "今年", "この期間にはまだ再生がありません"]),
            (Page::StatsDetails, vec!["詳細", "あなたのライブラリ", "サンプリング周波数", "ビット深度"]),
            (Page::NowPlaying, vec!["再生中の曲はありません", "アルバムか曲を選ぶか、再生ボタンを押してください。"]),
        ];
        for (page, want) in pages {
            p.go(page.clone());
            let t = texts(&ctx, &mut p);
            has(&t, &want, &format!("{page:?}"));
        }
        // 2.2: an album card's right-click menu
        let (items, _) = album_card_menu(&ctx, &mut p, "Harbour Lights");
        for w in ["再生", "シャッフル", "キューに追加", "メタデータを取得…", "アルバムのプロパティ…"] {
            assert!(items.iter().any(|t| t == w), "no {w:?} in the album menu: {items:?}");
        }
        egui::Popup::close_all(&ctx);
        frame(&ctx, &mut p);

        // playing: the playback bar, Now Playing, Up Next and the play history
        p.go(Page::Album(key.clone()));
        let album = p.page_songs();
        p.play_list(album.clone(), Some(&a1), "Paper Lanterns");
        p.show_up_next = true;
        p.go(Page::NowPlaying);
        let t = texts(&ctx, &mut p);
        has(&t, &["次に再生", "再生元：Paper Lanterns", "Paper in the Rain", "ロスレス"], "Up Next");
        p.show_up_next = false;
        run_until(&ctx, &mut p, "the end of the album", |p| p.now.as_ref().is_some_and(|n| !n.active));
        frame(&ctx, &mut p);
        p.play_list(vec![b1.clone()], None, "All Songs");
        p.show_up_next = true;
        let t = texts(&ctx, &mut p);
        has(&t, &["再生元：すべての曲", "この曲の後に再生する曲はありません。"], "Now Playing");
        // 2.11.1: Get lyrics is in the lyrics half, which the Lyrics button opens
        p.lyrics_button();
        let t = texts(&ctx, &mut p);
        has(&t, &["歌詞を取得"], "Now Playing's lyrics half");
        p.lyrics_button();
        p.show_up_next = false;
        // 2.2: Now Playing's switch and its Details, a grouping grid and the Cover window
        p.set_np_tab(NpTab::Details);
        let t = texts(&ctx, &mut p);
        has(&t, &["歌詞", "次に再生", "詳細", "タイトル", "品質チェック", "まだチェックしていません"], "Now Playing, Details");
        assert!(p.np_hits.details.iter().any(|l| l.starts_with("タイトル: Tidewater")), "{:?}", p.np_hits.details);
        p.set_np_tab(NpTab::Lyrics);
        p.go(Page::Genres);
        let t = texts(&ctx, &mut p);
        has(&t, &["ジャンル", "2ジャンル", "+クリックでジャンルを選ぶと", "選択", "アルバム1枚 · 2曲"], "Genres");
        p.open_cover_window(&b1);
        let t = texts(&ctx, &mut p);
        has(&t, &["アートワーク", "アートワークを変更…", "アルバムを表示", "閉じる"], "the Cover window");
        p.cover_win = None;
        p.go(Page::NowPlaying);
        p.engine.stop();
        for (page, want) in [
            (Page::RecentlyPlayed, vec!["再生日時", "今日 ", "履歴を消去…"]),
            (Page::Stats, vec!["詳細"]),
            (Page::StatsDetails, vec!["合計", "時間帯別の再生時間（分）", "曜日別の再生時間（分）", "月", "トップソング", "回再生"]),
            (Page::Library, vec!["今年は"]),
        ] {
            p.go(page.clone());
            let t = texts(&ctx, &mut p);
            has(&t, &want, &format!("{page:?} after playing"));
        }

        // a playlist with a song whose file is gone
        p.apply_name(NameAction::NewPlaylist(vec![a1.clone(), "/gone/song.flac".to_string()]), "Road Trip").unwrap();
        let pid = p.state.playlists[0].id.clone();
        p.go(Page::Playlist(pid.clone()));
        let t = texts(&ctx, &mut p);
        has(&t, &["Road Trip", "名前を変更…", "削除…", "ライブラリにありません", "2曲、"], "a playlist");

        // search
        p.search = "lanterns".into();
        p.search_due = Some(Instant::now());
        let t = texts(&ctx, &mut p);
        assert_eq!(p.page, Page::Search);
        has(&t, &["「lanterns」の検索結果", "アルバム", "曲"], "Search");
        p.search.clear();
        p.search_due = Some(Instant::now());
        frame(&ctx, &mut p);

        // every Settings tab of the groups of settings.json (2.28: Scanning, Detection, Fixing and
        // Lyrics share one): its name, its groups' names, its rows and its buttons in Japanese
        p.go(Page::Settings);
        let tabs = crate::pages::SETTINGS_TABS.iter().enumerate().filter(|(_, (_, groups))| !groups.is_empty());
        for (i, (tab, groups)) in tabs {
            p.settings_group = i;
            let shown = realhires::i18n::tr(tab);
            assert_ne!(shown, *tab, "the tab {tab:?} has no Japanese name");
            let mut t = texts(&ctx, &mut p);
            // a long group (Library, 2.9.1) shows the button at its end only once scrolled:
            // the texts of every view of it count, and it is scrolled back to the top after
            let wheel = |dy: f32| egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            };
            let mut scrolled = 0;
            while !t.contains("このグループを初期設定に戻す") && scrolled < 20 {
                frame_with(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(800.0, 420.0))]);
                frame_with(&ctx, &mut p, vec![wheel(-200.0)]);
                scrolled += 1;
                t.push_str(&texts(&ctx, &mut p));
            }
            for _ in 0..scrolled {
                frame_with(&ctx, &mut p, vec![wheel(200.0)]);
            }
            has(&t, &[shown, "このグループを初期設定に戻す"], tab);
            for group in groups.iter().filter(|_| groups.len() > 1) {
                has(&t, &[realhires::i18n::tr(group)], group);
            }
            for group in groups.iter() {
                let more: &[&str] = match *group {
                    "Library" => &["ライブラリを今すぐ更新", "ライブラリをスキャン", "再生履歴を消去…"],
                    "Playback" => &["イコライザ…", "出力デバイスを再読み込み"],
                    "Appearance" => &["テーマ", "使用中のフォントは", "テーマフォルダを開く", "新規テーマ…", "内蔵のテーマなので変更できません"],
                    "Saved results" => &["保存されたすべての結果を削除…"],
                    "Detection" => &["品質チェックを開く"],
                    _ => &[],
                };
                has(&t, more, group);
            }
        }

        // the windows: Equalizer (both tabs), Playback info, a name and a confirmation dialog, Edit Info
        p.play_list(vec![a1.clone()], None, "Songs");
        p.engine.pause();
        p.eq_open = true;
        p.eq_tab = 0;
        let t = texts(&ctx, &mut p);
        has(&t, &["イコライザ", "プリセット", "イコライザをオン", "グラフィック", "グラフィックイコライザを使う", "プリアンプ"], "Equalizer");
        p.eq_tab = 1;
        let t = texts(&ctx, &mut p);
        has(&t, &["パラメトリックイコライザを使う", "バンドを追加", "周波数", "ゲイン"], "Equalizer, parametric");
        p.eq_open = false;
        p.open_info();
        // (2.15: with the scores the window grows for a few more frames before it reaches its size)
        for _ in 0..8 {
            frame(&ctx, &mut p);
        }
        let t = texts(&ctx, &mut p);
        has(&t, &["再生情報", "トラック", "デコーダ", "サンプリング周波数", "ヌル出力（音は出ません）", "判定", "まだチェックしていません", "コピー"], "Playback info");
        p.info = None;
        p.ask_name(tr!("New Playlist"), tr!("New Playlist"), NameAction::NewPlaylist(vec![]));
        let t = texts(&ctx, &mut p);
        has(&t, &["新規プレイリスト", "名前", "キャンセル"], "the name dialog");
        assert_eq!(p.name_dialog.as_ref().unwrap().text, "新規プレイリスト", "the proposed name is translated");
        p.name_dialog = None;
        p.confirm = Some(ConfirmAction::DeletePlaylist(pid));
        let t = texts(&ctx, &mut p);
        has(&t, &["プレイリストを削除", "プレイリスト「Road Trip」を削除しますか？", "削除"], "the confirmation");
        p.confirm = None;
        p.edit_song_info(&a2);
        run_until(&ctx, &mut p, "the tags", |p| !p.edit_info.as_ref().unwrap().reading());
        let t = texts(&ctx, &mut p);
        has(&t, &["プロパティ", "タイトル", "保存", "キャンセル"], "Properties");
        p.edit_info = None;
        frame(&ctx, &mut p);
        p.engine.stop();
        drop(p);
        realhires::i18n::set_thread_language("");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// One frame with these input events; returns the labels and rectangles of the
    /// widgets AccessKit was told about (the context menu's buttons among them).
    fn accesskit_frame(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 840.0))),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut nodes = vec![];
        if let Some(update) = &out.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let (Some(label), Some(b)) = (node.label(), node.bounds()) {
                    let rect = Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32));
                    nodes.push((label.to_string(), rect));
                }
            }
        }
        out.drop_without_applying_deltas();
        nodes
    }

    fn pointer(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }
    }

    /// Drag Up Next's row `from` of `list` with the primary button to `to` (y), in steps.
    fn drag_row(ctx: &egui::Context, p: &mut Player, list: &str, from: usize, to: f32) {
        let start = ctx.read_response(crate::upnext::row_id(list, from)).expect("an Up Next row").rect.center();
        accesskit_frame(ctx, p, vec![egui::Event::PointerMoved(start)]);
        accesskit_frame(ctx, p, vec![pointer(start, egui::PointerButton::Primary, true)]);
        accesskit_frame(ctx, p, vec![egui::Event::PointerMoved(pos2(start.x, start.y + if to < start.y { -3.0 } else { 3.0 }))]);
        assert!(ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("up-next-drag", list)))).is_none(), "a drag before 5 px");
        for y in [(start.y + to) / 2.0, to] {
            accesskit_frame(ctx, p, vec![egui::Event::PointerMoved(pos2(start.x, y))]);
        }
        assert_eq!(ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("up-next-drag", list)))), Some(from), "not dragging");
        accesskit_frame(ctx, p, vec![pointer(pos2(start.x, to), egui::PointerButton::Primary, false)]);
        frame(ctx, p);
    }

    /// Right-click Up Next's row `i` of `list` and click "Remove from Up Next" in its menu.
    fn remove_row(ctx: &egui::Context, p: &mut Player, list: &str, i: usize) {
        let at = ctx.read_response(crate::upnext::row_id(list, i)).expect("an Up Next row").rect.center();
        accesskit_frame(ctx, p, vec![egui::Event::PointerMoved(at)]);
        accesskit_frame(ctx, p, vec![pointer(at, egui::PointerButton::Secondary, true)]);
        accesskit_frame(ctx, p, vec![pointer(at, egui::PointerButton::Secondary, false)]);
        let mut item = None;
        for _ in 0..3 {
            let nodes = accesskit_frame(ctx, p, vec![]);
            item = nodes.into_iter().find(|(label, _)| label == "Remove from Up Next").map(|(_, r)| r.center());
            if item.is_some() {
                break;
            }
        }
        let item = item.expect("the right-click menu with Remove from Up Next");
        accesskit_frame(ctx, p, vec![egui::Event::PointerMoved(item)]);
        accesskit_frame(ctx, p, vec![pointer(item, egui::PointerButton::Primary, true)]);
        accesskit_frame(ctx, p, vec![pointer(item, egui::PointerButton::Primary, false)]);
        frame(ctx, p);
    }

    #[test]
    fn up_next_songs_can_be_dragged_and_removed() {
        // 2.3: in the Up Next panel and in Now Playing's Up Next view, a song is dragged to
        // another place (across the parts of Up Next) or removed with a right click, and the
        // song that follows gaplessly is set again
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-up-next-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let songs: Vec<String> = ["Dawn", "Noon", "Dusk", "Night"]
            .iter()
            .enumerate()
            .map(|(n, t)| song(&music, "Four Hours", t, "Ada Quill", "Folk", n as u32 + 1, 44_100, 20.0))
            .collect();
        let extra = song(&music, "Elsewhere", "Detour", "Ben Oak", "Folk", 1, 44_100, 20.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 5 && p.lib_rx.is_none());
        p.play_list(songs.clone(), Some(&songs[0]), "Four Hours");
        p.engine.pause(); // the song must not end while the rows are dragged
        p.queue_songs(std::slice::from_ref(&extra), true);
        p.show_up_next = true;
        frame(&ctx, &mut p);
        frame(&ctx, &mut p);
        let up = |p: &Player| p.queue.as_ref().unwrap().up_next(10);
        assert_eq!(up(&p), vec![extra.clone(), songs[1].clone(), songs[2].clone(), songs[3].clone()]);
        assert_eq!(p.engine.next_path(), Some(extra.clone()));
        let row = |i: usize| ctx.read_response(crate::upnext::row_id("panel", i)).expect("an Up Next row").rect;

        // drag "Night" (a song of the list, row 3) to the top, before the queued song: it is queued too
        let to = row(0).top() + 3.0;
        drag_row(&ctx, &mut p, "panel", 3, to);
        assert_eq!(up(&p), vec![songs[3].clone(), extra.clone(), songs[1].clone(), songs[2].clone()]);
        assert_eq!(p.queue.as_ref().unwrap().queued, vec![songs[3].clone(), extra.clone()]);
        assert_eq!(p.engine.next_path(), Some(songs[3].clone()), "the gapless follower");

        // right click the queued "Detour" (row 1): Remove from Up Next
        remove_row(&ctx, &mut p, "panel", 1);
        assert_eq!(up(&p), vec![songs[3].clone(), songs[1].clone(), songs[2].clone()]);
        assert!(p.queue.as_ref().unwrap().removed.is_empty(), "a queued song is not kept out of the list");

        // Now Playing's Up Next view does the same
        p.show_up_next = false;
        p.go(Page::NowPlaying);
        p.set_np_tab(NpTab::UpNext);
        frame(&ctx, &mut p);
        frame(&ctx, &mut p);
        assert_eq!(p.np_hits.up_next, up(&p));
        let np_row = |i: usize| ctx.read_response(crate::upnext::row_id("now-playing", i)).expect("a row").rect;
        let to = np_row(2).bottom() - 3.0;
        drag_row(&ctx, &mut p, "now-playing", 0, to); // "Night" back after "Dusk", into the list
        assert_eq!(up(&p), vec![songs[1].clone(), songs[2].clone(), songs[3].clone()]);
        assert!(p.queue.as_ref().unwrap().queued.is_empty());
        assert_eq!(p.engine.next_path(), Some(songs[1].clone()));
        remove_row(&ctx, &mut p, "now-playing", 0); // "Noon"
        assert_eq!(up(&p), vec![songs[2].clone(), songs[3].clone()]);
        assert_eq!(p.engine.next_path(), Some(songs[2].clone()));
        // building the order again (a new shuffle mode) leaves the removed song out
        p.set_shuffle("off");
        assert_eq!(up(&p), vec![songs[2].clone(), songs[3].clone()]);
        assert!(p.queue.as_ref().unwrap().removed.contains(&songs[1]));
        // starting the list again brings it back
        p.play_list(songs.clone(), Some(&songs[0]), "Four Hours");
        assert_eq!(up(&p), songs[1..].to_vec());
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn up_next_26_remove_with_the_x_and_clear() {
        // 2.6 (1h): at 1024 x 768, in English and Japanese, the row of Up Next under the pointer
        // (the panel's and Now Playing's) has an × at its right that removes that song, and Clear
        // at the top takes every song out after asking (Cancel keeps them); the song playing goes
        // on, nothing follows it gaplessly afterwards, and Clear is greyed out with nothing to come
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-up-next-26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let songs: Vec<String> = ["Dawn", "Noon", "Dusk", "Night"]
            .iter()
            .enumerate()
            .map(|(n, t)| song(&music, "Four Hours", t, "Ada Quill", "Folk", n as u32 + 1, 44_100, 20.0))
            .collect();
        let extra = song(&music, "Elsewhere", "Detour", "Ben Oak", "Folk", 1, 44_100, 20.0);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 5 && p.lib_rx.is_none());
        let up = |p: &Player| p.queue.as_ref().unwrap().up_next(10);
        let away = pos2(1000.0, 760.0);
        for lang in ["en", "日本語"] {
            realhires::i18n::set_thread_language(lang);
            for list in ["panel", "now-playing"] {
                p.play_list(songs.clone(), Some(&songs[0]), "Four Hours");
                p.engine.pause();
                p.queue_songs(std::slice::from_ref(&extra), true);
                if list == "panel" {
                    p.go(Page::Library);
                    p.show_up_next = true;
                } else {
                    p.show_up_next = false;
                    p.go(Page::NowPlaying);
                    p.set_np_tab(NpTab::UpNext);
                }
                small_frame(&ctx, &mut p, vec![egui::Event::PointerMoved(away)]);
                small_frame(&ctx, &mut p, vec![]);
                assert_eq!(up(&p), vec![extra.clone(), songs[1].clone(), songs[2].clone(), songs[3].clone()], "{lang} {list}");
                let row = |i: usize| ctx.read_response(crate::upnext::row_id(list, i)).expect("an Up Next row").rect;
                // no × without the pointer on a row; the pointer on row 2 shows its ×, inside the row and the screen
                assert!(ctx.read_response(crate::upnext::remove_id(list, 2)).is_none(), "{lang} {list}: an × without the pointer");
                let r2 = row(2);
                small_frame(&ctx, &mut p, vec![egui::Event::PointerMoved(r2.center())]);
                small_frame(&ctx, &mut p, vec![]);
                let x = ctx.read_response(crate::upnext::remove_id(list, 2)).expect("the × of the row under the pointer").rect;
                assert!(r2.contains_rect(x) && x.right() <= 1024.0, "{lang} {list}: the × {x:?} outside its row {r2:?}");
                assert!(ctx.read_response(crate::upnext::remove_id(list, 1)).is_none(), "{lang} {list}: an × on another row");
                // a click on it removes "Dusk" only, and the song playing stays
                click_at(&ctx, &mut p, x.center(), egui::PointerButton::Primary);
                assert_eq!(up(&p), vec![extra.clone(), songs[1].clone(), songs[3].clone()], "{lang} {list}");
                assert_eq!(p.queue.as_ref().unwrap().current(), Some(songs[0].as_str()));
                assert!(p.confirm.is_none(), "{lang} {list}: the × asks nothing");
                // Clear asks first; Cancel keeps Up Next
                let clear = |p: &mut Player| {
                    small_frame(&ctx, p, vec![]);
                    let r: Rect = ctx.data(|d| d.get_temp(crate::upnext::clear_id(list))).expect("Up Next's Clear");
                    assert!(r.right() <= 1024.0 && r.bottom() <= 768.0, "{list}: Clear off the screen at {r:?}");
                    click_at(&ctx, p, r.center(), egui::PointerButton::Primary);
                    r
                };
                let at = clear(&mut p);
                assert_eq!(p.confirm, Some(ConfirmAction::ClearUpNext(3)), "{lang} {list}");
                let nodes = small_frame(&ctx, &mut p, vec![]);
                assert!(nodes.iter().any(|(l, _)| l == realhires::i18n::tr("Clear Up Next")), "{lang} {list}: the question's title");
                click_label(&ctx, &mut p, realhires::i18n::tr("Cancel"));
                assert!(p.confirm.is_none());
                assert_eq!(up(&p).len(), 3, "{lang} {list}: Cancel cleared Up Next");
                clear(&mut p);
                let button = small_frame(&ctx, &mut p, vec![])
                    .into_iter()
                    .find(|(l, r)| l == realhires::i18n::tr("Clear") && r.center() != at.center())
                    .map(|(_, r)| r)
                    .expect("the question's Clear");
                click_at(&ctx, &mut p, button.center(), egui::PointerButton::Primary);
                assert!(p.confirm.is_none(), "{lang} {list}");
                assert!(up(&p).is_empty(), "{lang} {list}: Up Next after Clear");
                assert_eq!(p.queue.as_ref().unwrap().current(), Some(songs[0].as_str()), "{lang} {list}: the song playing");
                assert_eq!(p.engine.next_path(), None, "{lang} {list}: a song still follows gaplessly");
                // with nothing to come, Clear asks nothing
                clear(&mut p);
                assert!(p.confirm.is_none(), "{lang} {list}: Clear with an empty Up Next");
            }
        }
        realhires::i18n::set_thread_language("en");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn equalizer_window_holds_its_content_in_japanese() {
        // 2.3: in Japanese with bit-perfect playback on (its note above the curve), every widget
        // of the Equalizer window lies inside the window, so its title bar and close button span
        // the content; the preset row wraps instead of running past the window's edge
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("日本語");
        let tmp = std::env::temp_dir().join(format!("rhr-eq-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("Music")).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let mut cfg = Settings::default();
        cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        cfg.language = "日本語".into();
        cfg.bit_perfect = true;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        realhires::i18n::set_thread_language("日本語");
        // a preset of the user's own, so that Rename… and Delete… are buttons
        p.state.eq.enabled = true;
        p.state.eq.apply_preset("Rock");
        let eq = p.state.eq.clone();
        let _ = p.state.save_eq_preset("ロック（夜）", &eq, false);
        p.eq_notes = vec!["“ロック（夜）”として読み込みました。".into()];
        p.eq_open = true;
        ctx.enable_accesskit();
        for tab in [0, 1] {
            p.eq_tab = tab;
            let shown = texts(&ctx, &mut p);
            assert!(shown.contains("ビットパーフェクト再生がオンです"), "{shown}");
            let nodes = accesskit_frame(&ctx, &mut p, vec![]);
            let (outer, content) = p.eq_rects.expect("the Equalizer window");
            assert!(
                outer.expand(0.5).contains_rect(content),
                "tab {tab}: the content {content:?} runs past the window {outer:?}"
            );
            // the title bar spans the window: its close button sits at the window's right edge,
            // to the right of every widget (in 2.2 the preset row ran about 100 px past it)
            let close = nodes.iter().find(|(l, _)| l == "Close window").map(|(_, r)| *r).expect("the close button");
            assert!(close.right() <= outer.right() + 0.5 && outer.right() - close.right() < 16.0, "tab {tab}: {close:?} in {outer:?}");
            assert!(content.right() <= close.right() + 8.0, "tab {tab}: the content {content:?} runs past the close button {close:?}");
        }
        p.on_exit();
        drop(p);
        realhires::i18n::set_thread_language("en");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// One frame at the size of the CI runners' screens (1024 x 768), with these events.
    fn small_frame(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut nodes = vec![];
        if let Some(update) = &out.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let (Some(label), Some(b)) = (node.label(), node.bounds()) {
                    nodes.push((label.to_string(), Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))));
                }
            }
        }
        out.drop_without_applying_deltas();
        nodes
    }

    /// A click (pressed, then let go in the next frame) at `at` with `button`.
    fn click_at(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, button: egui::PointerButton) {
        small_frame(ctx, p, vec![egui::Event::PointerMoved(at)]);
        small_frame(ctx, p, vec![pointer(at, button, true)]);
        small_frame(ctx, p, vec![pointer(at, button, false)]);
        small_frame(ctx, p, vec![egui::Event::PointerMoved(pos2(1000.0, 760.0))]);
    }

    /// Click the menu entry (or button) AccessKit calls `label`.
    fn click_label(ctx: &egui::Context, p: &mut Player, label: &str) {
        let mut at = None;
        for _ in 0..3 {
            at = small_frame(ctx, p, vec![]).into_iter().find(|(l, _)| l == label).map(|(_, r)| r.center());
            if at.is_some() {
                break;
            }
        }
        let at = at.unwrap_or_else(|| panic!("no {label}"));
        click_at(ctx, p, at, egui::PointerButton::Primary);
    }

    fn enter(ctx: &egui::Context, p: &mut Player) {
        let key = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        small_frame(ctx, p, vec![key]);
        small_frame(ctx, p, vec![]);
    }

    #[test]
    fn custom_tabs_folder_pages_window_and_files() {
        // 2.3: the tabs folder read at start (a file that is not a tab is named), the sidebar's
        // Tabs and the Library page's entries, a tab's page and its "…" menu, Now Playing's back
        // link naming the tab, New Tab… with rules (the live count, errors that keep the window
        // open, a taken name), Edit Tab… renaming the tab and its file, a tab on likes, the
        // sidebar's right-click menu with Delete Tab…, Import tab…, a dropped tab file, files
        // copied into the folder, the window at 1024 x 768, and the texts in Japanese
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-tabs-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let tabs = tmp.join("tabs");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, &tabs);
        use realhires::smarttabs;
        let a1 = song(&music, "Paper Lanterns", "Lanterns Over Water", "Mira Calloway", "Pop", 1, 44_100, 2.0);
        let a2 = song(&music, "Paper Lanterns", "Paper in the Rain", "Mira Calloway", "Pop", 2, 44_100, 2.0);
        let b1 = song(&music, "Harbour Lights", "Tidewater", "The Northern Quay", "Jazz", 1, 96_000, 2.0);
        std::fs::create_dir_all(&tabs).unwrap();
        std::fs::write(tabs.join("Hi-Res.json"), smarttabs::tab_text(&smarttabs::templates()[0]).unwrap()).unwrap();
        std::fs::write(tabs.join("notes.json"), "{not a tab").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false; // (as in the other tests: nothing changes the pages meanwhile)
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.lib_rx.is_none());
        assert_eq!(p.tab_names(), vec!["Hi-Res".to_string()]);
        assert_eq!(p.tab_problems, vec![("notes.json".to_string(), "This file is not a tab of Universal Music Player.".to_string())]);
        // the Library page lists the tab after its twenty entries (2.9: Song Map, 2.13: Network,
        // 2.28: Audiobooks and Instrumental), the sidebar under "Tabs"
        let entries = p.library_entries();
        assert_eq!(entries.len(), 21);
        let last = entries.last().unwrap();
        assert_eq!((last.name.as_str(), last.count.as_str(), &last.page), ("Hi-Res", "1 song", &Page::Tab("Hi-Res".into())));
        // (2.9: with the Song Map the tab's row reaches the foot of a 768-pixel sidebar, and 2.28's
        // Audiobooks and Instrumental push the "Tabs" heading below it: scroll the sidebar first)
        small_frame(&ctx, &mut p, vec![]);
        small_frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(110.0, 400.0))]);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        small_frame(&ctx, &mut p, vec![wheel]);
        for _ in 0..20 {
            small_frame(&ctx, &mut p, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("Tabs\n") && shown.contains("New Tab…") && shown.contains("Hi-Res\n1 song"), "{shown}");
        // a click on the sidebar's tab opens its page
        let row = p.tab_hits.sidebar.iter().find(|(n, _)| n == "Hi-Res").map(|(_, r)| r.center()).expect("the sidebar's tab");
        click_at(&ctx, &mut p, row, egui::PointerButton::Primary);
        let shown = texts(&ctx, &mut p);
        // (missed once on CI, on 2026-12-25, and never here: then this names what was in the way)
        assert_eq!(p.page, Page::Tab("Hi-Res".into()), "a question open: {}, the row at {row:?}, now {:?}: {shown}", p.confirm.is_some(), p.tab_hits.sidebar);
        assert!(shown.contains("1 song, 0 minutes") && shown.contains("Tidewater"), "{shown}");
        assert!(!shown.contains("Paper in the Rain"));
        assert_eq!(p.page_songs(), vec![b1.clone()]);
        // its "…": Edit Tab…, Export Tab…, Delete Tab…
        small_frame(&ctx, &mut p, vec![]);
        let more = p.tab_hits.more.expect("the … button").center();
        click_at(&ctx, &mut p, more, egui::PointerButton::Primary);
        let labels: Vec<String> = small_frame(&ctx, &mut p, vec![]).into_iter().map(|(l, _)| l).collect();
        for want in ["Edit Tab…", "Export Tab…", "Delete Tab…", "Colour Label"] {
            assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
        }
        click_label(&ctx, &mut p, "Edit Tab…");
        assert_eq!(p.tab_win.as_ref().and_then(|w| w.old.as_ref()).map(|t| t.name.as_str()), Some("Hi-Res"));
        p.tab_win = None;
        // play from the tab: Now Playing's back link names it
        let list = p.tab_list("Hi-Res");
        p.play_list(list.to_vec(), Some(&b1), "Hi-Res");
        p.engine.pause();
        p.go(Page::NowPlaying);
        assert_eq!(p.back_label().as_deref(), Some("Hi-Res"));
        p.go_back();

        // New Tab… from the sidebar, which scrolls at this height (2.5: For You is one more entry)
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        small_frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(100.0, 400.0)), wheel]);
        for _ in 0..30 {
            small_frame(&ctx, &mut p, vec![]);
        }
        let new_tab = p.tab_hits.new_tab.expect("New Tab…").center();
        click_at(&ctx, &mut p, new_tab, egui::PointerButton::Primary);
        let w = p.tab_win.as_mut().expect("the tab window");
        assert!(w.old.is_none() && w.name == "New Tab" && w.rules.is_empty());
        w.name = "Pop".into();
        w.add_rule();
        w.set_field(0, "genre");
        w.rules[0].rule.op = "is".into();
        w.rules[0].text = "pop".into();
        small_frame(&ctx, &mut p, vec![]);
        assert_eq!(p.tab_win.as_ref().unwrap().count, Some(2));
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("New Tab") && shown.contains("2 songs match") && shown.contains("Genre"), "{shown}");
        // the window fits the screen of the CI runners
        small_frame(&ctx, &mut p, vec![]);
        let win = p.tab_hits.window.expect("the window's rectangle");
        assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0)).contains_rect(win), "{win:?}");
        // a value of the wrong kind, then a taken name: the window stays open with the message
        let w = p.tab_win.as_mut().unwrap();
        w.add_rule();
        w.set_field(1, "year");
        w.rules[1].text = "two thousand".into();
        enter(&ctx, &mut p);
        assert_eq!(p.tab_win.as_ref().map(|w| w.error.as_str()), Some("Rule 2: the value of “Year” must be a number."));
        let w = p.tab_win.as_mut().unwrap();
        w.rules.remove(1);
        w.name = "hi-res".into();
        enter(&ctx, &mut p);
        assert_eq!(p.tab_win.as_ref().map(|w| w.error.as_str()), Some("You already have a tab called “hi-res”."));
        p.tab_win.as_mut().unwrap().name = "Pop".into();
        enter(&ctx, &mut p);
        assert!(p.tab_win.is_none());
        assert!(tabs.join("Pop.json").is_file());
        assert_eq!(p.page, Page::Tab("Pop".into()));
        assert_eq!(p.tab_list("Pop").to_vec(), vec![a1.clone(), a2.clone()]);
        // Edit Tab…: renamed; the file, the page and Back follow
        p.go(Page::Library);
        p.go(Page::Tab("Pop".into()));
        p.go(Page::Albums);
        p.set_label("tab", "Pop", Some("#34c759")); // a colour label, which follows the name
        p.edit_tab("Pop");
        let w = p.tab_win.as_mut().unwrap();
        w.name = "Pop songs".into();
        w.descending = true;
        enter(&ctx, &mut p);
        assert!(tabs.join("Pop songs.json").is_file() && !tabs.join("Pop.json").exists());
        assert_eq!(p.back.last(), Some(&Page::Tab("Pop songs".into())));
        assert_eq!(p.state.label_of("tab", "Pop songs"), Some("#34c759"));
        assert_eq!(p.state.label_of("tab", "Pop"), None);
        assert_eq!(p.tab_list("Pop songs").to_vec(), vec![a2.clone(), a1.clone()], "descending by title");
        // a tab on likes follows them
        let mut loved = smarttabs::Tab::new("Loved");
        loved.rules = vec![smarttabs::new_rule("liked")];
        smarttabs::save_tab(&loved, Some(&tabs), None).unwrap();
        p.go(Page::Library); // the folder is read again
        assert!(p.tab("Loved").is_some() && p.tab_list("Loved").is_empty());
        p.toggle_like(&a1);
        assert_eq!(p.tab_list("Loved").to_vec(), vec![a1.clone()]);
        p.set_label("tab", "Loved", Some("#ff9500"));
        // the sidebar's right click: Delete Tab…, confirmed
        small_frame(&ctx, &mut p, vec![]);
        let row = p.tab_hits.sidebar.iter().find(|(n, _)| n == "Loved").map(|(_, r)| r.center()).expect("Loved");
        click_at(&ctx, &mut p, row, egui::PointerButton::Secondary);
        click_label(&ctx, &mut p, "Delete Tab…");
        assert_eq!(p.confirm, Some(ConfirmAction::DeleteTab("Loved".into())));
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("Delete the tab “Loved”? Its file is deleted from the tabs folder; the songs are not."), "{shown}");
        click_label(&ctx, &mut p, "Delete");
        assert!(p.confirm.is_none() && p.tab("Loved").is_none() && !tabs.join("Loved.json").exists());
        assert_eq!(p.state.label_of("tab", "Loved"), None, "its label went with it");
        // Export, then Import tab… (a taken name gets " 2"), and a tab file dropped onto the window
        let shared = tmp.join("shared.json");
        smarttabs::export_tab(p.tab("Pop songs").unwrap(), &shared).unwrap();
        p.import_tab_path(&shared);
        assert_eq!(p.page, Page::Tab("Pop songs 2".into()));
        assert!(tabs.join("Pop songs 2.json").is_file());
        p.import_tab_path(&tabs.join("Pop songs 2.json"));
        assert_eq!(p.scanner.info.as_ref().map(|(_, m)| m.as_str()), Some("This tab is in the tabs folder already."));
        p.scanner.info = None;
        let dropped = tmp.join("dropped.json");
        std::fs::write(&dropped, smarttabs::tab_text(&smarttabs::templates()[3]).unwrap()).unwrap();
        #[derive(Debug)]
        struct Dropped(std::path::PathBuf);
        impl egui::DroppedFile for Dropped {
            fn path(&self) -> &std::path::Path {
                &self.0
            }
            fn bytes(&self) -> Result<Vec<u8>, String> {
                std::fs::read(&self.0).map_err(|e| e.to_string())
            }
        }
        let dropped_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))),
            dropped_files: vec![Arc::new(Dropped(dropped.clone()))],
            ..Default::default()
        };
        ctx.run_ui(dropped_input, |ui| p.ui(ui)).drop_without_applying_deltas();
        assert_eq!(p.page, Page::Tab("Long songs".into()));
        assert!(p.custom_themes.is_empty(), "a tab file is not a theme");
        assert!(p.scanner.sources.is_empty(), "nor a source of the quality check");
        // a file copied into the folder appears when the Library page is shown
        let mut short = smarttabs::Tab::new("Short");
        short.rules = vec![smarttabs::Rule { field: "duration".into(), op: "<".into(), value: realhires::json::Value::Int(60) }];
        std::fs::write(tabs.join("Short.json"), smarttabs::tab_text(&short).unwrap()).unwrap();
        p.go(Page::Library);
        assert_eq!(p.tab_list("Short").len(), 3);
        // Settings → Library: the buttons, the note and the file that is not a tab
        p.settings_group = crate::pages::settings_tab_of("Library");
        p.go(Page::Settings);
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("Import tab…") && shown.contains("Open tabs folder") && shown.contains("notes.json: This file is not a tab"), "{shown}");
        // in Japanese
        realhires::i18n::set_thread_language("ja");
        p.go(Page::Tab("Pop songs".into()));
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("タブ\n") && shown.contains("新規タブ…") && shown.contains("2曲、0分"), "{shown}");
        p.new_tab();
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("新規タブ") && shown.contains("テンプレート") && shown.contains("次のすべてのルールに一致"), "{shown}");
        let names = p.tab_names();
        p.tab_win.as_mut().unwrap().apply_template(1, &names);
        let shown = texts(&ctx, &mut p);
        assert!(shown.contains("ハイレゾ") && shown.contains("音質") && shown.contains("が次と一致") && shown.contains("1曲が一致"), "{shown}");
        realhires::i18n::set_thread_language("en");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A fake LRCLIB for 1y: a thread per request, so two requests at once would be seen
    /// (`most`); "Alpha" has synced lyrics, "Broken" is refused (HTTP 400), the rest are not
    /// found; a request for the song named in `hold` waits until it is cleared.  Records the
    /// track names asked for, in order.
    struct FakeQueueServer {
        url: String,
        asked: Arc<std::sync::Mutex<Vec<String>>>,
        hold: Arc<std::sync::Mutex<String>>,
        most: Arc<std::sync::atomic::AtomicUsize>,
    }

    fn fake_queue_server() -> FakeQueueServer {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let hold = Arc::new(std::sync::Mutex::new(String::new()));
        let busy = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let (a, h, m) = (asked.clone(), hold.clone(), most.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let (asked, hold, busy, most) = (a.clone(), h.clone(), busy.clone(), m.clone());
                std::thread::spawn(move || {
                    let mut req = vec![];
                    let mut buf = [0u8; 1024];
                    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => req.extend_from_slice(&buf[..n]),
                        }
                    }
                    let n = busy.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(n, Ordering::SeqCst);
                    let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
                    let name = line
                        .split("track_name=")
                        .nth(1)
                        .unwrap_or("")
                        .split(['&', ' '])
                        .next()
                        .unwrap_or("")
                        .replace(['+'], " ")
                        .replace("%20", " ");
                    asked.lock().unwrap().push(name.clone());
                    while !name.is_empty() && *hold.lock().unwrap() == name {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    std::thread::sleep(Duration::from_millis(3));
                    let (status, body) = match name.as_str() {
                        "Alpha" => ("200 OK", r#"{"id": 1, "trackName": "Alpha", "artistName": "Band", "albumName": "Scan", "duration": 2.0, "instrumental": false, "plainLyrics": "la", "syncedLyrics": "[00:01.00] la"}"#),
                        "Broken" => ("400 Bad Request", r#"{"message": "refused on purpose"}"#),
                        _ => ("404 Not Found", r#"{"message": "Failed to find specified track"}"#),
                    };
                    busy.fetch_sub(1, Ordering::SeqCst); // before the answer: the client may ask again at once
                    let _ = write!(
                        s,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        FakeQueueServer { url, asked, hold, most }
    }

    /// 2.5.9: "Check new songs when the app starts" with "Download lyrics while scanning" asked
    /// LRCLIB for every song of the library at every start (a new version is started often),
    /// because the scan passed the songs answered from saved results to the lyrics worker too.
    /// Now a song answered from its saved result goes only when its lyrics were never looked
    /// up for its file as it is: the next start asks for no song but the one that failed, and
    /// a new song added later is asked for.
    #[test]
    fn start_up_check_asks_lrclib_only_for_songs_not_looked_up_yet() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-startlyrics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
        let server = fake_queue_server();
        // found, not found, one with an .lrc (skipped), one refused (failed)
        let music = tmp.join("Music");
        let alpha = song(&music, "Scan", "Alpha", "Band", "Pop", 1, 44_100, 2.0);
        song(&music, "Scan", "Beta", "Band", "Pop", 2, 44_100, 2.0);
        let gamma = song(&music, "Scan", "Gamma", "Band", "Pop", 3, 44_100, 2.0);
        song(&music, "Scan", "Broken", "Band", "Pop", 4, 44_100, 2.0);
        std::fs::write(realhires::lyrics::sidecar(&gamma, ".lrc"), "[00:01.00] old\n").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.scan_library_on_start = true;
        cfg.lyrics_while_scanning = true;
        cfg.lyrics_server = server.url.clone();
        cfg.lyrics_search = false;
        cfg.analyse_moods = false;
        cfg.jobs = 1;
        realhires::settings::save(&cfg, None).unwrap();
        let asked = |name: &str| server.asked.lock().unwrap().iter().filter(|n| *n == name).count();
        // one start of the app: the library update, its check and the check's lyrics (until
        // the songs looked up are remembered: the last answer arrives just after the count)
        let start = |songs: usize, known: usize| {
            let ctx = egui::Context::default();
            let mut p = Player::new(&ctx, cfg.clone(), vec![]);
            assert!(p.check_after_update, "the check follows the library update");
            // (can_refresh(): saved results can arrive while the folder is still being listed)
            run_until(&ctx, &mut p, "the check at start-up", |p| {
                p.lib_rx.is_none() && !p.check_after_update && p.scanner.can_refresh() && p.scanner.results.len() == songs
            });
            run_until(&ctx, &mut p, "the check's lyrics", |p| {
                p.scanner.scan_lyrics_counts().is_none_or(|c| c.left == 0)
                    && p.scanner.store.as_ref().is_some_and(|st| st.lyrics_looked_up().len() == known)
            });
            let counts = p.scanner.scan_lyrics_counts();
            p.on_exit();
            drop(p);
            counts.map(|c| (c.total, c.saved, c.not_found))
        };

        // the first start looks every song up
        assert_eq!(start(4, 3), Some((4, 1, 1)));
        assert_eq!([asked("Alpha"), asked("Beta"), asked("Gamma"), asked("Broken")], [1, 1, 0, 1]);
        assert!(std::path::Path::new(&realhires::lyrics::sidecar(&alpha, ".lrc")).is_file());
        // the next start: every song is answered from its saved result, and only the song that
        // failed is looked up again (the one that was not found is not asked for at every start)
        assert_eq!(start(4, 3), Some((1, 0, 0)));
        assert_eq!([asked("Alpha"), asked("Beta"), asked("Gamma"), asked("Broken")], [1, 1, 0, 2]);
        // a new song is analysed and looked up; the rest stay as they are
        song(&music, "Scan", "Delta", "Band", "Pop", 5, 44_100, 2.0);
        assert_eq!(start(5, 4), Some((2, 0, 1)));
        assert_eq!([asked("Alpha"), asked("Beta"), asked("Delta"), asked("Broken")], [1, 1, 1, 3]);
        // without the failing song, a start asks LRCLIB nothing at all
        server.asked.lock().unwrap().clear();
        let broken = realhires::paths::abspath(&music.join("Scan").join("04 Broken.flac").to_string_lossy());
        std::fs::remove_file(&broken).unwrap();
        assert_eq!(start(4, 4), None, "no lyrics download at all");
        assert!(server.asked.lock().unwrap().is_empty(), "{:?}", server.asked.lock().unwrap());
        assert_eq!(server.most.load(std::sync::atomic::Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.6 (1y): Get lyrics is never refused for the scan's lyrics download: the scan's batch
    /// pauses after its song, the user's songs go first through the same client (one request
    /// at a time), then the batch carries on; the sidebar shows its progress on every page
    /// with × that stops only the lyrics; the count reaches zero with songs skipped, failed
    /// and without tags, and Get lyrics right after the scan starts at once.
    #[test]
    fn lyrics_queue_26_get_lyrics_goes_first_and_the_sidebar_shows_and_stops_the_scans_lyrics() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-1y-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
        let server = fake_queue_server();
        // the scan's songs: found, not found, one with an .lrc (skipped), one refused (failed), one untagged
        let scan_dir = tmp.join("Scan");
        let alpha = song(&tmp, "Scan", "Alpha", "Band", "Pop", 1, 44_100, 2.0);
        let _beta = song(&tmp, "Scan", "Beta", "Band", "Pop", 2, 44_100, 2.0);
        let gamma = song(&tmp, "Scan", "Gamma", "Band", "Pop", 3, 44_100, 2.0);
        let broken = song(&tmp, "Scan", "Broken", "Band", "Pop", 4, 44_100, 2.0);
        std::fs::write(realhires::lyrics::sidecar(&gamma, ".lrc"), "[00:01.00] old\n").unwrap();
        let untagged = scan_dir.join("05 untagged.flac").to_string_lossy().into_owned();
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=500:sample_rate=44100:duration=2", &untagged]);
        // the user's songs, elsewhere
        let mine = |title: &str, n: u32| song(&tmp, "Mine", title, "Me", "Pop", n, 44_100, 2.0);
        let (u1, u2, u3) = (mine("Mine One", 1), mine("Mine Two", 2), mine("Mine Three", 3));
        let mut cfg = Settings::default();
        cfg.lyrics_while_scanning = true;
        cfg.lyrics_server = server.url.clone();
        cfg.lyrics_search = false;
        cfg.analyse_moods = false;
        cfg.jobs = 1; // the scan answers the songs in the list's order
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        // the app's one worker, with its clients counted
        let clients = Arc::new(AtomicUsize::new(0));
        let made = clients.clone();
        p.scanner.lyrics_queue = realhires::lyricsqueue::LyricsQueue::with_client(Box::new(move |s| {
            made.fetch_add(1, Ordering::SeqCst);
            realhires::lyrics::LrclibClient::new(s)
        }));
        let asked = |name: &str| server.asked.lock().unwrap().iter().filter(|n| *n == name).count();

        // a scan whose lyrics download is held at its first song (Alpha, the first song in the list)
        *server.hold.lock().unwrap() = "Alpha".into();
        p.scanner.add_source(&scan_dir.to_string_lossy());
        p.scanner.start_scan(None, false);
        run_until(&ctx, &mut p, "the scan and Alpha's lookup", |p| {
            !p.scanner.scanning && p.scanner.scan_lyrics_counts().is_some_and(|c| c.total == 5) && asked("Alpha") == 1
        });
        assert!(p.scanner.status.ends_with("Lyrics: 0 saved, 0 not found, 5 to go"), "{}", p.scanner.status);
        // on any page: the row with its × at the bottom of the sidebar
        p.go(Page::Library);
        frame(&ctx, &mut p);
        let progress = p.scanner.lyrics_progress().unwrap();
        assert_eq!((progress.text.as_str(), progress.stop), ("Downloading lyrics: 0 of 5", true));
        let (text_rect, x_rect) = p.lyrics_row_hits.expect("the lyrics row");
        let x_rect = x_rect.expect("its ×");
        assert!(text_rect.right() <= x_rect.left() + 1.0 && x_rect.right() <= p.layout_ui.sidebar_rect.expect("the sidebar").right() + 1.0, "{text_rect:?} {x_rect:?}");

        // Get lyrics right away: not refused, and the scan's songs wait for it
        p.get_lyrics(vec![u1.clone(), u2.clone()]);
        assert!(p.scanner.info.is_none(), "{:?}", p.scanner.info);
        assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running), "the download started at once");
        frame(&ctx, &mut p);
        assert_eq!(p.scanner.lyrics_progress().unwrap().text, "Downloading lyrics: 0 of 5 (paused for your songs)");
        server.hold.lock().unwrap().clear();
        run_until(&ctx, &mut p, "the user's songs and the scan's", |p| {
            p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running)
                && p.scanner.scan_lyrics_counts().is_some_and(|c| c.left == 0)
        });
        let names = server.asked.lock().unwrap().clone();
        assert_eq!(names[..3], ["Alpha", "Mine One", "Mine Two"], "the song in flight, then the user's: {names:?}");
        let mut rest = names[3..].to_vec();
        rest.sort();
        assert_eq!(rest, ["Beta", "Broken"], "then the scan's (Gamma skipped, the untagged song never asked): {names:?}");
        assert_eq!(server.most.load(Ordering::SeqCst), 1, "never two requests at once");
        assert_eq!(clients.load(Ordering::SeqCst), 1, "one LRCLIB client for both");
        let c = p.scanner.scan_lyrics_counts().unwrap();
        assert_eq!((c.total, c.done, c.left, c.saved, c.not_found), (5, 5, 0, 1, 1), "{c:?}");
        assert!(std::path::Path::new(&realhires::lyrics::sidecar(&alpha, ".lrc")).is_file());
        assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().outcomes.len(), 2);
        frame(&ctx, &mut p);
        assert!(p.scanner.status.ends_with("Lyrics: 1 saved, 1 not found"), "no songs left: {}", p.scanner.status);
        let progress = p.scanner.lyrics_progress().unwrap();
        assert_eq!((progress.text.as_str(), progress.stop), ("Lyrics: 1 saved, 1 not found", false));
        // 2.6 (1s): the window's summary and the scan's, the window's at the bottom; neither has ×
        let jobs = p.jobs();
        assert_eq!(jobs.iter().map(|j| (j.kind, j.is_note())).collect::<Vec<_>>(), [(crate::jobs::JobKind::Lyrics, true), (crate::jobs::JobKind::ScanLyrics, true)]);
        assert!(p.job_hits.rows.first().is_some_and(|r| r.2.is_none()) && p.job_hits.more.is_some(), "the summaries have no ×");
        // and Get lyrics at once after the scan with songs skipped and failed
        p.get_lyrics(vec![u3.clone()]);
        assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running));
        run_until(&ctx, &mut p, "Mine Three", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running));
        assert_eq!(asked("Mine Three"), 1);
        p.scanner.lyrics_win = None;

        // × stops only the lyrics: a new scan (its batch held at Beta), then the ×
        *server.hold.lock().unwrap() = "Beta".into();
        p.scanner.start_scan(None, true);
        run_until(&ctx, &mut p, "Beta's lookup", |p| asked("Beta") == 2);
        p.go(Page::Settings);
        frame(&ctx, &mut p);
        let x = p.lyrics_row_hits.and_then(|(_, x)| x).expect("the × on another page");
        let pressed = Instant::now();
        click(&ctx, &mut p, x.center());
        let c = p.scanner.scan_lyrics_counts().unwrap();
        assert!(c.stopped, "{c:?}");
        let progress = p.scanner.lyrics_progress().unwrap();
        assert!(!progress.stop && progress.text.starts_with("Lyrics: "), "{progress:?}");
        server.hold.lock().unwrap().clear();
        run_until(&ctx, &mut p, "the scan's end", |p| !p.scanner.scanning && p.scanner.scan_lyrics_counts().is_some_and(|c| c.left == 0));
        assert!(p.scanner.status.starts_with("Finished"), "the scan was not stopped: {}", p.scanner.status);
        assert_eq!(asked("Broken"), 1, "nothing of the stopped download after its song in flight");
        assert_eq!(server.most.load(Ordering::SeqCst), 1);
        // the summary goes a few seconds after the ×
        while p.lyrics_row_hits.is_some() {
            assert!(pressed.elapsed() < Duration::from_secs(30), "the row stays");
            frame(&ctx, &mut p);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(pressed.elapsed() >= crate::app::LYRICS_SUMMARY, "{:?}", pressed.elapsed());

        // Japanese
        realhires::i18n::set_thread_language("ja");
        assert_eq!(tr!("Downloading lyrics: {done} of {total}", done = "1", total = "2"), "歌詞をダウンロード中：2曲中1曲");
        realhires::i18n::set_thread_language("en");
        let _ = broken;
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
