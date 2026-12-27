//! The system's own web view, shown inside the player's window for a music video (issue #13 item
//! 31, `videowin.rs`): WebView2 on Windows and WKWebView on macOS, through `wry` (what Tauri
//! uses).  Both are part of the system, so nothing is bundled.  Linux has no such view of its own
//! (WebKitGTK would have to be linked), and Android opens the browser: `available()` is false
//! there, and the player opens the browser as before.
//!
//! The view is a window of the system over the player's own drawing, not something egui draws:
//! `View::place()` puts it where the window's content is, in pixels, and it hides whenever
//! something of the player lies over it (`videowin::covered()`).
//!
//! 2.54: it shows an address (`Show::Address`) or a page of the player's own (`Show::Page`,
//! `videopage.html` around YouTube's player for other sites).  YouTube plays only for a page that
//! says where it is (its error 153 otherwise), so the player's own page has the address `HOME`:
//! on Windows through a protocol of its own, which WebView2 shows as an https address, and on
//! macOS as the page's base address.  What the page says (`window.ipc.postMessage()`) comes back
//! as `Said`.
//!
//! 2.57: the video follows the song (`View::follow()`): `videofollow.js`, which is in every page of
//! the view, mutes, plays, moves and repeats the video as the player says (`Follow`), and says what
//! the user did on the page.
//!
//! `tests/webview_window.rs` opens a real one on CI's Windows and macOS runners.

/// Whether a page can be shown inside the player on this system.
#[cfg(not(test))]
pub fn available() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

/// In the tests: as the test says (false until then), so none opens a real page.
#[cfg(test)]
pub fn available() -> bool {
    fake::AVAILABLE.with(|a| a.get())
}

#[cfg(test)]
pub mod fake {
    thread_local! {
        pub static AVAILABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
}

/// Whether the view may go to `url`: web pages only (a page cannot open the computer's files or
/// start another program), and what pages use for their own empty frames.
#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
pub fn allowed(url: &str) -> bool {
    let u = url.trim_start().to_ascii_lowercase();
    ["https://", "http://", "about:blank", "about:srcdoc", "blob:https://", "blob:http://"].iter().any(|x| u.starts_with(x))
}

/// The address of the player's own page around a video (nothing answers there: the page is given
/// to the view, and the address is what YouTube's player is told of the page it is in).
pub const HOME: &str = "https://ump-video.localhost/";

/// What a view shows.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub enum Show {
    Address(String),
    /// a page of the player's own
    Page(String),
}

/// What a page said to the player.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub enum Said {
    /// the player's own page: YouTube's player will not play the video (its error's number)
    Refused(i32),
    /// the page went into full screen, or left it
    Full(bool),
    /// 2.57: the page's own button gave the video its sound (true) or took it
    Sound(bool),
    /// 2.57: the video is heard, and was played (true) or paused on the page
    Plays(bool),
    /// 2.57: the video has reached its end after the song's
    Over,
    /// 2.57: the video runs
    Shown,
    /// 2.57: the page has the keyboard now
    Focus,
}

/// 2.57: what the song does, for its video (`videofollow.js` says what the page makes of it).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub struct Follow {
    /// seconds into the song
    pub at: f64,
    pub playing: bool,
    /// where the song begins in the video (its address says so)
    pub start: u32,
    /// whether it is this song's video (false: one of a search, while another song plays)
    pub follow: bool,
    /// the video is heard, and the song is not
    pub sound: bool,
    /// the player's volume (0..1)
    pub volume: f32,
    /// the song has ended, and the video goes on to its own end
    pub over: bool,
}

impl Follow {
    /// Whether the page has to be told, when it was told `before` this long ago (it counts the
    /// seconds of the song itself).
    pub fn news(&self, before: &Follow, ago: std::time::Duration) -> bool {
        let at = before.at + if before.playing { ago.as_secs_f64() } else { 0.0 };
        ago.as_secs() >= 1 || (self.at - at).abs() > 0.3 || *self != Follow { at: self.at, ..*before }
    }

    #[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
    pub fn script(&self) -> String {
        let Follow { at, playing, start, follow, sound, volume, over } = self;
        format!("window.ump && ump({{ at: {at:.3}, playing: {playing}, start: {start}, follow: {follow}, sound: {sound}, volume: {volume:.3}, over: {over} }})")
    }
}

