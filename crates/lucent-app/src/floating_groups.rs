//! A floating group or desktop folder is a second view of a dock pin. Only the id,
//! position and tile style are saved. The pin owns the name and contents.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use lucent_core::i18n::{self, Lang};
use lucent_core::win32::apps_enum::AppEntry;
use lucent_render::Quad;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::dock::{Button, Command, Dock, desktop};
mod expand;
mod grid;
use crate::panel::{Panel, Style};
use crate::ui::{drag, menu::inside, paint::Align};
use crate::widgets::ui::{Ui, glyph};
use crate::{App, hmonitor, key_down, ordered_monitors, overlay};

const KV: &str = "floating_groups";
const HEADER: f32 = 38.0;
const INSET: f32 = 8.0;
const CELL: (f32, f32) = (78.0, 74.0);
const MAX_ROWS: usize = 3;
const SAVE_DELAY: Duration = Duration::from_millis(80);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    id: String,
    /// Top left of the card in physical screen pixels.
    pos: (i32, i32),
    #[serde(default)]
    icon_only: bool,
    #[serde(default)]
    locked: bool,
}

fn pin<'a>(apps: &'a [AppEntry], id: &str) -> Option<&'a AppEntry> {
    apps.iter().find(|app| app.id == id && (!app.children.is_empty() || app.folder_path().is_some()))
}

fn restore(raw: &str, apps: &[AppEntry]) -> Vec<Saved> {
    let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(raw) else { return Vec::new() };
    let mut seen = HashSet::new();
    items.into_iter().filter_map(|v| serde_json::from_value::<Saved>(v).ok())
        .filter(|s| pin(apps, &s.id).is_some() && seen.insert(s.id.clone())).collect()
}

fn card_size(count: usize) -> (f32, f32) {
    let columns = count.clamp(2, 4);
    let rows = count.div_ceil(columns).clamp(1, MAX_ROWS);
    (INSET * 2.0 + columns as f32 * CELL.0, HEADER + rows as f32 * CELL.1 + INSET)
}

/// Keep the entire card accessible after a monitor is removed, its DPI changes or a group grows.
fn fit(pos: (i32, i32), card: (f32, f32), scale: f64, work: RECT) -> (i32, i32) {
    let limit = |p: i32, span: f32, lo: i32, hi: i32| {
        p.clamp(lo, lo.max(hi - (span as f64 * scale).ceil() as i32))
    };
    (limit(pos.0, card.0, work.left, work.right), limit(pos.1, card.1, work.top, work.bottom))
}

fn placement(event_loop: &ActiveEventLoop, at: (i32, i32), size: (f32, f32), centered: bool) -> (i32, i32) {
    let monitors = ordered_monitors(event_loop);
    let monitor = monitors.iter().find(|m| {
        let p = m.position();
        let s = m.size();
        (p.x..p.x + s.width as i32).contains(&at.0) && (p.y..p.y + s.height as i32).contains(&at.1)
    }).or_else(|| monitors.first());
    let Some(m) = monitor else { return (0, 0) };
    let Some((work, _)) = overlay::areas(hmonitor(m)) else { return (m.position().x, m.position().y) };
    let scale = m.scale_factor();
    let pos = if centered {
        (at.0 - (size.0 as f64 * scale / 2.0).round() as i32, at.1 - (size.1 as f64 * scale / 2.0).round() as i32)
    } else { at };
    fit(pos, size, scale, work)
}

enum Drag {
    Native,
    /// Pointer offset in logical pixels. A native move loop can activate or raise a tile.
    Desktop(f64, f64),
}

struct Card {
    panel: Panel,
    folder: bool,
    /// Closed dimensions in logical pixels, independent of the current menu or browser.
    tile: (f32, f32),
    locked: bool,
    cover: Option<desktop::Cover>,
    cover_wake: Option<Instant>,
    open: Option<expand::Expansion>,
    waiting: HashSet<String>,
    save_at: Option<Instant>,
    drag: Option<Drag>,
}

impl Card {
    fn new(panel: Panel, folder: bool) -> Self {
        Self {
            tile: panel.card, panel, folder, locked: false, cover: folder.then(desktop::Cover::default), cover_wake: None,
            open: None, waiting: HashSet::new(), save_at: None, drag: None,
        }
    }

