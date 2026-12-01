//! Previous, Play/Pause and Next on the Windows taskbar (2.5, docs/player-spec.md "2.5"
//! item 6), as `realhires/taskbar.py` does it in the Tk app.
//!
//! On Windows the player adds a thumbnail toolbar to its taskbar button (the preview
//! shown while the pointer rests on it): Previous, Play or Pause (icon and tooltip follow
//! the state) and Next, disabled as the playback bar's buttons are, with icons drawn by
//! `realhires::taskbar` (white, or black on the light taskbar).  `Taskbar::attach()`
//! (main.rs, with eframe's window) subclasses the window with `SetWindowSubclass`
//! (comctl32, looked up at run time so that nothing is imported at load time); the
//! subclass procedure only queues what arrived ("TaskbarButtonCreated", a
//! `THBN_CLICKED` `WM_COMMAND`, a changed setting or DPI) and asks egui for a frame,
//! and the player's frame (`Player::taskbar_tick()`) drains the queue, adds the buttons
//! with `ITaskbarList3::ThumbBarAddButtons` (again when Explorer made the taskbar
//! button again), updates them with `ThumbBarUpdateButtons` when the state, the
//! language or the look changes, and acts on the clicks.  Any failure leaves the app
//! without the toolbar and is never shown.  On other systems nothing happens, except
//! that `click()` (tests) still reaches the player.

use std::collections::VecDeque;

use realhires::taskbar::{self as tb, Action, Button};

/// The thumbnail toolbar of the player's window.
#[derive(Default)]
pub struct Taskbar {
    /// clicks put in by `click()` (tests)
    clicks: VecDeque<Action>,
    /// the state last given (a song loaded, playing)
    pub state: Option<(bool, bool)>,
    /// why the toolbar is not there (for tests and debugging; never shown)
    #[allow(dead_code)]
    pub error: String,
    #[cfg(windows)]
    win: Option<win::ThumbBar>,
}

