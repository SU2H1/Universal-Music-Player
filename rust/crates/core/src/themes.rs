//! Colour themes of the player (2.0), the counterpart of
//! `realhires/themes.py`: the same built-in themes and the same `themes.json`
//! with the user's own, so both versions share them.  2.3: every other colour
//! the apps draw (`EXTRA_COLOR_KEYS`) is derived from the eight (`derived()`)
//! unless the theme sets it; `colors()` gives them all.

use std::path::{Path, PathBuf};

use crate::json::{self, Obj as ObjectBuilder, Value};
use crate::pyunicode::casefold;

pub const THEMES_ENV: &str = "REALHIRES_THEMES";
pub const FILE_NAME: &str = "themes.json";
pub const THEME_FILE_FORMAT: &str = "real-hi-res-theme";
pub const SYSTEM: &str = "Match the system";
pub const MAX_NAME: usize = 80;

pub const COLOR_KEYS: [&str; 8] = ["background", "sidebar", "text", "secondary", "separator", "accent", "panel", "hover"];

pub fn color_label(key: &str) -> &'static str {
    match key {
        "background" => "Background",
        "sidebar" => "Sidebar",
        "text" => "Text",
        "secondary" => "Secondary text",
        "separator" => "Lines",
        "accent" => "Accent",
        "panel" => "Playback panel",
        _ => "Highlight",
    }
}

/// 2.3 ("allow user to color code anything"): the colours the apps derived from the
/// eight before, which a theme may now set too (Python `EXTRA_COLOR_KEYS`).
pub const EXTRA_COLOR_KEYS: [&str; 19] = [
    "row_hover",
    "zebra",
    "selection",
    "field",
    "placeholder",
    "placeholder_icon",
    "disabled",
    "on_accent",
    "quality_hires",
    "quality_lossless",
    "quality_lossy",
    "verdict_fake_lossless",
    "verdict_fake_hires",
    "verdict_suspicious",
    "verdict_real_hires",
    "verdict_cd",
    "verdict_lossy",
    "verdict_error",
    "calendar",
];

/// The English name of an extra colour (Python `EXTRA_COLOR_LABELS`).
pub fn extra_color_label(key: &str) -> &'static str {
    match key {
        "row_hover" => "Row under the pointer",
        "zebra" => "Every other row",
        "selection" => "Selected item",
        "field" => "Text fields",
        "placeholder" => "Missing cover",
        "placeholder_icon" => "Missing cover's icon",
        "disabled" => "Unavailable items",
        "on_accent" => "Text on the accent colour",
        "quality_hires" => "Quality: Hi-Res Lossless",
        "quality_lossless" => "Quality: Lossless",
        "quality_lossy" => "Quality: Lossy",
        "verdict_fake_lossless" => "Quality Check: Fake lossless",
        "verdict_fake_hires" => "Quality Check: Fake hi-res",
        "verdict_suspicious" => "Quality Check: Suspicious",
        "verdict_real_hires" => "Quality Check: Real hi-res",
        "verdict_cd" => "Quality Check: CD quality",
        "verdict_lossy" => "Quality Check: Lossy format",
        "verdict_error" => "Quality Check: Error",
        "calendar" => "Your Stats: days with plays",
        _ => "",
    }
}

/// The English name of any colour key, of the eight or the extra ones.
pub fn any_color_label(key: &str) -> &'static str {
    if COLOR_KEYS.contains(&key) {
        color_label(key)
    } else {
        extra_color_label(key)
    }
}

pub const QUALITY_GOLD_LIGHT: &str = "#c9a227";
pub const QUALITY_GOLD_DARK: &str = "#e0b84a";

/// The verdict colours of the Quality Check page (Python `VERDICT_BASE`).
pub fn verdict_base(key: &str) -> Option<&'static str> {
    Some(match key {
        "verdict_fake_lossless" => "#a3122a",
        "verdict_fake_hires" => "#d32f2f",
        "verdict_suspicious" => "#b26a00",
        "verdict_real_hires" => "#2e7d32",
        "verdict_cd" => "#1565c0",
        "verdict_lossy" => "#6a1b9a",
        "verdict_error" => "#616161",
        _ => return None,
    })
}

