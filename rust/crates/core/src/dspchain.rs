//! DSP components and the DSP chain (2.5, docs/player-spec.md "11a" and "11b"): the Rust
//! version of `realhires/dspchain.py`, which gives the same answers and writes the same
//! bytes (vectors `tests/python_dspchain.json`, from `rust/tools/gen_dspchain_vectors.py`).
//!
//! A **component** is a description, not code: an id, a name, an author, a description,
//! parameters and an FFmpeg audio-filter template with `{key}` placeholders.  The
//! components that are switched on form the **chain**, which both apps run inside the
//! song's FFmpeg decode (`-af`), after ReplayGain and the equalizer.  A component file
//! comes from a stranger, so `check_component()` makes sure it can do nothing but process
//! samples: the template is parsed (`parse_template()`) and the filter text FFmpeg gets is
//! written again from that parse (`render()`); only the filters and options of
//! `allowed_filters()` can be used, every option has limits (no gain above +12 dB), and a
//! parameter's value is always a number this module formats itself (`fmt()`) or one of the
//! words the option knows.
//!
//! The chain is kept in `player.json` under `dsp` (`DspState`, `clean_state()`); the
//! components folder (`components_folder()`) holds one .json file per third-party
//! component (`load_components()`); chain presets are exported and imported as
//! `universal-music-player-dsp-chain` files.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::eq::{self, EqState};
use crate::json::{self, Obj, Style, Value};
use crate::pyfmt;
use crate::pyunicode::{casefold, is_space, rstrip, strip};

pub const COMPONENTS_ENV: &str = "REALHIRES_COMPONENTS";
pub const FOLDER_NAME: &str = "components";
pub const COMPONENT_FORMAT: &str = "universal-music-player-component";
pub const COMPONENT_VERSION: i64 = 1;
pub const COMPONENT_TYPE: &str = "dsp";
pub const CHAIN_FORMAT: &str = "universal-music-player-dsp-chain";
pub const CHAIN_VERSION: i64 = 1;
pub const BUILTIN_PREFIX: &str = "builtin.";

pub const MAX_CHAIN: usize = 16;
pub const MAX_PRESETS: usize = 100;
pub const MAX_FILE_BYTES: u64 = 1 << 20;
pub const MAX_ID: usize = 64;
pub const MAX_NAME: usize = 60;
pub const MAX_PRESET_NAME: usize = 80;
pub const MAX_AUTHOR: usize = 80;
pub const MAX_DESCRIPTION: usize = 400;
pub const MAX_HOMEPAGE: usize = 200;
pub const MAX_LABEL: usize = 40;
pub const MAX_UNIT: usize = 8;
pub const MAX_PARAMS: usize = 16;
pub const MAX_CHOICES: usize = 32;
pub const MAX_FILTERS: usize = 8;
pub const MAX_FILTER_CHARS: usize = 1000;
pub const MAX_WORD: usize = 24;
pub const MAX_NUMBER: f64 = 1e9;
pub const SHOWN_CHARS: usize = 60;
pub const NYQUIST_PART: f64 = 0.45;
pub const GAIN_MAX: f64 = 4.0;
pub const PAN_GAIN_MAX: f64 = 4.0;
pub const ECHO_MAX_MS: f64 = 1000.0;
/// 11c: VST plugins kept, parameter values kept per plugin, characters of a plugin's chunk
/// (base64), of a plugin's path and of its name
pub const MAX_VST: usize = 16;
pub const MAX_VST_PARAMS: usize = 1024;
pub const MAX_VST_CHUNK: usize = 2_000_000;
pub const MAX_VST_PATH: usize = 4096;
pub const MAX_VST_NAME: usize = 64;
/// What the chain's filter text starts with: 64-bit floats, stereo.
pub const PREFIX: &str = "aformat=sample_fmts=dbl:channel_layouts=stereo";
pub const TEMPLATE_CHARS: &str = "abcdefghijklmnopqrstuvwxyz0123456789_.-+*|<=:,{}B";

// ---------------------------------------------------------------- messages ---
pub const NOT_A_COMPONENT: &str = "This file is not a component of Universal Music Player.";
pub const UNKNOWN_VERSION: &str = "This component has a format version that Universal Music Player does not know.";
pub const NEWER_VERSION: &str =
    "This component was made for a newer version of Universal Music Player. Update the app to use it.";
pub const BAD_TYPE: &str = "This component is of a kind that Universal Music Player does not know (it knows “dsp”).";
pub const BAD_ID: &str = "A component needs an id such as “author.name”: lowercase letters and digits, with dots, hyphens or underscores between them, at most 64 characters.";
pub const RESERVED_ID: &str = "Ids that start with “builtin.” are kept for the components that come with the app.";
pub const NO_NAME: &str = "Give the component a name.";
pub const BAD_HOMEPAGE: &str = "The homepage of a component must be a web address that starts with https:// or http://.";
pub const PARAMS_NOT_A_LIST: &str = "The parameters of a component must be a list.";
pub const TOO_MANY_PARAMS: &str = "A component can have at most 16 parameters.";
pub const NO_FILTER: &str = "A component needs a filter: the FFmpeg audio filters it runs.";
pub const FILTER_TOO_LONG: &str = "The filter of a component can have at most 1000 characters.";
pub const TOO_MANY_FILTERS: &str = "A component can run at most 8 filters.";
pub const EMPTY_FILTER: &str =
    "The filter has an empty part: write the filters one after the other with a comma between them.";
pub const BAD_PLACEHOLDER: &str =
    "A placeholder such as {gain} must be the whole value of an option (or of a gain in pan).";
pub const BAD_PAN: &str = "The filter “pan” must be written as pan=stereo|c0=…|c1=…, each side a sum of c0 and c1 with a gain from 0 to 4 in front (0.5*c0+0.5*c1, c0-c1).";
pub const TOO_LARGE: &str = "The file is larger than 1 MB, which no component is.";
pub const UNREADABLE: &str = "The file could not be read.";
pub const IN_FOLDER: &str = "This component is in the components folder already.";
pub const NOT_A_CHAIN: &str = "This file is not a DSP chain of Universal Music Player.";
pub const CHAIN_UNKNOWN_VERSION: &str =
    "This DSP chain has a format version that Universal Music Player does not know.";
pub const CHAIN_NEWER_VERSION: &str =
    "This DSP chain was made by a newer version of Universal Music Player. Update the app to use it.";
pub const CHAIN_NOT_A_LIST: &str = "The chain of a DSP chain file must be a list.";
pub const CHAIN_TOO_LONG: &str = "A DSP chain can have at most 16 components.";
pub const NO_PRESET_NAME: &str = "Give the chain a name.";
pub const TOO_MANY_PRESETS: &str = "You can keep at most 100 chains.";
pub const CHAIN_TOO_LARGE: &str = "The file is larger than 1 MB, which no DSP chain is.";
pub const DSP_ON: &str = "The DSP chain is on, so the samples are changed.";
pub const REFUSED: &str = "FFmpeg refused the DSP chain, so the music plays without it until the chain is changed.";
pub const OFF: &str = "Off";

/// A component, a chain file or a name that cannot be used; the message says why in a
/// full sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct DspError(pub String);

impl std::fmt::Display for DspError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DspError {}

pub type Result<T> = std::result::Result<T, DspError>;

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(DspError(message.into()))
}

// -------------------------------------------------------- allowed filters ---
/// What the value of an option may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spec {
    Num(f64, f64),
    Int(f64, f64),
    /// a frequency in Hz: never above NYQUIST_PART of the sample rate when rendered
    Freq(f64, f64),
    /// a factor (1 = unchanged), which a template may also write in dB
    Gain(f64, f64),
    Word(&'static [&'static str]),
}

impl Spec {
    fn kind(&self) -> &'static str {
        match self {
            Spec::Num(..) => "num",
            Spec::Int(..) => "int",
            Spec::Freq(..) => "freq",
            Spec::Gain(..) => "gain",
            Spec::Word(_) => "word",
        }
    }

    fn range(&self) -> (f64, f64) {
        match *self {
            Spec::Num(a, b) | Spec::Int(a, b) | Spec::Freq(a, b) | Spec::Gain(a, b) => (a, b),
            Spec::Word(_) => (0.0, 0.0),
        }
    }

    fn words(&self) -> &'static [&'static str] {
        match self {
            Spec::Word(w) => w,
            _ => &[],
        }
    }

    /// As the Python table holds it: ["num", lo, hi] or ["word", "a", "b"…].
    pub fn to_json(&self) -> Value {
        match self {
            Spec::Word(w) => {
                let mut v = vec![Value::Str("word".into())];
                v.extend(w.iter().map(|s| Value::Str(s.to_string())));
                Value::Array(v)
            }
            s => {
                let (a, b) = s.range();
                Value::Array(vec![Value::Str(s.kind().into()), Value::Float(a), Value::Float(b)])
            }
        }
    }
}

/// One filter a component may use: its options and what they take, the options the
/// player always adds, and the options added when the template sets none of some names.
#[derive(Clone, Debug)]
pub struct FilterSpec {
    pub name: &'static str,
    pub options: Vec<(&'static str, Spec)>,
    pub fixed: Vec<&'static str>,
    pub ensure: Vec<(Vec<&'static str>, &'static str)>,
}

impl FilterSpec {
    pub fn option(&self, key: &str) -> Option<Spec> {
        self.options.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)
    }
}

