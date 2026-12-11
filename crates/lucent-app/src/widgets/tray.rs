//! Hidden icons (HiddenTrayButton.tsx) and USB Eject (UsbEjectWidget.tsx).
//!
//! Hidden icons: a chevron tile; its card is a grid of notification-area apps (lucent-core
//! `tray_icons`, never the Windows tray itself). Click = Open, right click = Lucent's own Open / Settings / Quit menu,
//! hover = the app's name. Plugged USB drives are listed under the grid. Icons are PNG data URLs, decoded into the
//! dock's icon layers like app icons.

use lucent_core::win32::tray_icons::Action;
use lucent_render::Quad;
use serde_json::Value;

use super::data::{flag, num, text};
use super::format;
use super::ui::{RED, Ui, glyph};
use super::{Act, Cx, DockWidget, Need, Span};
use crate::dock::{Button, Measure};
use crate::ui::paint::Align;
use crate::ui::theme::{Size, with_alpha};

pub fn make(id: &str) -> Option<Box<dyn DockWidget>> {
    match id {
        "hidden-tray" => Some(Box::new(Tray::default())),
        "usb" => Some(Box::new(Usb::default())),
        _ => None,
    }
}

const COLUMNS: usize = 5;
const ICON_INSET: f32 = 3.0;

fn grid_metrics(size: &Size) -> (f32, f32, f32) {
    let cell = size.icon * 0.73 + 2.0 * ICON_INSET;
    let gap = size.gap + 4.0;
    let width = COLUMNS as f32 * cell + (COLUMNS - 1) as f32 * gap;
    (cell, gap, width)
}

/// The tile's width: the icon size + 10 px (`calc(var(--lb-icon) + 10px)`), the USB pill the same.
fn chevron_width(size: &Size) -> f32 {
    size.icon + 10.0
}

#[derive(Default)]
struct Tray {
    /// The icon whose menu is open (its id).
    menu: Option<String>,
    /// Apps just quit: hidden from the grid until the list drops them (5 s at most), so the next one can be quit at once.
    quitting: Vec<(String, std::time::Instant)>,
}

fn drives(cx: &Cx) -> Vec<Value> {
    cx.data.get("usb").as_array().cloned().unwrap_or_default()
}

/// One row per drive: name + letter, used space, Eject (`UsbDriveRows`). Returns the height used.
fn drive_rows(ui: &mut Ui, r: [f32; 4], y0: f32, list: &[Value]) -> f32 {
    let cx = ui.cx;
    let (text_c, faint, accent, track, card) = (cx.theme.text, cx.theme.faint, cx.theme.accent, cx.theme.track, cx.theme.card);
    let l = cx.lang;
    let mut y = y0;
    for d in list {
        let b = [r[0], y, r[2], 52.0];
        ui.quad(Quad::new(b[0], b[1], b[2], b[3], card).radius(8.0));
        ui.glyph(glyph::USB, 16.0, ui.at(b, 8.0, 16.0) + 8.0, y + 26.0, accent);
        let (free, total) = (num(d, "freeBytes").unwrap_or(0.0), num(d, "totalBytes").unwrap_or(0.0));
        let used = if total > 0.0 { 1.0 - free / total } else { 0.0 };
        let label = match text(d, "label") {
            "" => cx.t("usb.drive"),
            s => s,
        };
        let eject = cx.t("usb.eject");
        let bw = ui.measure(eject, 12.0, 600) + 20.0;
        let x = 8.0 + 16.0 + 10.0;
        let w = b[2] - x - bw - 16.0;
        ui.label(&format!("{label} ({})", text(d, "letter")), 12.5, 600, ui.at(b, x, w), w, y + 12.0, Align::Start, text_c);
        ui.progress([ui.at(b, x, w), y + 23.0, w, 4.0], used as f32, if used > 0.9 { RED } else { accent });
        let s = cx.tf("storage.freeOf", &[("free", &format::gb(l, free / 1024f64.powi(3))), ("total", &format::gb(l, total / 1024f64.powi(3)))]);
        ui.label_ltr(&s, 10.5, 400, ui.at(b, x, w), w, y + 39.0, if cx.rtl { Align::End } else { Align::Start }, faint);
        let eb = [ui.at(b, b[2] - 8.0 - bw, bw), y + 12.0, bw, 28.0];
        let hover = ui.hovered(eb);
        ui.quad(Quad::new(eb[0], eb[1], eb[2], eb[3], if hover { cx.theme.card_hover } else { track }).radius(8.0));
        ui.label(eject, 12.0, 600, eb[0], eb[2], eb[1] + 14.0, Align::Center, text_c);
        if ui.clicked(eb) {
            ui.act(Act::Eject(text(d, "id").to_string()));
        }
        y += 56.0;
    }
    y - y0
}

