//! Tag tools (2.5, `docs/player-spec.md` "11d"), the counterpart of
//! `realhires/tagformat.py`: the pattern language (`%title%`, `$upper(x)`…; see the
//! Python module's header for its rules), reading file names with a pattern, safe file
//! names, the case functions, find and replace, the plans of the Tag Tools window,
//! renaming files from their tags, and the All Tags view.  Every answer is checked
//! against Python's (`rust/tools/gen_tagformat_vectors.py` → `python_tagformat.json`).

use std::collections::HashSet;

use crate::embed::{self, Frame};
use crate::json::Value;
use crate::paths::{extension, file_name, parent, stem};
use crate::probe::{self, Tags};
use crate::pyunicode::{casefold, is_space, strip};
use crate::settings::Settings;
use crate::tagedit::{self, clean_value, split_number, TagError, TagOutcome, FIELDS, MAX_VALUE};

/// The pattern cannot be used; the message is a full sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternError(pub String);

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn bad<T>(message: impl Into<String>) -> Result<T, PatternError> {
    Err(PatternError(message.into()))
}

// -------------------------------------------------------------- the fields ---

pub const PATTERN_FIELDS: [&str; 14] = [
    "title", "artist", "album", "album artist", "track", "disc", "year", "genre", "composer", "filename", "folder",
    "date", "tracktotal", "disctotal",
];
/// What `parse_name()` can fill ("year" becomes the year of the date).
pub const NAME_FIELDS: [&str; 11] =
    ["title", "artist", "album", "album artist", "track", "disc", "year", "date", "genre", "composer", "skip"];
/// `$num()` pads to at most this many digits.
pub const MAX_PAD: usize = 100;
pub const FUNCTION_LIST: &str =
    "$upper(x), $lower(x), $caps(x), $trim(x), $num(x,n), $left(x,n), $right(x,n), $replace(x,a,b), $if2(a,b)";

/// "%title%, %artist%, … %folder%" (the fields the window lists).
pub fn field_list() -> String {
    PATTERN_FIELDS[..11].iter().map(|f| format!("%{f}%")).collect::<Vec<_>>().join(", ")
}

pub fn name_field_list() -> String {
    NAME_FIELDS.iter().map(|f| format!("%{f}%")).collect::<Vec<_>>().join(", ")
}

fn function(name: &str) -> Option<(&'static str, usize)> {
    [("upper", 1), ("lower", 1), ("caps", 1), ("trim", 1), ("num", 2), ("left", 2), ("right", 2), ("replace", 3), ("if2", 2)]
        .into_iter()
        .find(|(n, _)| *n == name)
}

fn tag_of(name: &str) -> &str {
    if name == "album artist" { "album_artist" } else { name }
}

/// A field name as the tables spell it: lower case (ASCII), "_" as a space, one space
/// between words.
fn canonical(name: &str) -> String {
    let low = name.to_ascii_lowercase().replace('_', " ");
    let low = low.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match low.as_str() {
        "albumartist" => "album artist".into(),
        "tracknumber" => "track".into(),
        "discnumber" => "disc".into(),
        _ => low,
    }
}

fn ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `str(int(s))` for ASCII digits.
fn int_text(s: &str) -> String {
    let t = s.trim_start_matches('0');
    if t.is_empty() { "0".into() } else { t.into() }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Field(&'static str),
    Call(&'static str, Vec<Vec<Node>>),
}

/// A compiled pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub source: String,
    pub nodes: Vec<Node>,
}

const UNCLOSED_QUOTE: &str = "The pattern has an apostrophe (') that is never closed; write '' for an apostrophe.";
const UNCLOSED_PERCENT: &str =
    "The pattern has a % without its partner: write %title% for a field, or %% for a percent sign.";

fn find_char(s: &[char], c: char, from: usize) -> Option<usize> {
    (from..s.len()).find(|i| s[*i] == c)
}

fn text_of(s: &[char]) -> String {
    s.iter().collect()
}

fn flush(buf: &mut String, nodes: &mut Vec<Node>) {
    if !buf.is_empty() {
        nodes.push(Node::Text(std::mem::take(buf)));
    }
}

fn parse(s: &[char], mut i: usize, in_call: bool) -> Result<(Vec<Node>, usize), PatternError> {
    let mut nodes = vec![];
    let mut buf = String::new();
    let mut brackets = 0usize;
    let n = s.len();
    let at = |i: usize, c: char| s.get(i) == Some(&c);
    while i < n {
        let c = s[i];
        if c == '\'' {
            if at(i + 1, '\'') {
                buf.push('\'');
                i += 2;
                continue;
            }
            let Some(j) = find_char(s, '\'', i + 1) else { return bad(UNCLOSED_QUOTE) };
            buf.extend(&s[i + 1..j]);
            i = j + 1;
            continue;
        }
        if c == '%' {
            if at(i + 1, '%') {
                buf.push('%');
                i += 2;
                continue;
            }
            let Some(j) = find_char(s, '%', i + 1) else { return bad(UNCLOSED_PERCENT) };
            let written = text_of(&s[i + 1..j]);
            let name = canonical(&written);
            let Some(field) = PATTERN_FIELDS.iter().find(|f| **f == name) else {
                return bad(format!("There is no field %{written}%. The fields are: {}.", field_list()));
            };
            flush(&mut buf, &mut nodes);
            nodes.push(Node::Field(field));
            i = j + 1;
            continue;
        }
        if c == '$' {
            if at(i + 1, '$') {
                buf.push('$');
                i += 2;
                continue;
            }
            let mut j = i + 1;
            while j < n && s[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let name = text_of(&s[i + 1..j]).to_ascii_lowercase();
            if name.is_empty() || !at(j, '(') {
                return bad(
                    "A $ must be followed by a function and its brackets, such as $upper(%title%); write $$ for a \
                     dollar sign.",
                );
            }
            let Some((fname, want)) = function(&name) else {
                return bad(format!("There is no function ${name}(). The functions are: {FUNCTION_LIST}."));
            };
            let mut args = vec![];
            let mut k = j + 1;
            loop {
                let (arg, end) = parse(s, k, true)?;
                args.push(arg);
                k = end;
                if k >= n {
                    return bad(format!("${fname}( is never closed: it needs a ) at its end."));
                }
                k += 1;
                if s[k - 1] == ')' {
                    break;
                }
            }
            if args.len() != want {
                let takes =
                    if want == 1 { "takes one part".to_string() } else { format!("takes {want} parts, separated by commas") };
                let were = if args.len() != 1 { "were" } else { "was" };
                return bad(format!("${fname}() {takes}, but {} {were} given.", args.len()));
            }
            if matches!(fname, "num" | "left" | "right") {
                let plain = args[1].iter().all(|a| matches!(a, Node::Text(_)));
                let joined: String = args[1].iter().map(|a| if let Node::Text(t) = a { t.as_str() } else { "" }).collect();
                let text = strip(&joined);
                if !plain || !ascii_digits(text) || text.len() > 4 {
                    return bad(format!("The second part of ${fname}() must be a whole number, such as 2."));
                }
                args[1] = vec![Node::Text(int_text(text))];
            }
            flush(&mut buf, &mut nodes);
            nodes.push(Node::Call(fname, args));
            i = k;
            continue;
        }
        if in_call {
            if c == '(' {
                brackets += 1;
            } else if c == ')' {
                if brackets == 0 {
                    break;
                }
                brackets -= 1;
            } else if c == ',' && brackets == 0 {
                break;
            }
        }
        buf.push(c);
        i += 1;
    }
    flush(&mut buf, &mut nodes);
    Ok((nodes, i))
}

/// The pattern, ready for `format_with()`; the error says what is wrong with it.
pub fn compile_pattern(text: &str) -> Result<Pattern, PatternError> {
    let chars: Vec<char> = text.chars().collect();
    Ok(Pattern { source: text.to_string(), nodes: parse(&chars, 0, false)?.0 })
}

fn get<'a>(tags: &'a Tags, key: &str) -> &'a str {
    probe::tag(tags, key).unwrap_or("")
}