    fn set_preview(&mut self, enabled: bool) {
        if self.folder && enabled != self.cover.is_some() {
            self.cover = enabled.then(desktop::Cover::default);
            self.cover_wake = None;
            self.panel.redraw();
        }
    }

    fn set_tile_size(&mut self, tile: (f32, f32)) {
        if self.tile == tile { return }
        self.tile = tile;
        if self.open.is_none() {
            self.panel.resize(tile);
            self.keep_visible();
        }
        self.panel.redraw();
    }

    fn start_drag(&mut self) {
        let press = self.panel.input.press_at;
        self.panel.input.cancel_press();
        if self.locked { return }
        if self.folder {
            let (dx, dy) = if let Some((x, y, _)) = press {
                ((x - crate::dock::PAD) as f64, (y - crate::dock::PAD) as f64)
            } else {
                // A fresh tear-off starts centred under the dock's pointer.
                (self.tile.0 as f64 * 0.5, self.tile.1 as f64 * 0.5)
            };
            self.drag = Some(Drag::Desktop(dx, dy));
            self.save_at = Some(Instant::now());
            return;
        }
        self.drag = Some(Drag::Native);
        self.save_at = Some(Instant::now() + SAVE_DELAY);
        overlay::drag_keeping_clip(&self.panel.window);
    }

    fn move_tile(&mut self, (x, y): (i32, i32)) {
        let Some(Drag::Desktop(dx, dy)) = self.drag else { return };
        let scale = self.panel.scale;
        let at = (x - (dx * scale).round() as i32, y - (dy * scale).round() as i32);
        if self.panel.pos != at {
            // Panel::place uses SWP_NOACTIVATE | SWP_NOZORDER even during a drag.
            self.panel.place(at);
            self.panel.redraw();
        }
    }

    fn keep_visible(&mut self) {
        let Some(m) = self.panel.window.current_monitor() else { return };
        let Some((work, _)) = overlay::areas(hmonitor(&m)) else { return };
        let pos = fit(self.panel.pos, self.panel.card, self.panel.scale, work);
        if pos != self.panel.pos {
            self.panel.place(pos);
            self.save_at = Some(Instant::now() + SAVE_DELAY);
        }
    }
}

#[derive(Default, PartialEq)]
enum Layout {
    #[default]
    WaitingForPins,
    Active,
    Suspended,
}

#[derive(Default)]
pub struct Groups {
    cards: Vec<Card>,
    layout: Layout,
}

impl Groups {
    /// None means some but not all desktop folders are locked. App groups do not count.
    fn all_locked(&self) -> Option<bool> {
        let mut locks = self.cards.iter().filter(|c| c.folder).map(|c| c.locked);
        let first = locks.next().unwrap_or(false);
        locks.all(|v| v == first).then_some(first)
    }

    fn toggle_lock(&mut self, index: usize, all: bool) {
        let locked = if all { self.all_locked() != Some(true) } else { !self.cards[index].locked };
        for (i, card) in self.cards.iter_mut().enumerate() {
            if card.folder && (all || i == index) {
                card.locked = locked;
                card.panel.redraw();
            }
        }
    }

    fn saved(&self) -> Vec<Saved> {
        self.cards.iter().map(|card| Saved {
            id: card.panel.instance.clone(),
            pos: card.open.as_ref().map_or(card.panel.pos, |o| o.anchor),
            icon_only: card.folder && card.cover.is_none(),
            locked: card.locked,
        }).collect()
    }

    fn suspend(&mut self) {
        // Drop the surfaces, capture subscriptions and readers before the working-set trim.
        self.cards = Vec::new();
        self.layout = Layout::Suspended;
    }

    fn open_folder(&mut self, index: usize, path: Option<&str>) {
        for (i, card) in self.cards.iter_mut().enumerate() {
            if i != index { card.collapse(); }
        }
        self.cards[index].expand(path);
    }

    pub fn panels(&self) -> impl Iterator<Item = &Panel> {
        self.cards.iter().filter(|c| c.panel.shown && c.drag.is_some()).map(|c| &c.panel)
    }

