//! 2.38.1: tells the user when a file the app keeps (playlists and likes, settings, sign-ins …)
//! was damaged or could not be opened, what the app uses instead, and where the damaged file is
//! kept (`realhires::keepfile`).

use realhires::keepfile::{self, Notice};
use realhires::tr;

use crate::player::{ConfirmAction, Player};

/// What happened to one file, in one paragraph.
fn paragraph(n: &Notice) -> String {
    let file = n.file.file_name().unwrap_or(n.file.as_os_str()).to_string_lossy().into_owned();
    match (&n.kept_as, n.restored) {
        (Some(aside), true) => tr!(
            "“{file}” was damaged. The app uses the copy it made when it last started, so changes made after that may be missing. The \
             damaged file is kept as: {path}",
            file = file,
            path = aside.display()
        ),
        (Some(aside), false) => tr!(
            "“{file}” was damaged and there is no copy of it yet, so it starts again from nothing. The damaged file is kept as: {path}",
            file = file,
            path = aside.display()
        ),
        (None, true) => tr!(
            "“{file}” could not be opened. The app uses the copy it made when it last started, so changes made after that may be \
             missing. The file is not deleted: it is moved aside, under another name in its folder, when the app saves again. Its \
             place: {path}",
            file = file,
            path = n.file.display()
        ),
        (None, false) => tr!(
            "“{file}” could not be opened and there is no copy of it yet, so it starts again from nothing. The file is not deleted: it \
             is moved aside, under another name in its folder, when the app saves again. Its place: {path}",
            file = file,
            path = n.file.display()
        ),
    }
}

/// The window's title and text.
pub(crate) fn message(notices: &[Notice]) -> Option<(String, String)> {
    let title = match notices.len() {
        0 => return None,
        1 => tr!("A File Could Not Be Read"),
        _ => tr!("Some Files Could Not Be Read"),
    };
    Some((title.to_string(), notices.iter().map(paragraph).collect::<Vec<_>>().join("\n\n")))
}

impl Player {
    /// Every frame, while no question is open: the files that could not be read, told once.
    pub(crate) fn kept_files_tick(&mut self) {
        if self.confirm.is_none() {
            if let Some((title, text)) = message(&keepfile::take_notices()) {
                self.confirm = Some(ConfirmAction::Notice { title, text });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2, Rect};
    use realhires::musiclib::{Library, Track, LIBRARY_ENV};
    use realhires::playerstate::{self, PlayerState, PLAYER_ENV};
    use realhires::settings::Settings;
    use std::time::{Duration, Instant};

    use super::*;

    fn isolate(tmp: &std::path::Path) {
        let _ = std::fs::remove_dir_all(tmp);
        std::fs::create_dir_all(tmp).unwrap();
        std::env::set_var("REALHIRES_NO_ANIMATION", "1");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
        std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    }

    fn frame(ctx: &egui::Context, p: &mut Player) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), ..Default::default() };
        ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
    }

    fn quiet() -> Settings {
        Settings { analyse_moods: false, ..Default::default() }
    }

    #[test]
    fn a_damaged_player_json_is_restored_kept_and_told_once() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-keptfiles-{}", std::process::id()));
        isolate(&tmp);
        keepfile::take_notices(); // of tests that ran before
        let file = tmp.join("player.json");
        let mut st = PlayerState::default();
        st.create_playlist("Mine", &["/m/a.flac".to_string()], 1.0);
        playerstate::save(&st, None).unwrap();
        // a start with the file as it should be: nothing to tell
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, quiet(), vec![]);
        frame(&ctx, &mut p);
        assert!(p.confirm.is_none());
        drop(p);
        // the power went while it was written
        std::fs::write(&file, [0u8; 512]).unwrap();
        let mut p = Player::new(&ctx, quiet(), vec![]);
        assert_eq!(p.state.playlists.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Mine"], "the copy of the last start");
        frame(&ctx, &mut p);
        let Some(ConfirmAction::Notice { title, text }) = p.confirm.take() else { panic!("not told") };
        assert_eq!(title, "A File Could Not Be Read");
        let kept = std::fs::read_dir(&tmp)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains("player.json.damaged-"))
            .expect("the damaged file is kept");
        assert_eq!(std::fs::read(&kept).unwrap(), [0u8; 512]);
        assert!(text.contains("“player.json” was damaged") && text.contains(&*kept.to_string_lossy()), "{text}");
        frame(&ctx, &mut p);
        assert!(p.confirm.is_none(), "told once");
        p.save_state();
        assert_eq!(playerstate::load(None).playlists.len(), 1);
        // every text has its Japanese
        realhires::i18n::set_thread_language("ja");
        for (kept_as, restored) in [(None, false), (None, true), (Some(kept.clone()), false), (Some(kept.clone()), true)] {
            let n = Notice { file: file.clone(), kept_as, restored };
            let (title, text) = message(&[n.clone(), n]).unwrap();
            assert!(!title.contains("Files") && !text.contains("could not") && !text.contains("damaged and") && !text.contains("was "), "{title}: {text}");
        }
        realhires::i18n::set_thread_language("en");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn an_index_that_cannot_be_opened_does_not_empty_the_library() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-keptlibrary-{}", std::process::id()));
        isolate(&tmp);
        std::fs::create_dir_all(tmp.join("Music")).unwrap();
        Library::open(None).unwrap().put(&Track { path: "/m/a.flac".into(), title: "Song".into(), ..Default::default() });
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, quiet(), vec![]);
        assert_eq!(p.lib.tracks.len(), 1);
        // the disk with the index has an error (a folder stands for a file that cannot be opened)
        std::env::set_var(LIBRARY_ENV, tmp.join("Music"));
        p.scanner.cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        p.update_library();
        let until = Instant::now() + Duration::from_secs(30);
        while p.library_updating() {
            assert!(Instant::now() < until, "the update never ended");
            std::thread::sleep(Duration::from_millis(20));
            frame(&ctx, &mut p);
        }
        assert_eq!(p.lib.tracks.len(), 1, "the songs shown stay");
        assert!(p.lcd_note.as_ref().is_some_and(|n| n.0.starts_with("The library could not be updated: ")), "{:?}", p.lcd_note);
        assert!(p.message.is_none(), "a message with a time would skip the song playing");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
