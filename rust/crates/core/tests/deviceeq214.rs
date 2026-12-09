//! 2.14 (issue #13 item 7): the equalizer chosen by the output device or the kind of device,
//! by the user's rules of 2026-12-08: a device's paired preset is fixed, a change by hand
//! lasts only for the session (player.json keeps the player's own equalizer), and a change of
//! device (or the next launch) goes back to the paired preset.

use realhires::eq::EqState;
use realhires::playerstate::PlayerState;

fn rock() -> EqState {
    let mut e = EqState { enabled: true, ..EqState::default() };
    e.apply_preset("Rock");
    e
}

#[test]
fn a_device_plays_with_its_paired_preset_and_hand_changes_last_the_session_214() {
    let mut st = PlayerState { eq: rock(), ..PlayerState::default() };
    assert!(st.set_device_eq("device:Studio Headphones", "builtin:Bass Boost"));
    assert!(st.set_device_eq("kind:Speakers", "off"));
    assert!(!st.set_device_eq("kind:Toasters", "off"), "no such kind");
    assert!(!st.set_device_eq("device:Studio Headphones", "builtin:Bass Boost"), "unchanged");

    // a device without a pairing (nor a kind with one): the player's own equalizer
    assert!(!st.use_device_eq("Built-in Audio Analog Stereo"));
    assert_eq!(st.eq, rock());
    assert!(st.eq_own.is_none() && st.eq_paired.is_empty());

    // the paired device: its preset, switched on; the player's own is kept aside
    assert!(st.use_device_eq("Studio Headphones"));
    assert!(st.eq.enabled && st.eq.preset == "Bass Boost", "{:?}", st.eq);
    assert_eq!(st.eq_paired, "device:Studio Headphones");
    assert_eq!(st.eq_own, Some(rock()));
    // player.json keeps the player's own equalizer and the pairings
    let saved = PlayerState::from_json(&st.to_json());
    assert_eq!(saved.eq, rock(), "not the paired preset");
    assert_eq!(saved.device_eq, st.device_eq);

    // a change by hand lasts while the device stays...
    st.eq.apply_preset("Jazz");
    assert_eq!(PlayerState::from_json(&st.to_json()).eq, rock(), "never saved as the player's own");
    // ...and a speaker (the kind's pairing: Off) then the headphones again bring the pairing back
    assert!(st.use_device_eq("MacBook Pro Speakers"));
    assert!(!st.eq.enabled, "Off");
    assert_eq!(st.eq.gains, rock().gains, "the player's own settings, switched off");
    assert_eq!(st.eq_paired, "kind:Speakers");
    assert!(st.use_device_eq("Studio Headphones"));
    assert_eq!(st.eq.preset, "Bass Boost", "the hand change is gone");

    // the next launch: player.json's own equalizer, then the device's pairing again
    let mut next = PlayerState::from_json(&st.to_json());
    assert_eq!(next.eq, rock());
    assert!(next.use_device_eq("Studio Headphones"));
    assert_eq!(next.eq.preset, "Bass Boost");

    // a device's own pairing wins over its kind's
    assert!(st.set_device_eq("device:Kitchen Speakers", "builtin:Vocal"));
    assert!(st.use_device_eq("Kitchen Speakers"));
    assert_eq!((st.eq.preset.as_str(), st.eq.enabled), ("Vocal", true));
    assert_eq!(st.device_pairing("Office Speakers"), Some(("kind:Speakers".into(), "off".into())));

    // back to a device without a pairing: the player's own equalizer, as it was
    assert!(st.use_device_eq("Built-in Audio Analog Stereo"));
    assert_eq!(st.eq, rock());
    assert!(st.eq_own.is_none());

    // unpaired: the device falls back to its kind's pairing
    assert!(st.set_device_eq("device:Kitchen Speakers", ""));
    assert_eq!(st.device_pairing("Kitchen Speakers"), Some(("kind:Speakers".into(), "off".into())));
}

#[test]
fn a_paired_preset_of_the_users_follows_its_renaming_and_deletion_214() {
    let mut st = PlayerState { eq: rock(), ..PlayerState::default() };
    let mut desk = EqState { enabled: true, ..EqState::default() };
    desk.apply_preset("Small Speakers");
    st.save_eq_preset("Desk", &desk, false).unwrap();
    assert!(st.set_device_eq("device:Topping DAC", "mine:Desk"));
    assert!(st.use_device_eq("Topping DAC"));
    assert_eq!(st.eq.gains, desk.gains);
    st.rename_eq_preset("Desk", "My Desk").unwrap();
    assert_eq!(st.device_pairing("Topping DAC").unwrap().1, "mine:My Desk", "the pairing follows the new name");
    assert!(st.device_eq_state("Topping DAC").is_some());
    st.delete_eq_preset("My Desk");
    assert!(st.device_pairing("Topping DAC").is_none(), "no longer paired");
    assert!(st.use_device_eq("Topping DAC"));
    assert_eq!(st.eq, rock(), "the player's own equalizer");
    // a stored pairing that is not one is dropped when read
    let mut v = st.to_json();
    if let realhires::json::Value::Object(o) = &mut v {
        let pairs = realhires::json::Obj::new().put("kind:Toasters", "off").put("device:Desk", "builtin:Nope").put("kind:Headphones", "builtin:Rock").build();
        o.push(("device_eq".into(), pairs));
    }
    let read = PlayerState::from_json(&v);
    assert_eq!(read.device_eq.len(), 1, "{:?}", read.device_eq);
    assert_eq!(read.device_pairing("AirPods Pro"), Some(("kind:Headphones".into(), "builtin:Rock".into())));
}

#[test]
fn the_device_preset_or_the_songs_own_plays_a_song_with_one_as_the_setting_says_214() {
    // the user's rules of 2026-12-09: "Device EQ should win", then "Add option to choose
    // which overrides it" (setting `device_eq_wins`, the device's preset by default)
    assert_eq!(realhires::settings::Settings::default().device_eq_wins, realhires::deviceeq::WINS[0]);
    assert!(realhires::deviceeq::device_wins(realhires::deviceeq::WINS[0]));
    assert!(!realhires::deviceeq::device_wins(realhires::deviceeq::WINS[1]));
    let mut st = PlayerState { eq: rock(), ..PlayerState::default() };
    assert!(st.set_song_eq(&["/m/a.flac".into()], "builtin:Vocal"));
    assert!(st.set_device_eq("kind:Headphones", "builtin:Bass Boost"));
    // no pairing in use: the song plays with its own
    assert_eq!(st.song_eq_heard("/m/a.flac"), "builtin:Vocal");
    assert_eq!(st.song_eq_states().len(), 1);
    // the device's preset in use: it plays the song too
    assert!(st.use_device_eq("AirPods Pro"));
    assert!(st.songs_own_silenced());
    assert_eq!(st.song_eq_heard("/m/a.flac"), "");
    assert!(st.song_eq_states().is_empty(), "the engine gets no song's own");
    assert_eq!(st.song_eq_of("/m/a.flac"), "builtin:Vocal", "the song keeps its choice");
    // the setting says the song's own wins
    st.device_wins = false;
    assert!(!st.songs_own_silenced());
    assert_eq!(st.song_eq_heard("/m/a.flac"), "builtin:Vocal");
    assert_eq!(st.song_eq_states().len(), 1);
}