/// What a pattern field stands for in a song with these tags and this path.
pub fn field_value(name: &str, tags: &Tags, path: &str) -> String {
    match name {
        "filename" => stem(path),
        "folder" => file_name(&parent(path)),
        "track" | "disc" => {
            let value = clean_value(get(tags, name));
            let n = split_number(&value).0;
            if n.is_empty() { value } else { n }
        }
        "tracktotal" | "disctotal" => {
            let total = clean_value(get(tags, name));
            if ascii_digits(&total) { total } else { split_number(&clean_value(get(tags, &name[..name.len() - 5]))).1 }
        }
        "year" => {
            let date = clean_value(get(tags, "date"));
            let head: String = date.chars().take(4).collect();
            if head.len() == 4 && ascii_digits(&head) { head } else { String::new() }
        }
        _ => clean_value(get(tags, tag_of(name))),
    }
}

fn number(x: &str, n: usize) -> String {
    let s = strip(x);
    let k = s.bytes().take_while(u8::is_ascii_digit).count();
    if k == 0 {
        return s.to_string();
    }
    let v = int_text(&s[..k]);
    let width = n.min(MAX_PAD);
    format!("{}{v}", "0".repeat(width.saturating_sub(v.len())))
}

fn call(name: &str, a: &[String]) -> String {
    let count = |i: usize| a[i].parse::<usize>().unwrap_or(0);
    match name {
        "upper" => a[0].to_uppercase(),
        "lower" => a[0].to_lowercase(),
        "caps" => title_case(&a[0]),
        "trim" => strip(&a[0]).to_string(),
        "num" => number(&a[0], count(1)),
        "left" => a[0].chars().take(count(1)).collect(),
        "right" => {
            let (n, len) = (count(1), a[0].chars().count());
            if n == 0 {
                String::new()
            } else if n >= len {
                a[0].clone()
            } else {
                a[0].chars().skip(len - n).collect()
            }
        }
        "replace" => {
            if a[1].is_empty() { a[0].clone() } else { a[0].replace(&a[1], &a[2]) }
        }
        _ => {
            if strip(&a[0]).is_empty() { a[1].clone() } else { a[0].clone() }
        }
    }
}

fn eval(nodes: &[Node], tags: &Tags, path: &str) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Field(name) => out.push_str(&field_value(name, tags, path)),
            Node::Call(name, args) => {
                let values: Vec<String> = args.iter().map(|a| eval(a, tags, path)).collect();
                out.push_str(&call(name, &values));
            }
        }
    }
    out
}

/// The compiled pattern filled in for a song.
pub fn format_with(pattern: &Pattern, tags: &Tags, path: &str) -> String {
    eval(&pattern.nodes, tags, path)
}

/// The pattern filled in for a song (Python `format_value`).
pub fn format_value(pattern: &str, tags: &Tags, path: &str) -> Result<String, PatternError> {
    Ok(format_with(&compile_pattern(pattern)?, tags, path))
}

// ------------------------------------------------------- reading file names ---

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Field(&'static str),
}

/// A compiled pattern for `parse_name()`: the parts of each folder level, the file's
/// name last.
#[derive(Debug, Clone, PartialEq)]
pub struct NamePattern {
    pub source: String,
    pub levels: Vec<Vec<Part>>,
}

pub fn compile_name_pattern(text: &str) -> Result<NamePattern, PatternError> {
    let s: Vec<char> = text.chars().collect();
    let mut levels: Vec<Vec<Part>> = vec![vec![]];
    let mut buf = String::new();
    let mut seen: Vec<&'static str> = vec![];
    let n = s.len();
    let at = |i: usize, c: char| s.get(i) == Some(&c);
    fn flush(buf: &mut String, levels: &mut [Vec<Part>]) {
        if !buf.is_empty() {
            levels.last_mut().unwrap().push(Part::Text(std::mem::take(buf)));
        }
    }
    let mut i = 0;
    while i < n {
        let c = s[i];
        if c == '\'' {
            if at(i + 1, '\'') {
                buf.push('\'');
                i += 2;
                continue;
            }
            let Some(j) = find_char(&s, '\'', i + 1) else { return bad(UNCLOSED_QUOTE) };
            buf.extend(&s[i + 1..j]);
            i = j + 1;
        } else if c == '%' {
            if at(i + 1, '%') {
                buf.push('%');
                i += 2;
                continue;
            }
            let Some(j) = find_char(&s, '%', i + 1) else { return bad(UNCLOSED_PERCENT) };
            let written = text_of(&s[i + 1..j]);
            let name = canonical(&written);
            let Some(field) = NAME_FIELDS.iter().copied().find(|f| *f == name) else {
                if PATTERN_FIELDS.contains(&name.as_str()) {
                    return bad(format!(
                        "%{name}% cannot be read from a file name. To read folder names, write their fields before \
                         a /, such as %artist%/%album%/%track% %title%."
                    ));
                }
                return bad(format!("There is no field %{written}%. The fields are: {}.", name_field_list()));
            };
            if field != "skip" && seen.contains(&field) {
                return bad(format!("%{field}% is in the pattern twice; each field can be read once."));
            }
            seen.push(field);
            flush(&mut buf, &mut levels);
            if let Some(Part::Field(before)) = levels.last().unwrap().last() {
                return bad(format!(
                    "%{before}% and %{field}% need some text between them, or they cannot be told apart."
                ));
            }
            levels.last_mut().unwrap().push(Part::Field(field));
            i = j + 1;
        } else if c == '$' {
            if at(i + 1, '$') {
                buf.push('$');
                i += 2;
                continue;
            }
            return bad(
                "A pattern that reads file names holds fields and text only, no functions; write $$ for a dollar \
                 sign.",
            );
        } else if c == '/' {
            flush(&mut buf, &mut levels);
            levels.push(vec![]);
            i += 1;
        } else {
            buf.push(c);
            i += 1;
        }
    }
    flush(&mut buf, &mut levels);
    if levels.iter().any(|l| l.is_empty()) {
        return bad(if levels.len() > 1 {
            "Write the pattern of a name on both sides of each /, such as %artist%/%album%/%title%."
        } else {
            "Write a pattern, such as %track%. %artist% - %title%."
        });
    }
    if !seen.iter().any(|f| *f != "skip") {
        return bad("The pattern holds no field to fill, such as %title%.");
    }
    Ok(NamePattern { source: text.to_string(), levels })
}

fn fits(name: &str, value: &str) -> bool {
    let s = strip(value);
    if s.is_empty() {
        return false;
    }
    match name {
        "track" | "disc" => ascii_digits(s) && s.len() <= 4,
        "year" => ascii_digits(s) && s.len() == 4,
        "date" => s.chars().count() >= 4 && s.chars().take(4).all(|c| c.is_ascii_digit()),
        _ => true,
    }
}

fn next_char(text: &str, pos: usize) -> usize {
    pos + text[pos..].chars().next().map_or(1, char::len_utf8)
}

