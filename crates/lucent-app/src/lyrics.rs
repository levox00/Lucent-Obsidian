//! The current synchronized lyric, drawn next to the dock in its own non-interactive area.

use std::f32::consts::TAU;

use lucent_core::providers::lyrics;
use lucent_core::storage::settings::Settings;
use lucent_core::win32::dock::DockEdge;
use lucent_render::text::HorizontalFade;
use lucent_render::{BassLight, GlassDraw, LyricGlass};

use crate::dock::Measure;
use crate::smoothstep;
use crate::ui::paint::{Align, Painter};
use crate::ui::theme::{Theme, ink_on, with_alpha};
use crate::widgets::act::{Act, lyrics_key};
use crate::widgets::data::{Data, num, text};
use crate::widgets::media::live_position;
use crate::widgets::{Backdrop, BackdropStyle};

const HEIGHT: f32 = 56.0;
const GAP: f32 = 14.0;
const MARGIN: f32 = 16.0;
const PADDING: f32 = 12.0;
const FONT: f32 = 16.0;
const WEIGHT: u16 = 600;
const LINE_HEIGHT: f32 = 19.0;
const TRANSITION: f32 = 0.32;
const RISE_MS: i64 = 640;
const MIN_RISE_MS: i64 = 460;
// Don't close if there is not enough time to finish both movements.
const SHORT_GAP_MS: i64 = RISE_MS + MIN_RISE_MS;
const PAUSE_DELAY_MS: i64 = 500;

/// A separate opacity for playback. Pausing leaves the current line in place before fading it.
#[derive(Clone, Copy, Default)]
pub enum PauseFade {
    #[default]
    Playing,
    Paused { since: i64, from: f32 },
    Resuming { since: i64, from: f32 },
}

impl PauseFade {
    /// Opacity and seconds until the next sample. A brief pause can end before any fade starts.
    pub fn sample(&mut self, paused: bool, now: i64, reduced_motion: bool) -> (f32, Option<f32>) {
        if paused != matches!(self, Self::Paused { .. }) {
            let (from, _) = self.value(now, reduced_motion);
            *self = if paused { Self::Paused { since: now, from } } else { Self::Resuming { since: now, from } };
        }
        self.value(now, reduced_motion)
    }

    fn value(self, now: i64, reduced_motion: bool) -> (f32, Option<f32>) {
        let (from, to, elapsed) = match self {
            Self::Playing => return (1.0, None),
            Self::Paused { since, from } => {
                let elapsed = now.saturating_sub(since).max(0);
                if elapsed < PAUSE_DELAY_MS {
                    return (from, (from > 0.0).then_some((PAUSE_DELAY_MS - elapsed) as f32 / 1000.0));
                }
                (from, 0.0, elapsed - PAUSE_DELAY_MS)
            }
            Self::Resuming { since, from } => (from, 1.0, now.saturating_sub(since).max(0)),
        };
        let progress = if reduced_motion { 1.0 } else { smoothstep(0.0, TRANSITION, elapsed as f32 / 1000.0) };
        let opacity = from + (to - from) * progress;
        (opacity, (progress < 1.0 && from != to).then_some(1.0 / 60.0))
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    size: [f32; 2],
    opacity: f32,
}

#[derive(Clone, Copy)]
pub struct Caption {
    pub backdrop: Backdrop,
    /// 0 starts under the dock rim, 1 has reached its resting position.
    pub rise: f32,
    /// Bounds of both endpoints, so the glass capture stays put during the animation.
    pub capture: [f32; 4],
    pub moving: bool,
}

/// Trigger one outward sweep on a rising peak, with a short refractory period.
/// A sustained loud note should not continuously restart the animation.
#[derive(Default)]
pub(crate) struct Pulse {
    light: BassLight,
    gap_light: BassLight,
    edge_light: f32,
    reached_corner: bool,
    previous: f32,
}

impl Pulse {
    pub fn step(&mut self, kick: f32, dt: f32) {
        // The wave crossing the gap can finish even if the next beat has already started.
        self.edge_light *= (-dt / 0.23).exp();
        if self.gap_light.strength > 0.0 {
            // Integrate only the fraction that reached the rim this frame. Keep
            // the residue across beats without letting repeated hits overexpose it.
            let landed = |t| smoothstep(0.56, 0.84, t);
            let before = landed(self.gap_light.progress);
            self.gap_light.progress += dt / 0.32;
            let arrival = landed(self.gap_light.progress) - before;
            let energy = self.gap_light.strength.powf(1.35);
            self.edge_light += arrival * energy * (1.0 - 0.6 * self.edge_light);
            self.edge_light = self.edge_light.min(1.0);
            if self.gap_light.progress >= 1.0 {
                self.gap_light = BassLight::default();
            }
        }
        if self.edge_light < 0.003 {
            self.edge_light = 0.0;
        }
        let age = self.light.progress + dt / 0.46;
        if kick >= 0.033 && self.previous < 0.033 && (self.light.strength == 0.0 || age > 0.58) {
            self.reached_corner = false;
            self.light = BassLight { progress: 0.0, strength: (kick * 6.0).clamp(0.28, 1.0) };
        } else if age >= 1.0 {
            self.light = BassLight::default();
        } else if self.light.strength > 0.0 {
            self.light.progress = age;
            if age < 0.12 {
                self.light.strength = self.light.strength.max((kick * 6.0).min(1.0));
            }
        }
        self.previous = kick;
    }

    pub fn active(&self) -> bool {
        self.light.strength > 0.0 || self.gap_light.strength > 0.0 || self.edge_light > 0.0
    }