    pub fn next(&self) -> Option<Instant> {
        self.cards.iter().flat_map(|c| [c.save_at, c.deadline()]).flatten().min()
    }

    pub fn foreground_changed(&mut self) {
        for card in &mut self.cards { card.desktop_changed(); }
    }

    pub fn redraw(&self) {
        for card in &self.cards {
            card.panel.redraw();
        }
    }

    pub fn restyle(&mut self, lang: Lang) {
        for card in &mut self.cards {
            card.panel.set_locale(lang);
        }
    }

    pub fn on_frame(&mut self, label: &str) -> bool {
        let Some(card) = self.cards.iter_mut().find(|c| c.panel.live.as_deref() == Some(label)) else { return false };
        card.panel.on_frame();
        true
    }

    pub fn icon(&mut self, key: &str, mips: &[Vec<u8>]) {
        for card in self.cards.iter_mut().filter(|c| c.waiting.contains(key)) {
            card.waiting.remove(key);
            card.panel.set_icon(key, mips);
            card.panel.redraw();
        }
    }
}

#[derive(Debug, PartialEq)]
enum Action {
    Close,
    Click(Command),
    Folder(desktop::Action),
}

fn draw(ui: &mut Ui, r: [f32; 4], app: &AppEntry) -> Option<Action> {
    let theme = ui.cx.theme;
    let cy = r[1] + HEADER * 0.5;
    let title_w = r[2] - 68.0;
    // Two columns of dim dots mark the grab handle. The whole surface can be dragged.
    for dx in [0.0, 4.0] {
        for dy in [-4.0, 0.0, 4.0] {
            ui.quad(Quad::new(ui.at(r, 15.0 + dx, 2.0), cy + dy - 1.0, 2.0, 2.0, theme.faint).radius(1.0));
        }
    }
    ui.label(&app.name, 13.0, 600, ui.at(r, 29.0, title_w), title_w, cy, Align::Start, theme.text);
    let close = [ui.at(r, r[2] - 34.0, 26.0), cy - 13.0, 26.0, 26.0];
    ui.name_control(i18n::dock(ui.cx.lang, i18n::Dock::CloseWindow));
    if ui.icon_button(close, glyph::CLOSE, 11.0, theme.muted, ui.hovered(close).then_some(theme.card_hover))
        || ui.clicked_with(r, Button::Right) {
        return Some(Action::Close);
    }

    let columns = app.children.len().clamp(2, 4);
    let rows = app.children.len().div_ceil(columns);
    let view = [r[0] + INSET, r[1] + HEADER, r[2] - 2.0 * INSET, r[3] - HEADER - INSET];
    let mut action = None;
    ui.scroll(1, view, rows as f32 * CELL.1, |ui, off| {
        let first = (off / CELL.1).floor() as usize * columns;
        for (i, child) in app.children.iter().enumerate().skip(first).take(columns * (MAX_ROWS + 1)) {
            let x = ui.at(view, (i % columns) as f32 * CELL.0, CELL.0);
            let y = view[1] + (i / columns) as f32 * CELL.1 - off;
            // Clip pointer targets too, so a partially scrolled tile cannot steal a header click.
            let top = (y + 1.0).max(view[1]);
            let bottom = (y + CELL.1 - 1.0).min(view[1] + view[3]);
            if bottom <= top { continue }
            let tile = [x + 2.0, top, CELL.0 - 4.0, bottom - top];
            let hovered = ui.hovered(tile);
            if hovered {
                ui.quad(Quad::new(x + 2.0, y + 1.0, CELL.0 - 4.0, CELL.1 - 2.0, theme.card_hover).radius(12.0));
            }
            let size = if ui.held(tile) { 31.0 } else if hovered { 37.0 } else { 35.0 };
            let cx = x + CELL.0 / 2.0;
            let pictures = &ui.cx.settings.app_icons;
            let custom = pictures.get(&child.id).or_else(|| pictures.get(&child.id.to_ascii_lowercase())).map(|name| format!("media:{name}"));
            ui.app_icon(custom.as_deref().unwrap_or(&child.icon_key), [cx - size * 0.5, y + 25.0 - size * 0.5, size, size]);
            ui.label(&child.name, 11.0, 500, x + 5.0, CELL.0 - 10.0, y + 55.0, Align::Center, theme.text);
            if !child.windows.is_empty() {
                let (w, c) = if child.is_active { (14.0, theme.accent) } else { (5.0, theme.muted) };
                ui.quad(Quad::new(cx - w / 2.0, y + 65.0, w, 3.0, c).radius(1.5));
            }
            if ui.clicked(tile) {
                action = Dock::member_command(child).map(Action::Click);
            }
        }
    });
    action
}