impl Taskbar {
    /// Set the toolbar up on the app's window (main.rs gives eframe's `CreationContext`).
    /// Does nothing outside Windows.
    #[allow(unused_variables)]
    pub fn attach(&mut self, window: &impl winit::raw_window_handle::HasWindowHandle, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            use winit::raw_window_handle::RawWindowHandle;
            let hwnd = match window.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => windows::Win32::Foundation::HWND(h.hwnd.get() as *mut core::ffi::c_void),
                Ok(_) => return,
                Err(e) => {
                    self.error = format!("no window handle: {e}");
                    return;
                }
            };
            self.attach_hwnd(hwnd, ctx);
        }
    }

    #[cfg(windows)]
    pub fn attach_hwnd(&mut self, hwnd: windows::Win32::Foundation::HWND, ctx: &egui::Context) {
        self.win = None;
        match win::ThumbBar::attach(hwnd, ctx.clone()) {
            Ok(w) => self.win = Some(w),
            Err(e) => self.error = e,
        }
    }

    /// As a click on the toolbar's `action` button does (tests).
    #[allow(dead_code)]
    pub fn click(&mut self, action: Action) {
        self.clicks.push_back(action);
    }

    /// The buttons as they are (or would be) shown now.
    #[allow(dead_code)]
    pub fn buttons(&self) -> [Button; 3] {
        let (has, playing) = self.state.unwrap_or((false, false));
        tb::buttons(has, playing)
    }

    /// Tell the toolbar the player's state; returns the actions clicked since the last poll.
    pub fn poll(&mut self, has_song: bool, playing: bool) -> Vec<Action> {
        self.state = Some((has_song, playing));
        #[allow(unused_mut)] // extended on Windows only
        let mut clicks: Vec<Action> = self.clicks.drain(..).collect();
        #[cfg(windows)]
        if let Some(w) = self.win.as_mut() {
            clicks.extend(w.poll((has_song, playing)));
            if w.dead() {
                self.win = None; // the window is gone (the subclass removed itself)
            }
        }
        clicks
    }

    /// Show a new state at once (after acting on a click), without taking clicks.
    pub fn show(&mut self, has_song: bool, playing: bool) {
        self.state = Some((has_song, playing));
        #[cfg(windows)]
        if let Some(w) = self.win.as_mut() {
            w.show((has_song, playing));
        }
    }

    /// Whether the Windows toolbar is attached (always false elsewhere).
    #[allow(dead_code)]
    pub fn attached(&self) -> bool {
        #[cfg(windows)]
        {
            self.win.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

impl crate::player::Player {
    /// The player's hook, every frame: tell the toolbar the state and do what a click
    /// asked, as the playback bar's buttons do (Previous and Next only while a song is
    /// loaded, where they are enabled).
    pub(crate) fn taskbar_tick(&mut self) {
        let clicks = self.taskbar.poll(self.now.is_some(), self.is_playing());
        for a in &clicks {
            let has = self.now.is_some();
            match a {
                Action::PlayPause => self.toggle_play(),
                Action::Previous if has => self.previous(),
                Action::Next if has => self.next(),
                _ => {}
            }
        }
        if !clicks.is_empty() {
            let (has, playing) = (self.now.is_some(), self.is_playing());
            self.taskbar.show(has, playing);
        }
    }
}

#[cfg(windows)]
mod win {
    //! The Windows side: the subclass, `ITaskbarList3` and the icons.

    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, OnceLock};

    use realhires::i18n;
    use realhires::taskbar::{self as tb, Action, Icon};
    use windows::core::{s, w, BOOL, PCSTR, PCWSTR};
    use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, WPARAM};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TaskbarList, SUBCLASSPROC, THBF_DISABLED, THBF_ENABLED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, CreateIcon, DestroyIcon, IsWindowVisible, RegisterWindowMessageW, HICON, MSGFLT_ALLOW,
    };

    /// What the subclass procedure saw.
    pub enum Event {
        Click(Action),
        Created,
        Look,
    }

    type SetSubclass = unsafe extern "system" fn(HWND, SUBCLASSPROC, usize, usize) -> BOOL;
    type RemoveSubclass = unsafe extern "system" fn(HWND, SUBCLASSPROC, usize) -> BOOL;
    type DefSubclass = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    type DpiForWindow = unsafe extern "system" fn(HWND) -> u32;

    /// comctl32's subclass functions, looked up by name (else by their ordinals 410, 412
    /// and 413), so that a comctl32 without them only means no toolbar.
    #[derive(Clone, Copy)]
    struct Comctl {
        set: SetSubclass,
        remove: RemoveSubclass,
        def: DefSubclass,
    }

    fn comctl() -> Option<Comctl> {
        static FNS: OnceLock<Option<Comctl>> = OnceLock::new();
        *FNS.get_or_init(|| unsafe {
            let lib = LoadLibraryW(w!("comctl32.dll")).ok()?;
            let find = |name: PCSTR, ordinal: usize| GetProcAddress(lib, name).or_else(|| GetProcAddress(lib, PCSTR(ordinal as *const u8)));
            let set = find(s!("SetWindowSubclass"), 410)?;
            let remove = find(s!("RemoveWindowSubclass"), 412)?;
            let def = find(s!("DefSubclassProc"), 413)?;
            Some(Comctl {
                set: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetSubclass>(set),
                remove: std::mem::transmute::<unsafe extern "system" fn() -> isize, RemoveSubclass>(remove),
                def: std::mem::transmute::<unsafe extern "system" fn() -> isize, DefSubclass>(def),
            })
        })
    }

    /// `GetDpiForWindow` (Windows 10 1607 and newer), looked up at run time.
    fn dpi_for_window() -> Option<DpiForWindow> {
        static FN: OnceLock<Option<DpiForWindow>> = OnceLock::new();
        *FN.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let f = GetProcAddress(user32, s!("GetDpiForWindow"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, DpiForWindow>(f))
        })
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Whether Windows shows its light taskbar (`SystemUsesLightTheme`; missing = dark).
    pub fn light_taskbar() -> bool {
        let (key, value) = (wide(tb::PERSONALIZE_KEY), wide(tb::LIGHT_VALUE));
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut data as *mut u32 as *mut c_void),
                Some(&mut size),
            )
        };
        tb::light_taskbar((err == ERROR_SUCCESS).then_some(data))
    }

    /// What the subclass procedure needs: shared with `ThumbBar` through an `Arc`, one
    /// reference of which the subclass holds (its `dwRefData`).
    struct Hook {
        tx: Sender<Event>,
        ctx: egui::Context,
        created_msg: u32,
        destroyed: AtomicBool,
        fns: Comctl,
    }

    impl Hook {
        fn send(&self, e: Event) {
            let _ = self.tx.send(e);
            self.ctx.request_repaint();
        }
    }

    unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, data: usize) -> LRESULT {
        let hook = &*(data as *const Hook);
        let fns = hook.fns;
        if msg == tb::WM_COMMAND {
            if let Some(a) = tb::decode_command(wparam.0 as u64) {
                hook.send(Event::Click(a));
                return LRESULT(0);
            }
        } else if msg == tb::WM_NCDESTROY {
            // the window goes: take the subclass away, and with it its reference
            hook.destroyed.store(true, Ordering::SeqCst);
            let _ = (fns.remove)(hwnd, Some(subclass_proc), id);
            drop(Arc::from_raw(data as *const Hook));
            return (fns.def)(hwnd, msg, wparam, lparam);
        } else if msg != 0 && msg == hook.created_msg {
            hook.send(Event::Created);
        } else if msg == tb::WM_SETTINGCHANGE || msg == tb::WM_DPICHANGED {
            hook.send(Event::Look);
        }
        (fns.def)(hwnd, msg, wparam, lparam)
    }

    /// Each toolbar its own subclass id, so that two never share one.
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0x5442_0001);

    /// The state shown: the buttons (id, icon, tooltip as shown, enabled) and the look.
    type Shown = (Vec<(u32, Icon, String, bool)>, (u32, bool));

    pub struct ThumbBar {
        hwnd: HWND,
        hook: Arc<Hook>,
        /// the subclass's reference (`Arc::into_raw`), None once it is removed
        hook_ref: Option<*const Hook>,
        id: usize,
        rx: Receiver<Event>,
        list: Option<ITaskbarList3>,
        icons: Vec<(Icon, HICON)>,
        look: (u32, bool),
        added: bool,
        applied: Option<Shown>,
        com: bool,
        state: (bool, bool),
        pub last_error: String,
    }

    impl ThumbBar {
        pub fn attach(hwnd: HWND, ctx: egui::Context) -> Result<ThumbBar, String> {
            let fns = comctl().ok_or("comctl32 has no SetWindowSubclass")?;
            let created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                return Err(format!("CoInitializeEx failed: {hr:?}"));
            }
            let (tx, rx) = channel();
            let hook = Arc::new(Hook { tx, ctx, created_msg, destroyed: AtomicBool::new(false), fns });
            let mut bar = ThumbBar {
                hwnd,
                hook,
                hook_ref: None,
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                rx,
                list: None,
                icons: vec![],
                look: (0, false),
                added: false,
                applied: None,
                com: hr.is_ok(), // S_OK or S_FALSE: to be undone
                state: (false, false),
                last_error: String::new(),
            };
            // from here on, dropping `bar` undoes what was done
            let list: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_ALL) }.map_err(|e| format!("CoCreateInstance(TaskbarList) failed: {e}"))?;
            unsafe { list.HrInit() }.map_err(|e| format!("ITaskbarList3::HrInit failed: {e}"))?;
            bar.list = Some(list);
            bar.make_icons()?;
            unsafe {
                // an elevated app still hears Explorer and the clicks
                let _ = ChangeWindowMessageFilterEx(hwnd, created_msg, MSGFLT_ALLOW, None);
                let _ = ChangeWindowMessageFilterEx(hwnd, tb::WM_COMMAND, MSGFLT_ALLOW, None);
            }
            let raw = Arc::into_raw(bar.hook.clone());
            if !unsafe { (fns.set)(hwnd, Some(subclass_proc), bar.id, raw as usize) }.as_bool() {
                drop(unsafe { Arc::from_raw(raw) });
                return Err("SetWindowSubclass failed".into());
            }
            bar.hook_ref = Some(raw);
            if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                bar.add(); // the taskbar button may be there already
            }
            Ok(bar)
        }

        /// The window was destroyed (the subclass removed itself).
        pub fn dead(&self) -> bool {
            self.hook.destroyed.load(Ordering::SeqCst)
        }

        pub fn poll(&mut self, state: (bool, bool)) -> Vec<Action> {
            self.state = state;
            let events: Vec<Event> = self.rx.try_iter().collect();
            let mut clicks = vec![];
            for e in events {
                match e {
                    Event::Click(a) => clicks.push(a),
                    Event::Created => self.add(),
                    Event::Look => {
                        if self.make_icons().unwrap_or(false) {
                            self.applied = None; // shown again with the new icons
                        }
                    }
                }
            }
            self.show(state);
            clicks
        }

        pub fn show(&mut self, state: (bool, bool)) {
            self.state = state;
            if !self.added || self.dead() {
                return;
            }
            let want = self.wanted();
            if self.applied.as_ref() != Some(&want) && self.send(false) {
                self.applied = Some(want);
            }
        }

        /// (Re)make the icons for the DPI and the taskbar's colour; true when they changed.
        fn make_icons(&mut self) -> Result<bool, String> {
            let dpi = dpi_for_window().map(|f| unsafe { f(self.hwnd) }).filter(|&d| d > 0).unwrap_or(tb::BASE_DPI);
            let look = (tb::icon_size(dpi), light_taskbar());
            if look == self.look && !self.icons.is_empty() {
                return Ok(false);
            }
            let (size, light) = look;
            let mut icons = vec![];
            for icon in Icon::ALL {
                let rgba = tb::icon_rgba(icon, size, light);
                let (and, bgra) = (tb::and_mask(&rgba, size), tb::icon_bgra(&rgba));
                match unsafe { CreateIcon(None, size as i32, size as i32, 1, 32, and.as_ptr(), bgra.as_ptr()) } {
                    Ok(h) => icons.push((icon, h)),
                    Err(e) => {
                        for (_, h) in icons {
                            let _ = unsafe { DestroyIcon(h) };
                        }
                        return Err(format!("CreateIcon failed: {e}"));
                    }
                }
            }
            self.free_icons();
            self.icons = icons;
            self.look = look;
            Ok(true)
        }

        fn free_icons(&mut self) {
            for (_, h) in self.icons.drain(..) {
                let _ = unsafe { DestroyIcon(h) };
            }
        }

        fn wanted(&self) -> Shown {
            let buttons = tb::buttons(self.state.0, self.state.1);
            (buttons.iter().map(|b| (b.id, b.icon, i18n::tr(b.tooltip).to_string(), b.enabled)).collect(), self.look)
        }

        fn array(&self) -> Vec<THUMBBUTTON> {
            tb::buttons(self.state.0, self.state.1)
                .iter()
                .map(|b| THUMBBUTTON {
                    dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                    iId: b.id,
                    iBitmap: 0,
                    hIcon: self.icons.iter().find(|(i, _)| *i == b.icon).map(|(_, h)| *h).unwrap_or_default(),
                    szTip: tb::tip_units(i18n::tr(b.tooltip)),
                    dwFlags: if b.enabled { THBF_ENABLED } else { THBF_DISABLED },
                })
                .collect()
        }

        /// ThumbBarAddButtons (`add`) or ThumbBarUpdateButtons; true when it worked.
        fn send(&mut self, add: bool) -> bool {
            let Some(list) = self.list.clone() else { return false };
            let buttons = self.array();
            let res = unsafe {
                if add {
                    list.ThumbBarAddButtons(self.hwnd, &buttons)
                } else {
                    list.ThumbBarUpdateButtons(self.hwnd, &buttons)
                }
            };
            if let Err(e) = &res {
                self.last_error = e.to_string();
            }
            res.is_ok()
        }

        /// Put the buttons on the taskbar button (after it was made, or made again).
        fn add(&mut self) {
            if self.dead() {
                return;
            }
            if self.send(true) || self.send(false) {
                self.added = true;
                self.applied = Some(self.wanted());
            }
        }
    }

    impl Drop for ThumbBar {
        fn drop(&mut self) {
            if let Some(raw) = self.hook_ref.take() {
                if !self.dead() && unsafe { (self.hook.fns.remove)(self.hwnd, Some(subclass_proc), self.id) }.as_bool() {
                    drop(unsafe { Arc::from_raw(raw) });
                }
            }
            self.free_icons();
            self.list = None;
            if self.com {
                unsafe { CoUninitialize() };
            }
        }
    }

    #[cfg(test)]
    mod tests {
        //! Windows only (CI's Windows runner): a real window of our own, the toolbar
        //! attached to it, "TaskbarButtonCreated" and every button's click sent to it,
        //! a menu's command left alone, and the window destroyed while attached.
        use super::*;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW, CW_USEDEFAULT, WINDOW_EX_STYLE, WNDCLASSW,
            WS_OVERLAPPEDWINDOW,
        };

        unsafe extern "system" fn plain_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        fn window() -> HWND {
            unsafe {
                let instance = GetModuleHandleW(None).expect("GetModuleHandleW");
                let class = w!("UniversalMusicPlayerTaskbarTest");
                let wc = WNDCLASSW { lpfnWndProc: Some(plain_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
                RegisterClassW(&wc); // 0 when another test registered it first
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!("Universal Music Player taskbar test"),
                    WS_OVERLAPPEDWINDOW,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    320,
                    200,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )
                .expect("CreateWindowExW")
            }
        }

        fn send(hwnd: HWND, msg: u32, wparam: usize) -> isize {
            unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(0))) }.0
        }

        #[test]
        fn the_toolbar_hears_its_window() {
            let hwnd = window();
            let mut bar = ThumbBar::attach(hwnd, egui::Context::default()).unwrap_or_else(|e| panic!("attaching failed: {e}"));
            assert!(bar.list.is_some(), "ITaskbarList3 was made");
            assert_eq!(bar.icons.len(), 4, "the four icons were made");
            assert!(bar.look.0 >= 16);
            let created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
            assert_eq!(created, bar.hook.created_msg);
            // Explorer's message: the buttons are added (that it works needs a taskbar
            // button, which a hidden test window may not have, so it is not required)
            send(hwnd, created, 0);
            assert!(bar.poll((true, false)).is_empty());
            eprintln!("toolbar added: {} {}", bar.added, bar.last_error);
            for a in Action::ALL {
                assert_eq!(send(hwnd, tb::WM_COMMAND, tb::command_wparam(a.id(), tb::THBN_CLICKED)), 0);
                assert_eq!(bar.poll((true, true)), vec![a], "the click on {a:?}");
                // a menu's command with the same id is the window's, not a click
                send(hwnd, tb::WM_COMMAND, a.id() as usize);
                assert!(bar.poll((true, true)).is_empty(), "a menu command taken as {a:?}");
            }
            // two clicks before a poll come out in order
            send(hwnd, tb::WM_COMMAND, tb::command_wparam(Action::Next.id(), tb::THBN_CLICKED));
            send(hwnd, tb::WM_COMMAND, tb::command_wparam(Action::PlayPause.id(), tb::THBN_CLICKED));
            assert_eq!(bar.poll((false, false)), vec![Action::Next, Action::PlayPause]);
            // a changed setting makes the icons again only when the look changed
            send(hwnd, tb::WM_SETTINGCHANGE, 0);
            assert!(bar.poll((false, false)).is_empty());
            assert_eq!(bar.icons.len(), 4);
            // taken away: the subclass's reference goes with it, the window lives on
            assert_eq!(Arc::strong_count(&bar.hook), 2);
            let hook = bar.hook.clone();
            drop(bar);
            assert_eq!(Arc::strong_count(&hook), 1, "the subclass let go of its reference");
            send(hwnd, tb::WM_COMMAND, tb::command_wparam(Action::Next.id(), tb::THBN_CLICKED));
            assert!(!hook.destroyed.load(Ordering::SeqCst));
            // a second toolbar on the same window, then the window destroyed under it
            let mut bar = ThumbBar::attach(hwnd, egui::Context::default()).expect("attaching again");
            send(hwnd, tb::WM_COMMAND, tb::command_wparam(Action::Previous.id(), tb::THBN_CLICKED));
            assert_eq!(bar.poll((true, false)), vec![Action::Previous]);
            unsafe { DestroyWindow(hwnd) }.expect("DestroyWindow");
            assert!(bar.dead(), "WM_NCDESTROY was seen");
            assert_eq!(Arc::strong_count(&bar.hook), 1, "the subclass removed itself");
            assert!(bar.poll((true, false)).is_empty());
            drop(bar); // nothing left to remove
        }

        #[test]
        fn the_players_taskbar_attaches_and_takes_clicks() {
            let hwnd = window();
            let mut t = crate::taskbar::Taskbar::default();
            t.attach_hwnd(hwnd, &egui::Context::default());
            assert!(t.attached(), "not attached: {}", t.error);
            send(hwnd, tb::WM_COMMAND, tb::command_wparam(Action::PlayPause.id(), tb::THBN_CLICKED));
            t.click(Action::Next);
            assert_eq!(t.poll(true, false), vec![Action::Next, Action::PlayPause]);
            t.show(true, true);
            assert_eq!(t.buttons()[1].icon, Icon::Pause);
            unsafe { DestroyWindow(hwnd) }.expect("DestroyWindow");
            assert!(t.poll(true, true).is_empty());
            assert!(!t.attached(), "a destroyed window's toolbar is dropped");
        }

        #[test]
        fn the_light_taskbar_is_read() {
            // whatever this machine has: reading must not fail or panic
            let _ = light_taskbar();
        }
    }
}

