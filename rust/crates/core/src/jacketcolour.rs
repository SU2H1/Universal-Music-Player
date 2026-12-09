//! 2.11: the colour of a jacket, for the Ethical layout's full-screen player, whose
//! background is "similar to jacket color" (the user's words of 2026-12-09).
//!
//! `jacket_colour()` takes the strongest family of colours in a cover's pixels (hues in
//! 24 steps, the colourful pixels weighed by their saturation and brightness, a family being
//! a step and its two neighbours), or the mean grey of a cover with hardly any colour.
//! `backdrop()` makes the two ends of the background's gradient from it: dark enough for the
//! dark themes' white and grey text, or light enough for the light themes' dark text, with
//! the colour's hue kept.

/// The largest number of pixels looked at (a grid over the picture).
pub const SAMPLES: usize = 4096;
/// A dark theme's background at most this bright at the top (relative luminance), so its
/// white text has a contrast of about 12 and its grey text of about 4.5 or more.
pub const DARK_TOP: f64 = 0.035;
/// A light theme's background at least this bright at the top.
pub const LIGHT_TOP: f64 = 0.85;

fn linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(l: f64) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The relative luminance of a colour (WCAG).
pub fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

/// The contrast ratio of two colours (WCAG, 1 to 21).
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The colour of a jacket from its RGBA pixels (`width` × `height`, rows from the top);
/// None for an empty picture or one without opaque pixels.
pub fn jacket_colour(rgba: &[u8], width: usize, height: usize) -> Option<[u8; 3]> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    let step = (((width * height) as f64 / SAMPLES as f64).sqrt().ceil() as usize).max(1);
    // per hue step: weight and weighted r, g, b; and the plain sums of every pixel
    let mut bins = [[0.0f64; 4]; 24];
    let mut all = [0.0f64; 3];
    let (mut seen, mut colourful) = (0usize, 0usize);
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let i = (y * width + x) * 4;
            if rgba[i + 3] < 128 {
                continue;
            }
            let (r, g, b) = (rgba[i] as f64, rgba[i + 1] as f64, rgba[i + 2] as f64);
            seen += 1;
            all[0] += r;
            all[1] += g;
            all[2] += b;
            let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
            let max = hi / 255.0;
            let s = if hi > 0.0 { (hi - lo) / hi } else { 0.0 };
            if s < 0.25 || max < 0.2 {
                continue;
            }
            colourful += 1;
            let d = hi - lo;
            let h = if hi == r {
                ((g - b) / d).rem_euclid(6.0)
            } else if hi == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            } * 60.0;
            let bin = ((h / 15.0) as usize).min(23);
            let w = s * max;
            bins[bin][0] += w;
            bins[bin][1] += w * r;
            bins[bin][2] += w * g;
            bins[bin][3] += w * b;
        }
    }
    if seen == 0 {
        return None;
    }
    if colourful * 10 < seen {
        let n = seen as f64;
        return Some([(all[0] / n).round() as u8, (all[1] / n).round() as u8, (all[2] / n).round() as u8]);
    }
    let family = |i: usize| [(i + 23) % 24, i, (i + 1) % 24];
    let weight = |i: usize| family(i).iter().map(|j| bins[*j][0]).sum::<f64>();
    let best = (0..24).max_by(|a, b| weight(*a).total_cmp(&weight(*b))).unwrap_or(0);
    let mut sum = [0.0f64; 4];
    for j in family(best) {
        for k in 0..4 {
            sum[k] += bins[j][k];
        }
    }
    if sum[0] <= 0.0 {
        return None;
    }
    Some([(sum[1] / sum[0]).round() as u8, (sum[2] / sum[0]).round() as u8, (sum[3] / sum[0]).round() as u8])
}

/// The colour with its relative luminance moved to `target` (darker: scaled in linear light,
/// so the hue and saturation stay; lighter: mixed with white).
fn to_luminance(rgb: [u8; 3], target: f64) -> [u8; 3] {
    let mut lin = rgb.map(linear);
    let lum = luminance(rgb);
    if lum > target {
        let f = target / lum;
        lin = lin.map(|l| l * f);
    } else if lum < target {
        let t = (target - lum) / (1.0 - lum);
        lin = lin.map(|l| l + t * (1.0 - l));
    }
    lin.map(srgb)
}

