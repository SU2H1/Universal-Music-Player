//! Issue #13 item 9, the phone's Equalizer (the user's ask of 2026-12-13: "EQ should look similar
//! to this, allow to rename, export, import eq edit lock etc", with another app's equalizer as a
//! layout idea only).  On a phone the EQ tab, and the Equalizer sheet, show from the top:
//!
//! * a switch between the graphic and the parametric equalizer, and whether that one is used;
//! * the bands as columns: the graphic equalizer's pre-amp and ten sliders across the screen; the
//!   parametric one's pre-amp and a card for each band (its gain slider, On, its type, and knobs
//!   for Q and the frequency), which a finger moves sideways, with Add Band last.  A slider or a
//!   knob follows a finger going up or down (a double tap puts it back), never one going sideways,
//!   and no swipe on them changes the tab;
//! * the response curve, with the parametric bands' points;
//! * the output's format and device;
//! * On / Off, the preset (a tap lists them), the lock (`PlayerState::eq_locked`: the bands, the
//!   pre-amps, the presets and Reset stay as they are until it is opened again) and ⋮ (Save as
//!   Preset…, Rename…, Delete…, Import…, Export…, Prevent clipping, Reset to Flat, the lock).
//!
//! `eqwin.rs` `eq_ui()` calls `phone_eq()` on a phone and adds the notes and the output device's
//! presets under it.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Painter, Rect, Response, Sense, Shape, Stroke, Ui};
use realhires::bitperfect::Format;
use realhires::eq::{self, Band, EqState, BAND_TYPES, GRAPHIC_LABELS, MAX_PARAMETRIC_BANDS, PRESETS};
use realhires::{i18n, tr};

use crate::audio::OutputInfo;
use crate::eqwin::EqAction;
use crate::fullscreen::icon_at;
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::phonealbum::{menu_caption, menu_line, menu_row, menu_row_n, menu_tick_row, popup_height, POPUP_W};

/// The height of the bands' area (points).
pub const BANDS_HEIGHT: f32 = 290.0;
/// A parametric band's card (points across), and the gap between cards.
pub const CARD: f32 = 168.0;
const GAP: f32 = 8.0;
/// How far a finger goes up a knob for its whole range (points).
const KNOB_TRAVEL: f32 = 220.0;
/// A finger must move this far before a control knows whether it goes up or down or sideways
/// (as `phone::sideways()`).
const DECIDE: f32 = 8.0;

/// The hits of the bands (`Phone::hits`), the pre-amp first.
pub const BAND_HITS: [&str; 11] = ["eq_preamp", "eq_band_0", "eq_band_1", "eq_band_2", "eq_band_3", "eq_band_4", "eq_band_5", "eq_band_6", "eq_band_7", "eq_band_8", "eq_band_9"];

/// What the phone's Equalizer reads and changes (`eq_ui()`'s own copies, written back there).
pub(crate) struct EqView<'a> {
    pub state: &'a mut EqState,
    /// 0 graphic, 1 parametric
    pub tab: &'a mut usize,
    pub action: &'a mut Option<EqAction>,
    pub locked: &'a mut bool,
    /// the user's preset the equalizer is set to ("" for none)
    pub mine: &'a str,
    pub presets: &'a [(String, EqState)],
    pub output: Option<&'a OutputInfo>,
    pub device: Option<&'a str>,
    pub hits: &'a mut Vec<(&'static str, Rect)>,
    /// where a sideways swipe moves a control or the cards, not the tab
    pub no_swipe: &'a mut Vec<Rect>,
}

/// "OUTPUT 24 BIT 48 KHZ · USB DAC": what the output device is given, and its name.
pub fn output_text(out: Option<&OutputInfo>, device: Option<&str>) -> String {
    let device = out.map(|o| o.device.as_str()).filter(|d| !d.is_empty()).or(device.filter(|d| !d.is_empty()));
    let Some(o) = out else {
        return match device {
            Some(d) => tr!("Output: {device}", device = d),
            None => tr!("Nothing is playing").to_string(),
        };
    };
    let bits = match o.sample_format {
        Format::I16 => tr!("{n} BIT", n = 16),
        Format::I24 => tr!("{n} BIT", n = 24),
        Format::I32 => tr!("{n} BIT", n = 32),
        Format::F32 => tr!("{n} BIT FLOAT", n = 32),
    };
    let rate = tr!("{n} KHZ", n = realhires::pyfmt::g(o.rate as f64 / 1000.0));
    let format = tr!("OUTPUT {bits} {rate}", bits = bits, rate = rate);
    match device {
        Some(d) => format!("{format} · {d}"),
        None => format,
    }
}