    fn gap_light(&mut self, half: [f32; 2], radius: f32) -> BassLight {
        if self.light.strength > 0.0 && !self.reached_corner {
            // Same path and easing as the caption rim in glass.wgsl. Trigger when the
            // leading part of the highlight reaches the start of the rounded ends.
            let r = radius.min(half[0]).min(half[1]).max(0.01);
            let arm = half[0] - r;
            let head = (arm + 1.65 * r) * (1.0 - (1.0 - self.light.progress).powi(2));
            let spread = (half[0] * 0.31).clamp(12.0, 42.0);
            if self.light.progress >= 0.28 && head + 0.5 * spread >= arm {
                self.reached_corner = true;
                self.gap_light = BassLight { progress: 0.0, strength: self.light.strength };
            }
        }
        self.gap_light
    }
}

/// Keep text geometry independent of the pulse, even on the shared glass pass.
pub(crate) fn apply_glass(settings: &Settings, pill: [f32; 4], painted: Caption, pulse: &mut Pulse, dock: &mut GlassDraw, popup: &mut Option<GlassDraw>) {
    let Some(surface) = popup.as_mut() else { return };
    let caption = painted.backdrop;
    // Without a permanent bridge the temporary neck narrows and breaks just as the
    // lifted caption settles. Clear mode has no dock body to merge into.
    let join = if settings.clear_mode {
        0.0
    } else if settings.lyrics_bridge() {
        1.0
    } else {
        1.0 - smoothstep(0.46, 0.98, painted.rise)
    };
    if join == 0.0 && !settings.lyrics_bass() {
        return;
    }
    let light = if settings.lyrics_bass() { pulse.light } else { BassLight::default() };
    let [x, y, w, h] = caption.rect;
    let half = [w * 0.5, h * 0.5];
    let center = [x + half[0] - pill[0] - pill[2] * 0.5, y + half[1] - pill[1] - pill[3] * 0.5];
    dock.hover.lyrics = LyricGlass::Dock { center, half, alpha: caption.alpha, join, side: settings.side() };
    if settings.lyrics_bass() && !settings.clear_mode && caption.alpha > 0.0 {
        dock.hover.gap_light = pulse.gap_light(half, dock.look.radius);
        dock.hover.edge_light = pulse.edge_light;
    }
    if join > 0.0 {
        crate::extend_glass(dock, pill, center, half);
        dock.hover.bass_light = light;
        *popup = None;
    } else {
        surface.hover.bass_light = light;
        if dock.hover.gap_light.strength > 0.0 || dock.hover.edge_light > 0.0 {
            // With no bridge or sound visualizer, the normal pad may end before
            // the caption. Include its facing edge without resizing the dock.
            let axis = usize::from(!settings.side());
            let mut near = center;
            near[axis] -= center[axis].signum() * half[axis];
            crate::extend_glass(dock, pill, near, [0.0; 2]);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct InlineLine<'a> {
    pub text: &'a str,
    pub fill: f32,
    pub progress: f32,
    pub opacity: f32,
}

/// The player chooses when to start. Once moving, the glass has its own clock
/// so a corrected media timestamp or a late lyric cannot skip part of the lift.
struct Rise {
    started: i64,
    duration: i64,
    progress: f32,
}

impl Rise {
    fn new(now: i64, available: i64) -> Self {
        Self { started: now, duration: available.clamp(MIN_RISE_MS, RISE_MS), progress: 0.0 }
    }

    fn from_progress(now: i64, progress: f32) -> Self {
        let started = now - (progress * RISE_MS as f32).round() as i64;
        Self { started, duration: RISE_MS, progress }
    }

    fn sample(&mut self, now: i64) -> f32 {
        let elapsed = now.saturating_sub(self.started);
        self.progress = (elapsed as f32 / self.duration as f32).clamp(self.progress, 1.0);
        self.progress
    }
}

#[derive(Default)]
pub struct Lyrics {
    track: String,
    lines: Option<Vec<lyrics::Line>>,
    // Only the outside glass anticipates a lyric. The active line and karaoke clock stay exact.
    preparing: Option<usize>,
    rise: Option<Rise>,
    // Retain the last painted surface across media resets while it returns to the dock.
    retreat: Option<Rise>,
    painted_line: String,
    current: Option<String>,
    previous: Option<String>,
    transition: f32,
    keep_gap: bool,
    from: Option<Geometry>,
    painted: Option<Geometry>,
    pause: PauseFade,
    playback_opacity: Option<f32>,
}

impl Lyrics {
    pub(crate) fn inline_line(&self, data: &Data, now: i64) -> Option<InlineLine<'_>> {
        let lines = self.lines.as_deref().filter(|lines| !lines.is_empty())?;
        let opacity = self.playback_opacity.unwrap_or(1.0);
        if opacity <= 0.0 {
            return None;
        }
        let pos = live_position(data.get("media:state"), now);
        let Some(i) = lyrics::current(lines, pos).filter(|&i| !lines[i].1.is_empty()) else {
            return Some(InlineLine { text: "♪", fill: 1.0, progress: 1.0, opacity });
        };
        Some(InlineLine { text: &lines[i].1, fill: lyrics::sung(lines, i, pos), progress: lyrics::progress(lines, i, pos), opacity })
    }

    /// Fetch once per track and request the next lyric's timestamp even when the rest of the dock is idle.
    pub fn step(&mut self, data: &Data, now: i64, dt: f32, outside: bool, acts: &mut Vec<Act>) -> Option<f32> {
        // The media state can disappear before the last painted caption does.
        let painted = self.painted;
        let line = std::mem::take(&mut self.painted_line);
        let mut retreat = self.retreat.take();
        let openness = self.rise.as_ref().map_or(1.0, |r| r.progress);
        let wake = self.step_track(data, now, dt, outside, acts);
        if !outside || crate::motion::reduced() {
            return wake;
        }
        self.painted_line = line;
        let paused_since = match self.pause {
            PauseFade::Paused { since, .. } if now >= since + PAUSE_DELAY_MS => Some(since + PAUSE_DELAY_MS),
            _ => None,
        };
        let open = self.current.is_some() || self.preparing.is_some() || self.keep_gap;
        if open && paused_since.is_none() {
            if let Some(mut exit) = retreat {
                // Reversing a partial exit retraces just the distance already covered.
                let amount = exit.sample(now);
                if amount < 1.0 || self.rise.is_none() {
                    self.rise = Some(Rise::from_progress(now, 1.0 - amount));
                }
            }
            self.playback_opacity = Some(1.0);
            return wake;
        }

        self.rise = None;
        if let Some(shape) = painted {
            let exit = retreat.get_or_insert_with(|| Rise::from_progress(paused_since.unwrap_or(now), 1.0 - openness));
            if exit.sample(now) < 1.0 {
                self.retreat = retreat;
                self.painted = Some(shape);
                self.playback_opacity = Some(1.0);
                return wake;
            }
        }
        self.painted = None;
        self.painted_line.clear();
        self.playback_opacity = Some(0.0);
        wake
    }

    fn step_track(&mut self, data: &Data, now: i64, dt: f32, outside: bool, acts: &mut Vec<Act>) -> Option<f32> {
        let media = data.get("media:state");
        let artist = text(media, "artist");
        let title = text(media, "title");
        let status = text(media, "status");
        if title.is_empty() || !matches!(status, "Playing" | "Paused") {
            *self = Self::default();
            return None;
        }
        let key = lyrics_key(artist, title);
        let lyrics = data.get("lyrics");
        if key != self.track {
            *self = Self {
                track: key,
                ..Self::default()
            };
            if text(lyrics, "key") != self.track {
                let duration_ms = num(media, "durationMs").unwrap_or(0.0).round() as i64;
                acts.push(Act::Lyrics(artist.into(), title.into(), text(media, "album").into(), duration_ms, text(media, "sourceApp").into()));
            }
        }
        if self.lines.is_none() && text(lyrics, "key") == self.track {
            self.lines = lyrics.get("lines").and_then(|v| serde_json::from_value(v.clone()).ok());
        }
        let lines = self.lines.as_deref()?;
        let position = live_position(media, now);
        let index = lyrics::current(lines, position);
        let line = index.map(|i| lines[i].1.as_str()).filter(|line| !line.trim().is_empty());
        let after = index.map_or(0, |i| i + 1);
        let mut next = lines.get(after).map(|line| line.0);
        let keep_gap = line.is_none() && index.is_some_and(|i| short_gap(lines, i));
        let reduced_motion = crate::motion::reduced();
        let playing = status == "Playing";
        let prior = self.preparing.take();
        let prepared = prior.is_some() && prior == index;
        if outside && playing && !reduced_motion && line.is_none() && !keep_gap {
            // Several empty timestamps may describe the same instrumental break.
            // Wake early enough for the complete lift before the first sung word.
            if let Some((i, (at, _))) = lines.iter().enumerate().skip(after).find(|(_, l)| !l.1.trim().is_empty()) {
                let lead = index.and_then(|j| lines[..j].iter().rposition(|l| !l.1.trim().is_empty()))
                    .map_or(RISE_MS, |last| (at - lines[last + 1].0 - RISE_MS).clamp(1, RISE_MS));
                let remaining = at.saturating_sub(position);
                if remaining <= lead {
                    self.preparing = Some(i);
                    if prior != Some(i) {
                        self.rise = Some(Rise::new(now, remaining));
                    }
                    next = Some(*at);
                } else {
                    next = Some(at - lead);
                }
            }
        }
        let changed = self.current.as_deref() != line || self.keep_gap != keep_gap;
        if changed {
            self.change_line(line.map(str::to_owned), keep_gap);
        }
        let resume = playing && matches!(self.pause, PauseFade::Paused { .. }) && self.playback_opacity == Some(0.0);
        let (opacity, pause_wake) = self.pause.sample(!playing, now, reduced_motion);
        self.playback_opacity = Some(opacity);
        if !outside || reduced_motion || (self.preparing.is_none() && self.current.is_none() && !keep_gap) {
            self.rise = None;
        } else if playing && self.current.is_some() && !prepared && (resume || (changed && self.from.is_none())) {
            // No pre-roll was possible. Always start at the rim, including after a seek.
            self.rise = Some(Rise::new(now, if resume { RISE_MS } else { MIN_RISE_MS }));
        }
        if self.rise.as_mut().is_some_and(|rise| rise.sample(now) >= 1.0) {
            self.rise = None;
        }
        if reduced_motion || prepared || (changed && self.from.is_none() && self.rise.is_some()) {
            self.transition = 1.0;
        } else {
            self.transition = (self.transition + dt / TRANSITION).min(1.0);
        }
        if self.transition >= 1.0 {
            self.previous = None;
        }
        if !playing {
            return pause_wake;
        }
        next.map(|at| (at - position).max(16) as f32 / 1000.0).into_iter().chain(pause_wake).reduce(f32::min)
    }

    fn change_line(&mut self, line: Option<String>, keep_gap: bool) {
        self.previous = std::mem::replace(&mut self.current, line);
        self.from = self.painted;
        self.keep_gap = keep_gap;
        self.transition = 0.0;
    }

    pub fn paint(&mut self, p: &mut Painter, m: &mut dyn Measure, theme: &Theme, area: [f32; 4], outline: Option<f32>, edge: DockEdge) -> Option<Caption> {
        let playback_opacity = self.playback_opacity.unwrap_or(1.0);
        if playback_opacity <= 0.0 {
            return None;
        }
        let [x, y, w, h] = area;
        let max_text = w - 2.0 * PADDING;
        let upcoming = self.preparing.and_then(|i| self.lines.as_ref()?.get(i)).map(|l| l.1.as_str());
        let returning = self.retreat.is_some();
        let visible = returning || upcoming.is_some() || self.current.is_some() || self.keep_gap;
        let t = self.transition;
        let flowing = returning || self.rise.is_some() || upcoming.is_some() || (self.from.is_none() && self.current.is_some());
        let rise = match &self.retreat {
            Some(exit) => 1.0 - exit.progress,
            None => self.rise.as_ref().map_or(1.0, |r| r.progress),
        };
        if !visible && t >= 1.0 {
            self.painted = None;
            return None;
        }
        let mut layout = |lyric| {
            let mut measure = |line: &str| p.measure(m, line, FONT, WEIGHT, false);
            let rows = wrap_lyric(lyric, max_text, &mut measure);
            let widths = rows.map(|row| measure(row).min(max_text));
            (rows, widths)
        };
        let current = if returning {
            (!self.painted_line.is_empty()).then(|| layout(self.painted_line.as_str()))
        } else {
            let line = upcoming.or(self.current.as_deref());
            if self.painted_line != line.unwrap_or_default() {
                line.unwrap_or_default().clone_into(&mut self.painted_line);
            }
            line.map(&mut layout)
        };
        let previous = self.previous.as_deref().filter(|_| !flowing).map(layout);
        let target = if returning {
            self.painted?.size
        } else {
            current.map(|(rows, widths)| {
                let height = if rows[1].is_empty() {
                    LINE_HEIGHT + 13.0
                } else {
                    2.0 * LINE_HEIGHT + 10.0
                };
                [widths[0].max(widths[1]) + 2.0 * PADDING, height]
            })
            .or(self.from.map(|geometry| geometry.size))?
        };
        let from = self.from.filter(|_| !flowing).unwrap_or(Geometry {
            size: target,
            opacity: 0.0,
        });
        let ease = smoothstep(0.0, 1.0, t);
        let limits = [w, h];
        let size = std::array::from_fn(|i| (from.size[i] + (target[i] - from.size[i]) * ease).min(limits[i]));
        let target_opacity = if visible { 1.0 } else { 0.0 };
        let opacity = if flowing { 1.0 } else { from.opacity + (target_opacity - from.opacity) * ease };
        self.painted = Some(Geometry { size, opacity });
        // A side dock's available caption area can be very wide. Keep the new surfaces
        // next to the dock as the line changes, including during a resize.
        let rect_at = |[width, height]: [f32; 2]| {
            let (width, height) = (width.min(w), height.min(h));
            let left = match edge {
                DockEdge::Left => x,
                DockEdge::Right => x + w - width,
                _ => x + w / 2.0 - width / 2.0,
            };
            [left, y + h / 2.0 - height / 2.0, width, height]
        };
        let resting = rect_at(size);
        let rect = rise_rect(resting, edge, rise);
        let area = [rect[0] + (rect[2] - w) * 0.5, rect[1] + (rect[3] - h) * 0.5, w, h];
        let capture = if flowing {
            resting
        } else if t < 1.0 {
            rect_at(std::array::from_fn(|i| from.size[i].max(target[i])))
        } else {
            rect
        };
        let grows = target[0] > from.size[0] || (target[0] == from.size[0] && target[1] > from.size[1]);
        p.clipped(rect, |p| {
            let outgoing = smoothstep(0.0, 0.74, t);
            if let Some((rows, widths)) = previous {
                let mask = if grows { outgoing } else { 1.0 - outgoing };
                paint_lines(
                    p,
                    m,
                    theme,
                    rows,
                    widths,
                    area,
                    mask,
                    grows,
                    (1.0 - outgoing) * from.opacity * playback_opacity,
                    outline,
                );
            }
            if let Some((rows, widths)) = current {
                let start_width = from.size[0].min(w);
                let width_change = target[0].min(w) - start_width;
                let (reveal, alpha) = if flowing {
                    // The same mask hides the words before the returning glass becomes too narrow.
                    let alpha = smoothstep(0.69, 0.99, rise);
                    (smoothstep(0.52, 0.94, rise), alpha)
                } else if width_change == 0.0 {
                    (smoothstep(0.16, 1.0, t), smoothstep(0.12, 0.68, t))
                } else {
                    // Track the painted width, including any clipping at the dock's current edge.
                    let progress = ((size[0] - start_width) / width_change).clamp(0.0, 1.0);
                    (progress, progress)
                };
                let shrinks = width_change < 0.0;
                let mask = if shrinks { 1.0 - reveal } else { reveal };
                paint_lines(p, m, theme, rows, widths, area, mask, shrinks, alpha * playback_opacity, outline);
            }
        });
        Some(Caption {
            backdrop: Backdrop {
                rect,
                alpha: opacity * playback_opacity,
                style: BackdropStyle::Dock,
            },
            rise,
            capture,
            moving: t < 1.0 || self.rise.is_some() || returning,
        })
    }
}

/// Grow a small bead from just inside the dock. The far edge rises before the
/// capsule spreads to its full width, so it leaves the dock as one continuous shape.
fn rise_rect(resting: [f32; 4], edge: DockEdge, rise: f32) -> [f32; 4] {
    if rise >= 1.0 {
        return resting;
    }
    let [x, y, w, h] = resting;
    // Start lifting and widening together, then coast into the resting shape.
    let lift = smoothstep(0.0, 1.0, rise);
    let spread = smoothstep(0.035, 0.975, rise);
    let seed = w.min(if edge.vertical() { 18.0 } else { 34.0 });
    let width = seed + (w - seed) * spread;
    let height = 10.0 + (h - 10.0) * smoothstep(0.0, 0.86, rise);
    let mut rect = [x + (w - width) / 2.0, y + (h - height) / 2.0, width, height];
    let axis = usize::from(!edge.vertical());
    let sign = if matches!(edge, DockEdge::Bottom | DockEdge::Right) { -1.0 } else { 1.0 };
    let gap = if edge.vertical() { GAP } else { GAP + (HEIGHT - h) * 0.5 };
    // Place the growing shape by its near edge, including on the left and right.
    let inside = if edge.vertical() { 20.0 } else { 12.0 };
    let rim = resting[axis] + if sign < 0.0 { resting[axis + 2] + gap } else { -gap };
    let offset = -inside + (inside + gap) * lift;
    rect[axis] = rim + sign * offset - if sign < 0.0 { rect[axis + 2] } else { 0.0 };
    rect
}

/// A timing gap between lyrics can contain several empty timestamps. Keep the capsule through short gaps.
fn short_gap(lines: &[lyrics::Line], i: usize) -> bool {
    let Some(previous) = lines[..i].iter().rposition(|line| !line.1.trim().is_empty()) else {
        return false;
    };
    lines[i + 1..]
        .iter()
        .find(|line| !line.1.trim().is_empty())
        .is_some_and(|line| line.0.saturating_sub(lines[previous + 1].0) <= SHORT_GAP_MS)
}

#[allow(clippy::too_many_arguments)]
fn paint_lines(
    p: &mut Painter,
    m: &mut dyn Measure,
    theme: &Theme,
    rows: [&str; 2],
    widths: [f32; 2],
    area: [f32; 4],
    mask: f32,
    outside: bool,
    alpha: f32,
    outline: Option<f32>,
) {
    if alpha <= 0.0 {
        return;
    }
    let [x, y, w, h] = area;
    let first_y = y + h / 2.0 - if rows[1].is_empty() { 0.0 } else { LINE_HEIGHT / 2.0 };
    for (i, line) in rows.into_iter().enumerate() {
        let first = p.texts.len();
        p.label(
            m,
            line,
            FONT,
            WEIGHT,
            x + PADDING,
            w - 2.0 * PADDING,
            first_y + i as f32 * LINE_HEIGHT,
            Align::Center,
            with_alpha(theme.text, alpha),
        );
        let Some(text) = p.texts.get_mut(first) else { continue };
        if (!outside && mask < 1.0) || (outside && mask > 0.0) {
            let half = (widths[i] / 2.0 + 5.0) * p.s;
            let feather = (8.0 * p.s).min(half * 0.4);
            let edge = (half + 2.0 * feather) * mask - feather;
            text.horizontal_fade = Some(HorizontalFade {
                center: (x + w / 2.0) * p.s,
                inner: edge - feather,
                outer: edge + feather,
                outside,
            });
        }
        if let Some(thickness) = outline {
            // Keep the theme's text legible over glass, album art and transparent backgrounds.
            let text = p.texts.pop().expect("painted lyric line");
            let color = with_alpha(ink_on(theme.text), alpha * 0.8);
            let radius = thickness * p.s;
            for i in 0..12 {
                let (dy, dx) = (i as f32 * TAU / 12.0).sin_cos();
                p.texts.push(lucent_render::TextDraw {
                    x: text.x + dx * radius,
                    y: text.y + dy * radius,
                    color,
                    ..text.clone()
                });
            }
            p.texts.push(text);
        }
    }
}

/// Limit the lyric width to the dock's length and the available room.
pub fn area(pill: [f32; 4], screen: (f32, f32), edge: DockEdge) -> Option<[f32; 4]> {
    let [x, y, w, h] = pill;
    let (screen_w, screen_h) = screen;
    let (left, top, width) = if edge.vertical() {
        let left = if edge == DockEdge::Left { x + w + GAP } else { MARGIN };
        let right = if edge == DockEdge::Right { x - GAP } else { screen_w - MARGIN };
        let width = h.min(right - left);
        let x = if edge == DockEdge::Right { right - width } else { left };
        (x, (y + (h - HEIGHT) / 2.0).clamp(0.0, (screen_h - HEIGHT).max(0.0)), width)
    } else {
        let left = x.max(0.0);
        let width = (x + w).min(screen_w) - left;
        let top = if edge == DockEdge::Top { y + h + GAP } else { y - GAP - HEIGHT };
        (left, top, width)
    };
    (width > 2.0 * PADDING && top >= 0.0 && top + HEIGHT <= screen_h).then_some([left, top, width, HEIGHT])
}

/// Prefer a word boundary. Scripts without spaces split at a character boundary.
fn wrap_lyric<'a>(line: &'a str, width: f32, mut measure: impl FnMut(&str) -> f32) -> [&'a str; 2] {
    let line = line.trim();
    if measure(line) <= width {
        return [line, ""];
    }
    let split = line
        .char_indices()
        .skip(1)
        .filter_map(|(i, c)| c.is_whitespace().then_some(i))
        .take_while(|&i| measure(&line[..i]) <= width)
        .last()
        .or_else(|| {
            line.char_indices()
                .skip(1)
                .map(|(i, _)| i)
                .take_while(|&i| measure(&line[..i]) <= width)
                .last()
        })
        .unwrap_or(line.len());
    [line[..split].trim_end(), line[split..].trim_start()]
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Measure for Fixed {
        fn measure(&mut self, text: &str, _: lucent_render::TextStyle) -> [f32; 2] {
            [text.chars().count() as f32 * 8.0, 20.0]
        }

        fn has_icons(&self) -> bool {
            false
        }
    }

    fn glass(pill: [f32; 4]) -> GlassDraw {
        let [x, y, w, h] = pill;
        GlassDraw {
            look: lucent_render::Look {
                frost: lucent_render::frost_preset("liquid-glass", 0.5),
                radius: 24.0, pad: 20.0, dpr: 1.5, lum: 0.5, body: [0.0; 3], bulge: 1.0, edge_dir: 1.0,
                ambient: [[1.0; 3]; 3], ambient_mix: 0.0, tint_fill: 0.0, opacity: 1.0, hollow: false,
                blob: [0.0; 4], blob_ext: 0.0, reach: [0.0; 2],
            },
            hover: Default::default(),
            viewport: [x - 20.0, y - 20.0, w + 40.0, h + 40.0].map(|v| v * 1.5),
            inner: pill.map(|v| v * 1.5),
        }
    }

    #[test]
    fn light_follows_the_caption_pass_with_or_without_the_bridge() {
        let pill = [100.0, 200.0, 600.0, 48.0];
        let caption = Backdrop { rect: [300.0, 142.0, 200.0, 32.0], alpha: 0.7, style: BackdropStyle::Dock };
        let highlight = BassLight { progress: 0.65, strength: 0.9 };
        for bridge in [false, true] {
            for light in [false, true] {
                for clear_mode in [false, true] {
                    let mut settings = Settings { sound_wave: false, clear_mode, ..Settings::default() };
                    settings.set_lyrics_effects(bridge, light);
                    let mut dock = glass(pill);
                    let mut popup = Some(glass(caption.rect));
                    let mut pulse = Pulse { light: highlight, ..Default::default() };
                    let painted = Caption { backdrop: caption, rise: 1.0, capture: caption.rect, moving: false };
                    apply_glass(&settings, pill, painted, &mut pulse, &mut dock, &mut popup);
                    let joined = bridge && !clear_mode;
                    assert_eq!(popup.is_none(), joined);
                    assert_eq!(dock.hover.bass_light, if joined && light { highlight } else { BassLight::default() });
                    assert_eq!(dock.hover.gap_light.strength, if light && !clear_mode { highlight.strength } else { 0.0 });
                    if let Some(surface) = popup {
                        assert_eq!(surface.hover.gap_light, BassLight::default());
                        assert_eq!(surface.hover.bass_light, if light { highlight } else { BassLight::default() });
                        assert_eq!(surface.viewport, glass(caption.rect).viewport);
                        assert_eq!(surface.hover.wave, 0.0);
                        if light && !clear_mode {
                            assert!(dock.viewport[1] <= (caption.rect[1] + caption.rect[3]) * dock.look.dpr);
                            let full_height = dock.viewport[3] / dock.look.dpr;
                            assert_eq!(full_height - 2.0 * (dock.look.pad + dock.look.reach[1]), pill[3]);
                        } else {
                            assert_eq!(dock.viewport, glass(pill).viewport);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn bass_light_requires_a_fresh_peak_and_fades_without_retriggering() {
        let mut pulse = Pulse::default();
        pulse.step(0.01, 0.02);
        assert_eq!(pulse.light, BassLight::default());
        pulse.step(0.15, 0.02);
        assert!(pulse.light.strength > 0.8);
        for _ in 0..10 { pulse.step(0.15, 0.02); }
        assert!((0.4..0.5).contains(&pulse.light.progress));
        for _ in 0..20 { pulse.step(0.15, 0.02); }
        assert_eq!(pulse.light, BassLight::default());
        pulse.step(0.0, 0.02);
        pulse.step(0.09, 0.02);
        assert!(pulse.light.strength > 0.0);
    }

    #[test]
    fn gap_light_starts_at_the_corners_then_finishes_independently() {
        let half = [120.0, 18.0];
        let mut pulse = Pulse::default();
        pulse.step(0.15, 0.01);
        for _ in 0..15 {
            pulse.step(0.0, 0.01);
            assert_eq!(pulse.gap_light(half, 24.0), BassLight::default());
        }
        for _ in 0..8 {
            pulse.step(0.0, 0.01);
            pulse.gap_light(half, 24.0);
        }
        assert!(pulse.gap_light.strength > 0.8 && pulse.gap_light.progress > 0.0);
        for _ in 0..6 { pulse.step(0.0, 0.01); }
        let previous = pulse.gap_light;
        pulse.step(0.09, 0.01);
        assert_eq!(pulse.light.progress, 0.0);
        assert!(pulse.gap_light.progress > previous.progress);
        for _ in 0..48 { pulse.step(0.0, 0.01); }
        assert!(pulse.active() && pulse.edge_light > 0.0);
        for _ in 0..140 { pulse.step(0.0, 0.01); }
        assert!(!pulse.active());
    }

    #[test]
    fn edge_light_accumulates_only_on_arrival_and_decays_across_beats() {
        let deposit = |strength: f32, dt: f32| {
            let mut pulse = Pulse { gap_light: BassLight { progress: 0.0, strength }, ..Default::default() };
            for _ in 0..(0.16 / dt).round() as usize { pulse.step(0.0, dt); }
            assert_eq!(pulse.edge_light, 0.0);
            for _ in 0..(0.12 / dt).round() as usize { pulse.step(0.0, dt); }
            pulse.edge_light
        };
        let strong = deposit(1.0, 0.01);
        assert!(strong > 0.55 && strong < 1.0);
        assert!(deposit(0.35, 0.01) < strong * 0.4);
        assert!((strong - deposit(1.0, 0.005)).abs() < 0.035);
        let mut pulse = Pulse::default();
        for _ in 0..5 {
            pulse.gap_light = BassLight { progress: 0.0, strength: 1.0 };
            for _ in 0..28 { pulse.step(0.0, 0.01); }
        }
        assert!(pulse.edge_light > strong && pulse.edge_light <= 1.0);
        for _ in 0..30 { pulse.step(0.0, 0.01); }
        assert!(pulse.edge_light > 0.0 && pulse.edge_light < strong);
    }

    #[test]
    fn the_bridge_joins_the_near_edge_and_preserves_the_pill_at_fractional_scale() {
        let screen = (960.0, 800.0);
        let theme = crate::ui::theme::theme("liquid-glass", "");
        for (edge, pill) in [
            (DockEdge::Bottom, [140.0, 720.0, 680.0, 48.0]),
            (DockEdge::Top, [140.0, 32.0, 680.0, 48.0]),
            (DockEdge::Left, [32.0, 100.0, 48.0, 600.0]),
            (DockEdge::Right, [880.0, 100.0, 48.0, 600.0]),
        ] {
            let settings = Settings { position: edge.as_str().into(), lyrics_style: "bridge".into(), clear_mode: false, ..Default::default() };
            let mut lyrics = Lyrics::default();
            lyrics.change_line(Some("On the rim".into()), false);
            lyrics.transition = 1.0;
            let mut painter = Painter::new(1.0, screen);
            let caption = lyrics.paint(&mut painter, &mut Fixed, &theme, area(pill, screen, edge).unwrap(), None, edge).unwrap().backdrop;
            let [x, y, w, h] = caption.rect;
            assert_eq!(painter.texts[0].x, x + PADDING);
            let gap = match edge {
                DockEdge::Bottom => pill[1] - y - h,
                DockEdge::Top => y - pill[1] - pill[3],
                DockEdge::Left => x - pill[0] - pill[2],
                DockEdge::Right => pill[0] - x - w,
            };
            assert_eq!(gap, if edge.vertical() { GAP } else { GAP + (HEIGHT - h) / 2.0 });
            let mut dock = glass(pill);
            let mut popup = Some(glass(caption.rect));
            let painted = Caption { backdrop: caption, rise: 1.0, capture: caption.rect, moving: false };
            apply_glass(&settings, pill, painted, &mut Pulse::default(), &mut dock, &mut popup);
            assert!(popup.is_none());
            assert!(matches!(dock.hover.lyrics, LyricGlass::Dock { join, side, .. } if join == 1.0 && side == edge.vertical()));
            for axis in 0..2 {
                let center = dock.viewport[axis] + dock.viewport[axis + 2] * 0.5;
                let extent = dock.viewport[axis + 2] / dock.look.dpr - 2.0 * (dock.look.pad + dock.look.reach[axis]);
                assert_eq!(center, (pill[axis] + pill[axis + 2] * 0.5) * dock.look.dpr);
                assert_eq!(extent, pill[axis + 2]);
                assert!(dock.viewport[axis] <= caption.rect[axis] * dock.look.dpr);
                assert!(dock.viewport[axis] + dock.viewport[axis + 2] >= (caption.rect[axis] + caption.rect[axis + 2]) * dock.look.dpr);
            }
        }
    }

    #[test]
    fn pause_holds_the_caption_for_half_a_second_then_fades_text_and_backdrop() {
        let theme = crate::ui::theme::theme("liquid-glass", "");
        let area = [0.0, 0.0, 180.0, HEIGHT];
        let mut lyrics = Lyrics::default();
        lyrics.change_line(Some("A lyric".into()), false);
        lyrics.transition = 1.0;
        let mut pause = PauseFade::default();
        assert_eq!(pause.sample(true, 1_000, false), (1.0, Some(0.5)));
        assert_eq!(pause.sample(true, 1_499, false), (1.0, Some(0.001)));
        assert_eq!(pause.sample(true, 1_500, false).0, 1.0);

        let (half, wake) = pause.sample(true, 1_660, false);
        assert!(wake.is_some());
        lyrics.playback_opacity = Some(half);
        let mut painter = Painter::new(1.0, (180.0, HEIGHT));
        let caption = lyrics.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).unwrap();
        assert_eq!(caption.backdrop.alpha, 0.5);
        assert!(painter.texts.iter().any(|text| text.color[3] == theme.text[3] * 0.5));

        let (hidden, wake) = pause.sample(true, 1_820, false);
        assert_eq!((hidden, wake), (0.0, None));
        lyrics.playback_opacity = Some(hidden);
        let mut painter = Painter::new(1.0, (180.0, HEIGHT));
        assert!(lyrics.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).is_none());
        assert!(painter.texts.is_empty());
    }

    #[test]
    fn resuming_preserves_opacity_and_respects_reduced_motion() {
        let mut pause = PauseFade::default();
        pause.sample(true, 1_000, false);
        assert_eq!(pause.sample(false, 1_499, false), (1.0, None));

        pause.sample(true, 2_000, false);
        let halfway = pause.sample(true, 2_660, false).0;
        assert_eq!(pause.sample(false, 2_660, false).0, halfway);
        assert!(pause.sample(false, 2_820, false).0 > halfway);
        assert_eq!(pause.sample(false, 2_980, false), (1.0, None));

        pause.sample(true, 3_000, true);
        assert_eq!(pause.sample(true, 3_499, true).0, 1.0);
        assert_eq!(pause.sample(true, 3_500, true), (0.0, None));
        assert_eq!(pause.sample(false, 3_600, true), (1.0, None));
    }

    #[test]
    fn resizing_starts_at_the_drawn_size_and_keeps_capture_stable() {
        let theme = crate::ui::theme::theme("liquid-glass", "");
        let area = [0.0, 0.0, 180.0, HEIGHT];
        let mut lyrics = Lyrics::default();
        let draw = |lyrics: &mut Lyrics, t| {
            lyrics.transition = t;
            let mut painter = Painter::new(1.0, (180.0, HEIGHT));
            let caption = lyrics.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).unwrap();
            (caption, painter.texts)
        };
        let check_reveal = |line: &lucent_render::TextDraw, progress: f32, from_edges: bool| {
            let fade = line.horizontal_fade.unwrap();
            assert_eq!(fade.outside, from_edges);
            let half = Fixed.measure(&line.text, line.style)[0].min(area[2] - 2.0 * PADDING) / 2.0 + 5.0;
            let feather = (fade.outer - fade.inner) / 2.0;
            let mask = ((fade.inner + fade.outer) / 2.0 + feather) / (half + 2.0 * feather);
            let reveal = if from_edges { 1.0 - mask } else { mask };
            assert!((reveal - progress).abs() < 0.0001, "{}: reveal {reveal}, resize {progress}", line.text);
            assert!((line.color[3] - theme.text[3] * progress).abs() < 0.0001);
        };
        lyrics.change_line(Some("Short".into()), false);
        let (old, old_text) = draw(&mut lyrics, 1.0);

        lyrics.change_line(Some("A longer lyric wraps softly".into()), false);
        let (start, _) = draw(&mut lyrics, 0.0);
        let (growing, grow_text) = draw(&mut lyrics, 0.45);
        assert_eq!(start.backdrop.rect, old.backdrop.rect);
        assert_eq!(start.capture, growing.capture);
        assert!(growing.backdrop.rect[2] > old.backdrop.rect[2]);
        assert!(growing.backdrop.rect[3] > old.backdrop.rect[3]);
        assert_eq!(growing.backdrop.alpha, 1.0);
        let outgoing = grow_text.iter().find(|line| line.text == "Short").unwrap();
        assert_eq!(outgoing.y, old_text[0].y);
        assert!(outgoing.horizontal_fade.unwrap().outside);
        let grow_progress = (growing.backdrop.rect[2] - old.backdrop.rect[2]) / (start.capture[2] - old.backdrop.rect[2]);
        let incoming: Vec<_> = grow_text.iter().filter(|line| line.text != "Short").collect();
        assert_eq!(incoming.len(), 2);
        for line in incoming {
            check_reveal(line, grow_progress, false);
        }

        // A seek during the grow starts the shrink at the visible size, with a mask that closes inward.
        lyrics.change_line(Some("New".into()), false);
        let (retargeted, _) = draw(&mut lyrics, 0.0);
        let (shrinking, shrink_text) = draw(&mut lyrics, 0.45);
        let (settled, _) = draw(&mut lyrics, 1.0);
        assert_eq!(retargeted.backdrop.rect, growing.backdrop.rect);
        assert_eq!(retargeted.capture, shrinking.capture);
        assert!(settled.backdrop.rect[2] < shrinking.backdrop.rect[2]);
        assert!(shrinking.backdrop.rect[2] < growing.backdrop.rect[2]);
        assert_eq!(shrinking.backdrop.alpha, 1.0);
        let shrink_progress = (retargeted.backdrop.rect[2] - shrinking.backdrop.rect[2]) / (retargeted.backdrop.rect[2] - settled.backdrop.rect[2]);
        let incoming = shrink_text.iter().find(|line| line.text == "New").unwrap();
        check_reveal(incoming, shrink_progress, true);
        assert!(
            shrink_text
                .iter()
                .filter(|line| line.text != "New")
                .all(|line| !line.horizontal_fade.unwrap().outside)
        );
    }

    #[test]
    fn short_timing_gaps_keep_the_capsule_and_long_gaps_fade_it_away() {
        let lines = lyrics::parse_lrc("[00:01.00]First\n[00:02.00]\n[00:02.12]\n[00:02.20]Next\n[00:03.00]\n[00:07.00]Last\n[00:10.00]");
        assert!(short_gap(&lines, 1));
        assert!(short_gap(&lines, 2));
        assert!(!short_gap(&lines, 4));
        assert!(!short_gap(&lines, 6));

        let theme = crate::ui::theme::theme("liquid-glass", "");
        let area = [0.0, 0.0, 180.0, HEIGHT];
        let mut painter = Painter::new(1.0, (180.0, HEIGHT));
        let mut caption = Lyrics::default();
        caption.change_line(Some("First".into()), false);
        caption.transition = 1.0;
        let old = caption.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).unwrap();
        caption.change_line(None, true);
        caption.transition = 1.0;
        painter.texts.clear();
        let gap = caption.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).unwrap();
        assert_eq!(gap.backdrop.rect, old.backdrop.rect);
        assert_eq!(gap.backdrop.alpha, 1.0);
        assert!(painter.texts.is_empty());

        caption.change_line(None, false);
        caption.transition = 0.5;
        let exit = caption.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).unwrap();
        assert_eq!(exit.backdrop.alpha, 0.5);
        caption.transition = 1.0;
        assert!(caption.paint(&mut painter, &mut Fixed, &theme, area, None, DockEdge::Bottom).is_none());
    }

    #[test]
    fn lyrics_follow_the_dock_length_and_open_toward_the_screen() {
        let screen = (1920.0, 340.0);
        let bottom = [560.0, 240.0, 800.0, 50.0];
        assert_eq!(area(bottom, screen, DockEdge::Bottom), Some([560.0, 170.0, 800.0, HEIGHT]));
        let top = [560.0, 20.0, 800.0, 50.0];
        assert_eq!(area(top, screen, DockEdge::Top), Some([560.0, 84.0, 800.0, HEIGHT]));
        let left = [16.0, 200.0, 50.0, 400.0];
        assert_eq!(
            area(left, (1920.0, 1080.0), DockEdge::Left),
            Some([80.0, 372.0, 400.0, HEIGHT])
        );
        let right = [1854.0, 200.0, 50.0, 400.0];
        assert_eq!(area(right, (1920.0, 1080.0), DockEdge::Right), Some([1440.0, 372.0, 400.0, HEIGHT]));
    }

    #[test]
    fn narrow_lyrics_wrap_at_words_or_unicode_boundaries() {
        let chars = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap_lyric("short lyric", 30.0, chars), ["short lyric", ""]);
        assert_eq!(wrap_lyric("hello bright world", 12.0, chars), ["hello bright", "world"]);
        assert_eq!(wrap_lyric("星空歌詞", 2.0, chars), ["星空", "歌詞"]);
    }