#[cfg(test)]
mod tests {
    //! On every system: the player's hook, with clicks put in as the toolbar would.
    use super::*;
    use crate::player::Player;
    use egui::{pos2, vec2, Rect};
    use realhires::settings::Settings;
    use realhires::{i18n, musiclib, playerstate};
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn song(dir: &std::path::Path, title: &str, n: u32) -> String {
        let d = dir.join("Taskbar Album");
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=44100:duration=20", 300 + 40 * n);
        let meta = [format!("title={title}"), "artist=Taskbar Band".to_string(), "album=Taskbar Album".to_string(), format!("track={n}")];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    fn frame(ctx: &egui::Context, p: &mut Player) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), ..Default::default() };
        ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            frame(ctx, p);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn current(p: &Player) -> Option<String> {
        p.now.as_ref().map(|n| n.path.clone())
    }

    #[test]
    fn taskbar_clicks_do_what_the_playback_bar_does() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-taskbar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let songs = [song(&music, "First Light", 1), song(&music, "Second Wind", 2), song(&music, "Third Rail", 3)];
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && p.library_status().is_none());

        // nothing plays: Previous and Next are disabled, and their clicks do nothing
        frame(&ctx, &mut p);
        assert_eq!(p.taskbar.state, Some((false, false)));
        assert_eq!(p.taskbar.buttons().map(|b| b.enabled), [false, true, false]);
        assert_eq!(p.taskbar.buttons()[1].tooltip, "Play");
        p.taskbar.click(Action::Next);
        p.taskbar.click(Action::Previous);
        frame(&ctx, &mut p);
        assert!(current(&p).is_none(), "Next and Previous started nothing");

        // Play starts the album, as the playback bar's Play does on the Library page
        p.play_list(songs.to_vec(), None, "Taskbar Album");
        run_until(&ctx, &mut p, "the first song", |p| p.is_playing());
        assert_eq!(current(&p).as_deref(), Some(songs[0].as_str()));
        frame(&ctx, &mut p);
        assert_eq!(p.taskbar.state, Some((true, true)));
        assert_eq!(p.taskbar.buttons().map(|b| b.enabled), [true, true, true]);
        assert_eq!(p.taskbar.buttons()[1].icon, realhires::taskbar::Icon::Pause);

        // Play/Pause pauses, and the toolbar shows Play at once
        p.taskbar.click(Action::PlayPause);
        frame(&ctx, &mut p);
        assert!(!p.is_playing(), "paused");
        assert_eq!(p.taskbar.state, Some((true, false)));
        assert_eq!(p.taskbar.buttons()[1].tooltip, "Play");
        p.taskbar.click(Action::PlayPause);
        run_until(&ctx, &mut p, "playing again", |p| p.is_playing());

        // Next and Previous move through the queue
        p.taskbar.click(Action::Next);
        run_until(&ctx, &mut p, "the second song", |p| current(p).as_deref() == Some(songs[1].as_str()) && p.is_playing());
        p.taskbar.click(Action::Previous);
        run_until(&ctx, &mut p, "the first song again", |p| current(p).as_deref() == Some(songs[0].as_str()));

        // in Japanese the tooltips are the playback bar's Japanese ones
        i18n::set_thread_language("ja");
        assert_eq!(i18n::tr(p.taskbar.buttons()[0].tooltip), i18n::tr("Previous"));
        assert_ne!(i18n::tr("Previous"), "Previous");
        i18n::set_thread_language("en");
        p.on_exit();
    }
}
