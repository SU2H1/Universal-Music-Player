//! The Japanese catalog (`assets/lang/ja.json`): built from its sources in
//! `i18n/ja/`, complete for every text the app shows, placeholders kept, the
//! style followed and the patterns in a safe order.
//!
//! These replaced the Python version's `tests/test_i18n.py` when development
//! moved to Rust only (2026-12-03).  `tools/i18n_keys.py` lists the missing
//! texts and rebuilds the catalog (`--merge`).
//!
//! A core table that the app shows through `tr()`/`tr_name()` (labels, choices,
//! fixed messages) must be added to `core_texts()` below.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use realhires::i18n::{self, match_template, placeholders};
use realhires::json::{self, Value};
use realhires::settings::{Kind, Settings, GROUPS};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn object(v: &Value, key: &str) -> Vec<(String, String)> {
    v.get(key)
        .and_then(|t| t.as_object())
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

fn catalog() -> Value {
    json::parse(&std::fs::read_to_string(root().join("assets/lang/ja.json")).unwrap()).unwrap()
}

/// The catalog the sources give: files in name order, the first translation of a text wins.
fn merged() -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut names: Vec<_> = std::fs::read_dir(root().join("i18n/ja"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().map_or(false, |x| x == "json"))
        .collect();
    names.sort();
    let (mut strings, mut patterns): (Vec<(String, String)>, Vec<(String, String)>) = (vec![], vec![]);
    for path in names {
        let part = json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for (table, out) in [("strings", &mut strings), ("patterns", &mut patterns)] {
            for (k, v) in object(&part, table) {
                if !v.is_empty() && !out.iter().any(|(x, _)| *x == k) {
                    out.push((k, v));
                }
            }
        }
    }
    (strings, patterns)
}

#[test]
fn catalog_is_built_from_its_sources() {
    let cat = catalog();
    let (strings, patterns) = merged();
    assert!(object(&cat, "strings") == strings && object(&cat, "patterns") == patterns,
        "the catalog is not current, run: python3 tools/i18n_keys.py --merge");
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('\n') => {
                while it.peek().map_or(false, |c| c.is_whitespace()) {
                    it.next();
                }
            }
            Some('u') => {
                it.next(); // {
                let hex: String = it.by_ref().take_while(|c| *c != '}').collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
            }
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// Every literal of `tr!("…")` and `n_!("…")` in the desktop app's source.
fn gui_literals() -> BTreeMap<String, String> {
    let dir = root().join("rust/crates/gui/src");
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    let mut out = BTreeMap::new();
    for path in names.into_iter().filter(|p| p.extension().map_or(false, |x| x == "rs")) {
        let src = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n"); // a Windows checkout has CRLF
        for mac in ["tr!(", "n_!("] {
            let mut from = 0;
            while let Some(i) = src[from..].find(mac) {
                let start = from + i;
                from = start + mac.len();
                // a whole macro name, not the end of another identifier
                let prev = src[..start].chars().next_back();
                if prev.map_or(false, |c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = src[from..].trim_start();
                let Some(body) = rest.strip_prefix('"') else { continue };
                let mut end = None;
                let mut escaped = false;
                for (j, c) in body.char_indices() {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        end = Some(j);
                        break;
                    }
                }
                let text = unescape(&body[..end.unwrap()]);
                let line = src[..start].matches('\n').count() + 1;
                out.entry(text).or_insert_with(|| format!("{}:{line}", path.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    out
}

/// The core's tables that the app shows translated.
fn core_texts() -> Vec<String> {
    let mut out: Vec<String> = GROUPS.iter().map(|s| s.to_string()).collect();
    for f in Settings::field_info() {
        out.push(f.label.into());
        if f.name != "jobs" {
            out.push(f.help.clone()); // the jobs help names this computer's CPU count: a pattern
        }
        if matches!(f.kind, Kind::Choice | Kind::Multi) && !["colormap", "language", "shown_verdicts"].contains(&f.name) {
            out.extend(f.choices.iter().map(|s| s.to_string()));
        }
    }
    use realhires::{eq, layout, moods, playerror, recommend, stats, themes, trash};
    out.extend(eq::PRESETS.iter().map(|(n, _)| n.to_string()));
    out.push(eq::CUSTOM.into());
    out.extend(themes::BUILTIN.iter().map(|(n, _, _)| n.to_string()));
    out.push(themes::SYSTEM.into());
    for table in [&stats::PERIODS[..], &stats::WEEKDAYS[..], &stats::MONTHS[..], &stats::FULL_MONTHS[..]] {
        out.extend(table.iter().map(|s| s.to_string()));
    }
    for table in [&moods::TEMPOS[..], &moods::ENERGIES[..], &moods::MOODS[..]] {
        out.extend(table.iter().map(|s| s.to_string()));
    }
    out.push(moods::ESTIMATE_NOTE.into());
    for (_, name, text) in recommend::MIXES {
        out.push(name.into());
        out.push(text.into());
    }
    out.push(recommend::HOW_NOTE.into());
    out.push(recommend::EMPTY_NOTE.into());
    // 2.6 (1ab): Delete Song… (where files go, and the sentences of a refusal)
    out.push(trash::RECYCLE_BIN.into());
    out.push(trash::TRASH.into());
    out.extend(trash::MESSAGES.iter().map(|s| s.to_string()));
    // 2.6 (1z): the sentence of a song that cannot be played, shown in the LCD
    out.extend(playerror::SENTENCES.iter().chain(playerror::CAUSES.iter()).map(|s| s.to_string()));
    // 2.13 (item 10): a song of another computer, and one a network player did not take
    out.extend(playerror::CUTS.iter().chain([&playerror::CUT_CAUSE]).map(|s| s.to_string())); // 2.38.2
    out.extend([playerror::NETWORK_SENTENCE, playerror::NETWORK_CAUSE, playerror::PLAYER_SENTENCE, playerror::PLAYER_CAUSE].map(String::from));
    // 2.50.2: why a song is converted for a TV (the Playback info's Resampling row)
    out.push(realhires::audioout::STEADY.into());
    // 2.13 (item 10, third batch): the paired remote's sentences
    out.extend(realhires::remote::SENTENCES.iter().map(|s| s.to_string()));
    // 2.55: the connection from any network
    out.extend(realhires::link::SENTENCES.iter().map(|s| s.to_string()));
    // 2.53: Play On a paired computer
    out.extend(realhires::playthere::SENTENCES.iter().map(|s| s.to_string()));
    // 2.45: a phone on a USB cable
    out.extend(realhires::phoneusb::SENTENCES.iter().map(|s| s.to_string()));
    // 2.29: the phone's page
    out.extend(realhires::remote::PAGE_TEXTS.iter().map(|s| s.to_string()));
    for (_, name) in layout::SIDEBAR.iter().chain(layout::FOOT.iter()).chain(layout::LIBRARY.iter()) {
        out.push(name.to_string());
    }
    // 2.6 (1ar): the options of the shuffle button's menu
    out.extend(realhires::playqueue::KEEP_OPTIONS.iter().map(|k| realhires::playqueue::keep_label(k).to_string()));
    // 2.7 (item 6): the add-ons' sentences
    out.extend(realhires::addons::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    out.extend(realhires::addonindex::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    // 2.8 (item 15): the updates' reasons
    out.extend(realhires::update::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    // 2.8 (item 13): the library data's reasons
    out.extend(realhires::scrobble::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    out.extend(realhires::discord::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    out.extend(realhires::librarydata::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    // 2.9 (item 11): the genre map's credit in About and the messages of the Song Map's changes
    out.push(realhires::genremap::CREDIT.into());
    out.extend(realhires::genremap::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    // 2.11 (the themes): the layouts' styles, the Library page's chips, a playlist's own cover
    out.extend(layout::STYLE_LABELS.iter().map(|(_, s)| s.to_string()));
    // issue #13 item 9: how a phone's full-screen player shows the cover
    out.extend(layout::PHONE_COVER_LABELS.iter().map(|(_, s)| s.to_string()));
    out.extend(layout::ETHICAL_SECTIONS.iter().chain(layout::ETHICAL_NAMES.iter()).map(|(_, s)| s.to_string()));
    out.extend(layout::SKINHEAD_TABS.iter().map(|(_, s)| s.to_string()));
    out.extend(realhires::rail::CHIPS.iter().map(|(_, s)| s.to_string()));
    // 2.14: the kinds of output device the equalizer is paired with
    out.extend(realhires::deviceeq::KINDS.iter().map(|s| s.to_string()));
    // 2.43: the sentences of copying songs to a phone
    out.extend(realhires::transfer::SENTENCES.iter().map(|s| s.to_string()));
    // Android 1.10: ...and of loading another computer's songs onto it
    out.extend(realhires::download::SENTENCES.iter().map(|s| s.to_string()));
    // 2.16: the connected library's sentences
    out.extend(realhires::connlib::SENTENCES.iter().map(|s| s.to_string()));
    // Android 1.15.1: why the phone does not know where it is
    out.extend(realhires::places::OWN_SENTENCES.iter().map(|s| s.to_string()));
    // 2.18: the ReplayGain scanner's sentences
    out.extend(realhires::rgscan::SENTENCES.iter().map(|s| s.to_string()));
    // 2.19: the converter's sentences
    out.extend(realhires::convert::SENTENCES.iter().map(|s| s.to_string()));
    // 2.26: the CD ripper's sentences and its credit in About
    out.extend(realhires::cdrip::SENTENCES.iter().map(|s| s.to_string()));
    out.push(realhires::cdrip::ABOUT_CREDIT.into());
    // 2.27 (item 3b): the CD burner's sentences
    out.extend(realhires::cdburn::SENTENCES.iter().map(|s| s.to_string()));
    // 2.15: the fidelity and DSP scores' words and fixed sentences
    out.extend(realhires::fidelity::WORDS.iter().chain(realhires::fidelity::DSP_WORDS.iter()).map(|s| s.to_string()));
    out.extend(realhires::fidelity::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    // 2.28: the stages measured together, named in the fidelity score's sentence
    out.extend(realhires::fidelity::STAGES.iter().map(|s| s.to_string()));
    out.extend(realhires::plcover::FIXED_MESSAGES.iter().map(|s| s.to_string()));
    out.extend([realhires::profiles::UNREADABLE_PICTURE, realhires::profiles::PICTURE_NOT_SAVED].map(String::from)); // 2.28
    out.extend(realhires::profiles::PREMADE.iter().map(|(_, n)| n.to_string())); // 2.28
    out.extend(i18n::PLACEHOLDER_NAMES.iter().map(|s| s.to_string()));
    out.extend(i18n::VERDICT_NAMES.iter().map(|s| s.to_string()));
    out.retain(|t| !t.trim().is_empty());
    out
}

#[test]
fn every_text_of_the_app_has_a_japanese_translation() {
    let strings: BTreeMap<String, String> = object(&catalog(), "strings").into_iter().collect();
    let literals = gui_literals();
    assert!(literals.len() > 900, "only {} texts found in the app's source", literals.len());
    let mut missing: Vec<String> =
        literals.iter().filter(|(k, _)| !strings.contains_key(*k)).map(|(k, w)| format!("{k:?} ({w})")).collect();
    missing.extend(core_texts().into_iter().filter(|k| !strings.contains_key(k)).map(|k| format!("{k:?} (core)")));
    assert!(missing.is_empty(), "{} texts without Japanese (python3 tools/i18n_keys.py lists them):\n{}",
        missing.len(), missing.join("\n"));
}

#[test]
fn translations_keep_the_placeholders() {
    let cat = catalog();
    for table in ["strings", "patterns"] {
        for (k, v) in object(&cat, table) {
            let (mut a, mut b) = (placeholders(&k), placeholders(&v));
            a.sort();
            b.sort();
            assert_eq!(a, b, "{table}: {k:?} -> {v:?}");
        }
    }
    for (k, _) in object(&cat, "patterns") {
        assert!(!placeholders(&k).is_empty(), "a pattern without placeholders: {k:?}");
        assert!(!k.contains("}{"), "two placeholders must be separated by text: {k:?}");
    }
}

#[test]
fn translations_follow_the_style() {
    let strings: BTreeMap<String, String> = object(&catalog(), "strings").into_iter().collect();
    for (en, ja) in &strings {
        if en.ends_with('…') && en.chars().count() < 40 {
            assert!(ja.ends_with('…'), "a menu entry or button that opens a window: {en:?} -> {ja:?}");
        }
    }
    assert_eq!(strings["Library"], "ライブラリ");
    assert_eq!(strings["Settings"], "設定");
}

/// A text the template gives: every {name:num} filled with 7, every {name} with `value`.
fn sample(template: &str, value: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else { break };
        let inner = &rest[i + 1..i + j];
        let ident = inner.trim_end_matches(":num");
        if !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push_str(if inner.ends_with(":num") { "7" } else { value });
        } else {
            out.push_str(&rest[i..i + j + 1]);
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

#[test]
fn no_pattern_takes_the_texts_of_a_later_one() {
    // The first pattern that matches wins, so a general one ("Could not save {file}: {error}") must
    // come after the specific ones it would also match.
    let patterns: Vec<String> = object(&catalog(), "patterns").into_iter().map(|(k, _)| k).collect();
    for (j, later) in patterns.iter().enumerate() {
        for value in ["x", "a b", "x.flac"] {
            let text = sample(later, value);
            for earlier in &patterns[..j] {
                assert!(match_template(earlier, &text).is_none(), "{earlier:?} takes {text:?} from {later:?}");
            }
        }
    }
}
