//! App icons and the Start button picture, decoded to premultiplied RGBA8 for `lucent_render`.
//!
//! Icons: lucent-core's PNG (HICON / shell image, its own disk + LRU caches) -> fitted into a 64 px square ->
//! premultiplied -> a 2x2 box-filtered mip chain, one layer of the renderer's icon array. Layers are handed out
//! least-recently-used once all 64 are taken.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use image::{AnimationDecoder, RgbaImage};
use lucent_render::{ICON_LAYERS, ICON_MIPS, ICON_SIZE, PICTURE_LAYERS, PICTURE_MIPS, PICTURE_SIZE};

mod cache;
pub use cache::{IconCache, PictureCache};

/// Straight -> premultiplied alpha, in place.
pub fn premultiply(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = ((p[c] as u32 * a + 127) / 255) as u8;
        }
    }
}

/// Lanczos rings: a premultiplied channel can overshoot its alpha, which blends as a bright fringe.
fn clamp_premultiplied(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        for c in 0..3 {
            p[c] = p[c].min(p[3]);
        }
    }
}

/// Fit `img` (premultiplied) inside a `w` x `h` box, aspect kept.
fn fit(img: RgbaImage, w: u32, h: u32, filter: FilterType) -> RgbaImage {
    let (iw, ih) = img.dimensions();
    let k = (w as f32 / iw as f32).min(h as f32 / ih as f32);
    let (fw, fh) = (((iw as f32 * k).round() as u32).clamp(1, w), ((ih as f32 * k).round() as u32).clamp(1, h));
    let mut out = if (fw, fh) == (iw, ih) { img } else { image::imageops::resize(&img, fw, fh, filter) };
    clamp_premultiplied(&mut out);
    out
}

/// Half size, 2x2 box filter (premultiplied in, premultiplied out).
fn half(img: &RgbaImage) -> RgbaImage {
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
    RgbaImage::from_fn(w, h, |x, y| {
        let mut sum = [0u32; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let p = img.get_pixel((2 * x + dx).min(img.width() - 1), (2 * y + dy).min(img.height() - 1));
            for c in 0..4 {
                sum[c] += p[c] as u32;
            }
        }
        image::Rgba(sum.map(|v| ((v + 2) / 4) as u8))
    })
}

/// Encoded image bytes -> the mip chain of one icon layer (`ICON_SIZE >> k` px, premultiplied RGBA8).
/// `lucide:<name>` key of a Lucide icon (`ui::lucide::ICONS`), drawn tinted with `Quad::mask`.
pub fn lucide_key(name: &str) -> String {
    format!("lucide:{name}")
}

/// A Lucide icon as one icon layer, every mip level rasterized on its own (white strokes, 2 units wide like the
/// webview's lucide-react default) so it stays crisp at 13 px as at 200 %. The colour comes from the quad (`mask`).
pub fn lucide_mips(name: &str) -> Option<Vec<Vec<u8>>> {
    use resvg::{tiny_skia, usvg};
    let body = super::lucide::ICONS.iter().find(|(n, _)| *n == name)?.1;
    let doc = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
    );
    let tree = usvg::Tree::from_str(&doc, &usvg::Options::default()).ok()?;
    (0..lucent_render::ICON_MIPS)
        .map(|k| {
            let n = (lucent_render::ICON_SIZE >> k).max(1);
            let mut pm = tiny_skia::Pixmap::new(n, n)?;
            resvg::render(&tree, tiny_skia::Transform::from_scale(n as f32 / 24.0, n as f32 / 24.0), &mut pm.as_mut());
            Some(pm.take())
        })
        .collect()
}

pub fn icon_mips(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    icon_mips_at(bytes, ICON_SIZE)
}

/// Tray icons have fixed physical dimensions. Decode at the requested size on
/// the icon worker, so a native 16 px bitmap never goes through 16 → 64 → 16.
pub fn tray_mips(request: &str) -> Option<Vec<Vec<u8>>> {
    let (edge, url) = request.split_once(':')?;
    let edge = edge.parse::<u32>().ok()?;
    if edge == 0 || edge > ICON_SIZE || edge > png_max_edge(url)? {
        return None;
    }
    icon_mips_at(&picture_bytes(url)?, edge)
}