/// The last eject's answer: « safe to remove » or why not.
fn eject_status(ui: &mut Ui, r: [f32; 4], y: f32) -> f32 {
    let cx = ui.cx;
    let e = cx.data.get("usb:ejected");
    if e.is_null() {
        return 0.0;
    }
    let (msg, c) = match e.get("error").and_then(Value::as_str) {
        None => (cx.t("usb.safe").to_string(), cx.theme.muted),
        Some("Device is currently in use") => (cx.t("usb.inUse").to_string(), RED),
        Some(err) => (err.to_string(), RED),
    };
    ui.label(&msg, 11.5, 500, r[0], r[2], y + 8.0, Align::Start, c);
    18.0
}

impl DockWidget for Tray {
    fn width(&mut self, _cx: &Cx, _m: &mut dyn Measure, _span: Span, size: &Size) -> f32 {
        chevron_width(size)
    }

    fn tile(&mut self, ui: &mut Ui, r: [f32; 4], _span: Span) {
        if ui.card(r, true) {
            ui.toggle_flyout = true;
        }
        // ^ docked at the bottom (the card opens above).
        let muted = ui.t().muted;
        ui.glyph(glyph::UP, 13.0, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0 - 1.0, muted);
    }

    fn flyout_width(&self, cx: &Cx) -> Option<f32> {
        Some(grid_metrics(cx.size).2 + 2.0 * 16.0 + 24.0)
    }

    fn opened(&mut self, _acts: &mut Vec<Act>) {
        self.menu = None;
    }

    fn flyout(&mut self, ui: &mut Ui, r: [f32; 4]) -> f32 {
        let cx = ui.cx;
        let (text_c, muted_c, hover_c) = (cx.theme.text, cx.theme.muted, cx.theme.card_hover);
        let tray = cx.data.get("tray");
        // shortcut: Lucent's own entry is left out (its Open / Quit belong to the Settings window, Step 3b).
        self.quitting.retain(|(_, at)| at.elapsed().as_secs() < 5);
        let quitting = &self.quitting;
        let icons: Vec<&Value> =
            tray.as_array().into_iter().flatten().filter(|i| !flag(i, "isSelf") && !quitting.iter().any(|(q, _)| q == text(i, "id"))).collect();
        let small = cx.size.small;
        let label_h = small + 9.0;
        let mut y = r[1];
        if icons.is_empty() {
            ui.label(cx.t(if tray.is_null() { "tray.loading" } else { "tray.none" }), small, 400, r[0], r[2], y + 10.0, Align::Center, muted_c);
            y += 24.0;
        } else {
            // Reserve room above the grid so the name fits inside the card and the icons stay still on hover.
            y += label_h + 4.0;
        }
        let (cell, gap, grid_w) = grid_metrics(cx.size);
        let gx = r[0] + (r[2] - grid_w) / 2.0;
        let mut tip = None;
        for (i, icon) in icons.iter().enumerate() {
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            // Reading order: the first icon at the reading start.
            let col = if cx.rtl { COLUMNS - 1 - col } else { col };
            let b = [gx + col as f32 * (cell + gap), y + row as f32 * (cell + gap), cell, cell];
            let id = text(icon, "id").to_string();
            let hovered = ui.hovered(b);
            if hovered || self.menu.as_deref() == Some(&id) {
                ui.quad(Quad::new(b[0], b[1], b[2], b[3], hover_c).radius(cx.card_radius));
            }
            let icon_size = cell - 2.0 * ICON_INSET;
            let inner = [b[0] + ICON_INSET, b[1] + ICON_INSET, icon_size, icon_size];
            match icon.get("iconPng").and_then(Value::as_str) {
                Some(png) => ui.app_icon(png, inner),
                None => ui.glyph(glyph::LAYERS, icon_size * 0.68, b[0] + cell / 2.0, b[1] + cell / 2.0, muted_c),
            }
            if hovered {
                tip = Some((b[0] + b[2] / 2.0, text(icon, "name")));
            }
            if ui.clicked(b) {
                self.menu = None;
                ui.act(Act::Tray(id.clone(), Action::Open));
                ui.close_flyout = true;
            } else if ui.clicked_with(b, Button::Right) {
                self.menu = if self.menu.as_deref() == Some(&id) { None } else { Some(id) };
            }
        }
        if !icons.is_empty() {
            y += icons.len().div_ceil(COLUMNS) as f32 * (cell + gap) - gap;
        }
        // The app's own menu (Open · Settings · Quit), under the grid.
        if let Some(id) = self.menu.clone() {
            if let Some(icon) = icons.iter().find(|i| text(i, "id") == id) {
                y += 10.0;
                ui.hairline(r[0], y, r[2]);
                y += 6.0;
                ui.label(text(icon, "name"), cx.size.small, 600, r[0] + 4.0, r[2] - 8.0, y + 10.0, Align::Start, text_c);
                y += 22.0;
                for (action, key, g, danger) in [(Action::Open, "tray.open", glyph::OPEN, false), (Action::Settings, "tray.settings", glyph::SETTINGS, false), (Action::Quit, "tray.quit", glyph::POWER, true)] {
                    let b = [r[0], y, r[2], 30.0];
                    let c = if danger { RED } else { text_c };
                    if ui.row(b) {
                        ui.act(Act::Tray(id.clone(), action));
                        self.menu = None;
                        if action == Action::Quit {
                            // The card stays open: several apps can be quit in a row.
                            self.quitting.push((id.clone(), std::time::Instant::now()));
                        } else {
                            ui.close_flyout = true;
                        }
                    }
                    ui.glyph(g, 13.0, ui.at(b, 10.0, 14.0) + 7.0, y + 15.0, with_alpha(c, 0.8));
                    ui.label(cx.t(key), cx.size.small, 500, ui.at(b, 32.0, b[2] - 40.0), b[2] - 40.0, y + 15.0, Align::Start, c);
                    y += 30.0;
                }
            } else {
                self.menu = None;
            }
        }
        let usb = drives(cx);
        if !usb.is_empty() {
            y += 12.0;
            ui.label(cx.t("widget.usb.name"), 11.0, 600, r[0], r[2], y + 6.0, Align::Start, muted_c);
            y += 16.0;
            y += drive_rows(ui, r, y, &usb);
            y += eject_status(ui, r, y);
        }
        if let Some((cx_icon, name)) = tip.filter(|(_, name)| !name.is_empty()) {
            let w = (ui.measure(name, small, 500) + 16.0).min(r[2]);
            let x = (cx_icon - w / 2.0).clamp(r[0], r[0] + r[2] - w);
            let menu = cx.theme.menu;
            ui.quad(Quad::new(x, r[1], w, label_h, [menu[0], menu[1], menu[2], 0.97]).radius(6.0).border(1.0, cx.theme.border));
            ui.label(name, small, 500, x + 8.0, w - 16.0, r[1] + label_h / 2.0, Align::Center, text_c);
        }
        y - r[1]
    }

