//! Real-Hi-Res desktop app (Rust).  `realhires-gui [PATH...]`: paths given on
//! the command line are added and scanned at once.

#![cfg_attr(windows, windows_subsystem = "windows")]
// Android starts the app through `android_main()`, so the desktop's start (`main()`, the window
// icon, the display modes) and what only it uses are not built into anything there
#![cfg_attr(target_os = "android", allow(dead_code))]

/// The version this app shows (About, Settings → Updates): the desktop's (`realhires::VERSION`)
/// on a computer, and on Android the phone app's own version line (APK 1.0 and on,
/// `rust/crates/android/Cargo.toml`), since the APK is built as that crate.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

mod albumgenres; // 2.65: the genres albums have on Wikipedia
#[cfg(target_os = "android")]
mod android; // issue #13 item 9: the Android version's start
mod androidaudio; // issue #13 item 9: the phone's output devices and the one music plays on
mod androidauto; // APK 1.1: Android Auto (the library for a car's screen)
mod androidbitperfect; // APK 1.1: bit-perfect playback on a USB DAC (Android 14 and later)
mod androidime; // issue #13 item 9: the keyboard types into the app (Japanese too)
mod androidmedia; // issue #13 item 9: the phone's media controls and playing in the background
mod androidpaths;
#[cfg(target_os = "android")]
mod androidstorage;
mod androidupdate; // APK 1.1: updates inside the phone app (Android's package installer)
mod addonbrowser;
mod addonidle; // 2.52: an add-on's stage that comes when nobody uses the player
#[cfg(test)]
mod addonidles;
mod addoncalls; // 2.56: what add-ons ask the player for
mod addonpage; // 2.56: an add-on's page and its panel beside the pages
mod addonpanel; // 2.42: an add-on's window
mod addonpictures; // 2.56: the pictures add-ons show
mod addonremote; // 2.60: the remote of a paired player's add-on
#[cfg(test)]
mod addonphone117;
#[cfg(test)]
mod addonremote260;
#[cfg(test)]
mod addons256;
mod addonscene; // 2026-12-22: what an add-on shows when an album is clicked
mod addonstage; // 2.44: an add-on's stage over the window (karaoke)
#[cfg(test)]
mod addonstages;
mod addonwin;
#[cfg(test)]
mod addons27;
#[cfg(test)]
mod decks242; // 2.42: an add-on's window, transitions and crossfade
mod addonscenes;
mod app;
mod awake; // 2.52: the display kept on
#[cfg(test)]
mod aacback263;
mod autofix; // 2.50.4: fixing fake songs after the automatic check
#[cfg(test)]
mod autofix2504;
mod checked; // 2.50.4: the songs Quality Check found to be fake, for the quality badges
mod applogo; // 2.41: a picture of the user's own as the app's logo
#[cfg(test)]
mod applogo241;
#[cfg(target_os = "macos")]
mod applogo_mac;
#[cfg(windows)]
mod applogo_win;
#[cfg(test)]
mod auto38;
mod audio;
mod audioinfo;
mod burnwin;
#[cfg(windows)]
mod audio_asio;
#[cfg(target_os = "macos")]
mod audio_coreaudio; // 2.50.2: whether the output is a TV
#[cfg(windows)]
mod audio_wasapi;
#[cfg(test)]
mod closebuttons;
#[cfg(test)]
mod composers26;
mod cover_cache;
mod coversearch;
mod coverwin;
mod delete;
mod dialogs;
mod discordstatus;
#[cfg(all(test, unix))]
mod discordtests;
mod dspwin;
mod editinfo;
mod editlyrics;
mod eqwin;
mod filepick;
mod folderbrowse; // issue #13 item 9: Choose a Folder (Android)
mod foryou;
mod ethical;
mod fullscreen;
mod genredrag;
mod genretyping;
mod skinhead;
mod soundtap; // 2.56: the sound that is heard, for add-ons
mod songmap;
#[cfg(test)]
mod artists26;
#[cfg(test)]
mod fixes26;
#[cfg(test)]
mod genres26;
mod icons;
mod jacket;
mod jobs;
mod keptfiles; // 2.38.1: a damaged player.json and the like, told once
mod labels;
mod layoutwin;
mod leaderboard;
mod logwin;
mod look;
mod miniplayer; // 2.41: the desktop mini player
#[cfg(test)]
mod mini241;
mod marquee; // APK 1.2: long lines of the phone's player move from right to left
mod library_pages;
mod librarydatawin;
mod scrobblewin;
#[cfg(test)]
mod librarydata28;
#[cfg(test)]
mod scrobble28;
mod lyrics;
mod mbwin;
mod mergelist;
mod moodpages;
mod musicvideo;
mod pages;
mod pagesearch;
mod pins;
mod popmenu; // APK 1.2: menus in the phone's style on a phone
mod cardorder235; // 2.35: the Sort button of the Albums and Artists pages
mod hidealbums; // 2.42: albums hidden from an artist's page
mod plcover;
#[cfg(test)]
mod pins210;
mod pastelyrics;
mod places;
mod renaming;
mod samenames; // 2.62: two artists with the same name kept apart
mod songselect;
mod player;
mod pointer;
mod plots;
mod proptabs;
mod rail;
mod autolists; // 2.28: audiobooks and the Instrumental playlist
mod infowin; // 2.28: the top of the Playback info window
#[cfg(test)]
mod search26;
#[cfg(test)]
mod search2ab26;
#[cfg(test)]
mod playorder26;
#[cfg(test)]
mod albumlyrics26;
#[cfg(test)]
mod propsteps26;
#[cfg(test)]
mod properties26;
#[cfg(test)]
mod moods26;
#[cfg(test)]
mod shuffle26;
#[cfg(test)]
mod shuffle239;
#[cfg(test)]
mod colwidths26;
#[cfg(test)]
mod renaming26;
#[cfg(test)]
mod songselect26;
#[cfg(test)]
mod autolists228;
#[cfg(test)]
mod loglinks26;
#[cfg(test)]
mod nolyrics26;
#[cfg(test)]
mod qcdetails26;
#[cfg(test)]
mod othernames26;
#[cfg(test)]
mod choose212;
#[cfg(test)]
mod network213;
#[cfg(test)]
mod playon213;
#[cfg(test)]
mod remote213;
#[cfg(test)]
mod deviceeq214;
#[cfg(test)]
mod outputdevice2502; // 2.50.2: a missing output device, a TV's rate
#[cfg(test)]
mod scores215;
#[cfg(test)]
mod connlib216;
#[cfg(test)]
mod mediacontrols217;
#[cfg(test)]
mod rgscan218;
#[cfg(test)]
mod convert219;
#[cfg(test)]
mod customize220;
#[cfg(test)]
mod cutsong2382;
#[cfg(test)]
mod streaks221;
#[cfg(test)]
mod recap222;
#[cfg(test)]
mod mood223;
#[cfg(test)]
mod jobs26;
mod style;
#[cfg(test)]
mod themes211;
mod themeswitch;
mod netpage;
mod networkpage;
mod playhere; // 2.53: the songs a paired phone plays on this computer
mod playon;
mod playthere; // 2.53: Play On a paired computer
mod phonereceive;
mod phonesend;
mod phoneviews;
mod phonetray; // Android 1.7: songs from a computer over a plain USB cable, the phone's side
mod remotectl;
mod remotepage; // 2.53: the page of a paired player
mod connlib;
mod connlyrics; // 2.55.1: the lyrics of the songs of another computer's library
mod connauto; // Android 1.14.0: when a phone connects to it by itself
mod connidle; // Android 1.13.0: its library is left by itself while no song plays
mod connsong; // 2.59 / Android 1.12.0: Properties…, audiobooks and Home's pins of its songs
mod mediacontrols;
mod deviceeq;
mod scores;
mod tabs;
mod convertwin;
mod customize;
mod streaks;
mod recapwin;
mod ripwin;
#[cfg(test)]
mod layouts228; // 2.28: profile pictures, stats, the profile button, Mainstream's Now Playing view (tests)
mod phone; // issue #13 item 9: the phone layout
mod phonealbum;
mod phoneeq;
mod phoneinfo;
mod phoneplayer;
mod phonehome; // issue #13 item 9: a phone's Home and profile picture
mod phonemain; // APK 1.1: the Mainstream layout's own phone pages
mod phonemainplayer; // APK 1.1: the Mainstream layout's player on a phone
mod phoneanim; // APK 1.1: a phone's animations (pages sliding, the player sliding up and down)
mod phonethemes; // Android 1.6.0: the Ethical and Skin Head layouts on a phone
mod phonetabs; // APK 1.1: choosing the tabs at a phone's foot
mod phonequeue; // APK 1.2: Up Next as a page a finger edits (swipe to remove, hold to move)
mod phonerecent; // APK 1.2: recent searches under a phone's search box
mod phonelibrary; // Android 1.8.0: a computer's library on the phone
mod phonedownload; // Android 1.10: its songs saved on the phone
mod linkctl; // 2.55: a computer's library from any network, by a code
mod firewall;
#[cfg(windows)]
mod firewall_win;
mod phonebrowse; // APK 1.2: a card for every page on a phone's idle Search
#[cfg(test)]
mod phonelayout9;
#[cfg(test)]
mod phonetouch9;
#[cfg(test)]
mod phonelibrary253;
#[cfg(test)]
mod playthere253;
#[cfg(test)]
mod connlyrics2551;
#[cfg(test)]
mod phonedownload110;
#[cfg(test)]
mod connauto114; // Android 1.14.0: the options for connecting and disconnecting by itself
#[cfg(test)]
mod connidle113; // Android 1.13.0: its library is left by itself while no song plays
#[cfg(test)]
mod connsong259; // 2.59 / Android 1.12.0: the rest of the ⋯ menu of its songs
#[cfg(test)]
mod homegrid112;
#[cfg(test)]
mod connmoods258; // 2.58 / Android 1.11.0: the moods and profiles of a computer whose library is in use
#[cfg(test)]
mod networkpage258; // 2.58 / Android 1.11: the simpler Network page
#[cfg(test)]
mod link255; // 2.55 / Android 1.9.0: a computer's library from any network, by a code
#[cfg(test)]
mod phone12; // APK 1.2 (issue #96): the queue page, swipes, full-screen pages, scrolling cost
mod netpolicy; // Android 1.3.0: downloads on Wi-Fi only, on any network, or never
mod phonewave; // Android 1.3.0: the full-screen player's waveform seek bar
mod phonetilt; // Android 1.3.0: the full-screen player's cover follows the phone's tilt
mod nowpanel; // 2.28: the Mainstream layout's Now Playing view
mod profilepic; // 2.28: a picture per profile, the Profile Picture window
mod profilestats; // 2.28: each profile's stats, the profile button
mod profilewin;
#[cfg(test)]
mod profiles224;
#[cfg(test)]
mod baseline225;
#[cfg(test)]
mod rip226;
#[cfg(test)]
mod burn227;
mod rgscanwin;
mod tagtools;
mod transitions; // 2.42: going over to another song at a chosen second, crossfade
mod taskbar;
mod songslike; // Android 1.15.0: a song of Home and the songs that go with it
#[cfg(test)]
mod songslike115; // ... the tests
#[cfg(test)]
mod conninstr1151; // 2.59.1 / Android 1.15.1: a computer's songs marked instrumental, on the phone
#[cfg(test)]
mod ownplace1151; // Android 1.15.1: where the phone itself is
mod shuffletaste; // 2.39: what shuffle knows about the listener
#[cfg(test)]
mod learn240;
mod updatewin;
#[cfg(test)]
mod stagevideo257;
mod videofile; // 2.57: a video file that goes along with a song
mod videosound; // 2.57: what is heard while a video is shown
mod videowin; // issue #13 item 31: the music video inside the player
mod webview;
#[cfg(test)]
mod video31;
#[cfg(test)]
mod video257;
#[cfg(test)]
mod instrumental35;
#[cfg(test)]
mod updates28;
#[cfg(test)]
mod songmap29;
#[cfg(test)]
mod fixes230;
#[cfg(test)]
mod fixes231;
#[cfg(test)]
mod webinfo232;
#[cfg(test)]
mod transfer243;
#[cfg(test)]
mod usb245;
mod upnext;
mod vstwin;
mod web;
mod webinfo; // 2.32: artist photos and album descriptions
mod work;

