//! The desktop tile and its expanded contents share the same glass surface.
use super::{Entry, Folders, Hit, Listing, glyph};
use crate::dock::{Button, Command};
use crate::panel::Panel;
use crate::ui::{magnify, paint::Align};
use crate::widgets::ui::{RED, Ui};
use lucent_core::{i18n, win32::apps_enum::{self, AppEntry}};
use lucent_render::Quad;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

pub const TILE: (f32, f32) = (100.0, 88.0);
pub const OPEN: (f32, f32) = (408.0, 348.0);
pub const MENU: (f32, f32) = (352.0, 248.0);
pub const SPACINGS: &[&str] = &["compact", "standard", "wide"];
const MIN_SIZE: f32 = 70.0;
pub const MAX_SIZE: f32 = 160.0;
const ROW: f32 = 94.0;

pub fn spacing_name(lang: i18n::Lang, preset: &str) -> &'static str {
    i18n::ui(lang, match preset {
        "compact" => "liveFolder.compact",
        "wide" => "liveFolder.wide",
        _ => "liveFolder.standard",
    })
}

pub fn tile_size(settings: &lucent_core::storage::settings::Settings) -> (f32, f32) {
    let percent = match settings.desktop_folder_size {
        0 => 100.0 + (settings.dock_height() as f32 - 48.0) * 1.5,
        manual => manual as f32,
    }.round().clamp(MIN_SIZE, MAX_SIZE);
    (percent, (TILE.1 * percent / TILE.0).round())
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Expand,
    Menu,
    SetPreview(bool),
    ToggleLock { all: bool },
    ToggleGrid,
    SetSpacing(&'static str),
    SetSize(u16),
    Fold,
    Remove,
    Launch(Command),
}

pub fn tile(ui: &mut Ui, r: [f32; 4], app: &AppEntry, cover: Option<&mut Cover>, width: f32) -> Option<Action> {
    let t = ui.cx.theme;
    let scale = width / TILE.0;
    let cx = r[0] + r[2] * 0.5;
    let cy = r[1] + r[3] * 0.5 - 10.0 * scale;
    let edge = (if ui.held(r) { 37.0 } else { 41.0 }) * scale;
    let pics = &ui.cx.settings.app_icons;
    let custom = pics.get(&app.id).or_else(|| pics.get(&app.id.to_ascii_lowercase())).map(|name| format!("media:{name}"));
    if let Some(cover) = cover.filter(|c| !c.entries.is_empty()) {
        cover.draw(ui, cx, cy, edge);
    } else {
        let edge = edge * hover_zoom(ui, 0, ui.hovered(r) && !ui.held(r));
        if let Some(key) = custom {
            ui.app_icon(&key, [cx - edge * 0.5, cy - edge * 0.5, edge, edge]);
        } else {
            folder(ui, cx, cy, edge);
        }
    }
    ui.label(&app.name, (12.0 * scale).clamp(10.0, 16.0), 600, r[0] + 7.0, r[2] - 14.0, cy + 32.0 * scale, Align::Center, t.text);
    if ui.clicked_with(r, Button::Right) { return Some(Action::Menu) }
    ui.clicked(r).then_some(Action::Expand)
}

fn choice(ui: &mut Ui, r: [f32; 4], text: &str, icon: Option<char>, selected: bool) -> bool {
    let t = ui.cx.theme;
    let cy = r[1] + r[3] * 0.5;
    let (bg, opacity) = if ui.hovered(r) { (t.card_hover, 1.0) }
        else if selected { (t.accent, 0.18) } else { (t.track, 0.6) };
    ui.quad(Quad::new(r[0], r[1], r[2], r[3], bg).radius(9.0).opacity(opacity));
    if let Some(g) = icon {
        ui.glyph(g, 14.0, ui.at(r, 18.0, 0.0), cy, if selected { t.accent } else { t.muted });
    }
    let inset = if icon.is_some() { 31.0 } else { 4.0 };
    let w = r[2] - inset - 4.0;
    let font = (12.0 * w / ui.measure(text, 12.0, 550).max(1.0)).clamp(9.0, 12.0);
    let align = if icon.is_some() { Align::Start } else { Align::Center };
    ui.label(text, font, 550, ui.at(r, inset, w), w, cy, align, if selected { t.text } else { t.muted });
    ui.clicked(r)
}

pub fn menu(ui: &mut Ui, r: [f32; 4], app: &AppEntry, preview: bool, locked: bool, all_locked: Option<bool>) -> Option<Action> {
    let t = ui.cx.theme;
    let lang = ui.cx.lang;
    let cy = r[1] + 21.0;
    let close = [ui.at(r, r[2] - 37.0, 28.0), cy - 14.0, 28.0, 28.0];
    ui.label(&app.name, 13.0, 650, ui.at(r, 18.0, r[2] - 62.0), r[2] - 62.0, cy, Align::Start, t.text);
    ui.name_control(i18n::dock(lang, i18n::Dock::CloseWindow));
    if ui.icon_button(close, glyph::CLOSE, 11.0, t.muted, ui.hovered(close).then_some(t.card_hover)) {
        return Some(Action::Fold);
    }
    let width = (r[2] - 22.0) * 0.5;
    let button = |ui: &Ui, off, y, w| [ui.at(r, off, w), r[1] + y, w, 34.0];
    for (enabled, key, icon) in [(true, "liveFolder.preview", glyph::LAYERS), (false, "liveFolder.icon", glyph::FOLDER)] {
        let off = if enabled { 8.0 } else { 14.0 + width };
        if choice(ui, button(ui, off, 42.0, width), i18n::ui(lang, key), Some(icon), enabled == preview) {
            return Some(Action::SetPreview(enabled));
        }
    }
    // Two independent buttons on one line. The dash means only some folders are locked.
    for (all, key, state) in [(false, "liveFolder.lock", Some(locked)), (true, "liveFolder.lockAll", all_locked)] {
        let off = if all { 14.0 + width } else { 8.0 };
        let button = button(ui, off, 82.0, width);
        let cy = button[1] + 17.0;
        let active = state != Some(false);
        let bg = if ui.hovered(button) { t.card_hover } else if active { t.accent } else { t.track };
        let opacity = if active && !ui.hovered(button) { 0.16 } else { 1.0 };
        ui.quad(Quad::new(button[0], button[1], width, button[3], bg).radius(10.0).opacity(opacity));
        let x = ui.at(button, 10.0, 15.0);
        let fill = if active { t.accent } else { [0.0; 4] };
        ui.quad(Quad::new(x, cy - 7.5, 15.0, 15.0, fill).radius(4.0).border(1.0, if active { t.accent } else { t.muted }));
        match state {
            Some(true) => ui.glyph(glyph::CHECK, 10.0, x + 7.5, cy, [1.0; 4]),
            None => ui.quad(Quad::new(x + 3.0, cy - 1.0, 9.0, 2.0, [1.0; 4]).radius(1.0)),
            _ => {}
        }
        let text = i18n::ui(lang, key);
        let w = width - 38.0;
        let size = (12.0 * w / ui.measure(text, 12.0, 550).max(1.0)).clamp(9.0, 12.0);
        ui.label(text, size, 550, ui.at(button, 31.0, w), w, cy, Align::Start, t.text);
        if ui.clicked(button) { return Some(Action::ToggleLock { all }) }
    }
    let settings = ui.cx.settings;
    let grid = settings.desktop_folder_grid;
    let grid_w = (r[2] - 16.0) * 0.37;
    let mark = if grid { glyph::CHECK } else { '\u{E80A}' };
    if choice(ui, button(ui, 8.0, 122.0, grid_w), i18n::ui(lang, "liveFolder.grid"), Some(mark), grid) {
        return Some(Action::ToggleGrid);
    }
    let step = (r[2] - 16.0 - grid_w) / 3.0;
    for (i, &preset) in SPACINGS.iter().enumerate() {
        let rect = button(ui, 12.0 + grid_w + i as f32 * step, 122.0, step - 4.0);
        if choice(ui, rect, spacing_name(lang, preset), None, grid && settings.desktop_folder_spacing == preset) {
            return Some(Action::SetSpacing(preset));
        }
    }

    let auto = settings.desktop_folder_size == 0;
    let label = i18n::ui(lang, "liveFolder.size");
    let cy = r[1] + 178.0;
    let slider = [ui.at(r, 110.0, r[2] - 227.0), cy - 2.5, r[2] - 227.0, 5.0];
    let span = MAX_SIZE - MIN_SIZE;
    let current = tile_size(settings).0;
    ui.name_control(label);
    let change = ui.slider(41, slider, (current - MIN_SIZE) / span, t.accent, ui.rtl(), 5.0 / span);
    let value = change.map_or(current, |v| (MIN_SIZE + v * span).round());
    ui.label(label, 12.0, 550, ui.at(r, 14.0, 86.0), 86.0, cy, Align::Start, t.text);
    ui.label(&format!("{value:.0}%"), 11.5, 600, ui.at(r, r[2] - 107.0, 42.0), 42.0, cy, Align::Center, t.text);
    // Keep the handle under the cursor. Commit a drag once, so it only produces one undo step.
    if !ui.input.down && (change.is_some() || ui.input.active == Some(ui.id(41))) {
        return Some(Action::SetSize(value as u16));
    }
    if choice(ui, button(ui, r[2] - 61.0, 161.0, 53.0), i18n::ui(lang, "liveFolder.auto"), None, auto) {
        return Some(Action::SetSize(0));
    }

    let remove = button(ui, 8.0, 204.0, r[2] - 16.0);
    ui.quad(Quad::new(r[0] + 16.0, r[1] + 199.0, r[2] - 32.0, 1.0, t.faint).opacity(0.35));
    if ui.hovered(remove) {
        ui.quad(Quad::new(remove[0], remove[1], remove[2], remove[3], t.card_hover).radius(10.0));
    }
    ui.glyph(glyph::DELETE, 14.0, ui.at(remove, 18.0, 0.0), r[1] + 221.0, RED);
    ui.label(i18n::ui(lang, "liveFolder.remove"), 12.5, 550, ui.at(remove, 34.0, remove[2] - 42.0), remove[2] - 42.0, r[1] + 221.0, Align::Start, t.text);
    if ui.clicked(remove) { return Some(Action::Remove) }
    None
}

/// Animate only the hovered item. Hit testing always uses the unscaled bounds.
fn hover_zoom(ui: &mut Ui, slot: usize, hovered: bool) -> f32 {
    let id = ui.id(0xF010_0000 + slot as u64);
    if !ui.enabled || !ui.cx.settings.icon_magnify || crate::motion::reduced() {
        ui.input.anim.remove(&id);
        return 1.0;
    }
    let now = Instant::now();
    let (old, dt) = ui.input.anim.remove(&id)
        .map_or((1.0, 1.0 / 60.0), |(s, at)| (s, now.duration_since(at).as_secs_f32().min(0.033)));
    let target = if hovered { magnify::MAG_PEAK } else { 1.0 };
    let value = target + (old - target) * (-dt * magnify::SPRING).exp();
    let moving = (target - value).abs() > 0.002;
    let scale = if moving { value } else { target };
    if moving || hovered { ui.input.anim.insert(id, (scale, now)); }
    ui.moving |= moving;
    scale
}

fn folder(ui: &mut Ui, cx: f32, cy: f32, edge: f32) {
    let t = ui.cx.theme;
    let x = cx - edge * 0.5;
    let y = cy - edge * 0.38;
    ui.quad(Quad::new(x, y, edge * 0.48, edge * 0.4, t.accent).radius(5.0));
    ui.quad(Quad::new(x, y + edge * 0.12, edge, edge * 0.65, t.accent).radius(6.0));
    ui.quad(Quad::new(x + 4.0, y + edge * 0.21, edge - 8.0, edge * 0.32, t.text).radius(3.0).opacity(0.7));
    ui.quad(Quad::new(x, y + edge * 0.28, edge, edge * 0.5, t.accent).radius(6.0));
    ui.quad(Quad::new(x, y + edge * 0.28, edge, edge * 0.5, [1.0; 4]).radius(6.0).opacity(0.22));
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind { Image, Video, File }

fn kind(name: &str) -> Kind {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default();
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "avif" | "tif" | "tiff" => Kind::Image,
        "mp4" | "m4v" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "mpg" | "mpeg" => Kind::Video,
        _ => Kind::File,
    }
}

type Request = (String, bool);
type Mips = Vec<Vec<u8>>;
type Worker = (Sender<Request>, Receiver<Option<Mips>>);

// At most one outstanding preview. A scroll can never queue a whole directory.
// Results stay in the panel's bounded texture array, separate from the app icon cache.
#[derive(Default)]
struct Previews {
    worker: Option<Worker>,
    pending: Option<String>,
    failed: HashSet<String>,
}

impl Previews {
    fn start() -> Worker {
        let (tx, requests) = mpsc::channel::<Request>();
        let (reply, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("lucent-thumbnails".into()).spawn(move || {
            for (path, media) in requests {
                let pixels = apps_enum::file_preview_png(&path, media).and_then(|png| crate::ui::icons::icon_mips(&png));
                if reply.send(pixels).is_err() { break }
            }
        });
        (tx, rx)
    }

    fn poll(&mut self, panel: &mut Panel) {
        let (Some(key), Some((_, rx))) = (&self.pending, &self.worker) else { return };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Some(mips)) => panel.set_icon(key, &mips),
            _ => { self.failed.insert(key.clone()); }
        }
        self.pending = None;
    }

    fn paint(&mut self, ui: &mut Ui, root: &Path, entry: &Entry, (x, y): (f32, f32), edge: f32) {
        if entry.dir {
            folder(ui, x, y, edge);
            return;
        }
        let path = root.join(&entry.name).to_string_lossy().into_owned();
        let key = format!("preview:{:?}:{path}", entry.modified);
        let kind = kind(&entry.name);
        let t = ui.cx.theme;
        if let Some(layer) = ui.cx.icons.peek(&key) {
            ui.quad(Quad::new(x - edge * 0.5, y - edge * 0.5, edge, edge, [0.0; 4]).icon(layer));
        } else {
            if self.pending.is_none() && !self.failed.contains(&key)
                && self.worker.get_or_insert_with(Self::start).0.send((path, kind != Kind::File)).is_ok() {
                self.pending = Some(key);
            }
            ui.glyph(if kind == Kind::Image { glyph::PHOTO } else { glyph::DOC }, (edge * 0.75).min(29.0), x, y, t.muted);
        }
        if kind == Kind::Video {
            let radius = (edge * 0.25).min(11.0);
            ui.quad(Quad::new(x - radius, y - radius, radius * 2.0, radius * 2.0, [0.0, 0.0, 0.0, 0.65]).radius(radius));
            ui.glyph(glyph::PLAY, radius * 0.9, x + radius * 0.09, y, [1.0; 4]);
        }
    }
}