fn match_parts(parts: &[Part], i: usize, text: &str, pos: usize, out: &mut Vec<(&'static str, String)>) -> bool {
    let Some(part) = parts.get(i) else { return pos == text.len() };
    let name = match part {
        Part::Text(v) => return text[pos..].starts_with(v.as_str()) && match_parts(parts, i + 1, text, pos + v.len(), out),
        Part::Field(name) => *name,
    };
    let Some(Part::Text(lit)) = parts.get(i + 1) else {
        // the last field takes the rest
        if !fits(name, &text[pos..]) {
            return false;
        }
        out.push((name, strip(&text[pos..]).to_string()));
        return true;
    };
    if pos >= text.len() {
        return false;
    }
    let mut start = next_char(text, pos);
    loop {
        let Some(j) = text.get(start..).and_then(|t| t.find(lit.as_str())).map(|j| j + start) else { return false };
        if fits(name, &text[pos..j]) {
            out.push((name, strip(&text[pos..j]).to_string()));
            if match_parts(parts, i + 2, text, j + lit.len(), out) {
                return true;
            }
            out.pop();
        }
        start = next_char(text, j);
    }
}

/// The fields a file's name (and folders) give when read with the pattern, as (tag
/// name, value) without `%skip%` ("year" stays "year"); None when the name does not fit.
pub fn parse_name(pattern: &NamePattern, path: &str) -> Option<Vec<(String, String)>> {
    let mut names = vec![stem(path)];
    let mut folder = parent(path);
    for _ in 1..pattern.levels.len() {
        names.push(file_name(&folder));
        folder = parent(&folder);
    }
    let mut out: Vec<(String, String)> = vec![];
    for (parts, name) in pattern.levels.iter().rev().zip(&names) {
        let mut found = vec![];
        if name.is_empty() || !match_parts(parts, 0, name, 0, &mut found) {
            return None;
        }
        for (key, value) in found {
            if key != "skip" {
                out.push((tag_of(key).to_string(), value));
            }
        }
    }
    Some(out)
}

// --------------------------------------------------------------- file names ---

const REFUSED: &str = "<>:\"/\\|?*";
/// Bytes of UTF-8: room for " (2)" and the extension within the 255 every system allows.
pub const MAX_FILE_STEM: usize = 200;

fn reserved(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (up.len() == 4 && (up.starts_with("COM") || up.starts_with("LPT")) && matches!(up.as_bytes()[3], b'1'..=b'9'))
}

/// A file name (without extension) that Windows, macOS and Linux all take (Python
/// `safe_file_name`): one line; each of `< > : " / \ | ? *` and every control character
/// becomes "_"; no dots or spaces at its end and no dot at its start; a name Windows
/// keeps for devices gets "_" after it; at most `MAX_FILE_STEM` bytes.  "" when nothing
/// is left.
pub fn safe_file_name(name: &str) -> String {
    let s: String = clean_value(name)
        .chars()
        .map(|c| if REFUSED.contains(c) || (c as u32) < 32 || c as u32 == 127 { '_' } else { c })
        .collect();
    let mut s = s.trim_end_matches([' ', '.']).to_string();
    if s.starts_with('.') {
        s = format!("_{}", &s[1..]);
    }
    let base = s.split('.').next().unwrap_or("").to_string();
    if reserved(base.trim_end_matches(' ')) {
        s = format!("{}_{}", base.trim_end_matches(' '), &s[base.len()..]);
    }
    while s.len() > MAX_FILE_STEM {
        s.pop();
    }
    s.trim_end_matches([' ', '.']).to_string()
}

// -------------------------------------------------------------------- case ---

/// Words are what stands between these characters and white space; an apostrophe
/// belongs to its word ("don't").
pub const WORD_BREAKS: &str =
    "-–—_/\\.,:;!?()[]{}\"“”«»&+=*~|<>#@¡¿…・、。「」『』（）［］【】〈〉《》：；！？，．";
pub const APOSTROPHES: &str = "'’‘`´";
pub const CASE_MODES: [&str; 4] = ["title", "sentence", "upper", "lower"];

pub fn case_label(mode: &str) -> &'static str {
    match mode {
        "title" => "Title Case",
        "sentence" => "Sentence case",
        "upper" => "UPPER CASE",
        _ => "lower case",
    }
}

/// (is a word, text) runs of `text`, in order.
fn chunks(text: &str) -> Vec<(bool, &str)> {
    let mut out = vec![];
    let mut start = 0;
    let mut word: Option<bool> = None;
    for (i, c) in text.char_indices() {
        let w = !(is_space(c) || WORD_BREAKS.contains(c));
        match word {
            None => word = Some(w),
            Some(was) if was != w => {
                out.push((was, &text[start..i]));
                start = i;
                word = Some(w);
            }
            _ => {}
        }
    }
    if let Some(w) = word {
        out.push((w, &text[start..]));
    }
    out
}

/// The word with its first character that is not an apostrophe as a capital.
fn capital(word: &str) -> String {
    for (i, c) in word.char_indices() {
        if !APOSTROPHES.contains(c) {
            return format!("{}{}{}", &word[..i], c.to_uppercase(), &word[i + c.len_utf8()..]);
        }
    }
    word.to_string()
}

fn kept(word: &str, mixed: bool) -> bool {
    mixed && word.chars().count() > 1 && word == word.to_uppercase() && word != word.to_lowercase()
}

/// Title Case (Python `title_case`): every word starts with a capital and goes on in
/// small letters; all-capitals words in a text that is not all capitals stay.
pub fn title_case(text: &str) -> String {
    let mixed = text != text.to_uppercase();
    chunks(text)
        .into_iter()
        .map(|(word, chunk)| if !word || kept(chunk, mixed) { chunk.to_string() } else { capital(&chunk.to_lowercase()) })
        .collect()
}

/// Sentence case (Python `sentence_case`): small letters, with a capital at the start
/// and after a full stop, "!" or "?" that is followed by a space.
pub fn sentence_case(text: &str) -> String {
    let mixed = text != text.to_uppercase();
    let mut out = String::new();
    let mut first = true;
    for (word, chunk) in chunks(text) {
        if !word {
            if let Some(i) = chunk.find(['.', '!', '?']) {
                if chunk[i + 1..].chars().any(is_space) {
                    first = true;
                }
            }
            out.push_str(chunk);
            continue;
        }
        if kept(chunk, mixed) {
            out.push_str(chunk);
        } else if first {
            out.push_str(&capital(&chunk.to_lowercase()));
        } else {
            out.push_str(&chunk.to_lowercase());
        }
        first = false;
    }
    out
}

/// `text` in one of `CASE_MODES`.
pub fn change_case(mode: &str, text: &str) -> String {
    match mode {
        "title" => title_case(text),
        "sentence" => sentence_case(text),
        "upper" => text.to_uppercase(),
        _ => text.to_lowercase(),
    }
}

// -------------------------------------------------------- find and replace ---