/// "1 kHz", "250 Hz": a band's frequency on its knob.
pub fn freq_text(f: f64) -> String {
    if f >= 1000.0 {
        let k = f / 1000.0;
        let shown = if k >= 10.0 { format!("{k:.0}") } else { format!("{k:.1}").trim_end_matches(".0").to_string() };
        format!("{shown} kHz")
    } else {
        format!("{f:.0} Hz")
    }
}

/// A short type name for a band's button ("Peak", "Low shelf").
fn type_text(kind: &str) -> String {
    i18n::tr(eq::band_type_label(kind)).to_string()
}

/// How far a finger went up (points) this frame on a control, once its drag is known to go up or
/// down; 0 while it goes sideways (the cards move then) or before that is known.
fn vertical_drag(ui: &Ui, r: &Response) -> f32 {
    let id = r.id.with("phone-eq-vertical");
    if r.drag_started() {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    if !r.dragged() {
        return 0.0;
    }
    match ui.data(|d| d.get_temp::<bool>(id)) {
        Some(true) => -r.drag_delta().y,
        Some(false) => 0.0,
        None => {
            let (Some(origin), Some(now)) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos())) else { return 0.0 };
            let moved = now - origin;
            if moved.length() < DECIDE {
                return 0.0;
            }
            let up = moved.y.abs() > moved.x.abs();
            ui.data_mut(|d| d.insert_temp(id, up));
            if up {
                -moved.y
            } else {
                0.0
            }
        }
    }
}

/// A value moved by a finger: kept unrounded while the finger is down (so small moves add up),
/// shown and stored in steps of `step`.
fn moved_value(ui: &Ui, r: &Response, v: &mut f64, by: f64, lo: f64, hi: f64, step: f64) -> bool {
    let id = r.id.with("phone-eq-raw");
    if r.drag_started() {
        ui.data_mut(|d| d.insert_temp(id, *v));
    }
    if by == 0.0 {
        return false;
    }
    let raw: f64 = ui.data(|d| d.get_temp(id)).unwrap_or(*v);
    let raw = (raw + by).clamp(lo, hi);
    ui.data_mut(|d| d.insert_temp(id, raw));
    let shown = if step > 0.0 { (raw / step).round() * step } else { raw };
    let changed = (shown - *v).abs() > 1e-9;
    *v = shown;
    changed
}

