//! The current synchronized lyric, drawn next to the dock in its own non-interactive area.

use std::f32::consts::TAU;

use lucent_core::providers::lyrics;
use lucent_core::win32::dock::DockEdge;

use crate::dock::Measure;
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
const TRANSITION: f32 = 0.22;

#[derive(Default)]
pub struct Lyrics {
    track: String,
    lines: Option<Vec<lyrics::Line>>,
    current: Option<String>,
    previous: Option<String>,
    transition: f32,
}

impl Lyrics {
    /// Fetch once per track and request the next lyric's timestamp even when the rest of the dock is idle.
    pub fn step(&mut self, data: &Data, now: i64, dt: f32, acts: &mut Vec<Act>) -> Option<f32> {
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
                let duration = (num(media, "durationMs").unwrap_or(0.0) / 1000.0).round() as i64;
                acts.push(Act::Lyrics(artist.into(), title.into(), text(media, "album").into(), duration));
            }
        }
        if self.lines.is_none() && text(lyrics, "key") == self.track {
            self.lines = lyrics.get("lines").and_then(|v| serde_json::from_value(v.clone()).ok());
        }
        let lines = self.lines.as_deref()?;
        let position = live_position(media, now);
        let index = lyrics::current(lines, position);
        let line = index.map(|i| lines[i].1.as_str()).filter(|line| !line.trim().is_empty());
        if self.current.as_deref() != line {
            self.previous = std::mem::replace(&mut self.current, line.map(str::to_owned));
            self.transition = 0.0;
        }
        if crate::motion::reduced() {
            self.transition = 1.0;
        } else {
            self.transition = (self.transition + dt / TRANSITION).min(1.0);
        }
        if self.transition >= 1.0 {
            self.previous = None;
        }
        let next = lines.get(index.map_or(0, |i| i + 1)).map(|line| line.0);
        if status != "Playing" {
            return None;
        }
        next.map(|at| (at - position).max(16) as f32 / 1000.0)
    }

    /// Paint the text and return its dock-material backdrop and whether the line is still moving.
    pub fn paint(&self, p: &mut Painter, m: &mut dyn Measure, theme: &Theme, area: [f32; 4], edge: DockEdge, outline: Option<f32>) -> Option<(Backdrop, bool)> {
        if self.current.is_none() && self.previous.is_none() {
            return None;
        }
        let [x, y, w, h] = area;
        let max_text = w - 2.0 * PADDING;
        let (current, previous) = {
            let mut measure = |line: &str| p.measure(m, line, FONT, WEIGHT, false);
            let current = wrap_lyric(self.current.as_deref().unwrap_or(""), max_text, &mut measure);
            let previous = wrap_lyric(self.previous.as_deref().unwrap_or(""), max_text, &mut measure);
            (current, previous)
        };
        let text_width = current
            .iter()
            .chain(&previous)
            .map(|line| p.measure(m, line, FONT, WEIGHT, false))
            .fold(0.0_f32, f32::max)
            .min(max_text);
        let two_lines = !current[1].is_empty() || !previous[1].is_empty();
        let card_w = text_width + 2.0 * PADDING;
        let card_h = if two_lines { 2.0 * LINE_HEIGHT + 10.0 } else { LINE_HEIGHT + 13.0 };
        let center = y + h / 2.0;
        let t = self.transition;
        let ease = t * t * (3.0 - 2.0 * t);
        let opacity = match (self.previous.is_some(), self.current.is_some()) {
            (false, true) => ease,
            (true, false) => 1.0 - ease,
            _ => 1.0,
        };
        let rect = [x + (w - card_w) / 2.0, center - card_h / 2.0, card_w, card_h];
        let travel = if edge == DockEdge::Top { 9.0 } else { -9.0 };
        let mut paint_lines = |lines: [&str; 2], center: f32, alpha: f32| {
            if alpha <= 0.0 {
                return;
            }
            let first_y = center - if lines[1].is_empty() { 0.0 } else { LINE_HEIGHT / 2.0 };
            for (i, line) in lines.into_iter().enumerate() {
                let first = p.texts.len();
                p.label(
                    m,
                    line,
                    FONT,
                    WEIGHT,
                    x + PADDING,
                    max_text,
                    first_y + i as f32 * LINE_HEIGHT,
                    Align::Center,
                    with_alpha(theme.text, alpha),
                );
                if let Some(thickness) = outline.filter(|_| p.texts.len() > first) {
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
        };
        paint_lines(previous, center + travel * ease, 1.0 - ease);
        paint_lines(current, center - travel * (1.0 - ease), ease);
        Some((Backdrop { rect, alpha: opacity, style: BackdropStyle::Dock }, self.transition < 1.0))
    }
}

/// Width is an upper bound. The visible backdrop only extends as far as the text needs.
pub fn area(pill: [f32; 4], screen: (f32, f32), edge: DockEdge, full_width: bool) -> Option<[f32; 4]> {
    let [x, y, w, h] = pill;
    let (screen_w, screen_h) = screen;
    let (left, top, width) = if edge.vertical() {
        let left = if edge == DockEdge::Left { x + w + GAP } else { MARGIN };
        let right = if edge == DockEdge::Right { x - GAP } else { screen_w - MARGIN };
        let width = if full_width { right - left } else { h.min(right - left) };
        let x = if edge == DockEdge::Right { right - width } else { left };
        (x, (y + (h - HEIGHT) / 2.0).clamp(0.0, (screen_h - HEIGHT).max(0.0)), width)
    } else {
        let (left, width) = if full_width {
            (MARGIN, screen_w - 2.0 * MARGIN)
        } else {
            (x.max(0.0), (x + w).min(screen_w) - x.max(0.0))
        };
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

    #[test]
    fn lyrics_follow_the_selected_width_and_open_toward_the_screen() {
        let screen = (1920.0, 340.0);
        let bottom = [560.0, 240.0, 800.0, 50.0];
        assert_eq!(area(bottom, screen, DockEdge::Bottom, false), Some([560.0, 170.0, 800.0, HEIGHT]));
        assert_eq!(area(bottom, screen, DockEdge::Bottom, true), Some([16.0, 170.0, 1888.0, HEIGHT]));
        let top = [560.0, 20.0, 800.0, 50.0];
        assert_eq!(area(top, screen, DockEdge::Top, true), Some([16.0, 84.0, 1888.0, HEIGHT]));
        let left = [16.0, 200.0, 50.0, 400.0];
        assert_eq!(
            area(left, (1920.0, 1080.0), DockEdge::Left, false),
            Some([80.0, 372.0, 400.0, HEIGHT])
        );
        assert_eq!(
            area(left, (1920.0, 1080.0), DockEdge::Left, true),
            Some([80.0, 372.0, 1824.0, HEIGHT])
        );
    }

    #[test]
    fn narrow_lyrics_wrap_at_words_or_unicode_boundaries() {
        let chars = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap_lyric("short lyric", 30.0, chars), ["short lyric", ""]);
        assert_eq!(wrap_lyric("hello bright world", 12.0, chars), ["hello bright", "world"]);
        assert_eq!(wrap_lyric("星空歌詞", 2.0, chars), ["星空", "歌詞"]);
    }

    #[test]
    fn the_caption_keeps_time_with_playback_and_discards_other_tracks() {
        let mut data = Data::default();
        let media = |title: &str| serde_json::json!({"title":title,"artist":"Artist","status":"Playing","positionMs":0,"durationMs":20000,"positionAt":1000});
        data.apply("media:state", media("Song"));
        let mut lyrics = Lyrics::default();
        let mut acts = Vec::new();
        assert_eq!(lyrics.step(&data, 1000, 0.016, &mut acts), None);
        assert!(matches!(acts.as_slice(), [Act::Lyrics(_, song, _, 20)] if song == "Song"));

        data.apply(
            "lyrics",
            serde_json::json!({"key":lyrics_key("Artist", "Song"),"lines":[[0,"First"],[4000,"Next"]]}),
        );
        assert_eq!(lyrics.step(&data, 3000, 0.016, &mut acts), Some(2.0));
        assert_eq!(lyrics.current.as_deref(), Some("First"));
        assert_eq!(lyrics.step(&data, 5000, 0.016, &mut acts), None);
        assert_eq!(lyrics.current.as_deref(), Some("Next"));
        assert_eq!(acts.len(), 1);

        data.apply("media:state", media("Another song"));
        assert_eq!(lyrics.step(&data, 5100, 0.016, &mut acts), None);
        assert!(lyrics.current.is_none());
        assert_eq!(acts.len(), 2);
    }
}