/// `value` with `find` replaced (Python `replace_text`): every place it stands, or
/// with `whole` only a value that is `find` altogether; without `match_case` letters
/// match in any case, as `casefold()` compares them.
pub fn replace_text(value: &str, find: &str, replacement: &str, match_case: bool, whole: bool) -> String {
    if find.is_empty() {
        return value.to_string();
    }
    if whole {
        let same = if match_case { value == find } else { casefold(value) == casefold(find) };
        return if same { replacement.to_string() } else { value.to_string() };
    }
    if match_case {
        return value.replace(find, replacement);
    }
    let folded = casefold(find);
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut one = [0u8; 4];
    while i < chars.len() {
        let (mut j, mut k) = (i, 0usize);
        while j < chars.len() {
            let f = casefold(chars[j].encode_utf8(&mut one));
            if !folded[k..].starts_with(&f) {
                break;
            }
            k += f.len();
            j += 1;
            if k == folded.len() {
                break;
            }
        }
        if k == folded.len() {
            out.push_str(replacement);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------- the plans ---

pub const TEXT_FIELDS: [&str; 6] = ["title", "artist", "album", "album_artist", "genre", "composer"];

/// The tags the plans work with, from a file's raw tags (Python `song_tags`): the nine
/// fields as `probe()` gives them, and "tracktotal" and "disctotal" when the file says
/// how many there are.
pub fn song_tags(raw: &[(String, String)]) -> Tags {
    let mut low: Vec<(String, Value)> = vec![];
    for (k, v) in raw {
        let (k, v) = (strip(k).to_lowercase(), strip(v));
        if !v.is_empty() && !low.iter().any(|(have, _)| *have == k) {
            low.push((k, Value::Str(v.to_string())));
        }
    }
    let object = Value::Object(low);
    let mut tags = probe::normalize_tags(&[Some(&object)]);
    for (key, names) in [("tracktotal", ["tracktotal", "totaltracks"]), ("disctotal", ["disctotal", "totaldiscs"])] {
        let mut total = split_number(&clean_value(get(&tags, &key[..key.len() - 5]))).1;
        if total.is_empty() {
            total = names
                .iter()
                .filter_map(|n| object.get(n).and_then(Value::as_str))
                .find(|v| ascii_digits(v))
                .map(int_text)
                .unwrap_or_default();
        }
        if !total.is_empty() {
            tags.push((key.to_string(), total));
        }
    }
    tags
}

/// A field as the plans compare and show it: track and disc as "3" or "3/12".
pub fn current_value(tags: &Tags, f: &str) -> String {
    let value = clean_value(get(tags, f));
    if f == "track" || f == "disc" {
        let (n, mut total) = split_number(&value);
        if !n.is_empty() {
            if total.is_empty() {
                let extra = clean_value(get(tags, &format!("{f}total")));
                if ascii_digits(&extra) {
                    total = extra;
                }
            }
            return if total.is_empty() { n } else { format!("{n}/{total}") };
        }
    }
    value
}

fn same(f: &str, new: &str, old: &str) -> bool {
    if f == "track" || f == "disc" {
        let (n, total) = split_number(new);
        if !n.is_empty() {
            let (on, ototal) = split_number(old);
            return n == on && (total.is_empty() || total == ototal);
        }
    }
    new == old
}

/// A song for a plan: its path and its tags (`song_tags()`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub path: String,
    pub tags: Tags,
}

/// What an operation does with one file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FilePlan {
    pub path: String,
    /// field → the value it gets, in `FIELDS` order
    pub changes: Vec<(String, String)>,
    /// field → the value it has
    pub before: Vec<(String, String)>,
    /// why the file is left as it is (a sentence)
    pub skip: String,
    /// Rename: the file's new path
    pub new_path: String,
    /// Rename: its .lrc/.txt, (old, new)
    pub sidecars: Vec<(String, String)>,
}

impl FilePlan {
    fn skipped(path: &str, why: impl Into<String>) -> FilePlan {
        FilePlan { path: path.to_string(), skip: why.into(), ..Default::default() }
    }

    pub fn changed(&self) -> bool {
        !self.changes.is_empty() || !self.new_path.is_empty()
    }
}

fn tag_plan(item: &Item, wanted: Vec<(String, String)>) -> FilePlan {
    let why = tagedit::cannot_edit(&item.path);
    if !why.is_empty() {
        return FilePlan::skipped(&item.path, why);
    }
    let checked = match tagedit::check_changes(&wanted) {
        Ok(c) => c,
        Err(e) => return FilePlan::skipped(&item.path, e.0),
    };
    let mut plan = FilePlan { path: item.path.clone(), ..Default::default() };
    for (f, new) in checked {
        let old = current_value(&item.tags, &f);
        if !same(&f, &new, &old) {
            plan.before.push((f.clone(), old));
            plan.changes.push((f, new));
        }
    }
    plan
}

/// Fill tags from file names (Python `plan_from_names`).
pub fn plan_from_names(items: &[Item], pattern: &str) -> Result<Vec<FilePlan>, PatternError> {
    let pat = compile_name_pattern(pattern)?;
    Ok(items
        .iter()
        .map(|item| {
            let Some(mut found) = parse_name(&pat, &item.path) else {
                return FilePlan::skipped(&item.path, "The file's name does not fit the pattern.");
            };
            if let Some(i) = found.iter().position(|(k, _)| k == "year") {
                let year = found.remove(i).1;
                if !found.iter().any(|(k, _)| k == "date") {
                    found.push(("date".into(), tagedit::renamed_date(get(&item.tags, "date"), &year)));
                }
            }
            tag_plan(item, found)
        })
        .collect())
}

/// Set a field from a pattern (Python `plan_set_field`).
pub fn plan_set_field(items: &[Item], target: &str, pattern: &str) -> Result<Vec<FilePlan>, PatternError> {
    if !FIELDS.contains(&target) {
        return bad("Choose the field to set.");
    }
    let pat = compile_pattern(pattern)?;
    let empty = strip(pattern).is_empty();
    Ok(items
        .iter()
        .map(|item| {
            let value = clean_value(&format_with(&pat, &item.tags, &item.path));
            if value.is_empty() && !empty {
                FilePlan::skipped(&item.path, "The pattern gives nothing for this song, so it is left as it is.")
            } else {
                tag_plan(item, vec![(target.to_string(), value)])
            }
        })
        .collect())
}

fn changed_fields(item: &Item, names: &[&str], change: impl Fn(&str) -> String) -> FilePlan {
    let mut wanted = vec![];
    for f in names {
        let old = current_value(&item.tags, f);
        let new = change(&old);
        if new != old {
            wanted.push((f.to_string(), new));
        }
    }
    tag_plan(item, wanted)
}

/// Find and replace in the given fields (Python `plan_replace`).
pub fn plan_replace(
    items: &[Item],
    fields: &[String],
    find: &str,
    replacement: &str,
    match_case: bool,
    whole: bool,
) -> Result<Vec<FilePlan>, PatternError> {
    if find.is_empty() {
        return bad("Write the text to find.");
    }
    let names: Vec<&str> = FIELDS.iter().copied().filter(|f| fields.iter().any(|x| x == f)).collect();
    Ok(items
        .iter()
        .map(|item| changed_fields(item, &names, |old| replace_text(old, find, replacement, match_case, whole)))
        .collect())
}

/// Change the case of the given text fields (Python `plan_case`).
pub fn plan_case(items: &[Item], fields: &[String], mode: &str) -> Vec<FilePlan> {
    let names: Vec<&str> = TEXT_FIELDS.iter().copied().filter(|f| fields.iter().any(|x| x == f)).collect();
    items.iter().map(|item| changed_fields(item, &names, |old| change_case(mode, old))).collect()
}

/// Number the tracks in the order given (Python `plan_numbers`).
pub fn plan_numbers(items: &[Item], start: i64, total: bool, disc: &str) -> Vec<FilePlan> {
    let start = start.max(0);
    let last = start + items.len() as i64 - 1;
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let n = start + i as i64;
            let mut wanted = vec![("track".to_string(), if total { format!("{n}/{last}") } else { n.to_string() })];
            if !clean_value(disc).is_empty() {
                wanted.push(("disc".to_string(), disc.to_string()));
            }
            tag_plan(item, wanted)
        })
        .collect()
}

/// A song's lyrics files, which follow it to its new name.
pub const SIDECARS: [&str; 2] = [".lrc", ".txt"];
pub const MAX_COPIES: usize = 999;

