//! The Equalizer and Playback info windows of the player (2.0).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, RichText, Sense, Shape, Stroke, Ui};
use realhires::eq::{self, Band, BAND_TYPES, GRAPHIC_LABELS, MAX_PARAMETRIC_BANDS, PRESETS};
use realhires::i18n::{self, tr_text};
use realhires::musiclib::Track;
use realhires::playerstate::PlayerState;
use realhires::{n_, tr};

use crate::audio::OutputInfo;
use crate::look::{self, Palette};
use crate::player::{NameAction, Player};
use crate::phone::PhonePage;

/// "44.1 kHz", "96 kHz".
pub fn khz(rate: i64) -> String {
    if rate <= 0 {
        return "—".into();
    }
    let k = rate as f64 / 1000.0;
    if (k - k.round()).abs() < 1e-9 {
        format!("{} kHz", k.round() as i64)
    } else {
        format!("{} kHz", realhires::pyfmt::g(k))
    }
}

fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

pub(crate) fn db(v: f64) -> String {
    let t = format!("{:.1} dB", v.abs());
    if v < -0.05 {
        format!("−{t}")
    } else if v > 0.05 {
        format!("+{t}")
    } else {
        "0.0 dB".into()
    }
}

fn channels(n: i64) -> String {
    match n {
        1 => tr!("Mono").into(),
        2 => tr!("Stereo").into(),
        0 => "—".into(),
        n => tr!("{n} channels", n = n),
    }
}

/// The same in the middle of a line ("48 kHz, 32-bit float, stereo").
pub(crate) fn channels_lower(n: i64) -> String {
    match n {
        1 => tr!("mono").into(),
        2 => tr!("stereo").into(),
        0 => "—".into(),
        n => tr!("{n} channels", n = n),
    }
}

/// A user's preset keeps its name; a built-in one ("Rock", "Custom") is shown translated.
pub(crate) fn preset_shown(name: &str) -> &str {
    if name == eq::CUSTOM || PRESETS.iter().any(|(n, _)| *n == name) {
        i18n::tr(name)
    } else {
        name
    }
}

/// The preset the Equalizer window's Preset menu shows: the user's preset the equalizer is
/// (`matching_eq_preset()`), else its built-in preset (translated) or Custom.  Playback info's
/// Equalizer row shows the same (2.34.1: it named the preset by the graphic gains alone, so
/// it said "Custom" while the window said "Flat", or "Graphic: Custom" under a user's preset).
pub fn preset_label(s: &PlayerState) -> String {
    let mine = s.matching_eq_preset();
    if !mine.is_empty() {
        mine
    } else {
        preset_shown(&s.eq.preset).to_string()
    }
}

/// "Off", "Graphic: Rock", "Parametric: 3 bands", with the pre-amp; a user's preset leads
/// with its name ("My preset: Graphic + Parametric: 3 bands"), as the Equalizer window shows it.
pub fn eq_summary(s: &PlayerState) -> String {
    let e = &s.eq;
    if !e.enabled {
        return tr!("Off").into();
    }
    let mine = s.matching_eq_preset();
    let mut parts = vec![];
    if e.graphic_enabled {
        if mine.is_empty() {
            parts.push(tr!("Graphic: {preset}", preset = preset_shown(&e.preset)));
        } else {
            parts.push(tr!("Graphic").to_string());
        }
    }
    if e.parametric_enabled {
        let n = e.bands.iter().filter(|b| b.on).count();
        parts.push(tr!("Parametric: {bands}", bands = crate::style::count(n, n_!("1 band"), n_!("{n} bands"))));
    }
    if parts.is_empty() {
        return tr!("On, no bands").into();
    }
    let pre = eq::preamp_db(e, eq::RESPONSE_RATE);
    let mut text = parts.join(" + ");
    if pre.abs() >= 0.05 {
        text += &tr!(" (pre-amp {db})", db = db(pre));
    }
    if mine.is_empty() {
        text
    } else {
        tr!("{preset}: {parts}", preset = mine, parts = text)
    }
}

/// 2.6 (1e): a song's own equalizer as shown: Off, a built-in preset (translated) or the
/// user's preset ("" for the player's equalizer).
pub fn song_eq_label(choice: &str) -> String {
    if choice == "off" {
        tr!("Off").into()
    } else if let Some(name) = choice.strip_prefix("builtin:") {
        i18n::tr(name).to_string()
    } else if let Some(name) = choice.strip_prefix("mine:") {
        name.to_string()
    } else {
        String::new()
    }
}

