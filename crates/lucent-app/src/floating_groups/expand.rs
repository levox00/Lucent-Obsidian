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
    browser: desktop::Browser,
    start: Instant,
    closing: bool,
    wake: Option<Instant>,
    check: Instant,
}

fn bounds(anchor: (i32, i32), scale: f64, work: RECT) -> ((i32, i32), (f32, f32)) {
    let width = ((work.right - work.left) as f64 / scale) as f32;
    let height = ((work.bottom - work.top) as f64 / scale) as f32;
    let size = (width.clamp(desktop::TILE.0, desktop::OPEN.0), height.clamp(desktop::TILE.1, desktop::OPEN.1));
    let origin = |a: i32, lo: i32, hi: i32, small: f32, large: f32| {
        let start = a - lo;
        let end = hi - a - (small as f64 * scale).round() as i32;
        if start > end { a - ((large - small) as f64 * scale).round() as i32 } else { a }
    };
    let pos = (origin(anchor.0, work.left, work.right, desktop::TILE.0, size.0),
               origin(anchor.1, work.top, work.bottom, desktop::TILE.1, size.1));
    (fit(pos, size, scale, work), size)
}

fn shape(anchor: (i32, i32), pos: (i32, i32), scale: f32, size: (f32, f32), t: f32) -> [f32; 4] {
    let k = crate::smoothstep(0.0, 1.0, t);
    let extent = |small: f32, large: f32| small + (large - small) * k;
    [PAD + (anchor.0 - pos.0) as f32 / scale * (1.0 - k),
     PAD + (anchor.1 - pos.1) as f32 / scale * (1.0 - k),
     extent(desktop::TILE.0, size.0), extent(desktop::TILE.1, size.1)]
}

impl Card {
    pub(super) fn expand(&mut self, path: &str) {
        let Some(m) = self.panel.window.current_monitor() else { return };
        let Some((work, _)) = overlay::areas(hmonitor(&m)) else { return };
        let anchor = self.panel.pos;
        let (pos, size) = bounds(anchor, self.panel.scale, work);
        let now = Instant::now();
        let browser = desktop::Browser::new(path);
        self.panel.input = Default::default();
        self.panel.card = size;
        self.panel.place(pos);
        self.open = Some(Expansion {
            anchor, browser, start: Instant::now(), closing: false, wake: None, check: now,
        });
        overlay::raise(self.panel.hwnd);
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
        self.panel.card = desktop::TILE;
        self.panel.input = Default::default();
        self.panel.place(open.anchor);
        self.keep_visible();
        self.lower();
        self.panel.redraw();
    }

    // Ordinary applications cover the tile. When Win+D brings the desktop forward
    // restore a minimized tile without taking focus or making it always-on-top.
    pub(super) fn lower(&self) {
        if self.folder && !self.dragging && self.open.is_none() {
            overlay::above_desktop(self.panel.hwnd);
        }
    }

