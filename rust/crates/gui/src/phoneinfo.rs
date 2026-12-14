//! Issue #13 item 9, Playback info on a phone (the user's asks of 2026-12-13 and 2026-12-14:
//! holding the quality "shows this pop up of audio info", "The detail design is completely
//! different, why is it like a window, make it like a pop up in the picture"; another app's audio
//! info card as a layout idea only).  Not a window: a card floating over the dimmed player, with a
//! header (a speaker, "Playback info", and a gear that opens Settings → Playback, where the
//! output's settings, the Equalizer… and DSP Manager… are), then the signal path from the top
//! down, each stage with its icon, its name and what it does there, joined by arrows, then the
//! fidelity and DSP scores, the quality check's verdict, and Copy (the same text as the desktop
//! window's).  A stage that changes the sound has its name in the accent colour.  A tap outside
//! the card closes it, and so does Android's back gesture (`fullscreen.rs`, `phone.rs`).  The
//! desktop's Playback info window is never shown on a phone (the user's report of 2026-12-14 on
//! it as a sheet: "What's this UI, why is it on the bottom, what is this?").

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Order, Rect, RichText, Sense, Stroke};
use realhires::bitperfect::fmt_khz;
use realhires::fidelity::Facts;
use realhires::i18n;
use realhires::musiclib::Track;
use realhires::playerstate::PlayerState;
use realhires::{n_, tr};

use crate::audio::OutputInfo;
#[cfg(test)]
use realhires::bitperfect::Format;
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::Player;

/// The card's margin from the screen's sides.
const SIDE: f32 = 16.0;
/// The width of the stages' icon column.
const ICONS: f32 = 40.0;

/// A stage of the path as the card shows it: its icon (or a short word such as "FLAC" in its
/// place), its name (English, translated when drawn), a line for each thing it does, and whether
/// it changes the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub icon: Icon,
    pub badge: String,
    pub name: &'static str,
    pub lines: Vec<String>,
    pub changes: bool,
}

fn step(icon: Icon, name: &'static str, lines: Vec<String>, changes: bool) -> Step {
    Step { icon, badge: String::new(), name, lines, changes }
}

fn on_off(on: bool) -> &'static str {
    if on {
        tr!("On")
    } else {
        tr!("Off")
    }
}


