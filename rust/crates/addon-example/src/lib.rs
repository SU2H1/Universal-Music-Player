//! An example add-on for Universal Music Player (2.7, issue #13 item 6), written with the
//! `ump-addon` kit: **Copy title and artist** in a song's menu puts "Title – Artist" of the
//! chosen songs on the clipboard, and it counts the songs played while it runs, which its
//! command **How many songs played?** tells.  Its page (2.56), in the sidebar and on the Library
//! page, finds songs by their title, artist or album and plays them.  Build it with
//! `cargo build --release -p ump-addon-example` and install the library it makes
//! (`target/release/libump_song_info.so`, `libump_song_info.dylib` or `ump_song_info.dll`)
//! with Settings → Add-ons → Install from file….

use ump_addon::json::{self, obj, Value};
use ump_addon::{export_addon, Addon, Host, LOG_INFO, LOG_WARNING};

/// The most songs the page lists.
const LISTED: usize = 200;

struct SongInfo {
    host: Host,
    separator: String,
    played: u64,
    /// what is typed in the page's field
    words: String,
}

impl SongInfo {
    /// Asks the player for something, and gives its answer (None: it could not).
    fn ask(&self, request: Vec<(&str, Value)>) -> Option<Value> {
        let answer = self.host.call(&obj(request).to_string()).and_then(|a| json::parse(&a))?;
        let why = answer.str_of("error");
        if !why.is_empty() {
            self.host.log(LOG_WARNING, why); // (a player before 2.56 does not know these requests)
            return None;
        }
        Some(answer)
    }

    /// The page as it is now: a field, and the songs that hold what was typed there.
    fn page(&self) -> String {
        let request = vec![
            ("call", "library".into()),
            ("of", "songs".into()),
            ("query", self.words.as_str().into()),
            ("sort", "title".into()),
            ("count", (LISTED as f64).into()),
        ];
        let found = self.ask(request).unwrap_or(Value::Null);
        let songs = found.get("items").map(Value::as_array).unwrap_or(&[]);
        let row = |s: &Value| {
            obj(vec![
                ("key", s.str_of("path").into()),
                ("title", s.str_of("title").into()),
                ("line", s.str_of("artist").into()),
                ("song", s.str_of("path").into()),
            ])
        };
        let total = found.get("total").and_then(Value::as_f64).unwrap_or(0.0);
        let controls = Value::Arr(vec![
            obj(vec![("kind", "field".into()), ("key", "words".into()), ("value", self.words.as_str().into()), ("hint", "Title, artist or album".into())]),
            obj(vec![("kind", "text".into()), ("style", "weak".into()), ("text", format!("{total} song(s). A double click plays one.").into())]),
            obj(vec![("kind", "list".into()), ("key", "songs".into()), ("rows", Value::Arr(songs.iter().map(row).collect()))]),
        ]);
        obj(vec![("page", obj(vec![("title", "Find a song".into()), ("controls", controls)]))]).to_string()
    }

    /// What the user did on the page.
    fn input(&mut self, m: &Value) -> Option<String> {
        let value = m.get("value")?;
        match m.str_of("key") {
            "words" => {
                self.words = value.as_str()?.to_string();
                Some(self.page())
            }
            "songs" if value.str_of("do") == "open" => {
                let songs = Value::Arr(vec![value.str_of("row").into()]);
                self.ask(vec![("call", "play_songs".into()), ("songs", songs)]);
                None
            }
            _ => None,
        }
    }
}

impl Addon for SongInfo {
    fn info(&self) -> String {
        r#"{
            "id": "example.song-info",
            "name": "Song info (example)",
            "version": "1.1",
            "author": "Universal Music Player",
            "description": "Copies the title and artist of songs, and counts the songs played. An example of an add-on.",
            "homepage": "https://github.com/SU2H1/Universal-Music-Player",
            "page": true,
            "icon": "note",
            "follows": ["library"],
            "commands": [
                {"id": "copy", "title": "Copy title and artist", "for": ["songs", "albums", "playlists"]},
                {"id": "count", "title": "How many songs played?"}
            ],
            "settings": [
                {"key": "separator", "label": "Separator", "kind": "text", "default": " – "}
            ]
        }"#
        .to_string()
    }

    fn handle(&mut self, message: &str) -> Option<String> {
        let m = json::parse(message)?;
        match m.str_of("type") {
            "start" | "settings" => {
                if let Some(sep) = m.get("settings").and_then(|s| s.get("separator")).and_then(Value::as_str) {
                    self.separator = sep.to_string();
                }
                None
            }
            "playback" if m.str_of("state") == "playing" => {
                self.played += 1;
                self.host.log(LOG_INFO, &format!("now playing: {}", m.get("song").map(|s| s.str_of("title")).unwrap_or("")));
                None
            }
            "command" if m.str_of("id") == "copy" => {
                let lines: Vec<String> = m
                    .get("songs")
                    .map(|v| v.as_array().iter().map(|s| format!("{}{}{}", s.str_of("title"), self.separator, s.str_of("artist"))).collect())
                    .unwrap_or_default();
                let n = lines.len();
                Some(obj(vec![("clipboard", lines.join("\n").into()), ("notice", format!("Copied {n} song(s).").into())]).to_string())
            }
            "command" if m.str_of("id") == "count" => {
                let playing = self.host.call(r#"{"call": "now_playing"}"#).and_then(|a| json::parse(&a));
                let title = playing.as_ref().and_then(|p| p.get("song")).map(|s| s.str_of("title").to_string()).unwrap_or_default();
                let mut text = format!("{} song(s) played since the add-on started.", self.played);
                if !title.is_empty() {
                    text.push_str(&format!(" Playing now: {title}."));
                }
                Some(obj(vec![("notice", text.into())]).to_string())
            }
            // the page was opened, or a song came or went while it is open
            "page" if m.str_of("event") == "open" => Some(self.page()),
            "changed" => Some(self.page()),
            "input" => self.input(&m),
            _ => None,
        }
    }
}

export_addon!(|host: Host| SongInfo { host, separator: " – ".to_string(), played: 0, words: String::new() });