/// Rename files from their tags (Python `plan_rename`): each file gets
/// `safe_file_name()` of the pattern as its name, in its folder and with its extension;
/// a name that is in `existing` (in any case of letters) or that an earlier song of the
/// plan takes is never given again (" (2)", " (3)"… instead); a song's .lrc and .txt
/// follow it; the song that is `playing` is skipped.
pub fn plan_rename(
    items: &[Item],
    pattern: &str,
    existing: &[String],
    playing: &str,
) -> Result<Vec<FilePlan>, PatternError> {
    let pat = compile_pattern(pattern)?;
    if strip(pattern).is_empty() {
        return bad("Write a pattern for the names, such as %track%. %title%.");
    }
    let mut taken: HashSet<String> = existing.iter().map(|p| casefold(p)).collect();
    let mut moved: HashSet<String> = HashSet::new();
    let mut out = vec![];
    for item in items {
        let path = item.path.as_str();
        let name = file_name(path);
        let prefix = &path[..path.len().saturating_sub(name.len())];
        let ext = extension(&name);
        let old_stem = &name[..name.len() - ext.len()];
        let new_stem = safe_file_name(&format_with(&pat, &item.tags, path));
        if new_stem.is_empty() {
            out.push(FilePlan::skipped(path, "The pattern gives this song an empty name."));
            continue;
        }
        if new_stem == old_stem {
            out.push(FilePlan { path: path.to_string(), ..Default::default() });
            continue;
        }
        if path == playing {
            out.push(FilePlan::skipped(path, "This song is playing; a file is not renamed while it plays."));
            continue;
        }
        let key = |stem: &str, e: &str| casefold(&format!("{prefix}{stem}{e}"));
        let sides: Vec<&str> = SIDECARS
            .iter()
            .copied()
            .filter(|e| *e != ext.to_lowercase() && taken.contains(&key(old_stem, e)) && !moved.contains(&key(old_stem, e)))
            .collect();
        let mut own: HashSet<String> = sides.iter().map(|e| key(old_stem, e)).collect();
        own.insert(casefold(path));
        let free = |stem: &str| {
            std::iter::once(ext.as_str()).chain(sides.iter().copied()).all(|e| {
                let k = key(stem, e);
                !taken.contains(&k) || own.contains(&k)
            })
        };
        let mut candidate = new_stem.clone();
        let mut n = 1;
        while !free(&candidate) {
            n += 1;
            if n > MAX_COPIES {
                break;
            }
            candidate = format!("{new_stem} ({n})");
        }
        if n > MAX_COPIES {
            out.push(FilePlan::skipped(path, "There are too many files with this name in the folder already."));
            continue;
        }
        let plan = FilePlan {
            path: path.to_string(),
            new_path: format!("{prefix}{candidate}{ext}"),
            sidecars: sides.iter().map(|e| (format!("{prefix}{old_stem}{e}"), format!("{prefix}{candidate}{e}"))).collect(),
            ..Default::default()
        };
        taken.insert(casefold(&plan.new_path));
        for (old, new) in &plan.sidecars {
            taken.insert(casefold(new));
            moved.insert(casefold(old));
        }
        out.push(plan);
    }
    Ok(out)
}

/// (files that will change, files skipped, files) of a plan.
pub fn plan_counts(plans: &[FilePlan]) -> (usize, usize, usize) {
    (plans.iter().filter(|p| p.changed()).count(), plans.iter().filter(|p| !p.skip.is_empty()).count(), plans.len())
}

/// One row of the preview table (Python `plan_rows`): kind "change" (a tag, or "file"
/// as the field for a new name), "side" (a lyrics file that follows), "skip" (after:
/// the reason) or "same" (nothing to do for this file).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    pub kind: &'static str,
    pub path: String,
    pub field: String,
    pub before: String,
    pub after: String,
}

pub fn plan_rows(plans: &[FilePlan]) -> Vec<PlanRow> {
    let mut rows = vec![];
    let row = |kind, p: &FilePlan, field: &str, before: &str, after: &str| PlanRow {
        kind,
        path: p.path.clone(),
        field: field.to_string(),
        before: before.to_string(),
        after: after.to_string(),
    };
    for p in plans {
        if !p.skip.is_empty() {
            rows.push(row("skip", p, "", "", &p.skip));
        } else if !p.changed() {
            rows.push(row("same", p, "", "", ""));
        }
        for (f, new) in &p.changes {
            let old = p.before.iter().find(|(k, _)| k == f).map(|(_, v)| v.as_str()).unwrap_or("");
            rows.push(row("change", p, f, old, new));
        }
        if !p.new_path.is_empty() {
            rows.push(row("change", p, "file", &file_name(&p.path), &file_name(&p.new_path)));
            for (old, new) in &p.sidecars {
                rows.push(row("side", p, "file", &file_name(old), &file_name(new)));
            }
        }
    }
    rows
}

// ----------------------------------------------------------------- applying ---

/// Every tag FFmpeg shows for the file, as (name, value): the container's, then the
/// audio stream's (Python `raw_tags`).
pub fn raw_tags(path: &str) -> Result<Vec<(String, String)>, String> {
    let out = probe::command(probe::tool("ffprobe"))
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream_tags:format_tags", "-of", "json"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("ffprobe failed: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("ffprobe failed: {}", if msg.is_empty() { "unknown error" } else { &msg }));
    }
    let data = crate::json::parse(&String::from_utf8_lossy(&out.stdout)).unwrap_or(Value::Null);
    let mut tags = vec![];
    let stream = data.get("streams").and_then(Value::as_array).and_then(|s| s.first()).and_then(|s| s.get("tags"));
    for src in [data.get("format").and_then(|f| f.get("tags")), stream].into_iter().flatten() {
        if let Some(items) = src.as_object() {
            tags.extend(items.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))));
        }
    }
    Ok(tags)
}

/// 2.6 (1e): the File tab's Proprietor, Distributor and Copyright rows from a file's tags
/// (`raw_tags()`), each the first of its names found in any case ("" when none is there):
/// Proprietor the file's owner (ID3 `TOWN`, Mp3tag's `FILEOWNER`, Vorbis `OWNER`);
/// Distributor who puts the recording out (`DISTRIBUTOR`, ID3 `TPUB` as FFmpeg's `publisher`,
/// Vorbis `ORGANIZATION` (the record label), `LABEL`, `PUBLISHER`); Copyright Vorbis
/// `COPYRIGHT`, ID3 `TCOP` and MP4 `cprt` (all `copyright` in FFmpeg).
pub fn rights(raw: &[(String, String)]) -> (String, String, String) {
    let find = |names: &[&str]| -> String {
        names
            .iter()
            .find_map(|n| raw.iter().find(|(k, v)| k.eq_ignore_ascii_case(n) && !v.trim().is_empty()))
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default()
    };
    (
        find(&["town", "fileowner", "file owner", "owner", "licensee"]),
        find(&["distributor", "publisher", "tpub", "organization", "label", "\u{a9}pub"]),
        find(&["copyright", "tcop", "cprt", "\u{a9}cpy"]),
    )
}

/// The song with its tags, for a plan (an unreadable file has none).
pub fn read_item(path: &str) -> Item {
    Item { path: path.to_string(), tags: raw_tags(path).map(|raw| song_tags(&raw)).unwrap_or_default() }
}