fn with_short(options: Vec<(&'static str, Spec)>, pairs: &[(&'static str, &'static str)]) -> Vec<(&'static str, Spec)> {
    let mut out = options.clone();
    for (short, long) in pairs {
        let spec = options.iter().find(|(k, _)| k == long).map(|(_, s)| *s).expect("long option");
        out.push((short, spec));
    }
    out
}

const F: Spec = Spec::Freq(10.0, 20000.0);
const MIX: Spec = Spec::Num(0.0, 1.0);
const LEVEL: Spec = Spec::Gain(0.015625, GAIN_MAX);
const DB: Spec = Spec::Num(-30.0, 12.0);
const ONOFF: Spec = Spec::Int(0.0, 1.0);
const BQ: [(&str, &str); 3] = [("f", "frequency"), ("w", "width"), ("m", "mix")];

fn bq(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut v = BQ.to_vec();
    v.extend_from_slice(extra);
    v
}

fn shelf() -> Vec<(&'static str, Spec)> {
    with_short(
        vec![("frequency", F), ("gain", DB), ("width", Spec::Num(0.1, 0.71)), ("poles", Spec::Int(1.0, 2.0)), ("mix", MIX)],
        &bq(&[("g", "gain"), ("p", "poles")]),
    )
}

fn pass() -> Vec<(&'static str, Spec)> {
    with_short(
        vec![("frequency", F), ("width", Spec::Num(0.1, 1.5)), ("poles", Spec::Int(1.0, 2.0)), ("mix", MIX)],
        &bq(&[("p", "poles")]),
    )
}

fn band() -> Vec<(&'static str, Spec)> {
    with_short(vec![("frequency", F), ("width", Spec::Num(0.1, 30.0)), ("mix", MIX)], &bq(&[]))
}

/// The filters a component may use (the Python `ALLOWED_FILTERS`, in its order).
pub fn allowed_filters() -> &'static [FilterSpec] {
    static TABLE: OnceLock<Vec<FilterSpec>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let plain = |name, options| FilterSpec { name, options, fixed: vec![], ensure: vec![] };
        vec![
            FilterSpec { name: "volume", options: vec![("volume", Spec::Gain(0.0, GAIN_MAX))], fixed: vec!["precision=double"], ensure: vec![] },
            plain("bass", shelf()),
            plain("lowshelf", shelf()),
            plain("treble", shelf()),
            plain("highshelf", shelf()),
            plain(
                "tiltshelf",
                with_short(
                    vec![("frequency", F), ("gain", Spec::Num(-12.0, 12.0)), ("width", Spec::Num(0.1, 0.71)), ("poles", Spec::Int(1.0, 2.0)), ("mix", MIX)],
                    &bq(&[("g", "gain"), ("p", "poles")]),
                ),
            ),
            plain("equalizer", with_short(vec![("frequency", F), ("gain", DB), ("width", Spec::Num(0.1, 30.0)), ("mix", MIX)], &bq(&[("g", "gain")]))),
            plain("highpass", pass()),
            plain("lowpass", pass()),
            plain("bandpass", band()),
            plain("bandreject", band()),
            plain(
                "allpass",
                with_short(vec![("frequency", F), ("width", Spec::Num(0.1, 10.0)), ("mix", MIX), ("order", Spec::Int(1.0, 2.0))], &bq(&[("o", "order")])),
            ),
            plain(
                "crossfeed",
                vec![
                    ("strength", Spec::Num(0.0, 1.0)),
                    ("range", Spec::Num(0.0, 1.0)),
                    ("slope", Spec::Num(0.01, 1.0)),
                    ("level_in", Spec::Gain(0.0, 1.0)),
                    ("level_out", Spec::Gain(0.0, 1.0)),
                ],
            ),
            plain("extrastereo", vec![("m", Spec::Num(0.0, 4.0)), ("c", ONOFF)]),
            plain(
                "stereotools",
                vec![
                    ("level_in", LEVEL),
                    ("level_out", LEVEL),
                    ("balance_in", Spec::Num(-1.0, 1.0)),
                    ("balance_out", Spec::Num(-1.0, 1.0)),
                    ("softclip", ONOFF),
                    ("mutel", ONOFF),
                    ("muter", ONOFF),
                    ("phasel", ONOFF),
                    ("phaser", ONOFF),
                    ("mode", Spec::Int(0.0, 10.0)),
                    ("slev", LEVEL),
                    ("sbal", Spec::Num(-1.0, 1.0)),
                    ("mlev", LEVEL),
                    ("mpan", Spec::Num(-1.0, 1.0)),
                    ("base", Spec::Num(-1.0, 1.0)),
                    ("phase", Spec::Num(0.0, 360.0)),
                    ("bmode_in", Spec::Word(&["balance", "amplitude", "power"])),
                    ("bmode_out", Spec::Word(&["balance", "amplitude", "power"])),
                ],
            ),
            plain(
                "acompressor",
                vec![
                    ("level_in", LEVEL),
                    ("threshold", Spec::Gain(0.000976563, 1.0)),
                    ("ratio", Spec::Num(1.0, 20.0)),
                    ("attack", Spec::Num(0.01, 2000.0)),
                    ("release", Spec::Num(0.01, 9000.0)),
                    ("makeup", Spec::Gain(1.0, GAIN_MAX)),
                    ("knee", Spec::Gain(1.0, 8.0)),
                    ("link", Spec::Word(&["average", "maximum"])),
                    ("detection", Spec::Word(&["peak", "rms"])),
                    ("mix", MIX),
                ],
            ),
            FilterSpec {
                name: "alimiter",
                options: vec![
                    ("level_in", LEVEL),
                    ("level_out", LEVEL),
                    ("limit", Spec::Gain(0.0625, 1.0)),
                    ("attack", Spec::Num(0.1, 80.0)),
                    ("release", Spec::Num(1.0, 8000.0)),
                    ("asc", ONOFF),
                    ("asc_level", Spec::Num(0.0, 1.0)),
                ],
                fixed: vec!["level=0", "latency=1"],
                ensure: vec![],
            },
            FilterSpec {
                name: "dynaudnorm",
                options: with_short(
                    vec![
                        ("framelen", Spec::Int(10.0, 8000.0)),
                        ("gausssize", Spec::Int(3.0, 301.0)),
                        ("peak", Spec::Gain(0.05, 1.0)),
                        ("maxgain", Spec::Gain(1.0, GAIN_MAX)),
                        ("targetrms", Spec::Num(0.0, 1.0)),
                        ("coupling", ONOFF),
                        ("correctdc", ONOFF),
                        ("altboundary", ONOFF),
                        ("compress", Spec::Num(0.0, 30.0)),
                        ("threshold", Spec::Num(0.0, 1.0)),
                    ],
                    &[
                        ("f", "framelen"),
                        ("g", "gausssize"),
                        ("p", "peak"),
                        ("m", "maxgain"),
                        ("r", "targetrms"),
                        ("n", "coupling"),
                        ("c", "correctdc"),
                        ("b", "altboundary"),
                        ("s", "compress"),
                        ("t", "threshold"),
                    ],
                ),
                fixed: vec![],
                ensure: vec![(vec!["m", "maxgain"], "maxgain=4")],
            },
            plain(
                "asoftclip",
                vec![
                    ("type", Spec::Word(&["hard", "tanh", "atan", "cubic", "exp", "alg", "quintic", "sin", "erf"])),
                    ("threshold", Spec::Gain(0.01, 1.0)),
                    ("output", Spec::Gain(0.01, GAIN_MAX)),
                    ("param", Spec::Num(0.01, 3.0)),
                ],
            ),
            plain(
                "aexciter",
                vec![
                    ("level_in", Spec::Gain(0.0, GAIN_MAX)),
                    ("level_out", Spec::Gain(0.0, GAIN_MAX)),
                    ("amount", Spec::Gain(0.0, GAIN_MAX)),
                    ("drive", Spec::Num(0.1, 10.0)),
                    ("blend", Spec::Num(-10.0, 10.0)),
                    ("freq", Spec::Freq(2000.0, 12000.0)),
                ],
            ),
            plain("deesser", vec![("i", Spec::Num(0.0, 1.0)), ("m", Spec::Num(0.0, 1.0)), ("f", Spec::Num(0.0, 1.0))]),
            FilterSpec {
                name: "aemphasis",
                options: vec![
                    ("level_in", Spec::Gain(0.0, GAIN_MAX)),
                    ("level_out", Spec::Gain(0.0, GAIN_MAX)),
                    ("type", Spec::Word(&["cd", "50fm", "75fm"])),
                ],
                fixed: vec!["mode=reproduction"],
                ensure: vec![],
            },
            plain(
                "acrusher",
                vec![
                    ("level_in", LEVEL),
                    ("level_out", LEVEL),
                    ("bits", Spec::Num(1.0, 64.0)),
                    ("mix", MIX),
                    ("mode", Spec::Word(&["lin", "log"])),
                    ("dc", Spec::Num(0.25, 4.0)),
                    ("aa", Spec::Num(0.0, 1.0)),
                    ("samples", Spec::Num(1.0, 250.0)),
                    ("lfo", ONOFF),
                    ("lforange", Spec::Num(1.0, 250.0)),
                    ("lforate", Spec::Num(0.01, 200.0)),
                ],
            ),
            plain("tremolo", vec![("f", Spec::Num(0.1, 20.0)), ("d", Spec::Num(0.0, 1.0))]),
            plain(
                "apulsator",
                vec![
                    ("level_in", LEVEL),
                    ("level_out", LEVEL),
                    ("mode", Spec::Word(&["sine", "triangle", "square", "sawup", "sawdown"])),
                    ("amount", Spec::Num(0.0, 1.0)),
                    ("offset_l", Spec::Num(0.0, 1.0)),
                    ("offset_r", Spec::Num(0.0, 1.0)),
                    ("width", Spec::Num(0.0, 2.0)),
                    ("timing", Spec::Word(&["bpm", "ms", "hz"])),
                    ("bpm", Spec::Num(30.0, 300.0)),
                    ("ms", Spec::Int(10.0, 2000.0)),
                    ("hz", Spec::Num(0.01, 100.0)),
                ],
            ),
            plain(
                "aecho",
                vec![
                    ("in_gain", Spec::Num(0.0, 1.0)),
                    ("out_gain", Spec::Num(0.0, 1.0)),
                    ("delays", Spec::Num(1.0, ECHO_MAX_MS)),
                    ("decays", Spec::Num(0.01, 1.0)),
                ],
            ),
            plain("pan", vec![]),
        ]
    })
}

/// The allowed filter called `name`.
pub fn allowed(name: &str) -> Option<&'static FilterSpec> {
    allowed_filters().iter().find(|f| f.name == name)
}

// ------------------------------------------------------------------ patterns ---
fn is_lower_digit(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// `[a-z0-9]+(?:[._-][a-z0-9]+)*`
fn id_ok(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut prev_sep = true;
    for c in s.chars() {
        if is_lower_digit(c) {
            prev_sep = false;
        } else if matches!(c, '.' | '_' | '-') {
            if prev_sep {
                return false;
            }
            prev_sep = true;
        } else {
            return false;
        }
    }
    !prev_sep
}

/// `[a-z][a-z0-9_]{0,23}`
fn key_ok(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_lowercase())
        && s.chars().count() <= 24
        && it.all(|c| is_lower_digit(c) || c == '_')
}