/// A verdict code ("FAKE HI-RES"...) to its colour key (Python `VERDICT_COLOR_KEYS`).
pub fn verdict_color_key(code: &str) -> Option<&'static str> {
    Some(match code {
        "FAKE LOSSLESS" => "verdict_fake_lossless",
        "FAKE HI-RES" => "verdict_fake_hires",
        "SUSPICIOUS" => "verdict_suspicious",
        "REAL HI-RES" => "verdict_real_hires",
        "NOT HI-RES" => "verdict_cd",
        "LOSSY FORMAT" => "verdict_lossy",
        "ERROR" => "verdict_error",
        _ => return None,
    })
}

/// "hires", "lossless" or "lossy" to its colour key (Python `QUALITY_COLOR_KEYS`).
pub fn quality_color_key(kind: &str) -> &'static str {
    match kind {
        "hires" => "quality_hires",
        "lossy" => "quality_lossy",
        _ => "quality_lossless",
    }
}

/// "hires", "lossless" or "lossy": the kind of `musiclib::quality()`'s text for a track
/// (Python `quality_kind`).
pub fn quality_kind(t: &crate::musiclib::Track) -> &'static str {
    if t.is_lossy {
        return "lossy";
    }
    let bits = if t.bits == 0 { 16 } else { t.bits };
    if t.sample_rate > 48000 || bits > 16 || t.is_float {
        "hires"
    } else {
        "lossless"
    }
}

fn channels(c: &str) -> [i64; 3] {
    let v = |i: usize| c.get(i..i + 2).and_then(|h| i64::from_str_radix(h, 16).ok()).unwrap_or(0);
    [v(1), v(3), v(5)]
}

/// The colour `t` of the way from `a` to `b` ("#rrggbb"; each channel rounded half to
/// even, as Python's `round()`).
pub fn mix(a: &str, b: &str, t: f64) -> String {
    let (x, y) = (channels(a), channels(b));
    let c = |i: usize| crate::pyfmt::round_int(x[i] as f64 + (y[i] - x[i]) as f64 * t);
    format!("#{:02x}{:02x}{:02x}", c(0), c(1), c(2))
}