fn icon_mips_at(bytes: &[u8], edge: u32) -> Option<Vec<Vec<u8>>> {
    let mut img = image::load_from_memory(bytes).ok()?.into_rgba8();
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    // Premultiplied before filtering: transparent pixels never bleed their colour into the edge.
    premultiply(&mut img);
    let fitted = fit(img, edge, edge, FilterType::Lanczos3);
    let mut level = RgbaImage::new(ICON_SIZE, ICON_SIZE);
    image::imageops::replace(&mut level, &fitted, ((edge - fitted.width()) / 2) as i64, ((edge - fitted.height()) / 2) as i64);
    let mut mips = Vec::with_capacity(ICON_MIPS as usize);
    for _ in 0..ICON_MIPS {
        let next = half(&level);
        mips.push(level.into_raw());
        level = next;
    }
    Some(mips)
}

/// Read a tray PNG's longest edge from its IHDR without decoding the image on the UI thread.
pub fn png_max_edge(key: &str) -> Option<u32> {
    use base64::Engine;
    let prefix = key.strip_prefix("data:image/png;base64,")?.get(..32)?;
    let mut header = [0; 24];
    base64::engine::general_purpose::STANDARD.decode_slice(prefix, &mut header).ok()?;
    if header[..16] != *b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR" {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some(width.max(height))
}

/// Center the square icon layer within its slot using physical pixels. The layer already
/// contains any padding needed to preserve the bitmap's aspect ratio.
pub fn native_icon_rect(r: [f32; 4], native_edge: u32, scale: f32) -> [f32; 4] {
    let side = (r[2].min(r[3]) * scale).floor().min(native_edge.min(ICON_SIZE) as f32);
    let x = ((r[0] + r[2] / 2.0) * scale - side / 2.0).round();
    let y = ((r[1] + r[3] / 2.0) * scale - side / 2.0).round();
    [x / scale, y / scale, side / scale, side / scale]
}

// Tray and clipboard keys may contain a complete base64-encoded image.
// Keep two independently seeded fingerprints in each renderer, never the payload.
type ImageKey = [u64; 2];
const REQUEST_HISTORY: usize = 1024;
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Which icon key sits in which layer of the renderer's icon array.
pub struct Layers {
    seeds: [RandomState; 2],
    slots: HashMap<ImageKey, (u32, u64)>,
    tick: u64,
    // Pending requests and recent failures. Successful uploads leave this cache.
    asked: lru::LruCache<ImageKey, Instant>,
    cap: u32,
}

impl Default for Layers {
    fn default() -> Layers {
        Layers::with_cap(ICON_LAYERS)
    }
}

impl Layers {
    pub fn with_cap(cap: u32) -> Layers {
        // Grow on demand instead of reserving a full history for every small panel.
        Layers { seeds: Default::default(), slots: HashMap::new(), tick: 0, asked: lru::LruCache::unbounded(), cap }
    }

    fn key(&self, key: &str) -> ImageKey {
        [self.seeds[0].hash_one(key), self.seeds[1].hash_one(key)]
    }

    /// The layer of `key`, marked as just used.
    pub fn get(&mut self, key: &str) -> Option<u32> {
        self.touch(self.key(key))
    }

    fn touch(&mut self, key: ImageKey) -> Option<u32> {
        self.tick += 1;
        let tick = self.tick;
        self.slots.get_mut(&key).map(|s| {
            s.1 = tick;
            s.0
        })
    }

    /// The layer of `key`, without touching its age.
    pub fn peek(&self, key: &str) -> Option<u32> {
        self.slots.get(&self.key(key)).map(|s| s.0)
    }

    /// Suppress duplicate loads, but allow a transient failure to recover.
    pub fn should_load(&mut self, key: &str) -> bool {
        self.request_at(key, Instant::now())
    }

    fn request_at(&mut self, key: &str, now: Instant) -> bool {
        let id = self.key(key);
        if self.slots.contains_key(&id) || self.asked.get(&id).is_some_and(|at| now.saturating_duration_since(*at) < RETRY_AFTER) {
            return false;
        }
        self.asked.put(id, now);
        if self.asked.len() > REQUEST_HISTORY {
            self.asked.pop_lru();
        }
        true
    }

    /// Do not populate unrelated windows when a shared decode completes.
    pub fn wants(&self, key: &str) -> bool {
        let id = self.key(key);
        self.asked.contains(&id) || self.slots.contains_key(&id)
    }