/// A tall slider in `rect` (gain or pre-amp, -12 to +12 dB, steps of 0.5 dB): a finger going up or
/// down moves it, a double tap puts it at 0 dB.  True when the value changed.
fn vslider(ui: &mut Ui, pal: &Palette, painter: &Painter, rect: Rect, clip: Rect, id: egui::Id, v: &mut f64, enabled: bool) -> bool {
    let (lo, hi) = (-12.0, 12.0);
    let r = ui.interact(rect.intersect(clip), id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let track = Rect::from_center_size(rect.center(), vec2(4.0, (rect.height() - 20.0).max(20.0)));
    let mut changed = false;
    if enabled {
        let up = vertical_drag(ui, &r);
        changed |= moved_value(ui, &r, v, up as f64 * (hi - lo) / track.height() as f64, lo, hi, 0.5);
        if r.double_clicked() && *v != 0.0 {
            *v = 0.0;
            changed = true;
        }
    }
    let y_of = |x: f64| track.bottom() - ((x - lo) / (hi - lo)) as f32 * track.height();
    let colour = if enabled { pal.accent } else { pal.disabled };
    painter.rect_filled(track, CornerRadius::same(2), pal.separator);
    let (a, b) = (y_of(0.0), y_of(*v));
    painter.rect_filled(Rect::from_x_y_ranges(track.x_range(), a.min(b)..=a.max(b)), CornerRadius::same(2), colour);
    for d in [-12.0, 0.0, 12.0] {
        let y = y_of(d);
        painter.line_segment([pos2(track.left() - 6.0, y), pos2(track.left() - 3.0, y)], Stroke::new(1.0, pal.secondary));
    }
    let w = (rect.width() - 6.0).clamp(18.0, 30.0);
    let thumb = Rect::from_center_size(pos2(rect.center().x, b), vec2(w, 14.0));
    let fill = if r.dragged() || r.is_pointer_button_down_on() { pal.accent } else if enabled { pal.text } else { pal.disabled };
    painter.rect_filled(thumb, CornerRadius::same(7), fill);
    painter.line_segment([pos2(thumb.center().x - w * 0.25, b), pos2(thumb.center().x + w * 0.25, b)], Stroke::new(1.5, pal.bg));
    changed
}

/// A round knob of `radius` at `centre` for a value from `lo` to `hi` (on a log scale when `log`):
/// a finger going up turns it up, a double tap puts it at `default`.  True when it changed.
#[allow(clippy::too_many_arguments)]
fn knob(ui: &mut Ui, pal: &Palette, painter: &Painter, centre: egui::Pos2, radius: f32, clip: Rect, id: egui::Id, v: &mut f64, lo: f64, hi: f64, log: bool, default: f64, step: f64, enabled: bool) -> bool {
    let rect = Rect::from_center_size(centre, egui::Vec2::splat(radius * 2.0));
    let r = ui.interact(rect.intersect(clip), id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let frac_of = |x: f64| if log { (x / lo).ln() / (hi / lo).ln() } else { (x - lo) / (hi - lo) };
    let value_of = |t: f64| if log { lo * (hi / lo).powf(t.clamp(0.0, 1.0)) } else { lo + (hi - lo) * t.clamp(0.0, 1.0) };
    let mut changed = false;
    if enabled {
        let up = vertical_drag(ui, &r);
        let mut t = frac_of(*v);
        if moved_value(ui, &r, &mut t, up as f64 / KNOB_TRAVEL as f64, 0.0, 1.0, 0.0) {
            let nv = value_of(t);
            let nv = if step > 0.0 { (nv / step).round() * step } else { nv };
            let nv = nv.clamp(lo, hi);
            changed = (nv - *v).abs() > 1e-9;
            *v = nv;
        }
        if r.double_clicked() && *v != default {
            *v = default;
            changed = true;
        }
    }
    // the knob, its 270° track, the part up to its value, and its pointer
    painter.circle_filled(centre, radius, pal.bg);
    painter.circle_stroke(centre, radius, Stroke::new(1.0, pal.separator));
    let arc = |from: f32, to: f32, rr: f32| -> Vec<egui::Pos2> {
        let n = 24;
        (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).map(|a| centre + vec2(a.sin(), -a.cos()) * rr).collect()
    };
    let start = -135f32.to_radians();
    let end = 135f32.to_radians();
    let at = start + (end - start) * frac_of(*v).clamp(0.0, 1.0) as f32;
    let ring = radius - 5.0;
    painter.add(Shape::line(arc(start, end, ring), Stroke::new(3.0, pal.separator)));
    let colour = if enabled { pal.accent } else { pal.disabled };
    painter.add(Shape::line(arc(start, at, ring), Stroke::new(3.0, colour)));
    let tip = centre + vec2(at.sin(), -at.cos()) * (ring - 9.0);
    painter.circle_filled(tip, 3.5, if enabled { pal.text } else { pal.disabled });
    changed
}

/// A pill button of `rect` (On / Off, the band's On, its type): `on` fills it.
fn pill(ui: &mut Ui, pal: &Palette, painter: &Painter, rect: Rect, clip: Rect, id: egui::Id, text: &str, on: bool, enabled: bool) -> Response {
    let r = ui.interact(rect.intersect(clip), id, if enabled { Sense::click() } else { Sense::hover() });
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    if on {
        painter.rect_filled(rect, radius, if enabled { pal.accent } else { pal.disabled });
    } else {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, if r.hovered() { pal.text } else { pal.secondary }), egui::StrokeKind::Inside);
    }
    let colour = if on { Color32::WHITE } else if enabled { pal.text } else { pal.disabled };
    let g = crate::pages::elided(ui, text, look::text(13.0), colour, rect.width() - 10.0);
    painter.galley(rect.center() - g.size() / 2.0, g, colour);
    r
}