/// 2.6 (1e): what Playback info's Equalizer row and the Equalizer window add while the
/// song playing has an equalizer of its own (`choice`), or "".
pub fn song_eq_note(choice: &str) -> String {
    match choice {
        "" => String::new(),
        "off" => tr!("The song playing has the equalizer off in its Properties; these settings are for the other songs.").into(),
        _ => tr!(
            "The song playing has an equalizer of its own in its Properties ({preset}); these settings are for the other songs.",
            preset = song_eq_label(choice)
        ),
    }
}

/// The sections of the Playback info window.
pub fn info_sections(
    t: &Track,
    album_tracks: usize,
    out: Option<&OutputInfo>,
    state: &PlayerState,
    cfg: &realhires::settings::Settings,
    verdict: Option<&(realhires::verdict::Verdict, String)>,
    measured: Option<&realhires::fidelity::Measured>,
) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let dash = |s: &str| if s.trim().is_empty() { "—".to_string() } else { s.to_string() };
    let track_no = match (t.track, album_tracks) {
        (0, _) => "—".to_string(),
        (n, total) if total > 1 => tr!("{track} of {count}", track = n, count = total),
        (n, _) => n.to_string(),
    };
    let track = vec![
        (tr!("Title"), t.display_title()),
        (tr!("Artist"), dash(&t.artist)),
        (tr!("Album"), dash(&t.album)),
        (tr!("Album artist"), dash(&t.album_artist)),
        (tr!("Genre"), dash(&t.genre)),
        (tr!("Year"), dash(&t.year)),
        (tr!("Track"), track_no),
        (tr!("Disc"), if t.disc > 0 { t.disc.to_string() } else { "—".into() }),
        (tr!("Duration"), crate::player::fmt_time(t.duration)),
        (tr!("File"), t.path.clone()),
        (tr!("Size"), if t.size > 0 { realhires::fix::fmt_bytes(t.size as f64) } else { "—".into() }),
    ];
    let bits = if t.is_lossy {
        "—".to_string()
    } else if t.is_float {
        tr!("32-bit float").into()
    } else if t.bits > 0 {
        tr!("{n}-bit", n = t.bits)
    } else {
        "—".into()
    };
    let version = crate::audio::ffmpeg_version();
    let decoder = vec![
        (
            tr!("Format"),
            if t.codec.is_empty() {
                "—".into()
            } else {
                let codec = t.codec.to_uppercase();
                if t.is_lossy {
                    tr!("{codec} (lossy)", codec = codec)
                } else {
                    tr!("{codec} (lossless)", codec = codec)
                }
            },
        ),
        (tr!("Sample rate"), khz(t.sample_rate)),
        (tr!("Bit depth"), bits),
        (tr!("Channels"), channels(t.channels)),
        (tr!("Bit rate"), if t.bit_rate > 0 { format!("{} kbps", thousands((t.bit_rate as f64 / 1000.0).round() as i64)) } else { "—".into() }),
        (
            tr!("Decoder"),
            match version.split(" Copyright").next().map(str::trim).filter(|v| !v.is_empty()) {
                Some(v) => format!("FFmpeg ({v})"),
                None => "FFmpeg".into(),
            },
        ),
    ];
    // 2.5: most of the Output rows are controls (`audioinfo.rs` draws them and gives their texts)
    // 2.15 (item 14): the fidelity score at the top of the Output column
    let mut output = vec![(tr!("Fidelity"), crate::audioinfo::fidelity_text(out, t, state, cfg, verdict.map(|v| v.0), measured))];
    output.extend(crate::audioinfo::output_rows(out, state, cfg));
    // the summary is the core's English text
    let check = vec![match verdict {
        Some((v, s)) => {
            (tr!("Verdict"), tr!("{verdict}: {summary}", verdict = crate::style::verdict_label(*v), summary = tr_text(s)))
        }
        None => (tr!("Verdict"), tr!("Not checked yet").into()),
    }];
    vec![(tr!("Track"), track), (tr!("Decoder"), decoder), (tr!("Output"), output), (tr!("Quality check"), check)]
}