pub fn luminance(c: &str) -> f64 {
    let [r, g, b] = channels(c).map(|v| v as f64 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// An extra colour as a theme's eight colours (and whether it is dark) give it
/// (Python `derived`).
pub fn derived(key: &str, t: &Theme) -> String {
    let c = |k: &str| t.color(k).to_string();
    match key {
        "row_hover" => mix(&c("background"), &c("hover"), 0.7),
        "zebra" => mix(&c("background"), &c("hover"), 0.3),
        "selection" | "field" | "placeholder" => c("hover"),
        "placeholder_icon" => mix(&c("hover"), &c("secondary"), 0.6),
        "disabled" => mix(&c("background"), &c("secondary"), 0.45),
        "on_accent" => if luminance(&c("accent")) > 0.62 { "#1d1d1f" } else { "#ffffff" }.to_string(),
        "quality_hires" => if t.dark { QUALITY_GOLD_DARK } else { QUALITY_GOLD_LIGHT }.to_string(),
        "quality_lossless" | "calendar" => c("accent"),
        "quality_lossy" => c("secondary"),
        k => verdict_base(k).unwrap_or("#000000").to_string(),
    }
}

/// Every colour of a theme, the eight then the extra ones (its own value, else
/// derived), as (key, "#rrggbb") (Python `colors`).
pub fn colors(t: &Theme) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = COLOR_KEYS.iter().zip(t.colors.iter()).map(|(k, v)| (*k, v.clone())).collect();
    for k in EXTRA_COLOR_KEYS {
        out.push((k, t.extra_color(k).map(str::to_string).unwrap_or_else(|| derived(k, t))));
    }
    out
}

/// (name, dark, colours in COLOR_KEYS order).  The first eight are Python's
/// (`realhires/themes.py`, checked by `tests/player_additions.rs`); "Mainstream" (2.6, 1u)
/// is the Rust app's alone, since new features are built only in `rust/` (2026-12-03): a
/// near-black page, a black sidebar, dark grey panels, white and light grey text and a
/// bright green accent, inspired by Spotify's dark look (never named so in the app).  Its
/// extra colours are derived (`derived()`): black text on the green accent
/// (`on_accent`), the gold Hi-Res colour of the dark themes, the verdict colours.
/// "Ethical" (2.11) is the Rust app's too, the theme of the Ethical layout: a near-black
/// page and sidebar, cool grey panels and a soft teal accent, colours of its own; and so is
/// "Skin Head" (2.11), the Skin Head layout's: warm charcoal with a coral accent.
pub const BUILTIN: [(&str, bool, [&str; 8]); 11] = [
    ("Light", false, ["#ffffff", "#f5f5f7", "#1d1d1f", "#6e6e73", "#d2d2d7", "#fa2d48", "#f2f2f4", "#e8e8ed"]),
    ("Dark", true, ["#1e1e1e", "#262628", "#f5f5f7", "#a1a1a6", "#3a3a3c", "#fa2d48", "#2c2c2e", "#333336"]),
    ("Midnight", true, ["#0f1221", "#161a2e", "#e8eaf6", "#9aa0c3", "#2a2f4a", "#7c8cff", "#1c2138", "#23294a"]),
    ("Graphite", true, ["#1b1b1d", "#232326", "#ececec", "#9a9a9f", "#38383c", "#ff9f0a", "#2a2a2d", "#313135"]),
    ("Forest", true, ["#121a15", "#18231c", "#e6efe8", "#9db3a3", "#2b3a30", "#4cc38a", "#1d2a22", "#24342a"]),
    ("Ocean", false, ["#f4f8fb", "#e8f0f6", "#102a43", "#52677c", "#c8d6e2", "#0a84ff", "#e9f1f7", "#dbe7f1"]),
    ("Sepia", false, ["#f6efe2", "#ece2cf", "#3b2f22", "#7a6a55", "#d9cbb1", "#c0673a", "#efe5d2", "#e3d6bd"]),
    ("Rose", false, ["#fff7f9", "#fbeaf0", "#3a1d2a", "#8a6574", "#efd3de", "#e0457b", "#f9e6ee", "#f3dbe5"]),
    ("Mainstream", true, ["#121212", "#000000", "#ffffff", "#b3b3b3", "#2a2a2a", "#1ed760", "#181818", "#282828"]),
    ("Ethical", true, ["#0e0f11", "#08090a", "#f4f4f5", "#a0a4ab", "#23262b", "#4fc3b8", "#16181b", "#202328"]),
    ("Skin Head", true, ["#141215", "#0d0b0e", "#f5f2f0", "#a8a1a6", "#2b262b", "#ff9466", "#1c191d", "#272328"]),
];

/// 2.11: in a theme's font list, the platform's own sans-serif font (SF Pro on macOS, Segoe
/// UI on Windows, the system's sans-serif family on Linux).
pub const SYSTEM_SANS: &str = "sans-serif";
/// 2.11: the fonts after a theme's own (the user's words for Mainstream: "the default
/// sans-serif font for the platform", then Helvetica Neue, Helvetica, Arial).
pub const SANS_CHAIN: [&str; 4] = [SYSTEM_SANS, "Helvetica Neue", "Helvetica", "Arial"];
/// 2.11: the fonts a built-in theme asks for, in order; the first one installed on the
/// computer is used.  None of them is bundled with the app (Avenir Next LT Pro and Amazon
/// Ember belong to their makers), so a computer without them uses the next one.
pub const THEME_FONTS: [(&str, &[&str]); 3] = [
    ("Mainstream", &SANS_CHAIN),
    ("Ethical", &["Avenir Next LT Pro", "Avenir Next", SYSTEM_SANS, "Helvetica Neue", "Helvetica", "Arial"]),
    ("Skin Head", &["Amazon Ember", SYSTEM_SANS, "Helvetica Neue", "Helvetica", "Arial"]),
];

/// The fonts of a built-in theme (2.11; empty: the app's own font, SF Pro on macOS and Inter
/// elsewhere).
pub fn theme_fonts(theme: &str) -> &'static [&'static str] {
    THEME_FONTS.iter().find(|(n, _)| *n == theme).map(|(_, f)| *f).unwrap_or(&[])
}