/// A closed tile keeps just the first four entries. No idle reader or thumbnail thread.
#[derive(Default)]
pub struct Cover {
    path: PathBuf,
    entries: Vec<Entry>,
    previews: Previews,
    pending: Option<Receiver<Listing>>,
    due: Option<Instant>,
}

impl Cover {
    pub fn refresh(&mut self) {
        self.due = None;
    }

    pub fn poll(&mut self, panel: &mut Panel, path: &str) {
        if self.path != Path::new(path) {
            *self = Self { path: path.into(), ..Self::default() };
        }
        self.previews.poll(panel);
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                result => result,
            };
            self.pending = None;
            self.entries = result.ok().and_then(Result::ok).unwrap_or_default();
            self.previews.failed.clear();
            self.due = Some(Instant::now() + Duration::from_secs(30));
        } else if self.due.is_none_or(|t| t <= Instant::now()) {
            let path = self.path.clone();
            let (tx, rx) = mpsc::channel();
            let _ = std::thread::Builder::new().name("lucent-tile".into()).spawn(move || {
                let _ = tx.send(super::read_entries(&path, Some(4)));
            });
            self.pending = Some(rx);
        }
    }

    pub fn finish_frame(&mut self) -> Option<Instant> {
        if self.previews.pending.is_none() { self.previews.worker = None; }
        if self.pending.is_some() || self.previews.pending.is_some() {
            Some(Instant::now() + Duration::from_millis(50))
        } else {
            self.due
        }
    }

    fn draw(&mut self, ui: &mut Ui, cx: f32, cy: f32, edge: f32) {
        let count = self.entries.len();
        let size = edge * match count { 1 => 1.02, 2 => 0.76, _ => 0.52 };
        let gap = (size + edge * 0.12) * 0.5;
        for (i, entry) in self.entries.iter().enumerate() {
            let dx = if count == 1 || (count == 3 && i == 2) { 0.0 }
                else if (i % 2 == 0) != ui.rtl() { -gap } else { gap };
            let dy = if count <= 2 { 0.0 } else if i < 2 { -gap } else { gap };
            let slot = [cx + dx - gap, cy + dy - gap, gap * 2.0, gap * 2.0];
            let zoom = hover_zoom(ui, i + 1, ui.hovered(slot) && !ui.input.down);
            let push = (zoom - 1.0) * size * 0.25;
            let x = cx + dx + if dx == 0.0 { 0.0 } else { dx.signum() * push };
            let y = cy + dy - push;
            self.previews.paint(ui, &self.path, entry, (x, y), size * zoom);
        }
    }
}