    fn timed_song() -> Data {
        let mut data = Data::default();
        data.apply("media:state", serde_json::json!({
            "title":"Song", "artist":"Artist", "status":"Playing", "durationMs":20000, "positionMs":0, "positionAt":1000
        }));
        data.apply("lyrics", serde_json::json!({
            "key":lyrics_key("Artist", "Song"),
            "lines":[[1000,"First line"],[2000,"Next"],[2500,""],[2750,"Again"],[3500,""],[4900,""],[5000,"Last"]]
        }));
        data
    }

    #[test]
    fn pre_roll_follows_the_media_clock_and_is_ready_at_the_cue() {
        crate::motion::with_reduced_motion(false, || {
            let data = timed_song();
            let mut lyrics = Lyrics::default();
            let mut acts = Vec::new();
            let theme = crate::ui::theme::theme("liquid-glass", "");
            let draw = |lyrics: &mut Lyrics| {
                let mut p = Painter::new(1.0, (800.0, 320.0));
                let cap = lyrics.paint(&mut p, &mut Fixed, &theme, [0.0, 120.0, 800.0, HEIGHT], None, DockEdge::Bottom);
                (cap, p.texts)
            };
            assert_eq!(lyrics.step(&data, 1000, 0.016, true, &mut acts), Some(0.36));
            assert!(draw(&mut lyrics).0.is_none());
            lyrics.step(&data, 1360, 0.001, true, &mut acts);
            let start = draw(&mut lyrics).0.unwrap();
            lyrics.step(&data, 1680, 0.001, true, &mut acts);
            let (half, words) = draw(&mut lyrics);
            let half = half.unwrap();
            assert!(words.is_empty() && lyrics.current.is_none());
            assert_eq!(half.rise, 0.5);
            assert_eq!(half.backdrop.alpha, 1.0);
            assert!(half.backdrop.rect[1] < start.backdrop.rect[1]);
            assert!(half.backdrop.rect[2] > start.backdrop.rect[2]);
            lyrics.step(&data, 2000, 0.001, true, &mut acts);
            let (ready, words) = draw(&mut lyrics);
            let ready = ready.unwrap();
            assert_eq!(ready.capture, start.capture);
            assert_eq!(ready.backdrop.rect, ready.capture);
            assert_eq!(ready.rise, 1.0);
            assert_eq!(words[0].text, "First line");
            assert_eq!(words[0].color, theme.text);
            assert!(words[0].horizontal_fade.is_none());
            // A direct line change and a brief blank timestamp never restart the rise.
            for now in [3000, 3500, 3700, 3750] {
                lyrics.step(&data, now, 0.1, true, &mut acts);
                assert_eq!(draw(&mut lyrics).0.unwrap().rise, 1.0);
            }
            assert_eq!(lyrics.step(&data, 4500, 0.1, true, &mut acts), Some(0.86));
            lyrics.step(&data, 5360, 0.1, true, &mut acts);
            lyrics.step(&data, 5700, 0.1, true, &mut acts);
            let progress = draw(&mut lyrics).0.unwrap().rise;
            assert!(progress > 0.5 && progress < 0.6);
            lyrics.step(&data, 6000, 0.001, true, &mut acts);
            assert_eq!(draw(&mut lyrics).1[0].text, "Last");
        });
    }

