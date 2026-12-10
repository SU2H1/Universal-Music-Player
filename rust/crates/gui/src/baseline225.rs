//! 2.25.0: Japanese text sat higher than the Latin text on the same line (the user's
//! yearly recap: "雲と幽霊" above its "1."). epaint centres a fallback font's line height
//! on the main font's instead of sharing the baseline, so `look::on_baseline_of()` moves
//! each fallback onto its family's baseline. These tests measure where egui really draws
//! the glyphs: the bottom of a fallback glyph, measured from the main font's baseline on
//! the same line, must be where that glyph's bottom is in its own font.

use std::sync::Arc;

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};

use crate::look;

const SIZE: f32 = 40.0;

/// The bundled Inter with a line gap of half an em in both of its line metrics, a line
/// height as tall as many Japanese fonts have.
fn inter_with_line_gap() -> FontData {
    let mut b = look::inter_bytes().to_vec();
    let tables = u16::from_be_bytes([b[4], b[5]]) as usize;
    let upem = {
        let head = table(&b, tables, b"head").expect("head");
        u16::from_be_bytes([b[head + 18], b[head + 19]])
    };
    let gap = (upem / 2).to_be_bytes();
    let hhea = table(&b, tables, b"hhea").expect("hhea");
    b[hhea + 8..hhea + 10].copy_from_slice(&gap);
    let os2 = table(&b, tables, b"OS/2").expect("OS/2");
    b[os2 + 72..os2 + 74].copy_from_slice(&gap);
    FontData::from_owned(b)
}

fn table(b: &[u8], tables: usize, tag: &[u8; 4]) -> Option<usize> {
    (0..tables).map(|i| 12 + 16 * i).find(|&r| &b[r..r + 4] == tag).map(|r| u32::from_be_bytes([b[r + 8], b[r + 9], b[r + 10], b[r + 11]]) as usize)
}

/// Lays out `text` in a context whose proportional family is `fonts` (name, data) in this
/// order, and returns each glyph's (baseline, bottom of its picture) in points.
fn glyphs(fonts: Vec<(&str, FontData)>, text: &str) -> Vec<(char, f32, f32)> {
    let ctx = egui::Context::default();
    let mut defs = FontDefinitions::empty();
    for (name, data) in &fonts {
        defs.font_data.insert(name.to_string(), Arc::new(data.clone()));
    }
    let names: Vec<String> = fonts.iter().map(|(n, _)| n.to_string()).collect();
    defs.families.insert(FontFamily::Proportional, names.clone());
    defs.families.insert(FontFamily::Monospace, names);
    ctx.set_fonts(defs);
    let mut out = Vec::new();
    for _ in 0..2 {
        let output = ctx.run_ui(Default::default(), |ui| {
            let galley = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), FontId::proportional(SIZE), Color32::WHITE));
            out = galley.rows[0]
                .row
                .glyphs
                .iter()
                .map(|g| (g.chr, g.pos.y, g.pos.y + g.uv_rect.offset.y + g.uv_rect.size.y))
                .collect();
        });
        output.drop_without_applying_deltas();
    }
    out
}

/// Where the bottom of `ch`'s picture is, measured from the baseline, when `fallback`
/// draws it after `main` on a line that starts with "A" from `main`.
fn bottom_after(main: FontData, fallback: FontData, ch: char) -> f32 {
    let g = glyphs(vec![("main", main), ("fallback", fallback)], &format!("A{ch}"));
    let a = g.iter().find(|g| g.0 == 'A').expect("A");
    let c = g.iter().find(|g| g.0 == ch).expect("the fallback glyph");
    c.2 - a.1
}

/// ... and when `font` draws it alone, on its own baseline.
fn bottom_alone(font: FontData, ch: char) -> f32 {
    let g = glyphs(vec![("font", font)], &ch.to_string());
    g[0].2 - g[0].1
}

#[test]
fn fallback_fonts_sit_on_the_main_fonts_baseline() {
    let defaults = FontDefinitions::default();
    let emoji = (*defaults.font_data["NotoEmoji-Regular"]).clone();
    let own = bottom_alone(emoji.clone(), '🔥');
    for (what, main) in [("Inter", look::inter_regular()), ("Inter with a line gap", inter_with_line_gap())] {
        let fixed = bottom_after(main.clone(), look::on_baseline_of(&main, emoji.clone()), '🔥');
        assert!((fixed - own).abs() <= 1.0, "{what}: the flame's bottom is {fixed} below the baseline, alone {own}");
    }
    // without the shift, a line gap of half an em moved the fallback by a quarter of an em:
    // down when the main font has it (here), up when the fallback has it (the user's kanji)
    let moved = bottom_after(inter_with_line_gap(), emoji.clone(), '🔥');
    assert!(moved - own >= 0.2 * SIZE, "the test font should show the old offset: {moved} vs {own}");
    assert!(look::baseline_shift(&inter_with_line_gap(), &emoji) < -0.2);
    assert!(look::baseline_shift(&emoji, &inter_with_line_gap()) > 0.2);
}

/// The installed Japanese font (Hiragino Sans on macOS, Yu Gothic or Meiryo on Windows,
/// Noto Sans CJK or IPAGothic on Linux), as the app installs it after Inter.
#[test]
fn japanese_text_sits_on_the_latin_baseline() {
    let Some((regular, bold, family)) = look::japanese_fonts() else {
        eprintln!("No Japanese font is installed here, so only the synthetic test ran.");
        return;
    };
    for (what, main, ja) in [("regular", look::inter_regular(), regular), ("bold", look::inter_bold(), bold)] {
        let own = bottom_alone(ja.clone(), '曲');
        let fixed = bottom_after(main.clone(), look::on_baseline_of(&main, ja), '曲');
        assert!((fixed - own).abs() <= 1.0, "{family} {what}: 曲's bottom is {fixed} below the baseline next to Latin text, {own} in its own font");
    }
}

/// The app's own font set-up gives each family a Japanese font on its baseline.
#[test]
fn install_fonts_puts_japanese_on_every_familys_baseline() {
    let Some((ja_regular, ja_bold, _)) = look::japanese_fonts() else {
        return;
    };
    let own_regular = bottom_alone(ja_regular, '曲');
    let own_bold = bottom_alone(ja_bold, '曲');
    let ctx = egui::Context::default();
    look::install_fonts(&ctx, &[]);
    let (mut regular, mut heading) = (f32::NAN, f32::NAN);
    for _ in 0..2 {
        let output = ctx.run_ui(Default::default(), |ui| {
            let probe = |font: FontId| {
                let galley = ui.ctx().fonts_mut(|f| f.layout_no_wrap("A曲".to_string(), font, Color32::WHITE));
                let g = &galley.rows[0].row.glyphs;
                (g[1].pos.y + g[1].uv_rect.offset.y + g[1].uv_rect.size.y) - g[0].pos.y
            };
            regular = probe(FontId::proportional(SIZE));
            heading = probe(look::title(SIZE));
        });
        output.drop_without_applying_deltas();
    }
    assert!((regular - own_regular).abs() <= 1.0, "text: {regular} vs {own_regular}");
    assert!((heading - own_bold).abs() <= 1.0, "headings: {heading} vs {own_bold}");
}
