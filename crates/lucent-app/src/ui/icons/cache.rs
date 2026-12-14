//! Short-lived CPU copies for sharing a decode between windows. Removing these
//! never invalidates a renderer layer or schedules another upload.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use lru::LruCache;
use lucent_render::{ICON_LAYERS, PICTURE_LAYERS};

pub type IconCache = DecodedCache<Vec<Vec<u8>>>;
pub type PictureCache = DecodedCache<(Vec<Vec<u8>>, [f32; 4])>;

struct Entry<T> {
    image: T,
    used: Instant,
    bytes: usize,
}

pub struct DecodedCache<T> {
    entries: LruCache<String, Entry<T>>,
    bytes: usize,
    limit: usize,
    size: fn(&T) -> usize,
}

fn mip_bytes(levels: &Vec<Vec<u8>>) -> usize {
    levels.capacity() * size_of::<Vec<u8>>() + levels.iter().map(Vec::capacity).sum::<usize>()
}

impl Default for IconCache {
    fn default() -> Self {
        // Two full icon arrays, plus room for keys. Tray keys can be whole PNG data URLs.
        Self::new(2 * ICON_LAYERS as usize, 3 << 20, mip_bytes)
    }
}

impl Default for PictureCache {
    fn default() -> Self {
        Self::new(PICTURE_LAYERS as usize, 2 << 20, |(mips, _)| mip_bytes(mips))
    }
}

impl<T> DecodedCache<T> {
    fn new(count: usize, limit: usize, size: fn(&T) -> usize) -> Self {
        Self { entries: LruCache::new(NonZeroUsize::new(count).unwrap()), bytes: 0, limit, size }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Heap capacity held by image payloads and keys, excluding LRU bookkeeping.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn get(&mut self, key: &str) -> Option<&T> {
        let entry = self.entries.get_mut(key)?;
        entry.used = Instant::now();
        Some(&entry.image)
    }

    pub fn put(&mut self, key: String, image: T) {
        let bytes = key.capacity() + (self.size)(&image);
        if let Some(old) = self.entries.pop(&key) {
            self.bytes -= old.bytes;
        }
        // A single oversized source has already been uploaded. Keep other hits warm.
        if bytes > self.limit {
            return;
        }
        self.bytes += bytes;
        if let Some((_, old)) = self.entries.push(key, Entry { image, used: Instant::now(), bytes }) {
            self.bytes -= old.bytes;
        }
        while self.bytes > self.limit {
            self.pop_oldest();
        }
    }

    fn pop_oldest(&mut self) {
        self.bytes -= self.entries.pop_lru().expect("non-empty image cache").1.bytes;
    }

    /// The LRU tail is ordered by last decode or reuse. Keep a short grace
    /// period for a second dock still visible during a fullscreen game.
    pub fn release_idle(&mut self, now: Instant, gaming: bool) {
        let ttl = Duration::from_secs(if gaming { 5 } else { 60 });
        while self.entries.peek_lru().is_some_and(|(_, e)| now.saturating_duration_since(e.used) >= ttl) {
            self.pop_oldest();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_replacements_and_evictions_share_one_byte_budget() {
        let mut c = DecodedCache::new(2, 20, Vec::<u8>::capacity);
        c.put("a".into(), vec![0; 8]);
        c.put("a".into(), vec![1; 4]);
        assert_eq!(c.bytes(), 5);
        c.put("b".into(), vec![2; 4]);
        assert_eq!(c.get("a").unwrap()[0], 1);
        c.put("c".into(), vec![3; 4]);
        assert!(c.get("b").is_none());
        assert_eq!(c.bytes(), 10);
        c.put("data:image/too-large-to-keep".into(), vec![1]);
        assert_eq!(c.len(), 2);
        c.put("data:image/abc".into(), vec![4; 4]);
        assert_eq!(c.len(), 1);
        assert_eq!(c.bytes(), 18);
    }

    #[test]
    fn idle_cleanup_leaves_live_layers_intact_and_reuse_refreshes_age() {
        let mut layers = super::super::Layers::default();
        let layer = layers.assign("dock");
        let mut c = IconCache::default();
        c.put("dock".into(), vec![vec![0; 64]]);
        c.put("menu".into(), vec![vec![0; 64]]);
        let now = Instant::now();
        for (_, entry) in c.entries.iter_mut() {
            entry.used = now - Duration::from_secs(60);
        }
        assert!(c.get("dock").is_some());
        c.release_idle(now, false);
        assert!(c.get("menu").is_none());
        assert_eq!(c.len(), 1);
        c.release_idle(Instant::now() + Duration::from_secs(5), true);
        assert_eq!((c.len(), c.bytes()), (0, 0));
        assert_eq!(layers.peek("dock"), Some(layer));
        assert!(!layers.should_load("dock"));
    }
}