    fn needs(&self, open: bool) -> Vec<Need> {
        if open { vec![Need::Tray, Need::Usb] } else { Vec::new() }
    }
}

#[derive(Default)]
struct Usb;

impl DockWidget for Usb {
    fn width(&mut self, _cx: &Cx, _m: &mut dyn Measure, _span: Span, size: &Size) -> f32 {
        chevron_width(size) + 4.0
    }

    fn tile(&mut self, ui: &mut Ui, r: [f32; 4], _span: Span) {
        let cx = ui.cx;
        let count = drives(cx).len();
        if ui.card(r, true) {
            ui.toggle_flyout = true;
        }
        let c = if count > 0 { cx.theme.text } else { cx.theme.muted };
        ui.glyph(glyph::USB, 17.0, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0, c);
        if count > 0 {
            // Count badge at the top end corner.
            let n = count.to_string();
            let w = (ui.measure(&n, 9.5, 700) + 8.0).max(15.0);
            let x = ui.at(r, r[2] - 4.0 - w, w);
            let accent = cx.theme.accent;
            ui.quad(Quad::new(x, r[1] + 4.0, w, 15.0, accent).radius(7.5));
            ui.label_ltr(&n, 9.5, 700, x, w, r[1] + 11.5, Align::Center, [1.0; 4]);
        }
    }

    fn flyout_width(&self, _cx: &Cx) -> Option<f32> {
        Some(300.0)
    }

    fn flyout(&mut self, ui: &mut Ui, r: [f32; 4]) -> f32 {
        let cx = ui.cx;
        let (text_c, muted_c) = (cx.theme.text, cx.theme.muted);
        let mut y = r[1];
        ui.label(cx.t("widget.usb.name"), cx.size.font, 600, r[0], r[2], y + 9.0, Align::Start, text_c);
        y += 26.0;
        let usb = cx.data.get("usb");
        let list = drives(cx);
        if usb.is_null() || list.is_empty() {
            ui.label(cx.t(if usb.is_null() { "common.loading" } else { "usb.none" }), 12.0, 400, r[0], r[2], y + 18.0, Align::Center, muted_c);
            y += 40.0;
        } else {
            y += drive_rows(ui, r, y, &list);
        }
        y += eject_status(ui, r, y);
        y - r[1]
    }

    fn needs(&self, _open: bool) -> Vec<Need> {
        vec![Need::Usb]
    }
}
