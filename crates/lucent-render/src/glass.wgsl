// WGSL port of src/components/LiquidGlassCanvas.tsx (WebGL2). Same passes, same constants:
//   fs_down / fs_up   dual-Kawase pyramid (the BGRA swizzle is gone: a Bgra8Unorm texture samples as RGBA)
//   fs_gauss          separable 1 + 2x12 tap Gaussian at half resolution
//   fs_composite      the deformed capsule SDF: meniscus refraction, prism rim, droplet, Fresnel, veil, shadow
// Every texture is non-sRGB, so all maths runs on gamma-encoded values exactly like the WebGL canvas.
// Orientation: `uv` is top-left origin (wgpu). The composite flips it to GL's bottom-left `uv_gl` so `p.y`
// still points up (top lip, sheen, drop shadow below); the texture side of that flip is folded into
// `inner` (its y scale is negative), so `frost(uv)` / `clear(uv)` read the same texels as WebGL did.

struct VsOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

// One oversized triangle covering clip space.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: VsOut;
    o.pos = vec4f(p, 0.0, 1.0);
    o.uv = vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return o;
}

// ------------------------------------------------------------------ blur passes

struct BlurU {
    halfpixel: vec2f, // 0.5 / input size
    offset: f32,      // Kawase offset in half texels
    sigma: f32,       // Gaussian sigma in taps
    dir: vec2f,       // Gaussian texel step along one axis
    _pad: vec2f,
}

@group(0) @binding(0) var t_in: texture_2d<f32>;
@group(0) @binding(1) var s_lin: sampler;
@group(0) @binding(2) var<uniform> bu: BlurU;

fn tap(uv: vec2f) -> vec4f {
    return textureSampleLevel(t_in, s_lin, uv, 0.0);
}

@fragment
fn fs_down(v: VsOut) -> @location(0) vec4f {
    let hp = bu.halfpixel * bu.offset;
    var sum = tap(v.uv) * 4.0;
    sum += tap(v.uv - hp);
    sum += tap(v.uv + hp);
    sum += tap(v.uv + vec2f(hp.x, -hp.y));
    sum += tap(v.uv - vec2f(hp.x, -hp.y));
    return vec4f(sum.rgb / 8.0, 1.0);
}

@fragment
fn fs_up(v: VsOut) -> @location(0) vec4f {
    let hp = bu.halfpixel * bu.offset;
    var sum = tap(v.uv + vec2f(-hp.x * 2.0, 0.0));
    sum += tap(v.uv + vec2f(-hp.x, hp.y)) * 2.0;
    sum += tap(v.uv + vec2f(0.0, hp.y * 2.0));
    sum += tap(v.uv + vec2f(hp.x, hp.y)) * 2.0;
    sum += tap(v.uv + vec2f(hp.x * 2.0, 0.0));
    sum += tap(v.uv + vec2f(hp.x, -hp.y)) * 2.0;
    sum += tap(v.uv + vec2f(0.0, -hp.y * 2.0));
    sum += tap(v.uv + vec2f(-hp.x, -hp.y)) * 2.0;
    return sum / 12.0;
}

