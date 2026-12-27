//! Issue #13 item 31: the system's web view (`src/webview.rs`) in a real window, on Windows and
//! macOS (CI's runners have a desktop).  2.54: first a page of the player's own, as the one around
//! YouTube's player is: it says where it is and that a video was refused.  Then a small server on
//! this computer serves a page, which reports its size back: once when it has loaded and again
//! after the view was moved.  2.57: last, the page's video follows a song (`src/videofollow.js`; the
//! page has a player with the calls of YouTube's).  On Windows WebView2's own programs are started
//! before the view, as the player does (`webview::Start`).  A harness of its own, because a window
//! needs the main thread on macOS.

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
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId};

    // (the address as the error's number, since the player hears nothing else: 7 when it is right)
    const OWN: &str = "<!doctype html><title>Own</title><script>\
        window.ipc.postMessage('nothing the player knows');\
        window.ipc.postMessage('error ' + (location.origin == 'https://ump-video.localhost' ? 7 : 1));</script>";
    const PAGE: &str = "<!doctype html><title>Video</title><body style='margin:0;background:#264'><script>\
        const say = what => fetch('/' + what + '?' + Math.round(innerWidth * devicePixelRatio) + 'x' + Math.round(innerHeight * devicePixelRatio));\
        addEventListener('load', () => { say('loaded'); location.href = 'file:///'; });\
        addEventListener('resize', () => say('resized'));\
        var player = { at: 0, state: 2, muted: false, volume: 100,\
            isMuted() { return this.muted }, mute() { this.muted = true }, unMute() { this.muted = false },\
            setVolume(n) { this.volume = n }, getPlayerState() { return this.state }, getDuration() { return 60 },\
            getCurrentTime() { return this.at }, seekTo(t) { this.at = t },\
            playVideo() { this.state = 1 }, pauseVideo() { this.state = 2 } };\
        let was = '';\
        setInterval(() => {\
            const p = player, is = [p.state == 1 ? 'plays' : 'paused', p.muted ? 'silent' : 'heard', p.volume, Math.floor(p.at)].join('-');\
            if (is != was) fetch('/video-' + (was = is));\
        }, 100);</script>";

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, reports) = channel::<String>();
    let said = tx.clone();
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
        said: Sender<String>,
        window: Option<Window>,
        view: Option<webview::View>,
        moved: bool,
        /// what the page's video was told, and has yet to do
        follows: Vec<(webview::Follow, &'static str)>,
        done: bool,
        started: Instant,
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            let attributes = Window::default_attributes().with_title("webview_window").with_inner_size(winit::dpi::PhysicalSize::new(1000, 700));
            let window = el.create_window(attributes).unwrap();
            let data = std::env::temp_dir().join(format!("ump-webview-{}", std::process::id()));
            let said = self.said.clone();
            let tell = Box::new(move |s| said.send(format!("{s:?}")).unwrap());
            let own = webview::Show::Page(OWN.into());
            #[cfg(windows)]
            let start = webview::Start::new(&data, Box::new(|| println!("webview_window: WebView2's programs run")));
            #[cfg(windows)]
            while !start.done() {
                std::thread::sleep(Duration::from_millis(10));
            }
            let began = Instant::now();
            println!("webview_window: {} ms until the view is opened", self.started.elapsed().as_millis());
            let view = webview::View::open(&window, &own, [100, 60, 640, 360], &data, |_| {}, tell).expect("a web view");
            println!("webview_window: opening it took {} ms", began.elapsed().as_millis());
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
                    "Refused(7)" => {
                        println!("webview_window: the player's own page");
                        assert_eq!(view.address(), None, "it is no address to open in a browser");
                        view.follow(&webview::Follow { at: 0.0, playing: false, start: 0, follow: true, sound: false, volume: 1.0, over: false });
                        view.show(&webview::Show::Address(self.address.clone()));
                    }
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
                        // the song is at 75 seconds, so the video of 60 is at 15 the second time
                        let song = webview::Follow { at: 75.2, playing: true, start: 0, follow: true, sound: false, volume: 0.5, over: false };
                        let heard = webview::Follow { at: 20.2, sound: true, ..song };
                        let paused = webview::Follow { at: 30.2, playing: false, ..song };
                        self.follows = vec![(paused, "/video-paused-silent-50-30"), (heard, "/video-plays-heard-50-20"), (song, "/video-plays-silent-50-15")];
                        view.follow(&song);
                    }
                    does if self.follows.last().is_some_and(|(_, wanted)| does == *wanted) => {
                        self.follows.pop();
                        match self.follows.last() {
                            Some((next, _)) => view.follow(next),
                            None => {
                                self.done = true;
                                self.view = None;
                                el.exit();
                                return;
                            }
                        }
                    }
                    other => assert!(!other.starts_with("/loaded") && !other.starts_with("Refused"), "the page has the wrong size or address: {other}"),
                }
            }
        }
    }

    let mut app = App { address, reports, said, window: None, view: None, moved: false, follows: vec![], done: false, started: Instant::now() };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
    assert!(app.done);
    println!("webview_window: ok");
}
