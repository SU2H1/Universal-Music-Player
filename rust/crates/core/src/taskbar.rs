//! Previous, Play/Pause and Next on the Windows taskbar (2.5, docs/player-spec.md
//! "2.5" item 6): the pure part of `realhires/taskbar.py`, the same answers on every
//! system (checked against `tests/python_taskbar.json` from
//! `rust/tools/gen_taskbar_vectors.py`): the three buttons for the player's state,
//! decoding a `WM_COMMAND`'s wParam, the icons' size for a DPI, the icons as RGBA
//! pixels (a few convex polygons on a 16 x 16 grid, 4 x 4 samples per pixel, white or
//! black on the light taskbar), the two bitmaps `CreateIcon` takes and a tooltip as
//! `THUMBBUTTON.szTip`.  The Windows side is `crates/gui/src/taskbar.rs`.

/// What a toolbar button does, as the playback bar's button of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Previous,
    PlayPause,
    Next,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Previous, Action::PlayPause, Action::Next];

    /// The name Python uses ("previous", "play_pause", "next").
    pub fn key(self) -> &'static str {
        match self {
            Action::Previous => "previous",
            Action::PlayPause => "play_pause",
            Action::Next => "next",
        }
    }

    /// The button's command id (LOWORD of the WM_COMMAND's wParam).
    pub fn id(self) -> u32 {
        match self {
            Action::Previous => 0x7A01,
            Action::PlayPause => 0x7A02,
            Action::Next => 0x7A03,
        }
    }
}

/// The icons the buttons show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Previous,
    Play,
    Pause,
    Next,
}

impl Icon {
    pub const ALL: [Icon; 4] = [Icon::Previous, Icon::Play, Icon::Pause, Icon::Next];

    pub fn key(self) -> &'static str {
        match self {
            Icon::Previous => "previous",
            Icon::Play => "play",
            Icon::Pause => "pause",
            Icon::Next => "next",
        }
    }

    /// The playback bar's tooltip (English; shown with `i18n::tr()`, so its Japanese too).
    pub fn tooltip(self) -> &'static str {
        match self {
            Icon::Previous => crate::n_!("Previous"),
            Icon::Play => crate::n_!("Play"),
            Icon::Pause => crate::n_!("Pause"),
            Icon::Next => crate::n_!("Next"),
        }
    }
}

/// One toolbar button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub action: Action,
    pub id: u32,
    pub icon: Icon,
    /// English; shown with `i18n::tr()`
    pub tooltip: &'static str,
    pub enabled: bool,
}

pub const WM_COMMAND: u32 = 0x0111;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_NCDESTROY: u32 = 0x0082;
pub const THBN_CLICKED: u32 = 0x1800;
pub const TASKBAR_CREATED: &str = "TaskbarButtonCreated";
pub const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
pub const LIGHT_VALUE: &str = "SystemUsesLightTheme";
pub const BASE_DPI: u32 = 96;
/// the shapes are drawn on a 16 x 16 grid
pub const DESIGN: u32 = 16;
/// 4 x 4 samples per pixel
pub const SAMPLES: u32 = 4;
/// `THUMBBUTTON.szTip`
pub const TIP_UNITS: usize = 260;

/// The toolbar for the player's state, as the playback bar shows it: Previous and Next
/// only while a song is loaded, Play or Pause always.
pub fn buttons(has_song: bool, playing: bool) -> [Button; 3] {
    let play = if playing { Icon::Pause } else { Icon::Play };
    let b = |action: Action, icon: Icon, enabled: bool| Button { action, id: action.id(), icon, tooltip: icon.tooltip(), enabled };
    [b(Action::Previous, Icon::Previous, has_song), b(Action::PlayPause, play, true), b(Action::Next, Icon::Next, has_song)]
}

/// MAKEWPARAM(button_id, code), as Windows sends a click on a toolbar button.
pub fn command_wparam(button_id: u32, code: u32) -> usize {
    (((code & 0xFFFF) << 16) | (button_id & 0xFFFF)) as usize
}

/// The button a WM_COMMAND's wParam clicked, or None when it is something else (a
/// menu's or a control's command is left to the window).
pub fn decode_command(wparam: u64) -> Option<Action> {
    let w = (wparam & 0xFFFF_FFFF) as u32;
    if (w >> 16) & 0xFFFF != THBN_CLICKED {
        return None;
    }
    let lo = w & 0xFFFF;
    Action::ALL.into_iter().find(|a| a.id() == lo)
}

/// The icons' size in pixels: 16 at 96 DPI (100 %), scaled for the DPI.
pub fn icon_size(dpi: u32) -> u32 {
    if dpi == 0 {
        return DESIGN;
    }
    ((DESIGN as u64 * dpi as u64 + (BASE_DPI / 2) as u64) / BASE_DPI as u64).clamp(DESIGN as u64, 96) as u32
}

/// `SystemUsesLightTheme` (None when it is missing): true means the light taskbar, so
/// black icons; a missing value means dark.
pub fn light_taskbar(value: Option<u32>) -> bool {
    value.is_some_and(|v| v != 0)
}

type Poly = &'static [(f64, f64)];

const NEXT: [Poly; 2] = [&[(2.0, 4.0), (8.0, 8.0), (2.0, 12.0)], &[(8.0, 4.0), (14.0, 8.0), (8.0, 12.0)]];
const PREVIOUS: [Poly; 2] = [&[(14.0, 4.0), (8.0, 8.0), (14.0, 12.0)], &[(8.0, 4.0), (2.0, 8.0), (8.0, 12.0)]];
const PLAY: [Poly; 1] = [&[(5.0, 3.0), (13.0, 8.0), (5.0, 13.0)]];
const PAUSE: [Poly; 2] = [&[(4.0, 3.0), (7.0, 3.0), (7.0, 13.0), (4.0, 13.0)], &[(9.0, 3.0), (12.0, 3.0), (12.0, 13.0), (9.0, 13.0)]];