/// `[a-z][a-z0-9_]*`
fn name_ok(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_lowercase()) && it.all(|c| is_lower_digit(c) || c == '_')
}

/// `-?[0-9]{1,9}(?:\.[0-9]{1,6})?`
fn number_ok(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (s, None),
    };
    let digits = |t: &str, n: usize| !t.is_empty() && t.len() <= n && t.bytes().all(|b| b.is_ascii_digit());
    digits(whole, 9) && frac.is_none_or(|f| digits(f, 6))
}

/// `[a-z0-9_]{1,24}`
fn word_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_WORD && s.chars().all(|c| is_lower_digit(c) || c == '_')
}

// ------------------------------------------------------------------ numbers ---
/// A number of a component as it is kept, or None: not a number, not finite, or beyond MAX_NUMBER.
fn number(v: Option<&Value>) -> Option<f64> {
    let f = match v? {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        _ => return None,
    };
    if !f.is_finite() || f.abs() > MAX_NUMBER {
        return None;
    }
    Some(f)
}

/// `v` rounded to six decimals.
pub fn q6(v: f64) -> f64 {
    pyfmt::f(v, 6).parse().unwrap_or(v)
}

/// A number as the filter text holds it: at most six decimals, no exponent, no trailing zeros.
pub fn fmt(v: f64) -> String {
    let s = pyfmt::f(v, 6);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

fn whole(v: f64) -> bool {
    v == v.floor()
}

fn linear(v: f64, db: bool) -> f64 {
    if db {
        10f64.powf(v / 20.0)
    } else {
        v
    }
}

fn within(v: f64, lo: f64, hi: f64) -> bool {
    let tol = 1e-9 * lo.abs().max(hi.abs()).max(1.0);
    lo - tol <= v && v <= hi + tol
}

/// A text of a component: its words with single spaces, at most `limit` characters.
pub fn clean_text(value: &str, limit: usize) -> String {
    let joined = value.split(is_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let cut: String = joined.chars().take(limit).collect();
    rstrip(&cut).to_string()
}

fn shown(text: &str) -> String {
    let text = text.split(is_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if text.chars().count() <= SHOWN_CHARS {
        text
    } else {
        text.chars().take(SHOWN_CHARS - 1).collect::<String>() + "…"
    }
}

// --------------------------------------------------------------- parameters ---
/// A parameter's value: a number, or a word.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Word(String),
}

impl Val {
    pub fn to_json(&self) -> Value {
        match self {
            Val::Num(f) => Value::Float(*f),
            Val::Word(w) => Value::Str(w.clone()),
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(f) => Some(*f),
            Val::Word(_) => None,
        }
    }
}

/// A choice's value as it is kept (Python `_choice_value`).
pub fn choice_value(v: Option<&Value>) -> Option<Val> {
    match v? {
        Value::Str(s) => word_ok(s).then(|| Val::Word(s.clone())),
        other => number(Some(other)).map(Val::Num),
    }
}

/// A value as text ("tanh", "3", "0.5").
pub fn value_text(v: &Val) -> String {
    match v {
        Val::Word(w) => w.clone(),
        Val::Num(f) => fmt(*f),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: Val,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Number { min: f64, max: f64, step: f64, default: f64, unit: String },
    Choice { choices: Vec<Choice>, default: Val },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub key: String,
    pub label: String,
    pub kind: Kind,
}

impl Param {
    pub fn default(&self) -> Val {
        match &self.kind {
            Kind::Number { default, .. } => Val::Num(*default),
            Kind::Choice { default, .. } => default.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        match &self.kind {
            Kind::Number { min, max, step, default, unit } => Obj::new()
                .put("key", self.key.as_str())
                .put("label", self.label.as_str())
                .put("kind", "number")
                .put("min", *min)
                .put("max", *max)
                .put("step", *step)
                .put("default", *default)
                .put("unit", unit.as_str())
                .build(),
            Kind::Choice { choices, default } => Obj::new()
                .put("key", self.key.as_str())
                .put("label", self.label.as_str())
                .put("kind", "choice")
                .put(
                    "choices",
                    Value::Array(
                        choices.iter().map(|c| Obj::new().put("value", c.value.to_json()).put("label", c.label.as_str()).build()).collect(),
                    ),
                )
                .put("default", default.to_json())
                .build(),
        }
    }
}

fn str_of(v: Option<&Value>) -> Option<&str> {
    match v {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// Parameter number `n` of a component, checked and as it is kept.
pub fn check_param(p: &Value, n: usize, keys: &[String]) -> Result<Param> {
    if !matches!(p, Value::Object(_)) {
        return fail(format!("Parameter {n} is not a parameter: a parameter has a key, a label and a kind."));
    }
    let key = match str_of(p.get("key")) {
        Some(k) if key_ok(k) => k.to_string(),
        _ => {
            return fail(format!(
                "Parameter {n} needs a key: a lowercase letter, then letters, digits or underscores, at most 24 characters."
            ))
        }
    };
    if keys.contains(&key) {
        return fail(format!("Two parameters have the key “{key}”."));
    }
    let label = match p.get("label") {
        None => key.clone(),
        Some(Value::Str(s)) => s.clone(),
        Some(_) => return fail(format!("The label of the parameter “{key}” must be a text.")),
    };
    let label = Some(clean_text(&label, MAX_LABEL)).filter(|s| !s.is_empty()).unwrap_or_else(|| key.clone());
    match str_of(p.get("kind")) {
        Some("number") => {
            let (lo, hi, default) = (number(p.get("min")), number(p.get("max")), number(p.get("default")));
            let (Some(lo), Some(hi)) = (lo, hi) else {
                return fail(format!("The parameter “{key}” needs a smallest and a largest value (min and max)."));
            };
            if !(lo < hi) {
                return fail(format!("The largest value of the parameter “{key}” must be above its smallest value."));
            }
            let Some(default) = default else {
                return fail(format!("The parameter “{key}” needs a default value."));
            };
            if !(lo <= default && default <= hi) {
                return fail(format!(
                    "The default of the parameter “{key}” must lie between its smallest and its largest value."
                ));
            }
            let step = match p.get("step") {
                None => Some(0.0),
                v => number(v),
            };
            let step = match step {
                Some(s) if s >= 0.0 && s <= hi - lo => s,
                _ => {
                    return fail(format!(
                        "The step of the parameter “{key}” must be a number from 0 to the width of its range (0: any value)."
                    ))
                }
            };
            let unit = match p.get("unit") {
                None => String::new(),
                Some(Value::Str(s)) => s.clone(),
                Some(_) => return fail(format!("The unit of the parameter “{key}” must be a text.")),
            };
            Ok(Param { key, label, kind: Kind::Number { min: lo, max: hi, step, default, unit: clean_text(&unit, MAX_UNIT) } })
        }
        Some("choice") => {
            let choices = match p.get("choices") {
                Some(Value::Array(c)) if !c.is_empty() => c,
                _ => return fail(format!("The parameter “{key}” needs a list of choices.")),
            };
            if choices.len() > MAX_CHOICES {
                return fail(format!("The parameter “{key}” can have at most 32 choices."));
            }
            let mut out: Vec<Choice> = vec![];
            for c in choices {
                if !matches!(c, Value::Object(_)) || c.get("value").is_none() {
                    return fail(format!("Every choice of the parameter “{key}” needs a value."));
                }
                let Some(value) = choice_value(c.get("value")) else {
                    return fail(format!(
                        "A choice of the parameter “{key}” has a value that is neither a number nor a word of lowercase letters, digits and underscores."
                    ));
                };
                if out.iter().any(|x| x.value == value) {
                    return fail(format!("Two choices of the parameter “{key}” have the same value."));
                }
                let text = match c.get("label") {
                    None => String::new(),
                    Some(Value::Str(s)) => s.clone(),
                    Some(_) => return fail(format!("The label of a choice of the parameter “{key}” must be a text.")),
                };
                let label = Some(clean_text(&text, MAX_LABEL)).filter(|s| !s.is_empty()).unwrap_or_else(|| value_text(&value));
                out.push(Choice { value, label });
            }
            let default = match p.get("default") {
                None => Some(out[0].value.clone()),
                v => choice_value(v),
            };
            match default {
                Some(d) if out.iter().any(|x| x.value == d) => Ok(Param { key, label, kind: Kind::Choice { choices: out, default: d } }),
                _ => fail(format!("The default of the parameter “{key}” must be one of its choices.")),
            }
        }
        _ => fail(format!("The parameter “{key}” must be of the kind “number” or “choice”.")),
    }
}

// ----------------------------------------------------------------- template ---
/// One value of a template.
#[derive(Clone, Debug, PartialEq)]
pub enum TVal {
    /// a placeholder: the parameter's key, and whether it is written in dB
    Param(String, bool),
    Num(f64, bool),
    Word(String),
}

impl TVal {
    pub fn to_json(&self) -> Value {
        match self {
            TVal::Param(k, db) => Value::Array(vec!["param".into(), k.as_str().into(), (*db).into()]),
            TVal::Num(f, db) => Value::Array(vec!["num".into(), Value::Float(*f), (*db).into()]),
            TVal::Word(w) => Value::Array(vec!["word".into(), w.as_str().into()]),
        }
    }
}

/// One side of `pan`: "=" or "<", and its terms (sign, gain, input channel).
#[derive(Clone, Debug, PartialEq)]
pub struct PanOut {
    pub op: String,
    pub terms: Vec<(i64, TVal, usize)>,
}

/// One filter of a parsed template.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    Plain { name: String, options: Vec<(String, TVal)> },
    Pan { outputs: Vec<PanOut> },
}

impl Filter {
    pub fn name(&self) -> &str {
        match self {
            Filter::Plain { name, .. } => name,
            Filter::Pan { .. } => "pan",
        }
    }

    fn values(&self) -> Vec<&TVal> {
        match self {
            Filter::Plain { options, .. } => options.iter().map(|(_, v)| v).collect(),
            Filter::Pan { outputs } => outputs.iter().flat_map(|o| o.terms.iter().map(|t| &t.1)).collect(),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Filter::Plain { name, options } => Obj::new()
                .put("name", name.as_str())
                .put(
                    "options",
                    Value::Array(options.iter().map(|(k, v)| Value::Array(vec![k.as_str().into(), v.to_json()])).collect()),
                )
                .build(),
            Filter::Pan { outputs } => Obj::new()
                .put("name", "pan")
                .put(
                    "outputs",
                    Value::Array(
                        outputs
                            .iter()
                            .map(|o| {
                                Obj::new()
                                    .put("op", o.op.as_str())
                                    .put(
                                        "terms",
                                        Value::Array(
                                            o.terms
                                                .iter()
                                                .map(|(s, g, c)| Value::Array(vec![Value::Int(*s), g.to_json(), Value::Int(*c as i64)]))
                                                .collect(),
                                        ),
                                    )
                                    .build()
                            })
                            .collect(),
                    ),
                )
                .build(),
        }
    }
}

fn parse_value(text: &str, what: &str) -> Result<TVal> {
    let db = text.ends_with("dB");
    let core = if db { &text[..text.len() - 2] } else { text };
    if core.len() >= 2 && core.starts_with('{') && core.ends_with('}') && key_ok(&core[1..core.len() - 1]) {
        return Ok(TVal::Param(core[1..core.len() - 1].to_string(), db));
    }
    if text.contains('{') || text.contains('}') {
        return fail(BAD_PLACEHOLDER);
    }
    if number_ok(core) {
        return Ok(TVal::Num(core.parse().unwrap_or(0.0), db));
    }
    if !db && word_ok(core) {
        return Ok(TVal::Word(core.to_string()));
    }
    fail(format!("{what} has the value “{}”, which is neither a number, a word nor a placeholder.", shown(text)))
}

fn words_list(spec: &Spec) -> String {
    spec.words().join(", ")
}

fn check_value(value: &TVal, spec: &Spec, params: &[Param], what: &str) -> Result<()> {
    let kind = spec.kind();
    match value {
        TVal::Word(w) => {
            if kind != "word" {
                return fail(format!("{what} takes a number, not “{w}”."));
            }
            if !spec.words().contains(&w.as_str()) {
                return fail(format!("{what} cannot be “{w}”: it is one of {}.", words_list(spec)));
            }
            Ok(())
        }
        TVal::Num(v, db) => {
            if *db && kind != "gain" {
                return fail(format!("{what} is not a level, so its value cannot be written in dB."));
            }
            if kind == "word" {
                return fail(format!("{what} takes one of {}, not a number.", words_list(spec)));
            }
            check_number(*v, *db, spec, what, &format!("the value {}{}", fmt(*v), if *db { "dB" } else { "" }))
        }
        TVal::Param(key, db) => {
            if *db && kind != "gain" {
                return fail(format!("{what} is not a level, so its value cannot be written in dB."));
            }
            let Some(p) = params.iter().find(|p| p.key == *key) else {
                return fail(format!(
                    "The filter uses the placeholder {{{key}}}, but the component has no parameter of that key."
                ));
            };
            let name = format!("the parameter “{}”", p.key);
            match &p.kind {
                Kind::Choice { choices, .. } => {
                    for c in choices {
                        match &c.value {
                            Val::Word(w) => {
                                if kind == "word" {
                                    if !spec.words().contains(&w.as_str()) {
                                        return fail(format!(
                                            "{what} cannot be “{w}”, a choice of {name}: it is one of {}.",
                                            words_list(spec)
                                        ));
                                    }
                                } else {
                                    return fail(format!("{what} takes a number, not “{w}”, a choice of {name}."));
                                }
                            }
                            Val::Num(v) => {
                                if kind == "word" {
                                    return fail(format!(
                                        "{what} cannot be “{}”, a choice of {name}: it is one of {}.",
                                        fmt(*v),
                                        words_list(spec)
                                    ));
                                }
                                check_number(*v, *db, spec, what, &format!("the choice {} of {name}", fmt(*v)))?;
                            }
                        }
                    }
                    Ok(())
                }
                Kind::Number { min, max, step, default, .. } => {
                    if kind == "word" {
                        return fail(format!("{what} takes one of {}, so {name} must be a choice.", words_list(spec)));
                    }
                    check_number(*min, *db, spec, what, &format!("the smallest value of {name}"))?;
                    check_number(*max, *db, spec, what, &format!("the largest value of {name}"))?;
                    if kind == "int" && !(whole(*default) && whole(*step) && *step >= 1.0) {
                        return fail(format!(
                            "{what} takes whole numbers, so the default and the step of {name} must be whole numbers (the step at least 1)."
                        ));
                    }
                    Ok(())
                }
            }
        }
    }
}

fn check_number(v: f64, db: bool, spec: &Spec, what: &str, whose: &str) -> Result<()> {
    let (lo, hi) = spec.range();
    if spec.kind() == "int" && !whole(v) {
        return fail(format!("{what} takes whole numbers, but {whose} is not one."));
    }
    if !within(linear(v, db), lo, hi) {
        if db {
            return fail(format!(
                "{what} takes a level from {} to {} (as a factor; +12 dB is {}), but {whose} is outside it.",
                fmt(lo),
                fmt(hi),
                fmt(GAIN_MAX)
            ));
        }
        return fail(format!("{what} takes values from {} to {}, but {whose} is outside it.", fmt(lo), fmt(hi)));
    }
    Ok(())
}

/// `re.split(r"([+-])", s)`: the pieces and the separators between them.
fn split_signs(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in s.chars() {
        if c == '+' || c == '-' {
            out.push(c.to_string());
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

const PAN_GAIN: Spec = Spec::Num(0.0, PAN_GAIN_MAX);

/// `pan`'s arguments, checked: "stereo|c0=…|c1=…".
pub fn parse_pan(args: &str, params: &[Param]) -> Result<Filter> {
    let parts: Vec<&str> = args.split('|').collect();
    if parts.len() != 3 || parts[0] != "stereo" {
        return fail(BAD_PAN);
    }
    let mut outputs = vec![];
    for (i, part) in parts[1..].iter().enumerate() {
        let b = part.as_bytes();
        let ok = b.len() >= 4 && b[0] == b'c' && (b[1] == b'0' || b[1] == b'1') && (b[2] == b'=' || b[2] == b'<');
        if !ok || (b[1] - b'0') as usize != i {
            return fail(BAD_PAN);
        }
        let op = (b[2] as char).to_string();
        let rest = &part[3..];
        let tokens = split_signs(rest);
        let mut terms = vec![];
        let mut seen: Vec<String> = vec![];
        let mut j = 0;
        while j < tokens.len() {
            let piece = &tokens[j];
            let sign = if j > 0 && tokens[j - 1] == "-" { -1 } else { 1 };
            let (gain_text, star, ch) = match piece.rfind('*') {
                Some(k) => (&piece[..k], true, &piece[k + 1..]),
                None => ("", false, piece.as_str()),
            };
            let is_ch = ch == "c0" || ch == "c1";
            if !is_ch || seen.iter().any(|s| s == ch) || (star && gain_text.is_empty()) {
                if piece.contains('{') && !(star && is_ch) {
                    return fail(BAD_PLACEHOLDER);
                }
                return fail(BAD_PAN);
            }
            seen.push(ch.to_string());
            let mut gain = TVal::Num(1.0, false);
            if star {
                gain = parse_value(gain_text, "A gain of the filter “pan”")?;
                if matches!(gain, TVal::Word(_)) || matches!(gain, TVal::Num(_, true) | TVal::Param(_, true)) {
                    return fail(BAD_PAN);
                }
                check_value(&gain, &PAN_GAIN, params, "A gain of the filter “pan”")?;
            }
            terms.push((sign, gain, if ch == "c1" { 1 } else { 0 }));
            j += 2;
        }
        outputs.push(PanOut { op, terms });
    }
    Ok(Filter::Pan { outputs })
}

fn char_shown(ch: char) -> String {
    if ch == ' ' {
        "a space".into()
    } else if ch == '\r' || ch == '\n' {
        "a line break".into()
    } else if is_printable(ch) {
        format!("“{ch}”")
    } else {
        "a control character".into()
    }
}

/// Python's `str.isprintable()` for one character (close enough for the messages: control
/// and format characters and separators other than the space are not printable).
fn is_printable(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    if c.is_control() || c.is_whitespace() {
        return false;
    }
    !matches!(c as u32, 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0xE000..=0xF8FF)
}

/// The filter template of a component as filters, options and values, checked against
/// `allowed_filters()` and the component's parameters.
pub fn parse_template(text: Option<&Value>, params: &[Param]) -> Result<Vec<Filter>> {
    let text = match text {
        Some(Value::Str(s)) if !strip(s).is_empty() => s.as_str(),
        _ => return fail(NO_FILTER),
    };
    if text.chars().count() > MAX_FILTER_CHARS {
        return fail(FILTER_TOO_LONG);
    }
    for ch in text.chars() {
        if !TEMPLATE_CHARS.contains(ch) {
            return fail(format!(
                "The filter may only contain lowercase letters, digits and the characters _ . - + * | < = : , {{ }} and dB after a level; it contains {}.",
                char_shown(ch)
            ));
        }
    }
    let pieces: Vec<&str> = text.split(',').collect();
    if pieces.len() > MAX_FILTERS {
        return fail(TOO_MANY_FILTERS);
    }
    let mut plan = vec![];
    for piece in pieces {
        if piece.is_empty() {
            return fail(EMPTY_FILTER);
        }
        let (name, eq, args) = match piece.split_once('=') {
            Some((n, a)) => (n, true, a),
            None => (piece, false, ""),
        };
        if !name_ok(name) {
            if name.contains('{') || name.contains('}') {
                return fail(BAD_PLACEHOLDER);
            }
            return fail(format!("“{}” is not the name of a filter.", shown(name)));
        }
        let Some(spec) = allowed(name) else {
            return fail(format!(
                "The FFmpeg filter “{}” cannot be used in a component: components may only use the sample-processing filters that docs/components.md lists.",
                shown(name)
            ));
        };
        if name == "pan" {
            plan.push(parse_pan(args, params)?);
            continue;
        }
        if eq && args.is_empty() {
            return fail(format!("The filter “{name}” has an “=” but no options after it."));
        }
        let mut options: Vec<(String, TVal)> = vec![];
        if !args.is_empty() {
            for opt in args.split(':') {
                let (key, eq2, value) = match opt.split_once('=') {
                    Some((k, v)) => (k, true, v),
                    None => (opt, false, ""),
                };
                if !eq2 || key.is_empty() || value.is_empty() {
                    if opt.contains('{') && !eq2 {
                        return fail(BAD_PLACEHOLDER);
                    }
                    return fail(format!(
                        "The options of the filter “{name}” must be written as name=value with colons between them."
                    ));
                }
                let Some(ospec) = spec.option(key) else {
                    if key.contains('{') || key.contains('}') {
                        return fail(BAD_PLACEHOLDER);
                    }
                    return fail(format!("The filter “{name}” has no option “{}” that a component may use.", shown(key)));
                };
                if options.iter().any(|(k, _)| k == key) {
                    return fail(format!("The filter “{name}” sets its option “{key}” twice."));
                }
                let what = format!("The option “{key}” of the filter “{name}”");
                let parsed = parse_value(value, &what)?;
                check_value(&parsed, &ospec, params, &what)?;
                options.push((key.to_string(), parsed));
            }
        }
        plan.push(Filter::Plain { name: name.to_string(), options });
    }
    for p in params {
        let used = plan.iter().any(|f| f.values().iter().any(|v| matches!(v, TVal::Param(k, _) if *k == p.key)));
        if !used {
            return fail(format!("The parameter “{}” is not used by the filter.", p.key));
        }
    }
    Ok(plan)
}

// --------------------------------------------------------------- components ---
/// A checked component.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub params: Vec<Param>,
    pub filter: String,
    pub plan: Vec<Filter>,
    pub builtin: bool,
    /// the file it was read from (third-party components)
    pub file: Option<String>,
}

impl Component {
    /// The names of the FFmpeg filters it runs, in order, each once.
    pub fn filters(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for f in &self.plan {
            if !out.iter().any(|n| n == f.name()) {
                out.push(f.name().to_string());
            }
        }
        out
    }

    pub fn param(&self, key: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.key == key)
    }

    /// As the Python vectors hold a checked component.
    pub fn public_json(&self) -> Value {
        Obj::new()
            .put("id", self.id.as_str())
            .put("name", self.name.as_str())
            .put("author", self.author.as_str())
            .put("description", self.description.as_str())
            .put("homepage", self.homepage.as_str())
            .put("params", Value::Array(self.params.iter().map(Param::to_json).collect()))
            .put("filter", self.filter.as_str())
            .put("plan", Value::Array(self.plan.iter().map(Filter::to_json).collect()))
            .put("builtin", self.builtin)
            .build()
    }

    /// The component as a file holds it (before checking).
    pub fn data_json(&self) -> Value {
        Obj::new()
            .put("format", COMPONENT_FORMAT)
            .put("version", Value::Int(COMPONENT_VERSION))
            .put("type", COMPONENT_TYPE)
            .put("id", self.id.as_str())
            .put("name", self.name.as_str())
            .put("author", self.author.as_str())
            .put("description", self.description.as_str())
            .put("homepage", self.homepage.as_str())
            .put("params", Value::Array(self.params.iter().map(Param::to_json).collect()))
            .put("filter", self.filter.as_str())
            .build()
    }
}

/// The names of the FFmpeg filters a component runs (Python `filters_of`).
pub fn filters_of(c: &Component) -> Vec<String> {
    c.filters()
}

fn text_field(data: &Value, key: &str, limit: usize) -> Result<String> {
    match data.get(key) {
        None => Ok(String::new()),
        Some(Value::Str(s)) => Ok(clean_text(s, limit)),
        Some(_) => fail(format!("The {key} of a component must be a text.")),
    }
}

/// The component as it is kept, or why it cannot be used, in a full sentence.
pub fn check_component(data: &Value, builtin: bool) -> Result<Component> {
    if !matches!(data, Value::Object(_)) || str_of(data.get("format")) != Some(COMPONENT_FORMAT) {
        return fail(NOT_A_COMPONENT);
    }
    let version = match data.get("version") {
        Some(Value::Int(v)) if *v >= 1 => *v,
        _ => return fail(UNKNOWN_VERSION),
    };
    if version > COMPONENT_VERSION {
        return fail(NEWER_VERSION);
    }
    if let Some(t) = data.get("type") {
        if str_of(Some(t)) != Some(COMPONENT_TYPE) {
            return fail(BAD_TYPE);
        }
    }
    let id = match str_of(data.get("id")) {
        Some(s) if s.chars().count() <= MAX_ID && id_ok(s) => s.to_string(),
        _ => return fail(BAD_ID),
    };
    if id.starts_with(BUILTIN_PREFIX) != builtin {
        return fail(RESERVED_ID);
    }
    let name = str_of(data.get("name")).map(|s| clean_text(s, MAX_NAME)).unwrap_or_default();
    if name.is_empty() {
        return fail(NO_NAME);
    }
    let author = text_field(data, "author", MAX_AUTHOR)?;
    let description = text_field(data, "description", MAX_DESCRIPTION)?;
    let homepage = text_field(data, "homepage", MAX_HOMEPAGE)?;
    if !homepage.is_empty()
        && !((homepage.starts_with("https://") || homepage.starts_with("http://"))
            && !homepage.contains(' ')
            && homepage.chars().count() > "https://".len())
    {
        return fail(BAD_HOMEPAGE);
    }
    let given = match data.get("params") {
        None => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return fail(PARAMS_NOT_A_LIST),
    };
    if given.len() > MAX_PARAMS {
        return fail(TOO_MANY_PARAMS);
    }
    let mut params: Vec<Param> = vec![];
    for (i, p) in given.iter().enumerate() {
        let keys: Vec<String> = params.iter().map(|x| x.key.clone()).collect();
        params.push(check_param(p, i + 1, &keys)?);
    }
    let plan = parse_template(data.get("filter"), &params)?;
    let filter = str_of(data.get("filter")).unwrap_or_default().to_string();
    Ok(Component { id, name, author, description, homepage, params, filter, plan, builtin, file: None })
}

fn n(key: &str, label: &str, lo: f64, hi: f64, step: f64, default: f64, unit: &str) -> Value {
    Obj::new()
        .put("key", key)
        .put("label", label)
        .put("kind", "number")
        .put("min", lo)
        .put("max", hi)
        .put("step", step)
        .put("default", default)
        .put("unit", unit)
        .build()
}

fn builtin_component(cid: &str, name: &str, description: &str, filter: &str, params: Vec<Value>) -> Component {
    let data = Obj::new()
        .put("format", COMPONENT_FORMAT)
        .put("version", Value::Int(1))
        .put("type", "dsp")
        .put("id", format!("{BUILTIN_PREFIX}{cid}"))
        .put("name", name)
        .put("author", "Universal Music Player")
        .put("description", description)
        .put("params", Value::Array(params))
        .put("filter", filter)
        .build();
    check_component(&data, true).expect("a built-in component")
}

/// The components that come with the app (Python `BUILTIN`).
pub fn builtin() -> &'static [Component] {
    static B: OnceLock<Vec<Component>> = OnceLock::new();
    B.get_or_init(|| {
        let choice = |key: &str, label: &str, default: i64, choices: &[(i64, &str)]| -> Value {
            Obj::new()
                .put("key", key)
                .put("label", label)
                .put("kind", "choice")
                .put("default", Value::Int(default))
                .put(
                    "choices",
                    Value::Array(choices.iter().map(|(v, l)| Obj::new().put("value", Value::Int(*v)).put("label", *l).build()).collect()),
                )
                .build()
        };
        vec![
            builtin_component(
                "crossfeed",
                "Crossfeed for headphones",
                "Lets a little of each channel into the other one, as speakers do, so headphones tire the ears less.",
                "crossfeed=strength={strength}:range={range}:level_in=0.9:level_out=1",
                vec![n("strength", "Strength", 0.0, 1.0, 0.05, 0.3, ""), n("range", "Width of the stage", 0.0, 1.0, 0.05, 0.5, "")],
            ),
            builtin_component(
                "width",
                "Stereo width",
                "Makes the stereo image wider or narrower (1: unchanged, 0: mono).",
                "extrastereo=m={width}:c=0",
                vec![n("width", "Width", 0.0, 3.0, 0.05, 1.5, "×")],
            ),
            builtin_component(
                "bass",
                "Bass boost",
                "Raises the low frequencies.",
                "bass=g={gain}:f={freq}:w=0.5",
                vec![n("gain", "Boost", 0.0, 12.0, 0.5, 4.0, "dB"), n("freq", "Up to", 40.0, 250.0, 5.0, 100.0, "Hz")],
            ),
            builtin_component(
                "treble",
                "Treble",
                "Raises or lowers the high frequencies.",
                "treble=g={gain}:f={freq}:w=0.5",
                vec![n("gain", "Gain", -12.0, 12.0, 0.5, 3.0, "dB"), n("freq", "From", 2000.0, 10000.0, 100.0, 5000.0, "Hz")],
            ),
            builtin_component(
                "compressor",
                "Compressor",
                "Makes loud passages quieter, so the difference between quiet and loud is smaller.",
                "acompressor=threshold={threshold}dB:ratio={ratio}:attack={attack}:release={release}:makeup={makeup}dB",
                vec![
                    n("threshold", "Threshold", -40.0, 0.0, 1.0, -18.0, "dB"),
                    n("ratio", "Ratio", 1.0, 10.0, 0.5, 3.0, ":1"),
                    n("attack", "Attack", 1.0, 200.0, 1.0, 20.0, "ms"),
                    n("release", "Release", 20.0, 2000.0, 10.0, 250.0, "ms"),
                    n("makeup", "Make-up gain", 0.0, 12.0, 0.5, 0.0, "dB"),
                ],
            ),
            builtin_component(
                "limiter",
                "Limiter",
                "Keeps the peaks below a ceiling, so nothing clips.",
                "alimiter=level_in={gain}dB:limit={ceiling}dB:attack=5:release={release}",
                vec![
                    n("ceiling", "Ceiling", -12.0, 0.0, 0.5, -1.0, "dB"),
                    n("gain", "Input gain", 0.0, 12.0, 0.5, 0.0, "dB"),
                    n("release", "Release", 10.0, 1000.0, 10.0, 50.0, "ms"),
                ],
            ),
            builtin_component(
                "leveller",
                "Volume leveller",
                "Evens out the volume within a song and between songs, without squashing the peaks.",
                "dynaudnorm=framelen=500:gausssize={speed}:peak={peak}dB:maxgain={boost}dB",
                vec![
                    n("boost", "Largest boost", 0.0, 12.0, 0.5, 9.0, "dB"),
                    n("peak", "Target peak", -12.0, 0.0, 0.5, -1.0, "dB"),
                    choice("speed", "Response", 31, &[(11, "Fast"), (31, "Normal"), (101, "Slow")]),
                ],
            ),
            builtin_component(
                "mono",
                "Mono",
                "Plays both channels as one, the same on the left and on the right.",
                "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1",
                vec![],
            ),
            builtin_component(
                "swap",
                "Swap left and right",
                "Plays the left channel on the right and the right one on the left.",
                "pan=stereo|c0=c1|c1=c0",
                vec![],
            ),
            builtin_component(
                "balance",
                "Balance",
                "Moves the sound to the left or to the right.",
                "stereotools=balance_out={balance}",
                vec![n("balance", "Balance", -1.0, 1.0, 0.05, 0.0, "")],
            ),
            builtin_component(
                "subsonic",
                "Subsonic filter",
                "Removes rumble below the audible bass, which only moves the speakers.",
                "highpass=f={freq}:p=2:w=0.707",
                vec![n("freq", "Below", 10.0, 80.0, 1.0, 20.0, "Hz")],
            ),
            builtin_component(
                "echo",
                "Echo",
                "Repeats the sound once after a short delay, as a large room does. The echo of a song's last note is heard before the next song.",
                "aecho=in_gain=1:out_gain=1:delays={delay}:decays={level}",
                vec![n("delay", "Delay", 20.0, 1000.0, 10.0, 300.0, "ms"), n("level", "Echo level", 0.05, 0.7, 0.05, 0.3, "")],
            ),
            builtin_component(
                "gain",
                "Gain",
                "Makes everything louder or quieter, for example to leave room for a boost.",
                "volume=volume={gain}dB",
                vec![n("gain", "Gain", -24.0, 12.0, 0.5, 0.0, "dB")],
            ),
        ]
    })
}

pub fn component<'a>(components: &'a [Component], id: &str) -> Option<&'a Component> {
    components.iter().find(|c| c.id == id)
}

pub type Params = Vec<(String, Val)>;

pub fn default_params(c: &Component) -> Params {
    c.params.iter().map(|p| (p.key.clone(), p.default())).collect()
}

/// A value for the parameter `p`: within its range, on its step, six decimals, or one of its choices.
pub fn clean_value(p: &Param, value: Option<&Val>) -> Val {
    match &p.kind {
        Kind::Choice { choices, default } => match value {
            Some(v) if choices.iter().any(|c| c.value == *v) => v.clone(),
            _ => default.clone(),
        },
        Kind::Number { min, max, step, default, .. } => {
            let Some(Val::Num(v)) = value else { return Val::Num(*default) };
            if !v.is_finite() || v.abs() > MAX_NUMBER {
                return Val::Num(*default);
            }
            let (lo, hi) = (*min, *max);
            let mut v = v.max(lo).min(hi);
            if *step > 0.0 {
                v = (lo + ((v - lo) / step + 0.5).floor() * step).max(lo).min(hi);
            }
            Val::Num(q6(v))
        }
    }
}

/// Every parameter of `c` with a valid value (missing or wrong ones: the default).
pub fn clean_params(c: &Component, given: &[(String, Val)]) -> Params {
    c.params
        .iter()
        .map(|p| {
            let v = given.iter().rev().find(|(k, _)| *k == p.key).map(|(_, v)| v);
            (p.key.clone(), clean_value(p, v.or(Some(&p.default()))))
        })
        .collect()
}

/// `clean_params()` of raw JSON (anything that is not an object gives the defaults).
pub fn clean_params_json(c: &Component, given: Option<&Value>) -> Params {
    let items: &[(String, Value)] = match given {
        Some(Value::Object(items)) => items,
        _ => &[],
    };
    c.params
        .iter()
        .map(|p| {
            // a missing key: the default, on the step; a value that is no number or word: the default as it is
            let v = match items.iter().rev().find(|(k, _)| *k == p.key) {
                None => clean_value(p, Some(&p.default())),
                Some((_, v)) => clean_value(p, choice_value(Some(v)).as_ref()),
            };
            (p.key.clone(), v)
        })
        .collect()
}

pub fn params_json(params: &[(String, Val)]) -> Value {
    Value::Object(params.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
}

/// One entry of the chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub on: bool,
    pub params: Params,
}

impl Entry {
    pub fn to_json(&self) -> Value {
        Obj::new().put("id", self.id.as_str()).put("on", self.on).put("params", params_json(&self.params)).build()
    }
}

pub fn new_entry(c: &Component) -> Entry {
    Entry { id: c.id.clone(), on: true, params: default_params(c) }
}

fn entry_on(e: &Value) -> bool {
    !matches!(e.get("on"), Some(Value::Bool(false)))
}

/// The chain with only the components that exist, their parameters checked and clamped,
/// and at most MAX_CHAIN entries (Python `clean_chain`, on raw JSON).
pub fn clean_chain_json(chain: &Value, components: &[Component]) -> Vec<Entry> {
    let mut out = vec![];
    if let Value::Array(items) = chain {
        for e in items {
            if out.len() >= MAX_CHAIN {
                break;
            }
            let Some(id) = str_of(e.get("id")) else { continue };
            if !matches!(e, Value::Object(_)) {
                continue;
            }
            let Some(c) = component(components, id) else { continue };
            out.push(Entry { id: c.id.clone(), on: entry_on(e), params: clean_params_json(c, e.get("params")) });
        }
    }
    out
}

/// `clean_chain_json()` of entries the app holds.
pub fn clean_chain(chain: &[Entry], components: &[Component]) -> Vec<Entry> {
    clean_chain_json(&Value::Array(chain.iter().map(Entry::to_json).collect()), components)
}

// ------------------------------------------------------------- player state ---
/// A named chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub chain: Vec<Entry>,
}

/// The `dsp` value of player.json.
#[derive(Clone, Debug, PartialEq)]
pub struct DspState {
    pub on: bool,
    pub chain: Vec<Entry>,
    pub presets: Vec<Preset>,
    /// the VST plugins (11c, `clean_vst()`)
    pub vst: Vec<VstEntry>,
}

impl Default for DspState {
    fn default() -> Self {
        DspState { on: false, chain: vec![], presets: vec![], vst: vec![] }
    }
}

/// One VST plugin of `dsp.vst` (11c): its file (as it was given), whether it is on, its
/// parameter values (0..1), its own chunk as base64 text, its name and vendor, and the size
/// and modification time (ns) of its program when it was checked (`[]`: not known).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VstEntry {
    pub path: String,
    pub on: bool,
    pub params: Vec<f64>,
    pub chunk: Option<String>,
    pub name: String,
    pub vendor: String,
    pub stamp: Vec<i64>,
}

impl VstEntry {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("path", self.path.as_str())
            .put("on", self.on)
            .put("params", Value::Array(self.params.iter().map(|v| Value::Float(*v)).collect()))
            .put("chunk", match &self.chunk {
                Some(c) => Value::Str(c.clone()),
                None => Value::Null,
            })
            .put("name", self.name.as_str())
            .put("vendor", self.vendor.as_str())
            .put("stamp", Value::Array(self.stamp.iter().map(|v| Value::Int(*v)).collect()))
            .build()
    }
}