/// What Copy copies: every section with its rows.
pub fn copy_text(sections: &[(&'static str, Vec<(&'static str, String)>)]) -> String {
    sections
        .iter()
        .map(|(t, rows)| format!("{t}\n{}", rows.iter().map(|(k, v)| format!("  {k}: {v}")).collect::<Vec<_>>().join("\n")))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Playback info's sections for Copy, with the DSP score under the fidelity score (the phone's
/// card copies the same text as the window).
pub fn info_copy_sections(p: &Player, path: &str, verdict: Option<&(realhires::verdict::Verdict, String)>) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let t = p.lib.track(path).cloned().unwrap_or_else(|| Track { path: path.to_string(), ..Default::default() });
    let n_album = p.lib.album_of(path).map(|a| a.tracks.len()).unwrap_or(0);
    let out = p.engine.info();
    let measured = p.measured_processing();
    let mut sections = info_sections(&t, n_album, out.as_ref(), &p.state, &p.scanner.cfg, verdict, measured.as_ref());
    if let Some((_, rows)) = sections.iter_mut().find(|(title, _)| *title == tr!("Output")) {
        rows.insert(1.min(rows.len()), (tr!("DSP score"), p.dsp_score_text()));
    }
    sections
}

pub fn info_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(info) = &p.info else { return };
    // issue #13 item 9: a phone shows only its card over the player (the user's report of
    // 2026-12-14 on this window as a sheet: "What's this UI, why is it on the bottom"); the
    // card's gear opens Settings → Playback, which holds the output's settings
    if crate::phone::is_phone(ctx) {
        crate::phoneinfo::card(p, ctx, pal);
        return;
    }
    let path = info.path.clone();
    let t = p.lib.track(&path).cloned().unwrap_or_else(|| Track { path: path.clone(), ..Default::default() });
    let out = p.engine.info();
    let verdict = info.verdict.clone();
    // 2.28: the fidelity score takes the equalizer, the DSP chain and the VST plugins off by
    // how much the DSP score measured them to change the sound
    let measured = p.measured_processing();
    // 2.15 (item 14): the DSP score under the fidelity score, at the top of the Output column
    // (2.28: both are drawn as cards above the sections; the rows stay for Copy)
    let sections = info_copy_sections(p, &path, verdict.as_ref());
    let (fidelity_label, dsp_label) = (tr!("Fidelity"), tr!("DSP score"));
    // 2.28 (the user: "improve on playback info UI"): the song, the signal path and the two
    // scores as cards at the top (`infowin.rs`)
    let cfg = p.scanner.cfg.clone();
    let fidelity = crate::audioinfo::fidelity_score(out.as_ref(), &t, &p.state, &cfg, verdict.as_ref().map(|v| v.0), measured.as_ref());
    let facts = crate::audioinfo::path_facts(out.as_ref(), &t, &p.state, &cfg, verdict.as_ref().map(|v| v.0), measured.as_ref()).ok();
    let stages = match (&facts, out.as_ref()) {
        (Some(f), Some(o)) => crate::infowin::stages(f, o),
        _ => vec![],
    };
    let dsp = if p.engine.remote().is_some() { Some(Err(realhires::fidelity::NETWORK.to_string())) } else { p.dsp_score() };
    // 2.5: the Output section, with its controls, and the Quality check at the right; the track and
    // the decoder at the left
    let right = [tr!("Output"), tr!("Quality check")];
    let output_title = right[0];
    // 2.6 (1d): the Track section's genres are links to their pages
    let (genres, track_title, genre_label) = (p.lib.genre_parts(&t.genre), tr!("Track"), tr!("Genre"));
    let mut open_genre: Option<String> = None;
    let mut shown_genres: Vec<(egui::Rect, String)> = vec![];
    // (the header and the signal path stay at the top; the cards and the sections scroll)
    let max_height = (ctx.content_rect().height() - 290.0).clamp(220.0, 560.0);
    let mut open = true;
    // 2.5: what the controls of the Output section were used for, and where they were drawn
    let mut actions: Vec<crate::audioinfo::Action> = vec![];
    let mut rects: Vec<(crate::audioinfo::Control, egui::Rect)> = vec![];
    egui::Window::new(tr!("Playback info"))
        .id(egui::Id::unique("player-playback-info"))
        
        .collapsible(false)
        .resizable(true)
        .default_width(860.0)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .phone_page(ctx, &mut open, tr!("Playback info"))
        .show(ctx, |ui| {
            crate::infowin::header(p, ui, pal, &t);
            if !stages.is_empty() {
                ui.add_space(8.0);
                crate::infowin::signal_path(ui, pal, &stages);
            }
            ui.add_space(8.0);
            let mut section = |ui: &mut egui::Ui, title: &str, rows: &[(&'static str, String)]| {
                ui.label(RichText::new(title).font(look::title(15.0)).color(pal.text));
                ui.add_space(2.0);
                egui::Grid::new(("info", title)).num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                    for (k, v) in rows {
                        if title == output_title && (*k == fidelity_label || *k == dsp_label) {
                            continue; // the cards show them
                        }
                        ui.label(RichText::new(*k).color(pal.secondary));
                        // a row of the Output section may be a control: a menu, a switch or a slider
                        let drawn = if title == output_title { crate::audioinfo::control(p, ui, pal, k, v) } else { None };
                        match drawn {
                            Some((kind, rect, action)) => {
                                rects.push((kind, rect));
                                actions.extend(action);
                            }
                            None if title == track_title && *k == genre_label && !genres.is_empty() => {
                                ui.horizontal_wrapped(|ui| {
                                    let (rects, clicked) = crate::pages::genre_links(ui, &genres, None, pal.text);
                                    let clip = ui.clip_rect();
                                    shown_genres.extend(rects.into_iter().map(|(r, g)| (r.intersect(clip), g)));
                                    open_genre = clicked.or(open_genre.take());
                                });
                            }
                            None => {
                                ui.add(egui::Label::new(RichText::new(v).color(pal.text)).wrap());
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(12.0);
            };
            // issue #13 item 9: on a phone the two columns are one, under each other (the user's
            // report of 2026-12-11: side by side they ran past the screen's edges)
            let columns = if crate::phone::is_phone(ctx) { 1 } else { 2 };
            egui::ScrollArea::vertical().max_height(max_height).show(ui, |ui| {
                ui.columns(columns, |cols| {
                    // 2.28: the two scores as cards at the top of the left column, so the Output
                    // section's controls keep the top of the right one
                    use crate::infowin::{score_card, Card};
                    score_card(&mut cols[0], pal, fidelity_label, Card::fidelity(&fidelity));
                    cols[0].add_space(8.0);
                    score_card(&mut cols[0], pal, dsp_label, Card::dsp(&dsp));
                    cols[0].add_space(12.0);
                    // the decoder under the cards; the Output section, the Quality check and the
                    // track (whose title, artist and album the header shows) at the right
                    let order = [(tr!("Decoder"), 0), (output_title, 1), (right[1], 1), (track_title, 1)];
                    for (name, col) in order {
                        if let Some((t, rows)) = sections.iter().find(|(t, _)| *t == name) {
                            section(&mut cols[col.min(columns - 1)], t, rows);
                        }
                    }
                });
            });
            ui.separator();
            if ui.button(tr!("Copy")).clicked() {
                ui.ctx().copy_text(copy_text(&sections));
            }
        });
    p.audio.rects = rects;
    for a in actions {
        p.info_action(a);
    }
    if let Some(w) = p.info.as_mut() {
        w.genre_links = shown_genres;
    }
    if let Some(g) = open_genre {
        p.open_genre(&g);
    }
    if !open {
        p.info = None;
    }
}

/// The combined response curve, 20 Hz to 20 kHz, ±12 dB.
fn response_plot(ui: &mut egui::Ui, pal: &Palette, state: &eq::EqState) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(8), pal.lcd);
    let x_of = |f: f64| rect.left() + rect.width() * ((f / 20.0).log10() / 3.0) as f32;
    let y_of = |d: f64| rect.center().y - (d.clamp(-14.0, 14.0) / 14.0) as f32 * (rect.height() / 2.0 - 8.0);
    for d in [-12.0, -6.0, 0.0, 6.0, 12.0] {
        let y = y_of(d);
        p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(if d == 0.0 { 1.0 } else { 0.5 }, pal.separator));
        p.text(pos2(rect.left() + 4.0, y - 1.0), Align2::LEFT_BOTTOM, format!("{d:+}"), look::text(9.0), pal.secondary);
    }
    for (f, label) in [(32.0, "32"), (125.0, "125"), (500.0, "500"), (2000.0, "2K"), (8000.0, "8K"), (16000.0, "16K")] {
        let x = x_of(f);
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(0.5, pal.separator));
        p.text(pos2(x + 2.0, rect.bottom() - 2.0), Align2::LEFT_BOTTOM, label, look::text(9.0), pal.secondary);
    }
    let pts: Vec<egui::Pos2> = eq::response(state, eq::RESPONSE_RATE).into_iter().map(|(f, d)| pos2(x_of(f), y_of(d))).collect();
    let color = if state.enabled { pal.accent } else { pal.secondary };
    p.add(Shape::line(pts, Stroke::new(2.0, color)));
}

