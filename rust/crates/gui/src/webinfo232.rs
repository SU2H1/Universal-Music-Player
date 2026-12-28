//! 2.32 (the user's asks of 2026-12-13; the tests, Rust app only), headlessly in a 1024 × 768
//! window like the CI runners' screens, against a fake MusicBrainz, Wikidata, Wikipedia and
//! Commons on 127.0.0.1 (`$REALHIRES_WEBINFO`), so no real service is ever contacted:
//!
//! * an album page stands on the colour of its cover, says the quality most of its songs
//!   have, and shows the album's description from Wikipedia under its buttons: three lines
//!   with Read more, which shows the rest, and the article's link;
//! * an artist page shows the artist's photo from Commons, round, which opens the photo's
//!   page, and the artist's description as the album page does; an artist without a photo
//!   shows the cover of its latest album, which opens that album;
//! * only the names are sent, with the app's User-Agent; what was found is kept, so a page
//!   is looked up once (also after a restart); the setting turns it all off; in Japanese the
//!   Japanese article is asked for first;
//! * a photo the user chooses comes first, also with the setting off, and Use the Automatic
//!   Photo goes back.
//!
//! 2.33 (the user's ask of 2026-12-14, to look them up while the library is read):
//!
//! * after the library is read, every album and artist is looked up in the background, one
//!   request at a time, with a row in the background jobs area, so that its page asks nothing
//!   when it is opened; after a restart nothing is asked again;
//! * nothing is looked up while the setting is off, and turning it on starts the run;
//! * the row's × stops it; services that refuse end it after `MAX_FAILS` failures in a row.

use std::io::{Read, Write};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

pub(crate) type Texts = Vec<(String, Rect)>;

fn texts_of(out: &egui::FullOutput) -> (Texts, usize) {
    fn walk(shape: &egui::Shape, out: &mut Texts, meshes: &mut usize) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size())))
            }
            egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() && m.vertices.len() == 4 => {
                // the header's backdrop: four vertices, the top two of one colour (none seen
                // through, as those of the fade at the edge of a page that scrolls)
                let v = &m.vertices;
                let wide = v[1].pos.x - v[0].pos.x > 500.0 && v.iter().all(|v| v.color.a() == 255);
                if wide && v[0].color == v[1].color && v[2].color == v[3].color && v[0].color != v[2].color {
                    *meshes += 1;
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out, meshes)),
            _ => {}
        }
    }
    let (mut v, mut meshes) = (vec![], 0);
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v, &mut meshes));
    (v, meshes)
}

pub(crate) fn isolate(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::librarydata::LOCAL_ENV, tmp.join("library-data.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    std::env::set_var(realhires::musicbrainz::INTERVAL_ENV, "0");
}

/// `$REALHIRES_WEBINFO` while the test runs (taken away again, also when it fails).
pub(crate) struct Server;

impl Drop for Server {
    fn drop(&mut self) {
        std::env::remove_var(realhires::webinfo::SERVER_ENV);
        std::env::remove_var(realhires::musicbrainz::INTERVAL_ENV);
    }
}

pub(crate) fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Texts, usize) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
        events,
        ..Default::default()
    };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let t = texts_of(&out);
    out.drop_without_applying_deltas();
    t
}

pub(crate) fn settle(ctx: &egui::Context, p: &mut Player, frames: usize) -> (Texts, usize) {
    for _ in 0..frames {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

pub(crate) fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    settle(ctx, p, 3);
}

fn press(at: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![press(at, true)]);
    run(ctx, p, vec![press(at, false)]);
    settle(ctx, p, 2);
}

fn has(texts: &Texts, part: &str) -> bool {
    texts.iter().any(|(t, _)| t.contains(part))
}

