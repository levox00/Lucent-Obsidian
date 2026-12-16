//! A glass card in a window of its own: the LiveIsland, each toast, the widget picker. One rounded glass shape over
//! a flat frosted frame of the theme surface (no screen capture: nothing runs while it rests), its own winit window
//! and renderer on the docks' GPU, and the widgets' immediate-mode `Ui` for its content.
//!
//! The window is the card plus `PAD` on every side (the glass edge and shadow); its region is the card's rounded
//! rect, so a click beside the card reaches the window under it. Styles follow the dock's (`overlay::prepare`):
//! never activated by a click, out of Alt+Tab, excluded from screen capture while the docks' live glass runs (it must
//! not see it).

use std::sync::Arc;

use lucent_core::i18n::Lang;
use lucent_core::storage::settings::Settings;
use lucent_render::{GlassDraw, GlassRenderer, Gpu, Hover, Look, bright_diffusion, frost_preset};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, RECT};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowLevel};

use crate::dock::{Button, PAD};
use crate::overlay;
use crate::ui::icons::{Layers, Pictures};
use crate::ui::paint::Painter;
use crate::ui::theme::{Size, Theme};
use crate::widgets::data::Data;
use crate::widgets::ui::{Input, KeyIn, Ui};
use crate::widgets::{Act, CxParts};

/// What one frame of a panel's content asked for.
#[derive(Default)]
pub struct Frame {
    pub acts: Vec<Act>,
    /// Still animating: draw again now.
    pub moving: bool,
    /// Draw again in that many seconds.
    pub wake: Option<f32>,
    pub icons: Vec<String>,
    pub pictures: Vec<(String, String)>,
    /// What the frame showed, for screen readers.
    pub a11y: Vec<crate::widgets::ui::A11y>,
}

/// The dock-wide inputs a panel paints with.
pub struct Style<'a> {
    pub settings: &'a Settings,
    pub theme: &'a Theme,
    pub size: &'a Size,
    pub lang: Lang,
}

pub struct Panel {
    pub window: Arc<Window>,
    pub hwnd: HWND,
    renderer: GlassRenderer,
    /// The card, CSS px.
    pub card: (f32, f32),
    pub radius: f32,
    /// Card top-left on screen, physical px.
    pub pos: (i32, i32),
    pub scale: f64,
    pub shown: bool,
    topmost: bool,
    desktop_folder: bool,
    pub input: Input,
    pub icons: Layers,
    pub pictures: Pictures,
    /// Enter / exit motion: the glass scales about the card centre, the content fades.
    pub zoom: f32,
    pub alpha: f32,
    last_scene: Option<(GlassDraw, u64)>,
    dirty: bool,
    region: (i32, i32, i32, i32, i32),
    /// The shape actually drawn and hit inside the card (CSS px from the card's top-left); None = the whole card. The
    /// notch animates this instead of resizing its window every frame (a resize per frame flashed).
    view: Option<[f32; 4]>,
    /// Replaces the theme surface (the live island tinted by the cover); None = the theme's.
    pub body: Option<[f32; 3]>,
    /// Cover colours for the rim glow around the card (the island), and how opaque its glass is (1 = solid).
    pub ambient: Option<[[f32; 3]; 3]>,
    pub opacity: f32,
    /// The widget instance its content reads notes and per-instance data for (`panel` for the built-in cards).
    pub instance: String,
    /// Live glass: the capture label behind the card (None = the flat frosted frame), and the card's rect inside the
    /// last captured frame (frame px), with its mean luminance.
    pub live: Option<String>,
    inner: [f32; 4],
    lum: f32,
    /// Deep matte frost over the live desktop (Settings, System Settings style): heavy blur, no lens refraction.
    pub matte: bool,
    /// Floating widgets use the dock's refraction, glass tint and transparent material.
    pub dock_material: bool,
    dock_look: Option<Look>,
    dock_frame: Option<crate::DockFrame>,
}

