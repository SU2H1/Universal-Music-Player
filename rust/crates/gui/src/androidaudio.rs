//! The phone's output devices (issue #13 item 9; the user's ask of 2026-12-13, "Output device
//! choice, preset per device").
//!
//! cpal's AAudio host lists every audio device Android has, inputs and the call devices too, and
//! names them "<product name> (<kind>)" or the product name alone ("Pixel 7 (Speaker)", "WH-1000XM4"
//! for Bluetooth headphones); its default device is a stand-in called "Default Device", whatever
//! plays the music.  So the equalizer's preset per device would always see that one name, and
//! Settings would offer the earpiece and the phone-call devices.  Here the output devices come
//! from Android itself (`UmpActivity.audioOutputs()`, packaging/android/java/…/Outputs.java):
//! only the ones that play music, under names that say their kind, so that the equalizer's
//! pairings by kind work ("Built-in Speaker", "Wired Headphones", "WH-1000XM4 (Bluetooth)",
//! "DAC (USB)"), and the one music plays on now (Android 13 and later say it; before, the order
//! Android routes music in decides, `route()`).  audio.rs opens a chosen device by its Android
//! id, which is also cpal's id of it.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// AudioDeviceInfo.TYPE_* (Android's constants).
const BUILTIN_SPEAKER: i32 = 2;
const WIRED_HEADSET: i32 = 3;
const WIRED_HEADPHONES: i32 = 4;
const LINE_ANALOG: i32 = 5;
const LINE_DIGITAL: i32 = 6;
const BLUETOOTH_A2DP: i32 = 8;
const HDMI: i32 = 9;
const HDMI_ARC: i32 = 10;
const USB_DEVICE: i32 = 11;
const USB_ACCESSORY: i32 = 12;
const DOCK: i32 = 13;
const AUX_LINE: i32 = 19;
const USB_HEADSET: i32 = 22;
const HEARING_AID: i32 = 23;
const BLE_HEADSET: i32 = 26;
const BLE_SPEAKER: i32 = 27;
const HDMI_EARC: i32 = 29;
const BLE_BROADCAST: i32 = 30;
const DOCK_ANALOG: i32 = 31;

/// The order Android 8 to 11 route music in when several outputs are connected (its audio
/// policy's media strategy), the built-in speaker last.  Android 13 and later say where music
/// plays, so this is only asked when they do not.
const ROUTE_ORDER: [i32; 18] = [
    BLUETOOTH_A2DP,
    BLE_HEADSET,
    BLE_SPEAKER,
    HEARING_AID,
    WIRED_HEADPHONES,
    LINE_ANALOG,
    WIRED_HEADSET,
    USB_HEADSET,
    USB_ACCESSORY,
    USB_DEVICE,
    DOCK,
    DOCK_ANALOG,
    HDMI,
    HDMI_ARC,
    HDMI_EARC,
    LINE_DIGITAL,
    AUX_LINE,
    BUILTIN_SPEAKER,
];

/// One output device that plays music.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Android's id of the device (cpal's id of it too)
    pub id: i32,
    /// AudioDeviceInfo.TYPE_*
    pub kind: i32,
    /// the name the app shows and keeps (the output device setting, the equalizer's pairings)
    pub name: String,
}

/// The output devices as Android listed them, and the one music plays on now if it said so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub said_route: Option<i32>,
    pub outputs: Vec<Output>,
}

/// The name of an output device of `kind` called `product`, or None for a device that does not
/// play music (the earpiece, the phone-call and system devices, inputs).  The names stay in
/// English: they are kept in the settings and the equalizer's pairings, as the desktop systems'
/// own device names are.
pub fn name_of(kind: i32, product: &str) -> Option<String> {
    let product = product.trim();
    let with = |what: &str, alone: &str| if product.is_empty() { alone.to_string() } else { format!("{product} ({what})") };
    Some(match kind {
        BUILTIN_SPEAKER => "Built-in Speaker".into(),
        WIRED_HEADPHONES => "Wired Headphones".into(),
        WIRED_HEADSET => "Wired Headset".into(),
        LINE_ANALOG => "Line Out".into(),
        LINE_DIGITAL => "Digital Out".into(),
        AUX_LINE => "Aux Out".into(),
        BLUETOOTH_A2DP => with("Bluetooth", "Bluetooth"),
        BLE_HEADSET => with("Bluetooth LE Headset", "Bluetooth LE Headset"),
        BLE_SPEAKER => with("Bluetooth LE Speaker", "Bluetooth LE Speaker"),
        BLE_BROADCAST => with("Bluetooth Broadcast", "Bluetooth Broadcast"),
        USB_DEVICE | USB_ACCESSORY => with("USB", "USB Audio"),
        USB_HEADSET => with("USB Headset", "USB Headset"),
        HDMI => with("HDMI", "HDMI"),
        HDMI_ARC => with("HDMI ARC", "HDMI ARC"),
        HDMI_EARC => with("HDMI eARC", "HDMI eARC"),
        DOCK | DOCK_ANALOG => with("Dock", "Dock"),
        HEARING_AID => with("Hearing Aid", "Hearing Aid"),
        _ => return None,
    })
}