/// A picture of `w` × `h` pixels in one strong colour, as a PNG.
fn picture(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let shade = ((x + y) % 7) as u8;
        image::Rgba([rgb[0].saturating_sub(shade), rgb[1], rgb[2], 255])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

const NIGHT_DRIVE_EN: &str = "Night Drive is the second studio album by the English band The Example Band, released in 2024 \
     on Example Records. Recorded over two winters in a converted garage, it moves from the guitar pop of their first \
     record towards long, slow songs built on synthesisers and a drum machine. The album was praised for its warmth and \
     its sense of space, and its single Headlights became the band's first hit. It reached the top ten in four countries \
     and was named one of the albums of the year by several magazines, which singled out its closing song.\n\nA second \
     paragraph that the page never shows.";
const NIGHT_DRIVE_JA: &str = "『ナイト・ドライブ』は、イギリスのバンド、ジ・イグザンプル・バンドが2024年に発表した2作目のスタジオ・アルバムである。\
     改装したガレージで二度の冬をかけて録音され、デビュー作のギター・ポップから、シンセサイザーとドラムマシンによるゆったりとした長い曲へと移った。\
     その温かさと広がりのある音が評価され、シングル「ヘッドライツ」はバンド初のヒットとなった。四か国でトップ10に入り、多くの音楽誌が年間ベスト・アルバムに選んだ。";

const BAND_EN: &str = "The Example Band is an English band formed in Leeds in 2015. Its four members met at art \
     school and began by playing covers of old soul records in pubs, before their own songs, slow and built on \
     synthesisers, found a following online. Their first album, Early Days, came out in 2019, and their second, \
     Night Drive, reached the top ten in four countries.";
const BAND_JA: &str = "ジ・イグザンプル・バンドは、2015年にリーズで結成されたイギリスのバンドである。\
     美術学校で出会った4人が、パブで古いソウルのカバーを演奏することから始めた。";

pub(crate) struct Fake {
    pub url: String,
    /// (path with its query, User-Agent)
    pub seen: Arc<Mutex<Vec<(String, String)>>>,
    /// 2.65: the start of the articles, by title, as it is written ("" for the others)
    pub wikitext: Arc<Mutex<std::collections::HashMap<&'static str, String>>>,
    /// 2.33: each answer takes 150 ms (a background run can be watched and stopped)
    slow: Arc<AtomicBool>,
    /// 2.33: MusicBrainz refuses every request (HTTP 403)
    refuse: Arc<AtomicBool>,
}

pub(crate) fn fake_services() -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let (seen2, base) = (seen.clone(), url.clone());
    let (slow, refuse) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (slow2, refuse2) = (slow.clone(), refuse.clone());
    let wikitext: Arc<Mutex<std::collections::HashMap<&'static str, String>>> = Default::default();
    let written = wikitext.clone();
    let photo = picture(300, 400, [210, 30, 40]);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (seen, base, photo, written) = (seen2.clone(), base.clone(), photo.clone(), written.clone());
            let (slow, refuse) = (slow2.load(Ordering::Relaxed), refuse2.load(Ordering::Relaxed));
            std::thread::spawn(move || {
                let mut buf = [0u8; 16384];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                let agent = request
                    .lines()
                    .find(|l| l.to_lowercase().starts_with("user-agent:"))
                    .map(|l| l[11..].trim().to_string())
                    .unwrap_or_default();
                seen.lock().unwrap().push((path.clone(), agent));
                let json = |body: String| (200, "application/json", body.into_bytes());
                let rg = |id: &str, title: &str, artist: &str, aid: &str| {
                    format!(
                        r#"{{"release-groups":[{{"id":"{id}","score":100,"title":"{title}","primary-type":"Album","artist-credit":[{{"name":"{artist}","artist":{{"id":"{aid}","name":"{artist}"}}}}]}}]}}"#
                    )
                };
                if slow {
                    std::thread::sleep(Duration::from_millis(150));
                }
                let (status, ctype, body) = if refuse && path.starts_with("/ws/2/") {
                    (403, "application/json", br#"{"error":"refused"}"#.to_vec())
                } else if path.starts_with("/ws/2/release-group?") {
                    if path.contains("Night+Drive") {
                        json(rg("rg1", "Night Drive", "The Example Band", "a1"))
                    } else if path.contains("Early+Days") {
                        json(rg("rg3", "Early Days", "The Example Band", "a1"))
                    } else if path.contains("Quiet+Hours") {
                        json(rg("rg2", "Quiet Hours", "Lone Fiddler", "a2"))
                    } else {
                        json(r#"{"release-groups":[]}"#.into())
                    }
                } else if path.starts_with("/ws/2/release-group/rg1?") {
                    json(r#"{"id":"rg1","relations":[{"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q101"}}]}"#.into())
                } else if path.starts_with("/ws/2/release-group/") || path.starts_with("/ws/2/artist/a2?") {
                    json(r#"{"id":"x","relations":[]}"#.into())
                } else if path.starts_with("/ws/2/artist/a1?") {
                    json(r#"{"id":"a1","relations":[{"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q201"}}]}"#.into())
                } else if path.starts_with("/ws/2/artist?") {
                    json(r#"{"artists":[]}"#.into())
                } else if path.starts_with("/ws/2/work?") && path.contains("Slow+Rain") {
                    // 2.61: the composer, who has the band's photo and article here
                    json(r#"{"works":[{"id":"w1","score":100,"title":"Slow Rain","relations":[{"type":"composer","artist":{"id":"a1","name":"Ada Writer"}}]}]}"#.into())
                } else if path.starts_with("/ws/2/work?") {
                    json(r#"{"works":[]}"#.into())
                } else if path.starts_with("/wikidata/w/api.php")
                    && path.contains("wbgetentities")
                    && path.contains("Q101")
                {
                    json(r#"{"entities":{"Q101":{"id":"Q101","sitelinks":{"enwiki":{"title":"Night Drive (album)"},"jawiki":{"title":"ナイト・ドライブ"}}}}}"#.into())
                } else if path.starts_with("/wikidata/w/api.php")
                    && path.contains("wbgetentities")
                    && path.contains("Q201")
                {
                    json(r#"{"entities":{"Q201":{"id":"Q201","sitelinks":{"enwiki":{"title":"The Example Band"},"jawiki":{"title":"ジ・イグザンプル・バンド"}}}}}"#.into())
                } else if path.starts_with("/wikidata/w/api.php")
                    && path.contains("wbgetclaims")
                    && path.contains("Q201")
                {
                    json(r#"{"claims":{"P18":[{"mainsnak":{"snaktype":"value","datavalue":{"value":"Example Band 2024.jpg","type":"string"}},"rank":"normal"}]}}"#.into())
                } else if path.starts_with("/enwiki/w/api.php") || path.starts_with("/jawiki/w/api.php") {
                    // the band's article (its English title, or its Japanese one, which starts with ジ)
                    let band = path.contains("titles=The+Example+Band") || path.contains("titles=%E3%82%B8");
                    let (title, text) = match (path.starts_with("/enwiki/"), band) {
                        (true, false) => ("Night Drive (album)", NIGHT_DRIVE_EN),
                        (true, true) => ("The Example Band", BAND_EN),
                        (false, false) => ("ナイト・ドライブ", NIGHT_DRIVE_JA),
                        (false, true) => ("ジ・イグザンプル・バンド", BAND_JA),
                    };
                    let str_of = |t: &str| {
                        realhires::json::dumps(&realhires::json::Value::Str(t.into()), realhires::json::Style::COMPACT)
                    };
                    let lead = str_of(written.lock().unwrap().get(title).map_or("", String::as_str));
                    let lead = if path.contains("revisions") {
                        format!(r#","revisions":[{{"slots":{{"main":{{"contentmodel":"wikitext","content":{lead}}}}}}}]"#)
                    } else {
                        String::new()
                    };
                    let (title, page) = (str_of(title), str_of(text));
                    json(format!(r#"{{"query":{{"pages":[{{"pageid":1,"ns":0,"title":{title},"extract":{page}{lead}}}]}}}}"#))
                } else if path.starts_with("/commons/w/api.php") {
                    json(format!(
                        r#"{{"query":{{"pages":[{{"ns":6,"title":"File:Example Band 2024.jpg","imageinfo":[{{"thumburl":"{base}/upload/band.png","url":"{base}/upload/band-full.png","descriptionurl":"https://commons.wikimedia.org/wiki/File:Example_Band_2024.jpg","extmetadata":{{"Artist":{{"value":"<a href=\"//commons.wikimedia.org/wiki/User:Jane\">Jane Photographer</a>"}},"LicenseShortName":{{"value":"CC BY-SA 4.0"}}}}}}]}}]}}}}"#
                    ))
                } else if path == "/upload/band.png" {
                    (200, "image/png", photo)
                } else {
                    (404, "text/plain", b"not found".to_vec())
                };
                let mut out = format!(
                    "HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    match status {
                        200 => "OK",
                        403 => "Forbidden",
                        _ => "Not Found",
                    },
                    body.len()
                )
                .into_bytes();
                out.extend_from_slice(&body);
                let _ = stream.write_all(&out);
            });
        }
    });
    Fake { url, seen, wikitext, slow, refuse }
}

/// 2.61: who wrote the songs of the tests about composers ("": the others have no composer).
fn composer_of(title: &str) -> &'static str {
    match title {
        "Slow Rain" | "Small Hours" => "Ada Writer",
        "Overture" => "The Example Band", // an artist of the library too
        "Coda" => "Nobody Known",
        "Lanterns" => "Cleo Marsh, Dan Field", // 2.65.2: nobody of them on their own
        _ => "",
    }
}

/// 2.65: the genre in the files of the songs of the test about albums' genres.
fn genre_of(title: &str) -> &'static str {
    match title {
        "Neon" => "hip hop",
        "Hornpipe" => "Folk",
        _ => "",
    }
}

/// A player whose library holds `songs` (title, artist, album, year), each a short tone; a
/// red cover.png beside the songs of `covered`.
fn player(ctx: &egui::Context, tmp: &std::path::Path, songs: &[(&str, &str, &str, &str)], covered: &str) -> Player {
    player_with(ctx, tmp, songs, covered, |_| {})
}

/// `player()` with settings of the test's own (`set`).
pub(crate) fn player_with(ctx: &egui::Context, tmp: &std::path::Path, songs: &[(&str, &str, &str, &str)], covered: &str, set: impl FnOnce(&mut Settings)) -> Player {
    let music = tmp.join("Music");
    for (i, (title, artist, album, year)) in songs.iter().enumerate() {
        let dir = music.join(album);
        std::fs::create_dir_all(&dir).unwrap();
        if *album == covered {
            std::fs::write(dir.join("cover.png"), picture(64, 64, [200, 20, 30])).unwrap();
        }
        let out = realhires::paths::abspath(&dir.join(format!("{:02}.flac", i + 1)).to_string_lossy());
        let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 220 + 20 * i);
        let meta = [
            format!("title={title}"),
            format!("artist={artist}"),
            format!("album={album}"),
            format!("date={year}"),
            format!("track={}", i + 1),
            format!("composer={}", composer_of(title)),
            format!("genre={}", genre_of(title)),
        ];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    set(&mut cfg);
    realhires::settings::save(&cfg, None).unwrap();
    restart(ctx, songs.len(), cfg)
}

pub(crate) fn restart(ctx: &egui::Context, songs: usize, cfg: Settings) -> Player {
    let mut p = Player::new(ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p
}

pub(crate) fn album_key(p: &Player, title: &str) -> String {
    p.lib.albums.iter().find(|a| a.title == title).unwrap_or_else(|| panic!("the album {title}")).key.clone()
}

#[test]
fn album_descriptions_and_artist_photos_232() {
    let en: &[&str] = &["en"];
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo232-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [
        ("Headlights", "The Example Band", "Night Drive", "2024"),
        ("Overpass", "The Example Band", "Night Drive", "2024"),
        ("First Light", "The Example Band", "Early Days", "2019"),
        ("Reel", "Lone Fiddler", "Quiet Hours", "2010"),
        ("Untold", "Lone Fiddler", "Unknown Shores", "2021"),
    ];
    let mut p = player(&ctx, &tmp, &songs, "Night Drive");
    let night = album_key(&p, "Night Drive");

    // the album page: the description, three lines with Read more, and the article's link
    p.go(Page::Album(night.clone()));
    run_until(&ctx, &mut p, "the description", |p| p.webinfo.about_rect.is_some() && p.covers.colour(&night).is_some());
    let (texts, backdrops) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "Night Drive is the second studio album"), "the description is shown");
    assert!(!has(&texts, "A second paragraph"), "only its first paragraph");
    assert!(
        texts.iter().any(|(t, _)| t.contains("2024") && t.contains("Lossless")),
        "the year and the quality: {texts:?}"
    );
    assert_eq!(backdrops, 1, "the header stands on the cover's colour");
    let about = p.webinfo.about_rect.unwrap();
    // the body text's lines are about 18 points high
    let line = 15.0;
    assert!(about.height() > 2.0 * line && about.height() < 80.0, "three lines: {about:?}");
    assert!(about.right() <= W && about.bottom() < H - 100.0, "on the screen: {about:?}");
    let more = p.webinfo.more_rect.expect("Read more");
    assert!(has(&texts, "Read more"));
    let song = texts.iter().find(|(t, _)| t == "Headlights").map(|(_, r)| *r).expect("the album's songs");
    assert!(song.bottom() < H, "the songs stay on the screen below it: {song:?}");
    click(&ctx, &mut p, more.center());
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(p.webinfo.about_rect.unwrap().height() > about.height() + line, "Read more shows the rest");
    assert!(has(&texts, "Show less"));
    let source = p.webinfo.source_rect.expect("the article's link");
    click(&ctx, &mut p, source.center());
    assert!(
        crate::web::fake::opened().iter().any(|u| u == "https://en.wikipedia.org/wiki/Night_Drive_(album)"),
        "{:?}",
        crate::web::fake::opened()
    );

    // an album the services do not know: no description, asked once
    let shores = album_key(&p, "Unknown Shores");
    p.go(Page::Album(shores));
    let asked = p.webinfo.answers;
    run_until(&ctx, &mut p, "the answer about Unknown Shores", |p| p.webinfo.answers > asked);
    assert!(p.webinfo.about_rect.is_none() && p.webinfo.more_rect.is_none(), "no description");

    // the artist page: the photo from Commons, round, which opens its page, and the
    // artist's description with Read more and its link
    p.go(Page::Group("artists", "The Example Band".into()));
    run_until(&ctx, &mut p, "the photo", |p| p.webinfo.artists.values().any(Option::is_some));
    let (texts, backdrops) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "The Example Band"), "the name");
    assert_eq!(backdrops, 1, "the header stands on the photo's colour");
    assert!(has(&texts, "The Example Band is an English band"), "the artist's description: {texts:?}");
    let about = p.webinfo.about_rect.expect("the artist's description");
    assert!(about.height() > 2.0 * line && about.height() < 80.0, "three lines: {about:?}");
    assert!(has(&texts, "Read more"), "Read more");
    let card = texts.iter().find(|(t, _)| t == "Early Days").map(|(_, r)| *r).expect("the artist's albums");
    assert!(card.top() > about.bottom() && card.bottom() < H, "the albums below it, on the screen: {card:?}");
    let source = p.webinfo.source_rect.expect("the article's link");
    click(&ctx, &mut p, source.center());
    assert!(
        crate::web::fake::opened().iter().any(|u| u == "https://en.wikipedia.org/wiki/The_Example_Band"),
        "{:?}",
        crate::web::fake::opened()
    );
    let photo =
        p.webinfo.artists.get(&realhires::webinfo::artist_key("The Example Band", en)).unwrap().as_ref().unwrap();
    assert_eq!(photo.entry.author, "Jane Photographer");
    assert_eq!(
        realhires::webinfo::photo_credit(&photo.entry.author, &photo.entry.licence),
        "Jane Photographer · CC BY-SA 4.0 · Wikimedia Commons"
    );
    assert_eq!(photo.tex.as_ref().unwrap().size(), [realhires::webinfo::PHOTO_PX as usize; 2], "a square photo");
    let c = photo.colour.expect("its colour");
    assert!(c[0] > 150 && c[1] < 80, "the photo's red: {c:?}");
    let pic = p.webinfo.picture_rect.expect("the picture");
    assert!(pic.width() > 200.0 && pic.right() < W && pic.bottom() < H, "{pic:?}");
    let play = p.group_play_rect.expect("Play");
    assert!(play.left() > pic.right() && play.bottom() < H, "Play beside the picture: {play:?}");
    click(&ctx, &mut p, pic.center());
    assert!(
        crate::web::fake::opened()
            .iter()
            .any(|u| u.starts_with("https://commons.wikimedia.org/wiki/File:Example_Band_2024")),
        "the photo's page"
    );
    assert!(tmp.join("artist-photos").read_dir().unwrap().count() == 1, "the photo is kept");

    // an artist without a photo: the cover of its latest album, which opens it
    p.go(Page::Group("artists", "Lone Fiddler".into()));
    run_until(&ctx, &mut p, "the answer about Lone Fiddler", |p| {
        p.webinfo.artists.contains_key(&realhires::webinfo::artist_key("Lone Fiddler", en))
    });
    let pic = p.webinfo.picture_rect.expect("the picture");
    click(&ctx, &mut p, pic.center());
    assert_eq!(p.page, Page::Album(album_key(&p, "Unknown Shores")), "the latest album (2021)");

    // a photo the user chooses: made square, kept, shown instead, and not a link
    let chosen = tmp.join("my fiddler.png");
    std::fs::write(&chosen, picture(200, 100, [20, 40, 220])).unwrap();
    p.set_artist_photo("Lone Fiddler", &chosen);
    assert!(p.message.is_none(), "{:?}", p.message);
    let kept = realhires::webinfo::chosen_path(&tmp.join("artist-photos"), "lone fiddler");
    assert!(kept.is_file(), "kept beside the library");
    p.go(Page::Group("artists", "Lone Fiddler".into()));
    let (_, backdrops) = settle(&ctx, &mut p, 2);
    assert_eq!(backdrops, 1, "on the chosen photo's colour");
    let (tex, colour) = p.artist_chosen("Lone Fiddler").expect("the chosen photo");
    assert_eq!(tex.size(), [realhires::webinfo::PHOTO_PX as usize; 2]);
    assert!(colour.is_some_and(|c| c[2] > 150 && c[0] < 80), "its blue: {colour:?}");
    assert!(p.webinfo.menu_rect.is_some(), "the page's … menu");
    let pic = p.webinfo.picture_rect.expect("the picture");
    click(&ctx, &mut p, pic.center());
    assert_eq!(p.page, Page::Group("artists", "Lone Fiddler".into()), "the chosen photo is no link");
    // a file that is not a picture: said so, nothing changes
    let text = tmp.join("notes.txt");
    std::fs::write(&text, "not a picture").unwrap();
    p.set_artist_photo("Lone Fiddler", &text);
    assert!(p.message.take().is_some(), "said why");
    assert!(p.artist_chosen("Lone Fiddler").is_some(), "the chosen photo stays");

    // only the names were sent, with the app's User-Agent; Wikipedia once per page
    let seen = fake.seen.lock().unwrap().clone();
    let tmp_text = tmp.to_string_lossy().to_string();
    for (path, agent) in &seen {
        assert!(agent.starts_with("UniversalMusicPlayer/"), "{agent}");
        assert!(!path.contains(&tmp_text) && !path.contains(".flac"), "no paths: {path}");
    }
    assert_eq!(
        seen.iter().filter(|(x, _)| x.starts_with("/enwiki/")).count(),
        2,
        "the album's and the artist's: {seen:?}"
    );
    assert_eq!(seen.iter().filter(|(x, _)| x == "/upload/band.png").count(), 1);

    // after a restart, everything comes from the store: nothing is asked again
    let n = seen.len();
    let cfg = p.scanner.cfg.clone();
    drop(p);
    let mut p = restart(&ctx, songs.len(), cfg.clone());
    p.go(Page::Album(night.clone()));
    run_until(&ctx, &mut p, "the kept description", |p| p.webinfo.about_rect.is_some());
    p.go(Page::Group("artists", "The Example Band".into()));
    run_until(&ctx, &mut p, "the kept photo", |p| p.webinfo.artists.values().any(Option::is_some));
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "The Example Band is an English band"), "the kept description");
    assert_eq!(fake.seen.lock().unwrap().len(), n, "answered from the store");

    // turned off: no description, the latest album's cover, nothing asked
    let mut off = cfg.clone();
    off.online_info = false;
    let mut p = restart(&ctx, songs.len(), off);
    p.go(Page::Album(night.clone()));
    settle(&ctx, &mut p, 5);
    assert!(p.webinfo.about_rect.is_none(), "no description");
    p.go(Page::Group("artists", "The Example Band".into()));
    settle(&ctx, &mut p, 5);
    let pic = p.webinfo.picture_rect.expect("the picture");
    click(&ctx, &mut p, pic.center());
    assert_eq!(p.page, Page::Album(night.clone()), "the latest album's cover opens it (2024)");
    // the chosen photo is shown also with the setting off, until Use the Automatic Photo
    p.go(Page::Group("artists", "Lone Fiddler".into()));
    settle(&ctx, &mut p, 2);
    assert!(p.artist_chosen("Lone Fiddler").is_some(), "the chosen photo, offline");
    p.reset_artist_photo("Lone Fiddler");
    assert!(!kept.exists() && p.artist_chosen("Lone Fiddler").is_none(), "back to the automatic one");
    settle(&ctx, &mut p, 2);
    let pic = p.webinfo.picture_rect.expect("the picture");
    click(&ctx, &mut p, pic.center());
    assert_eq!(p.page, Page::Album(album_key(&p, "Unknown Shores")), "the latest album's cover again");
    assert_eq!(fake.seen.lock().unwrap().len(), n, "nothing asked");
    drop(p);

    // in Japanese: the Japanese article first, and the links in Japanese
    let mut ja = cfg.clone();
    ja.language = "日本語".into();
    i18n::set_thread_language("日本語");
    let mut p = restart(&ctx, songs.len(), ja);
    p.go(Page::Album(night.clone()));
    run_until(&ctx, &mut p, "the Japanese description", |p| p.webinfo.about_rect.is_some());
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "『ナイト・ドライブ』は"), "the Japanese article");
    assert!(has(&texts, "続きを読む"), "Read more in Japanese");
    let seen = fake.seen.lock().unwrap().clone();
    assert!(seen.iter().any(|(x, _)| x.contains("sitefilter=jawiki%7Cenwiki")), "Japanese first");
    p.go(Page::Group("artists", "The Example Band".into()));
    let ja_key = realhires::webinfo::artist_key("The Example Band", &["ja", "en"]);
    run_until(&ctx, &mut p, "the Japanese artist", |p| p.webinfo.artists.get(&ja_key).is_some_and(Option::is_some));
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "ジ・イグザンプル・バンドは"), "the artist's Japanese article: {texts:?}");
    i18n::set_thread_language("English");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.42: an album hidden from an artist's page no longer finds the artist's photo and