    /// A layer for a freshly loaded `key`: a free one, else the least recently used one.
    pub fn assign(&mut self, key: &str) -> u32 {
        let id = self.key(key);
        if let Some(layer) = self.touch(id) {
            return layer;
        }
        let layer = if (self.slots.len() as u32) < self.cap {
            self.slots.len() as u32
        } else {
            let (old, (layer, _)) = self.slots.iter().min_by_key(|(_, s)| s.1).map(|(k, s)| (*k, *s)).expect("full");
            self.slots.remove(&old);
            layer
        };
        self.asked.pop(&id);
        self.slots.insert(id, (layer, self.tick));
        layer
    }
}

/// Widget pictures (album art, image frame) in the renderer's picture array: the layer of each key and the part of
/// the layer its image covers (`u0 v0 u1 v1`, aspect kept).
pub struct Pictures {
    pub layers: Layers,
    boxes: HashMap<u32, [f32; 4]>,
}

impl Default for Pictures {
    fn default() -> Pictures {
        Pictures { layers: Layers::with_cap(PICTURE_LAYERS), boxes: HashMap::new() }
    }
}

impl Pictures {
    pub fn peek(&self, key: &str) -> Option<(u32, [f32; 4])> {
        let layer = self.layers.peek(key)?;
        Some((layer, *self.boxes.get(&layer)?))
    }

    pub fn assign(&mut self, key: &str, uv: [f32; 4]) -> u32 {
        let layer = self.layers.assign(key);
        // Reusing the layer also replaces its old UV rectangle.
        self.boxes.insert(layer, uv);
        layer
    }
}

/// A picture source: `data:image/...;base64,...` (album art) or an image-frame file name (`frame-<digits>.<ext>`,
/// read from `widget_media` only).
pub fn picture_bytes(src: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    match src.strip_prefix("data:") {
        Some(rest) => base64::engine::general_purpose::STANDARD.decode(rest.split_once(',')?.1.trim()).ok(),
        None => lucent_core::storage::media::read(src).map(|(b, _)| b),
    }
}

/// Encoded image (first frame) -> one picture layer: fitted inside `PICTURE_SIZE` square, aspect kept, centred;
/// returns the mips and the box it covers.
// Animated GIFs also decode every frame (`picture_frames`); animated WebP shows its first frame only.
pub fn picture_mips(bytes: &[u8]) -> Option<(Vec<Vec<u8>>, [f32; 4])> {
    picture_mips_img(image::load_from_memory(bytes).ok()?.into_rgba8())
}

/// Frames of a widget picture GIF (each as picture mips) with its display time; None for a still or a 1-frame GIF.
// shortcut: at most PICTURE_FRAMES frames (about 350 KB each, so ~34 MB); a longer GIF loops at that frame.
pub fn picture_frames(bytes: &[u8]) -> Option<Vec<(Vec<Vec<u8>>, Duration)>> {
    if !bytes.starts_with(b"GIF8") {
        return None;
    }
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
    let mut frames: Vec<(Vec<Vec<u8>>, Duration)> = Vec::new();
    for f in decoder.into_frames().take(PICTURE_FRAMES).filter_map(Result::ok) {
        let delay = gif_delay(&f);
        let Some((mips, _)) = picture_mips_img(f.into_buffer()) else { continue };
        // All smaller levels derive from level zero. Merge an unchanged frame
        // into its predecessor so a still interval needs no upload or wake.
        if let Some((_, duration)) = frames.last_mut().filter(|(last, _)| last[0] == mips[0]) {
            *duration += delay;
        } else {
            frames.push((mips, delay));
        }
    }
    (frames.len() > 1).then_some(frames)
}

const PICTURE_FRAMES: usize = 96;

fn picture_mips_img(mut img: RgbaImage) -> Option<(Vec<Vec<u8>>, [f32; 4])> {
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    premultiply(&mut img);
    let fitted = fit(img, PICTURE_SIZE, PICTURE_SIZE, FilterType::Triangle);
    let (ox, oy) = ((PICTURE_SIZE - fitted.width()) / 2, (PICTURE_SIZE - fitted.height()) / 2);
    let mut level = RgbaImage::new(PICTURE_SIZE, PICTURE_SIZE);
    image::imageops::overlay(&mut level, &fitted, ox as i64, oy as i64);
    let s = PICTURE_SIZE as f32;
    let uv = [ox as f32 / s, oy as f32 / s, (ox + fitted.width()) as f32 / s, (oy + fitted.height()) as f32 / s];
    let mut mips = Vec::with_capacity(PICTURE_MIPS as usize);
    for _ in 0..PICTURE_MIPS {
        let next = half(&level);
        mips.push(level.into_raw());
        level = next;
    }
    Some((mips, uv))
}