/// Reads `UmpActivity.audioOutputs()`: the id music plays on now (-1: not said), then one line
/// per output device, "id\ttype\tproduct\taddress".  A name that two devices would share gets
/// " 2", " 3"… on the later ones; lines that cannot be read are left out.
pub fn parse(text: &str) -> Listed {
    let mut lines = text.lines();
    let said_route = lines.next().and_then(|l| l.trim().parse::<i32>().ok()).filter(|id| *id >= 0);
    let mut outputs: Vec<Output> = vec![];
    for line in lines {
        let mut cells = line.split('\t');
        let (Some(id), Some(kind)) = (cells.next().and_then(|c| c.trim().parse().ok()), cells.next().and_then(|c| c.trim().parse().ok())) else {
            continue;
        };
        let product = cells.next().unwrap_or("");
        let Some(base) = name_of(kind, product) else { continue };
        if outputs.iter().any(|o| o.id == id) {
            continue;
        }
        let mut name = base.clone();
        let mut n = 1;
        while outputs.iter().any(|o| o.name == name) {
            n += 1;
            name = format!("{base} {n}");
        }
        outputs.push(Output { id, kind, name });
    }
    Listed { said_route, outputs }
}

/// The output music plays on now: the one Android said, else the first connected one in the
/// order Android routes music in.
pub fn route(listed: &Listed) -> Option<&Output> {
    if let Some(o) = listed.said_route.and_then(|id| listed.outputs.iter().find(|o| o.id == id)) {
        return Some(o);
    }
    ROUTE_ORDER.iter().find_map(|kind| listed.outputs.iter().find(|o| o.kind == *kind))
}

#[cfg(target_os = "android")]
pub use android::list;

#[cfg(target_os = "android")]
mod android {
    use jni::objects::JString;
    use jni::{jni_sig, jni_str};

    use crate::android::with_activity;

    /// The output devices now (an empty list when Android could not be asked; the reason goes
    /// to the log once).
    pub fn list() -> super::Listed {
        static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let text = with_activity(|env, activity| {
            let value = env.call_method(activity, jni_str!("audioOutputs"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            let text = env.cast_local::<JString>(value)?;
            if text.is_null() {
                return Ok(String::new());
            }
            text.try_to_string(env)
        });
        match text {
            Ok(t) => super::parse(&t),
            Err(e) => {
                if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let _ = realhires::applog::warning("android", &format!("Could not ask Android for its output devices: {e}"));
                }
                super::Listed::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realhires::deviceeq::kind_of;

    /// What a phone lists, as Outputs.java writes it: the speaker twice (the normal one and the
    /// "safe" one Android keeps for alarms), the earpiece and the call devices (left out), two
    /// identical USB DACs, Bluetooth headphones and a speaker.
    const PHONE: &str = "-1\n\
        2\t1\tPixel 7\t\n\
        3\t2\tPixel 7\t\n\
        4\t24\tPixel 7\t\n\
        5\t18\tPixel 7\t\n\
        6\t7\tWH-1000XM4\t00:11:22:33:44:55\n\
        7\t8\tWH-1000XM4\t00:11:22:33:44:55\n\
        8\t11\tUSB Audio DAC\tcard=1;device=0\n\
        9\t11\tUSB Audio DAC\tcard=2;device=0\n\
        10\t27\tJBL Flip\t66:77:88:99:AA:BB\n\
        11\t25\t\t0\n\
        oops\n";

    #[test]
    fn the_phone_lists_its_music_outputs_under_names_that_say_their_kind() {
        let listed = parse(PHONE);
        let names: Vec<&str> = listed.outputs.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Built-in Speaker", "WH-1000XM4 (Bluetooth)", "USB Audio DAC (USB)", "USB Audio DAC (USB) 2", "JBL Flip (Bluetooth LE Speaker)"]);
        assert_eq!(listed.outputs[0].id, 3);
        assert_eq!(listed.said_route, None);
        // the equalizer's pairings by kind see them
        assert_eq!(kind_of("Built-in Speaker"), Some("Speakers"));
        assert_eq!(kind_of(&name_of(WIRED_HEADPHONES, "").unwrap()), Some("Headphones"));
        assert_eq!(kind_of(&name_of(WIRED_HEADSET, "Pixel 7").unwrap()), Some("Headphones"));
        assert_eq!(kind_of(&name_of(USB_HEADSET, "Jabra").unwrap()), Some("Headphones"));
        assert_eq!(kind_of("USB Audio DAC (USB)"), Some("USB audio devices"));
        assert_eq!(kind_of(&name_of(HDMI, "Bravia").unwrap()), Some("HDMI and TV outputs"));
        assert_eq!(kind_of("JBL Flip (Bluetooth LE Speaker)"), Some("Speakers"));
        assert_eq!(name_of(BLUETOOTH_A2DP, " "), Some("Bluetooth".into()), "no product name");
        assert_eq!(name_of(1, "Pixel 7"), None, "the earpiece");
    }

    #[test]
    fn music_plays_where_android_says_else_in_its_routing_order() {
        let mut listed = parse(PHONE);
        assert_eq!(route(&listed).map(|o| o.name.as_str()), Some("WH-1000XM4 (Bluetooth)"), "Bluetooth before USB and the speaker");
        listed.said_route = Some(9);
        assert_eq!(route(&listed).map(|o| o.name.as_str()), Some("USB Audio DAC (USB) 2"), "Android 13 and later say it");
        listed.said_route = Some(4); // the "safe" speaker is not listed: the order decides
        assert_eq!(route(&listed).map(|o| o.name.as_str()), Some("WH-1000XM4 (Bluetooth)"));
        let alone = parse("3\n3\t2\tPixel 7\t\n");
        assert_eq!(route(&alone).map(|o| o.name.as_str()), Some("Built-in Speaker"));
        let wired = parse("-1\n3\t2\tPixel 7\t\n12\t4\tPixel 7\t\n");
        assert_eq!(route(&wired).map(|o| o.name.as_str()), Some("Wired Headphones"));
        assert_eq!(route(&parse("")), None);
    }
}