/// description: the artist is looked up again by the albums that are left, once.
#[test]
fn a_hidden_album_looks_the_artist_up_again_242() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo242-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs =
        [("Headlights", "The Example Band", "Night Drive", "2024"), ("First Light", "The Example Band", "Early Days", "2019")];
    let mut p = player(&ctx, &tmp, &songs, "");
    let night = album_key(&p, "Night Drive");
    let key = realhires::webinfo::artist_key("The Example Band", &["en"]);
    p.go(Page::Group("artists", "The Example Band".into()));
    run_until(&ctx, &mut p, "the artist", |p| p.webinfo.artists.contains_key(&key));
    run_until(&ctx, &mut p, "the end of every lookup", |p| p.webinfo_idle());

    // the artist asked with the titles given (the album's own lookups ask for its title too)
    let lookups = |from: usize| -> Vec<String> {
        let seen = fake.seen.lock().unwrap();
        seen[from..].iter().map(|(p, _)| p.clone()).filter(|p| p.starts_with("/ws/2/release-group?")).collect()
    };
    let before = fake.seen.lock().unwrap().len();
    p.set_album_hidden("The Example Band", &night, true);
    assert!(!p.webinfo.artists.contains_key(&key), "what was found may be another artist's");
    run_until(&ctx, &mut p, "the artist again", |p| p.webinfo.artists.contains_key(&key));
    let asked = lookups(before);
    assert!(asked.iter().any(|q| q.contains("Early+Days")), "found by the album that is left: {asked:?}");
    assert!(!asked.iter().any(|q| q.contains("Night+Drive")), "not by the hidden one: {asked:?}");

    // the page shown again asks nothing more
    let before = fake.seen.lock().unwrap().len();
    p.go(Page::Artists);
    settle(&ctx, &mut p, 3);
    p.go(Page::Group("artists", "The Example Band".into()));
    settle(&ctx, &mut p, 10);
    std::thread::sleep(Duration::from_millis(200));
    settle(&ctx, &mut p, 3);
    assert_eq!(lookups(before), Vec::<String>::new());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.62: two artists with the same name are looked up each by their own albums, under the name in