/// The headless app tests set process-wide variables (where results, settings,
/// the library and the player state live), so they run one at a time.
#[cfg(test)]
pub static TEST_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The player (2.24: in an Option, so that choosing another profile can close it before the
/// new one is made, `profilewin::switched()`).
struct GuiApp(Option<player::Player>);

impl eframe::App for GuiApp {
    /// 2.12: while the window is hidden eframe calls only this; the songs go on from here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(p) = self.0.as_mut() {
            p.logic(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // 2.24 (item 8): another profile was chosen: the player starts again for it
        if self.0.as_ref().is_some_and(|p| p.profiles.switch_to.is_some()) {
            if let Some(old) = self.0.take() {
                self.0 = Some(profilewin::switched(old, ui.ctx()));
            }
        }
        if let Some(p) = self.0.as_mut() {
            p.ui(ui);
            p.place_video(ui.ctx(), Some(frame)); // issue #13 item 31
        }
        // a tick for a tap and a buzz for a hold, as Android's own buttons give them
        #[cfg(target_os = "android")]
        android::haptics(ui.ctx());
        // what was copied goes on Android's clipboard (egui-winit has none there)
        #[cfg(target_os = "android")]
        android::clipboard(ui.ctx());
    }

    /// issue #13 item 9: on Android, the parts of the window under the status bar, the camera
    /// and the navigation bar (`android::safe_area_insets()`), so egui's content rect leaves
    /// them out (`Player::ui()`), and the touch screen known from the first frame
    /// (`android::touch_screen_known()`), so the first swipe scrolls; the keyboard's typing
    /// (`androidime`).
    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(insets) = android::safe_area_insets(ctx, raw_input) {
            raw_input.safe_area_insets = Some(insets);
        }
        android::touch_screen_known(raw_input);
        // what the keyboard typed since the last frame, and the keyboard shown or put away
        androidime::follow_focus(ctx, raw_input);
        raw_input.events.extend(androidime::take_events());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(p) = self.0.as_mut() {
            p.on_exit();
        }
    }
}