/// The phone's Equalizer, from the switch to the row of On, the preset, the lock and ⋮.
pub(crate) fn phone_eq(ui: &mut Ui, pal: &Palette, v: &mut EqView) {
    let locked = *v.locked;
    // ---- the switch between the two equalizers
    let (sw, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    ui.painter().rect_filled(sw, CornerRadius::same(20), pal.sidebar);
    let half = sw.width() / 2.0;
    for (i, (name, hit)) in [(tr!("Graphic"), "eq_tab_graphic"), (tr!("Parametric"), "eq_tab_parametric")].into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(sw.left() + half * i as f32, sw.top()), vec2(half, sw.height())).shrink(3.0);
        let resp = ui.interact(r, ui.scope_id().with(("phone-eq-tab", i)), Sense::click());
        let chosen = *v.tab == i;
        if chosen {
            ui.painter().rect_filled(r, CornerRadius::same(17), pal.accent);
        }
        let used = if i == 0 { v.state.graphic_enabled } else { v.state.parametric_enabled };
        let colour = if chosen { Color32::WHITE } else { pal.text };
        let g = crate::pages::elided(ui, name, look::title(14.0), colour, r.width() - 24.0);
        let pos = r.center() - g.size() / 2.0;
        let dot = pos2(pos.x + g.size().x + 8.0, r.center().y);
        ui.painter().galley(pos, g, colour);
        if used {
            // a dot: this equalizer is in use
            ui.painter().circle_filled(dot, 3.0, if chosen { Color32::WHITE } else { pal.accent });
        }
        v.hits.push((hit, r));
        if resp.clicked() {
            *v.tab = i;
        }
    }
    ui.add_space(8.0);
    ui.add_enabled_ui(!locked, |ui| {
        if *v.tab == 0 {
            ui.checkbox(&mut v.state.graphic_enabled, tr!("Use the graphic equalizer"));
        } else {
            ui.checkbox(&mut v.state.parametric_enabled, tr!("Use the parametric equalizer"));
        }
    });
    ui.add_space(4.0);
    // ---- the bands
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), BANDS_HEIGHT), Sense::hover());
    v.no_swipe.push(area);
    let painter = ui.painter_at(area);
    if *v.tab == 0 {
        graphic(ui, pal, &painter, area, v, locked);
    } else {
        parametric(ui, pal, &painter, area, v, locked);
    }
    ui.add_space(8.0);
    // ---- the response curve
    curve(ui, pal, v);
    ui.add_space(8.0);
    // ---- the output
    let text = output_text(v.output, v.device);
    let g = crate::pages::elided(ui, &text, look::title(11.5), pal.secondary, ui.available_width() - 24.0);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let pill_rect = Rect::from_center_size(line.center(), vec2(g.size().x + 20.0, 24.0));
    ui.painter().rect_filled(pill_rect, CornerRadius::same(12), pal.sidebar);
    ui.painter().galley(pill_rect.center() - g.size() / 2.0, g, pal.secondary);
    ui.add_space(10.0);
    // ---- On / Off, the preset, the lock, ⋮
    controls(ui, pal, v);
}

fn graphic(ui: &mut Ui, pal: &Palette, painter: &Painter, area: Rect, v: &mut EqView, locked: bool) {
    let enabled = !locked && v.state.graphic_enabled;
    let pre_w = 52.0;
    let col = (area.width() - pre_w) / 10.0;
    let column = |x: f32, w: f32| Rect::from_min_size(pos2(x, area.top()), vec2(w, area.height()));
    let mut changed = false;
    let cols: Vec<Rect> = std::iter::once(column(area.left(), pre_w)).chain((0..10).map(|i| column(area.left() + pre_w + col * i as f32, col))).collect();
    for (i, c) in cols.iter().enumerate() {
        let slider = Rect::from_min_max(pos2(c.left(), c.top() + 18.0), pos2(c.right(), c.bottom() - 20.0));
        let value = if i == 0 { &mut v.state.graphic_preamp } else { &mut v.state.gains[i - 1] };
        let moved = vslider(ui, pal, painter, slider, area, ui.scope_id().with(("phone-eq-graphic", i)), value, enabled);
        if moved && i > 0 {
            changed = true;
        }
        let shown = format!("{:+.1}", *value);
        painter.text(pos2(c.center().x, c.top() + 2.0), Align2::CENTER_TOP, shown, look::text(10.0), pal.secondary);
        let label = if i == 0 { tr!("Pre-amp").to_string() } else { GRAPHIC_LABELS[i - 1].to_string() };
        painter.text(pos2(c.center().x, c.bottom() - 2.0), Align2::CENTER_BOTTOM, label, look::text(if i == 0 { 10.0 } else { 11.0 }), pal.text);
        v.hits.push((BAND_HITS[i], slider));
    }
    if changed {
        v.state.preset = eq::preset_name(&v.state.gains);
    }
}