    #[test]
    fn late_lyrics_start_at_the_rim_and_continue_across_the_cue() {
        crate::motion::with_reduced_motion(false, || {
            for start in [1930, 2060] {
                let mut lyrics = Lyrics::default();
                let data = timed_song();
                let theme = crate::ui::theme::theme("liquid-glass", "");
                let mut sample = |now| {
                    lyrics.step(&data, now, 0.1, true, &mut vec![]);
                    let mut p = Painter::new(1.0, (800.0, 320.0));
                    let caption = lyrics.paint(&mut p, &mut Fixed, &theme, [0.0, 120.0, 800.0, HEIGHT], None, DockEdge::Bottom).unwrap();
                    (caption.rise, caption.moving, p.texts)
                };
                let (rise, moving, text) = sample(start);
                assert!(moving && text.is_empty());
                assert_eq!(rise, 0.0);
                assert!(sample(start + 80).0 < 0.2);
                assert_eq!(sample(start + MIN_RISE_MS / 2).0, 0.5);
                let (rise, moving, text) = sample(start + MIN_RISE_MS);
                assert_eq!(rise, 1.0);
                assert!(!moving);
                assert_eq!(text[0].text, "First line");
            }
        });
    }

    fn outside_frame(lyrics: &mut Lyrics, data: &Data, now: i64) -> Option<Caption> {
        lyrics.step(data, now, 0.016, true, &mut vec![]);
        let mut p = Painter::new(1.0, (800.0, 320.0));
        let theme = crate::ui::theme::theme("liquid-glass", "");
        let frame = lyrics.paint(&mut p, &mut Fixed, &theme, [0.0, 120.0, 800.0, HEIGHT], None, DockEdge::Bottom);
        if frame.is_some_and(|c| c.rise < 0.65) {
            assert!(p.texts.is_empty());
        }
        frame
    }