/// Every path in the folders of these files, for `plan_rename()`'s `existing`.
pub fn folder_paths(paths: &[String]) -> Vec<String> {
    let mut folders: Vec<String> = vec![];
    for p in paths {
        let folder = parent(p);
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    let mut out = vec![];
    for folder in folders {
        let Ok(dir) = std::fs::read_dir(if folder.is_empty() { "." } else { folder.as_str() }) else { continue };
        let mut names: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let sep = std::path::MAIN_SEPARATOR;
        let prefix =
            if folder.is_empty() || folder.ends_with('/') || folder.ends_with(sep) { folder.clone() } else { format!("{folder}{sep}") };
        out.extend(names.into_iter().map(|n| format!("{prefix}{n}")));
    }
    out
}

/// Write the tag changes of a plan (`tagedit::save_tags_each()`); one outcome per
/// changed file.
pub fn apply_tags(plans: &[FilePlan], cfg: Option<&Settings>, progress: impl FnMut(usize, usize, &str)) -> Vec<TagOutcome> {
    let items: Vec<(String, tagedit::Changes)> =
        plans.iter().filter(|p| !p.changes.is_empty()).map(|p| (p.path.clone(), p.changes.clone())).collect();
    tagedit::save_tags_each(&items, cfg, progress)
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenameOutcome {
    /// the file's path before
    pub path: String,
    /// its path now (the old one when it was not renamed)
    pub new_path: String,
    pub ok: bool,
    /// a full sentence when it was not renamed
    pub message: String,
    /// the lyrics files that followed
    pub sidecars: Vec<(String, String)>,
}

fn same_file(a: &str, b: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        // on a file system that ignores the case of letters, a name that differs from
        // the file's own only by case is the file itself
        casefold(a) == casefold(b)
    }
}

/// Rename a file without ever replacing another one (Python `move_file`): an error of
/// kind `AlreadyExists` when `dst` is there, unless it is the same file under another
/// case of letters.  On Windows the name is looked for and the rename tried again while
/// another program has the file open (2.5: the player lets go of a song it decodes first,
/// `embed::retrying()`); elsewhere a hard link takes the new name first
/// (which fails when it is taken) and the old name is removed after it; where hard
/// links are not possible the name is looked for and the file renamed.
pub fn move_file(src: &str, dst: &str) -> std::io::Result<()> {
    let taken = || {
        std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("a file called {} is already there", file_name(dst)))
    };
    if std::fs::symlink_metadata(dst).is_ok() {
        if !same_file(src, dst) {
            return Err(taken());
        }
        return std::fs::rename(src, dst); // only the case of its letters changes
    }
    #[cfg(windows)]
    {
        // tried again while another program has the file open, after the player let go of it (2.5)
        embed::rename_retrying(std::path::Path::new(src), dst)
    }
    #[cfg(not(windows))]
    {
        // (through `embed::retrying()`, so a test's refusal works as on Windows: the player lets go)
        let linked = embed::retrying(&[src, dst], None, || {
            let link = std::fs::symlink_metadata(src).map(|m| m.file_type().is_symlink()).unwrap_or(false);
            if link {
                return Ok(false);
            }
            match std::fs::hard_link(src, dst) {
                Ok(()) => {
                    if let Err(e) = std::fs::remove_file(src) {
                        let _ = std::fs::remove_file(dst);
                        return Err(e);
                    }
                    Ok(true)
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(taken()),
                Err(_) => Ok(false), // no hard links here (FAT, some network drives), or the folder cannot be written
            }
        })?;
        if linked {
            return Ok(());
        }
        if std::fs::symlink_metadata(dst).is_ok() {
            return Err(taken());
        }
        std::fs::rename(src, dst)
    }
}

/// Rename the files of a plan (Python `rename_files`), one outcome per file that gets
/// a new name.  A file is never replaced; the song that plays (`playing()`, asked again
/// for each file) is left alone; a song's lyrics files follow it, and when one of them
/// cannot follow, everything of that song is put back as it was.  What the library
/// keeps under the path (the index, the play history, the moods, the loudness…) follows
/// through `Library::rename_path()`, and with `cfg` the saved quality check results
/// through `ResultStore::rename_path()`; the caller carries the player state
/// (`PlayerState::rename_path()`).
pub fn rename_files(
    plans: &[FilePlan],
    mut progress: impl FnMut(usize, usize, &str),
    playing: &dyn Fn() -> String,
    cfg: Option<&Settings>,
) -> Vec<RenameOutcome> {
    let todo: Vec<&FilePlan> = plans.iter().filter(|p| !p.new_path.is_empty()).collect();
    let lib = crate::musiclib::Library::open(None).ok();
    let results = cfg.and_then(crate::store::open_store);
    let mut out: Vec<RenameOutcome> = vec![];
    for (i, p) in todo.iter().enumerate() {
        progress(i, todo.len(), &p.path);
        let name = file_name(&p.path);
        let fail = |now: &str, message: String| RenameOutcome {
            path: p.path.clone(),
            new_path: now.to_string(),
            ok: false,
            message,
            sidecars: vec![],
        };
        if playing() == p.path {
            out.push(fail(&p.path, format!("{name} is playing, so it was not renamed.")));
            continue;
        }
        let mut done: Vec<(String, String)> = vec![];
        let moved = (|| -> std::io::Result<()> {
            move_file(&p.path, &p.new_path)?;
            done.push((p.path.clone(), p.new_path.clone()));
            for (old, new) in &p.sidecars {
                if std::fs::symlink_metadata(old).is_ok() {
                    move_file(old, new)?;
                    done.push((old.clone(), new.clone()));
                }
            }
            Ok(())
        })();
        match moved {
            Ok(()) => out.push(RenameOutcome {
                path: p.path.clone(),
                new_path: p.new_path.clone(),
                ok: true,
                message: String::new(),
                sidecars: done[1..].to_vec(),
            }),
            Err(e) => {
                let mut left: Vec<String> = vec![];
                for (old, new) in done.iter().rev() {
                    if move_file(new, old).is_err() {
                        left.push(new.clone());
                    }
                }
                let mut message = format!("Could not rename {name}: {e}.");
                if let Some(first) = left.first() {
                    message.push_str(&format!(" It could not be put back either, so {} keeps its new name.", file_name(first)));
                }
                out.push(fail(if left.contains(&p.new_path) { &p.new_path } else { &p.path }, message));
            }
        }
        if out.last().is_some_and(|last| last.new_path != p.path) {
            if let Some(lib) = &lib {
                lib.rename_path(&p.path, &p.new_path);
            }
            if let Some(results) = &results {
                results.rename_path(&p.path, &p.new_path);
            }
        }
    }
    progress(todo.len(), todo.len(), "");
    out
}

/// (headline, sentences) after renaming (Python `rename_summary`).
pub fn rename_summary(outcomes: &[RenameOutcome]) -> (String, Vec<String>) {
    let ok = outcomes.iter().filter(|o| o.ok).count();
    let n = outcomes.len();
    let num = |v: usize| crate::stats::thousands(v as i64);
    let head = if ok > 0 && ok == n {
        format!("Renamed {} file{}.", num(ok), if ok != 1 { "s" } else { "" })
    } else if ok > 0 {
        format!("Renamed {} of {} files.", num(ok), num(n))
    } else {
        "No file was renamed.".to_string()
    };
    let mut lines: Vec<String> = vec![];
    for o in outcomes {
        if !o.message.is_empty() && !lines.contains(&o.message) {
            lines.push(o.message.clone());
        }
    }
    (head, lines)
}

// ----------------------------------------------------------------- all tags ---
// Properties → All Tags: every tag a file holds.  FLAC, Ogg Vorbis and Opus keep free
// fields as Vorbis comments of any name, MP3 as TXXX frames; those can be added,
// changed and removed here with the tag writers of `embed` and `tagedit` (the audio
// never changes).  Pictures and lyrics are shown but kept for the Cover window and Get
// lyrics…; values of several lines can be removed but not typed over; every other
// format is written through FFmpeg, which keeps only the usual fields, so its tags are
// only shown.

pub const MAX_TAG_NAME: usize = 64;
pub const SHOWN_CHARS: usize = 80;
pub const VORBIS_EXTS: [&str; 4] = [".flac", ".ogg", ".oga", ".opus"];
pub const ID3_NOTE: &str = "In MP3 files the free fields (TXXX) can be added, changed and removed here; the other \
                            frames are shown as they are.";
pub const PROTECTED_NOTE: &str = "Pictures and lyrics are changed with Change Cover… and Get lyrics….";

/// The ID3 frames that hold the fields of Properties: the All Tags view names them beside
/// their id (Python `ID3_FIELDS`).
pub const ID3_FIELDS: [(&str, &str); 10] = [
    ("TIT2", "title"),
    ("TPE1", "artist"),
    ("TALB", "album"),
    ("TPE2", "album_artist"),
    ("TCON", "genre"),
    ("TDRC", "date"),
    ("TYER", "date"),
    ("TRCK", "track"),
    ("TPOS", "disc"),
    ("TCOM", "composer"),
];

/// The field of Properties an ID3 frame holds ("TIT2" → "title").
pub fn id3_field(id: &str) -> Option<&'static str> {
    ID3_FIELDS.iter().find(|(f, _)| *f == id).map(|(_, field)| *field)
}