/// issue #13 item 9: where Android's NativeActivity starts the app (`crates/android` builds this
/// file as the library it loads).
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android::main(app);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // 2.5 (11c): the app checks a VST plugin in a process of its own (`vstwin::probe_command()`)
    if args.first().map(String::as_str) == Some(realhires::vsthost::PROBE_ARG) {
        std::process::exit(realhires::vsthost::probe_main(&args[1..]));
    }
    // 2.7 (item 6): and an add-on (`addonwin::probe_command()`)
    if args.first().map(String::as_str) == Some(realhires::addons::PROBE_ARG) {
        std::process::exit(realhires::addons::probe_main(&args[1..]));
    }
    // 2.8 (item 15): the update's helper, which swaps the new version in once the app has closed
    if args.first().map(String::as_str) == Some(realhires::update::APPLY_ARG) {
        let plan = args.get(1).map(std::path::PathBuf::from).unwrap_or_default();
        std::process::exit(realhires::update::apply_from(&plan));
    }
    // 2.41: the app's logo on the shortcuts of every user, with an administrator's permission
    #[cfg(windows)]
    if args.first().map(String::as_str) == Some(applogo::SHARED_ARG) {
        std::process::exit(applogo_win::shared_main(args.get(1).map(String::as_str).unwrap_or_default()));
    }
    // 2.55: the firewall lets paired devices reach the app, with an administrator's permission
    #[cfg(windows)]
    if args.first().map(String::as_str) == Some(firewall_win::ARG) {
        std::process::exit(firewall_win::main());
    }
    if args.iter().any(|a| a == "--version") {
        println!("universal-music-player {}", realhires::VERSION);
        return;
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("usage: universal-music-player [PATH...]\n\nUniversal Music Player: a music player with the Real-Hi-Res quality checker. Folders or files given here are opened in the Quality check page and scanned at once.");
        return;
    }
    let cfg = realhires::settings::load(None);
    // already here for the message below, in case the window cannot open
    realhires::i18n::set_language(&cfg.language);
    // 2.6 (12): the log, from the facts of this start on (and the threads that panic)
    realhires::applog::start_app(Some(cfg.output_device.clone()));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(realhires::APP_NAME)
        .with_inner_size([1280.0, 840.0])
        .with_min_inner_size([980.0, 620.0])
        .with_drag_and_drop(true);
    // issue #13 item 9: REALHIRES_WINDOW_SIZE=412x915 opens the window at a phone's size, to look
    // at the phone layout on a desktop (for contributors; the window cannot be made that narrow)
    if let Some((w, h)) = std::env::var("REALHIRES_WINDOW_SIZE")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))))
    {
        viewport = viewport.with_inner_size([w, h]).with_min_inner_size([w.min(320.0), h.min(480.0)]);
    }
    // 2.41: the user's logo, or the original
    if let Some(i) = applogo::icon() {
        viewport = viewport.with_icon(i);
    }
    // Wayland shows the icon of the menu entry with this name for the window
    #[cfg(target_os = "linux")]
    {
        viewport = viewport.with_app_id(applogo::DESKTOP_ID);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let res = eframe::run_native(
        realhires::APP_NAME,
        options,
        Box::new(move |cc| {
            let mut player = player::Player::new(&cc.egui_ctx, cfg, args);
            player.taskbar.attach(cc, &cc.egui_ctx); // 2.5: the Windows taskbar's buttons (nothing elsewhere)
            player.media.attach(cc, &cc.egui_ctx); // 2.17: the system's media controls
            player.logo.attach(cc, &cc.egui_ctx); // 2.41: the user's logo on the shortcuts, the Dock's app or the menu entry
            Ok(Box::new(GuiApp(Some(player))))
        }),
    );
    if let Err(e) = res {
        realhires::applog::error("app", &format!("The window could not be opened: {e}"));
        let text = realhires::tr!(
            "{app} cannot open its window: {e}\n\nThe desktop app needs a graphical desktop with OpenGL 2.0 or \
             newer (on Linux X11 or Wayland); updating the graphics driver usually helps. The command-line tool \
             `realhires` works without one.",
            app = realhires::APP_NAME,
            e = e
        );
        eprintln!("{text}");
        // a windowed program has no console on Windows, so say it where it can be seen
        #[cfg(not(target_os = "android"))]
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(realhires::APP_NAME)
            .set_description(&text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
        std::process::exit(1);
    }
}