fn parametric(ui: &mut Ui, pal: &Palette, painter: &Painter, area: Rect, v: &mut EqView, locked: bool) {
    // APK 1.2: every band there from the start, flat (the user's word of 2026-12-14: "Parametric
    // EQ should already have all bands default"), instead of one band to add to
    if !locked && v.state.parametric_untouched() {
        v.state.bands = eq::full_bands();
    }
    let enabled = !locked && v.state.parametric_enabled;
    let pre_w = 56.0;
    let n = v.state.bands.len();
    let can_add = n < MAX_PARAMETRIC_BANDS && !locked;
    let content = pre_w + GAP + n as f32 * (CARD + GAP) + if can_add { 110.0 } else { 0.0 };
    let offset = crate::phone::sideways(ui, ui.scope_id().with("phone-eq-cards"), area, content, None, v.no_swipe);
    // the pre-amp stays at the left; the cards move under it
    let pre = Rect::from_min_size(area.min, vec2(pre_w, area.height()));
    let cards_clip = Rect::from_min_max(pos2(pre.right() + 2.0, area.top()), area.max);
    let cards_painter = painter.with_clip_rect(cards_clip);
    let sel_id = egui::Id::new("phone-eq-selected-band");
    let mut selected: usize = ui.data(|d| d.get_temp(sel_id)).unwrap_or(0);
    let mut remove = None;
    for i in 0..n {
        let x = pre.right() + GAP + i as f32 * (CARD + GAP) - offset;
        let card = Rect::from_min_size(pos2(x, area.top()), vec2(CARD, area.height()));
        if !card.intersects(cards_clip) {
            continue;
        }
        let back = ui.interact(card.intersect(cards_clip), ui.scope_id().with(("phone-eq-card", i)), Sense::click());
        if back.clicked() {
            selected = i;
        }
        let fill = if selected == i { pal.accent.gamma_multiply(0.22) } else { pal.sidebar };
        cards_painter.rect_filled(card, CornerRadius::same(14), fill);
        if i + 1 < BAND_HITS.len() {
            v.hits.push((BAND_HITS[i + 1], card));
        }
        let b: &mut Band = &mut v.state.bands[i];
        let on_band = enabled && b.on;
        // the gain slider at the left of the card
        let gain_col = Rect::from_min_size(card.min + vec2(4.0, 0.0), vec2(44.0, card.height()));
        let has_gain = eq::has_gain(&b.kind);
        let slider = Rect::from_min_max(pos2(gain_col.left(), gain_col.top() + 22.0), pos2(gain_col.right(), gain_col.bottom() - 22.0));
        if vslider(ui, pal, &cards_painter, slider, cards_clip, ui.scope_id().with(("phone-eq-gain", i)), &mut b.gain, on_band && has_gain) {
            selected = i;
        }
        cards_painter.text(pos2(gain_col.center().x, gain_col.top() + 6.0), Align2::CENTER_TOP, format!("{:+.1}", b.gain), look::text(10.0), pal.secondary);
        cards_painter.text(pos2(gain_col.center().x, gain_col.bottom() - 6.0), Align2::CENTER_BOTTOM, tr!("Gain"), look::text(11.0), pal.text);
        // the right of the card: On and ×, the type, Q and the frequency
        let right = Rect::from_min_max(pos2(gain_col.right() + 6.0, card.top() + 8.0), pos2(card.right() - 8.0, card.bottom() - 8.0));
        let on_rect = Rect::from_min_size(right.min, vec2(right.width() - 34.0, 26.0));
        if pill(ui, pal, &cards_painter, on_rect, cards_clip, ui.scope_id().with(("phone-eq-on", i)), if b.on { tr!("On") } else { tr!("Off") }, b.on, enabled).clicked() {
            b.on = !b.on;
            selected = i;
        }
        let x_rect = Rect::from_min_size(pos2(right.right() - 28.0, right.top() - 1.0), vec2(28.0, 28.0));
        if x_rect.intersects(cards_clip) {
            let r = icon_at(ui, x_rect.intersect(cards_clip), Icon::Close, false, !locked && n > 1, tr!("Remove"), &format!("phone-eq-remove-{i}"));
            if r.clicked() {
                remove = Some(i);
            }
        }
        let type_rect = Rect::from_min_size(pos2(right.left(), on_rect.bottom() + 8.0), vec2(right.width(), 26.0));
        let tr_resp = pill(ui, pal, &cards_painter, type_rect, cards_clip, ui.scope_id().with(("phone-eq-type", i)), &type_text(&b.kind), false, !locked);
        // the band's type pops out as the phone's other menus do (the user's word of 2026-12-14)
        let tall = popup_height(&tr_resp);
        egui::Popup::menu(&tr_resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
            ui.set_width(POPUP_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt(("phone-eq-type-menu", i)).max_height(tall).show(ui, |ui| {
                for (j, k) in BAND_TYPES.iter().enumerate() {
                    if menu_tick_row(ui, pal, Icon::Equalizer, i18n::tr(eq::band_type_label(k)), b.kind == *k, true, ("eq_band_type", j)) {
                        b.kind = k.to_string();
                        ui.close();
                    }
                }
            });
        });
        let radius = 25.0;
        let q_centre = pos2(right.center().x, type_rect.bottom() + 14.0 + radius);
        if knob(ui, pal, &cards_painter, q_centre, radius, cards_clip, ui.scope_id().with(("phone-eq-q", i)), &mut b.q, eq::MIN_Q, eq::MAX_Q, true, 1.0, 0.01, on_band) {
            selected = i;
        }
        cards_painter.text(pos2(right.center().x, q_centre.y + radius + 3.0), Align2::CENTER_TOP, format!("Q {:.2}", b.q), look::text(11.0), pal.text);
        let f_centre = pos2(right.center().x, q_centre.y + radius * 2.0 + 30.0);
        if knob(ui, pal, &cards_painter, f_centre, radius, cards_clip, ui.scope_id().with(("phone-eq-freq", i)), &mut b.freq, eq::MIN_FREQ, eq::MAX_FREQ, true, 1000.0, 1.0, on_band) {
            selected = i;
        }
        cards_painter.text(pos2(right.center().x, f_centre.y + radius + 3.0), Align2::CENTER_TOP, freq_text(b.freq), look::text(11.0), pal.text);
    }
    if can_add {
        let x = pre.right() + GAP + n as f32 * (CARD + GAP) - offset;
        let add = Rect::from_min_size(pos2(x, area.top()), vec2(100.0, area.height()));
        if add.intersects(cards_clip) {
            let r = ui.interact(add.intersect(cards_clip), ui.scope_id().with("phone-eq-add"), Sense::click());
            cards_painter.rect_stroke(add, CornerRadius::same(14), Stroke::new(1.0, if r.hovered() { pal.text } else { pal.secondary }), egui::StrokeKind::Inside);
            crate::icons::paint(&cards_painter, Rect::from_center_size(add.center() - vec2(0.0, 14.0), egui::Vec2::splat(30.0)), Icon::Plus, pal.text);
            cards_painter.text(add.center() + vec2(0.0, 14.0), Align2::CENTER_TOP, tr!("Add band"), look::text(12.0), pal.text);
            v.hits.push(("eq_add_band", add));
            if r.clicked() {
                v.state.bands.push(Band::default());
                selected = v.state.bands.len() - 1;
            }
        }
    }
    if let Some(i) = remove {
        v.state.bands.remove(i);
        selected = selected.min(v.state.bands.len().saturating_sub(1));
    }
    ui.data_mut(|d| d.insert_temp(sel_id, selected));
    // the pre-amp, over the cards' left edge
    painter.rect_filled(pre, CornerRadius::same(14), pal.sidebar);
    let slider = Rect::from_min_max(pos2(pre.left(), pre.top() + 22.0), pos2(pre.right(), pre.bottom() - 22.0));
    vslider(ui, pal, painter, slider, area, ui.scope_id().with("phone-eq-param-preamp"), &mut v.state.parametric_preamp, enabled);
    painter.text(pos2(pre.center().x, pre.top() + 6.0), Align2::CENTER_TOP, format!("{:+.1}", v.state.parametric_preamp), look::text(10.0), pal.secondary);
    painter.text(pos2(pre.center().x, pre.bottom() - 6.0), Align2::CENTER_BOTTOM, tr!("Pre-amp"), look::text(10.0), pal.text);
    v.hits.push((BAND_HITS[0], slider));
}

