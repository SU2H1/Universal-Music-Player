//! Issue #13 item 31: the system's web view (`src/webview.rs`) in a real window, on Windows and
//! macOS (CI's runners have a desktop).  A small server on this computer serves the page, which
//! reports its size back: once when it has loaded and again after the view was moved.  A
//! harness of its own, because a window needs the main thread on macOS.

#[cfg(any(windows, target_os = "macos"))]
#[path = "../src/webview.rs"]
#[allow(dead_code)]
mod webview;

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    println!("webview_window: the player shows no web view on this system");
}

#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId};

    const PAGE: &str = "<!doctype html><title>Video</title><body style='margin:0;background:#264'><script>\
        const say = what => fetch('/' + what + '?' + Math.round(innerWidth * devicePixelRatio) + 'x' + Math.round(innerHeight * devicePixelRatio));\
        addEventListener('load', () => { say('loaded'); location.href = 'file:///'; });\
        addEventListener('resize', () => say('resized'));</script>";

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, reports) = channel::<String>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let Some(first) = lines.next() else { return };
                lines.take_while(|l| !l.is_empty()).for_each(drop);
                let path = first.split(' ').nth(1).unwrap_or("/").to_string();
                let body = if path == "/" { PAGE } else { "" };
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                println!("webview_window: {path}");
                let _ = tx.send(path);
            });
        }
    });

    struct App {
        address: String,
        reports: Receiver<String>,
        window: Option<Window>,
        view: Option<webview::View>,
        moved: bool,
        done: bool,
        started: Instant,
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            let attributes = Window::default_attributes().with_title("webview_window").with_inner_size(winit::dpi::PhysicalSize::new(1000, 700));
            let window = el.create_window(attributes).unwrap();
            let data = std::env::temp_dir().join(format!("ump-webview-{}", std::process::id()));
            let view = webview::View::open(&window, &self.address, [100, 60, 640, 360], &data, |_| {}).expect("a web view");
            self.view = Some(view);
            self.window = Some(window);
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            if self.done {
                // (Windows asks once more after exit(), when the view is gone)
                return;
            }
            assert!(self.started.elapsed() < Duration::from_secs(150), "the page did not answer in time (moved: {})", self.moved);
            el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(30)));
            let view = self.view.as_mut().expect("the view");
            while let Ok(report) = self.reports.try_recv() {
                match report.as_str() {
                    "/loaded?640x360" => {
                        // hidden, shown again somewhere else, with another size
                        view.place(None);
                        view.place(Some([20, 40, 800, 450]));
                        self.moved = true;
                    }
                    "/resized?800x450" if self.moved => {
                        // (the page asked for a file of the computer, and stayed where it was)
                        assert_eq!(view.address().as_deref(), Some(self.address.as_str()));
                        view.give_back_keyboard();
                        self.done = true;
                        self.view = None;
                        el.exit();
                        return;
                    }
                    other => assert!(!other.starts_with("/loaded"), "the page has the wrong size: {other}"),
                }
            }
        }
    }

    let mut app = App { address, reports, window: None, view: None, moved: false, done: false, started: Instant::now() };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
    assert!(app.done);
    println!("webview_window: ok");
}