    #[test]
    fn closing_retraces_the_opening_even_when_the_media_disappears() {
        crate::motion::with_reduced_motion(false, || {
            let mut lyrics = Lyrics::default();
            let mut data = timed_song();
            let opening: Vec<_> = (0..=8).map(|i| outside_frame(&mut lyrics, &data, 1360 + i * 80).unwrap()).collect();
            data.apply("media:state", serde_json::Value::Null);
            for i in 0..8 {
                let frame = outside_frame(&mut lyrics, &data, 2100 + i * 80).unwrap();
                assert_eq!(frame.backdrop.rect, opening[8 - i as usize].backdrop.rect);
                assert_eq!(frame.capture, opening[8].capture);
                assert_eq!(frame.backdrop.alpha, 1.0);
                assert!(frame.moving);
            }
            assert!(outside_frame(&mut lyrics, &data, 2740).is_none());
            assert!(outside_frame(&mut lyrics, &data, 3000).is_none());
        });
    }

    #[test]
    fn pause_holds_then_reverses_in_place_on_resume() {
        crate::motion::with_reduced_motion(false, || {
            let mut lyrics = Lyrics::default();
            let mut data = timed_song();
            outside_frame(&mut lyrics, &data, 1360);
            let full = outside_frame(&mut lyrics, &data, 2000).unwrap();
            let state = |status: &str, at| serde_json::json!({"artist":"Artist","title":"Song","durationMs":20000,
                "positionAt":at,"positionMs":1100,"status":status});
            data.apply("media:state", state("Paused", 2100));
            assert_eq!(outside_frame(&mut lyrics, &data, 2100).unwrap().backdrop.rect, full.backdrop.rect);
            assert_eq!(outside_frame(&mut lyrics, &data, 2599).unwrap().rise, 1.0);
            let halfway = outside_frame(&mut lyrics, &data, 2920).unwrap();
            assert_eq!(halfway.rise, 0.5);
            data.apply("media:state", state("Playing", 2920));
            assert_eq!(outside_frame(&mut lyrics, &data, 2920).unwrap().backdrop.rect, halfway.backdrop.rect);
            assert_eq!(outside_frame(&mut lyrics, &data, 3080).unwrap().rise, 0.75);
            assert_eq!(outside_frame(&mut lyrics, &data, 3240).unwrap().backdrop.rect, full.backdrop.rect);
            data.apply("media:state", state("Paused", 3300));
            outside_frame(&mut lyrics, &data, 3300);
            assert!(outside_frame(&mut lyrics, &data, 4440).is_none());
            assert!(outside_frame(&mut lyrics, &data, 4800).is_none());
            data.apply("media:state", state("Playing", 5000));
            assert_eq!(outside_frame(&mut lyrics, &data, 5000).unwrap().rise, 0.0);
            assert_eq!(outside_frame(&mut lyrics, &data, 5640).unwrap().rise, 1.0);
        });
    }