/// The fonts to try, in order: the font chosen in Settings → Appearance → Font, else the
/// theme's (2.11), else none (the app's own font).
pub fn fonts_for(font_family: &str, theme: &str) -> Vec<String> {
    if !font_family.trim().is_empty() {
        return vec![font_family.trim().to_string()];
    }
    theme_fonts(theme).iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// "#rrggbb" in COLOR_KEYS order
    pub colors: [String; 8],
    /// 2.3: the extra colours the theme sets, (key, "#rrggbb") in EXTRA_COLOR_KEYS order
    pub extra: Vec<(String, String)>,
}

impl Theme {
    pub fn color(&self, key: &str) -> &str {
        COLOR_KEYS.iter().position(|k| *k == key).map(|i| self.colors[i].as_str()).unwrap_or("#000000")
    }

    /// An extra colour the theme sets itself (None: it is derived).
    pub fn extra_color(&self, key: &str) -> Option<&str> {
        self.extra.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Set an extra colour ("#rrggbb"), or make it derived again (None or a value
    /// that is not a colour); keeps EXTRA_COLOR_KEYS order.
    pub fn set_extra(&mut self, key: &str, value: Option<&str>) {
        self.extra.retain(|(k, _)| k != key);
        let v = value.map(|v| crate::pyunicode::strip(v).to_lowercase()).unwrap_or_default();
        if EXTRA_COLOR_KEYS.contains(&key) && is_hex(&v) {
            self.extra.push((key.to_string(), v));
            self.extra.sort_by_key(|(k, _)| EXTRA_COLOR_KEYS.iter().position(|e| e == k));
        }
    }

    /// Every colour (the eight, then the extra ones set or derived): `colors(self)`.
    pub fn all_colors(&self) -> Vec<(&'static str, String)> {
        colors(self)
    }

    /// One colour of `all_colors()` by its key.
    pub fn any_color(&self, key: &str) -> String {
        if COLOR_KEYS.contains(&key) {
            self.color(key).to_string()
        } else if EXTRA_COLOR_KEYS.contains(&key) {
            self.extra_color(key).map(str::to_string).unwrap_or_else(|| derived(key, self))
        } else {
            "#000000".into()
        }
    }

    fn colors_json(&self) -> Value {
        let mut colors = ObjectBuilder::new();
        for (k, v) in COLOR_KEYS.iter().zip(self.colors.iter()) {
            colors = colors.put(k, v.as_str());
        }
        for (k, v) in &self.extra {
            colors = colors.put(k, v.as_str());
        }
        colors.build()
    }

    pub fn to_json(&self) -> Value {
        ObjectBuilder::new().put("name", self.name.as_str()).put("dark", self.dark).put("colors", self.colors_json()).build()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeError(pub String);

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn builtin(name: &str) -> Option<Theme> {
    BUILTIN.iter().find(|(n, _, _)| *n == name).map(|(n, dark, c)| Theme {
        name: n.to_string(),
        dark: *dark,
        colors: c.map(str::to_string),
        extra: vec![],
    })
}

pub fn default_path() -> PathBuf {
    std::env::var_os(THEMES_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::store::data_dir().join(FILE_NAME))
}

pub fn clean_name(name: &str) -> String {
    crate::playerstate::clean_name(name)
}

fn is_hex(v: &str) -> bool {
    v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A valid theme from stored data (Python `normalize`).
pub fn normalize(v: &Value) -> Option<Theme> {
    if !matches!(v, Value::Object(_)) {
        return None;
    }
    let name = clean_name(v.get("name").and_then(Value::as_str).unwrap_or(""));
    if name.is_empty() {
        return None;
    }
    let dark = v.get("dark").is_some_and(Value::truthy);
    let base = builtin(if dark { "Dark" } else { "Light" }).unwrap();
    let given = v.get("colors").filter(|c| matches!(c, Value::Object(_)));
    let mut colors = base.colors.clone();
    for (i, k) in COLOR_KEYS.iter().enumerate() {
        if let Some(s) = given.and_then(|g| g.get(k)).and_then(Value::as_str) {
            let s = crate::pyunicode::strip(s).to_lowercase();
            if is_hex(&s) {
                colors[i] = s;
            }
        }
    }
    let mut extra = vec![];
    for k in EXTRA_COLOR_KEYS {
        if let Some(s) = given.and_then(|g| g.get(k)).and_then(Value::as_str) {
            let s = crate::pyunicode::strip(s).to_lowercase();
            if is_hex(&s) {
                extra.push((k.to_string(), s));
            }
        }
    }
    Some(Theme { name, dark, colors, extra })
}

pub fn load_custom(path: Option<&Path>) -> Vec<Theme> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let Some(data) = std::fs::read_to_string(&p).ok().and_then(|t| json::parse(&t).ok()) else { return vec![] };
    let mut seen: Vec<String> = BUILTIN.iter().map(|(n, _, _)| casefold(n)).collect();
    seen.push(casefold(SYSTEM));
    let mut out = vec![];
    if let Some(Value::Array(list)) = data.get("themes") {
        for t in list {
            if let Some(t) = normalize(t) {
                if !seen.contains(&casefold(&t.name)) {
                    seen.push(casefold(&t.name));
                    out.push(t);
                }
            }
        }
    }
    out
}

pub fn save_custom(themes: &[Theme], path: Option<&Path>) -> std::io::Result<PathBuf> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data = ObjectBuilder::new()
        .put("_version", 1i64)
        .put("themes", Value::Array(themes.iter().map(Theme::to_json).collect()))
        .build();
    let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: true };
    let mut tmp = p.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, json::dumps(&data, style) + "\n")?;
    std::fs::rename(&tmp, &p)?;
    Ok(p)
}

/// Every theme name for the menu: Match the system, the built-in, the user's.
pub fn names(custom: &[Theme]) -> Vec<String> {
    let mut v = vec![SYSTEM.to_string()];
    v.extend(BUILTIN.iter().map(|(n, _, _)| n.to_string()));
    v.extend(custom.iter().map(|t| t.name.clone()));
    v
}

/// The theme to draw with; unknown names follow the system.
pub fn resolve(name: &str, system_dark: bool, custom: &[Theme]) -> Theme {
    if let Some(t) = builtin(name) {
        return t;
    }
    if let Some(t) = custom.iter().find(|t| t.name == name) {
        return t.clone();
    }
    builtin(if system_dark { "Dark" } else { "Light" }).unwrap()
}

pub fn check_name(name: &str, custom: &[Theme], renaming: &str) -> Result<String, ThemeError> {
    let clean = clean_name(name);
    if clean.is_empty() {
        return Err(ThemeError("Give the theme a name.".into()));
    }
    let key = casefold(&clean);
    if key == casefold(SYSTEM) || BUILTIN.iter().any(|(n, _, _)| casefold(n) == key) {
        return Err(ThemeError(format!("“{clean}” is the name of a built-in theme; choose another one.")));
    }
    if custom.iter().any(|t| casefold(&t.name) == key && t.name != renaming) {
        return Err(ThemeError(format!("You already have a theme called “{clean}”.")));
    }
    Ok(clean)
}

/// "Midnight copy", "Midnight copy 2"...
pub fn copy_name(base: &str, custom: &[Theme]) -> String {
    let taken: Vec<String> = names(custom).iter().map(|n| casefold(n)).collect();
    let mut name = clean_name(&format!("{base} copy"));
    let mut n = 2;
    while taken.contains(&casefold(&name)) {
        name = clean_name(&format!("{base} copy {n}"));
        n += 1;
    }
    name
}

pub fn export_theme(t: &Theme) -> String {
    let data = ObjectBuilder::new()
        .put("format", THEME_FILE_FORMAT)
        .put("version", 1i64)
        .put("name", t.name.as_str())
        .put("dark", t.dark)
        .put("colors", t.colors_json())
        .build();
    let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: true };
    json::dumps(&data, style) + "\n"
}