fn base64_ok(s: &str) -> bool {
    let body = s.trim_end_matches('=');
    s.len() - body.len() <= 2 && body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// `dsp.vst` as it is kept (Python `clean_vst()`): at most MAX_VST plugins; an entry without
/// a path is dropped; on unless it says false; the parameter values clamped to 0..1 (anything
/// else 0); the chunk as base64 text or None; the name and vendor cleaned; the stamp two
/// whole numbers of at least 0, else empty; other keys dropped.
pub fn clean_vst(data: Option<&Value>) -> Vec<VstEntry> {
    let mut out = vec![];
    let Some(Value::Array(items)) = data else { return out };
    for e in items {
        if out.len() >= MAX_VST {
            break;
        }
        if !matches!(e, Value::Object(_)) {
            continue;
        }
        let path = match e.get("path") {
            Some(Value::Str(p)) if !strip(p).is_empty() && p.chars().count() <= MAX_VST_PATH && !p.contains('\0') => p.clone(),
            _ => continue,
        };
        let mut params = vec![];
        if let Some(Value::Array(values)) = e.get("params") {
            for v in values {
                if params.len() >= MAX_VST_PARAMS {
                    break;
                }
                params.push(number(Some(v)).map(|f| f.clamp(0.0, 1.0)).unwrap_or(0.0));
            }
        }
        let chunk = match e.get("chunk") {
            Some(Value::Str(c)) if !c.is_empty() && c.chars().count() <= MAX_VST_CHUNK && c.len() % 4 == 0 && base64_ok(c) => Some(c.clone()),
            _ => None,
        };
        let stamp = match e.get("stamp") {
            Some(Value::Array(st)) if st.len() == 2 && st.iter().all(|x| matches!(x, Value::Int(i) if *i >= 0)) => {
                st.iter().filter_map(|x| x.as_i64()).collect()
            }
            _ => vec![],
        };
        let text = |key: &str| match e.get(key) {
            Some(Value::Str(t)) => clean_text(t, MAX_VST_NAME),
            _ => String::new(),
        };
        out.push(VstEntry { path, on: !matches!(e.get("on"), Some(Value::Bool(false))), params, chunk, name: text("name"), vendor: text("vendor"), stamp });
    }
    out
}

impl DspState {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("on", self.on)
            .put("chain", Value::Array(self.chain.iter().map(Entry::to_json).collect()))
            .put(
                "presets",
                Value::Array(
                    self.presets
                        .iter()
                        .map(|p| {
                            Obj::new().put("name", p.name.as_str()).put("chain", Value::Array(p.chain.iter().map(Entry::to_json).collect())).build()
                        })
                        .collect(),
                ),
            )
            .put("vst", Value::Array(self.vst.iter().map(VstEntry::to_json).collect()))
            .build()
    }

    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }
}