impl App {
    pub(super) fn layout_desktop_folders(&mut self, force_grid: bool) {
        let mut resized = false;
        for card in self.floating_groups.cards.iter_mut().filter(|c| c.folder && c.drag.is_none()) {
            let screen = card.panel.window.current_monitor();
            let bar = self.bars.iter().find(|b| screen.as_ref() == Some(&b.monitor)).or_else(|| self.bars.first());
            let size = desktop::tile_size(bar.map_or(&self.settings, |b| &b.dock.settings));
            resized |= card.tile != size;
            card.set_tile_size(size);
        }
        if self.settings.desktop_folder_grid && (resized || force_grid) {
            self.floating_groups.align_folders(None, &self.settings.desktop_folder_spacing);
        }
    }

    fn save_floating_groups(&self) {
        let list = self.floating_groups.saved();
        if let Ok(json) = serde_json::to_string(&list) {
            if let Err(e) = self.host.db().kv_set(KV, &json) {
                eprintln!("lucent-obsidian: floating groups not saved: {e}");
            }
        }
    }

    fn open_group_card(&mut self, event_loop: &ActiveEventLoop, id: String, at: (i32, i32), centered: bool) -> Option<&mut Card> {
        let app = pin(&self.apps, &id)?;
        let folder = app.folder_path().is_some();
        let size = if folder {
            let bar = self.bars.iter().find(|b| {
                let p = b.monitor.position();
                let s = b.monitor.size();
                (p.x..p.x + s.width as i32).contains(&at.0) && (p.y..p.y + s.height as i32).contains(&at.1)
            }).or_else(|| self.bars.first());
            desktop::tile_size(bar.map_or(&self.settings, |b| &b.dock.settings))
        } else { card_size(app.children.len()) };
        let pos = placement(event_loop, at, size, centered);
        if let Some(i) = self.floating_groups.cards.iter().position(|c| c.panel.instance == id) {
            let card = &mut self.floating_groups.cards[i];
            if card.locked { return None }
            card.collapse();
            if folder { card.set_tile_size(size); }
            card.panel.place(pos);
            if folder { overlay::place_desktop(card.panel.hwnd, false, false); }
            else { overlay::raise(card.panel.hwnd); }
            card.panel.redraw();
            return Some(card);
        }
        let exclude = self.panels_excluded();
        let class = if folder { overlay::DESKTOP_FOLDER } else { "LucentObsidianGroup" };
        let mut panel = match Panel::new(event_loop, &mut self.gpus, pos, size, 20.0, self.lang, class, exclude) {
            Ok(panel) => panel,
            Err(e) => {
                eprintln!("lucent-obsidian: floating group: {e}");
                return None;
            }
        };
        panel.instance = id;
        panel.dock_material = true;
        panel.show();
        let cards = &mut self.floating_groups.cards;
        cards.push(Card::new(panel, folder));
        cards.last_mut()
    }

    pub(super) fn float_group(&mut self, event_loop: &ActiveEventLoop, id: String, center: (i32, i32)) {
        if self.gaming.is_some() { return }
        let pulling = key_down(VK_LBUTTON.0);
        let Some(card) = self.open_group_card(event_loop, id.clone(), center, true) else { return };
        if pulling && card.panel.shown {
            // The first renderer can take long enough for a quick drag to finish while it loads.
            if let Some(at) = overlay::cursor().filter(|p| *p != center) {
                card.panel.place(placement(event_loop, at, card.panel.card, true));
            }
            if key_down(VK_LBUTTON.0) {
                card.start_drag();
            }
        }
        if self.settings.desktop_folder_grid {
            let i = self.floating_groups.cards.iter().position(|c| c.panel.instance == id);
            if let Some(i) = i { self.floating_groups.align_folders(Some(i), &self.settings.desktop_folder_spacing); }
        }
        self.save_floating_groups();
    }