/// The stages of the path `f` (`audioinfo::path_facts()`) of the song `t` on the device of `out`:
/// the song, the decoder, ReplayGain, resampling, the processing (the equalizer, the DSP chain,
/// the plugins and add-ons), the volume, a mixdown, and the output.
pub fn steps(f: &Facts, t: &Track, out: &OutputInfo, state: &PlayerState, decoder: &str) -> Vec<Step> {
    let mut v = vec![];
    // the song: its format, channels and bit rate, its rate, its bits
    let codec = t.codec.trim().to_uppercase();
    let channels = match t.channels {
        0 => String::new(),
        1 => tr!("Mono").to_string(),
        2 => tr!("Stereo").to_string(),
        n => tr!("{n} channels", n = n),
    };
    let kbps = if t.bit_rate > 0 { tr!("{n} kbps", n = (t.bit_rate as f64 / 1000.0).round() as i64) } else { String::new() };
    let first = [codec.clone(), channels, kbps].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut lines = vec![first];
    if f.song_rate > 0 {
        lines.push(fmt_khz(f.song_rate));
    }
    if f.song_float {
        lines.push(tr!("32-bit float").to_string());
    } else if !f.lossy && f.song_bits > 0 {
        lines.push(tr!("{n}-bit", n = f.song_bits));
    }
    if f.lossy {
        lines.push(tr!("Lossy").to_string());
    }
    lines.retain(|l| !l.is_empty());
    v.push(Step { icon: Icon::Note, badge: codec.chars().take(5).collect(), name: n_!("Track"), lines, changes: false });
    v.push(step(Icon::Chart, n_!("Decoder"), vec![decoder.to_string()], false));
    let gain = f.replaygain_db.filter(|db| db.abs() >= 0.005);
    v.push(step(Icon::Speaker, n_!("ReplayGain"), vec![gain.map(crate::eqwin::db).unwrap_or_else(|| tr!("Off").to_string())], gain.is_some()));
    let resampled = f.song_rate != 0 && f.out_rate != 0 && f.song_rate != f.out_rate;
    let mut lines = vec![if resampled { tr!("{from} → {to}", from = fmt_khz(f.song_rate), to = fmt_khz(f.out_rate)) } else { tr!("None").to_string() }];
    if resampled {
        lines.push(if out.soxr { tr!("SoX resampler (soxr)").to_string() } else { tr!("FFmpeg resampler").to_string() });
    }
    v.push(step(Icon::Refresh, n_!("Resampling"), lines, resampled));
    // the processing: the equalizer (which of its two kinds), the DSP chain, the plugins
    let eq = &state.eq;
    let kind = match (eq.graphic_enabled, eq.parametric_enabled) {
        (true, true) => tr!("Graphic + Parametric").to_string(),
        (false, true) => tr!("Parametric ({n} bands)", n = eq.bands.len()),
        _ => tr!("Graphic").to_string(),
    };
    let mut lines = vec![tr!("Equalizer: {state}", state = on_off(f.eq)), tr!("Equalizer mode: {mode}", mode = kind)];
    lines.push(if f.dsp > 0 { crate::player::count(f.dsp, n_!("DSP chain: 1 effect"), n_!("DSP chain: {n} effects")) } else { tr!("DSP chain: Off").to_string() });
    if !f.vst.is_empty() {
        lines.push(tr!("VST plugins: {names}", names = f.vst.join(", ")));
    }
    if !f.addons.is_empty() {
        lines.push(tr!("Add-ons: {names}", names = f.addons.join(", ")));
    }
    v.push(step(Icon::Equalizer, n_!("DSP"), lines, f.eq || f.dsp > 0 || !f.vst.is_empty() || !f.addons.is_empty()));
    let volume = if f.volume <= 0.0 { tr!("Muted").to_string() } else { format!("{}%", (f.volume * 100.0).round() as u32) };
    v.push(step(if f.volume <= 0.0 { Icon::SpeakerMuted } else { Icon::Speaker }, n_!("Volume"), vec![volume], f.volume < 0.9995));
    if f.song_channels > f.out_channels.max(1) {
        let line = tr!("{from} mixed down to {to}", from = f.song_channels, to = f.out_channels.max(1));
        v.push(step(Icon::People, n_!("Channels"), vec![line], true));
    }
    let mode = if f.exclusive { tr!("Exclusive mode") } else { tr!("Shared mode") };
    // (the engine's English words for the format, translated when shown)
    let format = [crate::eqwin::khz(out.rate as i64), i18n::tr_text(&out.format)].into_iter().filter(|x| !x.trim().is_empty()).collect::<Vec<_>>().join(" · ");
    v.push(step(Icon::PlayOn, n_!("Output"), vec![i18n::tr(&out.device).to_string(), format, mode.to_string()], !f.exclusive));
    v
}

/// The card's own colours: a dark card in a dark theme, a light one in a light theme.
pub(crate) fn card_fill(pal: &Palette) -> Color32 {
    if pal.dark {
        Color32::from_rgb(34, 34, 37)
    } else {
        Color32::from_rgb(250, 250, 252)
    }
}

