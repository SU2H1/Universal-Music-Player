//! TEMPORARY: what YouTube's player does in the player's own page, on CI's Windows and macOS.
#[cfg(any(windows, target_os = "macos"))]
#[path = "../src/webview.rs"]
#[allow(dead_code)]
mod webview;
#[cfg(not(any(windows, target_os = "macos")))]
fn main() {}
#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId};
    const PAGE: &str = include_str!("../src/videopage.html");
    // Me at the zoo; Big Buck Bunny; a big label's videos
    let ids: Vec<String> = std::env::args().skip(1).collect();
    struct App { ids: Vec<String>, n: usize, shot: usize, window: Option<Window>, view: Option<webview::View>, at: Instant }
    impl App {
        fn page(&self) -> webview::Show {
            let id = &self.ids[self.n];
            if let Some(u) = id.strip_prefix("url:") { return webview::Show::Address(u.into()); }
            let mut p = PAGE.replace("{id}", id).replace("{start}", "0").replace("{lang}", "en");
            // (the probe also says the state, the time and whether it is muted)
            p = p.replace("events: {", "events: { onReady: e => { window.pl = e.target; setInterval(() => document.title = 'state ' + pl.getPlayerState() + ' t ' + pl.getCurrentTime() + ' muted ' + pl.isMuted(), 500) }, ");
            webview::Show::Page(p)
        }
    }
    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() { return; }
            let w = el.create_window(Window::default_attributes().with_title("video_probe").with_inner_size(winit::dpi::PhysicalSize::new(1000, 700))).unwrap();
            let data = std::env::temp_dir().join("ump-probe");
            let v = webview::View::open(&w, &self.page(), [20, 20, 640, 360], &data, |u| println!("new window {u}"), Box::new(|s| println!("said {s:?}"))).expect("view");
            self.view = Some(v); self.window = Some(w); self.at = Instant::now();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(50)));
            let t = self.at.elapsed().as_secs();
            if t >= 14 && self.shot == self.n {
                self.shot += 1;
                self.view.as_ref().unwrap().probe();
                println!("{} address {:?}", self.ids[self.n], self.view.as_ref().unwrap().address());
                let f = format!("shot-{}.png", self.n);
                #[cfg(target_os = "macos")]
                let _ = std::process::Command::new("screencapture").args(["-x", &f]).status();
                #[cfg(windows)]
                let _ = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &format!("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; $g=[System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0,0,0,0,$i.Size); $i.Save(\"$PWD\\{f}\")")]).status();
            }
            if t >= 18 {
                self.n += 1;
                if self.n == self.ids.len() { self.view = None; el.exit(); return; }
                self.view.as_ref().unwrap().show(&self.page());
                self.at = Instant::now();
            }
        }
    }
    let mut app = App { ids, n: 0, shot: 0, window: None, view: None, at: Instant::now() };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
}