    pub(super) fn sync_group_game_mode(&mut self, event_loop: &ActiveEventLoop, on: bool) {
        if on && self.floating_groups.layout == Layout::Active {
            self.close_floating_groups();
            self.update_lures();
        } else if !on && self.floating_groups.layout == Layout::Suspended {
            self.sync_floating_groups(event_loop);
        }
    }

    /// Restore only after the app thread has supplied the actual list of live group ids.
    pub(super) fn sync_floating_groups(&mut self, event_loop: &ActiveEventLoop) {
        if self.gaming.is_some() {
            self.floating_groups.layout = Layout::Suspended;
            return;
        }
        if self.floating_groups.layout != Layout::Active {
            self.floating_groups.layout = Layout::Active;
            if let Some(raw) = self.host.db().kv_get(KV) {
                for saved in restore(&raw, &self.apps) {
                    if let Some(card) = self.open_group_card(event_loop, saved.id, saved.pos, false) {
                        card.set_preview(!saved.icon_only);
                        card.locked = card.folder && saved.locked;
                    }
                }
            }
            self.layout_desktop_folders(true);
        }
        let cards = &mut self.floating_groups.cards;
        let before = cards.len();
        cards.retain_mut(|card| {
            let Some(app) = pin(&self.apps, &card.panel.instance) else { return false };
            if card.folder != app.folder_path().is_some() { return false }
            let size = if card.folder { card.panel.card } else { card_size(app.children.len()) };
            if card.panel.card != size {
                card.panel.resize(size);
                card.keep_visible();
            }
            card.panel.redraw();
            true
        });
        if cards.len() != before {
            self.save_floating_groups();
            self.update_lures();
        }
    }

    pub(super) fn close_floating_groups(&mut self) {
        if self.floating_groups.cards.iter().any(|c| c.save_at.is_some()) {
            self.save_floating_groups();
        }
        self.floating_groups.suspend();
    }

