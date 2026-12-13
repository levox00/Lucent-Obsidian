//! Cover colors and the small backdrop used by solid docks.

use crate::COVER_SIDE;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FRAME_INTERVAL: Duration = Duration::from_millis(16);
const TRANSITION: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct Cover {
    pub palette: [[f32; 3]; 3],
    pub backdrop: Arc<image::RgbaImage>,
}

impl Cover {
    pub fn decode(source: &str) -> Option<Self> {
        let bytes = crate::ui::icons::picture_bytes(source)?;
        let image = image::load_from_memory(&bytes).ok()?;
        let palette = crate::ui::icons::cover_palette(&image)?;
        let backdrop = image.resize_to_fill(COVER_SIDE, COVER_SIDE, image::imageops::FilterType::Triangle).into_rgba8();
        Some(Self { palette, backdrop: Arc::new(backdrop) })
    }

    fn blend(&self, target: &Self, progress: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        let palette = std::array::from_fn(|i| std::array::from_fn(|c| mix(self.palette[i][c], target.palette[i][c])));
        let mut backdrop = (*self.backdrop).clone();
        for (from, &to) in backdrop.iter_mut().zip(target.backdrop.iter()) {
            *from = mix(*from as f32, to as f32).round() as u8;
        }
        Self { palette, backdrop: Arc::new(backdrop) }
    }
}

// The player keeps its cover on pause. The dock has a separate envelope shared
// by all monitors, so starting and resuming can ease in even with a cached cover.
#[derive(Default)]
pub struct DockBlend {
    pub amount: f32,
    pub active: bool,
    ramp: Option<Ramp>,
}

struct Ramp {
    from: f32,
    start: Instant,
    duration: Duration,
    due: Instant,
}

impl DockBlend {
    pub fn set(&mut self, active: bool, now: Instant, reduced: bool) {
        if self.active == active && !reduced {
            return;
        }
        self.active = active;
        let target = f32::from(active);
        if reduced || self.amount == target {
            self.amount = target;
            self.ramp = None;
            return;
        }
        // Players may briefly report Paused or no session between two tracks.
        let start = if active { now } else { now + Duration::from_millis(250) };
        let duration = Duration::from_millis(if active { 900 } else { 560 });
        self.ramp = Some(Ramp { from: self.amount, start, duration, due: start + FRAME_INTERVAL });
    }

    pub fn due(&self) -> Option<Instant> {
        self.ramp.as_ref().map(|r| r.due)
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(r) = self.ramp.as_mut().filter(|r| now >= r.due) else { return false };
        let target = f32::from(self.active);
        let end = r.start + r.duration;
        if now >= end {
            self.amount = target;
            self.ramp = None;
        } else {
            let t = (now - r.start).as_secs_f32() / r.duration.as_secs_f32();
            self.amount = r.from + (target - r.from) * crate::smoothstep(0.0, 1.0, t);
            r.due = (now + FRAME_INTERVAL).min(end);
        }
        true
    }
}

struct Fade {
    from: Cover,
    to: Cover,
    start: Instant,
    due: Instant,
}

#[derive(Default)]
pub struct Ambiance {
    pub current: Option<Cover>,
    fade: Option<Fade>,
}

impl Ambiance {
    /// Retarget from the last displayed colors, including during another transition.
    /// Returns true if the displayed state changed immediately.
    pub fn retarget(&mut self, target: Option<Cover>, now: Instant, reduced_motion: bool) -> bool {
        self.fade = None;
        if let (Some(from), Some(to), false) = (&self.current, &target, reduced_motion) {
            self.fade = Some(Fade { from: from.clone(), to: to.clone(), start: now, due: now + FRAME_INTERVAL });
            false
        } else {
            self.current = target;
            true
        }
    }