pub struct Browser {
    view: Folders,
    previews: Previews,
}

impl Browser {
    pub fn new(path: &str) -> Self {
        let mut view = Folders { path: path.into(), ..Default::default() };
        view.navigate(0);
        Self { view, previews: Previews::default() }
    }

    pub fn poll(&mut self, panel: &mut Panel) {
        // Keep a file under the pointer stable until the release frame is consumed.
        if !panel.input.down && panel.input.release.is_none() {
            self.view.poll();
        }
        self.previews.poll(panel);
    }

    pub fn draw(&mut self, ui: &mut Ui, r: [f32; 4]) -> Option<Action> {
        let t = ui.cx.theme;
        let lang = ui.cx.lang;
        let view = &mut self.view;
        if ui.clicked_with([r[0], r[1], r[2], 46.0], Button::Right) {
            return Some(Action::Menu);
        }
        let cy = r[1] + 24.0;
        let close = [ui.at(r, r[2] - 40.0, 30.0), cy - 15.0, 30.0, 30.0];
        let back = [ui.at(r, 10.0, 30.0), cy - 15.0, 30.0, 30.0];
        let title = view.path.file_name().unwrap_or(view.path.as_os_str()).to_string_lossy();
        ui.name_control(i18n::dock(lang, i18n::Dock::CloseWindow));
        if ui.icon_button(close, glyph::CLOSE, 12.0, t.muted, ui.hovered(close).then_some(t.card_hover)) {
            return Some(Action::Fold);
        }
        let mut hit = None;
        if view.history.is_empty() {
            folder(ui, back[0] + 15.0, cy, 21.0);
        } else {
            ui.name_control(i18n::ui(lang, "liveFolder.back"));
            let g = if ui.rtl() { glyph::CHEVRON_RIGHT } else { glyph::CHEVRON_LEFT };
            if ui.icon_button(back, g, 13.0, t.text, ui.hovered(back).then_some(t.card_hover)) {
                hit = Some(Hit::Back);
            }
        }
        ui.label(&title, 14.0, 650, ui.at(r, 46.0, r[2] - 92.0), r[2] - 92.0, cy, Align::Start, t.text);
        let grid = [r[0] + 10.0, r[1] + 46.0, r[2] - 20.0, r[3] - 68.0];
        let items = match &view.listing {
            Some(Ok(list)) if !list.is_empty() => list.as_slice(),
            other => {
                let key = match other {
                    None => "liveFolder.loading",
                    Some(Err(_)) => "liveFolder.unavailable",
                    _ => "liveFolder.empty",
                };
                ui.label(i18n::ui(lang, key), 13.0, 400, grid[0], grid[2], grid[1] + grid[3] * 0.5, Align::Center, t.muted);
                &[]
            }
        };
        let cols = ((grid[2] / 90.0) as usize).clamp(1, 4);
        let cell = grid[2] / cols as f32;
        let depth = view.history.len() as u64;
        let mut hover = None;
        ui.scroll(depth, grid, items.len().div_ceil(cols) as f32 * ROW, |ui, off| {
            let first = (off / ROW) as usize * cols;
            for (i, entry) in items.iter().enumerate().skip(first) {
                let x = ui.at(grid, (i % cols) as f32 * cell, cell);
                let y = grid[1] + (i / cols) as f32 * ROW - off;
                if y >= grid[1] + grid[3] { break }
                let top = (y + 2.0).max(grid[1]);
                let bottom = (y + ROW - 2.0).min(grid[1] + grid[3]);
                if top >= bottom { continue }
                let tile = [x + 2.0, top, cell - 4.0, bottom - top];
                if ui.hovered(tile) {
                    hover = Some(&entry.name);
                    ui.quad(Quad::new(x + 2.0, y + 2.0, cell - 4.0, ROW - 4.0, t.card_hover).radius(12.0));
                }
                let (cx, cy) = (x + cell * 0.5, y + 36.0);
                let zoom = hover_zoom(ui, i, ui.hovered(tile));
                let edge = if entry.dir || kind(&entry.name) == Kind::File { 43.0 * zoom } else { (66.0 * zoom).min(76.0) };
                self.previews.paint(ui, &view.path, entry, (cx, cy), edge);
                let label = super::fitted_name(&entry.name, cell - 12.0, |name| ui.measure(name, 11.5, 500));
                ui.label(&label, 11.5, 500, x + 6.0, cell - 12.0, y + 76.0, Align::Center, t.text);
                if ui.clicked(tile) { hit = Some(Hit::Item(i)) }
            }
        });
        if let Some(name) = hover {
            ui.label(name, 10.5, 500, r[0] + 14.0, r[2] - 28.0, r[1] + r[3] - 10.0, Align::Center, t.muted);
        }
        if self.previews.pending.is_some() { ui.wake_in(0.016); }
        if let Some(s) = view.wake() { ui.wake_in(s.max(0.05)); }
        if let Some(hit) = hit {
            if let Some(cmd) = view.activate(hit) { return Some(Action::Launch(cmd)); }
            if matches!(hit, Hit::Item(_)) {
                ui.input.scroll.remove(&ui.id(depth + 1));
            }
            self.previews.failed.clear();
            ui.moving = true;
        }
        None
    }
}