/// A new custom theme from an exported file (a taken name gets " 2", " 3"...).
pub fn import_theme(text: &str, custom: &[Theme]) -> Result<Theme, ThemeError> {
    let data = json::parse(text.trim_start_matches('\u{feff}')).ok();
    let mut t = data
        .as_ref()
        .filter(|d| matches!(d.get("colors"), Some(Value::Object(_))))
        .and_then(normalize)
        .ok_or_else(|| ThemeError("This file is not a theme of Universal Music Player.".into()))?;
    let taken: Vec<String> = names(custom).iter().map(|n| casefold(n)).collect();
    let base = t.name.clone();
    let mut n = 2;
    while taken.contains(&casefold(&t.name)) {
        t.name = clean_name(&format!("{base} {n}"));
        n += 1;
    }
    Ok(t)
}

pub const FOLDER_NAME: &str = "themes";
pub const MAX_FILE_BYTES: u64 = 1 << 20;

/// A theme from a file in the themes folder.
#[derive(Clone, Debug, PartialEq)]
pub struct FileTheme {
    pub theme: Theme,
    pub file: PathBuf,
}

/// The themes folder: "themes" next to themes.json (Python `folder`).
pub fn folder(path: Option<&Path>) -> PathBuf {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let abs = PathBuf::from(crate::paths::abspath(&p.to_string_lossy()));
    abs.parent().map(Path::to_path_buf).unwrap_or_default().join(FOLDER_NAME)
}

