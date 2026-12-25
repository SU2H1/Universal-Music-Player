//! 2.54: what the address of a music video leads to (`playerstate::PlayerState::video_urls`), so
//! that the player shows it as it should be shown (the desktop app's `videowin.rs`): a video of
//! YouTube, in YouTube's player for other sites; a player that holds nothing but the video, as the
//! embed codes of other sites have; or a page with a video somewhere on it.  A site's embed code
//! (`<iframe … src="…">`, "Share → Embed") can be pasted as it is: `embedded()` takes the address
//! out of it.

/// What an address leads to.
#[derive(Clone, Debug, PartialEq)]
pub enum Video {
    /// a video of YouTube: its id, and the second it starts at
    YouTube { id: String, start: u32 },
    /// a player that shows only the video
    Player,
    /// a page
    Page,
}

/// What `url` leads to.
pub fn video(url: &str) -> Video {
    if let Some((id, start)) = youtube(url) {
        return Video::YouTube { id, start };
    }
    let Some((host, path, _)) = parts(url) else { return Video::Page };
    let own = ["player.", "embed."].iter().any(|p| host.starts_with(p));
    if own || path.split('/').any(|p| p == "embed" || p == "player.html") {
        Video::Player
    } else {
        Video::Page
    }
}

/// The page of a YouTube video, from the second `start`.
pub fn youtube_page(id: &str, start: u32) -> String {
    let from = if start > 0 { format!("&t={start}s") } else { String::new() };
    format!("https://www.youtube.com/watch?v={id}{from}")
}

/// The id of the YouTube video at `url` and the second it starts at.
fn youtube(url: &str) -> Option<(String, u32)> {
    let (host, path, query) = parts(url)?;
    let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).or_else(|| host.strip_prefix("music.")).unwrap_or(&host);
    let mut steps = path.split('/').filter(|p| !p.is_empty());
    let id = match (host, steps.next()) {
        ("youtu.be", id) => id,
        ("youtube.com", Some("watch")) => value(query, "v"),
        ("youtube.com" | "youtube-nocookie.com", Some("embed" | "shorts" | "live" | "v")) => steps.next(),
        _ => None,
    }?;
    // (an embedded playlist has "videoseries" where a video has its id)
    let is_id = id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && id != "videoseries";
    is_id.then(|| (id.to_string(), value(query, "t").or_else(|| value(query, "start")).map(seconds).unwrap_or(0)))
}

/// The host (in lower case), the path and everything after it.
fn parts(url: &str) -> Option<(String, &str, &str)> {
    let rest = &url[url.find("://")? + 3..];
    let (host, rest) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (path, query) = rest.split_at(rest.find(['?', '#']).unwrap_or(rest.len()));
    let host = host.rsplit('@').next()?.split(':').next()?;
    Some((host.to_ascii_lowercase(), path, query))
}

/// The value of `key` in what follows an address's path (`?v=…&t=…`, `#t=…`).
fn value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split(['?', '&', '#']).find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
}

/// A time of an address in seconds: `90`, `90s`, `1m30s`, `1h2m3s` (0: none of these).
fn seconds(text: &str) -> u32 {
    let (mut total, mut number) = (0u32, None);
    for c in text.chars() {
        let unit = match c {
            '0'..='9' => {
                number = Some(number.unwrap_or(0u32).saturating_mul(10).saturating_add(c as u32 - '0' as u32));
                continue;
            }
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return 0,
        };
        total = total.saturating_add(number.take().unwrap_or(0).saturating_mul(unit));
    }
    total.saturating_add(number.unwrap_or(0))
}

