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

#[cfg(any(windows, target_os = "macos"))]
pub use native::View;

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use std::path::Path;

    use wry::dpi::{PhysicalPosition, PhysicalSize};
    use wry::raw_window_handle::HasWindowHandle;
    use wry::{NewWindowResponse, PermissionResponse, Rect, WebContext, WebView, WebViewBuilder};

    /// A place in the window, in its pixels: left, top, width, height.
    pub type Place = [i32; 4];

    /// A web view inside the player's window.
    pub struct View {
        view: WebView,
        /// where the cookies are kept (Windows; the view must not outlive it)
        _context: WebContext,
        place: Place,
        shown: bool,
    }

    fn rect(p: Place) -> Rect {
        Rect {
            position: PhysicalPosition::new(p[0], p[1]).into(),
            size: PhysicalSize::new(p[2].max(1) as u32, p[3].max(1) as u32).into(),
        }
    }

    impl View {
        /// Opens `url` in a view at `place` of the window `parent`.  Its cookies (a consent
        /// given once, say) are kept in `data` on Windows and by the system on macOS.
        /// `open_link` gets the addresses that ask for a window of their own.
        pub fn open(parent: &impl HasWindowHandle, url: &str, place: Place, data: &Path, open_link: fn(&str)) -> Result<View, String> {
            let mut context = WebContext::new(Some(data.to_path_buf()));
            let view = WebViewBuilder::new_with_web_context(&mut context)
                .with_bounds(rect(place))
                .with_url(url)
                .with_background_color((0, 0, 0, 255))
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
                .build_as_child(parent)
                .map_err(|e| e.to_string())?;
            Ok(View { view, _context: context, place, shown: true })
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

        pub fn go_to(&self, url: &str) {
            let _ = self.view.load_url(url);
        }

        /// The address of the page it shows now.
        pub fn address(&self) -> Option<String> {
            self.view.url().ok().filter(|u| super::allowed(u) && !u.starts_with("about:"))
        }

        /// The keyboard goes back to the player.
        pub fn give_back_keyboard(&self) {
            let _ = self.view.focus_parent();
        }
    }
}

#[cfg(test)]
mod tests {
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