impl Panel {
    /// A hidden panel with its card's top-left at `pos` (screen px).
    pub fn new(event_loop: &ActiveEventLoop, gpus: &mut Vec<Gpu>, pos: (i32, i32), card: (f32, f32), radius: f32, lang: Lang, class: &str, exclude: bool) -> Result<Panel, String> {
        let desktop_folder = class == overlay::DESKTOP_FOLDER;
        let attrs = Window::default_attributes()
            .with_title("Lucent Obsidian")
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(if desktop_folder { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop })
            .with_visible(false)
            .with_active(false)
            .with_position(PhysicalPosition::new(pos.0, pos.1))
            .with_inner_size(PhysicalSize::new(64u32, 64u32));
        use winit::platform::windows::WindowAttributesExtWindows;
        let attrs = attrs.with_no_redirection_bitmap(true).with_skip_taskbar(true).with_undecorated_shadow(false).with_drag_and_drop(false).with_class_name(class);
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| format!("create_window: {e}"))?);
        // Chinese / Japanese / Korean input methods hand their text over as IME commits (`Ime::Commit`).
        // shortcut: the candidate list opens at the window's corner; call set_ime_cursor_area if users ask for it at the caret.
        window.set_ime_allowed(true);
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("not a Win32 window".into());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
        overlay::prepare(hwnd, exclude, false);
        overlay::set_click_through(hwnd, false);
        let instance = gpus.first().map(|g| g.instance.clone()).unwrap_or_else(lucent_render::instance);
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("create_surface: {e}"))?;
        // The GPU that drives the panel's own monitor, as for the bars: no copy from one card to the other at each present.
        let scanout = lucent_core::graphics::dxgi_capture::adapter_ids_for(&RECT { left: pos.0, top: pos.1, right: pos.0 + 1, bottom: pos.1 + 1 });
        let gpu = match gpus.iter().find(|g| g.serves(scanout, &surface)) {
            Some(g) => g.clone(),
            None => {
                let g = Gpu::new(&instance, &surface, scanout)?;
                gpus.push(g.clone());
                g
            }
        };
        let renderer = GlassRenderer::new(&gpu, surface, 64, 64, lang.code())?;
        let mut panel = Panel {
            matte: false,
            dock_material: false,
            dock_look: None,
            dock_frame: None,
            scale: window.scale_factor(),
            window,
            hwnd,
            renderer,
            card,
            radius,
            pos,
            shown: false,
            topmost: !desktop_folder,
            desktop_folder,
            input: Input::default(),
            icons: Layers::default(),
            pictures: Pictures::default(),
            zoom: 1.0,
            alpha: 1.0,
            last_scene: None,
            dirty: true,
            region: (0, 0, 0, 0, 0),
            view: None,
            body: None,
            ambient: None,
            opacity: 1.0,
            instance: "panel".into(),
            live: None,
            inner: [0.0, 0.0, 32.0, 16.0],
            lum: 0.0,
        };
        panel.place(pos);
        Ok(panel)
    }

    /// The window rect for the card at `pos` at the current scale.
    fn window_rect(&self, pos: (i32, i32)) -> RECT {
        let s = self.scale;
        let pad = (PAD as f64 * s).round() as i32;
        let (w, h) = ((self.card.0 as f64 * s).round() as i32, (self.card.1 as f64 * s).round() as i32);
        RECT { left: pos.0 - pad, top: pos.1 - pad, right: pos.0 + w + pad, bottom: pos.1 + h + pad }
    }

    /// Move the card's top-left to `pos` (screen px); the size follows `card` and the monitor's scale.
    pub fn place(&mut self, pos: (i32, i32)) {
        self.pos = pos;
        let r = self.window_rect(pos);
        overlay::place(self.hwnd, r);
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        self.renderer.resize(w, h);
        // The flat frame the glass refracts: nothing to capture, nothing to refresh.
        if !self.renderer.has_frame() {
            self.renderer.upload(32, 16, &[0x20u8, 0x20, 0x20, 0xFF].repeat(32 * 16));
        }
        self.sync_region();
        self.sync_capture();
        self.dirty = true;
    }

    /// The card on screen, physical px.
    pub fn card_screen(&self) -> RECT {
        let s = self.scale;
        let (w, h) = ((self.card.0 as f64 * s).round() as i32, (self.card.1 as f64 * s).round() as i32);
        RECT { left: self.pos.0, top: self.pos.1, right: self.pos.0 + w, bottom: self.pos.1 + h }
    }

    /// Live glass: ask the capture for what is behind the card (cheap when it did not move).
    pub fn sync_capture(&self) {
        if let Some(label) = &self.live {
            lucent_core::graphics::dxgi_capture::set_overlay_rect(label, self.hwnd.0 as isize, self.card_screen());
        }
    }

    /// A new desktop frame behind the card (or a new `view`): refract it.
    pub fn on_frame(&mut self) {
        let Some(label) = self.live.clone() else { return };
        // The glass maps `inner` onto the drawn shape (the notch's `view`, not its whole window-sized card), 1:1 with the
        // screen: unclamped, so the notch's tuck above the screen edge stays off screen instead of shifting the image.
        let (pos, scale, v) = (self.pos, self.scale, self.shape());
        let renderer = &mut self.renderer;
        let got = lucent_core::graphics::dxgi_capture::with_extra(&label, |f| {
            renderer.upload(f.width, f.height, &f.bgra);
            let inner = shape_in_frame(pos, scale, v, f.origin);
            // Luminance over the part of the shape the frame holds.
            let x = (inner[0].max(0.0) as u32).min(f.width);
            let y = (inner[1].max(0.0) as u32).min(f.height);
            let on = [x, y, ((inner[0] + inner[2]).max(0.0) as u32).min(f.width).saturating_sub(x), ((inner[1] + inner[3]).max(0.0) as u32).min(f.height).saturating_sub(y)];
            (inner, crate::pill_luminance(&f.bgra, f.width, on).0)
        });
        let Some((inner, lum)) = got else { return };
        // Live glass is excluded from screenshots: this line is the proof a card gets its capture.
        if cfg!(debug_assertions) && !self.is_live() {
            eprintln!("lucent-obsidian: {label} first frame");
        }
        self.inner = inner;
        self.lum = lum;
        self.dirty = true;
        self.window.request_redraw();
    }

    /// Turn live glass on (a capture label) or off (back to the flat frame).
    pub fn set_live(&mut self, label: Option<String>) {
        if self.live == label {
            return;
        }
        if let Some(old) = self.live.take() {
            lucent_core::graphics::dxgi_capture::clear_overlay(&old);
        }
        self.live = label;
        self.inner = [0.0, 0.0, 32.0, 16.0];
        if self.live.is_none() {
            self.renderer.upload(32, 16, &[0x20u8, 0x20, 0x20, 0xFF].repeat(32 * 16));
        }
        self.sync_capture();
        self.dirty = true;
    }

    /// Showing a captured desktop (else the flat frosted frame).
    pub fn is_live(&self) -> bool {
        self.live.is_some() && self.inner != [0.0, 0.0, 32.0, 16.0]
    }


    /// Resize the card (CSS px), keeping its top-left.
    pub fn resize(&mut self, card: (f32, f32)) {
        if card != self.card {
            self.card = card;
            self.place(self.pos);
        }
    }

    /// The window moved itself (a drag) or changed monitor: follow it.
    pub fn moved(&mut self, window_pos: (i32, i32)) {
        // First, so `pad` is measured at the scale the window has now.
        let s = self.window.scale_factor();
        let dpi_changed = (s - self.scale).abs() > 1e-6;
        self.scale = s;
        let pad = (PAD as f64 * s).round() as i32;
        self.pos = (window_pos.0 + pad, window_pos.1 + pad);
        if dpi_changed {
            self.place(self.pos);
        } else {
            self.sync_capture();
        }
    }

    /// Draw and hit only `view` inside the card (None = the whole card).
    pub fn set_view(&mut self, view: Option<[f32; 4]>) {
        if view != self.view {
            self.view = view;
            self.sync_region();
            self.dirty = true;
            // The held frame, re-mapped onto the new shape (the notch grows without a new capture).
            self.on_frame();
        }
    }

    /// The shape inside the card, CSS px from its top-left.
    fn shape(&self) -> [f32; 4] {
        self.view.unwrap_or([0.0, 0.0, self.card.0, self.card.1])
    }

    /// Clicks beside the card go through: the window's region is the card's rounded rect.
    fn sync_region(&mut self) {
        let [x, y, w, h] = self.shape();
        self.region_for([PAD + x, PAD + y, w, h]);
    }

    fn region_for(&mut self, [x, y, w, h]: [f32; 4]) {
        use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
        let s = self.scale;
        let px = |n: f32| (n as f64 * s).round() as i32;
        let (x, y, w, h) = (px(x), px(y), px(w), px(h));
        let d = (2.0 * self.radius as f64 * s).round() as i32;
        if self.region == (x, y, w, h, d) {
            return;
        }
        self.region = (x, y, w, h, d);
        let pad = (x, y);
        unsafe {
            // A GDI region is aliased and its round corners are coarse: grow it 6 px so it never cuts the shader's
            // anti-aliased rim (2 px left pixel steps on the corners).
            let g = (6.0 * s).ceil() as i32;
            let rgn = CreateRoundRectRgn(pad.0 - g, pad.1 - g, pad.0 + w + 1 + g, pad.1 + h + 1 + g, d + 2 * g, d + 2 * g);
            // The window owns the region from here on; freed here only when Windows refuses it.
            if SetWindowRgn(self.hwnd, Some(rgn), true) == 0 {
                let _ = DeleteObject(rgn.into());
            }
        }
    }

    pub fn show(&mut self) {
        if !self.shown {
            self.shown = true;
            if self.desktop_folder {
                overlay::place_desktop(self.hwnd, true, false);
            } else if self.topmost {
                overlay::show_float(self.hwnd);
            } else {
                overlay::show_at_level(self.hwnd, self.topmost);
            }
            self.dirty = true;
            self.window.request_redraw();
        }
    }

    pub fn set_topmost(&mut self, topmost: bool) {
        if self.topmost != topmost {
            self.topmost = topmost;
            overlay::set_topmost(self.hwnd, topmost);
        }
    }

    /// Drop rendering scratch space while a desktop widget is suppressed for a game.
    pub fn suspend(&mut self) {
        self.hide();
        self.set_live(None);
        self.renderer.release_transient();
        self.last_scene = None;
        self.dirty = true;
    }

    pub fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            overlay::hide(self.hwnd);
            self.input = Input::default();
        }
    }

    pub fn redraw(&self) {
        if self.shown {
            self.window.request_redraw();
        }
    }

    /// The UI language changed: its CJK font fallback follows.
    pub fn set_locale(&mut self, lang: Lang) {
        self.renderer.set_locale(lang.code());
        self.dirty = true;
        self.redraw();
    }

    pub fn set_icon(&mut self, key: &str, mips: &[Vec<u8>]) {
        let layer = self.icons.assign(key);
        self.renderer.set_icon(layer, mips);
        self.dirty = true;
    }

    /// The `media` texture (a floating picture's current GIF frame).
    pub fn set_media(&mut self, w: u32, h: u32, pixels: &[u8]) {
        self.renderer.set_media(w, h, pixels);
        self.dirty = true;
    }

    pub fn set_picture(&mut self, key: &str, mips: &[Vec<u8>], uv: [f32; 4]) {
        let layer = self.pictures.assign(key, uv);
        self.renderer.set_picture(layer, mips);
        self.dirty = true;
    }

    /// Pointer, wheel and keys for this window. True when the content should be drawn again.
    pub fn window_event(&mut self, event: &WindowEvent, key: Option<KeyIn>) -> bool {
        let s = self.scale as f32;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.input.cursor = (position.x as f32 / s, position.y as f32 / s);
                true
            }
            WindowEvent::CursorLeft { .. } => {
                if !self.input.down {
                    self.input.cursor = (-1.0e4, -1.0e4);
                }
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    _ => return false,
                };
                let p = self.input.cursor;
                match state {
                    ElementState::Pressed => self.input.pointer_down(b, p),
                    ElementState::Released => self.input.pointer_up(b, p),
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.input.wheel += match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                true
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                self.input.keys.push(KeyIn::Text(text.clone()));
                true
            }
            WindowEvent::KeyboardInput { .. } => match key {
                Some(k) => {
                    self.input.keys.push(k);
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// The card's rect inside the window, CSS px.
    pub fn card_rect(&self) -> [f32; 4] {
        let v = self.shape();
        [PAD + v[0], PAD + v[1], v[2], v[3]]
    }

    /// Paint the content with `f` (it gets the card rect) and present it when anything changed.
    pub fn draw(&mut self, style: &Style, data: &Data, f: impl FnOnce(&mut Ui, [f32; 4])) -> Frame {
        self.draw_in(style, data, None, f)
    }

    /// Animate inside a single allocation. Keep the glass, pointer region and refraction
    /// aligned to the same part of the full backdrop as the surface grows from a corner.
    pub fn draw_in(&mut self, style: &Style, data: &Data, shape: Option<[f32; 4]>, f: impl FnOnce(&mut Ui, [f32; 4])) -> Frame {
        let s = self.scale as f32;
        let win = (self.card.0 + 2.0 * PAD, self.card.1 + 2.0 * PAD);
        let mut p = Painter::new(s, win);
        let card = shape.unwrap_or_else(|| self.card_rect());
        self.region_for(card);
        let mut look = self.look(style);
        if self.dock_look.is_some() && let Some(palette) = self.ambient
            && !style.settings.clear_mode && style.theme.id != "transparent" {
            folder_wash(&mut p, &mut look, card, style.theme, palette);
        }
        // Controls inside the card are concentric with it (`concentric(radius, padding)`).
        let parts = CxParts {
            settings: style.settings,
            theme: style.theme,
            size: style.size,
            lang: style.lang,
            now: chrono::Local::now(),
            card_radius: (self.radius - 8.0).max(6.0),
            icons: &self.icons,
            pictures: &self.pictures,
        };
        let cx = parts.cx(data, &self.instance);
        let mut out = Frame::default();
        {
            let mut ui = Ui::new(&mut p, self.renderer.text(), &mut self.input, &mut out.acts, &cx, self.alpha);
            f(&mut ui, card);
            // Keyboard focus ring (Tab), in the accent, 3 px outside the control.
            if let (Some(_), Some(k)) = (ui.input.kb_focus, ui.kb_rect()) {
                let a = ui.t().accent;
                let rad = (k[3].min(k[2]) / 2.0).min(12.0) + 3.0;
                ui.quad(lucent_render::Quad::new(k[0] - 3.0, k[1] - 3.0, k[2] + 6.0, k[3] + 6.0, [0.0; 4]).radius(rad).border(2.0, a));
            }
            ui.input.kb_total = ui.kb_count();
            out.a11y = ui.take_a11y();
            out.moving = ui.moving;
            out.wake = if ui.input.acted() { Some(0.0) } else { ui.wake };
            out.icons = std::mem::take(&mut ui.icons);
            out.pictures = std::mem::take(&mut ui.pictures);
        }
        self.input.end_frame();
        out.icons.retain(|k| self.icons.peek(k).is_none() && self.icons.should_load(k));
        out.pictures.retain(|(k, src)| !src.is_empty() && self.pictures.layers.peek(k).is_none() && self.pictures.layers.should_load(k));
        look.radius *= self.zoom;
        let v = self.shape();
        let (fw, fh) = ((v[2] + 2.0 * PAD) * s, (v[3] + 2.0 * PAD) * s);
        let (vw, vh) = (fw * self.zoom, fh * self.zoom);
        let viewport = [v[0] * s + (fw - vw) / 2.0, v[1] * s + (fh - vh) / 2.0, vw, vh];
        let (viewport, inner) = if let Some([x, y, w, h]) = shape {
            let (dx, dy) = (x - PAD, y - PAD);
            let [ix, iy, iw, ih] = self.inner;
            let (sx, sy) = (iw / self.card.0, ih / self.card.1);
            ([dx * s, dy * s, (w + 2.0 * PAD) * s, (h + 2.0 * PAD) * s],
             [ix + dx * sx, iy + dy * sy, w * sx, h * sy])
        } else { (viewport, self.inner) };
        let glass = GlassDraw { look, hover: Hover::default(), viewport, inner };
        if self.shown {
            let scene = (glass, crate::content_hash(&p.quads, &p.texts));
            if self.dirty || self.last_scene.as_ref() != Some(&scene) {
                self.window.pre_present_notify();
                self.dirty = !self.renderer.render(&glass, None, None, &p.quads, &p.texts, (p.quads.len(), p.texts.len()));
                if !self.dirty {
                    self.last_scene = Some(scene);
                }
            }
        }
        out
    }

    /// Use the monitor's actual material but keep the tile independent of dock motion and auto-hide.
    pub fn follow_dock(&mut self, bar: &crate::Bar, menu: bool) {
        if bar.live() {
            self.dock_frame = None;
        } else {
            // The bar's 128×32 album strip distorts on a square tile. Keep a stable
            // surface here and let the existing cover palette crossfade above it.
            let frame = bar.surface_frame();
            if self.dock_frame.as_ref() != Some(&frame) {
                let (w, h) = frame.upload(&mut self.renderer);
                self.inner = [0.0, 0.0, w as f32, h as f32];
                self.dock_frame = Some(frame);
                self.dirty = true;
            }
        }
        let lum = if bar.live() { self.lum } else { bar.lum };
        let dock = crate::Bar::dock_look(&bar.dock, bar.body, self.scale as f32, lum, bar.test_pill);
        let look = folder_look(dock, &bar.dock, &bar.dock.theme, self.card_rect(), menu);
        self.radius = look.radius;
        self.dock_look = Some(look);
    }

    /// The dock's frosted fallback look (« Verre dépoli »): the theme surface, blurred, with the glass rim.
    fn look(&self, style: &Style) -> Look {
        if let Some(look) = self.dock_look { return look }
        let t = style.theme;
        let live = self.is_live();
        let frost = if self.matte && live {
            // Thick frosted glass: the deepest blur, a dark veil, no refraction or rim lensing, gentle colour.
            lucent_render::Frost { refraction: 0.0, clarity: 0.0, rim: 0.3, vibrancy: 1.2, tint: 0.42, ..frost_preset(&t.id, 0.75) }
        } else {
            let f = frost_preset(&t.id, style.settings.glass_frost_level as f32);
            lucent_render::Frost { refraction: f.refraction * style.settings.glass_refraction as f32, ..f }
        };
        // Live: the iOS glass over what is behind, softened over bright backdrops like the dock.
        let lum = if live { (10.0 * crate::smoothstep(0.4, 0.8, self.lum)).round() / 10.0 } else { 0.0 };
        let mut frost = bright_diffusion(frost, lum);
        if let (true, Some(p)) = (live, &self.ambient) {
            crate::dock::music_veil(&mut frost, p);
        }
        if self.dock_material {
            frost.refraction *= style.settings.glass_refraction as f32;
        }
        if !live {
            frost.pure = 1.0;
        }
        let tint = if live && self.dock_material && self.ambient.is_none() {
            crate::ui::theme::tint_palette(&style.settings.glass_tint)
        } else {
            None
        };
        Look {
            frost,
            radius: self.radius,
            pad: PAD,
            dpr: self.scale as f32,
            lum: if live { self.lum } else { 0.0 },
            body: self.body.unwrap_or([t.surface[0], t.surface[1], t.surface[2]]),
            bulge: 0.0,
            edge_dir: 1.0,
            ambient: self.ambient.or(tint).unwrap_or([[1.0; 3]; 3]),
            ambient_mix: if tint.is_some() { 1.0 } else { 0.0 },
            tint_fill: if tint.is_some() { 1.0 } else if live { self.ambient.as_ref().map_or(0.0, crate::dock::music_tint) } else { 0.0 },
            opacity: self.opacity,
            hollow: self.dock_material && t.id == "transparent",
            blob: [0.0; 4],
            blob_ext: 0.0,
            reach: [0.0; 2],
        }
    }
}

/// A broad diagonal wash keeps the primary colour at the top and the label on a
/// quieter part of the glass. Both layers sit underneath icons, thumbnails and text.
fn folder_wash(p: &mut Painter, look: &mut Look, [x, y, w, h]: [f32; 4], theme: &Theme, palette: [[f32; 3]; 3]) {
    use lucent_render::Quad;
    // Scale the wash with the animated shape, not the preallocated window.
    let expanded = crate::smoothstep(crate::dock::desktop::MAX_SIZE, 300.0, w);
    // The full dock shader places three separate lights across its width.
    // Keep only a trace on the rim, then paint the cover colours below.
    look.ambient = palette;
    look.ambient_mix = 0.12;
    look.tint_fill = 0.0;
    look.frost.vibrancy = look.frost.vibrancy.min(1.12);
    look.frost.clarity *= 0.55;
    look.body = [theme.menu[0], theme.menu[1], theme.menu[2]];
    look.frost.pure = if theme.body == crate::ui::theme::Body::Live {
        let veil = 0.14 + 0.54 * crate::smoothstep(0.20, 0.86, look.lum);
        veil + (0.82 - veil) * expanded
    } else {
        1.0
    };

    let [a, b, c] = palette;
    let mix = |l: [f32; 3], r: [f32; 3], t: f32, alpha| {
        let f = |i: usize| l[i] + (r[i] - l[i]) * t;
        [f(0), f(1), f(2), alpha]
    };
    let light = theme.text[0] < 0.5;
    let base = if light { [0.98, 0.98, 1.0] } else { [0.035, 0.04, 0.065] };
    let k = 1.0 - 0.60 * expanded;
    let glass = Quad::new(x, y, w, h, [0.0; 4]).radius(look.radius);
    p.quad(glass.ramp(2.0, [0.0, 0.55, 1.0], [
        mix(a, b, 0.05, 0.68 * k), mix(a, b, 0.48, 0.35 * k), mix(c, a, 0.10, 0.60 * k),
    ]));
    let veil = |alpha| [base[0], base[1], base[2], alpha];
    p.quad(glass.ramp(0.0, [0.0, 0.50, 1.0], [
        veil(0.0), veil(0.045), veil(0.55 - 0.40 * expanded),
    ]).border_ramp(0.85, [[1.0, 1.0, 1.0, 0.33], [1.0, 1.0, 1.0, 0.12], veil(0.18)]));
}

fn folder_look(mut look: Look, dock: &crate::dock::Dock, theme: &Theme, rect: [f32; 4], menu: bool) -> Look {
    use crate::widgets::{Backdrop, BackdropStyle, card_radius};
    let expanded = rect[2] > crate::dock::desktop::MAX_SIZE;
    let popup = menu || (expanded && (look.hollow || dock.settings.clear_mode));
    let style = if popup { BackdropStyle::Menu } else { BackdropStyle::Dock };
    look.radius = (dock.settings.dock_radius as f32).clamp(0.0, dock.size.height * 0.5);
    if dock.settings.clear_mode && !expanded {
        // Clear mode gives each item the translucent capsule used by Dock::paint_clear_capsules.
        look.radius = card_radius(look.radius, &dock.size);
        look.hollow = false;
        look.body = [theme.menu[0], theme.menu[1], theme.menu[2]];
        look.frost.pure = 1.0;
        return crate::backdrop_look(look, 0.78, theme, Backdrop { rect, alpha: 1.0, style }, false);
    }
    crate::backdrop_look(look, 1.0, theme, Backdrop { rect, alpha: 1.0, style }, false)
}

impl Drop for Panel {
    fn drop(&mut self) {
        crate::overlay::keep_on_top(self.hwnd, false);
        crate::overlay::mark_notch(self.hwnd, false);
        crate::overlay::keep_on_desktop(self.hwnd, false);
        // A floating card that closes ends its own capture thread.
        if let Some(l) = self.live.take() {
            lucent_core::graphics::dxgi_capture::clear_overlay(&l);
        }
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;
    use crate::{Bar, dock::{Dock, body_of}};

    #[test]
    fn folder_ambiance_preserves_palette_and_adapts_to_brightness_and_opening() {
        let palette = [[0.9, 0.1, 0.2], [0.1, 0.8, 0.9], [0.9, 0.6, 0.2]];
        let paint = |id: &str, lum, width| {
            let mut dock = Dock::new(Settings { theme: id.into(), ..Default::default() }, Lang::De);
            dock.ambient = Some(palette);
            let mut look = Bar::dock_look(&dock, body_of(&dock.settings, true), 1.0, lum, false);
            let mut p = Painter::new(1.0, (400.0, 300.0));
            folder_wash(&mut p, &mut look, [PAD, PAD, width, 88.0], &dock.theme, palette);
            assert_eq!(look.ambient, palette);
            assert!(look.ambient_mix < 0.2);
            assert_eq!(look.tint_fill, 0.0);
            assert_eq!(p.quads.len(), 2);
            (look.frost.pure, p.quads[0].fill, p.quads[1].fill)
        };
        let (dark, colors, label) = paint("liquid-glass", 0.1, 100.0);
        let (bright, _, _) = paint("liquid-glass", 0.9, 100.0);
        let (opening, _, _) = paint("liquid-glass", 0.9, 230.0);
        let (open, faded, _) = paint("liquid-glass", 0.9, 352.0);
        assert!(dark < bright && bright < opening && opening < open);
        assert!(colors[0][0] > colors[0][1] && colors[0][3] > faded[0][3]);
        assert!(label[2][3] > label[0][3]);
        let (solid, _, light_label) = paint("frost", 0.1, 100.0);
        assert_eq!(solid, 1.0);
        assert!(light_label[2][0] > label[2][0]);
    }

    #[test]
    fn folder_base_uses_the_dock_material_including_glass_tint_and_music() {
        let tile = [PAD, PAD, 100.0, 88.0];
        for id in ["liquid-glass", "matte-glass", "obsidian", "transparent"] {
            let settings = Settings { theme: id.into(), glass_tint: "mint".into(), ..Default::default() };
            let mut dock = Dock::new(settings, Lang::De);
            for music in [None, Some([[0.7, 0.3, 0.2]; 3])] {
                dock.ambient = music;
                let base = Bar::dock_look(&dock, body_of(&dock.settings, true), 1.25, 0.45, false);
                let look = folder_look(base, &dock, &dock.theme, tile, false);
                assert_eq!(look.ambient, base.ambient);
                assert_eq!(look.ambient_mix, base.ambient_mix);
                assert_eq!(look.tint_fill, base.tint_fill);
                assert_eq!(look.body, base.body);
                assert_eq!(look.hollow, base.hollow);
                assert_eq!(look.frost.pure, base.frost.pure);
                assert_eq!(look.frost.refraction, base.frost.refraction);
                assert_eq!(look.frost.rim, base.frost.rim);
                let menu = folder_look(base, &dock, &dock.theme, [PAD, PAD, 332.0, 248.0], true);
                assert!(!menu.hollow && menu.opacity > 0.0);
            }
            dock.settings.clear_mode = true;
            let base = Bar::dock_look(&dock, body_of(&dock.settings, true), 1.25, 0.45, false);
            assert_eq!(base.opacity, 0.0);
            let clear = folder_look(base, &dock, &dock.theme, tile, false);
            assert!(!clear.hollow && clear.opacity == 0.78);
        }
    }
}

/// Where the drawn shape (`v`, CSS px inside the card at `pos`, screen px) lies in a captured frame whose top-left pixel is
/// at `origin` (screen px): `[x, y, w, h]` frame px, not clamped (a part off the frame is off screen).
fn shape_in_frame(pos: (i32, i32), scale: f64, v: [f32; 4], origin: [i32; 2]) -> [f32; 4] {
    let x = pos.0 as f64 + v[0] as f64 * scale - origin[0] as f64;
    let y = pos.1 as f64 + v[1] as f64 * scale - origin[1] as f64;
    [x as f32, y as f32, (v[2] as f64 * scale) as f32, (v[3] as f64 * scale) as f32]
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_notch_pill_samples_only_what_is_behind_it() {
        // A 900x230 notch card hung 25 px above a 1.25x screen, its 230x52 pill centred at the top; the frame was read
        // from the screen top (clamped) with a 64 px margin on the sides.
        let inner = super::shape_in_frame((750, -25), 1.25, [335.0, 0.0, 230.0, 52.0], [686, 0]);
        assert_eq!(inner, [482.75, -25.0, 287.5, 65.0]);
    }
}