    #[test]
    fn instrumental_break_returns_to_the_rim_before_the_next_pre_roll() {
        crate::motion::with_reduced_motion(false, || {
            let mut lyrics = Lyrics::default();
            let data = timed_song();
            outside_frame(&mut lyrics, &data, 3750);
            assert_eq!(outside_frame(&mut lyrics, &data, 4250).unwrap().rise, 1.0);
            assert_eq!(outside_frame(&mut lyrics, &data, 4500).unwrap().rise, 1.0);
            assert_eq!(outside_frame(&mut lyrics, &data, 4820).unwrap().rise, 0.5);
            assert!(outside_frame(&mut lyrics, &data, 5140).is_none());
            assert_eq!(outside_frame(&mut lyrics, &data, 5360).unwrap().rise, 0.0);
            assert_eq!(outside_frame(&mut lyrics, &data, 6000).unwrap().rise, 1.0);
            let short = lyrics::parse_lrc("[00:01.00]First\n[00:02.00]\n[00:03.00]Next");
            assert!(short_gap(&short, 1));
        });
    }

    #[test]
    fn inline_and_reduced_motion_never_anticipate_the_words() {
        for (outside, reduced) in [(false, false), (true, true)] {
            crate::motion::with_reduced_motion(reduced, || {
                let mut lyrics = Lyrics::default();
                let data = timed_song();
                assert_eq!(lyrics.step(&data, 1750, 0.01, outside, &mut vec![]), Some(0.25));
                assert!(lyrics.preparing.is_none() && lyrics.current.is_none());
                lyrics.step(&data, 2000, 0.01, outside, &mut vec![]);
                assert_eq!(lyrics.current.as_deref(), Some("First line"));
                if reduced { assert_eq!(lyrics.transition, 1.0); }
            });
        }
    }

