//! Maintenance rides the existing monitor tick. No extra timer, redraw loop or working-set trim.
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::{App, dxgi_capture};

const IDLE: Duration = Duration::from_secs(30);
const POPUP_GRACE: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct IdleMemory {
    idle_since: Option<Instant>,
    popup_closed: Option<Instant>,
}

impl IdleMemory {
    // Hover labels and pop-out lyrics fit the compact surface. They must not
    // keep the previous menu's swapchain alive for an entire song.
    fn compact_due(&mut self, now: Instant, can_compact: bool) -> bool {
        if !can_compact {
            self.popup_closed = None;
            return false;
        }
        let closed = self.popup_closed.get_or_insert(now);
        if now.duration_since(*closed) < POPUP_GRACE {
            return false;
        }
        self.popup_closed = None;
        true
    }

    fn due(&mut self, now: Instant, busy: bool) -> bool {
        if busy {
            self.idle_since = None;
            return false;
        }
        let since = self.idle_since.get_or_insert(now);
        if now.duration_since(*since) < IDLE {
            return false;
        }
        *since = now;
        true
    }
}

// Only numeric counters and internal dock labels cross into the diagnostics worker.
struct Sample {
    at: Instant,
    images: usize,
    capture: usize,
    details: Value,
}

static SAMPLE: Mutex<Option<Sample>> = Mutex::new(None);

pub fn summary_bytes() -> Option<(usize, usize)> {
    SAMPLE.lock().as_ref().map(|s| (s.images, s.capture))
}

pub fn details() -> Value {
    SAMPLE.lock().as_ref().map_or(Value::Null, |s| s.details.clone())
}

impl App {
    pub(super) fn maintain_memory(&mut self, now: Instant) {
        let gaming = self.gaming.is_some();
        lucent_core::win32::genie::release_stale_snapshots(now, gaming);
        lucent_core::win32::file_search::release_idle(now, gaming);
        self.icon_cache.release_idle(now, gaming);
        self.picture_cache.release_idle(now, gaming);
        for bar in &mut self.bars {
            let compact = bar.shown && bar.visible() && !bar.hide_when_settled && bar.dock.can_compact();
            if bar.idle_memory.compact_due(now, compact) {
                bar.dock.room = 0.0;
                bar.layout(bar.base);
            }
            let busy = bar.interactive || bar.focused || bar.dock.holds() || bar.hide_when_settled;
            if !bar.idle_memory.due(now, busy) {
                continue;
            }
            if bar.shown {
                bar.renderer.release_idle();
            } else if !gaming {
                // Gaming already has a separate hidden-dock cleanup path.
                bar.renderer.release_transient();
                bar.dirty = true;
            }
        }
        let perf = lucent_core::perf::enabled();
        if self.settings_panel.is_none() && !perf {
            return;
        }
        if SAMPLE.lock().as_ref().is_some_and(|s| now.duration_since(s.at) < Duration::from_secs(2)) {
            return;
        }
        let icons = self.icon_cache.bytes();
        let snapshots = lucent_core::win32::genie_funnel::cached_pixel_bytes();
        let pictures = self.picture_cache.bytes();
        let start = self.media.iter().flat_map(|m| &m.frames).map(|(px, _)| px.len()).sum::<usize>();
        let animated = self.anims.values().flat_map(|(frames, _, _)| frames)
            .flat_map(|(mips, _)| mips).map(Vec::capacity).sum::<usize>();
        let capture = dxgi_capture::memory_usage();
        let heap = capture.iter().map(|c| c.heap_bytes).sum::<usize>();
        let sources: Vec<_> = capture.iter().map(|c| json!({
            "surface": c.label, "frameBytes": c.frame_bytes, "heapBytesIncludingFrame": c.heap_bytes,
            "logicalStagingBytes": c.staging_bytes,
        })).collect();
        let renderers: Vec<_> = self.bars.iter().map(|bar| {
            let r = bar.renderer.memory_stats();
            json!({
                "dock": bar.label, "sourceBytes": r.source_bytes, "blurBytes": r.blur_bytes,
                "quadBytes": r.quad_bytes, "pendingUploadBytes": r.staged_bytes, "textLayouts": r.text_layouts,
            })
        }).collect();
        let details = json!({
            "fileIndex": lucent_core::win32::file_search::memory_usage().map(|(entries, bytes)| json!({
                "entries": entries, "heapBytes": bytes,
            })),
            "cpuImages": {
                "iconBytes": icons, "icons": self.icon_cache.len(), "pictureBytes": pictures,
                "pictures": self.picture_cache.len(), "startBytes": start, "animationBytes": animated,
                "windowSnapshotBytes": snapshots,
            },
            "capture": sources, "logicalRendererResources": renderers,
        });
        if perf {
            lucent_core::perf::log(&format!("memory {details}"));
        }
        *SAMPLE.lock() = Some(Sample {
            at: now, images: icons + pictures + start + animated + snapshots, capture: heap, details,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_a_popup_restarts_only_the_short_resize_delay() {
        let mut idle = IdleMemory::default();
        let start = Instant::now();
        assert!(!idle.compact_due(start, true));
        assert!(!idle.compact_due(start + POPUP_GRACE, false));
        let closed = start + POPUP_GRACE * 2;
        assert!(!idle.compact_due(closed, true));
        assert!(!idle.compact_due(closed + POPUP_GRACE - Duration::from_millis(1), true));
        assert!(!idle.due(closed + POPUP_GRACE, true));
        assert!(idle.compact_due(closed + POPUP_GRACE, true));
        assert!(!idle.compact_due(closed + POPUP_GRACE, false));
    }

    #[test]
    fn interaction_delays_maintenance_and_idle_does_not_run_each_tick() {
        let mut idle = IdleMemory::default();
        let start = Instant::now();
        assert!(!idle.due(start, false));
        assert!(!idle.due(start + IDLE, true));
        let closed = start + IDLE + Duration::from_secs(1);
        assert!(!idle.due(closed, false));
        assert!(!idle.due(closed + IDLE - Duration::from_millis(1), false));
        assert!(idle.due(closed + IDLE, false));
        assert!(!idle.due(closed + IDLE + Duration::from_secs(1), false));
    }
}