/// The width of the Equalizer window.  Its rows fit it in every language: the preset row
/// (English needs about 690 px) wraps to a second line when it is wider (2.3; in Japanese it
/// ran past the window's fixed 660 px, so the title bar and its close button ended short of the
/// content).  The Tk window wraps the row at 720 px too (`EqualizerWindow.PRESET_ROW_MAX`).
pub const EQ_WIDTH: f32 = 720.0;

pub(crate) enum EqAction {
    SaveAs,
    Rename(String),
    Delete(String),
    Import,
    Export(String),
}

pub fn eq_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    eq_ui(p, ctx, pal, None);
}

/// Issue #13 item 9: the Equalizer as a page, for a phone's EQ tab (the user's ask of
/// 2026-12-13): the window's whole content under the page's title, scrolling.
pub fn eq_page(p: &mut Player, ui: &mut Ui, pal: &Palette) {
    let ctx = ui.ctx().clone();
    eq_ui(p, &ctx, pal, Some(ui));
}

/// The Equalizer window, or its content drawn into a page's `page` (the EQ tab).
fn eq_ui(p: &mut Player, ctx: &egui::Context, pal: &Palette, page: Option<&mut Ui>) {
    let mut open = true;
    let mut state = p.state.eq.clone();
    let mut tab = p.eq_tab;
    let mine = p.state.matching_eq_preset();
    let label = preset_label(&p.state);
    let presets: Vec<(String, eq::EqState)> = p.state.eq_presets.iter().map(|x| (x.name.clone(), x.eq.clone())).collect();
    let notes = p.eq_notes.clone();
    let bit_perfect = p.scanner.cfg.bit_perfect;
    let own_note = song_eq_note(&p.playing_song_eq());
    let mut action: Option<EqAction> = None;
    // 2.14 (item 7): the output device's pairing
    let device_view = p.device_view();
    let mut device_rects = vec![];
    let mut pairing: Option<(String, String)> = None;
    // issue #13 item 9: the lock (both layouts), and on a phone its own Equalizer (`phoneeq.rs`)
    let mut locked = p.state.eq_locked;
    let phone = crate::phone::is_phone(ctx);
    let output = p.engine.info();
    let mut phone_hits: Vec<(&'static str, egui::Rect)> = vec![];
    let mut no_swipe: Vec<egui::Rect> = vec![];
    let mut body = |ui: &mut Ui| {
            if phone {
                // the song's own equalizer and bit-perfect playback first, as in the window
                if !own_note.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&own_note).color(pal.accent)).wrap());
                    ui.add_space(4.0);
                }
                if bit_perfect {
                    ui.add(egui::Label::new(RichText::new(i18n::tr(realhires::bitperfect::EQ_NOTE)).strong().color(pal.accent)).wrap());
                    ui.add_space(4.0);
                }
                let mut view = crate::phoneeq::EqView {
                    state: &mut state,
                    tab: &mut tab,
                    action: &mut action,
                    locked: &mut locked,
                    mine: &mine,
                    presets: &presets,
                    output: output.as_ref(),
                    device: device_view.device.as_deref(),
                    hits: &mut phone_hits,
                    no_swipe: &mut no_swipe,
                };
                crate::phoneeq::phone_eq(ui, pal, &mut view);
                for n in &notes {
                    ui.label(RichText::new(tr_text(n)).small().color(pal.secondary));
                }
                ui.add_space(12.0);
                ui.label(RichText::new(tr!("This device")).font(crate::look::title(16.0)).color(pal.text));
                ui.add_space(4.0);
                pairing = crate::deviceeq::device_rows(ui, pal, &device_view, &mut device_rects);
                ui.add_space(16.0);
                return ui.min_rect();
            }
            // 2.6 (1e): the song playing has an equalizer of its own
            if !own_note.is_empty() {
                ui.add(egui::Label::new(RichText::new(&own_note).color(pal.accent)).wrap());
                ui.add_space(4.0);
            }
            // presets: the built-in ones (graphic gains) and the user's own (the whole EQ); the
            // row wraps to a second line when it is wider than the window
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("Preset"));
                ui.add_enabled_ui(!locked, |ui| {
                    egui::ComboBox::from_id_salt("eq-all-presets").selected_text(label.clone()).width(170.0).height(440.0).show_ui(ui, |ui| {
                        ui.label(RichText::new(tr!("Built-in")).small().color(pal.secondary));
                        for (name, _) in PRESETS.iter() {
                            if ui.selectable_label(mine.is_empty() && state.preset == *name, i18n::tr(name)).clicked() {
                                state.apply_preset(name);
                                state.graphic_enabled = true;
                                state.enabled = true;
                            }
                        }
                        if !presets.is_empty() {
                            ui.separator();
                            ui.label(RichText::new(tr!("My presets")).small().color(pal.secondary));
                            for (name, st) in &presets {
                                if ui.selectable_label(mine == *name, name).clicked() {
                                    // a preset keeps the equalizer on when it was on
                                    let on = state.enabled;
                                    state = st.clone();
                                    state.enabled = state.enabled || on;
                                }
                            }
                        }
                    });
                });
                if ui.button(tr!("Save as preset…")).clicked() {
                    action = Some(EqAction::SaveAs);
                }
                ui.add_enabled_ui(!mine.is_empty(), |ui| {
                    if ui.button(tr!("Rename…")).clicked() {
                        action = Some(EqAction::Rename(mine.clone()));
                    }
                });
                // Delete…: the preset the equalizer is set to, else a menu of the user's presets
                // (before, it was greyed out unless the EQ matched one exactly, on/off switch included)
                if !mine.is_empty() {
                    if ui.button(tr!("Delete…")).clicked() {
                        action = Some(EqAction::Delete(mine.clone()));
                    }
                } else if presets.is_empty() {
                    ui.add_enabled(false, egui::Button::new(tr!("Delete…")))
                        .on_disabled_hover_text(tr!("You have no presets of your own yet."));
                } else {
                    ui.menu_button(tr!("Delete…"), |ui| {
                        ui.label(RichText::new(tr!("Delete which preset?")).small().color(pal.secondary));
                        for (name, _) in &presets {
                            if ui.button(name).clicked() {
                                action = Some(EqAction::Delete(name.clone()));
                                ui.close();
                            }
                        }
                    });
                }
                if ui
                    .add_enabled(!locked, egui::Button::new(tr!("Import…")))
                    .on_hover_text(tr!("Presets of this app (.json) and Equalizer APO or AutoEQ files (.txt)"))
                    .clicked()
                {
                    action = Some(EqAction::Import);
                }
                if ui
                    .button(tr!("Export…"))
                    .on_hover_text(tr!("As a preset of this app (.json) or as Equalizer APO / AutoEQ text (.txt)"))
                    .clicked()
                {
                    action = Some(EqAction::Export(if mine.is_empty() { state.preset.clone() } else { mine.clone() }));
                }
            });
            for n in &notes {
                // the import notes and errors of the core are English: translated here
                ui.label(RichText::new(tr_text(n)).small().color(pal.secondary));
            }
            ui.add_space(4.0);
            // 2.14 (item 7): the output device and the presets paired with it
            pairing = crate::deviceeq::device_rows(ui, pal, &device_view, &mut device_rects);
            ui.separator();
            if bit_perfect {
                // 2.3: the equalizer works with bit-perfect playback, but the sound is then not bit-perfect
                ui.add(egui::Label::new(RichText::new(i18n::tr(realhires::bitperfect::EQ_NOTE)).strong().color(pal.accent)).wrap());
                ui.add_space(4.0);
            }
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut state.enabled, RichText::new(tr!("Equalizer on")).strong());
                ui.add_space(12.0);
                ui.add_enabled_ui(!locked, |ui| {
                    ui.checkbox(&mut state.prevent_clipping, tr!("Prevent clipping")).on_hover_text(tr!(
                        "Lowers the level by as much as the equalizer raises it at its highest point, so loud passages never clip."
                    ));
                });
                ui.add_space(12.0);
                // issue #13 item 9 (asked for the phone, here too): nothing that changes the sound moves while locked
                ui.checkbox(&mut locked, tr!("Lock the equalizer"))
                    .on_hover_text(tr!("While it is locked, the bands, the pre-amps, the presets and Reset cannot be changed; the equalizer can still be turned on or off."));
            });
            ui.add_space(6.0);
            response_plot(ui, pal, &state);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (i, name) in [tr!("Graphic"), tr!("Parametric")].iter().enumerate() {
                    if ui.add(egui::Button::selectable(tab == i, *name)).clicked() {
                        tab = i;
                    }
                }
            });
            ui.separator();
            ui.add_enabled_ui(state.enabled && !locked, |ui| {
                if tab == 0 {
                    graphic(ui, pal, &mut state);
                } else {
                    parametric(ui, pal, &mut state);
                }
            });
            ui.min_rect()
    };
    let shown = match page {
        Some(ui) => {
            let outer = ui.max_rect();
            ui.label(RichText::new(tr!("Equalizer")).font(crate::look::title(28.0)).color(pal.text));
            ui.add_space(8.0);
            let content = egui::ScrollArea::vertical().id_salt("eq-page").auto_shrink([false, false]).show(ui, |ui| body(ui)).inner;
            Some((outer, content))
        }
        None => egui::Window::new(tr!("Equalizer"))
            .id(egui::Id::unique("player-equalizer"))
            
            .collapsible(false)
            .resizable(false)
            // as wide as its content (EQ_WIDTH, the rows wrap within it) and as tall: the title bar
            // with its close button spans the whole window
            .min_width(EQ_WIDTH)
            .max_width(EQ_WIDTH)
            .min_height(520.0)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .phone_page(ctx, &mut open, tr!("Equalizer"))
            .show(ctx, |ui| body(ui))
            .and_then(|r| r.inner.map(|content| (r.response.rect, content))),
    };
    p.eq_rects = shown;
    p.eq_tab = tab;
    if locked != p.state.eq_locked {
        p.state.eq_locked = locked;
        p.save_state();
    }
    p.phone.hits.extend(phone_hits);
    p.phone.no_swipe.extend(no_swipe);
    p.device_eq.rects = device_rects;
    if let Some((key, choice)) = pairing {
        // the device in use takes its new pairing at once (what the window had is replaced)
        if state != p.state.eq {
            p.state.eq = state.clone();
            p.set_eq();
        }
        p.pair_device(&key, &choice);
        state = p.state.eq.clone();
    }
    // Import…: the system's dialog, or the app's own window on a phone (the file comes back in a later frame)
    let import_clicked = matches!(action, Some(EqAction::Import));
    let imported = crate::folderbrowse::file(ctx, import_clicked, "eq-import", tr!("Equalizer presets"), &["json", "txt"], || {
        crate::filepick::FileDialog::new().add_filter(tr!("Equalizer presets"), &["json", "txt"]).pick_file()
    });
    if let Some(path) = imported {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
        let result = std::fs::read(&path)
            .map_err(|e| tr!("The file could not be read: {e}.", e = e))
            .and_then(|b| p.import_eq_text(&String::from_utf8_lossy(&b), &stem));
        match result {
            Ok(name) => p.eq_notes.insert(0, tr!("Imported as “{name}”.", name = name)),
            Err(e) => p.eq_notes = vec![e],
        }
        state = p.state.eq.clone();
    }
    match action {
        Some(EqAction::SaveAs) => p.ask_name(tr!("Save Equalizer Preset"), tr!("My Preset"), NameAction::SaveEqPreset),
        Some(EqAction::Rename(n)) => p.ask_name(tr!("Rename Preset"), &n.clone(), NameAction::RenameEqPreset(n)),
        Some(EqAction::Delete(n)) => {
            p.eq_delete(Some(n));
        }
        Some(EqAction::Import) => {} // above
        Some(EqAction::Export(name)) => {
            let file = crate::filepick::FileDialog::new()
                .add_filter(tr!("Universal Music Player preset"), &["json"])
                .add_filter("Equalizer APO / AutoEQ", &["txt"])
                .set_file_name(format!("{name}.json"))
                .save_file();
            if let Some(path) = file {
                let apo = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"));
                let text = if apo { eq::export_apo(&name, &state) } else { eq::export_json(&name, &state) };
                p.eq_notes = vec![match std::fs::write(&path, text) {
                    Ok(()) => tr!("Exported to {path}.", path = path.display()),
                    Err(e) => tr!("The preset could not be saved: {e}.", e = e),
                }];
            }
        }
        None => {}
    }
    if state != p.state.eq {
        p.state.eq = state;
        p.set_eq();
    }
    if !open {
        p.eq_open = false;
        p.save_state();
    }
}