    #[test]
    fn a_temporary_neck_releases_on_every_edge() {
        for edge in [DockEdge::Bottom, DockEdge::Top, DockEdge::Left, DockEdge::Right] {
            let pill = [320.0, 300.0, 60.0, 60.0];
            let settings = Settings { position: edge.as_str().into(), clear_mode: false, ..Default::default() };
            let rest = match edge {
                DockEdge::Bottom => [290.0, 242.0, 120.0, 32.0],
                DockEdge::Top => [290.0, 386.0, 120.0, 32.0],
                DockEdge::Left => [394.0, 314.0, 120.0, 32.0],
                DockEdge::Right => [186.0, 314.0, 120.0, 32.0],
            };
            for rise in [0.0, 0.48, 0.76, 1.0] {
                let rect = rise_rect(rest, edge, rise);
                let backdrop = Backdrop { rect, alpha: 1.0, style: BackdropStyle::Dock };
                let caption = Caption { backdrop, capture: rest, moving: rise < 1.0, rise };
                let mut dock = glass(pill);
                let mut popup = Some(glass(rect));
                apply_glass(&settings, pill, caption, &mut Pulse::default(), &mut dock, &mut popup);
                if rise == 0.0 {
                    assert!(rect[0] >= pill[0] && rect[1] >= pill[1]);
                    assert!(rect[0] + rect[2] <= pill[0] + pill[2] && rect[1] + rect[3] <= pill[1] + pill[3]);
                }
                if rise < 1.0 {
                    assert!(popup.is_none());
                    let LyricGlass::Dock { join, .. } = dock.hover.lyrics else { panic!("missing connection") };
                    assert!(join > 0.0 && join <= 1.0);
                    if rise == 0.76 { assert!(join < 1.0); }
                } else {
                    assert_eq!(rect, rest);
                    assert!(popup.is_some());
                }
            }
        }
    }