fn protected(name: &str) -> Option<&'static str> {
    match name {
        "METADATA_BLOCK_PICTURE" | "COVERART" | "COVERARTMIME" => Some("picture"),
        "LYRICS" | "UNSYNCEDLYRICS" => Some("lyrics"),
        _ => None,
    }
}

/// One row of the All Tags view.  kind: "text" (can be changed and removed), "long"
/// (several lines or very long: shown shortened, can be removed), "fixed" (shown only),
/// "picture", "lyrics" (kept by the app) or "data" (value: its size in bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct TagRow {
    pub name: String,
    pub value: String,
    pub kind: &'static str,
}

impl TagRow {
    /// A free field: it can be removed, and changed unless it is "long".
    pub fn free(&self) -> bool {
        self.kind == "text" || self.kind == "long"
    }
}

fn shown(value: &str) -> (String, &'static str) {
    if !value.contains('\n') && !value.contains('\r') && value.chars().count() <= MAX_VALUE {
        return (value.to_string(), "text");
    }
    let unified = value.replace('\r', "\n");
    let first = unified.split('\n').next().unwrap_or("");
    (format!("{} …", clean_value(first).chars().take(SHOWN_CHARS).collect::<String>()), "long")
}

/// The rows of a FLAC, Ogg Vorbis or Opus file's comments, in the file's order.
pub fn vorbis_rows(comments: &[Vec<u8>]) -> Vec<TagRow> {
    comments
        .iter()
        .map(|c| {
            let (key, value) = match c.iter().position(|b| *b == b'=') {
                Some(i) => (&c[..i], &c[i + 1..]),
                None => (&c[..], &c[..0]),
            };
            let name = String::from_utf8_lossy(key).into_owned();
            match protected(&String::from_utf8_lossy(&key.to_ascii_uppercase())) {
                Some(kind) => TagRow { name, value: String::new(), kind },
                None => {
                    let (value, kind) = shown(&String::from_utf8_lossy(value));
                    TagRow { name, value, kind }
                }
            }
        })
        .collect()
}

fn id3_text(data: &[u8], enc: u8) -> String {
    let text = match enc {
        1 | 2 => embed::decode_utf16(&data[..data.len() & !1], enc == 2),
        3 => String::from_utf8_lossy(data).into_owned(),
        _ => data.iter().map(|b| *b as char).collect(),
    };
    text.replace('\u{feff}', "").split('\0').filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" / ")
}

/// The rows of an MP3 file's ID3v2.3/2.4 frames, in the tag's order (Python `id3_rows`).
pub fn id3_rows(major: u8, frames: &[Frame]) -> Vec<TagRow> {
    frames
        .iter()
        .map(|(fid, flags, body)| {
            let name: String = fid.iter().map(|b| *b as char).collect();
            let packed = flags[1] & (if major == 3 { 0xE0 } else { 0x4F }) != 0;
            let data = || TagRow { name: name.clone(), value: body.len().to_string(), kind: "data" };
            if packed || body.is_empty() {
                data()
            } else if fid == b"APIC" {
                TagRow { name, value: String::new(), kind: "picture" }
            } else if fid == b"USLT" || fid == b"SYLT" {
                TagRow { name, value: String::new(), kind: "lyrics" }
            } else if fid == b"TXXX" {
                let (desc, rest) = embed::split_text(&body[1..], body[0]);
                let (value, kind) = shown(&id3_text(rest, body[0]));
                TagRow { name: desc, value, kind }
            } else if name.starts_with('T') {
                TagRow { name, value: shown(&id3_text(&body[1..], body[0])).0, kind: "fixed" }
            } else if fid == b"COMM" && body.len() > 4 {
                let (_, rest) = embed::split_text(&body[4..], body[0]);
                TagRow { name, value: shown(&id3_text(rest, body[0])).0, kind: "fixed" }
            } else {
                data()
            }
        })
        .collect()
}

/// A free field as it is written: (name, value) (Python `check_free_tag`).
pub fn check_free_tag(kind: &str, name: &str, value: &str) -> Result<(String, String), TagError> {
    let err = |m: String| Err(TagError(m));
    let value = clean_value(value);
    let name = if kind == "vorbis" {
        let name = strip(name);
        if name.chars().any(|c| !(' '..='}').contains(&c) || c == '=') {
            return err("A field's name can hold plain letters, digits, spaces and signs (no “=”, no accents).".into());
        }
        let name = name.to_ascii_uppercase();
        if protected(&name).is_some() {
            return err(format!("{name} is kept by the app itself (pictures and lyrics) and cannot be added here."));
        }
        name
    } else {
        clean_value(name)
    };
    if name.is_empty() {
        return err("Give the field a name.".into());
    }
    if name.chars().count() > MAX_TAG_NAME {
        return err(format!("The field's name is too long: at most {MAX_TAG_NAME} characters fit."));
    }
    if value.is_empty() {
        return err("Write a value, or remove the field.".into());
    }
    if value.chars().count() > MAX_VALUE {
        return err(format!("The value is too long: at most {} characters fit.", crate::stats::thousands(MAX_VALUE as i64)));
    }
    Ok((name, value))
}

/// (the free row it was, counted from 0, or None for a new one; name; value)
pub type Free = (Option<usize>, String, String);

fn new_free<T: Clone>(
    kind: &str,
    rows: &[TagRow],
    items: &[T],
    new: &[Free],
    make: impl Fn(&str, &str) -> T,
) -> Result<(Vec<T>, Vec<String>), TagError> {
    let slots: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.free()).map(|(i, _)| i).collect();
    let (mut made, mut names) = (vec![], vec![]);
    for (origin, name, value) in new {
        if let Some(slot) = origin.and_then(|o| slots.get(o)) {
            let old = &rows[*slot];
            if old.name == *name && old.value == *value {
                made.push(items[*slot].clone());
                names.push(name.clone());
                continue;
            }
            if old.kind == "long" {
                return Err(TagError("A value of several lines cannot be changed here; it can be removed.".into()));
            }
        }
        let (name, value) = check_free_tag(kind, name, value)?;
        made.push(make(&name, &value));
        names.push(name);
    }
    Ok((made, names))
}

fn in_slots<T: Clone>(items: &[T], rows: &[TagRow], made: Vec<T>) -> Vec<T> {
    let mut out = vec![];
    let mut k = 0;
    for (item, row) in items.iter().zip(rows) {
        if row.free() {
            if let Some(m) = made.get(k) {
                out.push(m.clone());
            }
            k += 1;
        } else {
            out.push(item.clone());
        }
    }
    out.extend(made.into_iter().skip(k));
    out
}

/// Vorbis comments with their free fields replaced by `new`; pictures and lyrics stay
/// where they are (Python `edit_vorbis`).
pub fn edit_vorbis(comments: &[Vec<u8>], new: &[Free]) -> Result<Vec<Vec<u8>>, TagError> {
    let rows = vorbis_rows(comments);
    let (made, _) = new_free("vorbis", &rows, comments, new, |n, v| format!("{n}={v}").into_bytes())?;
    Ok(in_slots(comments, &rows, made))
}