/// The message `text` of the page at `from` (None: nothing the player listens to; any page may
/// say anything).
#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
pub fn said(from: &str, text: &str) -> Option<Said> {
    match text {
        "full" => Some(Said::Full(true)),
        "unfull" => Some(Said::Full(false)),
        "sound" => Some(Said::Sound(true)),
        "silence" => Some(Said::Sound(false)),
        "play" => Some(Said::Plays(true)),
        "pause" => Some(Said::Plays(false)),
        "over" => Some(Said::Over),
        "shown" => Some(Said::Shown),
        "focus" => Some(Said::Focus),
        _ if from.starts_with(HOME) => text.strip_prefix("error ").and_then(|n| n.trim().parse().ok()).map(Said::Refused),
        _ => None,
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub use native::View;

#[cfg(windows)]
pub use start::Start;

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use std::path::Path;

    use wry::dpi::{PhysicalPosition, PhysicalSize};
    use wry::raw_window_handle::HasWindowHandle;
    use wry::{NewWindowResponse, PermissionResponse, Rect, WebContext, WebView, WebViewBuilder};

    use super::{Follow, Said, Show};

    /// A place in the window, in its pixels: left, top, width, height.
    pub type Place = [i32; 4];

    /// A web view inside the player's window.
    pub struct View {
        view: WebView,
        /// where the cookies are kept (Windows; the view must not outlive it)
        _context: WebContext,
        /// the player's own page, as the view asks for it
        #[cfg(windows)]
        page: std::sync::Arc<std::sync::Mutex<String>>,
        place: Place,
        shown: bool,
        zoom: f64,
    }

    /// The video follows the song (in the pages inside a page too: YouTube's player in the
    /// player's own page).
    const FOLLOW: &str = include_str!("videofollow.js");

    /// WebView2 keeps a page's full screen inside the view: the player is told, and gives the
    /// view the whole screen (WKWebView has a full screen of its own).
    #[cfg(windows)]
    const TELL_FULL: &str = "document.addEventListener('fullscreenchange', () => window.ipc.postMessage(document.fullscreenElement ? 'full' : 'unfull'));";

    /// What WebView2 shows until the page is drawn: white by itself, a flash in the dark place of
    /// a video.  A page of another site may count on white where it says no colour of its own.
    #[cfg(windows)]
    fn ground(show: &Show) -> (u8, u8, u8, u8) {
        match show {
            Show::Page(_) => (0, 0, 0, 255),
            Show::Address(_) => (255, 255, 255, 255),
        }
    }

    fn rect(p: Place) -> Rect {
        Rect {
            position: PhysicalPosition::new(p[0], p[1]).into(),
            size: PhysicalSize::new(p[2].max(1) as u32, p[3].max(1) as u32).into(),
        }
    }

    impl View {
        /// Opens `show` in a view at `place` of the window `parent`.  Its cookies (a consent
        /// given once, say) are kept in `data` on Windows and by the system on macOS.
        /// `open_link` gets the addresses that ask for a window of their own, `tell` what the
        /// page says.
        pub fn open(parent: &impl HasWindowHandle, show: &Show, place: Place, data: &Path, open_link: fn(&str), tell: Box<dyn Fn(Said)>) -> Result<View, String> {
            let mut context = WebContext::new(Some(data.to_path_buf()));
            let builder = WebViewBuilder::new_with_web_context(&mut context)
                .with_bounds(rect(place))
                .with_autoplay(true)
                .with_accept_first_mouse(true)
                .with_navigation_handler(|url| super::allowed(&url))
                .with_new_window_req_handler(move |url, _| {
                    if super::allowed(&url) {
                        open_link(&url);
                    }
                    NewWindowResponse::Deny
                })
                .with_download_started_handler(|_, _| false)
                .with_permission_handler(|_| PermissionResponse::Deny)
                .with_initialization_script_for_main_only(FOLLOW, false)
                .with_ipc_handler(move |r| {
                    if let Some(said) = super::said(&r.uri().to_string(), r.body()) {
                        tell(said);
                    }
                });
            #[cfg(windows)]
            let page = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            #[cfg(windows)]
            let builder = {
                use wry::WebViewBuilderExtWindows;
                let page = page.clone();
                builder
                    .with_background_color(ground(show))
                    .with_https_scheme(true)
                    .with_custom_protocol("ump-video".into(), move |_, _| {
                        let html = page.lock().unwrap().clone().into_bytes();
                        wry::http::Response::builder()
                            .header("Content-Type", "text/html; charset=utf-8")
                            .header("Cache-Control", "no-store")
                            .body(std::borrow::Cow::Owned(html))
                            .expect("a response")
                    })
                    .with_initialization_script_for_main_only(TELL_FULL, true)
            };
            let view = builder.build_as_child(parent).map_err(|e| e.to_string())?;
            let view = View {
                view,
                _context: context,
                #[cfg(windows)]
                page,
                place,
                shown: true,
                zoom: 1.0,
            };
            view.show(show);
            Ok(view)
        }

        /// Shows another page.
        pub fn show(&self, show: &Show) {
            #[cfg(windows)]
            let _ = self.view.set_background_color(ground(show));
            match show {
                Show::Address(url) => {
                    let _ = self.view.load_url(url);
                }
                #[cfg(windows)]
                Show::Page(html) => {
                    *self.page.lock().unwrap() = html.clone();
                    let _ = self.view.load_url(super::HOME);
                }
                #[cfg(target_os = "macos")]
                Show::Page(html) => {
                    use objc2::rc::Retained;
                    use objc2::runtime::AnyObject;
                    use objc2_foundation::{NSString, NSURL};
                    use wry::WebViewExtMacOS;
                    let web = self.view.webview();
                    let Some(home) = NSURL::URLWithString(&NSString::from_str(super::HOME)) else { return };
                    // SAFETY: WKWebView's loadHTMLString:baseURL: takes a string and an address and
                    // returns a WKNavigation or nil; the view lives on this (the main) thread
                    let _: Option<Retained<AnyObject>> = unsafe { objc2::msg_send![&*web, loadHTMLString: &*NSString::from_str(html), baseURL: &*home] };
                }
            }
        }

        /// Shows the view at `place`, or hides it (None).
        pub fn place(&mut self, place: Option<Place>) {
            if let Some(p) = place.filter(|p| *p != self.place) {
                if self.view.set_bounds(rect(p)).is_ok() {
                    self.place = p;
                }
            }
            if place.is_some() != self.shown && self.view.set_visible(place.is_some()).is_ok() {
                self.shown = place.is_some();
            }
        }

        /// The address of the page it shows now (None: the player's own page).
        pub fn address(&self) -> Option<String> {
            self.view.url().ok().filter(|u| super::allowed(u) && !u.starts_with("about:") && !u.starts_with(super::HOME))
        }

        /// 2.57: tells the page what the song does.
        pub fn follow(&self, song: &Follow) {
            let _ = self.view.evaluate_script(&song.script());
        }

        /// Draws the page smaller (below 1.0): a page made for a whole browser window, in a place
        /// that is much smaller.
        pub fn zoom(&mut self, zoom: f64) {
            if (zoom - self.zoom).abs() > 0.005 && self.view.zoom(zoom).is_ok() {
                self.zoom = zoom;
            }
        }

        /// The keyboard goes back to the player.
        pub fn give_back_keyboard(&self) {
            let _ = self.view.focus_parent();
        }
    }
}

/// WebView2's own programs, started before the view is opened in the window.  `View::open()` waits
/// for them in the window's thread: several seconds the first time, while the window stands still.
/// So a view that nobody sees is opened first, in a thread of its own; with the programs running,
/// the one in the window takes a moment.
#[cfg(windows)]
mod start {
    use std::num::NonZeroIsize;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
    use std::sync::Arc;
    use std::time::Duration;

    use windows::core::w;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging as win;
    use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
    use wry::{WebContext, WebViewBuilder};

    /// The programs run at least as long as this is kept.
    pub struct Start {
        done: Arc<AtomicBool>,
        _keep: Sender<()>,
    }

    impl Start {
        /// Starts them for the views of `data` (`View::open()`), and calls `tell` once they run,
        /// or did not start: then the view itself says why.
        pub fn new(data: &Path, tell: Box<dyn FnOnce() + Send>) -> Start {
            let done = Arc::new(AtomicBool::new(false));
            let (keep, kept) = channel();
            let (data, end) = (data.to_path_buf(), Told(done.clone(), Some(tell)));
            let _ = std::thread::Builder::new().name("webview-start".into()).spawn(move || open(&data, end, &kept));
            Start { done, _keep: keep }
        }

        /// The view in the window can be opened.
        pub fn done(&self) -> bool {
            self.done.load(Ordering::Acquire)
        }
    }

    /// Says that it is done, however the thread ends.
    struct Told(Arc<AtomicBool>, Option<Box<dyn FnOnce() + Send>>);

    impl Drop for Told {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
            if let Some(tell) = self.1.take() {
                tell();
            }
        }
    }

    fn open(data: &Path, end: Told, kept: &Receiver<()>) {
        let Some(window) = Unseen::new() else { return };
        let mut context = WebContext::new(Some(data.to_path_buf()));
        // (WebView2 lets all views of a folder share its programs only when they ask for the same,
        // and `with_autoplay()` is one of the things asked)
        let view = WebViewBuilder::new_with_web_context(&mut context).with_visible(false).with_autoplay(true).build_as_child(&window);
        drop(end);
        while view.is_ok() && matches!(kept.recv_timeout(Duration::from_millis(15)), Err(RecvTimeoutError::Timeout)) {
            pump();
        }
    }

    /// Windows sends the thread's windows and WebView2's answers through its messages.
    fn pump() {
        let mut m = win::MSG::default();
        // SAFETY: the message is a plain structure of this function, and only this thread's
        // messages are taken
        unsafe {
            while win::PeekMessageW(&mut m, None, 0, 0, win::PM_REMOVE).as_bool() {
                let _ = win::TranslateMessage(&m);
                win::DispatchMessageW(&m);
            }
        }
    }

    /// A window that is never shown.
    struct Unseen(HWND);

    impl Unseen {
        fn new() -> Option<Unseen> {
            // SAFETY: a plain window of a class of the system's, without a parent or data of ours
            let made = unsafe { win::CreateWindowExW(win::WINDOW_EX_STYLE(0), w!("STATIC"), None, win::WS_POPUP, 0, 0, 16, 16, None, None, None, None) };
            made.ok().map(Unseen)
        }
    }

    impl Drop for Unseen {
        fn drop(&mut self) {
            // SAFETY: made by this thread, and closed once
            let _ = unsafe { win::DestroyWindow(self.0) };
        }
    }

    impl HasWindowHandle for Unseen {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let hwnd = NonZeroIsize::new(self.0 .0 as isize).ok_or(HandleError::Unavailable)?;
            // SAFETY: the window lives as long as `self`
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(hwnd))) })
        }
    }
}

