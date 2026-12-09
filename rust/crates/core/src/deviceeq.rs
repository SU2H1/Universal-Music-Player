//! 2.14 (issue #13 item 7): an equalizer chosen automatically by the output device or the
//! kind of device.  The user's rules (2026-12-08): each device has a fixed paired preset (its
//! default EQ); an EQ picked by hand lasts only for that session and never changes the
//! pairing, so the next launch of the app (or a change of output device) goes back to the
//! paired preset.  2026-12-09 ("Device EQ should win"): while a paired preset is in use it
//! plays every song, those with an equalizer of their own too (`song_eq_states()` is empty).
//!
//! A pairing is kept in player.json's "device_eq" (`PlayerState::device_eq`) under the key
//! "device:<name>" (one device, by the name the system gives it) or "kind:<kind>" (every
//! device of a kind, `KINDS`), with a choice as a song's own equalizer has it ("off",
//! "builtin:<preset>", "mine:<preset>", `playerstate::clean_song_eq()`).  A device's own
//! pairing wins over its kind's.  The kind is read from the device's name, which is all every
//! system gives ("Headphones (Realtek USB Audio)", "External Headphones", "HDMI / DisplayPort").

/// The kinds of device a pairing can be for, in the order a name is tried against them (a
/// name that says both, such as "Headphones (USB Audio)", is of the first).  English, shown
/// with `i18n::tr()`.
pub const KINDS: [&str; 4] = ["Headphones", "HDMI and TV outputs", "USB audio devices", "Speakers"];

/// Words of a device's name that say its kind (casefolded; a word that contains one counts,
/// "tv" only as a whole word).  The Japanese names are Windows' own in Japanese.
const HEADPHONES: [&str; 9] = ["headphone", "headset", "earphone", "earbud", "airpods", "buds", "ヘッドホン", "ヘッドフォン", "イヤホン"];
const TV: [&str; 4] = ["hdmi", "displayport", "television", "テレビ"];
const USB: [&str; 1] = ["usb"];
const SPEAKERS: [&str; 2] = ["speaker", "スピーカー"];

/// Setting `device_eq_wins` (the user's ask of 2026-12-09, "Add option to choose which
/// overrides it"): what plays a song with an equalizer of its own while the output device's
/// paired preset is in use.  The first is the default ("Device EQ should win").
pub const WINS: [&str; 2] = ["The device's paired preset", "The song's own equalizer"];

/// Whether the device's paired preset plays the songs with an equalizer of their own too.
pub fn device_wins(setting: &str) -> bool {
    setting != WINS[1]
}

/// At most this many pairings are kept (a device's name is at most `MAX_NAME` characters).
pub const MAX_PAIRINGS: usize = 100;
pub const MAX_NAME: usize = 200;

/// The kind of device `name` says, if any.
pub fn kind_of(name: &str) -> Option<&'static str> {
    let lower = crate::pyunicode::casefold(name);
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.iter().any(|k| w.contains(k)));
    if has(&HEADPHONES) {
        Some(KINDS[0])
    } else if has(&TV) || words.contains(&"tv") {
        Some(KINDS[1])
    } else if has(&USB) {
        Some(KINDS[2])
    } else if has(&SPEAKERS) {
        Some(KINDS[3])
    } else {
        None
    }
}

/// The key of one device's pairing.
pub fn device_key(name: &str) -> String {
    format!("device:{name}")
}

/// The key of a kind's pairing.
pub fn kind_key(kind: &str) -> String {
    format!("kind:{kind}")
}

/// A key as kept, or "" when it is not one: "device:<name>" with a name of at most
/// `MAX_NAME` characters, or "kind:<kind>" of `KINDS`.
pub fn clean_key(key: &str) -> String {
    if let Some(name) = key.strip_prefix("device:") {
        let name = name.trim();
        if !name.is_empty() && name.chars().count() <= MAX_NAME {
            return device_key(name);
        }
    } else if let Some(kind) = key.strip_prefix("kind:") {
        if KINDS.contains(&kind) {
            return key.to_string();
        }
    }
    String::new()
}

/// The device's name or the kind of a key ("" for anything else).
pub fn key_name(key: &str) -> &str {
    key.strip_prefix("device:").or_else(|| key.strip_prefix("kind:")).unwrap_or("")
}

pub fn is_kind_key(key: &str) -> bool {
    key.starts_with("kind:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_read_from_the_names_systems_give() {
        assert_eq!(kind_of("Headphones (Realtek(R) Audio)"), Some("Headphones"));
        assert_eq!(kind_of("External Headphones"), Some("Headphones"));
        assert_eq!(kind_of("AirPods Pro"), Some("Headphones"));
        assert_eq!(kind_of("Galaxy Buds2"), Some("Headphones"));
        assert_eq!(kind_of("ヘッドホン (Realtek USB Audio)"), Some("Headphones"), "Windows in Japanese");
        assert_eq!(kind_of("Headphones (2- USB Audio Device)"), Some("Headphones"), "the first kind it says");
        assert_eq!(kind_of("LG TV SSCR2 (NVIDIA High Definition Audio)"), Some("HDMI and TV outputs"));
        assert_eq!(kind_of("Built-in Audio Digital Stereo (HDMI)"), Some("HDMI and TV outputs"));
        assert_eq!(kind_of("Speakers (2- USB Audio DAC)"), Some("USB audio devices"));
        assert_eq!(kind_of("MacBook Pro Speakers"), Some("Speakers"));
        assert_eq!(kind_of("スピーカー (Realtek(R) Audio)"), Some("Speakers"));
        assert_eq!(kind_of("Built-in Audio Analog Stereo"), None);
        assert_eq!(kind_of("Hotvent Audio"), None, "tv only as a word");
    }

    #[test]
    fn keys_are_kept_clean() {
        assert_eq!(clean_key("device:  Studio Monitors "), "device:Studio Monitors");
        assert_eq!(clean_key("kind:Headphones"), "kind:Headphones");
        assert_eq!(clean_key("kind:Toasters"), "");
        assert_eq!(clean_key("device:"), "");
        assert_eq!(clean_key(&format!("device:{}", "x".repeat(MAX_NAME + 1))), "");
        assert_eq!(clean_key("Headphones"), "");
        assert_eq!(key_name("kind:Speakers"), "Speakers");
        assert_eq!(key_name("device:DAC"), "DAC");
    }
}