    #[test]
    fn the_caption_keeps_time_with_playback_and_discards_other_tracks() {
        let mut data = Data::default();
        let media = |title: &str| serde_json::json!({"title":title,"artist":"Artist","status":"Playing","positionMs":0,"durationMs":20000,"positionAt":1000,"sourceApp":"Spotify"});
        data.apply("media:state", media("Song"));
        let mut lyrics = Lyrics::default();
        let mut acts = Vec::new();
        assert_eq!(lyrics.step(&data, 1000, 0.016, true, &mut acts), None);
        assert!(matches!(acts.as_slice(), [Act::Lyrics(_, song, _, 20_000, source)] if song == "Song" && source == "Spotify"));

        data.apply(
            "lyrics",
            serde_json::json!({"key":lyrics_key("Artist", "Song"),"lines":[[0,"First"],[4000,"Next"]]}),
        );
        assert_eq!(lyrics.step(&data, 3000, 0.016, true, &mut acts), Some(2.0));
        assert_eq!(lyrics.current.as_deref(), Some("First"));
        assert_eq!(lyrics.step(&data, 5000, 0.016, true, &mut acts), None);
        assert_eq!(lyrics.current.as_deref(), Some("Next"));
        assert_eq!(acts.len(), 1);

        data.apply("media:state", media("Another song"));
        assert_eq!(lyrics.step(&data, 5100, 0.016, true, &mut acts), None);
        assert!(lyrics.current.is_none());
        assert_eq!(acts.len(), 2);
    }
}