/// The Start button picture: premultiplied RGBA8 frames, with each frame's display time (one frame = still).
#[derive(Clone)]
pub struct Media {
    pub w: u32,
    pub h: u32,
    /// The app and every monitor's dock share the same immutable pixel buffers.
    pub frames: Vec<(Arc<Vec<u8>>, Duration)>,
}

/// More frames than this are dropped (a long GIF at the button's size is still a few MB).
const MAX_FRAMES: usize = 400;

fn gif_delay(frame: &image::Frame) -> Duration {
    let (n, d) = frame.delay().numer_denom_ms();
    // Browsers show a 0 / 10 ms GIF delay as 100 ms.
    let ms = if d == 0 { 100 } else { n / d };
    Duration::from_millis(if ms <= 10 { 100 } else { ms as u64 })
}

/// PNG / JPG / WebP (first frame) or an animated GIF, scaled to at most `max_h` px tall.
pub fn load_media(bytes: &[u8], max_h: u32) -> Option<Media> {
    load_media_with_budget(bytes, max_h, usize::MAX)
}

/// Keep every 2^k-th frame, matching the original pairwise thinning and
/// summing delays of skipped frames. Bound retained pixels during decoding.
pub fn load_media_with_budget(bytes: &[u8], max_h: u32, budget: usize) -> Option<Media> {
    let scale = |mut img: RgbaImage| {
        premultiply(&mut img);
        let h = img.height().min(max_h).max(1);
        let w = ((img.width() as f32 * h as f32 / img.height().max(1) as f32).round() as u32).max(1);
        fit(img, w, h, FilterType::Triangle)
    };
    if !bytes.starts_with(b"GIF8") {
        let img = scale(image::load_from_memory(bytes).ok()?.into_rgba8());
        let (w, h) = img.dimensions();
        return Some(Media { w, h, frames: vec![(Arc::new(img.into_raw()), Duration::ZERO)] });
    }

    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
    let mut media = Media { w: 0, h: 0, frames: Vec::new() };
    let mut stride = 1;
    for (index, f) in decoder.into_frames().take(MAX_FRAMES).filter_map(Result::ok).enumerate() {
        let delay = gif_delay(&f);
        if index % stride != 0 {
            media.frames.last_mut()?.1 += delay;
            continue;
        }
        let img = scale(f.into_buffer());
        if index == 0 {
            (media.w, media.h) = img.dimensions();
        } else if img.dimensions() != (media.w, media.h) {
            continue;
        }
        let size = img.as_raw().len();
        media.frames.push((Arc::new(img.into_raw()), delay));
        if media.frames.len() > 1 && media.frames.len().saturating_mul(size) > budget {
            media.frames = media.frames.chunks(2).map(|c| (c[0].0.clone(), c.iter().map(|f| f.1).sum())).collect();
            stride *= 2;
        }
    }
    (!media.frames.is_empty()).then_some(media)
}