/// A chain as player.json and chain files may hold it, without knowing the components.
pub fn loose_chain(chain: Option<&Value>) -> Vec<Entry> {
    let mut out = vec![];
    let Some(Value::Array(items)) = chain else { return out };
    for e in items {
        if out.len() >= MAX_CHAIN {
            break;
        }
        if !matches!(e, Value::Object(_)) {
            continue;
        }
        let id = match str_of(e.get("id")) {
            Some(s) if s.chars().count() <= MAX_ID && id_ok(s) => s.to_string(),
            _ => continue,
        };
        let mut params: Params = vec![];
        if let Some(Value::Object(given)) = e.get("params") {
            // the keys in order (Python's sorted(); a key given twice keeps its last value)
            let mut keys: Vec<&String> = given.iter().map(|(k, _)| k).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                if params.len() >= MAX_PARAMS {
                    break;
                }
                let v = given.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v);
                let Some(v) = choice_value(v) else { continue };
                if key_ok(key) {
                    let v = match v {
                        Val::Num(f) => Val::Num(q6(f)),
                        w => w,
                    };
                    params.push((key.clone(), v));
                }
            }
        }
        out.push(Entry { id, on: entry_on(e), params });
    }
    out
}

pub fn clean_preset_name(name: Option<&Value>) -> String {
    clean_text(str_of(name).unwrap_or(""), MAX_PRESET_NAME)
}