/// The address that an embed code shows: the `src` of its `<iframe>`; None when `text` has none.
pub fn embedded(text: &str) -> Option<String> {
    let at = text.to_ascii_lowercase().find("<iframe")?;
    let tag = &text[at + "<iframe".len()..];
    // each attribute: a name, "=", and a value in quotes
    let mut rest = tag;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() || rest.starts_with('>') {
            return None;
        }
        let name_end = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '>').unwrap_or(rest.len());
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let Some(after) = rest.strip_prefix('=') else {
            if name.is_empty() {
                return None;
            }
            continue; // (one without a value: allowfullscreen)
        };
        let after = after.trim_start();
        let value;
        (value, rest) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => after[1..].split_once(q)?,
            _ => after.split_at(after.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(after.len())),
        };
        if name.eq_ignore_ascii_case("src") {
            let url = value.trim().replace("&amp;", "&");
            return Some(if url.starts_with("//") { format!("https:{url}") } else { url });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yt(start: u32) -> Video {
        Video::YouTube { id: "dQw4w9WgXcQ".into(), start }
    }

    #[test]
    fn addresses_of_youtube_videos_254() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://youtube.com/watch?list=PL1&v=dQw4w9WgXcQ&index=2",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ#comments",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&si=abc",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "HTTPS://WWW.YOUTUBE.COM/embed/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?rel=0",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ?feature=share",
        ] {
            assert_eq!(video(url), yt(0), "{url}");
        }
        for (time, start) in [("t=90", 90), ("t=90s", 90), ("t=1m30s", 90), ("t=1h2m3s", 3723), ("start=43", 43), ("t=x", 0), ("t=", 0), ("t=99999999999", u32::MAX)] {
            assert_eq!(video(&format!("https://youtu.be/dQw4w9WgXcQ?{time}")), yt(start), "{time}");
        }
        assert_eq!(youtube_page("dQw4w9WgXcQ", 0), "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(video(&youtube_page("dQw4w9WgXcQ", 90)), yt(90));
    }

    #[test]
    fn players_and_pages_of_other_sites_254() {
        for url in [
            "https://player.vimeo.com/video/76979871?h=8272103f6e",
            "https://embed.nicovideo.jp/watch/sm9",
            "https://player.bilibili.com/player.html?bvid=BV1xx411c7mD",
            "https://geo.dailymotion.com/player.html?video=x8abc",
            "https://www.dailymotion.com/embed/video/x8abc",
            "https://www.youtube.com/embed/videoseries?list=PL1",
        ] {
            assert_eq!(video(url), Video::Player, "{url}");
        }
        for url in [
            "https://www.youtube.com/results?search_query=a+b+music+video",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/@artist",
            "https://youtu.be/",
            "https://notyoutube.com/watch?v=dQw4w9WgXcQ",
            "https://example.com/?u=https://youtu.be/dQw4w9WgXcQ",
            "https://vimeo.com/76979871",
            "https://example.com",
            "no address",
        ] {
            assert_eq!(video(url), Video::Page, "{url}");
        }
    }

    #[test]
    fn the_address_in_an_embed_code_254() {
        let youtube = r#"<iframe width="560" height="315" src="https://www.youtube.com/embed/dQw4w9WgXcQ?si=ab&amp;start=43" title="YouTube video player" frameborder="0" allow="accelerometer; autoplay" allowfullscreen></iframe>"#;
        assert_eq!(embedded(youtube).as_deref(), Some("https://www.youtube.com/embed/dQw4w9WgXcQ?si=ab&start=43"));
        assert_eq!(video(&embedded(youtube).unwrap()), yt(43));
        let vimeo = "<div style=\"padding:56% 0 0 0\"><IFRAME\n allowfullscreen data-src='x' srcdoc=y SRC = '//player.vimeo.com/video/1'></IFRAME></div>";
        assert_eq!(embedded(vimeo).as_deref(), Some("https://player.vimeo.com/video/1"));
        assert_eq!(embedded("<iframe src=https://a.b/c></iframe>").as_deref(), Some("https://a.b/c"));
        for no in ["", "https://a.b/c", "<iframe></iframe>", "<iframe width=\"1\"></iframe> src=\"https://a.b\"", "<iframe src=\"https://a.b", "<iframe", "<iframe =", "<img src=\"https://a.b/c.png\">"] {
            assert_eq!(embedded(no), None, "{no:?}");
        }
    }
}