/// « Ambiance Musique »: three colours of a cover, most present first (linear 0..1 sRGB). Pixels are binned by hue
/// (12 bins) weighted by saturation x value, so a vivid accent beats a large grey area; a grey cover gives its mean.
pub fn cover_palette(image: &image::DynamicImage) -> Option<[[f32; 3]; 3]> {
    let img = image.thumbnail(32, 32).to_rgb8();
    let mut bins = [([0.0f32; 3], 0.0f32); 12];
    let (mut mean, mut n) = ([0.0f32; 3], 0.0f32);
    for px in img.pixels() {
        let [r, g, b] = px.0.map(|c| c as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        mean = [mean[0] + r, mean[1] + g, mean[2] + b];
        n += 1.0;
        let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
        let w = sat * max;
        if w < 0.08 {
            continue;
        }
        let d = max - min;
        let hue = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        let bin = &mut bins[((hue * 2.0) as usize).min(11)];
        bin.0 = [bin.0[0] + r * w, bin.0[1] + g * w, bin.0[2] + b * w];
        bin.1 += w;
    }
    if n == 0.0 {
        return None;
    }
    let mean = mean.map(|c| c / n);
    let mut ranked: Vec<[f32; 3]> = {
        let mut b: Vec<_> = bins.iter().filter(|b| b.1 > 0.0).collect();
        b.sort_by(|a, c| c.1.total_cmp(&a.1));
        b.iter().map(|(sum, w)| sum.map(|c| c / w)).collect()
    };
    while ranked.len() < 3 {
        ranked.push(ranked.first().copied().unwrap_or(mean));
    }
    Some([ranked[0], ranked[1], ranked[2]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_picture_frames_share_their_predecessors_display_time() {
        use image::{Delay, Frame, Rgba, codecs::gif::GifEncoder};
        let mut bytes = vec![];
        GifEncoder::new(&mut bytes).encode_frames([0, 0, 255].map(|r| {
            let img = RgbaImage::from_pixel(2, 2, Rgba([r, 0, 0, 255]));
            Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(30, 1))
        })).unwrap();
        let frames = picture_frames(&bytes).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].1, Duration::from_millis(60));
        assert_eq!(frames[1].1, Duration::from_millis(30));
    }

    #[test]
    fn tray_mips_preserve_thin_strokes_and_leave_unused_texels_clear() {
        use base64::Engine;
        for edge in [16, 20, 24, 32] {
            let img = RgbaImage::from_fn(edge, edge - 4, |x, _| {
                image::Rgba(if x % 2 == 0 { [255, 0, 0, 128] } else { [0, 0, 0, 0] })
            });
            let mut png = Vec::new();
            img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
            let mips = tray_mips(&format!("{edge}:{url}")).unwrap();
            let level = RgbaImage::from_raw(ICON_SIZE, ICON_SIZE, mips[0].clone()).unwrap();
            for (x, y, p) in level.enumerate_pixels() {
                let stroke = x < edge && x % 2 == 0 && (2..edge - 2).contains(&y);
                assert_eq!(p.0, if stroke { [128, 0, 0, 128] } else { [0; 4] });
            }
            assert!(tray_mips(&format!("{}:{url}", edge + 1)).is_none());
            assert!(tray_mips(&format!("0:{url}")).is_none());
        }
    }

    #[test]
    fn tray_icon_cap_uses_the_source_bitmap_at_the_monitors_dpi() {
        use base64::Engine;
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png(16, 12, [12, 34, 56, 255])));
        let native = png_max_edge(&url).unwrap();
        assert_eq!(native, 16);
        assert_eq!(png_max_edge("data:image/png;base64,a"), None);
        assert_eq!(native_icon_rect([0.0, 0.0, 22.0, 22.0], native, 1.0), [3.0, 3.0, 16.0, 16.0]);
        let hi_dpi = native_icon_rect([0.0, 0.0, 22.0, 22.0], native, 1.5);
        assert_eq!(hi_dpi.map(|v| v * 1.5), [9.0, 9.0, 16.0, 16.0]);
        assert_eq!(native_icon_rect([0.0, 0.0, 22.0, 22.0], 32, 1.0), [0.0, 0.0, 22.0, 22.0]);
        assert_eq!(native_icon_rect([0.0, 0.0, 40.0, 40.0], 256, 2.0), [4.0, 4.0, 32.0, 32.0]);
    }

    #[test]
    fn a_cover_palette_puts_its_vivid_colour_first() {
        // Mostly grey with a red band: red leads, grey never wins over a colour.
        let mut img = RgbaImage::from_pixel(40, 40, image::Rgba([128, 128, 128, 255]));
        for y in 0..10 {
            for x in 0..40 {
                img.put_pixel(x, y, image::Rgba([220, 30, 30, 255]));
            }
        }
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        let p = cover_palette(&image::load_from_memory(&bytes).unwrap()).expect("palette");
        assert!(p[0][0] > 0.7 && p[0][1] < 0.3, "{p:?}");
        // All grey: the mean colour three times.
        let grey = cover_palette(&image::load_from_memory(&png(8, 8, [100, 100, 100, 255])).unwrap()).expect("palette");
        assert!((grey[0][0] - 100.0 / 255.0).abs() < 0.02 && grey[0] == grey[2]);
    }

    fn png(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        RgbaImage::from_pixel(w, h, image::Rgba(px)).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn icons_become_a_premultiplied_mip_chain() {
        // Half-transparent red, 32x16: fitted to 64x32 in the middle of the square.
        let mips = icon_mips(&png(32, 16, [255, 0, 0, 128])).expect("decoded");
        assert_eq!(mips.len(), ICON_MIPS as usize);
        for (k, m) in mips.iter().enumerate() {
            let edge = (ICON_SIZE >> k).max(1) as usize;
            assert_eq!(m.len(), edge * edge * 4);
        }
        let at = |x: usize, y: usize| &mips[0][(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(32, 32), [128, 0, 0, 128], "premultiplied");
        assert_eq!(at(32, 4), [0, 0, 0, 0], "letterboxed");
        // The 1 px level averages the whole square: half of it is covered.
        assert_eq!(mips[6], [64, 0, 0, 64]);
        assert!(icon_mips(b"not an image").is_none());
    }

    #[test]
    fn failed_image_requests_are_bounded_and_retry_without_duplicate_loads() {
        let mut layers = Layers::default();
        let now = Instant::now();
        for n in 0..REQUEST_HISTORY * 2 {
            let key = format!("data:image/png;base64,{}{n}", "a".repeat(4096));
            assert!(layers.request_at(&key, now));
            assert!(!layers.request_at(&key, now));
        }
        assert_eq!(layers.asked.len(), REQUEST_HISTORY);
        assert!(layers.request_at("broken", now));
        assert!(!layers.request_at("broken", now + RETRY_AFTER - Duration::from_millis(1)));
        assert!(layers.request_at("broken", now + RETRY_AFTER));
        let layer = layers.assign("broken");
        assert!(!layers.request_at("broken", now + RETRY_AFTER * 2));
        assert_eq!(layers.peek("broken"), Some(layer));
    }

    #[test]
    fn picture_replacement_reuses_only_its_own_rectangle() {
        let mut p = Pictures { layers: Layers::with_cap(1), boxes: HashMap::new() };
        let old = p.assign("old", [1.0; 4]);
        let uv = [0.0, 0.1, 1.0, 0.8];
        assert_eq!(p.assign("new", uv), old);
        assert!(p.peek("old").is_none());
        assert_eq!(p.peek("new"), Some((old, uv)));
    }

    #[test]
    fn repeated_uploads_keep_the_same_layer_and_do_not_evict_a_neighbour() {
        let mut layers = Layers::with_cap(2);
        assert!(layers.should_load("requested"));
        assert!(layers.wants("requested"));
        assert!(!layers.wants("unrelated"));
        let a = layers.assign("requested");
        assert!(layers.asked.is_empty());
        assert!(layers.wants("requested"));
        assert_eq!(layers.assign("requested"), a);
        let b = layers.assign("neighbour");
        assert_ne!(a, b);
        assert_eq!(layers.assign("requested"), a);
        assert_eq!(layers.peek("neighbour"), Some(b));
        assert_eq!(layers.assign("new"), b);
        assert!(!layers.wants("neighbour"));
    }

    #[test]
    fn layers_are_reused_least_recently_used_first() {
        let mut l = Layers::default();
        assert!(l.should_load("a") && !l.should_load("a"));
        for i in 0..ICON_LAYERS {
            assert_eq!(l.assign(&format!("k{i}")), i);
        }
        l.get("k0");
        // k1 is now the oldest: its layer goes to the newcomer, and k1 may be loaded again.
        assert_eq!(l.assign("new"), 1);
        assert!(l.get("k1").is_none() && l.should_load("k1"));
        assert_eq!(l.get("k0"), Some(0));
    }

    #[test]
    fn pictures_keep_their_aspect_and_sources_are_checked() {
        let (mips, uv) = picture_mips(&png(40, 20, [0, 0, 255, 255])).expect("decoded");
        assert_eq!(mips.len(), PICTURE_MIPS as usize);
        assert_eq!(uv, [0.0, 0.25, 1.0, 0.75]);
        use base64::Engine;
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png(2, 2, [1, 2, 3, 255])));
        assert!(picture_bytes(&url).is_some_and(|b| picture_mips(&b).is_some()));
        assert!(picture_bytes("../lucent.db").is_none());
        let mut p = Pictures::default();
        for i in 0..PICTURE_LAYERS + 1 {
            p.assign(&format!("p{i}"), [0.0, 0.0, 1.0, 1.0]);
        }
        assert_eq!(p.boxes.len(), PICTURE_LAYERS as usize, "an evicted picture drops its box");
    }

    #[test]
    fn a_still_picture_is_one_frame_at_most_max_h_tall() {
        let m = load_media(&png(400, 200, [10, 20, 30, 255]), 64).expect("decoded");
        assert_eq!((m.w, m.h, m.frames.len()), (128, 64, 1));
        assert_eq!(&m.frames[0].0[..4], [10, 20, 30, 255]);
        let second_monitor = m.clone();
        assert!(Arc::ptr_eq(&m.frames[0].0, &second_monitor.frames[0].0));
    }
}
