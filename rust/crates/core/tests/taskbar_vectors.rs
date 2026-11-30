//! The Windows taskbar's buttons (2.5) against Python's answers
//! (`rust/tools/gen_taskbar_vectors.py` → `python_taskbar.json`): the buttons for each
//! state, decoded WM_COMMAND parameters, icon sizes, the icons' pixels (so both apps
//! draw the same), tooltips as `THUMBBUTTON.szTip` and the light-taskbar value.

use realhires::json::{self, Value};
use realhires::taskbar::{self, Action, Icon};
use sha1::{Digest, Sha1};

fn load() -> Value {
    let path = format!("{}/tests/python_taskbar.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn int(v: &Value, key: &str) -> i64 {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_i64().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_bool().unwrap()
}

fn sha1_hex(data: &[u8]) -> String {
    Sha1::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn icon(name: &str) -> Icon {
    Icon::ALL.into_iter().find(|i| i.key() == name).unwrap_or_else(|| panic!("icon {name}"))
}

#[test]
fn ids_and_buttons_are_pythons() {
    let v = load();
    let ids = v.get("ids").unwrap();
    for a in Action::ALL {
        assert_eq!(int(ids, a.key()), a.id() as i64, "{a:?}");
    }
    assert_eq!(int(&v, "thbn_clicked"), taskbar::THBN_CLICKED as i64);
    for case in arr(&v, "buttons") {
        let got = taskbar::buttons(flag(case, "has"), flag(case, "playing"));
        let want = arr(case, "out");
        assert_eq!(want.len(), 3);
        for (b, w) in got.iter().zip(want) {
            assert_eq!(b.action.key(), text(w, "action"));
            assert_eq!(b.id as i64, int(w, "id"));
            assert_eq!(b.icon.key(), text(w, "icon"));
            assert_eq!(b.tooltip, text(w, "tooltip"));
            assert_eq!(b.enabled, flag(w, "enabled"), "{case:?}");
        }
    }
}

#[test]
fn commands_are_decoded_as_python_does() {
    let v = load();
    for case in arr(&v, "decode") {
        let w = int(case, "wparam") as u64;
        let want = case.get("action").unwrap().as_str();
        assert_eq!(taskbar::decode_command(w).map(|a| a.key()), want, "wparam {w:#x}");
    }
    for case in arr(&v, "sizes") {
        assert_eq!(taskbar::icon_size(int(case, "dpi") as u32) as i64, int(case, "size"), "{case:?}");
    }
    for case in arr(&v, "light") {
        let value = case.get("value").unwrap().as_i64().map(|x| x as u32);
        assert_eq!(taskbar::light_taskbar(value), flag(case, "light"), "{case:?}");
    }
}

#[test]
fn icons_have_pythons_pixels() {
    let v = load();
    let icons = arr(&v, "icons");
    assert!(icons.len() >= 50);
    for case in icons {
        let (name, size, light) = (text(case, "icon"), int(case, "size") as u32, flag(case, "light"));
        let rgba = taskbar::icon_rgba(icon(name), size, light);
        let what = format!("{name} {size} px light={light}");
        if let Some(alpha) = case.get("alpha") {
            let mine: Vec<u8> = rgba.iter().skip(3).step_by(4).copied().collect();
            assert_eq!(hex(&mine), alpha.as_str().unwrap(), "{what}: alpha");
            assert_eq!(hex(&taskbar::and_mask(&rgba, size)), text(case, "and_mask_hex"), "{what}: AND mask");
        }
        let sum: i64 = rgba.iter().skip(3).step_by(4).map(|&a| a as i64).sum();
        assert_eq!(sum, int(case, "alpha_sum"), "{what}: alpha sum");
        assert_eq!(sha1_hex(&rgba), text(case, "rgba"), "{what}: RGBA");
        assert_eq!(sha1_hex(&taskbar::icon_bgra(&rgba)), text(case, "bgra"), "{what}: BGRA");
        assert_eq!(sha1_hex(&taskbar::and_mask(&rgba, size)), text(case, "and_mask"), "{what}: AND mask");
    }
}

#[test]
fn tooltips_are_the_sz_tip_python_makes() {
    let v = load();
    for case in arr(&v, "tips") {
        let units = taskbar::tip_units(text(case, "text"));
        assert_eq!(units.len() as i64, int(case, "len"));
        let n = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        let want: Vec<u16> = arr(case, "units").iter().map(|u| u.as_i64().unwrap() as u16).collect();
        assert_eq!(&units[..n], &want[..], "{:?}", text(case, "text"));
        assert!(units[n..].iter().all(|&u| u == 0));
    }
}
