//! An example add-on for Universal Music Player (2.7, issue #13 item 6), written with the
//! `ump-addon` kit: **Copy title and artist** in a song's menu puts "Title – Artist" of the
//! chosen songs on the clipboard, and it counts the songs played while it runs, which its
//! command **How many songs played?** tells.  Build it with
//! `cargo build --release -p ump-addon-example` and install the library it makes
//! (`target/release/libump_song_info.so`, `libump_song_info.dylib` or `ump_song_info.dll`)
//! with Settings → Add-ons → Install from file….

use ump_addon::json::{self, obj, Value};
use ump_addon::{export_addon, Addon, Host, LOG_INFO};

struct SongInfo {
    host: Host,
    separator: String,
    played: u64,
}

impl Addon for SongInfo {
    fn info(&self) -> String {
        r#"{
            "id": "example.song-info",
            "name": "Song info (example)",
            "version": "1.0",
            "author": "Universal Music Player",
            "description": "Copies the title and artist of songs, and counts the songs played. An example of an add-on.",
            "homepage": "https://github.com/SU2H1/Universal-Music-Player",
            "commands": [
                {"id": "copy", "title": "Copy title and artist"},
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
            _ => None,
        }
    }
}

export_addon!(|host: Host| SongInfo { host, separator: " – ".to_string(), played: 0 });