#[cfg(test)]
mod tests {
    /// 2.54: what the player listens to: an error only from its own page, full screen from any.
    #[test]
    fn a_page_says_only_what_the_player_knows_254() {
        use super::{said, Said, HOME};
        assert_eq!(said(HOME, "error 150"), Some(Said::Refused(150)));
        assert_eq!(said("https://www.youtube.com/watch?v=x", "error 150"), None);
        assert_eq!(said("https://www.youtube.com/watch?v=x", "full"), Some(Said::Full(true)));
        assert_eq!(said(HOME, "unfull"), Some(Said::Full(false)));
        // 2.57: what the user did with the video
        assert_eq!([said(HOME, "sound"), said("https://a.b/", "silence")], [Some(Said::Sound(true)), Some(Said::Sound(false))]);
        assert_eq!([said(HOME, "play"), said(HOME, "pause"), said(HOME, "over")], [Some(Said::Plays(true)), Some(Said::Plays(false)), Some(Said::Over)]);
        assert_eq!([said(HOME, "shown"), said(HOME, "focus")], [Some(Said::Shown), Some(Said::Focus)]);
        for no in ["", "error", "error x", "stop", "Full"] {
            assert_eq!(said(HOME, no), None, "{no}");
        }
    }

    /// 2.57: what a page gets of the song, as `videofollow.js` reads it.
    #[test]
    fn the_song_as_the_page_gets_it_257() {
        let song = super::Follow { at: 61.23456, playing: true, start: 43, follow: true, sound: false, volume: 0.25, over: false };
        assert_eq!(song.script(), "window.ump && ump({ at: 61.235, playing: true, start: 43, follow: true, sound: false, volume: 0.250, over: false })");
        let (soon, later) = (std::time::Duration::from_millis(400), std::time::Duration::from_secs(1));
        assert!(!super::Follow { at: 61.6, ..song }.news(&song, soon) && super::Follow { at: 62.2, ..song }.news(&song, later));
        assert!(super::Follow { at: 90.0, ..song }.news(&song, soon) && super::Follow { at: 61.6, sound: true, ..song }.news(&song, soon));
        let script = include_str!("videofollow.js");
        for name in ["at", "playing", "start", "follow", "sound", "volume", "over"] {
            assert!(script.contains(&format!("song.{name}")) || script.contains(&format!("s.{name}")), "{name}");
        }
    }

    #[test]
    fn only_web_pages_are_allowed() {
        for ok in ["https://www.youtube.com/watch?v=x", "http://example.com", "about:blank", "blob:https://www.youtube.com/1", "HTTPS://A.B"] {
            assert!(super::allowed(ok), "{ok}");
        }
        for no in ["file:///etc/passwd", "javascript:alert(1)", "ms-settings:display", "itunes:x", "data:text/html,x", "about:config", ""] {
            assert!(!super::allowed(no), "{no}");
        }
    }
}