/// The `dsp` value of player.json as it is kept.
pub fn clean_state(data: Option<&Value>) -> DspState {
    let mut st = DspState::default();
    let Some(data @ Value::Object(_)) = data else { return st };
    st.on = matches!(data.get("on"), Some(Value::Bool(true)));
    st.chain = loose_chain(data.get("chain"));
    let mut seen: Vec<String> = vec![];
    if let Some(Value::Array(presets)) = data.get("presets") {
        for p in presets {
            if st.presets.len() >= MAX_PRESETS || !matches!(p, Value::Object(_)) {
                continue;
            }
            let name = clean_preset_name(p.get("name"));
            if name.is_empty() || seen.contains(&casefold(&name)) {
                continue;
            }
            seen.push(casefold(&name));
            st.presets.push(Preset { name, chain: loose_chain(p.get("chain")) });
        }
    }
    st.vst = clean_vst(data.get("vst"));
    st
}

/// The cleaned name for a new or renamed chain preset.
pub fn check_preset_name(state: &DspState, name: &str, renaming: &str) -> Result<String> {
    let clean = clean_text(name, MAX_PRESET_NAME);
    if clean.is_empty() {
        return fail(NO_PRESET_NAME);
    }
    let key = casefold(&clean);
    if state.presets.iter().any(|p| casefold(&p.name) == key && p.name != renaming) {
        return fail(format!("You already have a chain called “{clean}”."));
    }
    Ok(clean)
}