    pub(super) fn floating_group_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: &WindowEvent) -> bool {
        let Some(i) = self.floating_groups.cards.iter().position(|c| c.panel.window.id() == id) else { return false };
        let all_locked = self.floating_groups.all_locked();
        let card = &mut self.floating_groups.cards[i];
        match event {
            // External WM_CLOSE (installer, taskkill) must not clear the user's saved layout.
            WindowEvent::CloseRequested => {}
            WindowEvent::Moved(p) => {
                card.panel.moved((p.x, p.y));
                if card.open.is_none() && card.drag.is_none() { card.save_at = Some(Instant::now() + SAVE_DELAY); }
                self.update_lures();
            }
            WindowEvent::RedrawRequested if card.panel.shown => {
                let Some(app) = pin(&self.apps, &card.panel.instance) else { return true };
                let screen = card.panel.window.current_monitor();
                let index = self.bars.iter().position(|b| Some(&b.monitor) == screen.as_ref()).unwrap_or(0);
                let Some(bar) = self.bars.get(index) else { return true };
                // Folder glass retains its theme's own ink throughout a track transition.
                let music = (!card.folder).then(|| bar.dock.music_theme()).flatten();
                let theme = music.as_ref().unwrap_or(&bar.dock.theme);
                card.panel.ambient = bar.dock.ambient;
                if bar.live() != card.panel.live.is_some() {
                    card.panel.set_live(bar.live().then(|| format!("pin-{:x}", card.panel.hwnd.0 as usize)));
                }
                if card.folder { card.panel.follow_dock(bar, card.menu_open()); }
                let style = Style { settings: &bar.dock.settings, theme, size: &bar.dock.size, lang: self.lang };
                let data = &bar.dock.widgets.data;
                let (frame, action) = if card.folder {
                    let (frame, action) = card.draw_folder(&style, data, app, all_locked);
                    (frame, action.map(Action::Folder))
                } else {
                    let mut action = None;
                    let frame = card.panel.draw(&style, data, |ui, r| action = draw(ui, r, app));
                    (frame, action)
                };
                if action.is_some() {
                    card.panel.input.cancel_press();
                }
                let mut redraw = frame.moving;
                for key in frame.icons {
                    if let Some(mips) = self.icon_cache.get(&key) {
                        card.panel.set_icon(&key, mips);
                        redraw = true;
                    } else {
                        card.waiting.insert(key.clone());
                        if self.requested.insert(key.clone()) {
                            let _ = self.icons.send(key);
                        }
                    }
                }
                if redraw { card.panel.redraw() }
                match action {
                    Some(Action::Close | Action::Folder(desktop::Action::Remove)) => {
                        self.floating_groups.cards.remove(i);
                        self.update_lures();
                        self.save_floating_groups();
                    }
                    Some(Action::Folder(desktop::Action::Expand)) => {
                        if let Some(path) = app.folder_path() { self.floating_groups.open_folder(i, Some(path)); }
                    }
                    Some(Action::Folder(desktop::Action::Menu)) => self.floating_groups.open_folder(i, None),
                    Some(Action::Folder(desktop::Action::ToggleLock { all })) => {
                        self.floating_groups.toggle_lock(i, all);
                        self.save_floating_groups();
                    }
                    Some(Action::Folder(change @ (desktop::Action::ToggleGrid | desktop::Action::SetSpacing(_) | desktop::Action::SetSize(_)))) => {
                        let mut settings = self.settings.clone();
                        match change {
                            desktop::Action::ToggleGrid => settings.desktop_folder_grid = !settings.desktop_folder_grid,
                            desktop::Action::SetSpacing(preset) => {
                                settings.desktop_folder_grid = true;
                                settings.desktop_folder_spacing = preset.into();
                            }
                            desktop::Action::SetSize(value) => settings.desktop_folder_size = value,
                            _ => unreachable!(),
                        }
                        self.apply_settings(event_loop, settings, true);
                    }
                    Some(Action::Folder(desktop::Action::SetPreview(enabled))) => {
                        card.set_preview(enabled);
                        card.fold();
                        self.save_floating_groups();
                    }
                    Some(Action::Folder(desktop::Action::Fold)) => card.fold(),
                    Some(Action::Folder(desktop::Action::Launch(cmd))) => {
                        card.fold();
                        self.command(index, Some(cmd), event_loop);
                    }
                    Some(Action::Click(cmd)) => self.command(index, Some(cmd), event_loop),
                    None => {}
                }
            }
            _ => {
                if card.panel.window_event(event, None) {
                    let input = &card.panel.input;
                    if card.open.is_none() && let Some((x, y, Button::Left)) = input.press_at
                        && input.down && (x - input.cursor.0).hypot(y - input.cursor.1) > drag::START_PX {
                        if key_down(VK_LBUTTON.0) {
                            card.start_drag();
                        } else {
                            card.panel.input.cancel_press();
                        }
                    }
                    card.panel.redraw();
                }
            }
        }
        true
    }

    pub(super) fn tick_floating_groups(&mut self, now: Instant) {
        let mut changed = false;
        for i in (0..self.floating_groups.cards.len()).rev() {
            let card = &mut self.floating_groups.cards[i];
            card.tick_browser(now);
            if !card.save_at.is_some_and(|due| now >= due) { continue }
            if matches!(card.drag, Some(Drag::Desktop(..))) && let Some(at) = overlay::cursor() {
                card.move_tile(at);
            }
            if card.drag.is_some() && key_down(VK_LBUTTON.0) {
                card.save_at = Some(now + Duration::from_millis(if card.folder { 10 } else { 40 }));
                continue;
            }
            card.save_at = None;
            changed = true;
            let dragged = card.drag.take().is_some();
            // A large card can be held by its header. Dropping that handle also returns the card.
            if dragged && (self.over_dock(&self.floating_groups.cards[i].panel) || overlay::cursor().is_some_and(|(x, y)| {
                self.bars.iter().any(|b| b.visible() && inside(b.to_screen(b.dock.screen_pill()), (x as f32, y as f32)))
            })) {
                self.floating_groups.cards.remove(i);
            } else {
                self.floating_groups.cards[i].keep_visible();
                if dragged && self.floating_groups.cards[i].folder {
                    overlay::place_desktop(self.floating_groups.cards[i].panel.hwnd, false, false);
                    self.layout_desktop_folders(false);
                    if self.settings.desktop_folder_grid {
                        self.floating_groups.align_folders(Some(i), &self.settings.desktop_folder_spacing);
                    }
                }
            }
        }
        if changed {
            self.update_lures();
            self.save_floating_groups();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Measure;
    use crate::ui::{paint::Painter, theme};
    use crate::widgets::{CxParts, Data};
    use crate::widgets::ui::Input;
    use lucent_core::win32::apps_enum::AppWindow;

    fn app(id: &str) -> AppEntry {
        AppEntry {
            id: id.into(), name: id.into(), exe_path: None, icon_key: id.into(), pinned_path: Some(id.into()),
            is_folder: false, launch_path: Some(id.into()), windows: vec![], is_active: false, children: vec![],
        }
    }

    fn pair() -> AppEntry {
        let mut running = app("B");
        running.windows.push(AppWindow { hwnd: 42, is_active: false, is_minimized: true, title: "B".into() });
        AppEntry { name: "Tools".into(), children: vec![app("A.lnk"), running], ..app("lucent:group:1") }
    }

    #[test]
    fn restore_keeps_only_one_live_card_per_group_even_after_rename() {
        let mut apps = [pair(), app("not-a-group")];
        let saved = vec![Saved { id: apps[0].id.clone(), pos: (-1560, 144), icon_only: false, locked: false }];
        let raw = serde_json::to_string(&saved).unwrap();
        apps[0].name = "Design".into();
        assert_eq!(restore(&raw, &apps), saved);
        assert_eq!(restore(r#"[
            {"id":"lucent:group:1","pos":[-1560,144]}, {"id":"lucent:group:1","pos":[0,0]},
            {"id":"lucent:group:2","pos":[3,4]}, {"id":"not-a-group","pos":[2,0]}, null
        ]"#, &apps), saved);
        assert!(restore(&raw, &apps[1..]).is_empty());
        assert!(restore("broken", &apps).is_empty());
    }

    #[test]
    fn existing_folders_default_to_previews_and_keep_independent_choices() {
        let folders = [r"C:\One", r"C:\Two"].map(|id| AppEntry { is_folder: true, ..app(id) });
        let raw = r#"[{"id":"C:\\One","pos":[15,20]},{"id":"C:\\Two","pos":[40,80],"icon_only":true}]"#;
        let saved = restore(raw, &folders);
        assert_eq!(saved.len(), 2);
        assert!(!saved[0].icon_only && saved[1].icon_only);
        assert!(saved.iter().all(|s| !s.locked));
        assert_eq!(restore(&serde_json::to_string(&saved).unwrap(), &folders), saved);
    }

    #[test]
    fn fits_a_scrolling_card_to_the_monitors_work_area_at_its_dpi() {
        let work = RECT { left: -1920, top: -40, right: 0, bottom: 1040 };
        assert_eq!(fit((-1600, 158), card_size(2), 1.5, work), (-1600, 158));
        assert_eq!(fit((-70, 1000), card_size(2), 1.5, work), (-258, 860));
        assert_eq!(fit((-4500, -250), card_size(14), 2.0, work), (-1920, -40));
        assert_eq!(card_size(12), card_size(300));
    }

    fn render(group: &AppEntry, input: &mut Input, lang: Lang) -> Option<Action> {
        struct Fixed;
        impl Measure for Fixed {
            fn measure(&mut self, text: &str, style: lucent_render::TextStyle) -> [f32; 2] {
                [text.chars().count() as f32 * style.size * 0.5, style.size * 1.3]
            }
            fn has_icons(&self) -> bool { true }
        }
        let (w, h) = card_size(group.children.len());
        let parts = CxParts {
            settings: &Default::default(), theme: &theme::theme("liquid-glass", ""), size: &theme::size("medium"),
            lang, now: chrono::Local::now(), card_radius: 12.0, icons: &Default::default(), pictures: &Default::default(),
        };
        let data = Data::default();
        let cx = parts.cx(&data, &group.id);
        let mut painter = Painter::new(1.0, (w, h));
        let mut fixed = Fixed;
        let mut acts = Vec::new();
        let mut ui = Ui::new(&mut painter, &mut fixed, input, &mut acts, &cx, 1.0);
        draw(&mut ui, [0.0, 0.0, w, h], group)
    }

    #[test]
    fn card_clicks_use_the_group_targets_and_mirror_the_grid() {
        let group = pair();
        let click = |button, p, lang| {
            let mut input = Input::default();
            input.pointer_down(button, p);
            input.pointer_up(button, p);
            render(&group, &mut input, lang)
        };
        assert_eq!(click(Button::Left, (46.0, 60.0), Lang::De), Some(Action::Click(Command::LaunchDirect("A.lnk".into()))));
        assert_eq!(click(Button::Left, (46.0, 60.0), Lang::Ar), Some(Action::Click(Command::Activate(42))));
        assert_eq!(click(Button::Left, (152.0, 19.0), Lang::De), Some(Action::Close));
        assert_eq!(click(Button::Right, (46.0, 60.0), Lang::De), Some(Action::Close));
        assert_eq!(click(Button::Left, (46.0, 19.0), Lang::De), None);
    }

    #[test]
    fn native_drag_consumes_the_press_even_if_a_release_arrives_late() {
        let group = pair();
        let mut input = Input::default();
        let p = (46.0, 60.0);
        input.pointer_down(Button::Left, p);
        input.cancel_press();
        assert!(!input.down && input.press.is_none() && input.press_at.is_none());
        input.pointer_up(Button::Left, p);
        assert_eq!(render(&group, &mut input, Lang::De), None);
        input.end_frame();
        input.pointer_up(Button::Right, p);
        assert_eq!(render(&group, &mut input, Lang::De), None);
    }

    #[test]
    #[ignore = "requires a Windows desktop and DX12 adapter"]
    fn native_group_panel_renders_and_resizes_without_showing_or_launching_apps() {
        use winit::{application::ApplicationHandler, event_loop::EventLoop, platform::windows::EventLoopBuilderExtWindows};
        struct Check(bool);
        impl ApplicationHandler for Check {
            fn resumed(&mut self, events: &ActiveEventLoop) {
                let mut gpus = Vec::new();
                let group = pair();
                let mut panel = Panel::new(events, &mut gpus, (100, 100), card_size(2), 20.0, Lang::De, "LucentGroupTest", false).unwrap();
                let style = Style {
                    settings: &Default::default(), theme: &theme::theme("liquid-glass", ""),
                    size: &theme::size("medium"), lang: Lang::De,
                };
                let data = Data::default();
                panel.dock_material = true;
                // Enable the renderer only. The HWND stays hidden and all input is local.
                panel.shown = true;
                let first = panel.draw(&style, &data, |ui, r| assert_eq!(draw(ui, r, &group), None));
                assert_eq!(first.icons, ["A.lnk", "B"]);
                let mut larger = group.clone();
                larger.children.extend((0..11).map(|i| app(&format!("Tool {i}"))));
                panel.resize(card_size(larger.children.len()));
                let [x, y, ..] = panel.card_rect();
                let at = (x + 46.0, y + 60.0);
                panel.input.pointer_down(Button::Left, at);
                panel.input.pointer_up(Button::Left, at);
                let mut action = None;
                panel.draw(&style, &data, |ui, r| action = draw(ui, r, &larger));
                assert_eq!(action, Some(Action::Click(Command::LaunchDirect("A.lnk".into()))));
                assert_eq!(panel.window.is_visible(), Some(false));
                expand::tests::check_folder(events, &mut gpus);
                crate::island::tests::check_player(events, &mut gpus);
                self.0 = true;
                events.exit();
            }
            fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        }
        let mut check = Check(false);
        EventLoop::builder().with_any_thread(true).build().unwrap().run_app(&mut check).unwrap();
        assert!(check.0);
    }
}
