//! Align the closed tiles, in physical pixels relative to each monitor's work area.
use super::{Card, Groups, SAVE_DELAY, fit, hmonitor, overlay};
use std::time::Instant;
use windows::Win32::Foundation::RECT;

fn tile_rect((left, top): (i32, i32), size: (f32, f32), scale: f64) -> RECT {
    RECT {
        left, top,
        right: left + (size.0 as f64 * scale).ceil() as i32,
        bottom: top + (size.1 as f64 * scale).ceil() as i32,
    }
}

fn nearest(at: (i32, i32), work: RECT, size: (f32, f32), scale: f64, spacing: &str, taken: &[RECT]) -> (i32, i32) {
    let tile = tile_rect((0, 0), size, scale);
    let gap = (match spacing { "compact" => 4.0, "wide" => 28.0, _ => 12.0 } * scale).round() as i32;
    let axis = |lo: i32, hi: i32, size: i32| {
        let step = (size + gap).max(1);
        let count = ((hi - lo + gap) / step).max(1);
        let inset = ((hi - lo + gap - count * step) / 2).clamp(0, gap / 2);
        (0..count).map(move |i| lo + inset + i * step)
    };
    let xs = axis(work.left, work.right, tile.right);
    let ys = axis(work.top, work.bottom, tile.bottom);
    ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
        .filter(|&p| {
            let r = tile_rect(p, size, scale);
            !taken.iter().any(|b| b.left < r.right && b.right > r.left && b.top < r.bottom && b.bottom > r.top)
        })
        .min_by_key(|&(x, y)| (i64::from(x) - i64::from(at.0)).pow(2) + (i64::from(y) - i64::from(at.1)).pow(2))
        .unwrap_or_else(|| fit(at, size, scale, work))
}

impl Groups {
    /// Dropping moves just one tile. Enabling the grid reserves locked positions first.
    pub(crate) fn align_folders(&mut self, only: Option<usize>, spacing: &str) {
        let movable = |i, c: &Card| c.folder && !c.locked && c.drag.is_none() && only.is_none_or(|j| i == j);
        let anchor = |c: &Card| c.open.as_ref().map_or(c.panel.pos, |o| o.anchor);
        let mut taken: Vec<_> = self.cards.iter().enumerate()
            .filter(|(i, c)| c.folder && !movable(*i, c))
            .map(|(_, c)| tile_rect(anchor(c), c.tile, c.panel.scale)).collect();
        for (i, card) in self.cards.iter_mut().enumerate() {
            if !movable(i, card) { continue }
            let Some(m) = card.panel.window.current_monitor() else { continue };
            let Some((work, _)) = overlay::areas(hmonitor(&m)) else { continue };
            let pos = nearest(anchor(card), work, card.tile, m.scale_factor(), spacing, &taken);
            taken.push(tile_rect(pos, card.tile, m.scale_factor()));
            if pos != anchor(card) {
                // Keep the active controls still until the menu folds back into the tile.
                if let Some(open) = &mut card.open {
                    open.anchor = pos;
                } else {
                    card.panel.place(pos);
                }
                card.panel.redraw();
                card.save_at = Some(Instant::now() + SAVE_DELAY);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_presets_leave_room_for_the_actual_tile() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let tile = (150.0, 132.0);
        for (preset, gap) in [("compact", 4), ("standard", 12), ("wide", 28)] {
            let first = nearest((0, 0), work, tile, 1.0, preset, &[]);
            let taken = [tile_rect(first, tile, 1.0)];
            let second = nearest((160, 0), work, tile, 1.0, preset, &taken);
            assert_eq!(second, (first.0 + 150 + gap, first.1));
        }
    }

    #[test]
    fn auto_tracks_dock_height_and_manual_size_survives_reload() {
        use super::super::desktop::tile_size;
        use lucent_core::storage::settings::Settings;
        let mut settings: Settings = serde_json::from_str(r#"{"size":"medium","desktopFolderGrid":true}"#).unwrap();
        assert_eq!(settings.desktop_folder_spacing, "standard");
        assert_eq!(tile_size(&settings), (100.0, 88.0));
        settings.size = "xs".into();
        assert!(tile_size(&settings).0 < 100.0);
        settings.size = "large".into();
        assert!(tile_size(&settings).0 > 100.0);
        settings.desktop_folder_size = 125;
        settings.desktop_folder_spacing = "compact".into();
        let mut next: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        next.size = "medium".into();
        assert_eq!(tile_size(&next), (125.0, 110.0));
        assert_eq!(next.desktop_folder_spacing, "compact");
        next.desktop_folder_size = 0;
        assert_eq!(tile_size(&next), (100.0, 88.0));
    }

    #[test]
    fn snap_uses_local_dpi_and_skips_occupied_cells() {
        use super::super::desktop::TILE;
        let work = RECT { left: -1920, top: -50, right: 0, bottom: 950 };
        let p = nearest((-1900, -40), work, TILE, 1.5, "standard", &[]);
        assert_eq!(p, (-1911, -41));
        let other = nearest(p, work, TILE, 1.5, "standard", &[tile_rect(p, TILE, 1.5)]);
        assert_eq!(other, (p.0, p.1 + 150));
        assert_eq!(nearest(other, work, TILE, 1.5, "standard", &[]), other);
        let last = tile_rect(nearest((0, 950), work, TILE, 1.5, "standard", &[]), TILE, 1.5);
        assert!(last.right <= work.right && last.bottom <= work.bottom);
    }
}