/// The themes of the .json files in the themes folder, in file-name order; a
/// taken name gets " 2", " 3"...; files that are not themes are left out
/// (Python `load_folder`).
pub fn load_folder(custom: &[Theme], folder_path: Option<&Path>) -> Vec<FileTheme> {
    let d = folder_path.map(Path::to_path_buf).unwrap_or_else(|| folder(None));
    let Ok(entries) = std::fs::read_dir(&d) else { return vec![] };
    let mut files: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && n.len() >= 5 && n[n.len() - 5..].eq_ignore_ascii_case(".json"))
        .collect();
    files.sort();
    let mut known: Vec<Theme> = custom.to_vec();
    let mut out = vec![];
    for n in files {
        let p = d.join(&n);
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let Some(text) = std::fs::read(&p).ok().and_then(|b| String::from_utf8(b).ok()) else { continue };
        let Ok(t) = import_theme(&text, &known) else { continue };
        known.push(t.clone());
        out.push(FileTheme { theme: t, file: p });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.6 (1u, Rust app only): the ninth built-in theme, "Mainstream", in the style of
    /// Spotify's dark look: listed after the other eight, its eight colours as the spec gives
    /// them, black text on its green accent, the rest derived, and its name taken like the
    /// other built-in names.
    #[test]
    fn theme_26_mainstream() {
        let names = names(&[]);
        assert_eq!(names.len(), 12, "{names:?}");
        assert_eq!(names[9], "Mainstream", "after Rose: {names:?}");
        assert!(!names.iter().any(|n| n.to_lowercase().contains("spotify")), "never named after Spotify");
        let t = builtin("Mainstream").expect("a built-in theme");
        assert!(t.dark && t.extra.is_empty());
        let want = [
            ("background", "#121212"),
            ("sidebar", "#000000"),
            ("text", "#ffffff"),
            ("secondary", "#b3b3b3"),
            ("separator", "#2a2a2a"),
            ("accent", "#1ed760"),
            ("panel", "#181818"),
            ("hover", "#282828"),
        ];
        for (k, v) in want {
            assert_eq!(t.color(k), v, "{k}");
        }
        // black text on the bright green accent (the light themes' near-black), the dark
        // themes' gold for Hi-Res, the accent for lossless, the verdicts' own colours
        assert_eq!(t.any_color("on_accent"), "#1d1d1f");
        assert!(luminance(&t.any_color("on_accent")) < 0.15 && luminance(t.color("accent")) > 0.62);
        assert_eq!(t.any_color("quality_hires"), QUALITY_GOLD_DARK);
        assert_eq!(t.any_color("quality_lossless"), "#1ed760");
        assert_eq!(t.any_color("quality_lossy"), "#b3b3b3");
        assert_eq!(t.any_color("selection"), "#282828");
        assert_eq!(t.any_color("row_hover"), mix("#121212", "#282828", 0.7));
        for k in EXTRA_COLOR_KEYS.iter().filter(|k| k.starts_with("verdict_")) {
            assert_eq!(t.any_color(k), verdict_base(k).unwrap(), "{k}");
        }
        assert_eq!(colors(&t).len(), COLOR_KEYS.len() + EXTRA_COLOR_KEYS.len());
        // chosen by name; its name is taken like the other built-in themes'
        assert_eq!(resolve("Mainstream", false, &[]), t);
        assert!(check_name("mainstream", &[], "").unwrap_err().0.contains("built-in theme"));
        let file = export_theme(&Theme { name: "Mainstream".into(), ..builtin("Dark").unwrap() });
        assert_eq!(import_theme(&file, &[]).unwrap().name, "Mainstream 2");
        assert!(crate::settings::THEMES.contains(&"Mainstream"));
        let help = crate::settings::Settings::field_info().into_iter().find(|f| f.name == "theme").unwrap().help;
        assert!(help.contains("Sepia, Rose, Mainstream, Ethical, Skin Head)"), "{help}");
    }

    /// 2.11: the tenth built-in theme, "Ethical", the Ethical layout's: after Mainstream,
    /// dark, its own colours, dark text on its light teal accent, the rest derived.
    #[test]
    fn theme_211_fonts() {
        // the user's words of 2026-12-09: Mainstream the platform's sans-serif, then Helvetica
        // Neue, Helvetica, Arial; Ethical Avenir Next LT Pro first
        assert_eq!(theme_fonts("Mainstream"), &[SYSTEM_SANS, "Helvetica Neue", "Helvetica", "Arial"]);
        let ethical = theme_fonts("Ethical");
        assert_eq!(ethical[0], "Avenir Next LT Pro");
        assert!(ethical.ends_with(&SANS_CHAIN));
        assert_eq!(theme_fonts("Skin Head")[0], "Amazon Ember");
        assert!(theme_fonts("Skin Head").ends_with(&SANS_CHAIN));
        assert!(theme_fonts("Light").is_empty() && theme_fonts(SYSTEM).is_empty() && theme_fonts("Mine").is_empty());
        // the font chosen in Settings wins over the theme's
        assert_eq!(fonts_for("Georgia", "Mainstream"), ["Georgia"]);
        assert_eq!(fonts_for(" ", "Mainstream").len(), 4);
        assert!(fonts_for("", "Dark").is_empty());
        for (name, _) in THEME_FONTS {
            assert!(builtin(name).is_some(), "{name} is a built-in theme");
        }
    }

    /// 2.11: "Skin Head", the Skin Head layout's theme, after Ethical.
    #[test]
    fn theme_211_skin_head() {
        let names = names(&[]);
        assert_eq!(names[11], "Skin Head", "after Ethical: {names:?}");
        let t = builtin("Skin Head").expect("a built-in theme");
        assert!(t.dark && t.extra.is_empty());
        assert_eq!(t.color("accent"), "#ff9466");
        assert!(luminance(&t.any_color("on_accent")) < 0.15, "dark text on the coral accent");
        assert_eq!(resolve("Skin Head", false, &[]), t);
        assert!(check_name("skin head", &[], "").unwrap_err().0.contains("built-in theme"));
        assert!(crate::settings::THEMES.contains(&"Skin Head"));
    }

    #[test]
    fn theme_211_ethical() {
        let names = names(&[]);
        assert_eq!(names[10], "Ethical", "after Mainstream: {names:?}");
        let t = builtin("Ethical").expect("a built-in theme");
        assert!(t.dark && t.extra.is_empty());
        assert_eq!(t.color("accent"), "#4fc3b8");
        assert_eq!(t.color("background"), "#0e0f11");
        assert!(luminance(&t.any_color("on_accent")) < 0.15, "dark text on the accent");
        assert_eq!(t.any_color("quality_hires"), QUALITY_GOLD_DARK);
        assert_eq!(resolve("Ethical", false, &[]), t);
        assert!(check_name("ethical", &[], "").unwrap_err().0.contains("built-in theme"));
        assert!(crate::settings::THEMES.contains(&"Ethical"));
    }
}