/// The two ends of the full-screen background (top, bottom) made from a jacket's colour:
/// for a dark theme the colour darkened to `DARK_TOP` (never quite black) fading to a
/// third of it, for a light theme the colour lightened to `LIGHT_TOP` fading towards white.
pub fn backdrop(rgb: [u8; 3], dark: bool) -> ([u8; 3], [u8; 3]) {
    if dark {
        let top = if luminance(rgb) < 0.01 { to_luminance(rgb, 0.012) } else { to_luminance(rgb, DARK_TOP.min(luminance(rgb))) };
        let bottom = top.map(|c| srgb(linear(c) * 0.3));
        (top, bottom)
    } else {
        let top = to_luminance(rgb, LIGHT_TOP.max(luminance(rgb).min(0.95)));
        (top, to_luminance(top, 0.94f64.max(luminance(top))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, at: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = at(x, y);
                out.extend([r, g, b, 255]);
            }
        }
        out
    }

    #[test]
    fn the_colour_of_a_jacket() {
        // all red
        let red = jacket_colour(&picture(64, 64, |_, _| [200, 30, 40]), 64, 64).unwrap();
        assert_eq!(red, [200, 30, 40]);
        // a blue square on grey: the blue, not the grey around it
        let blue = jacket_colour(&picture(300, 300, |x, y| if (100..200).contains(&x) && (100..200).contains(&y) { [20, 60, 220] } else { [128, 128, 128] }), 300, 300).unwrap();
        assert!(blue[2] > 180 && blue[0] < 60, "{blue:?}");
        // more orange than green: the orange
        let orange = jacket_colour(&picture(100, 100, |x, _| if x < 70 { [240, 140, 20] } else { [30, 200, 60] }), 100, 100).unwrap();
        assert!(orange[0] > 200 && orange[1] < 180, "{orange:?}");
        // hardly any colour: the mean grey
        let grey = jacket_colour(&picture(50, 50, |x, _| if x < 2 { [255, 0, 0] } else { [90, 90, 90] }), 50, 50).unwrap();
        assert!(grey[0].abs_diff(grey[1]) < 12 && grey[1] == grey[2], "{grey:?}");
        // nothing to look at
        assert_eq!(jacket_colour(&[], 0, 0), None);
        assert_eq!(jacket_colour(&[0, 0, 0, 0], 1, 1), None, "transparent");
        assert_eq!(jacket_colour(&[1, 2, 3], 1, 1), None, "too short");
    }

    #[test]
    fn the_backdrop_reads_well_and_keeps_the_hue() {
        let white = [255, 255, 255];
        let grey = [0xa0, 0xa4, 0xab]; // the Ethical theme's secondary text
        let near_black = [0x1d, 0x1d, 0x1f];
        let light_grey = [0x6e, 0x6e, 0x73];
        for c in [[200, 30, 40], [20, 60, 220], [240, 220, 60], [255, 255, 255], [0, 0, 0], [30, 200, 60], [90, 90, 90]] {
            let (top, bottom) = backdrop(c, true);
            assert!(contrast(top, white) > 10.0 && contrast(top, grey) >= 4.4, "{c:?} {top:?}");
            assert!(luminance(bottom) <= luminance(top), "{c:?}");
            assert_ne!(top, [0, 0, 0], "never quite black");
            let (ltop, lbottom) = backdrop(c, false);
            assert!(contrast(ltop, near_black) > 12.0 && contrast(ltop, light_grey) >= 4.0, "{c:?} {ltop:?}");
            assert!(luminance(lbottom) >= luminance(ltop), "{c:?}");
        }
        // the hue stays: red stays red, blue blue
        let (top, _) = backdrop([200, 30, 40], true);
        assert!(top[0] > top[1] * 3 && top[0] > top[2] * 2, "{top:?}");
        let (top, _) = backdrop([20, 60, 220], true);
        assert!(top[2] > top[0] * 3, "{top:?}");
        let (top, _) = backdrop([20, 60, 220], false);
        assert!(top[2] > top[0], "{top:?}");
    }
}
