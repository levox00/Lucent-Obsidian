//! The closed pin is the only persistent position. Temporarily reserve the final
//! surface and move just the glass bounds within it, including on left-hand displays.
use super::{Card, desktop, fit, hmonitor, overlay};
use crate::dock::PAD;
use crate::panel::{Frame, Style};
use crate::widgets::Data;
use lucent_core::win32::apps_enum::AppEntry;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};

const GROW: f32 = 0.24;
const FOLD: f32 = 0.18;

pub(super) struct Expansion {
    pub anchor: (i32, i32),
    /// The context menu uses the same surface without opening a directory.
    browser: Option<desktop::Browser>,
    start: Instant,
    closing: bool,
    wake: Option<Instant>,
    check: Instant,
}

fn bounds(anchor: (i32, i32), scale: f64, work: RECT, tile: (f32, f32), target: (f32, f32)) -> ((i32, i32), (f32, f32)) {
    let width = ((work.right - work.left) as f64 / scale) as f32;
    let height = ((work.bottom - work.top) as f64 / scale) as f32;
    let size = (width.clamp(tile.0, target.0), height.clamp(tile.1, target.1));
    let origin = |a: i32, lo: i32, hi: i32, small: f32, large: f32| {
        let start = a - lo;
        let end = hi - a - (small as f64 * scale).round() as i32;
        if start > end { a - ((large - small) as f64 * scale).round() as i32 } else { a }
    };
    let pos = (origin(anchor.0, work.left, work.right, tile.0, size.0),
               origin(anchor.1, work.top, work.bottom, tile.1, size.1));
    (fit(pos, size, scale, work), size)
}

fn shape(anchor: (i32, i32), pos: (i32, i32), scale: f32, tile: (f32, f32), size: (f32, f32), t: f32) -> [f32; 4] {
    let k = crate::smoothstep(0.0, 1.0, t);
    let extent = |small: f32, large: f32| small + (large - small) * k;
    [PAD + (anchor.0 - pos.0) as f32 / scale * (1.0 - k),
     PAD + (anchor.1 - pos.1) as f32 / scale * (1.0 - k),
     extent(tile.0, size.0), extent(tile.1, size.1)]
}

