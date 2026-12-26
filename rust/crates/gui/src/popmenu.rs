//! APK 1.2: menus that pop out in the phone's style on a phone and stay egui's menus on a
//! computer, from one description (the user's words of 2026-12-14: "EQ'... button options still
//! use desktop UI, use pop out like every other button in APK ver", "Make sure everything is
//! consistent and content of options should be checked").
//!
//! On a phone a menu is a rounded card popping out of its button (or of what a finger holds),
//! rows of an icon and a label, groups parted by a thin line, a sub-menu opening in place under
//! its row (never a menu beside the menu), a tap beside it closing it, as a song's ⋯ does
//! (`phonealbum::phone_song_popup()`). On a computer the same rows are egui's buttons,
//! checkboxes, separators and sub-menus, as before.

use egui::{Id, Response, Ui};

use crate::icons::Icon;
use crate::phonealbum::{menu_caption, menu_line, menu_row_id, menu_tick_row_id, popup_height, POPUP_W};

/// Whether `ui` is a phone's.
fn phone(ui: &Ui) -> bool {
    crate::phone::is_phone(ui.ctx())
}

/// A menu opening on a tap of `resp` (`hold` false: a button such as ⋯) or on a right click or
/// a held finger (`hold` true: a card, a row), holding the rows `add` makes with `item()`,
/// `tick()`, `sep()`, `note()` and `sub()`; a row closes the menu with `ui.close()` itself.
pub fn menu(resp: &Response, hold: bool, add: impl FnOnce(&mut Ui)) {
    let popup = if hold { egui::Popup::context_menu(resp) } else { egui::Popup::menu(resp) };
    show(resp, popup, add);
}

/// `menu()` with egui's popup made by the caller (a computer's menu that stays open on a click
/// inside it, or one opening when its button is held): a phone's keeps its own style.
pub fn show(resp: &Response, popup: egui::Popup<'_>, add: impl FnOnce(&mut Ui)) {
    if !crate::phone::is_phone(&resp.ctx) {
        popup.show(add);
        return;
    }
    let tall = popup_height(resp);
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
        ui.set_width(POPUP_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("pop-menu").max_height(tall).min_scrolled_height(tall).show(ui, add);
    });
}

/// A row: a phone's icon and label, a computer's button. True when chosen.
pub fn item(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> bool {
    if phone(ui) {
        let pal = crate::look::current(ui.ctx());
        let id = ui.scope_id().with(("pop-item", label));
        menu_row_id(ui, &pal, icon, label, enabled, id)
    } else {
        ui.add_enabled(enabled, egui::Button::new(label)).clicked()
    }
}

/// A row that is on or off: a phone's row with a tick at its right while on, a computer's
/// checkbox. Flips `on` and is true when tapped; the menu stays open.
pub fn tick(ui: &mut Ui, icon: Icon, label: &str, on: &mut bool, enabled: bool) -> bool {
    if phone(ui) {
        let pal = crate::look::current(ui.ctx());
        let id = ui.scope_id().with(("pop-tick", label));
        let tapped = menu_tick_row_id(ui, &pal, icon, label, *on, enabled, id);
        if tapped {
            *on = !*on;
        }
        tapped
    } else {
        ui.add_enabled(enabled, egui::Checkbox::new(on, label)).changed()
    }
}

/// One choice among several: a phone's row with a tick while chosen, a computer's radio
/// button. True when tapped.
pub fn choice(ui: &mut Ui, icon: Icon, label: &str, chosen: bool, enabled: bool) -> bool {
    if phone(ui) {
        let pal = crate::look::current(ui.ctx());
        let id = ui.scope_id().with(("pop-choice", label));
        menu_tick_row_id(ui, &pal, icon, label, chosen, enabled, id)
    } else {
        ui.add_enabled(enabled, egui::RadioButton::new(chosen, label)).clicked()
    }
}

/// A line between groups of rows.
pub fn sep(ui: &mut Ui) {
    if phone(ui) {
        let pal = crate::look::current(ui.ctx());
        menu_line(ui, &pal);
    } else {
        ui.separator();
    }
}

/// A small grey heading over a group of rows.
pub fn caption(ui: &mut Ui, text: &str) {
    let pal = crate::look::current(ui.ctx());
    if phone(ui) {
        menu_caption(ui, &pal, text);
    } else {
        ui.label(egui::RichText::new(text).small().color(pal.secondary));
    }
}

/// The menu's title: a phone's small grey heading, a computer's strong label.
pub fn heading(ui: &mut Ui, text: &str) {
    if phone(ui) {
        caption(ui, text);
    } else {
        ui.label(egui::RichText::new(text).strong());
    }
}

/// A grey sentence in the menu (wrapped to its width).
pub fn note(ui: &mut Ui, text: &str) {
    let pal = crate::look::current(ui.ctx());
    if phone(ui) {
        egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 6, bottom: 6 }).show(ui, |ui| {
            // (the menu's rows are justified: the words of a sentence would be drawn apart)
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| ui.label(egui::RichText::new(text).color(pal.secondary)));
        });
    } else {
        ui.label(egui::RichText::new(text).color(pal.secondary));
    }
}

/// A sub-menu: on a phone a row whose tap shows `add`'s rows in place under it (a second tap
/// hides them), on a computer egui's menu beside the menu.
pub fn sub(ui: &mut Ui, icon: Icon, label: &str, add: impl FnOnce(&mut Ui)) {
    if !phone(ui) {
        ui.menu_button(label, add);
        return;
    }
    let pal = crate::look::current(ui.ctx());
    let id: Id = ui.scope_id().with(("pop-sub", label));
    let mut open: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    let arrow = if open { Icon::ChevronUp } else { Icon::ChevronDown };
    let top = ui.cursor().top();
    let right = ui.cursor().left() + ui.available_width();
    if menu_row_id(ui, &pal, icon, label, true, id.with("row")) {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let r = egui::Rect::from_min_size(egui::pos2(right - 30.0, top + 12.0), egui::vec2(18.0, 18.0));
    crate::icons::paint(ui.painter(), r, arrow, pal.secondary);
    if open {
        egui::Frame::new().inner_margin(egui::Margin { left: 14, ..Default::default() }).show(ui, add);
        menu_line(ui, &pal);
    }
}