fn reloose(chain: &[Entry]) -> Vec<Entry> {
    loose_chain(Some(&Value::Array(chain.iter().map(Entry::to_json).collect())))
}

/// Keep `chain` under `name`; with `replace`, a preset of that name is updated.
pub fn save_preset(state: &mut DspState, name: &str, chain: &[Entry], replace: bool) -> Result<String> {
    let clean = clean_text(name, MAX_PRESET_NAME);
    if replace {
        if let Some(old) = state.presets.iter_mut().find(|p| p.name == clean) {
            old.chain = reloose(chain);
            return Ok(clean);
        }
    }
    let clean = check_preset_name(state, name, "")?;
    if state.presets.len() >= MAX_PRESETS {
        return fail(TOO_MANY_PRESETS);
    }
    state.presets.push(Preset { name: clean.clone(), chain: reloose(chain) });
    Ok(clean)
}

pub fn delete_preset(state: &mut DspState, name: &str) {
    state.presets.retain(|p| p.name != name);
}

/// `name`, or "name 2", "name 3"… when it is taken (in any case).
pub fn unique_name(name: &str, taken: &[String], limit: usize) -> String {
    let keys: Vec<String> = taken.iter().map(|t| casefold(t)).collect();
    let mut out = name.to_string();
    let mut n = 2;
    while keys.contains(&casefold(&out)) {
        let suffix = format!(" {n}");
        let head: String = name.chars().take(limit.saturating_sub(suffix.chars().count())).collect();
        out = clean_text(&(rstrip(&head).to_string() + &suffix), limit);
        n += 1;
    }
    out
}

/// `cid`, or "cid-2", "cid-3"… when another component has it.
pub fn unique_id(cid: &str, taken: &[String]) -> String {
    let mut out = cid.to_string();
    let mut n = 2;
    while taken.contains(&out) {
        let suffix = format!("-{n}");
        let head: String = cid.chars().take(MAX_ID - suffix.len()).collect();
        out = head.trim_end_matches(['.', '_', '-']).to_string() + &suffix;
        n += 1;
    }
    out
}

// ------------------------------------------------------------------- render ---
fn rendered(value: &TVal, spec: &Spec, params: &[(String, Val)], rate: f64) -> String {
    let (v, db) = match value {
        TVal::Word(w) => return w.clone(),
        TVal::Num(f, db) => (Val::Num(*f), *db),
        TVal::Param(k, db) => (params.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or(Val::Num(0.0)), *db),
    };
    let mut v = match v {
        Val::Word(w) => return w,
        Val::Num(f) => f,
    };
    match spec {
        Spec::Int(..) => v = (v + 0.5).floor(),
        Spec::Freq(..) if rate > 0.0 => v = v.min(q6(NYQUIST_PART * rate)),
        _ => {}
    }
    fmt(v) + if db { "dB" } else { "" }
}

/// The FFmpeg filter text of one component with these parameter values.
pub fn render(c: &Component, params: &[(String, Val)], rate: f64) -> String {
    let values = clean_params(c, params);
    let mut out: Vec<String> = vec![];
    for f in &c.plan {
        match f {
            Filter::Pan { outputs } => {
                let mut sides = vec![];
                for (i, o) in outputs.iter().enumerate() {
                    let mut text = String::new();
                    for (k, (sign, gain, ch)) in o.terms.iter().enumerate() {
                        let g = rendered(gain, &PAN_GAIN, &values, rate);
                        text += if *sign < 0 {
                            "-"
                        } else if k > 0 {
                            "+"
                        } else {
                            ""
                        };
                        if g != "1" {
                            text += &g;
                            text += "*";
                        }
                        text += &format!("c{ch}");
                    }
                    sides.push(format!("c{i}{}{text}", o.op));
                }
                out.push(format!("pan=stereo|{}", sides.join("|")));
            }
            Filter::Plain { name, options } => {
                let spec = allowed(name).expect("an allowed filter");
                let mut opts: Vec<String> = options
                    .iter()
                    .map(|(k, v)| format!("{k}={}", rendered(v, &spec.option(k).expect("an allowed option"), &values, rate)))
                    .collect();
                for (names, text) in &spec.ensure {
                    if !options.iter().any(|(k, _)| names.contains(&k.as_str())) {
                        opts.push(text.to_string());
                    }
                }
                opts.extend(spec.fixed.iter().map(|s| s.to_string()));
                out.push(if opts.is_empty() { name.clone() } else { format!("{name}={}", opts.join(":")) });
            }
        }
    }
    out.join(",")
}

/// Why this FFmpeg cannot run a component ("" when it can, or when `available` is not known).
pub fn unavailable(c: &Component, available: Option<&[String]>) -> String {
    let Some(have) = available else { return String::new() };
    match c.filters().into_iter().find(|n| !have.contains(n)) {
        Some(m) => format!("The FFmpeg in use has no filter “{m}”, which this component needs."),
        None => String::new(),
    }
}