/// ID3v2 frames with their TXXX frames replaced by `new` (each description once);
/// every other frame stays where it is (Python `edit_id3`).
pub fn edit_id3(major: u8, frames: &[Frame], new: &[Free]) -> Result<Vec<Frame>, TagError> {
    let rows = id3_rows(major, frames);
    let make = |name: &str, value: &str| -> Frame {
        let (enc, desc, term) = embed::enc(name, major);
        let mut body = vec![enc];
        body.extend_from_slice(&desc);
        body.extend_from_slice(term);
        body.extend_from_slice(&embed::enc(value, major).1);
        (*b"TXXX", [0, 0], body)
    };
    let (made, names) = new_free("id3", &rows, frames, new, make)?;
    if let Some(name) = names.iter().find(|n| names.iter().filter(|x| x == n).count() > 1) {
        return Err(TagError(format!("There are two fields called “{name}”; an MP3 file can hold each name once.")));
    }
    Ok(in_slots(frames, &rows, made))
}

#[derive(Debug, Clone, PartialEq)]
pub struct AllTags {
    /// "vorbis", "id3" or "other"
    pub kind: &'static str,
    pub rows: Vec<TagRow>,
    /// why nothing, or not everything, can be changed (a sentence)
    pub note: String,
}

impl AllTags {
    pub fn writable(&self) -> bool {
        self.kind != "other"
    }
}

fn ext_of(path: &str) -> String {
    extension(&file_name(path)).to_lowercase()
}

pub fn other_note(path: &str) -> String {
    let ext = extension(&file_name(path));
    let ext = if ext.len() > 1 { ext[1..].to_uppercase() } else { "These".to_string() };
    format!(
        "{ext} files are written through FFmpeg, which keeps only the usual fields, so their tags are shown here but \
         cannot be changed."
    )
}

pub fn all_tags_kind(path: &str) -> &'static str {
    let ext = ext_of(path);
    if VORBIS_EXTS.contains(&ext.as_str()) {
        "vorbis"
    } else if ext == ".mp3" {
        "id3"
    } else {
        "other"
    }
}

fn file_comments(path: &str) -> Result<Vec<Vec<u8>>, TagError> {
    let mut got: Vec<Vec<u8>> = vec![];
    let keep = |comments: Vec<Vec<u8>>| {
        got = comments.clone();
        comments
    };
    if ext_of(path) == ".flac" {
        let data = embed::tag_bytes(path, ".flac").map_err(|e| TagError(e.to_string()))?;
        embed::flac_rewrite(&data, keep, "")?;
    } else {
        let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
        tagedit::ogg_rewrite(&data, keep)?;
    }
    Ok(got)
}

/// Every tag the file holds, for the All Tags view (Python `read_all_tags`).  A file
/// whose tag cannot be read directly is shown as FFmpeg reads it, and cannot be changed.
pub fn read_all_tags(path: &str) -> AllTags {
    let kind = all_tags_kind(path);
    let direct: Result<Option<AllTags>, TagError> = (|| {
        Ok(match kind {
            "vorbis" => Some(AllTags { kind, rows: vorbis_rows(&file_comments(path)?), note: String::new() }),
            "id3" => {
                let data = embed::tag_bytes(path, ".mp3").map_err(|e| TagError(e.to_string()))?;
                let (major, frames, _) = embed::id3_frames(&data)?;
                Some(AllTags { kind, rows: id3_rows(major, &frames), note: ID3_NOTE.to_string() })
            }
            _ => None,
        })
    })();
    let note = match direct {
        Ok(Some(tags)) => return tags,
        Ok(None) => String::new(),
        Err(e) => format!("The tags of this file cannot be changed here: {e}"),
    };
    match raw_tags(path) {
        Ok(raw) => AllTags {
            kind: "other",
            rows: raw.into_iter().map(|(k, v)| TagRow { name: k, value: shown(&v).0, kind: "fixed" }).collect(),
            note: if note.is_empty() { other_note(path) } else { note },
        },
        Err(e) => AllTags { kind: "other", rows: vec![], note: format!("The tags of this file could not be read: {e}") },
    }
}

/// Replace the file's free fields by `new` (Python `write_all_tags`); `seen` is the
/// number of free fields the view showed, and a file that holds another number by now
/// is left as it is.  The audio is never changed; the saved results and the library
/// follow, as after `tagedit::save_tags()`.
pub fn write_all_tags(path: &str, new: &[Free], seen: usize, cfg: Option<&Settings>) -> TagOutcome {
    let name = file_name(path);
    let kind = all_tags_kind(path);
    let check = |rows: &[TagRow]| -> Result<(), TagError> {
        if rows.iter().filter(|r| r.free()).count() != seen {
            return Err(TagError("The file's tags were changed in the meantime; open All Tags again.".into()));
        }
        Ok(())
    };
    let written = (|| -> Result<(i64, i64), TagError> {
        if kind == "other" {
            return Err(TagError(other_note(path)));
        }
        let before = crate::store::stat(path).map_err(|e| TagError(e.to_string()))?;
        let data = std::fs::read(path).map_err(|e| TagError(e.to_string()))?;
        let mut failed: Option<TagError> = None;
        let out = if kind == "vorbis" {
            let edit = |comments: Vec<Vec<u8>>| match check(&vorbis_rows(&comments)).and_then(|_| edit_vorbis(&comments, new)) {
                Ok(out) => out,
                Err(e) => {
                    failed = Some(e);
                    comments
                }
            };
            if ext_of(path) == ".flac" {
                embed::flac_rewrite(&data, edit, "The tags are too long for a FLAC file.").map_err(TagError::from)
            } else {
                tagedit::ogg_rewrite(&data, edit)
            }
        } else {
            let edit = |major: u8, frames: Vec<Frame>| match check(&id3_rows(major, &frames)).and_then(|_| edit_id3(major, &frames, new)) {
                Ok(out) => out,
                Err(e) => {
                    failed = Some(e);
                    frames
                }
            };
            embed::mp3_rewrite(&data, edit, "The tags are too long for an ID3 tag.").map_err(TagError::from)
        };
        if let Some(e) = failed {
            return Err(e);
        }
        embed::replace_file(path, &out?).map_err(|e| TagError(e.to_string()))?;
        Ok(before)
    })();
    let (size, mtime) = match written {
        Ok(before) => before,
        Err(e) => {
            return TagOutcome { path: path.to_string(), ok: false, message: format!("The tags of {name} could not be saved: {e}"), tags: vec![] }
        }
    };
    let tags = probe::probe(path).map(|i| i.tags).unwrap_or_default();
    if let Some(st) = cfg.and_then(crate::store::open_store) {
        st.retag_with(path, size, mtime, Some(&tags));
    }
    if let Ok(lib) = crate::musiclib::Library::open(None) {
        lib.retag(path, size, mtime);
        lib.update_file(path);
    }
    TagOutcome { path: path.to_string(), ok: true, message: String::new(), tags }
}

#[cfg(test)]
mod rights_tests {
    use super::rights;

    #[test]
    fn proprietor_distributor_and_copyright_from_any_format() {
        // 2.6 (1e): the File tab's rows; tag names in any case, empty values skipped
        let t = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(
            rights(&t(&[("TOWN", "Mira"), ("publisher", "Lantern Records"), ("copyright", "℗ 2024 Lantern")])),
            ("Mira".into(), "Lantern Records".into(), "℗ 2024 Lantern".into())
        );
        assert_eq!(
            rights(&t(&[("ORGANIZATION", "Night Label"), ("LABEL", "Other"), ("COPYRIGHT", " © Someone ")])),
            ("".into(), "Night Label".into(), "© Someone".into())
        );
        assert_eq!(rights(&t(&[("distributor", ""), ("label", "Kept")])).1, "Kept");
        assert_eq!(rights(&[]), (String::new(), String::new(), String::new()));
    }
}