/// the tags, and keep what was found apart; a photo the user chose goes with a new name.
#[test]
fn two_artists_with_one_name_are_looked_up_apart_262() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo262-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs =
        [("Headlights", "The Example Band", "Night Drive", "2024"), ("Stray", "The Example Band", "Unknown Roads", "1998")];
    let mut p = player(&ctx, &tmp, &songs, "");
    let roads = album_key(&p, "Unknown Roads");
    let (first, other) = ("The Example Band", "The Example Band (2)");
    let key = |name: &str| realhires::webinfo::artist_key(name, &["en"]);
    p.go(Page::Group("artists", first.into()));
    run_until(&ctx, &mut p, "the artist", |p| p.webinfo.artists.contains_key(&key(first)));
    run_until(&ctx, &mut p, "the end of every lookup", |p| p.webinfo_idle() && p.webinfo_progress().is_none());

    let before = fake.seen.lock().unwrap().len();
    p.same_name_given(first, &roads, other).unwrap();
    assert_ne!(key(first), key(other));
    p.go(Page::Group("artists", other.into()));
    run_until(&ctx, &mut p, "the other artist", |p| p.webinfo.artists.contains_key(&key(other)));
    run_until(&ctx, &mut p, "the end of every lookup", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
    let asked: Vec<String> = fake.seen.lock().unwrap()[before..].iter().map(|(p, _)| p.clone()).collect();
    assert!(!asked.iter().any(|q| q.contains("(2)") || q.contains("%282%29")), "the app's own name is not sent: {asked:?}");
    let song = asked.iter().find(|q| q.starts_with("/ws/2/recording?")).unwrap_or_else(|| panic!("their song: {asked:?}"));
    assert!(song.contains("stray") && !song.contains("headlights"), "{song}");
    assert!(!asked.iter().any(|q| q.starts_with("/ws/2/artist?")), "the name alone would find the first one: {asked:?}");

    // the other one is not found, and the first one's description is not theirs
    let t = settle(&ctx, &mut p, 5).0;
    assert!(!has(&t, "The Example Band is an English band"));
    p.go(Page::Group("artists", first.into()));
    run_until(&ctx, &mut p, "the first artist", |p| p.webinfo.artists.contains_key(&key(first)));
    run_until(&ctx, &mut p, "the end of every lookup", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
    assert!(has(&settle(&ctx, &mut p, 5).0, "The Example Band is an English band"));

    // a photo chosen for the other one is theirs alone, also under a new name
    let photo = p.chosen_photo_path(other);
    assert_ne!(photo, p.chosen_photo_path(first));
    std::fs::create_dir_all(photo.parent().unwrap()).unwrap();
    std::fs::write(&photo, picture(80, 80, [10, 200, 30])).unwrap();
    p.retag_group("artists", &[other.into()], "The Old Example Band", false).unwrap();
    let moved = p.chosen_photo_path("The Old Example Band");
    assert!(moved.is_file() && !photo.exists());
    drop(p);
    realhires::samename::use_names(&[]);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn looked_up_in_the_background_233() {
    use crate::jobs::JobKind;
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo233-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [
        ("Headlights", "The Example Band", "Night Drive", "2024"),
        ("Overpass", "The Example Band", "Night Drive", "2024"),
        ("First Light", "The Example Band", "Early Days", "2019"),
        ("Reel", "Lone Fiddler", "Quiet Hours", "2010"),
        ("Untold", "Lone Fiddler", "Unknown Shores", "2021"),
    ];
    let seen = |fake: &Fake| fake.seen.lock().unwrap().clone();
    fake.slow.store(true, Ordering::Relaxed);
    let mut p = player(&ctx, &tmp, &songs, "Night Drive");
    let night = album_key(&p, "Night Drive");

    // once the library is read: two artists and four albums, looked up one at a time behind
    // a row of the background jobs area, without a page and without drawing anything
    run_until(&ctx, &mut p, "the background run's row", |p| p.webinfo_progress().is_some_and(|(_, n)| n == 6));
    let row = p.jobs().into_iter().find(|j| j.kind == JobKind::WebInfo).expect("the row");
    assert!(row.text.starts_with("Getting artist photos and album information: ") && row.text.ends_with(" of 6"));
    assert!(row.stop && row.fraction.is_some(), "{row:?}");
    run_until(&ctx, &mut p, "the end of the run", |p| p.webinfo_progress().is_none());
    assert!(p.jobs().iter().all(|j| j.kind != JobKind::WebInfo), "the row goes");
    assert_eq!(p.webinfo.answers, 0, "no page asked");
    assert!(p.webinfo.albums.is_empty() && p.webinfo.artists.is_empty(), "nothing drawn");
    let after = seen(&fake);
    assert_eq!(after.iter().filter(|(x, _)| x.starts_with("/enwiki/")).count(), 2, "{after:?}");
    assert_eq!(after.iter().filter(|(x, _)| x == "/upload/band.png").count(), 1);
    assert!(tmp.join("artist-photos").read_dir().unwrap().count() == 1, "the photo is kept");
    for (path, agent) in &after {
        assert!(agent.starts_with("UniversalMusicPlayer/"), "{agent}");
        assert!(!path.contains(".flac"), "no paths: {path}");
    }

    // the pages are ready: nothing is asked when they are opened
    fake.slow.store(false, Ordering::Relaxed);
    p.go(Page::Album(night.clone()));
    run_until(&ctx, &mut p, "the description", |p| p.webinfo.about_rect.is_some());
    p.go(Page::Group("artists", "The Example Band".into()));
    run_until(&ctx, &mut p, "the photo", |p| p.webinfo.artists.values().any(Option::is_some));
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(has(&texts, "The Example Band is an English band"), "the artist's description");
    assert_eq!(seen(&fake).len(), after.len(), "answered from the store");

    // after a restart everything is known: no row, nothing asked
    let cfg = p.scanner.cfg.clone();
    drop(p);
    let mut p = restart(&ctx, songs.len(), cfg.clone());
    run_until(&ctx, &mut p, "the store's answers", |p| p.webinfo_idle());
    assert!(p.webinfo_progress().is_none(), "no row");
    assert_eq!(seen(&fake).len(), after.len(), "nothing asked again");
    drop(p);

    // turned off: nothing is looked up; turned on: the run starts
    assert!(realhires::webinfo::InfoStore::open(None).unwrap().forget() > 0);
    let mut off = cfg.clone();
    off.online_info = false;
    let mut p = restart(&ctx, songs.len(), off);
    for _ in 0..20 {
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(p.webinfo_progress().is_none() && !p.webinfo_idle(), "no run");
    assert_eq!(seen(&fake).len(), after.len(), "nothing asked while it is off");
    fake.slow.store(true, Ordering::Relaxed);
    p.settings_draft().online_info = true;
    p.settings_changed();
    run_until(&ctx, &mut p, "the setting", |p| p.scanner.cfg.online_info);
    run_until(&ctx, &mut p, "the run", |p| p.webinfo_progress().is_some_and(|(_, n)| n == 6));

    // its × stops it: what was found is kept, nothing more is asked
    let (kind, _, x) = *p.job_hits.rows.first().expect("the row drawn");
    assert_eq!(kind, JobKind::WebInfo);
    click(&ctx, &mut p, x.expect("its ×").center());
    assert!(p.webinfo_progress().is_none(), "stopped");
    std::thread::sleep(Duration::from_millis(1500)); // the lookup that ran ends
    let stopped = seen(&fake).len();
    assert!(stopped < 2 * after.len(), "{stopped} requests");
    for _ in 0..50 {
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(seen(&fake).len(), stopped, "nothing asked after ×");

    // services that refuse: the run ends after three failed lookups in a row
    fake.slow.store(false, Ordering::Relaxed);
    fake.refuse.store(true, Ordering::Relaxed);
    p.webinfo_background(); // as after a library update
    run_until(&ctx, &mut p, "the failed run", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
    let refused = seen(&fake)[stopped..].to_vec();
    assert_eq!(refused.len(), crate::webinfo::MAX_FAILS, "{refused:?}");
    assert!(refused.iter().all(|(x, _)| x.starts_with("/ws/2/")), "{refused:?}");

    // a page shown again while its ask still waits goes next
    p.webinfo_hold();
    let key = |album: &str| realhires::webinfo::album_key("The Example Band", album, &["en"]);
    p.go(Page::Album(night.clone()));
    settle(&ctx, &mut p, 1);
    p.go(Page::Album(album_key(&p, "Early Days")));
    settle(&ctx, &mut p, 1);
    assert_eq!(p.webinfo_pages(), [key("Night Drive"), key("Early Days")], "the newest next");
    p.go(Page::Album(night.clone()));
    settle(&ctx, &mut p, 3);
    assert_eq!(p.webinfo_pages(), [key("Early Days"), key("Night Drive")], "the page shown again next");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A frame on a phone's screen (412 × 915 points): what it writes, and its pictures (each its
/// texture and where).
fn phone_frame(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Texts, Vec<(egui::TextureId, Rect)>) {
    fn walk(shape: &egui::Shape, texts: &mut Texts, pictures: &mut Vec<(egui::TextureId, Rect)>) {
        match shape {
            egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
            egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => pictures.push((r.fill_texture_id(), r.rect)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts, pictures)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(412.0, 915.0))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let (mut texts, mut pictures) = (vec![], vec![]);
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts, &mut pictures));
    out.drop_without_applying_deltas();
    (texts, pictures)
}

/// A tap on a phone's screen: down, and up a frame later.
fn phone_tap(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    phone_frame(ctx, p, vec![Event::PointerMoved(at)]);
    phone_frame(ctx, p, vec![press(at, true)]);
    phone_frame(ctx, p, vec![press(at, false), Event::PointerGone]);
    for _ in 0..2 {
        phone_frame(ctx, p, vec![]);
    }
}

/// The network the tests' phone is on is mobile data while this lives (`netpolicy::TEST_METERED`).
pub(crate) struct Metered;

impl Metered {
    pub(crate) fn on(on: bool) {
        crate::netpolicy::TEST_METERED.store(on, Ordering::Relaxed);
    }
}

impl Drop for Metered {
    fn drop(&mut self) {
        Metered::on(false);
    }
}

/// Android 1.3.0 (the user's asks of 2026-12-15: "Add concise artist description on artist page"
/// with another app's page as the idea, "Also get artist picture", and "Add option to download
/// metadata/properties when on WiFi only, etc" with the three ways): a phone's artist page shows
/// the artist's photo from the internet at its top and two lines of the description under Shuffle,
/// Play and +, with MORE; a tap shows it all with its Wikipedia link. Settings → Library → Download
/// from the internet: On Wi-Fi only looks nothing up on mobile data (what is known is still shown),
/// and goes on on Wi-Fi; Never looks nothing up, the background run included.
#[test]
fn the_phone_artist_page_and_wifi_only_13() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo13-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    let _metered = Metered;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [
        ("Headlights", "The Example Band", "Night Drive", "2024"),
        ("First Light", "The Example Band", "Early Days", "2019"),
        ("Reel", "Lone Fiddler", "Quiet Hours", "2010"),
    ];
    // ---- Never: nothing is looked up, by the library's background run or by the artist's page,
    // on Wi-Fi too
    let mut p = player_with(&ctx, &tmp, &songs, "Night Drive", |cfg| cfg.internet_downloads = realhires::settings::DOWNLOAD_CHOICES[2].into());
    let wait = |ctx: &egui::Context, p: &mut Player, frames: usize| {
        for _ in 0..frames {
            phone_frame(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let asked = |fake: &Fake| fake.seen.lock().unwrap().len();
    wait(&ctx, &mut p, 3);
    p.go(Page::Group("artists", "The Example Band".into()));
    wait(&ctx, &mut p, 40);
    assert!(p.phone.hit("hero_play").is_some(), "the artist's page: {:?}", p.page);
    assert_eq!(asked(&fake), 0, "Never looks nothing up: {:?}", fake.seen.lock().unwrap());
    assert!(p.phone.hit("artist_about").is_none(), "no description known yet");
    assert!(p.webinfo_progress().is_none(), "no row for a run that waits");
    // ---- On Wi-Fi only, on mobile data: still nothing
    Metered::on(true);
    p.scanner.cfg.internet_downloads = realhires::settings::DOWNLOAD_CHOICES[1].into();
    wait(&ctx, &mut p, 40);
    assert_eq!(asked(&fake), 0, "nothing is looked up on mobile data: {:?}", fake.seen.lock().unwrap());
    assert!(p.webinfo_progress().is_none());
    // ... and on Wi-Fi it is
    Metered::on(false);
    let t0 = Instant::now();
    while !p.webinfo.artists.values().any(Option::is_some) {
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for the artist on Wi-Fi: {:?}", fake.seen.lock().unwrap());
        phone_frame(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    wait(&ctx, &mut p, 3);
    let (texts, pictures) = phone_frame(&ctx, &mut p, vec![]);
    // the photo across the top of the page
    let photo = p.webinfo.artists.values().find_map(|a| a.as_ref().and_then(|a| a.tex.as_ref().map(|t| t.id()))).expect("the photo");
    assert!(pictures.iter().any(|(id, r)| *id == photo && r.width() >= 411.0 && r.top() <= 0.5), "the photo is not at the page's top: {pictures:?}");
    // two lines of the description under Shuffle, Play and +, with MORE
    let about = p.phone.hit("artist_about").expect("the description");
    let play = p.phone.hit("hero_play").expect("Play");
    assert!(about.top() > play.bottom(), "the description under Play: {about:?} {play:?}");
    assert!(has(&texts, "The Example Band is an English band"), "{texts:?}");
    assert!(about.height() > 25.0 && about.height() < 50.0, "two lines: {about:?}");
    let more = p.phone.hit("artist_more").expect("MORE");
    assert!(has(&texts, "MORE") && more.right() <= 412.0 && (more.bottom() - about.bottom()).abs() < 6.0, "MORE at the end of the second line: {more:?} {about:?}");
    assert!(p.phone.hit("artist_wikipedia").is_none());
    phone_tap(&ctx, &mut p, more.center());
    let (texts, _) = phone_frame(&ctx, &mut p, vec![]);
    let all = p.phone.hit("artist_about").unwrap();
    assert!(all.height() > about.height() + 15.0 && !has(&texts, "MORE"), "a tap shows it all: {all:?}");
    let link = p.phone.hit("artist_wikipedia").expect("the article's link");
    phone_tap(&ctx, &mut p, link.center());
    assert!(crate::web::fake::opened().iter().any(|u| u.contains("wikipedia.org/wiki/The_Example_Band")), "{:?}", crate::web::fake::opened());
    let at = p.phone.hit("artist_about").unwrap().center();
    phone_tap(&ctx, &mut p, at);
    assert!(p.phone.hit("artist_about").unwrap().height() < all.height(), "another tap folds it");

    // ---- On Wi-Fi only, on mobile data, what is known is still shown
    Metered::on(true);
    p.go(Page::Home);
    wait(&ctx, &mut p, 3);
    p.go(Page::Group("artists", "The Example Band".into()));
    wait(&ctx, &mut p, 3);
    assert!(p.phone.hit("artist_about").is_some(), "the description known is shown on mobile data too");

    // ---- On Wi-Fi and mobile data: mobile data holds nothing back
    let mut cfg = p.scanner.cfg.clone();
    cfg.internet_downloads = realhires::settings::DOWNLOAD_CHOICES[0].into();
    assert!(crate::netpolicy::allowed(&cfg));
    cfg.internet_downloads = realhires::settings::DOWNLOAD_CHOICES[1].into();
    assert!(!crate::netpolicy::allowed(&cfg));
    Metered::on(false);
    assert!(crate::netpolicy::allowed(&cfg));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Android 1.3.1 (the user's report of 2026-12-15, "Artist icon still uses latest album jacket"):
/// on a phone the Artists page's round cards show the artist's photo from the internet once it
/// is known (as the artist's own page does since 1.3.0), and the cover of the artist's latest
/// album only until then; the ⋯ sheet's head, Mainstream's library and the recent searches use
/// the same picture (`webinfo::artist_icon()`).
#[test]
fn the_artist_cards_show_the_photo_131() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo131-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    let _metered = Metered;
    Metered::on(false);
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [
        ("Headlights", "The Example Band", "Night Drive", "2024"),
        ("First Light", "The Example Band", "Early Days", "2019"),
        ("Reel", "Lone Fiddler", "Quiet Hours", "2010"),
    ];
    let mut p = player(&ctx, &tmp, &songs, "Night Drive");
    let cover_of = |p: &mut Player, title: &str| {
        let a = p.lib.albums.iter().position(|a| a.title == title).unwrap();
        let (key, paths) = (p.lib.albums[a].key.clone(), p.lib.album_paths[a].clone());
        p.covers.get(&key, &paths).map(|t| t.id())
    };
    for _ in 0..3 {
        phone_frame(&ctx, &mut p, vec![]);
    }
    p.go(Page::Artists);
    // the latest album's cover until the photo is known
    let t0 = Instant::now();
    let latest = loop {
        let (texts, pictures) = phone_frame(&ctx, &mut p, vec![]);
        if let Some(c) = cover_of(&mut p, "Night Drive").filter(|c| pictures.iter().any(|(id, _)| id == c)) {
            break c;
        }
        if p.webinfo.artists.values().any(|a| a.as_ref().is_some_and(|a| a.tex.is_some())) {
            break egui::TextureId::default();
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for the Artists page's cards: {pictures:?} {:?} {texts:?}", p.page);
        std::thread::sleep(Duration::from_millis(10));
    };
    // ... then the artist's photo, in the same round card
    let t0 = Instant::now();
    let (photo, pictures) = loop {
        let (_, pictures) = phone_frame(&ctx, &mut p, vec![]);
        let photo = p.webinfo.artists.values().find_map(|a| a.as_ref().and_then(|a| a.tex.as_ref().map(|t| t.id())));
        if let Some(photo) = photo.filter(|ph| pictures.iter().any(|(id, _)| id == ph)) {
            break (photo, pictures);
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for the photo on the card: {:?} {pictures:?}", fake.seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(10));
    };
    let card = pictures.iter().find(|(id, _)| *id == photo).unwrap().1;
    assert!((card.width() - card.height()).abs() < 1.0 && card.width() > 80.0, "a card: {card:?}");
    if latest != egui::TextureId::default() {
        assert!(!pictures.iter().any(|(id, _)| *id == latest), "the album's cover is gone from the Artists page: {pictures:?}");
    }
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Where the pictures of the page with the texture `id` are drawn (the desktop's window).
fn drawn(ctx: &egui::Context, p: &mut Player, id: egui::TextureId) -> Vec<Rect> {
    fn walk(shape: &egui::Shape, id: egui::TextureId, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(r) if r.fill_texture_id() == id => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, id, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, id, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// A right click (a secondary press and release) at `at`.
fn right_click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    settle(ctx, p, 2);
}

/// Click the text `what`, the last one drawn (a menu is over the page).
fn click_text(ctx: &egui::Context, p: &mut Player, what: &str) {
    let (texts, _) = settle(ctx, p, 1);
    let at = texts.iter().rev().find(|(t, _)| t == what).map(|(_, r)| r.center());
    click(ctx, p, at.unwrap_or_else(|| panic!("{what:?} is not drawn: {texts:?}")));
}

/// 2.61 (the user's asks of 2026-12-27: "you should be able to pick whether jacket image or wiki
/// image", "default should be wiki image, no wiki image fall back is jacket image", "Composer page
/// should also be like artist page"): the cards of Artists and Composers show the photo from
/// Wikipedia, or the album covers where there is none; the button beside Select chooses for the
/// page, the card's Picture menu for one of them; both are kept; a composer's page has the photo,
/// the description, the album cards and the songs.
#[test]
fn photos_or_covers_on_artists_and_composers_261() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo262-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [
        ("Headlights", "The Example Band", "Night Drive", "2024"),
        ("Overture", "The Example Band", "Night Drive", "2024"),
        ("Slow Rain", "Lone Fiddler", "Quiet Hours", "2010"),
        ("Small Hours", "Lone Fiddler", "Quiet Hours", "2010"),
        ("Coda", "Lone Fiddler", "Unknown Shores", "2021"),
    ];
    let mut p = player(&ctx, &tmp, &songs, "Night Drive");
    let photo = |p: &Player, key: &str| p.webinfo.artists.get(key).and_then(|a| a.as_ref()).and_then(|a| a.tex.as_ref()).map(|t| t.id());
    let (band, writer) = (realhires::webinfo::artist_key("The Example Band", &["en"]), realhires::webinfo::composer_key("Ada Writer", &["en"]));
    let card = |p: &Player, name: &str| p.group_cards.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("the card of {name}: {:?}", p.group_cards)).1;
    let night = p.lib.albums.iter().position(|a| a.title == "Night Drive").unwrap();
    let cover = |p: &mut Player| {
        let (key, paths) = (p.lib.albums[night].key.clone(), p.lib.album_paths[night].clone());
        p.covers.get(&key, &paths).map(|t| t.id())
    };

    // ---- Artists: the photo by itself; the fiddler has none, so a cover (here a placeholder)
    p.go(Page::Artists);
    run_until(&ctx, &mut p, "the band's photo", |p| photo(p, &band).is_some());
    let tex = photo(&p, &band).unwrap();
    let at = drawn(&ctx, &mut p, tex);
    assert_eq!(at.len(), 1, "one photo: {at:?}");
    let on = card(&p, "The Example Band");
    assert!(on.expand(1.0).contains_rect(at[0]) && at[0].width() > 100.0, "on the band's card {on:?}: {at:?}");
    assert!(!p.state.to_json().get("card_pictures").is_some(), "nothing is written before something is chosen");

    // ---- the page's button: Album Covers, kept, and back
    let button = p.webinfo.page_button.expect("the button beside Select");
    assert!(button.right() < W && button.bottom() < 200.0, "{button:?}");
    click(&ctx, &mut p, button.center());
    click_text(&ctx, &mut p, "Album Covers");
    assert_eq!(p.state.page_picture("artists"), playerstate::PICTURE_COVER);
    assert!(drawn(&ctx, &mut p, tex).is_empty(), "no photo on the page of covers");
    run_until(&ctx, &mut p, "the cover", |p| p.covers.colour(&p.lib.albums[night].key).is_some());
    let jacket = cover(&mut p).expect("the cover's texture");
    assert!(!drawn(&ctx, &mut p, jacket).is_empty(), "the jacket is on the band's card");
    let cfg = p.scanner.cfg.clone();
    drop(p);
    let mut p = restart(&ctx, songs.len(), cfg);
    p.go(Page::Artists);
    settle(&ctx, &mut p, 3);
    assert_eq!(p.state.page_picture("artists"), playerstate::PICTURE_COVER, "kept");
    assert_eq!(p.state.page_picture("composers"), playerstate::PICTURE_PHOTO, "each page its own");

    // ---- one artist its own: the photo although the page shows covers
    let at = card(&p, "The Example Band").center();
    right_click(&ctx, &mut p, at);
    click_text(&ctx, &mut p, "Picture");
    click_text(&ctx, &mut p, "Wikipedia Photo");
    assert_eq!(p.state.own_picture("the example band"), Some(playerstate::PICTURE_PHOTO));
    run_until(&ctx, &mut p, "the photo again", |p| photo(p, &band).is_some());
    let tex = photo(&p, &band).unwrap();
    assert_eq!(drawn(&ctx, &mut p, tex).len(), 1, "the photo on that card");
    // its page follows, with the description whatever the picture
    p.go(Page::Group("artists", "The Example Band".into()));
    settle(&ctx, &mut p, 3);
    assert_eq!(drawn(&ctx, &mut p, tex).len(), 1, "and at the top of its page");
    let picture = p.webinfo.picture_rect.unwrap().center();
    right_click(&ctx, &mut p, picture);
    click_text(&ctx, &mut p, "Album Covers");
    assert_eq!(p.state.own_picture("The Example Band"), None, "the page's own choice is kept as none");
    let (texts, _) = settle(&ctx, &mut p, 2);
    assert!(drawn(&ctx, &mut p, tex).is_empty() && has(&texts, "The Example Band is an English band"), "the cover, and the description");

    // ---- a photo of the user's own comes first, until another picture is chosen for the artist
    let mine = tmp.join("mine.png");
    std::fs::write(&mine, picture_of_mine()).unwrap();
    p.set_artist_photo("The Example Band", &mine);
    let own = p.artist_chosen("The Example Band").expect("the chosen photo").0.id();
    assert_eq!(drawn(&ctx, &mut p, own).len(), 1);
    right_click(&ctx, &mut p, picture);
    click_text(&ctx, &mut p, "Album Covers");
    assert!(drawn(&ctx, &mut p, own).is_empty() && p.artist_chosen("The Example Band").is_some(), "the file is kept");
    right_click(&ctx, &mut p, picture);
    click_text(&ctx, &mut p, "Your Photo");
    assert_eq!(drawn(&ctx, &mut p, own).len(), 1, "and chosen again");

    // ---- Composers: the writer's photo, found through a song; the band's own photo
    p.reset_artist_photo("The Example Band");
    p.go(Page::Composers);
    run_until(&ctx, &mut p, "the composer's photo", |p| photo(p, &writer).is_some() && photo(p, &band).is_some());
    let (w, b) = (photo(&p, &writer).unwrap(), photo(&p, &band).unwrap());
    let (at_w, at_b) = (drawn(&ctx, &mut p, w), drawn(&ctx, &mut p, b));
    assert!(at_w.len() == 1 && card(&p, "Ada Writer").expand(1.0).contains_rect(at_w[0]), "{at_w:?}");
    assert!(at_b.len() == 1 && card(&p, "The Example Band").expand(1.0).contains_rect(at_b[0]), "a composer who is an artist: {at_b:?}");
    assert!(p.group_cards.last().is_some_and(|c| c.2), "the songs without a composer stay a folder, last");
    let seen = fake.seen.lock().unwrap().clone();
    assert!(seen.iter().any(|(x, _)| x.starts_with("/ws/2/work?") && x.contains("Slow+Rain") && x.contains("Ada+Writer")), "{seen:?}");
    assert!(!seen.iter().any(|(x, _)| x.starts_with("/ws/2/work?") && x.contains("Overture")), "an artist is not looked up twice");
    // the Sort button, as Artists has it
    assert_eq!(p.card_order("composers"), ("name", false));
    p.set_card_order("composers", "songs", true);
    settle(&ctx, &mut p, 2);
    assert_eq!(p.group_cards[0].0, "Ada Writer", "two songs");
    assert!(p.group_cards.last().is_some_and(|c| c.2), "the folder last in any order");

    // ---- a composer's page: the photo, the description, the albums and the songs
    p.go(Page::Group("composers", "Ada Writer".into()));
    let (texts, backdrops) = settle(&ctx, &mut p, 4);
    assert_eq!((drawn(&ctx, &mut p, w).len(), backdrops), (1, 1), "the photo on its colour");
    assert!(has(&texts, "Composer · 1 album, 2 songs") && has(&texts, "The Example Band is an English band"), "{texts:?}");
    let y = |what: &str| texts.iter().find(|(t, _)| t == what).map(|(_, r)| r.top()).unwrap_or_else(|| panic!("{what}: {texts:?}"));
    assert!(y("Albums") < y("Quiet Hours") && y("Quiet Hours") < y("Songs"), "the album cards, then the songs");
    assert!(y("Slow Rain") > y("Songs"), "{texts:?}");
    // (the page scrolls as a whole under its head: the songs come up on a low window)
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(600.0, 600.0)), wheel(-2000.0)]);
    let (texts, _) = settle(&ctx, &mut p, 3);
    let bottom = |what: &str| texts.iter().find(|(t, _)| t == what).map(|(_, r)| r.bottom()).unwrap_or(f32::MAX);
    assert!(bottom("Small Hours") < H && bottom("Composer · 1 album, 2 songs") < 300.0, "{texts:?}");
    assert!(!has(&texts, "Coda"), "only the composer's songs");
    // the folder of the songs without one keeps its plain list
    p.go(Page::Group("composers", p.lib.composers.last().unwrap().name.clone()));
    let (texts, backdrops) = settle(&ctx, &mut p, 3);
    assert!(backdrops == 0 && p.webinfo.picture_rect.is_none() && has(&texts, "Headlights"), "{texts:?}");

    // ---- photos beyond the limit leave the memory unless they are shown, and come back
    // (once the background run is over too: its last lookups are asks of their own)
    run_until(&ctx, &mut p, "the end of the background run", |p| p.webinfo_idle() && p.webinfo_progress().is_none());
    p.go(Page::Composers);
    settle(&ctx, &mut p, 3);
    p.webinfo_let_photos_go(0);
    assert!(photo(&p, &writer).is_some() && photo(&p, &band).is_some(), "both are on the page");
    p.go(Page::AllSongs);
    settle(&ctx, &mut p, 3);
    p.webinfo_let_photos_go(1);
    assert_eq!([photo(&p, &writer), photo(&p, &band)].iter().flatten().count(), 1, "one is kept");
    let n = fake.seen.lock().unwrap().len();
    p.go(Page::Composers);
    run_until(&ctx, &mut p, "the photo from the store", |p| photo(p, &writer).is_some() && photo(p, &band).is_some());
    assert_eq!(fake.seen.lock().unwrap().len(), n, "nothing is asked again");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

fn picture_of_mine() -> Vec<u8> {
    picture(120, 120, [20, 40, 220])
}

/// Android 1.18.0: the same on a phone: a composer's page has the photo across its top, the albums
/// and the songs; its ⋯ has Picture; the button beside the page's search chooses for the page.
#[test]
fn the_phone_composer_page_118() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-webinfo118-{}", std::process::id()));
    isolate(&tmp);
    let fake = fake_services();
    let _server = Server;
    let _metered = Metered;
    Metered::on(false);
    std::env::set_var(realhires::webinfo::SERVER_ENV, &fake.url);
    let ctx = egui::Context::default();
    let songs = [("Slow Rain", "Lone Fiddler", "Quiet Hours", "2010"), ("Small Hours", "Lone Fiddler", "Quiet Hours", "2010")];
    let mut p = player(&ctx, &tmp, &songs, "Quiet Hours");
    for _ in 0..3 {
        phone_frame(&ctx, &mut p, vec![]);
    }
    let writer = realhires::webinfo::composer_key("Ada Writer", &["en"]);
    p.go(Page::Composers);
    let t0 = Instant::now();
    let photo = loop {
        let (_, pictures) = phone_frame(&ctx, &mut p, vec![]);
        let tex = p.webinfo.artists.get(&writer).and_then(|a| a.as_ref()).and_then(|a| a.tex.as_ref()).map(|t| t.id());
        if let Some(tex) = tex.filter(|t| pictures.iter().any(|(id, _)| id == t)) {
            break tex;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for the card's photo: {:?}", fake.seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(10));
    };
    // the composer's page
    p.go(Page::Group("composers", "Ada Writer".into()));
    for _ in 0..3 {
        phone_frame(&ctx, &mut p, vec![]);
    }
    let (texts, pictures) = phone_frame(&ctx, &mut p, vec![]);
    assert!(pictures.iter().any(|(id, r)| *id == photo && r.width() >= 411.0 && r.top() <= 0.5), "the photo at the top: {pictures:?}");
    assert!(p.phone.hit("artist_about").is_some() && has(&texts, "Albums"), "{texts:?}");
    // its songs, further down the page
    for _ in 0..3 {
        phone_frame(&ctx, &mut p, vec![Event::PointerMoved(pos2(200.0, 600.0)), wheel(-2000.0)]);
    }
    let (texts, _) = phone_frame(&ctx, &mut p, vec![]);
    assert!(has(&texts, "Songs") && has(&texts, "Slow Rain") && has(&texts, "Small Hours"), "{texts:?}");
    let row = p.phone.rows.iter().find(|(path, _, _)| p.lib.track(path).is_some_and(|t| t.title == "Small Hours")).expect("the song's row").1;
    assert!(row.bottom() < 915.0, "{row:?}");
    phone_tap(&ctx, &mut p, pos2(row.left() + 120.0, row.center().y));
    assert!(p.now.as_ref().is_some_and(|n| p.lib.track(&n.path).is_some_and(|t| t.title == "Small Hours")), "a tap plays it");
    // Picture in its ⋯
    let more = p.phone.hit("hero_more").expect("⋯").center();
    phone_tap(&ctx, &mut p, more);
    let tap_text = |p: &mut Player, what: &str| {
        let (texts, _) = phone_frame(&ctx, p, vec![]);
        let at = texts.iter().rev().find(|(t, _)| t == what).map(|(_, r)| r.center());
        phone_tap(&ctx, p, at.unwrap_or_else(|| panic!("{what:?} is not drawn: {texts:?}")));
    };
    tap_text(&mut p, "Picture");
    tap_text(&mut p, "Album Covers");
    assert_eq!(p.state.own_picture("Ada Writer"), Some(playerstate::PICTURE_COVER));
    let (_, pictures) = phone_frame(&ctx, &mut p, vec![]);
    assert!(!pictures.iter().any(|(id, _)| *id == photo), "the album's cover instead: {pictures:?}");
    // the page's button
    p.phone_back();
    p.go(Page::Composers);
    for _ in 0..3 {
        phone_frame(&ctx, &mut p, vec![]);
    }
    let button = p.webinfo.page_button.expect("the button beside the search icon");
    assert!(button.right() < 412.0 && button.bottom() < 200.0, "{button:?}");
    phone_tap(&ctx, &mut p, button.center());
    tap_text(&mut p, "Album Covers");
    assert_eq!(p.state.page_picture("composers"), playerstate::PICTURE_COVER);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

fn wheel(dy: f32) -> Event {
    Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown }
}
