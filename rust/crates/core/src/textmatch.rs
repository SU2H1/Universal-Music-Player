//! Matching the words typed into a search box against names (2.6, item 1ac: the search box
//! of every page; item 2's main search is to use it too).  Case, accents and punctuation are
//! ignored and parts of words count, so "weeknd" finds "The Weeknd", "beyonce" finds
//! "Beyoncé", "AC DC" (or "acdc") finds "AC/DC" and "strasse" finds "Straße".  Japanese and
//! every other script match themselves: apart from NFKD's width folding ("ｶﾞｰﾙ" is
//! "ガール", "ＡＢＣ" is "abc") kana and kanji stay as they are, so "か" does not find "が".
//!
//! Rust only (2.6): the Python app is being retired, so this module has no Python twin and
//! no vectors; its tests are below.
//!
//! How a text is folded (`fold()`): NFKD, then Python's `casefold()` (`pyunicode`), then
//! every combining mark is dropped (the accents) except the kana voicing marks U+3099 and
//! U+309A, letters and numbers of every script (`pyunicode::is_alnum()`) are kept,
//! whitespace becomes one space, and everything else (punctuation and symbols) is removed,
//! so that "AC/DC" becomes "acdc" and "Don't" "dont".  A kana voicing mark is put back on its
//! kana (NFC), so "が" stays one letter.  A query is folded the same way and split into
//! words, and an item matches when every word occurs somewhere in its folded fields.

use crate::pyunicode;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The kana voicing marks (dakuten and handakuten, combining): marks that are kept, so that
/// "が" is not folded to "か".
const KANA_MARKS: [char; 2] = ['\u{3099}', '\u{309A}'];

/// `text` folded for matching (see the module's notes): lower case, without accents and
/// punctuation, words separated by one space, no space at either end.
pub fn fold(text: &str) -> String {
    let decomposed: String = text.nfkd().collect();
    let folded = pyunicode::casefold(&decomposed);
    let mut out = String::with_capacity(folded.len());
    let mut after_space = true; // no space at the start
    let mut kana = false;
    for c in folded.chars() {
        if KANA_MARKS.contains(&c) {
            out.push(c);
            after_space = false;
            kana = true;
        } else if is_combining_mark(c) {
            // an accent: dropped
        } else if pyunicode::is_alnum(c) {
            out.push(c);
            after_space = false;
        } else if pyunicode::is_space(c) {
            if !after_space {
                out.push(' ');
                after_space = true;
            }
        }
        // punctuation and symbols: removed
    }
    if out.ends_with(' ') {
        out.pop();
    }
    if kana {
        // the voicing marks back on their kana (NFKD took them off)
        out = out.nfc().collect();
    }
    out
}

/// Several fields (a song's title, artist, album…) folded into one text, separated by a
/// space, so that a word typed may occur in any of them but never across two.
pub fn fold_fields(fields: &[&str]) -> String {
    let mut out = String::new();
    for f in fields {
        let f = fold(f);
        if f.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&f);
    }
    out
}

/// What was typed into a search box, folded and split into words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
}

impl Query {
    pub fn new(typed: &str) -> Query {
        Query { words: fold(typed).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect() }
    }

    /// Nothing to look for (nothing typed, or only spaces and punctuation): everything matches.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The folded words.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// Whether `folded` (a text made by `fold()` or `fold_fields()`) holds every word, as a
    /// whole word or a part of one.
    pub fn matches_folded(&self, folded: &str) -> bool {
        self.words.iter().all(|w| folded.contains(w.as_str()))
    }

    /// Whether these fields hold every word (each word in any of them).
    pub fn matches(&self, fields: &[&str]) -> bool {
        self.is_empty() || self.matches_folded(&fold_fields(fields))
    }
}

/// Whether the words of `typed` all occur in `fields` (see `Query`).
pub fn matches(typed: &str, fields: &[&str]) -> bool {
    Query::new(typed).matches(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_drops_case_accents_punctuation_and_extra_spaces() {
        assert_eq!(fold("The Weeknd"), "the weeknd");
        assert_eq!(fold("Beyoncé"), "beyonce");
        assert_eq!(fold("Sigur Rós"), "sigur ros");
        assert_eq!(fold("AC/DC"), "acdc");
        assert_eq!(fold("Don't Stop Me Now"), "dont stop me now");
        assert_eq!(fold("Signal & Noise"), "signal noise");
        assert_eq!(fold("  a \t b\n "), "a b");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("ＡＢＣ　２０２４"), "abc 2024", "full-width letters, digits and space");
        assert_eq!(fold("İstanbul"), "istanbul");
        assert_eq!(fold("Ⅳ ①"), "iv 1");
        assert_eq!(fold("♪ ... !!"), "");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn japanese_matches_itself_with_only_width_folded() {
        assert_eq!(fold("宇多田ヒカル"), "宇多田ヒカル");
        assert_eq!(fold("ガール"), "ガール", "the voicing mark stays on its kana");
        assert_eq!(fold("ｶﾞｰﾙ"), "ガール", "half-width katakana are folded to full width");
        assert_eq!(fold("ポール・マッカートニー"), "ポールマッカートニー", "the middle dot is punctuation");
        assert_eq!(fold("ぱぴぷぺぽ"), "ぱぴぷぺぽ");
        assert!(matches("ヒカル", &["宇多田ヒカル"]));
        assert!(matches("ｶﾞｰﾙ", &["ガールズ"]));
        assert!(matches("が", &["がっこう"]));
        assert!(!matches("か", &["がっこう"]), "か is not が");
        assert!(!matches("は", &["ぱぴぷ"]), "は is not ぱ");
        assert!(matches("ポール マッカートニー", &["ポール・マッカートニー"]));
        assert!(matches("東京 事変", &["東京事変"]));
    }

    #[test]
    fn every_word_must_occur_as_a_word_or_a_part_of_one() {
        assert!(matches("weeknd", &["The Weeknd"]));
        assert!(matches("the weeknd", &["The Weeknd"]));
        assert!(matches("THE   WEEKND", &["The Weeknd"]));
        assert!(!matches("weekend", &["The Weeknd"]));
        assert!(matches("beyonce", &["Beyoncé"]));
        assert!(matches("Beyoncé", &["Beyonce"]));
        assert!(matches("AC DC", &["AC/DC"]));
        assert!(matches("acdc", &["AC/DC"]));
        assert!(matches("ac/dc", &["AC/DC"]));
        assert!(matches("dont", &["Don't Stop"]));
        assert!(matches("don't", &["Dont Stop"]));
        assert!(matches("eek", &["The Weeknd"]), "a part of a word");
        // the words may be in different fields, in any order
        assert!(matches("starboy weeknd", &["Starboy", "The Weeknd", "Starboy (Deluxe)"]));
        assert!(!matches("weeknd thriller", &["Starboy", "The Weeknd"]));
        // but a word never runs across two fields
        assert!(!matches("boythe", &["Starboy", "The Weeknd"]));
    }

    #[test]
    fn a_query_without_words_matches_everything() {
        for typed in ["", "   ", "!!", "/ & -"] {
            let q = Query::new(typed);
            assert!(q.is_empty(), "{typed:?}");
            assert!(q.matches(&["anything"]));
            assert!(q.matches(&[]));
        }
        let q = Query::new("  Velvet   static ");
        assert_eq!(q.words(), ["velvet", "static"]);
        assert!(q.matches_folded(&fold_fields(&["Velvet Static", "", "Electronic"])));
        assert_eq!(fold_fields(&["A", "", "  ", "B/C"]), "a bc");
    }
}
