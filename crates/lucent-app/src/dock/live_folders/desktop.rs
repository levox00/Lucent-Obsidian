//! The desktop tile and its expanded contents share the same glass surface.
use super::{Folders, Hit, glyph};
use crate::dock::{Button, Command};
use crate::panel::Panel;
use crate::ui::paint::Align;
use crate::widgets::ui::Ui;
use lucent_core::{i18n, win32::apps_enum::{self, AppEntry}};
use lucent_render::Quad;
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

pub const TILE: (f32, f32) = (100.0, 88.0);
pub const OPEN: (f32, f32) = (408.0, 348.0);
const ROW: f32 = 94.0;

#[derive(Debug, PartialEq)]
pub enum Action {
    Expand,
    Fold,
    Remove,
    Launch(Command),
}

pub fn tile(ui: &mut Ui, r: [f32; 4], app: &AppEntry) -> Option<Action> {
    let t = ui.cx.theme;
    let cx = r[0] + r[2] * 0.5;
    let cy = r[1] + r[3] * 0.5 - 10.0;
    let edge = if ui.held(r) { 37.0 } else if ui.hovered(r) { 45.0 } else { 41.0 };
    let pics = &ui.cx.settings.app_icons;
    let custom = pics.get(&app.id).or_else(|| pics.get(&app.id.to_ascii_lowercase())).map(|name| format!("media:{name}"));
    if let Some(key) = custom {
        ui.app_icon(&key, [cx - edge * 0.5, cy - edge * 0.5, edge, edge]);
    } else {
        folder(ui, cx, cy, edge);
    }
    ui.label(&app.name, 12.0, 600, r[0] + 7.0, r[2] - 14.0, cy + 32.0, Align::Center, t.text);
    if ui.clicked_with(r, Button::Right) { return Some(Action::Remove) }
    ui.clicked(r).then_some(Action::Expand)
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

// At most one outstanding preview. A scroll can never queue a whole directory.
// Results stay in the panel's bounded texture array, separate from the app icon cache.
struct Previews {
    tx: Sender<Request>,
    rx: Receiver<Option<Mips>>,
    pending: Option<String>,
    failed: HashSet<String>,
}

impl Previews {
    fn new() -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (reply, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("lucent-thumbnails".into()).spawn(move || {
            for (path, media) in requests {
                let pixels = apps_enum::file_preview_png(&path, media).and_then(|png| crate::ui::icons::icon_mips(&png));
                if reply.send(pixels).is_err() { break }
            }
        });
        Self { tx, rx, pending: None, failed: HashSet::new() }
    }

    fn poll(&mut self, panel: &mut Panel) {
        let Some(key) = &self.pending else { return };
        match self.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Some(mips)) => panel.set_icon(key, &mips),
            _ => { self.failed.insert(key.clone()); }
        }
        self.pending = None;
    }

    fn paint(&mut self, ui: &mut Ui, path: String, key: String, kind: Kind, x: f32, y: f32) {
        let t = ui.cx.theme;
        if let Some(layer) = ui.cx.icons.peek(&key) {
            let s = if kind == Kind::File { 43.0 } else { 66.0 };
            ui.quad(Quad::new(x - s * 0.5, y - s * 0.5, s, s, [0.0; 4]).icon(layer));
        } else {
            if self.pending.is_none() && !self.failed.contains(&key) && self.tx.send((path, kind != Kind::File)).is_ok() {
                self.pending = Some(key);
            }
            ui.glyph(if kind == Kind::Image { glyph::PHOTO } else { glyph::DOC }, 29.0, x, y, t.muted);
        }
        if kind == Kind::Video {
            ui.quad(Quad::new(x - 11.0, y - 11.0, 22.0, 22.0, [0.0, 0.0, 0.0, 0.65]).radius(11.0));
            ui.glyph(glyph::PLAY, 10.0, x + 1.0, y, [1.0; 4]);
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
        Self { view, previews: Previews::new() }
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
                if entry.dir {
                    folder(ui, cx, cy, 43.0);
                } else {
                    let path = view.path.join(&entry.name).to_string_lossy().into_owned();
                    let key = format!("preview:{:?}:{path}", entry.modified);
                    self.previews.paint(ui, path, key, kind(&entry.name), cx, cy);
                }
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