/// Where the card was drawn, and its parts (tests).
#[derive(Clone, Debug, Default)]
pub struct CardHits {
    pub card: Option<Rect>,
    pub gear: Option<Rect>,
    /// each stage's name and the rectangle of its icon
    pub steps: Vec<(&'static str, Rect)>,
    /// the fidelity and DSP score cards
    pub scores: Vec<Rect>,
    pub copy: Option<Rect>,
    /// when Copy was tapped (it says "Copied" for a moment)
    pub copied: Option<std::time::Instant>,
}

/// A wide rounded button of the card (Copy).
fn card_button(ui: &mut egui::Ui, pal: &Palette, text: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let fill = if resp.is_pointer_button_down_on() { pal.row_hover } else { pal.lcd };
    ui.painter().rect(rect, CornerRadius::same(22), fill, Stroke::new(1.0, pal.separator), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, look::title(15.0), pal.text);
    resp
}

/// Playback info on a phone: the card over the dimmed screen (`steps()`, the scores, the
/// quality check and Copy).
pub fn card(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(info) = &p.info else { return };
    let path = info.path.clone();
    let checked = info.verdict.clone();
    let t = p.lib.track(&path).cloned().unwrap_or_else(|| Track { path: path.clone(), ..Default::default() });
    let out = p.engine.info();
    let verdict = info.verdict.as_ref().map(|v| v.0);
    let measured = p.measured_processing();
    let cfg = p.scanner.cfg.clone();
    let facts = crate::audioinfo::path_facts(out.as_ref(), &t, &p.state, &cfg, verdict, measured.as_ref()).ok();
    let version = crate::audio::ffmpeg_version();
    // ("ffmpeg version 7.1.1 Copyright …" → "7.1.1")
    let decoder = match version.split(" Copyright").next().map(|v| v.trim().trim_start_matches("ffmpeg version").trim()).filter(|v| !v.is_empty()) {
        Some(v) => tr!("FFmpeg decoder ({version})", version = v),
        None => tr!("FFmpeg decoder").to_string(),
    };
    let steps = match (&facts, out.as_ref()) {
        (Some(f), Some(o)) => steps(f, &t, o, &p.state, &decoder),
        _ => vec![],
    };
    // the two scores of the desktop window (2.15, 2.28) and the quality check's verdict
    let fidelity = crate::audioinfo::fidelity_score(out.as_ref(), &t, &p.state, &cfg, verdict, measured.as_ref());
    let dsp = if p.engine.remote().is_some() { Some(Err(realhires::fidelity::NETWORK.to_string())) } else { p.dsp_score() };
    let screen = ctx.content_rect();
    let copied = p.phone_info.copied.filter(|at| at.elapsed() < crate::logwin::COPIED);
    let mut hits = CardHits { copied, ..Default::default() };
    let mut close = false;
    let mut settings = false;
    let mut copy = false;
    // the player under the card, dimmed; a tap on it closes the card
    egui::Area::new(egui::Id::unique("phone-info-dim")).order(Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(130));
        close |= resp.clicked();
    });
    let width = (screen.width() - 2.0 * SIDE).min(460.0);
    let max_height = screen.height() * 0.78;
    egui::Area::new(egui::Id::unique("phone-info-card"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(screen.center())
        .show(ctx, |ui| {
            let framed = egui::Frame::new()
                .fill(card_fill(pal))
                .stroke(Stroke::new(1.0, pal.separator))
                .corner_radius(CornerRadius::same(20))
                .inner_margin(egui::Margin { left: 18, right: 14, top: 14, bottom: 14 })
                .show(ui, |ui| {
                    ui.set_width(width - 32.0);
                    // the header: a speaker, the title and the gear
                    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + ICONS / 2.0, head.center().y), vec2(24.0, 24.0)), Icon::Speaker, pal.text);
                    ui.painter().text(pos2(head.left() + ICONS + 8.0, head.center().y), Align2::LEFT_CENTER, tr!("Playback info"), look::title(18.0), pal.text);
                    let gear = Rect::from_center_size(pos2(head.right() - 20.0, head.center().y), vec2(40.0, 40.0));
                    let r = crate::fullscreen::icon_at(ui, gear, Icon::Gear, false, true, tr!("Playback settings"), "phone-info-gear");
                    hits.gear = Some(gear);
                    settings |= r.clicked();
                    ui.add_space(8.0);
                    if steps.is_empty() {
                        ui.label(RichText::new(tr!("Nothing is playing")).color(pal.secondary));
                        return;
                    }
                    // (an area's inner size is last frame's: without a minimum the card would never grow)
                    egui::ScrollArea::vertical().max_height(max_height - 80.0).min_scrolled_height(max_height - 80.0).auto_shrink([false, true]).show(ui, |ui| {
                        let text = pal.text;
                        for (i, s) in steps.iter().enumerate() {
                            let row = ui.horizontal_top(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(vec2(ICONS, 26.0), Sense::hover());
                                if s.badge.is_empty() {
                                    icons::paint(ui.painter(), Rect::from_center_size(icon_rect.center(), vec2(22.0, 22.0)), s.icon, text);
                                } else {
                                    // the song's format in place of an icon ("FLAC")
                                    let g = crate::pages::elided(ui, &s.badge.to_lowercase(), look::title(14.0), text, ICONS);
                                    ui.painter().galley(icon_rect.center() - g.size() / 2.0, g, text);
                                }
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let colour = if s.changes { pal.accent } else { text };
                                    ui.label(RichText::new(i18n::tr(s.name)).font(look::title(16.0)).color(colour));
                                    for l in &s.lines {
                                        ui.add(egui::Label::new(RichText::new(l).font(look::text(14.0)).color(text)).wrap());
                                    }
                                });
                                icon_rect
                            });
                            let icon_rect = row.inner;
                            hits.steps.push((s.name, icon_rect));
                            let gap = 14.0;
                            if i + 1 < steps.len() {
                                // the arrow down to the next stage
                                let x = icon_rect.center().x;
                                let (y0, y1) = (icon_rect.bottom() + 6.0, row.response.rect.bottom() + gap + 2.0);
                                let stroke = Stroke::new(1.5, pal.secondary);
                                if y1 > y0 + 8.0 {
                                    ui.painter().line_segment([pos2(x, y0), pos2(x, y1)], stroke);
                                    ui.painter().line_segment([pos2(x - 5.0, y1 - 6.0), pos2(x, y1)], stroke);
                                    ui.painter().line_segment([pos2(x + 5.0, y1 - 6.0), pos2(x, y1)], stroke);
                                }
                            }
                            ui.add_space(gap + 6.0);
                        }
                        // the scores, as the desktop window's cards
                        use crate::infowin::{score_card, Card};
                        for (title, card) in [(tr!("Fidelity"), Card::fidelity(&fidelity)), (tr!("DSP score"), Card::dsp(&dsp))] {
                            let before = ui.cursor().min.y;
                            score_card(ui, pal, title, card);
                            hits.scores.push(Rect::from_x_y_ranges(ui.min_rect().x_range(), before..=ui.min_rect().bottom()));
                            ui.add_space(8.0);
                        }
                        // the quality check's verdict
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr!("Quality check")).font(look::title(16.0)).color(text));
                        match &checked {
                            Some((v, summary)) => {
                                ui.label(RichText::new(crate::style::verdict_label(*v)).font(look::title(14.0)).color(crate::style::verdict_style(*v).1));
                                ui.add(egui::Label::new(RichText::new(i18n::tr_text(summary)).font(look::text(14.0)).color(text)).wrap());
                            }
                            None => {
                                ui.label(RichText::new(tr!("Not checked yet")).font(look::text(14.0)).color(pal.secondary));
                            }
                        }
                        ui.add_space(4.0);
                    });
                    ui.add_space(10.0);
                    let r = card_button(ui, pal, if hits.copied.is_some() { tr!("Copied") } else { tr!("Copy") });
                    hits.copy = Some(r.rect);
                    copy |= r.clicked();
                });
            hits.card = Some(framed.response.rect);
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if copy {
        // the same text as the desktop window's Copy
        let text = crate::eqwin::copy_text(&crate::eqwin::info_copy_sections(p, &path, checked.as_ref()));
        ctx.copy_text(text);
        hits.copied = Some(std::time::Instant::now());
    }
    if hits.copied.is_some() {
        ctx.request_repaint_after(crate::logwin::COPIED);
    }
    p.phone_info = hits;
    if settings {
        // Settings → Playback: the output's settings, Equalizer… and DSP Manager…
        p.info = None;
        p.leave_full_screen();
        p.settings_group = crate::pages::settings_tab_of("Playback");
        p.go(crate::player::Page::Settings);
        p.phone.settings_tab = true;
    } else if close {
        p.info = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            playing: true,
            network: false,
            codec: "FLAC".into(),
            lossy: false,
            verdict: None,
            exclusive: false,
            song_rate: 48_000,
            out_rate: 88_200,
            song_bits: 24,
            song_float: false,
            out_format: Format::F32,
            song_channels: 2,
            out_channels: 2,
            dither: "Off".into(),
            volume: 1.0,
            replaygain_db: None,
            eq: false,
            dsp: 0,
            vst: vec![],
            addons: vec![],
            measured: None,
        }
    }

    #[test]
    fn the_path_from_the_song_to_the_output() {
        let t = Track { codec: "flac".into(), channels: 2, bit_rate: 1_541_000, sample_rate: 48_000, bits: 24, ..Default::default() };
        let out = OutputInfo { device: "USB DAC".into(), rate: 88_200, format: "32-bit float".into(), soxr: true, ..Default::default() };
        let st = PlayerState::default();
        let v = steps(&facts(), &t, &out, &st, "FFmpeg decoder");
        let names: Vec<&str> = v.iter().map(|s| s.name).collect();
        assert_eq!(names, ["Track", "Decoder", "ReplayGain", "Resampling", "DSP", "Volume", "Output"]);
        assert_eq!(v[0].lines, ["FLAC · Stereo · 1541 kbps", "48 kHz", "24-bit"]);
        assert_eq!(v[0].badge, "FLAC");
        assert_eq!(v[3].lines, ["48 kHz → 88.2 kHz", "SoX resampler (soxr)"]);
        assert!(v[3].changes && !v[2].changes && !v[4].changes, "only the resampling changes the sound here");
        assert_eq!(v[6].lines[0], "USB DAC");
        assert!(v[6].lines[1] == "88.2 kHz · 32-bit float" && v[6].lines[2] == "Shared mode", "{:?}", v[6].lines);
    }
}