    pub(super) fn desktop_changed(&mut self) {
        if !self.folder || !self.panel.shown || self.dragging { return }
        let fg = unsafe { GetForegroundWindow() };
        if matches!(lucent_core::win32::dock::class_name(fg).as_str(), "WorkerW" | "Progman") {
            if unsafe { IsIconic(self.panel.hwnd) }.as_bool() {
                overlay::show_no_activate(self.panel.hwnd, false);
                self.panel.place(self.panel.pos);
            }
            self.lower();
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.open.as_ref().map(|o| o.wake.map_or(o.check, |w| w.min(o.check)))
    }

    pub(super) fn tick_browser(&mut self, now: Instant) {
        let Some(o) = self.open.as_mut() else { return };
        if o.wake.is_some_and(|at| now >= at) {
            o.wake = None;
            self.panel.redraw();
        }
        if now < o.check { return }
        o.check = now + Duration::from_millis(32);
        if o.closing { return }
        let outside = || overlay::cursor().is_some_and(|(x, y)| {
            let (dx, dy) = (x - self.panel.pos.0, y - self.panel.pos.1);
            dx < 0 || dy < 0 || dx as f64 >= self.panel.card.0 as f64 * self.panel.scale
                || dy as f64 >= self.panel.card.1 as f64 * self.panel.scale
        });
        if crate::key_down(VK_ESCAPE.0) || ((crate::key_down(VK_LBUTTON.0) || crate::key_down(VK_RBUTTON.0)) && outside()) {
            self.fold();
        }
    }

    pub(super) fn draw_folder(&mut self, style: &Style, data: &Data, app: &AppEntry) -> (Frame, Option<desktop::Action>) {
        let mut action = None;
        let Some(o) = &mut self.open else {
            let frame = self.panel.draw(style, data, |ui, r| action = desktop::tile(ui, r, app));
            return (frame, action);
        };
        let duration = if o.closing { FOLD } else { GROW };
        let elapsed = if crate::motion::reduced() { 1.0 } else { (o.start.elapsed().as_secs_f32() / duration).min(1.0) };
        let t = if o.closing { 1.0 - elapsed } else { elapsed };
        let r = shape(o.anchor, self.panel.pos, self.panel.scale as f32, self.panel.card, t);
        let full = self.panel.card_rect();
        o.browser.poll(&mut self.panel);
        let mut frame = self.panel.draw_in(style, data, Some(r), |ui, r| {
            ui.enabled = t == 1.0 && !o.closing;
            if t < 0.52 {
                ui.alpha = 1.0 - crate::smoothstep(0.05, 0.52, t);
                desktop::tile(ui, r, app);
            }
            if t > 0.35 {
                ui.alpha = crate::smoothstep(0.35, 1.0, t);
                ui.clipped(r, |ui| action = o.browser.draw(ui, full));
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
        let panel = Panel::new(events, gpus, (140, 180), desktop::TILE, 20.0, Lang::De, "LucentTileTest", false).unwrap();
        let mut card = Card { panel, folder: true, open: None, waiting: Default::default(), save_at: None, dragging: false };
        let style = Style {
            settings: &Default::default(), theme: &theme::theme("liquid-glass", ""),
            size: &theme::size("medium"), lang: Lang::De,
        };
        let data = Data::default();
        let hwnd = card.panel.hwnd;
        let anchor = card.panel.pos;
        // Render without showing the HWND. Only inject pointer events into the local Input.
        card.panel.shown = true;
        card.panel.dock_material = true;
        card.panel.set_topmost(false);
        let click = |c: &mut Card, x: f32, y: f32| {
            let at = (PAD + x, PAD + y);
            c.panel.input.pointer_down(Button::Left, at);
            c.panel.input.pointer_up(Button::Left, at);
            c.draw_folder(&style, &data, &app).1
        };
        assert_eq!(click(&mut card, 48.0, 40.0), Some(desktop::Action::Expand));
        card.expand(&path);
        let expanded = card.panel.card;
        assert!(expanded.0 > desktop::TILE.0);
        let render_until_ready = |c: &mut Card| {
            let timeout = Instant::now() + Duration::from_secs(8);
            loop {
                let (frame, action) = c.draw_folder(&style, &data, &app);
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
        card.draw_folder(&style, &data, &app);
        assert!(card.open.is_none());
        assert_eq!(card.panel.pos, anchor);
        assert_eq!(card.panel.card, desktop::TILE);
        assert_eq!(card.panel.hwnd, hwnd);
        assert_eq!(card.panel.window.is_visible(), Some(false));
        std::fs::remove_file(photo).unwrap();
        std::fs::remove_dir(sub).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn growth_stays_on_screen_and_returns_to_each_corner_at_fractional_scale() {
        let work = RECT { left: -1920, right: 0, top: -50, bottom: 950 };
        for anchor in [(-1920, -50), (-125, -50), (-1920, 840), (-125, 840), (-730, 124)] {
            let (pos, size) = bounds(anchor, 1.25, work);
            assert_eq!(shape(anchor, pos, 1.25, size, 1.0), [PAD, PAD, size.0, size.1]);
            for step in 0..=20 {
                let [x, y, w, h] = shape(anchor, pos, 1.25, size, step as f32 / 20.0);
                let left = pos.0 as f32 + (x - PAD) * 1.25;
                let top = pos.1 as f32 + (y - PAD) * 1.25;
                if step == 0 { assert_eq!((left as i32, top as i32), anchor); }
                assert!(left >= -1920.1 && top >= -50.1 && left + w * 1.25 <= 0.1 && top + h * 1.25 <= 950.1);
            }
        }
        assert_eq!(bounds((200, 150), 2.0, RECT { left: 0, top: 0, right: 640, bottom: 480 }), ((0, 0), (320.0, 240.0)));
    }
}