/// The response curve over a strip, filled to 0 dB, with the parametric bands' points.
fn curve(ui: &mut Ui, pal: &Palette, v: &mut EqView) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 78.0), Sense::hover());
    v.hits.push(("eq_curve", rect));
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(12), pal.sidebar);
    let x_of = |f: f64| rect.left() + rect.width() * ((f / 20.0).log10() / 3.0) as f32;
    let y_of = |d: f64| rect.center().y - (d.clamp(-14.0, 14.0) / 14.0) as f32 * (rect.height() / 2.0 - 6.0);
    let zero = y_of(0.0);
    p.line_segment([pos2(rect.left(), zero), pos2(rect.right(), zero)], Stroke::new(0.5, pal.separator));
    let pts: Vec<egui::Pos2> = eq::response(v.state, eq::RESPONSE_RATE).into_iter().map(|(f, d)| pos2(x_of(f), y_of(d))).collect();
    let colour = if v.state.enabled { pal.accent } else { pal.secondary };
    let mut mesh = egui::Mesh::default();
    let fill = colour.gamma_multiply(0.25);
    for w in pts.windows(2) {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], fill);
        mesh.colored_vertex(pos2(w[0].x, zero), fill);
        mesh.colored_vertex(w[1], fill);
        mesh.colored_vertex(pos2(w[1].x, zero), fill);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 2, base + 1, base + 3);
    }
    p.add(Shape::mesh(mesh));
    p.add(Shape::line(pts, Stroke::new(2.0, colour)));
    if *v.tab == 1 && v.state.parametric_enabled {
        let selected: usize = ui.data(|d| d.get_temp(egui::Id::new("phone-eq-selected-band"))).unwrap_or(0);
        for (i, b) in v.state.bands.iter().enumerate() {
            let at = pos2(x_of(b.freq), y_of(if eq::has_gain(&b.kind) { b.gain } else { 0.0 }));
            let r = if i == selected { 6.0 } else { 4.0 };
            p.circle_filled(at, r, if b.on { colour } else { pal.secondary });
            p.circle_stroke(at, r, Stroke::new(1.0, pal.bg));
        }
    }
}