/// The filter names in the output of `ffmpeg -filters` (sorted).
pub fn parse_filters(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in text.lines() {
        let s = line.trim_start_matches(|c: char| c.is_whitespace());
        let flags = s.chars().take_while(|c| c.is_ascii_uppercase() || *c == '.').count();
        if !(2..=3).contains(&flags) {
            continue;
        }
        let rest = &s[flags..];
        if !rest.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace());
        let name_len = rest.chars().take_while(|c| is_lower_digit(*c) || *c == '_').count();
        if name_len == 0 {
            continue;
        }
        let name = &rest[..name_len];
        let after = &rest[name_len..];
        if !after.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let token = after.trim_start_matches(|c: char| c.is_whitespace()).split(char::is_whitespace).next().unwrap_or("");
        let io = token.find("->").is_some_and(|i| i > 0 && token[i + 2..].chars().next().is_some())
            || token.match_indices("->").any(|(i, _)| i > 0 && i + 2 < token.len());
        if io {
            out.push(name.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The filters of the FFmpeg in use (`ffmpeg -filters`, asked once), or None when they
/// cannot be read (every component is then taken to work).  It takes a moment: the apps
/// ask in a thread.
pub fn ffmpeg_filters() -> Option<Vec<String>> {
    static AVAILABLE: OnceLock<Option<Vec<String>>> = OnceLock::new();
    AVAILABLE
        .get_or_init(|| {
            let out = crate::probe::command(crate::probe::tool("ffmpeg"))
                .args(["-hide_banner", "-filters"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .ok()?;
            let found = parse_filters(&String::from_utf8_lossy(&out.stdout));
            (!found.is_empty()).then_some(found)
        })
        .clone()
}

/// The (component, parameters) pairs of the chain that are on and that this FFmpeg can run.
pub fn active_entries(chain: &Value, components: &[Component], available: Option<&[String]>) -> Vec<(Component, Params)> {
    clean_chain_json(chain, components)
        .into_iter()
        .filter_map(|e| {
            let c = component(components, &e.id)?;
            (e.on && unavailable(c, available).is_empty()).then(|| (c.clone(), e.params))
        })
        .collect()
}

/// The FFmpeg audio filter text that runs the chain, or None when it does nothing.
pub fn ffmpeg_filter(chain: &Value, components: &[Component], rate: f64, available: Option<&[String]>) -> Option<String> {
    Active { entries: active_entries(chain, components, available) }.filter(rate)
}

/// The chain as an engine runs it.  Two are equal when they give the same text at every rate.
#[derive(Clone, Debug, Default)]
pub struct Active {
    pub entries: Vec<(Component, Params)>,
}

impl PartialEq for Active {
    fn eq(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self.entries.iter().zip(&other.entries).all(|(a, b)| a.0.id == b.0.id && a.0.filter == b.0.filter && a.1 == b.1)
    }
}

impl Active {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The filter text for a song decoded at `rate` (None: nothing to do).
    pub fn filter(&self, rate: f64) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let mut parts = vec![PREFIX.to_string()];
        parts.extend(self.entries.iter().map(|(c, p)| render(c, p, rate)));
        Some(parts.join(","))
    }
}

/// What the engine runs for this `dsp` state (raw JSON): None when the chain is off or does nothing.
pub fn active_json(state: &Value, components: &[Component], available: Option<&[String]>) -> Option<Active> {
    if !matches!(state.get("on"), Some(Value::Bool(true))) {
        return None;
    }
    let entries = active_entries(state.get("chain").unwrap_or(&Value::Null), components, available);
    (!entries.is_empty()).then_some(Active { entries })
}

/// What the engine runs for the state the app keeps.
pub fn active(state: &DspState, components: &[Component], available: Option<&[String]>) -> Option<Active> {
    active_json(&state.to_json(), components, available)
}

pub fn count_active(state: &DspState, components: &[Component], available: Option<&[String]>) -> usize {
    active(state, components, available).map(|a| a.len()).unwrap_or(0)
}

/// The Playback info's DSP row: "Off", or "3 active".
pub fn summary(state: &DspState, components: &[Component], available: Option<&[String]>) -> String {
    summary_of(count_active(state, components, available))
}

/// `summary()` for a number of active entries.
pub fn summary_of(n: usize) -> String {
    match n {
        0 => OFF.into(),
        n => format!("{n} active"),
    }
}

/// FFmpeg's arguments (after the program) for trying a filter text on a tenth of a second of silence.
pub fn probe_args(filter_text: &str, rate: u32) -> Vec<String> {
    [
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("anullsrc=r={rate}:cl=stereo"),
        "-t",
        "0.1",
        "-af",
        filter_text,
        "-f",
        "null",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The equalizer as FFmpeg filters (Python `eq.ffmpeg_filter()`): the Rust engine runs it
/// in FFmpeg, before the chain, while the chain is on.
pub fn eq_filter(state: &EqState, rate: f64) -> Option<String> {
    let coeffs = eq::stages(state, rate);
    let pre = eq::preamp_db(state, eq::RESPONSE_RATE);
    if coeffs.is_empty() && pre.abs() < 1e-9 {
        return None;
    }
    let mut parts = vec![];
    if pre.abs() >= 1e-9 {
        parts.push(format!("volume={}dB:precision=double", pyfmt::repr_float(pre)));
    }
    for c in coeffs {
        let r = pyfmt::repr_float;
        parts.push(format!("biquad=b0={}:b1={}:b2={}:a0=1:a1={}:a2={}", r(c[0]), r(c[1]), r(c[2]), r(c[3]), r(c[4])));
    }
    Some(parts.join(","))
}

// -------------------------------------------------------------------- files ---
/// The components folder: `$REALHIRES_COMPONENTS`, else "components" in the data folder.
pub fn components_folder() -> PathBuf {
    match std::env::var(COMPONENTS_ENV) {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => crate::store::data_dir().join(FOLDER_NAME),
    }
}

fn dumps_file(v: &Value) -> String {
    json::dumps(v, Style::PRETTY) + "\n"
}

/// The text of a component file (checked first).
pub fn component_text(c: &Component) -> Result<String> {
    let checked = check_component(&c.data_json(), c.id.starts_with(BUILTIN_PREFIX))?;
    Ok(dumps_file(&checked.data_json()))
}

fn parse_json(text: &str, not_one: &str) -> Result<Value> {
    json::parse(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(|_| DspError(not_one.into()))
}

/// A component from the text of a file.
pub fn parse_component(text: &str) -> Result<Component> {
    check_component(&parse_json(text, NOT_A_COMPONENT)?, false)
}

fn read(path: &Path, too_large: &str, not_one: &str) -> Result<String> {
    let meta = std::fs::metadata(path).map_err(|_| DspError(UNREADABLE.into()))?;
    if meta.len() > MAX_FILE_BYTES {
        return fail(too_large);
    }
    let raw = std::fs::read(path).map_err(|_| DspError(UNREADABLE.into()))?;
    String::from_utf8(raw).map_err(|_| DspError(not_one.into()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = folder.join(format!(".component-{}-{stamp}.tmp", std::process::id()));
    crate::keepfile::create(&tmp, text.as_bytes()).and_then(|_| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The file name a component is kept under: its id and ".json" (a name Windows keeps for devices gets "_").
pub fn component_file_name(cid: &str) -> String {
    let first = cid.split('.').next().unwrap_or("");
    let reserved = ["con", "prn", "aux", "nul"].contains(&first)
        || (first.len() == 4
            && (first.starts_with("com") || first.starts_with("lpt"))
            && first.as_bytes()[3].is_ascii_digit()
            && first.as_bytes()[3] != b'0');
    format!("{}{cid}.json", if reserved { "_" } else { "" })
}

/// The built-in components, then those of the .json files in the components folder in
/// file-name order; also the files that are not components, as (file name, why).
pub fn load_components(folder: Option<&Path>) -> (Vec<Component>, Vec<(String, String)>) {
    let mut comps: Vec<Component> = builtin().to_vec();
    let mut skipped = vec![];
    let d = folder.map(Path::to_path_buf).unwrap_or_else(components_folder);
    let Ok(read_dir) = std::fs::read_dir(&d) else { return (comps, skipped) };
    let mut names: Vec<String> = read_dir
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_lowercase().ends_with(".json") && !n.starts_with('.'))
        .collect();
    names.sort();
    for name in names {
        let p = d.join(&name);
        if !p.is_file() {
            continue;
        }
        match read(&p, TOO_LARGE, NOT_A_COMPONENT).and_then(|t| parse_component(&t)) {
            Ok(mut c) => {
                let ids: Vec<String> = comps.iter().map(|x| x.id.clone()).collect();
                let names: Vec<String> = comps.iter().map(|x| x.name.clone()).collect();
                c.id = unique_id(&c.id, &ids);
                c.name = unique_name(&c.name, &names, MAX_NAME);
                c.file = Some(p.to_string_lossy().into_owned());
                comps.push(c);
            }
            Err(e) => skipped.push((name, e.0)),
        }
    }
    (comps, skipped)
}

/// Copy a component file into the components folder, written again from what was checked.
pub fn import_component(path: &Path, folder: Option<&Path>) -> Result<Component> {
    let d = folder.map(Path::to_path_buf).unwrap_or_else(components_folder);
    let parent = std::path::absolute(path).ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if d.is_dir() && parent.is_some_and(|p| same_file(&p, &d)) {
        return fail(IN_FOLDER);
    }
    let mut c = parse_component(&read(path, TOO_LARGE, NOT_A_COMPONENT)?)?;
    let (comps, _) = load_components(Some(&d));
    let ids: Vec<String> = comps.iter().map(|x| x.id.clone()).collect();
    let names: Vec<String> = comps.iter().map(|x| x.name.clone()).collect();
    c.id = unique_id(&c.id, &ids);
    c.name = unique_name(&c.name, &names, MAX_NAME);
    let text = component_text(&c)?;
    let saved = (|| -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&d)?;
        let file = component_file_name(&c.id);
        let stem = &file[..file.len() - 5];
        let mut n = 1;
        let target = loop {
            let t = d.join(format!("{stem}{}.json", if n > 1 { format!(" {n}") } else { String::new() }));
            if !t.exists() {
                break t;
            }
            n += 1;
        };
        write(&target, &text)?;
        Ok(target)
    })();
    match saved {
        Ok(target) => {
            c.file = Some(target.to_string_lossy().into_owned());
            Ok(c)
        }
        Err(e) => fail(format!("The component could not be saved: {e}")),
    }
}

/// Delete a third-party component's file; false when it was not there (or it is built in).
pub fn delete_component(c: &Component) -> bool {
    match (&c.file, c.builtin) {
        (Some(f), false) => std::fs::remove_file(f).is_ok(),
        _ => false,
    }
}

// ------------------------------------------------------------- chain presets ---
/// The text of a chain preset file.
pub fn chain_text(name: &str, chain: &Value) -> Result<String> {
    let clean = clean_text(name, MAX_PRESET_NAME);
    if clean.is_empty() {
        return fail(NO_PRESET_NAME);
    }
    let data = Obj::new()
        .put("format", CHAIN_FORMAT)
        .put("version", Value::Int(CHAIN_VERSION))
        .put("name", clean.as_str())
        .put("chain", Value::Array(loose_chain(Some(chain)).iter().map(Entry::to_json).collect()))
        .build();
    Ok(dumps_file(&data))
}

/// (name, chain) from the text of a chain preset file.
pub fn parse_chain(text: &str, fallback_name: &str) -> Result<(String, Vec<Entry>)> {
    let data = parse_json(text, NOT_A_CHAIN)?;
    if !matches!(data, Value::Object(_)) || str_of(data.get("format")) != Some(CHAIN_FORMAT) {
        return fail(NOT_A_CHAIN);
    }
    let version = match data.get("version") {
        Some(Value::Int(v)) if *v >= 1 => *v,
        _ => return fail(CHAIN_UNKNOWN_VERSION),
    };
    if version > CHAIN_VERSION {
        return fail(CHAIN_NEWER_VERSION);
    }
    let Some(chain @ Value::Array(items)) = data.get("chain") else { return fail(CHAIN_NOT_A_LIST) };
    if items.len() > MAX_CHAIN {
        return fail(CHAIN_TOO_LONG);
    }
    let mut name = clean_preset_name(data.get("name"));
    if name.is_empty() {
        name = clean_text(fallback_name, MAX_PRESET_NAME);
    }
    if name.is_empty() {
        name = "Imported".into();
    }
    Ok((name, loose_chain(Some(chain))))
}

/// Write a chain preset file.
pub fn export_chain(name: &str, chain: &[Entry], path: &Path) -> Result<()> {
    let text = chain_text(name, &Value::Array(chain.iter().map(Entry::to_json).collect()))?;
    write(path, &text).map_err(|e| DspError(format!("The chain could not be exported: {e}")))
}

/// (name, chain, missing) from a chain preset file: the chain with the components that
/// are installed, and the ids of those that are not.
pub fn import_chain(path: &Path, components: &[Component]) -> Result<(String, Vec<Entry>, Vec<String>)> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (name, chain) = parse_chain(&read(path, CHAIN_TOO_LARGE, NOT_A_CHAIN)?, &stem)?;
    let mut missing: Vec<String> = vec![];
    for e in &chain {
        if component(components, &e.id).is_none() && !missing.contains(&e.id) {
            missing.push(e.id.clone());
        }
    }
    Ok((name, clean_chain(&chain, components), missing))
}