@fragment
fn fs_gauss(v: VsOut) -> @location(0) vec4f {
    var sum = tap(v.uv);
    var wsum = 1.0;
    let k = -0.5 / (bu.sigma * bu.sigma);
    for (var i = 1; i <= 12; i++) {
        let x = f32(i);
        let w = exp(k * x * x);
        sum += (tap(v.uv + bu.dir * x) + tap(v.uv - bu.dir * x)) * w;
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

// ------------------------------------------------------------------ composite

struct CompU {
    size: vec2f,  // canvas size in device px
    edge_light: f32, // bass energy collected outside the dock rim
    bass_progress: f32,
    inner: vec4f, // pill rect inside the captured frame: xy = offset, zw = scale (uv; y scale negative)
    tint: vec4f,  // veil colour + base opacity
    body: vec4f,  // rgb = solid theme surface, w = pure (1 = flat body)
    amb0: vec3f,  // live ambient palette (rgb), [0] tints highlights
    gap_progress: f32,
    amb1: vec3f,
    gap_strength: f32,
    amb2: vec4f, // RGB and music wave entrance progress
    p0: vec4f,    // radius, dpr, refract, clarity
    p1: vec4f,    // rim, vibrancy, lum, hoverActive
    p2: vec4f,    // hoverX, hoverY, hoverVel, hoverRadius
    p3: vec4f,    // edgeDir, ambientMix, tintFill, music wave amplitude
    geo: vec4f,   // pill half extents (device px), pill centre minus the clipped viewport's centre (GL px)
    blob: vec4f,  // metaball centre from the pill centre (GL px), radius, smooth-union width; r = 0: none
    fx: vec4f,    // opacity, hollow (1 = hairline only, « Transparent »), drop half-width, music wave phase
    caption: vec4f, // caption or group centre relative to the dock (GL px), half extents
    lyric_fx: vec4f, // caption opacity, join (0 none, 1 neck, 2 group), side dock, bass light strength
}

@group(0) @binding(0) var t_blur: texture_2d<f32>;  // frosted desktop
@group(0) @binding(1) var t_sharp: texture_2d<f32>; // first pyramid level: barely blurred, seen through the rim
@group(0) @binding(2) var s_comp: sampler;
@group(0) @binding(3) var<uniform> cu: CompU;

fn u_radius() -> f32 { return cu.p0.x; }
fn u_dpr() -> f32 { return cu.p0.y; }
fn u_refract() -> f32 { return cu.p0.z; }
fn u_clarity() -> f32 { return cu.p0.w; }
fn u_rim() -> f32 { return cu.p1.x; }
fn u_vibrancy() -> f32 { return cu.p1.y; }
fn u_lum() -> f32 { return cu.p1.z; }
fn u_hoverActive() -> f32 { return cu.p1.w; }
fn u_hoverX() -> f32 { return cu.p2.x; }
fn u_hoverY() -> f32 { return cu.p2.y; }
fn u_hoverVel() -> f32 { return cu.p2.z; }
fn u_hoverRadius() -> f32 { return cu.p2.w; }
fn u_edgeDir() -> f32 { return cu.p3.x; }
fn u_ambientMix() -> f32 { return cu.p3.y; }
fn u_tintFill() -> f32 { return cu.p3.z; }

// GLSL pow(0, y) is 0 in practice; WGSL leaves it to exp2(y * log2(x)), so keep the base positive.
fn pw(x: f32, y: f32) -> f32 {
    return pow(max(x, 1e-6), y);
}

// One layer of the music tint (ellipse 42% x 150% of the resting pill, clear at 72%).
fn ambLayer(uv: vec2f, cx: f32, k: f32) -> f32 {
    return k * max(0.0, 1.0 - length((uv - vec2f(cx, 0.5)) / vec2f(0.42, 1.5)) / 0.72);
}

fn sdRoundedBox(p: vec2f, b: vec2f, r: f32) -> f32 {
    // Apple continuous corner (squircle): a superellipse (n = 5) over 1.528 r instead of a circle over r, easing back
    // to a circle as the shape becomes a pill (no room for the longer corner).
    let m = min(b.x, b.y);
    let t = clamp((m - r) / max(0.528 * r, 1e-4), 0.0, 1.0);
    let n = 2.0 + 3.0 * t;
    let k = r * (1.0 + 0.528 * t);
    let q = abs(p) - b + k;
    let a = max(q, vec2f(0.0)) / max(k, 1e-4);
    let corner = k * pow(pow(a.x, n) + pow(a.y, n) + 1e-12, 1.0 / n);
    return select(length(max(q, vec2f(0.0))), corner, k > 1e-3) + min(max(q.x, q.y), 0.0) - k;
}

// Pill-space uv -> captured-frame uv (the frame has a capture margin around the pill).
fn frost(uv: vec2f) -> vec3f { return textureSampleLevel(t_blur, s_comp, cu.inner.xy + uv * cu.inner.zw, 0.0).rgb; }
fn clearTex(uv: vec2f) -> vec3f { return textureSampleLevel(t_sharp, s_comp, cu.inner.xy + uv * cu.inner.zw, 0.0).rgb; }

fn sigma() -> f32 { return max(u_hoverRadius(), 1.0); }
// Cursor x in canvas-centred device px.
fn cursorX() -> f32 { return u_hoverX() - cu.geo.x; }

// Outward swell of the rim (device px): Gaussian droplet minus a wider Gaussian (capillary pinches);
// the motion leans it.
fn dropletPx(x: f32) -> f32 {
    let dx = x - cursorX();
    let lean = clamp(u_hoverVel() / 1400.0, -1.0, 1.0);
    // Clamped: D3D's tanh is (e^2x - 1) / (e^2x + 1), NaN past x ≈ 44 (inf / inf). A droplet resting far from a
    // column (no cursor yet: x = -10065) made the whole capsule SDF NaN and painted the pad as a solid band.
    let R = sigma() * (1.0 - 0.3 * lean * tanh(clamp(1.5 * dx / sigma(), -8.0, 8.0)));
    let u2 = dx * dx / (R * R);
    return u_hoverActive() * u_dpr() * (13.71 * exp(-0.5 * u2) - 5.21 * exp(-0.125 * u2));
}

// Shared by the dock silhouette and the light reflected on the facing caption rim.
fn musicCrest(x: f32) -> f32 {
    let dpr = u_dpr();
    let ph = cu.fx.w;
    // Mirrored from the centre like an audio waveform: tallest in the middle, spiky crests falling off to the ends.
    // Smooth |x| (rounded over ~40 px): a plain abs made a sharp kink, a spike, right in the middle.
    let ax = sqrt(x * x / (dpr * dpr) + 1600.0);
    // Wide, soft crests (smooth sines, no cusps): a relaxed swell rather than a tight comb.
    let w1 = 0.5 + 0.5 * sin(ax / 30.0 - 2.3 * ph);
    let w2 = 0.5 + 0.5 * sin(ax / 62.0 + 1.1 * ph);
    return 0.6 * w1 * w1 + 0.4 * w2;
}

// The music wave along the whole capsule. Faded over the rounded ends.
fn wavePx(x: f32, hp: vec2f) -> f32 {
    let amp = cu.p3.w;
    if (amp <= 0.0) {
        return 0.0;
    }
    let dpr = u_dpr();
    let spikes = musicCrest(x);
    let env = 0.15 + 0.85 * exp(-pow(abs(x) / (0.38 * hp.x), 2.0));
    let ends = smoothstep(hp.x, hp.x - 1.5 * hp.y, abs(x));
    // Levels off at 18 px: the window has 23 px of room above the glass, and a louder song was cut flat at its top.
    let raw = amp * 30.0 * spikes * env * ends;
    // Raise the centre first. Applying this after tanh also keeps a loud
    // opening beat at maximum sensitivity from jumping to the height limit.
    let delay = 0.26 * clamp(abs(x) / max(hp.x, 1.0), 0.0, 1.0);
    let rise = smoothstep(delay, 0.74 + delay, cu.amb2.w);
    return rise * dpr * 18.0 * tanh(clamp(raw / 18.0, 0.0, 8.0));
}

// Keep both the cursor and strong beats away from visible text. Release the
// wave only at the transparent end of a fade, when the lettering is gone.
fn leaveCaptionRoom(x: f32, hp: vec2f, swell: f32) -> f32 {
    if (cu.lyric_fx.x <= 0.0 || cu.lyric_fx.z > 0.5) {
        return swell;
    }
    let dpr = u_dpr();
    let gap = abs(cu.caption.y) - cu.caption.w - hp.y;
    let limit = max(gap - 8.0 * dpr, dpr);
    let span = abs(x - cu.caption.x) - cu.caption.z;
    let mask = 1.0 - smoothstep(0.0, 40.0 * dpr, span);
    let capped = limit * tanh(clamp(swell / limit, -12.0, 12.0));
    // Give the rising surface room gradually, without flattening a crest on its first frame.
    let room = smoothstep(-10.0 * dpr, 3.0 * dpr, gap);
    return mix(swell, capped, room * mask * smoothstep(0.0, 0.08, cu.lyric_fx.x));
}

// The capsule deformed by the droplet and the music wave. hp = resting half extents.
fn sdPill(p: vec2f, hp: vec2f, r: f32) -> f32 {
    let b = leaveCaptionRoom(p.x, hp, dropletPx(p.x) + wavePx(p.x, hp));
    let riding = smoothstep(0.1, 0.9, -u_hoverY());
    let bc = b * (1.0 - 0.25 * riding);
    let be = b * 0.32 * riding;
    let bTop = select(be, bc, u_edgeDir() > 0.0);
    let bBot = select(bc, be, u_edgeDir() > 0.0);
    let cx = cursorX();
    let reach = 2.5 * sigma();
    let sR = u_hoverActive() * 3.0 * u_dpr() * smoothstep(hp.x - reach, hp.x, cx);
    let sL = u_hoverActive() * 3.0 * u_dpr() * smoothstep(hp.x - reach, hp.x, -cx);
    let hb = vec2f(hp.x + 0.5 * (sL + sR), hp.y + 0.5 * (bTop + bBot));
    let c = vec2f(0.5 * (sR - sL), 0.5 * (bTop - bBot));
    return sdRoundedBox(p - c, hb, clamp(r + 0.5 * (bTop + bBot), 0.0, hb.y));
}

// Polynomial smooth minimum (Quilez): the neck between the capsule and a widget drop pulled off / merged back.
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / max(k, 1e-4), 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

// Unit vector from the dock towards the screen interior, in the shader's y-up coordinates.
fn captionDirection() -> vec2f {
    return select(vec2f(0.0, u_edgeDir()), vec2f(-u_edgeDir(), 0.0), cu.lyric_fx.z > 0.5);
}

// Intersection of two half-planes, with a circular fillet at the outside corner.
fn roundCorner(a: f32, b: f32, radius: f32) -> f32 {
    let q = vec2f(a, b) + radius;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// Each end has its own clearance. If the panel overhangs a short dock the
// shoulder turns the other way. Flush ends become a single straight side.
fn groupShoulder(edge: vec2f, y: f32, depth: vec2f, radii: vec2f) -> f32 {
    let overhang = edge.x > edge.y;
    let room = abs(edge.x - edge.y);
    let outer = min(select(radii.x, radii.y, overhang), 0.42 * room);
    let free = depth - radii;
    let bend = min(min(42.0 * u_dpr(), room - outer), select(free.y, free.x, overhang));
    let ledge = roundCorner(min(edge.x, edge.y), select(y, -y, overhang), outer);
    return smin(ledge, max(edge.x, edge.y), bend);
}

// Work along the bar and towards the screen interior. Only evaluate the
// outside contour: a union of two touching rounded boxes would leave a
// second refractive rim across the icon row at their shared edge.
fn sdAppGroup(p: vec2f, hp: vec2f, dock: f32) -> f32 {
    let dir = captionDirection();
    let tangent = abs(dir.yx);
    let x = vec2f(dot(p, tangent), dot(p - cu.caption.xy, tangent));
    let widths = vec2f(dot(hp, tangent), dot(cu.caption.zw, tangent));
    let span = abs(x.y) - widths.y;
    // Let the droplet and the waves carry on beyond the shoulders.
    let weight = smoothstep(44.0 * u_dpr(), 108.0 * u_dpr(), span);
    if (weight >= 1.0) {
        return dock;
    }
    let base = dot(hp, abs(dir));
    let y = dot(p, dir) - base;
    let height = max(0.0, dot(cu.caption.xy, dir) + dot(cu.caption.zw, abs(dir)) - base);
    let depth = vec2f(2.0 * base, height);
    let radii = min(vec2f(u_radius()), min(widths, depth * 0.5));
    let left = groupShoulder(-x - widths, y, depth, radii);
    let right = groupShoulder(x - widths, y, depth, radii);
    let top = roundCorner(max(left, right), y - height, radii.y);
    let outline = roundCorner(top, -y - depth.x, radii.x);
    // Let an existing crest settle into the rising panel and emerge again
    // on close. A wave must never cut into the new area behind the icons.
    let opened = smoothstep(0.0, 42.0 * u_dpr(), height);
    return mix(mix(min(dock, outline), outline, opened), dock, weight);
}

fn sdShape(p: vec2f, hp: vec2f, r: f32) -> f32 {
    var d = sdPill(p, hp, r);
    if (cu.lyric_fx.y > 1.5) {
        d = sdAppGroup(p, hp, d);
    } else if (cu.lyric_fx.y > 0.0 && cu.lyric_fx.x > 0.0) {
        let dir = captionDirection();
        let tangent = abs(dir.yx);
        let local = p - cu.caption.xy;
        let half = cu.caption.zw;
        let cap = sdRoundedBox(local, half, min(u_radius(), min(half.x, half.y)));
        let base = dot(hp, abs(dir));
        let gap = dot(cu.caption.xy, dir) - dot(half, abs(dir)) - base;
        // Union with a short rounded neck. The outer contour supplies the normal for
        // refraction, shadow and the transparent theme's continuous hairline.
        let neck = min(19.0 * u_dpr(), 0.54 * dot(half, tangent));
        let k = mix(9.0 * u_dpr(), min(12.0 * u_dpr(), max(gap, 0.0) * 0.55), smoothstep(0.0, 14.0 * u_dpr(), gap));
        let q = vec2f(dot(local, tangent), dot(p, dir) - base - gap * 0.5);
        // Keep the neck buried while the first bead is still inside the bar.
        let overlap = min(16.0 * u_dpr(), min(base, dot(half, abs(dir))));
        let linkSize = vec2f(neck, max(0.0, gap) * 0.5 + overlap);
        let neckShape = sdRoundedBox(q, linkSize, min(k * 0.45, min(neck, overlap)));
        let close = 1.0 - cu.lyric_fx.y;
        let pinch = close * (neck + k * 1.5) * (1.0 - 0.30 * smoothstep(0.0, max(1.0, gap * 0.5), abs(q.y)));
        let link = neckShape + pinch + (neck + k) * (1.0 - smoothstep(-6.0 * u_dpr(), 4.0 * u_dpr(), gap));
        d = smin(smin(d, link, k), cap, k);
    }
    if (cu.blob.z <= 0.0) {
        return d;
    }
    let drop = sdRoundedBox(p - cu.blob.xy, vec2f(cu.blob.z + cu.fx.z, cu.blob.z), cu.blob.z);
    return smin(d, drop, cu.blob.w);
}

const BASS_RIM_CORE: f32 = 0.50;
const BASS_RIM_GLOW: f32 = 0.09;
const GAP_LIGHT_PEAK: f32 = 0.80 * (BASS_RIM_CORE + BASS_RIM_GLOW);

// Travel from the facing caption edge to the actual, animated dock outline.
// The outline determines travel distance. The full glass shape masks the light at composition.
fn gapLight(p: vec2f, hp: vec2f, radius: f32) -> f32 {
    let dir = captionDirection();
    let tangent = abs(dir.yx);
    let local = p - cu.caption.xy;
    let half = cu.caption.zw;
    let dpr = u_dpr();
    let x = dot(local, tangent) / max(1.0, 1.2 * dot(half, tangent));
    let fromEdge = (-dot(local, dir) - dot(half, abs(dir))) / dpr;
    let toward = (dot(p, dir) - dot(hp, abs(dir))) / dpr;
    if (abs(x) >= 1.0 || fromEdge < 0.0 || toward <= 1.0) {
        return 0.0;
    }
    let remaining = sdPill(p, hp, radius) / dpr;
    if (remaining <= 1.0) {
        return 0.0;
    }
    let source = sdRoundedBox(local, half, min(u_radius(), min(half.x, half.y))) / dpr;
    let t = cu.gap_progress;
    // The middle lands first. The wave narrows as it reaches the moving edge.
    let travel = clamp((t - 0.09 * x * x) / 0.73, 0.0, 1.0);
    let progress = travel * (1.55 - 0.55 * travel);
    let delta = mix(source, 2.0 - remaining, progress);
    let width = mix(clamp(0.17 * (fromEdge + remaining), 1.8, 4.0), 1.15, smoothstep(0.46, 1.0, travel));
    let front = exp(-delta * delta / (width * width));
    let glow = exp(-abs(delta) / (1.65 * width));
    let envelope = smoothstep(0.0, 0.14, t) * (1.0 - smoothstep(0.48, 1.0, t));
    let span = 1.0 - smoothstep(0.59, 1.0, abs(x));
    let drift = x - mix(-0.15, 0.36, t);
    let focus = 0.55 + 0.45 * exp(-4.5 * drift * drift);
    let mask = smoothstep(1.0, 2.0, remaining) * smoothstep(0.0, 1.0, fromEdge)
             * smoothstep(2.0, 7.0, fromEdge + remaining) * smoothstep(1.0, 2.0, toward);
    let incoming = cu.gap_strength * envelope * focus * mix(glow, front, 0.74);
    // Gather the arriving light into a fine line and a wider, softer penumbra.
    // The residue follows the deformed glass even after the travelling pulse ends.
    let charge = cu.edge_light;
    let offset = max(0.0, remaining - 2.0);
    let core = exp(-offset * offset / (0.65 + charge));
    let haze = exp(-offset / (2.1 + 2.6 * charge));
    let deposit = charge * (0.74 * core + 0.26 * haze) * (1.0 - smoothstep(0.20, 1.0, abs(x)) * 0.30);
    let intensity = incoming + (1.0 - incoming) * deposit;
    return GAP_LIGHT_PEAK * cu.lyric_fx.x * span * mask * intensity;
}

@fragment
fn fs_composite(v: VsOut) -> @location(0) vec4f {
    let uv_gl = vec2f(v.uv.x, 1.0 - v.uv.y);
    let dpr = u_dpr();
    let half_size = cu.size * 0.5;
    let hp = cu.geo.xy;
    let pill_size = hp * 2.0;
    let p = uv_gl * cu.size - half_size - cu.geo.zw;
    // Beside a tall dock a long line can widen the viewport considerably. Skip
    // empty corners beyond both shadows, leaving headroom for widget drops.
    if (cu.lyric_fx.y > 0.0 && cu.lyric_fx.z > 0.5 && cu.blob.z <= 0.0) {
        let margin = select(24.0, 36.0, cu.lyric_fx.y > 1.5) * dpr;
        if (abs(p.x) > hp.x + margin && abs(p.y - cu.caption.y) > cu.caption.w + margin) {
            return vec4f(0.0);
        }
    }
    let r = min(u_radius(), min(hp.x, hp.y));
    let d = sdShape(p, hp, r);
    // Near a widget drop the glass turns thick crystal, like the reference: deep lens, wide prism, bright rim.
    let dd = sdRoundedBox(p - cu.blob.xy, vec2f(cu.blob.z + cu.fx.z, cu.blob.z), cu.blob.z);
    let dropW = step(0.001, cu.blob.z) * (1.0 - smoothstep(0.0, 14.0 * dpr, dd));

    // Outward unit normal from the SDF gradient (follows the droplet's curve).
    let e = vec2f(1.0, 0.0);
    var n = vec2f(sdShape(p + e.xy, hp, r) - sdShape(p - e.xy, hp, r), sdShape(p + e.yx, hp, r) - sdShape(p - e.yx, hp, r));
    n = normalize(n + vec2f(1e-6));

    let dxc = p.x - cursorX();
    // Keep the dock's moving lens local to its row even below an open group.
    let hover = u_hoverActive() * select(1.0, 1.0 - smoothstep(0.0, 12.0 * dpr, abs(p.y) - hp.y), cu.lyric_fx.y > 1.5);
    let prox = hover * exp(-0.5 * dxc * dxc / (sigma() * sigma()));
    let puv = (p + hp) / pill_size;

    // Curved meniscus: glass height rises from 0 at the rim to 1 on the flat, 26px in.
    let s = clamp(-d / (26.0 * dpr * (1.0 + 0.5 * dropW)), 0.0, 1.0);
    let h = sqrt(max(0.0, 1.0 - (1.0 - s) * (1.0 - s)));
    // At a joined surface the distance gradient can flip inside the neck.
    // Let the bevel settle before reaching that medial axis.
    let rimF = (1.0 - h) * select(1.0, smoothstep(-13.0 * dpr, -5.0 * dpr, d), cu.lyric_fx.y > 0.0);
    let bend = pw(rimF, 1.85);

    // Rays through the tilted rim bend inward, so the rim shows the desktop further inside.
    var uv = puv - n * bend * max(u_refract(), 14.0 * dpr * dropW) * (1.0 + 0.35 * prox + 1.6 * dropW) / pill_size;
    let dropC = (cu.blob.xy + hp) / pill_size;
    uv = dropC + (uv - dropC) * (1.0 - 0.22 * dropW * h);

    // Liquid lens under the cursor: radial magnification toward the droplet centre.
    let lensCenter = vec2f(u_hoverX() / pill_size.x, 0.5);
    let toC = uv - lensCenter;
    let lens = 0.12 * prox * (1.0 - 0.5 * clamp(length(toC * vec2f(pill_size.x / pill_size.y, 1.0)) * 0.5, 0.0, 1.0));
    uv = lensCenter + toC * (1.0 - lens);

    // Prism rim: R and B pulled apart along the normal, outermost 3px bevel only, none under the droplet.
    let bevel2 = smoothstep(-mix(3.0, 12.0, dropW) * dpr, 0.0, d);
    let disp = n * mix(0.0018 * (1.0 - prox), 0.009, dropW) * bevel2 * vec2f(1.0, pill_size.x / pill_size.y);
    let centreSharp = 0.55 * (1.0 - smoothstep(0.4, 0.8, u_lum()));
    let sharpMix = u_clarity() * mix(centreSharp, 1.0, pw(rimF, 0.8));
    var col: vec3f;
    col.r = mix(frost(uv + disp).r, clearTex(uv + disp).r, sharpMix);
    col.g = mix(frost(uv).g, clearTex(uv).g, sharpMix);
    col.b = mix(frost(uv - disp).b, clearTex(uv - disp).b, sharpMix);

    // Vibrancy: luminance-preserving saturation boost.
    let luma = dot(col, vec3f(0.2126, 0.7152, 0.0722));
    col = max(mix(vec3f(luma), col, u_vibrancy()), vec3f(0.0));

    // Adaptive veil from the scene luminance, then a faint white lift.
    let veil = clamp(0.26 * cu.tint.a + 0.07 * smoothstep(0.35, 0.95, u_lum()) + 0.04 * smoothstep(0.55, 0.98, luma), 0.0, 0.9);
    col = mix(col, cu.tint.rgb, veil);
    col = mix(col, vec3f(1.0), 0.02 + 0.2 * cu.tint.a);

    // Chosen glass tint sweeping left -> right across the palette.
    let sweep = mix(mix(cu.amb0.rgb, cu.amb1.rgb, clamp(puv.x * 2.0, 0.0, 1.0)), cu.amb2.rgb, clamp(puv.x * 2.0 - 1.0, 0.0, 1.0));
    // On clear glass the first colour blooms from the centre with the wave.
    // Preserve the exact resting tint and full cover colours at either endpoint.
    let mixAmount = u_ambientMix();
    let spread = select(0.0, mixAmount * (1.0 - mixAmount) * (0.70 - 1.4 * min(1.0, abs(puv.x * 2.0 - 1.0))), u_tintFill() == mixAmount);
    let ambience = mixAmount + spread;
    col = mix(col, mix(col * sweep * 1.7, sweep, 0.5), 0.6 * (u_tintFill() + spread));

    // Soft inner ambient shadow, heavier along the bottom.
    let innerSh = smoothstep(-16.0 * dpr, 0.0, d);
    col *= 1.0 - 0.07 * innerSh * innerSh * (0.55 + 0.45 * clamp(-n.y, 0.0, 1.0));

    let amb = cu.amb0.rgb;
    let hl = mix(vec3f(1.0), amb, 0.62 * ambience);
    col += amb * pw(rimF, 2.0) * 0.14 * ambience;

    let top = smoothstep(0.0, 0.95, n.y);
    let bottom = smoothstep(0.25, 0.9, -n.y);
    // Layer 1: crisp 1px Fresnel edge, brightest on top.
    let fresnel = smoothstep(-1.0 * dpr, 0.0, d) * (1.0 - smoothstep(0.0, 0.6 * dpr, d));
    col = mix(col, hl, min(fresnel * max(u_rim(), dropW) * (0.18 + 0.34 * top + 0.12 * bottom) * (1.0 + 1.6 * dropW), 1.0));
    // Definition line just inside the rim, only over bright desktops.
    let defLine = smoothstep(-2.4 * dpr, -1.6 * dpr, d) * (1.0 - smoothstep(-1.2 * dpr, -0.8 * dpr, d));
    col *= 1.0 - defLine * 0.2 * smoothstep(0.45, 0.95, u_lum()) * step(0.001, u_rim());
    // Layer 2: thick-glass top lip lit from above.
    col = mix(col, hl, pw(rimF, 1.3) * top * (1.0 - fresnel) * 0.34 * u_rim());
    // Polished sheen over the upper glass.
    col = mix(col, hl, smoothstep(0.05, 1.0, p.y / hp.y) * (1.0 - fresnel) * 0.11 * u_rim());
    // Caustic along the bottom inside edge.
    col = mix(col, hl, pw(rimF, 1.6) * bottom * (1.0 - fresnel) * 0.14 * u_rim());
    // Specular glint gliding along the warped rim with the cursor.
    let centreSide = select(smoothstep(0.0, 0.95, -n.y), top, u_edgeDir() > 0.0);
    let band = smoothstep(-5.0 * dpr, -0.5 * dpr, d) * (1.0 - smoothstep(-0.5 * dpr, 0.6 * dpr, d));
    let glint = hover * exp(-dxc * dxc / (1.44 * sigma() * sigma())) * band;
    let glintCol = mix(vec3f(1.0), amb, 0.55 * ambience);
    col = mix(col, glintCol, glint * u_rim() * (0.38 * centreSide + 0.10));

    // Music tint over the whole glass.
    col = mix(col, cu.amb2.rgb, ambLayer(puv, 0.92, 0.34) * ambience);
    col = mix(col, cu.amb1.rgb, ambLayer(puv, 0.52, 0.30) * ambience);
    col = mix(col, cu.amb0.rgb, ambLayer(puv, 0.10, 0.40) * ambience);

    col = mix(col, cu.body.rgb, cu.body.w);
    let alpha = 1.0 - smoothstep(-1.0 * dpr, 1.0 * dpr, d);
    var op = cu.fx.x;
    if (cu.lyric_fx.y > 0.0 && cu.lyric_fx.x < 1.0 && cu.lyric_fx.x > 0.0) {
        // Fade the extended surface with the words, leaving the original dock intact.
        op *= mix(1.0, cu.lyric_fx.x, smoothstep(0.0, 5.0 * dpr, sdPill(p, hp, r)));
    }
    // Local to the caption, including when both surfaces share one glass pass.
    var light = 0.0;
    var halo = 0.0;
    let warm = mix(vec3f(1.0, 0.83, 0.64), sweep, 0.22 * ambience);
    if (cu.lyric_fx.w > 0.0) {
        let joined = cu.lyric_fx.y > 0.0;
        let half = select(hp, cu.caption.zw, joined);
        let q = p - select(vec2f(0.0), cu.caption.xy, joined);
        let radius = max(0.01, min(u_radius(), min(half.x, half.y)));
        let arm = half.x - radius;
        let dx = abs(q.x) - arm;
        let dy = q.y - (half.y - radius);
        // Trace the upper edge and a short arc around each corner, in device pixels.
        let angle = atan2(max(0.0, dx), max(0.001, dy));
        let along = min(abs(q.x), arm) + radius * angle + max(0.0, -dy);
        let reach = arm + 1.65 * radius;
        let u = cu.bass_progress;
        let head = reach * (1.0 - (1.0 - u) * (1.0 - u));
        let spread = clamp(half.x * 0.31, 12.0 * dpr, 42.0 * dpr);
        let delta = (along - head) / spread;
        let pulse = cu.lyric_fx.w * smoothstep(0.0, 0.08, u) * (1.0 - smoothstep(0.48, 1.0, u));
        let edge = sdRoundedBox(q, half, radius);
        let travel = pulse * exp(-delta * delta) * smoothstep(-radius, 0.1 * radius, dy);
        let source = vec2f(q.x / max(1.0, half.x * 0.52), (q.y - half.y + 4.0 * dpr) / (14.0 * dpr));
        let bloom = pulse * (1.0 - smoothstep(0.12, 0.68, u)) * exp(-dot(source, source));
        light = 0.19 * bloom + travel * (BASS_RIM_CORE * exp(-abs(edge) / (1.8 * dpr)) + BASS_RIM_GLOW * exp(-abs(edge) / (7.0 * dpr)));
        halo = 0.12 * bloom + 0.15 * travel * exp(-abs(edge) / (4.0 * dpr));
        if (joined) {
            // While the caption rises, its rim can still be buried in the dock.
            // Keep the rim on the caption and its halo outside the joined glass.
            let clearance = smoothstep(1.0, 3.0, sdPill(p, hp, r) / dpr);
            light *= clearance * (1.0 - smoothstep(0.0, 1.0, edge / dpr));
            halo *= clearance * (1.0 - smoothstep(8.0, 14.0, edge / dpr));
        } else {
            // A detached caption has its own pass. Its halo ends before the
            // minimum clearance reserved for the moving dock by leaveCaptionRoom.
            halo *= 1.0 - smoothstep(3.0, 7.0, edge / dpr);
        }
        col = mix(col, warm, light);
    }
    // Place the travelling light behind the complete silhouette, including
    // the bridge, its rounded shoulders and any widget drop. Even hollow glass
    // occludes this layer. Keep the anti-aliased contour entirely untouched.
    var behind = vec4f(0.0);
    if ((cu.gap_strength > 0.0 || cu.edge_light > 0.0) && cu.lyric_fx.x > 0.0 && d > dpr) {
        let wave = gapLight(p, hp, r) * smoothstep(1.0, 2.0, d / dpr);
        behind = vec4f(warm, 1.0) * wave;
    }
    if (cu.fx.y > 0.5) {
        // « Transparent »: no fill, a 1 px white hairline (brighter on the top lip) and the droplet still bends it.
        let line = smoothstep(-1.25 * dpr, -0.25 * dpr, d) * (1.0 - smoothstep(0.0, 0.75 * dpr, d));
        let a = line * min(1.0, 0.18 + 0.12 * top + light) * op;
        return vec4f(vec3f(a), a) + op * behind;
    }
    // Two-layer drop shadow from the same deformed capsule (light from above), premultiplied black.
    let ds = sdShape(p + vec2f(0.0, 2.0 * dpr), hp, r);
    let dsw = sdShape(p + vec2f(0.0, 5.0 * dpr), hp, r);
    let contact = 0.13 * (1.0 - smoothstep(-1.0 * dpr, 5.0 * dpr, ds));
    let penumbra = 1.0 - smoothstep(-4.0 * dpr, 16.0 * dpr, dsw);
    let shadow = contact + 0.1 * penumbra * penumbra - contact * 0.1 * penumbra * penumbra;
    let glow = 0.55 * ambience * (1.0 - smoothstep(-6.0 * dpr, 20.0 * dpr, d));
    let outA = 1.0 - (1.0 - shadow) * (1.0 - glow) * (1.0 - halo);
    let glass = vec4f(clamp(col, vec3f(0.0), vec3f(1.0)) * alpha + (1.0 - alpha) * (glow * amb * (1.0 - halo) + halo * warm), alpha + (1.0 - alpha) * outA);
    return op * (glass + (1.0 - glass.a) * behind);
}