/// On / Off, the preset (a tap lists them), the lock and ⋮.
fn controls(ui: &mut Ui, pal: &Palette, v: &mut EqView) {
    let locked = *v.locked;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let painter = ui.painter().clone();
    let on = Rect::from_min_size(row.min + vec2(0.0, 3.0), vec2(66.0, 34.0));
    if pill(ui, pal, &painter, on, row, ui.scope_id().with("phone-eq-on-off"), if v.state.enabled { tr!("On") } else { tr!("Off") }, v.state.enabled, true).clicked() {
        v.state.enabled = !v.state.enabled;
    }
    v.hits.push(("eq_on", on));
    let more = Rect::from_min_size(pos2(row.right() - 40.0, row.top()), vec2(40.0, 40.0));
    let lock = more.translate(vec2(-44.0, 0.0));
    let preset = Rect::from_min_max(pos2(on.right() + 8.0, on.top()), pos2(lock.left() - 6.0, on.bottom()));
    // the preset: its name, a tap lists the built-in ones and the user's own
    let shown = if !v.mine.is_empty() { v.mine.to_string() } else { crate::eqwin::preset_shown(&v.state.preset).to_string() };
    let r = pill(ui, pal, &painter, preset, row, ui.scope_id().with("phone-eq-preset"), &format!("{shown} ▾"), false, !locked);
    v.hits.push(("eq_preset", preset));
    let r = if locked { r.on_hover_text(tr!("The equalizer is locked")) } else { r };
    // the presets pop out as the phone's other menus do (the user's word of 2026-12-14)
    let tall = popup_height(&r);
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
        ui.set_width(POPUP_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("phone-eq-presets").max_height(tall).show(ui, |ui| {
            menu_caption(ui, pal, tr!("Built-in"));
            for (j, (name, _)) in PRESETS.iter().enumerate() {
                if menu_tick_row(ui, pal, Icon::Equalizer, i18n::tr(name), v.mine.is_empty() && v.state.preset == *name, true, ("eq_builtin", j)) {
                    v.state.apply_preset(name);
                    v.state.graphic_enabled = true;
                    v.state.enabled = true;
                    ui.close();
                }
            }
            if !v.presets.is_empty() {
                menu_line(ui, pal);
                menu_caption(ui, pal, tr!("My presets"));
                for (j, (name, st)) in v.presets.iter().enumerate() {
                    if menu_tick_row(ui, pal, Icon::Equalizer, name, v.mine == name, true, ("eq_mine", j)) {
                        let was_on = v.state.enabled;
                        *v.state = st.clone();
                        v.state.enabled = v.state.enabled || was_on;
                        ui.close();
                    }
                }
            }
        });
    });
    // the lock
    let tip = if locked { tr!("Unlock the equalizer") } else { tr!("Lock the equalizer, so that nothing in it moves by mistake") };
    let r = icon_at(ui, lock, if locked { Icon::Lock } else { Icon::Unlock }, locked, true, tip, "phone-eq-lock");
    v.hits.push(("eq_lock", lock));
    if r.clicked() {
        *v.locked = !locked;
    }
    // ⋮: the presets' actions, Prevent clipping, Reset to Flat, the lock
    let r = icon_at(ui, more, Icon::More, false, true, tr!("More"), "phone-eq-more");
    v.hits.push(("eq_more", more));
    let mine = v.mine.to_string();
    // the rows pop out as every other menu of the phone does (the user's word of 2026-12-14:
    // "EQ'... button options still use desktop UI, use pop out like every other button"); Delete…
    // with no preset of one's own chosen lists them in place, as a song's More does
    let deleting = ui.scope_id().with("phone-eq-more-delete");
    if r.clicked() {
        ui.data_mut(|d| d.insert_temp(deleting, false));
    }
    let tall = popup_height(&r);
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
        ui.set_width(POPUP_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("phone-eq-more").max_height(tall).show(ui, |ui| {
            if ui.data(|d| d.get_temp(deleting)).unwrap_or(false) {
                menu_caption(ui, pal, tr!("Delete which preset?"));
                for (j, (name, _)) in v.presets.iter().enumerate() {
                    if menu_row_n(ui, pal, Icon::Trash, name, true, ("eq_delete_which", j)) {
                        *v.action = Some(EqAction::Delete(name.clone()));
                        ui.close();
                    }
                }
                return;
            }
            if menu_row(ui, pal, Icon::Plus, tr!("Save as preset…"), true, "eq_save_as") {
                *v.action = Some(EqAction::SaveAs);
                ui.close();
            }
            // greyed while no preset of one's own is chosen (or there is none to delete)
            if menu_row(ui, pal, Icon::Note, tr!("Rename…"), !mine.is_empty(), "eq_rename") {
                *v.action = Some(EqAction::Rename(mine.clone()));
                ui.close();
            }
            if menu_row(ui, pal, Icon::Trash, tr!("Delete…"), !mine.is_empty() || !v.presets.is_empty(), "eq_delete") {
                if mine.is_empty() {
                    ui.data_mut(|d| d.insert_temp(deleting, true));
                } else {
                    *v.action = Some(EqAction::Delete(mine.clone()));
                    ui.close();
                }
            }
            if menu_row(ui, pal, Icon::Folder, tr!("Import…"), !locked, "eq_import") {
                *v.action = Some(EqAction::Import);
                ui.close();
            }
            if menu_row(ui, pal, Icon::Folder, tr!("Export…"), true, "eq_export") {
                *v.action = Some(EqAction::Export(if mine.is_empty() { v.state.preset.clone() } else { mine.clone() }));
                ui.close();
            }
            menu_line(ui, pal);
            if menu_tick_row(ui, pal, Icon::Speaker, tr!("Prevent clipping"), v.state.prevent_clipping, !locked, ("eq_prevent_clipping", 0)) {
                v.state.prevent_clipping = !v.state.prevent_clipping;
            }
            if menu_row(ui, pal, Icon::Refresh, tr!("Reset to Flat"), !locked, "eq_reset") {
                reset(v.state, *v.tab);
                ui.close();
            }
            if menu_tick_row(ui, pal, Icon::Lock, tr!("Lock the equalizer"), locked, true, ("eq_lock_row", 0)) {
                *v.locked = !locked;
            }
        });
    });
}