fn graphic(ui: &mut egui::Ui, _pal: &Palette, s: &mut eq::EqState) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut s.graphic_enabled, tr!("Use the graphic equalizer"));
    });
    ui.add_space(6.0);
    ui.add_enabled_ui(s.graphic_enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr!("Pre-amp"));
            ui.add(egui::Slider::new(&mut s.graphic_preamp, -12.0..=12.0).suffix(" dB").step_by(0.5));
        });
        ui.add_space(8.0);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.style_mut().visuals.slider_trailing_fill = false;
            for (i, label) in GRAPHIC_LABELS.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(48.0);
                    let r = ui.add(egui::Slider::new(&mut s.gains[i], -12.0..=12.0).vertical().step_by(0.5).show_value(false));
                    if r.changed() {
                        changed = true;
                    }
                    if r.double_clicked() {
                        s.gains[i] = 0.0;
                        changed = true;
                    }
                    r.on_hover_text(tr!("{freq} Hz: {gain} (double-click resets it)", freq = label, gain = db(s.gains[i])));
                    ui.label(RichText::new(*label).small());
                    ui.label(RichText::new(format!("{:+.1}", s.gains[i])).small().weak());
                });
            }
        });
        if changed {
            s.preset = eq::preset_name(&s.gains);
        }
    });
}