impl Card {
    pub(super) fn menu_open(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.browser.is_none())
    }

    pub(super) fn expand(&mut self, path: Option<&str>) {
        let Some(m) = self.panel.window.current_monitor() else { return };
        let Some((work, _)) = overlay::areas(hmonitor(&m)) else { return };
        let anchor = self.open.as_ref().map_or(self.panel.pos, |o| o.anchor);
        let target = if path.is_some() { desktop::OPEN } else { desktop::MENU };
        let (pos, size) = bounds(anchor, self.panel.scale, work, self.tile, target);
        let now = Instant::now();
        let browser = path.map(desktop::Browser::new);
        self.cover_wake = None;
        self.panel.input = Default::default();
        self.panel.card = size;
        self.panel.place(pos);
        self.open = Some(Expansion {
            anchor, browser, start: Instant::now(), closing: false, wake: None, check: now,
        });
        overlay::place_desktop(self.panel.hwnd, false, true);
        self.panel.redraw();
    }

    pub(super) fn fold(&mut self) {
        if let Some(open) = &mut self.open && !open.closing {
            let progress = (open.start.elapsed().as_secs_f32() / GROW).min(1.0);
            open.closing = true;
            open.start = Instant::now() - Duration::from_secs_f32((1.0 - progress) * FOLD);
            self.panel.input.cancel_press();
            self.panel.redraw();
        }
    }

    pub(super) fn collapse(&mut self) {
        let Some(open) = self.open.take() else { return };
        self.panel.card = self.tile;
        self.panel.input = Default::default();
        self.panel.place(open.anchor);
        self.keep_visible();
        if open.browser.is_some() && let Some(cover) = &mut self.cover { cover.refresh(); }
        self.panel.redraw();
    }

    // Restore after Win+D without taking focus.
    pub(super) fn desktop_changed(&mut self) {
        if !self.folder || !self.panel.shown || self.drag.is_some() { return }
        let fg = unsafe { GetForegroundWindow() };
        if matches!(lucent_core::win32::dock::class_name(fg).as_str(), "WorkerW" | "Progman") {
            if unsafe { IsIconic(self.panel.hwnd) }.as_bool() {
                unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                    self.panel.hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
                ); }
                self.panel.place(self.panel.pos);
            }
        }
        overlay::place_desktop(self.panel.hwnd, false, self.open.is_some());
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.open.as_ref().map(|o| o.wake.map_or(o.check, |w| w.min(o.check))).or(self.cover_wake)
    }

    pub(super) fn tick_browser(&mut self, now: Instant) {
        if self.cover_wake.is_some_and(|at| now >= at) {
            self.cover_wake = None;
            self.panel.redraw();
        }
        let Some(o) = self.open.as_mut() else { return };
        if o.wake.is_some_and(|at| now >= at) {
            o.wake = None;
            self.panel.redraw();
        }
        if now < o.check { return }
        o.check = now + Duration::from_millis(32);
        if o.closing || self.panel.input.active.is_some() { return }
        let outside = || overlay::cursor().is_some_and(|(x, y)| {
            let (dx, dy) = (x - self.panel.pos.0, y - self.panel.pos.1);
            dx < 0 || dy < 0 || dx as f64 >= self.panel.card.0 as f64 * self.panel.scale
                || dy as f64 >= self.panel.card.1 as f64 * self.panel.scale
        });
        if crate::key_down(VK_ESCAPE.0) || ((crate::key_down(VK_LBUTTON.0) || crate::key_down(VK_RBUTTON.0)) && outside()) {
            self.fold();
        }
    }

    pub(super) fn draw_folder(&mut self, style: &Style, data: &Data, app: &AppEntry, all_locked: Option<bool>) -> (Frame, Option<desktop::Action>) {
        let mut action = None;
        let Some(o) = &mut self.open else {
            if let (Some(cover), Some(path)) = (&mut self.cover, app.folder_path()) {
                cover.poll(&mut self.panel, path);
            }
            let frame = self.panel.draw(style, data, |ui, r| action = desktop::tile(ui, r, app, self.cover.as_mut(), self.tile.0));
            self.cover_wake = self.cover.as_mut().and_then(desktop::Cover::finish_frame);
            return (frame, action);
        };
        let duration = if o.closing { FOLD } else { GROW };
        let elapsed = if crate::motion::reduced() { 1.0 } else { (o.start.elapsed().as_secs_f32() / duration).min(1.0) };
        let t = if o.closing { 1.0 - elapsed } else { elapsed };
        let r = shape(o.anchor, self.panel.pos, self.panel.scale as f32, self.tile, self.panel.card, t);
        let full = self.panel.card_rect();
        if let Some(browser) = &mut o.browser { browser.poll(&mut self.panel); }
        let mut frame = self.panel.draw_in(style, data, Some(r), |ui, r| {
            ui.enabled = t == 1.0 && !o.closing;
            if t < 0.52 {
                ui.alpha = 1.0 - crate::smoothstep(0.05, 0.52, t);
                desktop::tile(ui, r, app, self.cover.as_mut(), self.tile.0);
            }
            if t > 0.35 {
                ui.alpha = crate::smoothstep(0.35, 1.0, t);
                ui.clipped(r, |ui| {
                    action = match &mut o.browser {
                        Some(browser) => browser.draw(ui, full),
                        None => desktop::menu(ui, full, app, self.cover.is_some(), self.locked, all_locked),
                    };
                });
            }
        });
        frame.moving |= elapsed < 1.0;
        o.wake = frame.wake.map(|s| Instant::now() + Duration::from_secs_f32(s));
        if o.closing && elapsed >= 1.0 { self.collapse(); }
        (frame, action)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // Winit permits only one event loop per process. Use the same one as the group panel.
    pub(in crate::floating_groups) fn check_folder(events: &winit::event_loop::ActiveEventLoop, gpus: &mut Vec<lucent_render::Gpu>) {
        use crate::dock::{Button, Command};
        use crate::panel::Panel;
        use crate::ui::theme;
        use lucent_core::i18n::Lang;
        let dir = std::env::temp_dir().join(format!("lucent-tile-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros()));
        let sub = dir.join("Fotos");
        let photo = sub.join("Bild.PNG");
        std::fs::create_dir_all(&sub).unwrap();
        image::RgbaImage::from_pixel(100, 58, image::Rgba([218, 48, 37, 255])).save(&photo).unwrap();
        let path = dir.to_string_lossy().into_owned();
        let app = AppEntry {
            id: path.clone(), name: "Test".into(), exe_path: None, icon_key: path.clone(),
            pinned_path: Some(path.clone()), is_folder: true, launch_path: Some(path.clone()),
            windows: vec![], is_active: false, children: vec![],
        };
        let panel = Panel::new(events, gpus, (140, 180), desktop::TILE, 20.0, Lang::De, overlay::DESKTOP_FOLDER, false).unwrap();
        let mut card = Card::new(panel, true);
        card.panel.instance = app.id.clone();
        let style = Style {
            settings: &Default::default(), theme: &theme::theme("liquid-glass", ""),
            size: &theme::size("medium"), lang: Lang::De,
        };
        let data = Data::default();
        let hwnd = card.panel.hwnd;
        assert_eq!(lucent_core::win32::dock::class_name(hwnd), overlay::DESKTOP_FOLDER);
        let assert_desktop = || {
            use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST};
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            assert_eq!(style & WS_EX_TOPMOST.0, 0);
            assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
            assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
        };
        assert_desktop();
        let anchor = card.panel.pos;
        // Render without showing the HWND. Only inject pointer events into the local Input.
        card.panel.shown = true;
        card.panel.dock_material = true;
        let click = |c: &mut Card, x: f32, y: f32| {
            let at = (PAD + x, PAD + y);
            c.panel.input.pointer_down(Button::Left, at);
            c.panel.input.pointer_up(Button::Left, at);
            c.draw_folder(&style, &data, &app, Some(false)).1
        };
        let right_click = |c: &mut Card, x: f32, y: f32| {
            let at = (PAD + x, PAD + y);
            c.panel.input.pointer_down(Button::Right, at);
            c.panel.input.pointer_up(Button::Right, at);
            c.draw_folder(&style, &data, &app, Some(false)).1
        };
        assert!(card.cover.is_some());
        assert_eq!(right_click(&mut card, 48.0, 40.0), Some(desktop::Action::Menu));
        card.expand(None);
        card.open.as_mut().unwrap().start -= Duration::from_secs(1);
        assert_eq!(card.panel.card, desktop::MENU);
        assert_desktop();
        assert_eq!(right_click(&mut card, 80.0, 221.0), None);
        assert_eq!(click(&mut card, 80.0, 60.0), Some(desktop::Action::SetPreview(true)));
        assert_eq!(click(&mut card, 244.0, 60.0), Some(desktop::Action::SetPreview(false)));
        assert_eq!(click(&mut card, 80.0, 99.0), Some(desktop::Action::ToggleLock { all: false }));
        assert_eq!(click(&mut card, 244.0, 99.0), Some(desktop::Action::ToggleLock { all: true }));
        assert_eq!(click(&mut card, 80.0, 138.0), Some(desktop::Action::ToggleGrid));
        for (x, &preset) in [165.0, 240.0, 310.0].into_iter().zip(desktop::SPACINGS) {
            assert_eq!(click(&mut card, x, 139.0), Some(desktop::Action::SetSpacing(preset)));
        }
        assert_eq!(click(&mut card, 235.0, 178.0), Some(desktop::Action::SetSize(160)));
        card.panel.input.pointer_down(Button::Left, (PAD + 112.0, PAD + 178.0));
        assert!(card.draw_folder(&style, &data, &app, Some(false)).1.is_none());
        assert!(card.panel.input.active.is_some());
        card.panel.input.pointer_up(Button::Left, (PAD + 172.5, PAD + 178.0));
        assert_eq!(card.draw_folder(&style, &data, &app, Some(false)).1, Some(desktop::Action::SetSize(115)));
        assert_eq!(click(&mut card, 316.0, 178.0), Some(desktop::Action::SetSize(0)));
        assert_eq!(click(&mut card, 80.0, 221.0), Some(desktop::Action::Remove));
        card.set_preview(false);
        card.collapse();
        card.draw_folder(&style, &data, &app, Some(false));
        assert!(card.cover.is_none() && card.deadline().is_none());
        card.set_preview(true);
        assert_eq!(click(&mut card, 48.0, 40.0), Some(desktop::Action::Expand));
        card.expand(Some(&path));
        assert_desktop();
        let expanded = card.panel.card;
        assert!(expanded.0 > desktop::TILE.0);
        let render_until_ready = |c: &mut Card| {
            let timeout = Instant::now() + Duration::from_secs(8);
            loop {
                let (frame, action) = c.draw_folder(&style, &data, &app, Some(false));
                assert!(action.is_none());
                if !frame.moving && frame.wake.is_some_and(|s| s > 0.1) { break }
                assert!(Instant::now() < timeout, "folder did not settle");
                std::thread::sleep(Duration::from_millis(12));
            }
        };
        render_until_ready(&mut card);
        assert_eq!(click(&mut card, 54.0, 80.0), None);
        render_until_ready(&mut card);
        let modified = std::fs::metadata(&photo).unwrap().modified().ok();
        assert!(card.panel.icons.peek(&format!("preview:{modified:?}:{}", photo.display())).is_some());
        assert_eq!(click(&mut card, 25.0, 24.0), None);
        render_until_ready(&mut card);
        assert_eq!(click(&mut card, 54.0, 80.0), None);
        render_until_ready(&mut card);
        assert_eq!(click(&mut card, 54.0, 80.0), Some(desktop::Action::Launch(Command::LaunchDirect(photo.to_string_lossy().into_owned()))));
        card.fold();
        card.open.as_mut().unwrap().start -= Duration::from_secs(1);
        card.draw_folder(&style, &data, &app, Some(false));
        assert!(card.open.is_none());
        assert_eq!(card.panel.pos, anchor);
        assert_eq!(card.panel.card, desktop::TILE);
        assert_eq!(card.panel.hwnd, hwnd);
        assert_eq!(card.panel.window.is_visible(), Some(false));
        // A closed tile loads a real image without opening the browser.
        let root_photo = dir.join("Cover.png");
        std::fs::copy(&photo, &root_photo).unwrap();
        let modified = std::fs::metadata(&root_photo).unwrap().modified().ok();
        let key = format!("preview:{modified:?}:{}", root_photo.display());
        card.set_preview(false);
        card.set_preview(true);
        let timeout = Instant::now() + Duration::from_secs(8);
        while card.panel.icons.peek(&key).is_none() {
            card.draw_folder(&style, &data, &app, Some(false));
            assert!(card.deadline().is_some() && Instant::now() < timeout, "cover did not load");
            std::thread::sleep(Duration::from_millis(12));
        }
        crate::motion::with_reduced_motion(false, || {
            card.panel.input.cursor = (PAD + 32.0, PAD + 34.0);
            let frame = card.draw_folder(&style, &data, &app, Some(false)).0;
            assert!(frame.moving);
            assert_eq!(card.panel.input.anim.values().filter(|(zoom, _)| *zoom > 1.0).count(), 1);
            let mut settings = style.settings.clone();
            settings.icon_magnify = false;
            let still = Style { settings: &settings, ..style };
            card.draw_folder(&still, &data, &app, Some(false));
            assert!(card.panel.input.anim.is_empty());
        });
        crate::motion::with_reduced_motion(true, || {
            card.draw_folder(&style, &data, &app, Some(false));
            assert!(card.panel.input.anim.is_empty());
        });
        let second = Panel::new(events, gpus, (660, 180), desktop::TILE, 20.0, Lang::De, overlay::DESKTOP_FOLDER, false).unwrap();
        let mut groups = crate::floating_groups::Groups { cards: vec![card, Card::new(second, true)], ..Default::default() };
        assert_eq!(groups.all_locked(), Some(false));
        groups.toggle_lock(0, false);
        assert_eq!(groups.all_locked(), None);
        groups.cards[0].start_drag();
        assert!(groups.cards[0].drag.is_none());
        groups.align_folders(None, "standard");
        assert_eq!(groups.cards[0].panel.pos, anchor);
        groups.toggle_lock(1, true);
        assert_eq!(groups.all_locked(), Some(true));
        groups.toggle_lock(0, true);
        assert_eq!(groups.all_locked(), Some(false));
        let c = &mut groups.cards[0];
        c.panel.input.pointer_down(Button::Left, (PAD + 15.0, PAD + 20.0));
        c.start_drag();
        let scale = c.panel.scale;
        let grab = (anchor.0 + (15.0 * scale).round() as i32, anchor.1 + (20.0 * scale).round() as i32);
        c.move_tile((grab.0 + 40, grab.1 + 35));
        assert_eq!(c.panel.pos, (anchor.0 + 40, anchor.1 + 35));
        assert_desktop();
        c.move_tile(grab);
        c.drag = None;
        groups.toggle_lock(0, false);
        groups.open_folder(0, Some(&path));
        assert!(groups.cards[0].open.is_some());
        groups.open_folder(1, Some(&path));
        assert!(groups.cards[0].open.is_none() && groups.cards[1].open.is_some());
        assert_eq!(groups.cards[0].panel.pos, anchor);
        groups.cards[0].set_preview(false);
        groups.open_folder(0, None);
        assert!(groups.cards[0].open.is_some() && groups.cards[1].open.is_none());
        for c in &mut groups.cards { c.set_tile_size((125.0, 110.0)); }
        assert_eq!(groups.cards[0].panel.card, desktop::MENU);
        assert_eq!(groups.cards[1].panel.card, (125.0, 110.0));
        groups.cards[0].collapse();
        assert_eq!(groups.cards[0].panel.card, (125.0, 110.0));
        assert_desktop();
        let saved = serde_json::to_string(&groups.saved()).unwrap();
        groups.suspend();
        assert!(groups.cards.is_empty() && groups.next().is_none());
        assert!(groups.layout == crate::floating_groups::Layout::Suspended);
        let restored = crate::floating_groups::restore(&saved, &[app]);
        assert_eq!(restored.len(), 1);
        assert!(restored[0].icon_only && restored[0].locked && restored[0].pos == anchor);
        std::fs::remove_file(root_photo).unwrap();
        std::fs::remove_file(photo).unwrap();
        std::fs::remove_dir(sub).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn growth_stays_on_screen_and_returns_to_each_corner_at_fractional_scale() {
        let work = RECT { left: -1920, right: 0, top: -50, bottom: 950 };
        for anchor in [(-1920, -50), (-125, -50), (-1920, 840), (-125, 840), (-730, 124)] {
            let (pos, size) = bounds(anchor, 1.25, work, desktop::TILE, desktop::OPEN);
            assert_eq!(shape(anchor, pos, 1.25, desktop::TILE, size, 1.0), [PAD, PAD, size.0, size.1]);
            for step in 0..=20 {
                let [x, y, w, h] = shape(anchor, pos, 1.25, desktop::TILE, size, step as f32 / 20.0);
                let left = pos.0 as f32 + (x - PAD) * 1.25;
                let top = pos.1 as f32 + (y - PAD) * 1.25;
                if step == 0 { assert_eq!((left as i32, top as i32), anchor); }
                assert!(left >= -1920.1 && top >= -50.1 && left + w * 1.25 <= 0.1 && top + h * 1.25 <= 950.1);
            }
        }
        assert_eq!(bounds((200, 150), 2.0, RECT { left: 0, top: 0, right: 640, bottom: 480 }, desktop::TILE, desktop::OPEN), ((0, 0), (320.0, 240.0)));
    }
}
