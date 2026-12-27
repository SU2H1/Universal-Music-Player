//! Android 1.15.1: the place a song was played at is where the phone itself is (the tests, Rust app
//! only), the user's report of 2026-12-27 "The location gets the main pc's location instead of
//! phones" with a picture of Settings → Playback ("Approximate place now: Osaka, Japan"); headlessly
//! in the window of a phone, with a phone's location of its own (`places::OwnPlace`) and a location
//! service that nobody answers.

use std::sync::{Arc, Mutex};

use realhires::i18n;

use crate::phonelibrary253::{at, isolate, phone, run, run_until, settle, shows, tap, W};
use crate::places::{Ask, OwnPlace};
use crate::player::Page;

#[derive(Default)]
struct Phone {
    allowed: bool,
    answer: String,
    asked: Vec<Ask>,
    lookups: usize,
}

struct Here(Arc<Mutex<Phone>>);

impl OwnPlace for Here {
    fn allowed(&self) -> bool {
        self.0.lock().unwrap().allowed
    }
    fn ask(&self, how: Ask) {
        self.0.lock().unwrap().asked.push(how);
    }
    fn now(&self) -> String {
        let mut p = self.0.lock().unwrap();
        p.lookups += 1;
        p.answer.clone()
    }
}

#[test]
fn a_song_is_played_where_the_phone_is_1151() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-ownplace1151-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    let here = Arc::new(Mutex::new(Phone { answer: "ok\nFujisawa\nKanagawa\nJapan\nJP\n35.3391\n139.4900".into(), ..Default::default() }));
    p.places.own = Some(Arc::new(Here(here.clone())));
    settle(&ctx, &mut p);
    assert!(here.lock().unwrap().asked.is_empty(), "nothing is asked while the setting is off");

    // ---- turned on: Android asks; until it is allowed the page says whose place it is, and a tap asks again
    // (an app that had it on already asks by itself, once, when music plays)
    p.scanner.cfg.play_location = true;
    p.scanner.cfg.location_server = "http://127.0.0.1:9/".into();
    settle(&ctx, &mut p);
    assert!(here.lock().unwrap().asked.is_empty(), "not while nothing plays");
    p.play_list(vec![own.path.clone()], Some(&own.path), "Mine");
    run_until(&ctx, &mut p, "Android's question", |_| !here.lock().unwrap().asked.is_empty());
    run_until(&ctx, &mut p, "two more looks at the permission", |p| p.engine.position().is_some_and(|s| s > 2.5));
    assert_eq!(std::mem::take(&mut here.lock().unwrap().asked), [Ask::Once]);
    p.leave_playing(); // (its play has no place)
    p.scanner.cfg.play_location = false;
    let old = p.scanner.cfg.clone();
    p.scanner.cfg.play_location = true;
    let new = p.scanner.cfg.clone();
    p.places_settings_changed(&old, &new);
    assert_eq!(here.lock().unwrap().asked, [Ask::Again]);
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Playback");
    p.phone.settings_tab = true;
    let foot = |ctx: &egui::Context, p: &mut crate::player::Player| {
        run(ctx, p, vec![egui::Event::PointerMoved(egui::pos2(200.0, 400.0))]);
        for _ in 0..3 {
            run(ctx, p, vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -9000.0), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown }]);
        }
        for _ in 0..20 {
            run(ctx, p, vec![]);
        }
        settle(ctx, p)
    };
    let t = foot(&ctx, &mut p);
    assert!(shows(&t, "This is where the phone's internet connection is registered") && t.iter().any(|(s, _)| s.contains("this phone's IP address")), "{t:?}");
    assert!(t.iter().all(|(_, r)| r.left() > W || r.right() <= W + 1.0), "{t:?}");
    let allow = at(&t, "Allow Location…").center();
    tap(&ctx, &mut p, allow);
    assert_eq!(here.lock().unwrap().asked.last(), Some(&Ask::Surely));
    assert_eq!(here.lock().unwrap().lookups, 0);

    // ---- allowed: looked up at once, and the plays are stored with it
    here.lock().unwrap().allowed = true;
    run_until(&ctx, &mut p, "the phone's place", |p| p.play_place().is_some_and(|x| x.city == "Fujisawa"));
    let t = foot(&ctx, &mut p);
    assert!(shows(&t, "Approximate place now: Fujisawa, Kanagawa, Japan (looked up at ") && !shows(&t, "Allow Location…"), "{t:?}");
    assert!(shows(&t, "What is used: this phone's approximate location"), "{t:?}");
    p.play_list(vec![own.path.clone()], Some(&own.path), "Mine");
    run_until(&ctx, &mut p, "some of it heard", |p| p.engine.position().is_some_and(|s| s > 1.5));
    p.flush_listening();
    let plays = p.history.as_ref().unwrap().plays(0.0, None);
    assert_eq!(plays.iter().map(|x| x.place.as_ref().map(|x| x.city.as_str())).collect::<Vec<_>>(), [None, Some("Fujisawa")]);
    let looked = here.lock().unwrap().lookups;
    assert_eq!(looked, 1, "not again within a quarter of an hour");

    // ---- without a signal for a moment it is still there
    here.lock().unwrap().answer = "none".into();
    p.lookup_place();
    run_until(&ctx, &mut p, "the second answer", |p| !p.places.cache.busy);
    assert_eq!(p.play_place().map(|x| x.city.clone()), Some("Fujisawa".into()));
    // (two hours later it would not be)
    p.places.cache.looked_up = Some(0.0);
    p.lookup_place();
    run_until(&ctx, &mut p, "the third answer", |p| !p.places.cache.busy);
    assert_eq!((p.play_place(), p.place_status()), (None, "No place was found: The phone does not know where it is now.".to_string()));
    assert_eq!(here.lock().unwrap().asked.len(), 2, "asked no more once it is allowed");
    let _ = std::fs::remove_dir_all(&tmp);
}