fn parametric(ui: &mut egui::Ui, pal: &Palette, s: &mut eq::EqState) {
    ui.checkbox(&mut s.parametric_enabled, tr!("Use the parametric equalizer"));
    ui.add_space(6.0);
    ui.add_enabled_ui(s.parametric_enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr!("Pre-amp"));
            ui.add(egui::Slider::new(&mut s.parametric_preamp, -12.0..=12.0).suffix(" dB").step_by(0.5));
        });
        ui.add_space(6.0);
        let mut remove = None;
        egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| egui::Grid::new("eq-bands").num_columns(7).spacing([10.0, 6.0]).show(ui, |ui| {
            for h in [tr!("On"), tr!("Type"), tr!("Frequency"), tr!("Gain"), "Q", ""] {
                ui.label(RichText::new(h).small().color(pal.secondary));
            }
            ui.end_row();
            for (i, b) in s.bands.iter_mut().enumerate() {
                ui.checkbox(&mut b.on, "");
                let kind = i18n::tr(eq::band_type_label(&b.kind));
                egui::ComboBox::from_id_salt(("band-type", i)).selected_text(kind).width(110.0).show_ui(ui, |ui| {
                    for k in BAND_TYPES {
                        ui.selectable_value(&mut b.kind, k.to_string(), i18n::tr(eq::band_type_label(k)));
                    }
                });
                let speed = b.freq * 0.01;
                ui.add(egui::DragValue::new(&mut b.freq).range(eq::MIN_FREQ..=eq::MAX_FREQ).speed(speed).suffix(" Hz").max_decimals(0));
                let has_gain = eq::has_gain(&b.kind);
                ui.add_enabled(has_gain, egui::DragValue::new(&mut b.gain).range(-12.0..=12.0).speed(0.1).suffix(" dB").max_decimals(1));
                ui.add(egui::DragValue::new(&mut b.q).range(eq::MIN_Q..=eq::MAX_Q).speed(0.01).max_decimals(2));
                if ui.small_button(tr!("Remove")).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        }));
        if let Some(i) = remove {
            s.bands.remove(i);
        }
        ui.add_space(6.0);
        if ui.add_enabled(s.bands.len() < MAX_PARAMETRIC_BANDS, egui::Button::new(tr!("Add band"))).clicked() {
            s.bands.push(Band::default());
        }
    });
    let _ = Color32::WHITE;
}