/// Reset to Flat: the graphic equalizer's gains and pre-amp (tab 0), or the parametric bands'
/// gains and pre-amp (tab 1; the bands stay).
pub fn reset(s: &mut EqState, tab: usize) {
    if tab == 0 {
        s.apply_preset("Flat");
        s.graphic_preamp = 0.0;
    } else {
        for b in &mut s.bands {
            b.gain = 0.0;
        }
        s.parametric_preamp = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_line_and_the_knobs_texts() {
        i18n::set_thread_language("English");
        assert_eq!(freq_text(1000.0), "1 kHz");
        assert_eq!(freq_text(2500.0), "2.5 kHz");
        assert_eq!(freq_text(16000.0), "16 kHz");
        assert_eq!(freq_text(250.0), "250 Hz");
        assert_eq!(output_text(None, None), "Nothing is playing");
        assert_eq!(output_text(None, Some("USB DAC")), "Output: USB DAC");
        let out = OutputInfo { device: "USB DAC".into(), rate: 48000, sample_format: Format::I24, ..Default::default() };
        assert_eq!(output_text(Some(&out), None), "OUTPUT 24 BIT 48 KHZ · USB DAC");
        let out = OutputInfo { device: String::new(), rate: 44100, sample_format: Format::F32, ..Default::default() };
        assert_eq!(output_text(Some(&out), Some("Speaker")), "OUTPUT 32 BIT FLOAT 44.1 KHZ · Speaker");
    }

    #[test]
    fn reset_to_flat_resets_the_equalizer_shown() {
        let mut s = EqState { gains: [3.0; 10], graphic_preamp: -2.0, parametric_preamp: 4.0, ..Default::default() };
        s.bands = vec![Band { gain: 5.0, freq: 300.0, ..Default::default() }, Band { gain: -3.0, ..Default::default() }];
        reset(&mut s, 1);
        assert!(s.bands.len() == 2 && s.bands.iter().all(|b| b.gain == 0.0) && s.parametric_preamp == 0.0 && s.bands[0].freq == 300.0);
        assert_eq!(s.gains, [3.0; 10], "the graphic equalizer stays");
        reset(&mut s, 0);
        assert!(s.gains.iter().all(|g| *g == 0.0) && s.graphic_preamp == 0.0 && s.preset == "Flat");
    }
}