    pub fn due(&self) -> Option<Instant> {
        self.fade.as_ref().map(|fade| fade.due)
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(fade) = self.fade.as_mut().filter(|fade| fade.due <= now) else { return false };
        let end = fade.start + TRANSITION;
        if now >= end {
            self.current = Some(fade.to.clone());
            self.fade = None;
        } else {
            let progress = now.duration_since(fade.start).as_secs_f32() / TRANSITION.as_secs_f32();
            self.current = Some(fade.from.blend(&fade.to, crate::smoothstep(0.0, 1.0, progress)));
            fade.due = (now + FRAME_INTERVAL).min(end);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(color: f32) -> Cover {
        Cover { palette: [[color; 3]; 3], backdrop: Arc::new(image::RgbaImage::from_pixel(1, 1, image::Rgba([(color * 255.0) as u8; 4]))) }
    }

    #[test]
    fn decoded_covers_still_feed_the_drifting_brightness_limited_band() {
        use base64::Engine;
        let img = image::RgbaImage::from_pixel(120, 80, image::Rgba([255; 4]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
        let cover = Cover::decode(&format!("data:image/png;base64,{data}")).unwrap();
        let mixed = cover.blend(&cover, 0.5);
        assert_eq!(mixed.backdrop.dimensions(), (COVER_SIDE, COVER_SIDE));
        for t in [0.0, 7.5, 23.0] {
            let (w, h, frame) = crate::cover_frame(&mixed.backdrop, t);
            assert_eq!((w, h), (128, 32));
            assert!(frame.chunks_exact(4).all(|p| (86..=87).contains(&p[0]) && p[3] == 255));
        }
    }

    #[test]
    fn dock_blends_start_pause_and_resume_without_losing_a_cached_cover() {
        let mut blend = DockBlend::default();
        let start = Instant::now();
        blend.set(true, start, false);
        assert_eq!(blend.amount, 0.0);
        assert_eq!(blend.due(), Some(start + Duration::from_millis(16)));
        blend.tick(start + Duration::from_millis(450));
        assert_eq!(blend.amount, 0.5);
        let full = start + Duration::from_millis(900);
        blend.tick(full);
        assert_eq!(blend.amount, 1.0);
        blend.set(false, full, false);
        let next = full + Duration::from_millis(180);
        assert!(!blend.tick(next));
        blend.set(true, next, false);
        assert!(blend.due().is_none());
        assert_eq!(blend.amount, 1.0);
        blend.set(false, next, false);
        let resume = next + Duration::from_millis(530);
        assert!(blend.tick(resume));
        assert_eq!(blend.amount, 0.5);
        blend.set(true, resume, false);
        assert_eq!(blend.amount, 0.5);
        blend.tick(resume + Duration::from_millis(450));
        assert_eq!(blend.amount, 0.75);
        blend.set(false, resume + Duration::from_secs(1), true);
        assert_eq!(blend.amount, 0.0);
        assert!(blend.due().is_none());
    }

    #[test]
    fn palette_and_backdrop_ease_together_over_three_seconds() {
        let mut ambiance = Ambiance::default();
        let now = Instant::now();
        assert!(ambiance.retarget(Some(cover(0.0)), now, false));
        assert!(!ambiance.retarget(Some(cover(1.0)), now, false));
        assert_eq!(ambiance.due(), Some(now + Duration::from_millis(16)));
        assert!(!ambiance.tick(now));
        assert!(ambiance.tick(now + Duration::from_millis(1500)));
        let midway = ambiance.current.as_ref().unwrap();
        assert_eq!(midway.palette, [[0.5; 3]; 3]);
        assert_eq!(midway.backdrop.as_raw(), &[128; 4]);
        assert!(ambiance.tick(now + Duration::from_secs(3)));
        assert_eq!(ambiance.current.as_ref().unwrap().palette, [[1.0; 3]; 3]);
        assert!(ambiance.due().is_none());
    }

    #[test]
    fn skipping_again_continues_from_the_displayed_palette() {
        let mut ambiance = Ambiance::default();
        let start = Instant::now();
        ambiance.retarget(Some(cover(0.0)), start, false);
        ambiance.retarget(Some(cover(1.0)), start, false);
        let skip = start + Duration::from_millis(1500);
        ambiance.tick(skip);
        ambiance.retarget(Some(cover(0.0)), skip, false);
        assert_eq!(ambiance.current.as_ref().unwrap().palette, [[0.5; 3]; 3]);
        ambiance.tick(skip + Duration::from_millis(1500));
        assert_eq!(ambiance.current.as_ref().unwrap().palette, [[0.25; 3]; 3]);
        assert!(ambiance.retarget(Some(cover(1.0)), skip, true));
        assert_eq!(ambiance.current.as_ref().unwrap().palette, [[1.0; 3]; 3]);
        assert!(ambiance.due().is_none());
    }
}