/// The icon's convex polygons on the 16 x 16 grid (as the playback bar's icons: two
/// triangles for Previous and Next; Previous is Next mirrored).
pub fn shapes(icon: Icon) -> &'static [Poly] {
    match icon {
        Icon::Previous => &PREVIOUS,
        Icon::Play => &PLAY,
        Icon::Pause => &PAUSE,
        Icon::Next => &NEXT,
    }
}

fn inside(poly: &[(f64, f64)], u: f64, v: f64) -> bool {
    let (mut neg, mut pos) = (false, false);
    let n = poly.len();
    for i in 0..n {
        let (ax, ay) = poly[i];
        let (bx, by) = poly[(i + 1) % n];
        let c = (bx - ax) * (v - ay) - (by - ay) * (u - ax);
        if c < 0.0 {
            neg = true;
        } else if c > 0.0 {
            pos = true;
        }
        if neg && pos {
            return false;
        }
    }
    true
}

/// The icon as size x size RGBA pixels, rows from the top: white, or black on the light
/// taskbar, with the coverage of 4 x 4 samples per pixel as its alpha; transparent
/// pixels are 0, 0, 0, 0.
pub fn icon_rgba(icon: Icon, size: u32, light: bool) -> Vec<u8> {
    let polys = shapes(icon);
    let rgb = if light { 0 } else { 255 };
    let total = SAMPLES * SAMPLES;
    let s = size as usize;
    let mut out = vec![0u8; s * s * 4];
    let (design, samples, fsize) = (DESIGN as f64, SAMPLES as f64, size as f64);
    for py in 0..s {
        for px in 0..s {
            let mut count = 0u32;
            for j in 0..SAMPLES {
                let v = (py as f64 + (j as f64 + 0.5) / samples) * design / fsize;
                for i in 0..SAMPLES {
                    let u = (px as f64 + (i as f64 + 0.5) / samples) * design / fsize;
                    if polys.iter().any(|p| inside(p, u, v)) {
                        count += 1;
                    }
                }
            }
            let a = ((count * 255 + total / 2) / total) as u8;
            if a > 0 {
                let k = (py * s + px) * 4;
                out[k..k + 4].copy_from_slice(&[rgb, rgb, rgb, a]);
            }
        }
    }
    out
}

/// RGBA pixels as the BGRA a 32-bit icon bitmap holds.
pub fn icon_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

/// The icon's monochrome AND mask: one bit per pixel (set where it is fully
/// transparent), rows padded to 16 bits as a monochrome bitmap's are.
pub fn and_mask(rgba: &[u8], size: u32) -> Vec<u8> {
    let s = size as usize;
    let row = s.div_ceil(16) * 2;
    let mut out = vec![0u8; row * s];
    for y in 0..s {
        for x in 0..s {
            if rgba[(y * s + x) * 4 + 3] == 0 {
                out[y * row + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

/// A tooltip as `THUMBBUTTON.szTip` holds it: UTF-16 code units, at most 259 and never
/// half a surrogate pair, then zeros up to 260.
pub fn tip_units(text: &str) -> [u16; TIP_UNITS] {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > TIP_UNITS - 1 {
        units.truncate(TIP_UNITS - 1);
        if units.last().is_some_and(|u| (0xD800..=0xDBFF).contains(u)) {
            units.pop();
        }
    }
    let mut out = [0u16; TIP_UNITS];
    out[..units.len()].copy_from_slice(&units);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_follow_the_state() {
        let idle = buttons(false, false);
        assert_eq!(idle.map(|b| b.enabled), [false, true, false]);
        assert_eq!(idle[1].icon, Icon::Play);
        let playing = buttons(true, true);
        assert_eq!(playing.map(|b| b.enabled), [true, true, true]);
        assert_eq!((playing[1].icon, playing[1].tooltip), (Icon::Pause, "Pause"));
        assert_eq!(buttons(true, false)[1].tooltip, "Play");
    }

    #[test]
    fn clicks_are_decoded_and_other_commands_left_alone() {
        for a in Action::ALL {
            assert_eq!(decode_command(command_wparam(a.id(), THBN_CLICKED) as u64), Some(a));
            assert_eq!(decode_command(a.id() as u64), None, "a menu's command with the same id");
        }
        assert_eq!(decode_command(command_wparam(0x7A04, THBN_CLICKED) as u64), None);
        assert_eq!(decode_command((1u64 << 40) | command_wparam(0x7A03, THBN_CLICKED) as u64), Some(Action::Next));
    }

    #[test]
    fn icons_are_white_or_black_with_a_transparent_border() {
        for icon in Icon::ALL {
            for (size, light) in [(16, false), (20, true), (32, false)] {
                let px = icon_rgba(icon, size, light);
                assert_eq!(px.len(), (size * size * 4) as usize);
                assert!(px.chunks(4).any(|p| p[3] == 255), "{icon:?} has solid pixels");
                assert!(px.chunks(4).all(|p| p[3] == 0 && p[..3] == [0, 0, 0] || p[..3] == [if light { 0 } else { 255 }; 3]));
                let s = size as usize;
                assert!((0..s).all(|i| px[i * 4 + 3] == 0 && px[(i * s) * 4 + 3] == 0), "the first row and column are empty");
            }
        }
        assert_eq!(icon_size(96), 16);
        assert_eq!(icon_size(144), 24);
        assert_eq!(icon_size(0), 16);
        assert!(light_taskbar(Some(1)) && !light_taskbar(Some(0)) && !light_taskbar(None));
    }
}
