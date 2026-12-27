// CoCut GPU effect stage: the standard effects of `cocut_render::gpufx::FxOp`, one
// compute pass each, reading the working image (`src`, linear premultiplied RGBA f32) and writing
// the next one (`dst`). The math mirrors `FxOp::apply` (the CPU reference) operation by
// operation; parameters arrive evaluated (keyframes, defaults and clamps applied on the CPU).

struct U {
    i0: vec4<u32>,  // op, width, height, unused
    i1: vec4<u32>,  // integer parameters (box radius, repeat, steps, channel, rect…)
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
    p4: vec4<f32>,
    p5: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba32float, write>;
// Unsharp Mask: the image before blurring.
@group(0) @binding(3) var aux: texture_2d<f32>;

const OP_BRIGHTNESS_CONTRAST: u32 = 1u;
const OP_PROC_AMP: u32 = 2u;
const OP_TINT: u32 = 3u;
const OP_BLACK_WHITE: u32 = 4u;
const OP_COLOR_BALANCE: u32 = 5u;
const OP_LEAVE_COLOR: u32 = 6u;
const OP_CHANGE_TO_COLOR: u32 = 7u;
const OP_COLOR_PASS: u32 = 8u;
const OP_GAMMA: u32 = 9u;
const OP_LEVELS: u32 = 10u;
const OP_EXTRACT: u32 = 11u;
const OP_INVERT: u32 = 12u;
const OP_INVERT_ALPHA: u32 = 13u;
const OP_POSTERIZE: u32 = 14u;
const OP_ASC_CDL: u32 = 15u;
const OP_CHANNEL_MIX: u32 = 16u;
const OP_COLOR_REPLACE: u32 = 17u;
const OP_ALPHA_ADJUST: u32 = 18u;
const OP_VIGNETTE: u32 = 19u;
const OP_BOX: u32 = 20u;
const OP_DIRECTIONAL: u32 = 22u;
const OP_UNSHARP: u32 = 23u;
const OP_CROP: u32 = 24u;
const OP_RESAMPLE: u32 = 25u;
const OP_HFLIP: u32 = 26u;
const OP_VFLIP: u32 = 27u;
const OP_MIRROR: u32 = 28u;
const OP_OFFSET: u32 = 29u;
const OP_VIDEO_LIMITER: u32 = 30u;
const OP_LUMETRI: u32 = 31u;
const OP_BOKEH_DOWN: u32 = 32u;
const OP_BOKEH_BOOST: u32 = 33u;
const OP_BOKEH: u32 = 34u;
const OP_BOKEH_UP: u32 = 35u;
const OP_THREE_WAY: u32 = 36u;
const OP_HALATION: u32 = 37u;
const OP_FILM_GRAIN: u32 = 38u;
const OP_BLOOM: u32 = 39u;
const OP_CHROMA_KEY: u32 = 40u;
const OP_STUDIO_RELIGHT: u32 = 41u;
const OP_ANAMORPHIC_FLARE: u32 = 42u;
const OP_FILM_STOCK_2383: u32 = 43u;
const OP_DEPTH_BOKEH: u32 = 44u;
const OP_SPIDERVERSE_STYLE: u32 = 45u;

fn size() -> vec2<i32> {
    return vec2<i32>(i32(u.i0.y), i32(u.i0.z));
}

fn ld(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, p, 0);
}

fn ld_clamped(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    return textureLoad(src, clamp(p, vec2(0), s - 1), 0);
}

fn grain_hash(x: u32, y: u32, seed: u32) -> f32 {
    var h = (x * 0x9E3779B9u) ^ (y * 0x85EBCA6Bu) ^ (seed * 0xC2B2AE35u);
    h = h ^ (h >> 16u);
    h = h * 0x7FEB352Du;
    h = h ^ (h >> 15u);
    h = h * 0x846CA68Bu;
    h = h ^ (h >> 16u);
    return f32(h & 0x00FFFFFFu) / 16777216.0;
}

fn kelvin_to_rgb(kelvin: f32) -> vec3<f32> {
    let t = clamp(kelvin, 1800.0, 12000.0) / 100.0;
    if t <= 66.0 {
        let g = (99.4708025861 * log(max(t, 1.0)) - 161.1195681661) / 255.0;
        let b = select(clamp((138.5177312231 * log(max(t - 10.0, 1.0)) - 305.0447927307) / 255.0, 0.0, 1.0), 0.0, t <= 19.0);
        return vec3(1.0, clamp(g, 0.0, 1.0), b);
    }
    let d = max(t - 60.0, 1.0);
    let r = (329.698727446 * powf(d, -0.1332047592)) / 255.0;
    let g = (288.1221695283 * powf(d, -0.0755148492)) / 255.0;
    return vec3(clamp(r, 0.0, 1.0), clamp(g, 0.0, 1.0), 1.0);
}

fn ycbcr_chroma_709(c: vec3<f32>) -> vec2<f32> {
    let y = 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
    return vec2((c.z - y) / 1.8556, (c.x - y) / 1.5748);
}

fn luma_encoded_at(p: vec2<i32>) -> f32 {
    let q = ld_clamped(p);
    if q.a <= 1e-6 {
        return 0.0;
    }
    return linear_to_srgb1(max(luma709(q.rgb / q.a), 0.0));
}

fn halftone_dot(pos: vec2<f32>, angle: f32, scale: f32, ink: f32) -> f32 {
    let ink_c = clamp(ink, 0.0, 1.0);
    let ca = cos(angle);
    let sa = sin(angle);
    let inv_s = 1.0 / max(scale, 1.0);
    let rx = (pos.x * ca - pos.y * sa) * inv_s;
    let ry = (pos.x * sa + pos.y * ca) * inv_s;
    let gx = fract_euclid(rx) - 0.5;
    let gy = fract_euclid(ry) - 0.5;
    let d = sqrt(gx * gx + gy * gy);
    let radius = sqrt(ink_c) * 0.46;
    let edge = 1.0 - smoothstep_fx(max(radius - 0.08, 0.0), radius + 0.08, d);
    return edge * smoothstep_fx(0.0, 0.04, ink_c);
}

// `Image::get_or_clear`
fn ld_or_clear(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    if p.x < 0 || p.y < 0 || p.x >= s.x || p.y >= s.y {
        return vec4(0.0);
    }
    return textureLoad(src, p, 0);
}

// `Image::sample_bilinear`: pixel centres at +0.5, transparent outside.
fn sample_bilinear(x: f32, y: f32) -> vec4<f32> {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let i = vec2<i32>(i32(x0), i32(y0));
    let a = ld_or_clear(i);
    let b = ld_or_clear(i + vec2(1, 0));
    let c = ld_or_clear(i + vec2(0, 1));
    let d = ld_or_clear(i + vec2(1, 1));
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// `Image::sample_bilinear_clamped`
fn sample_clamped(x: f32, y: f32) -> vec4<f32> {
    let s = size();
    let fx = clamp(x - 0.5, 0.0, f32(s.x) - 1.0);
    let fy = clamp(y - 0.5, 0.0, f32(s.y) - 1.0);
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let x1 = min(x0 + 1, s.x - 1);
    let y1 = min(y0 + 1, s.y - 1);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let a = ld(vec2(x0, y0));
    let b = ld(vec2(x1, y0));
    let c = ld(vec2(x0, y1));
    let d = ld(vec2(x1, y1));
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// ---- Bokeh Blur works on the top-left `r` pixels of the textures (the halved image)

// `Image::get_clamped` within `r`
fn ld_in(p: vec2<i32>, r: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, clamp(p, vec2(0), r - 1), 0);
}

// `Image::get_or_clear` within `r`
fn ld_or_clear_in(p: vec2<i32>, r: vec2<i32>) -> vec4<f32> {
    if p.x < 0 || p.y < 0 || p.x >= r.x || p.y >= r.y {
        return vec4(0.0);
    }
    return textureLoad(src, p, 0);
}

// `Image::sample_bilinear` within `r`
fn sample_bilinear_in(x: f32, y: f32, r: vec2<i32>) -> vec4<f32> {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let i = vec2<i32>(i32(x0), i32(y0));
    let a = ld_or_clear_in(i, r);
    let b = ld_or_clear_in(i + vec2(1, 0), r);
    let c = ld_or_clear_in(i + vec2(0, 1), r);
    let d = ld_or_clear_in(i + vec2(1, 1), r);
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// Bokeh Blur's passes (`vfx::bokeh`); i1.xy = the size of the image they read.
fn bokeh(op: u32, p: vec2<i32>) -> vec4<f32> {
    let r = vec2<i32>(i32(u.i1.x), i32(u.i1.y));
    switch op {
        case OP_BOKEH_DOWN: {
            // `Image::downsample2`: the mean of each 2x2 block (edge-clamped)
            let o = max(r / 2, vec2(1));
            if p.x >= o.x || p.y >= o.y {
                return vec4(0.0);
            }
            let q = p * 2;
            return (ld_in(q, r) + ld_in(q + vec2(1, 0), r) + ld_in(q + vec2(0, 1), r) + ld_in(q + vec2(1, 1), r)) * 0.25;
        }
        case OP_BOKEH_BOOST: {
            if p.x >= r.x || p.y >= r.y {
                return vec4(0.0);
            }
            let o = ld(p);
            if o.a <= 1e-6 {
                return o;
            }
            let l = luma709(enc(o.rgb / o.a));
            let k = 1.0 + u.p0.x * smoothstep_fx(u.p0.y, 1.0, l);
            return vec4(o.rgb * k, o.a);
        }
        case OP_BOKEH: {
            // the iris gather through its kernel (`vfx::bokeh_kernel`): i1.z entries in aux,
            // 64 a row, each (dx, dy, weight); the reads edge-clamped within the halved image
            if p.x >= r.x || p.y >= r.y {
                return vec4(0.0);
            }
            var acc = vec4(0.0);
            for (var k = 0u; k < u.i1.z; k++) {
                let c = textureLoad(aux, vec2(i32(k % 64u), i32(k / 64u)), 0);
                acc += ld_in(p + vec2<i32>(c.xy), r) * c.z;
            }
            return acc;
        }
        default: {
            // OP_BOKEH_UP: `Image::transformed` by the scale back to the whole image
            let pc = vec2<f32>(p) + 0.5;
            let uu = u.p0.x * pc.x + u.p0.z;
            let vv = u.p0.y * pc.y + u.p0.w;
            if uu < -1.0 || vv < -1.0 || uu > f32(r.x) + 1.0 || vv > f32(r.y) + 1.0 {
                return vec4(0.0);
            }
            return sample_bilinear_in(uu, vv, r);
        }
    }
}

// ---- colour helpers (`cocut_color`, `effects::enc` / `dec`)

fn linear_to_srgb1(v: f32) -> f32 {
    if v <= 0.0031308 {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn srgb_to_linear1(v: f32) -> f32 {
    if v <= 0.04045 {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn enc(c: vec3<f32>) -> vec3<f32> {
    let m = max(c, vec3(0.0));
    return vec3(linear_to_srgb1(m.x), linear_to_srgb1(m.y), linear_to_srgb1(m.z));
}

fn dec(c: vec3<f32>) -> vec3<f32> {
    let m = clamp(c, vec3(0.0), vec3(1.0));
    return vec3(srgb_to_linear1(m.x), srgb_to_linear1(m.y), srgb_to_linear1(m.z));
}

fn luma709(c: vec3<f32>) -> f32 {
    return 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
}

// `f32::powf` for x >= 0 (WGSL leaves pow(0, y) undefined).
fn powf(x: f32, y: f32) -> f32 {
    if x == 0.0 {
        if y == 0.0 {
            return 1.0;
        }
        if y > 0.0 {
            return 0.0;
        }
        return 3.0e38;
    }
    return pow(x, y);
}

// `f32::round`: halves away from zero (WGSL `round` rounds them to even).
fn round_away(x: f32) -> f32 {
    let a = abs(x);
    let f = floor(a);
    let r = select(f, f + 1.0, a - f >= 0.5);
    return select(r, -r, x < 0.0);
}

// `rem_euclid(1.0)`
fn fract_euclid(x: f32) -> f32 {
    return x - floor(x);
}

// `vfx::smoothstep` (not WGSL's: a degenerate edge pair divides by 1e-6)
fn smoothstep_fx(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / max(e1 - e0, 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
    let r = c.x; let g = c.y; let b = c.z;
    let mx = max(max(r, g), b);
    let mn = min(min(r, g), b);
    let l = (mx + mn) / 2.0;
    if abs(mx - mn) < 1e-7 {
        return vec3(0.0, 0.0, l);
    }
    let d = mx - mn;
    var s: f32;
    if l > 0.5 {
        s = d / (2.0 - mx - mn);
    } else {
        s = d / (mx + mn);
    }
    var h: f32;
    if mx == r {
        h = (g - b) / d + select(0.0, 6.0, g < b);
    } else if mx == g {
        h = (b - r) / d + 2.0;
    } else {
        h = (r - g) / d + 4.0;
    }
    return vec3(h / 6.0, s, l);
}

fn hsl_channel(p: f32, q: f32, t0: f32) -> f32 {
    let t = fract_euclid(t0);
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    return p;
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> vec3<f32> {
    if s <= 0.0 {
        return vec3(l);
    }
    var q: f32;
    if l < 0.5 {
        q = l * (1.0 + s);
    } else {
        q = l + s - l * s;
    }
    let p = 2.0 * l - q;
    return vec3(hsl_channel(p, q, h + 1.0 / 3.0), hsl_channel(p, q, h), hsl_channel(p, q, h - 1.0 / 3.0));
}

fn linear_to_enc_limiter(v: f32) -> f32 {
    if v <= 1.0 {
        return linear_to_srgb1(max(v, 0.0));
    }
    return 1.0 + (v - 1.0) / 2.4;
}

fn enc_to_linear_limiter(v: f32) -> f32 {
    if v <= 1.0 {
        return srgb_to_linear1(max(v, 0.0));
    }
    return 1.0 + (v - 1.0) * 2.4;
}

fn knee_limiter(v: f32, max_val: f32, comp: f32) -> f32 {
    let k = max_val * (1.0 - comp);
    if comp <= 0.0 || v <= k {
        return min(v, max_val);
    }
    let r = max_val - k;
    return k + r * (1.0 - exp(-(v - k) / r));
}

fn to_rgb_709(y: f32, cb: f32, cr: f32) -> vec3<f32> {
    let kr = 0.2126;
    let kb = 0.0722;
    let kg = 1.0 - kr - kb;
    let r = y + 2.0 * (1.0 - kr) * cr;
    let b = y + 2.0 * (1.0 - kb) * cb;
    let g = (y - kr * r - kb * b) / kg;
    return vec3(r, g, b);
}

fn limit_video(v: vec3<f32>, max_val: f32, comp: f32, axis: u32) -> vec3<f32> {
    let kr = 0.2126;
    let kb = 0.0722;
    let kg = 1.0 - kr - kb;
    var y = kr * v.x + kg * v.y + kb * v.z;
    var cb = (v.z - y) / (2.0 * (1.0 - kb));
    var cr = (v.x - y) / (2.0 * (1.0 - kr));

    if axis != 1u {
        y = knee_limiter(max(y, 0.0), max_val, comp);
    }

    if axis != 0u {
        let rgb = to_rgb_709(y, cb, cr);
        var s = 1.0;
        let d = rgb - vec3(y);

        if rgb.x > max_val && d.x > 1e-6 {
            s = min(s, max((max_val - y) / d.x, 0.0));
        }
        if rgb.x < 0.0 && d.x < -1e-6 {
            s = min(s, max(y / (-d.x), 0.0));
        }

        if rgb.y > max_val && d.y > 1e-6 {
            s = min(s, max((max_val - y) / d.y, 0.0));
        }
        if rgb.y < 0.0 && d.y < -1e-6 {
            s = min(s, max(y / (-d.y), 0.0));
        }

        if rgb.z > max_val && d.z > 1e-6 {
            s = min(s, max((max_val - y) / d.z, 0.0));
        }
        if rgb.z < 0.0 && d.z < -1e-6 {
            s = min(s, max(y / (-d.z), 0.0));
        }

        if axis == 3u && s < 1.0 - 1e-4 {
            s = min(knee_limiter(s, 1.0, max(comp, 0.03)), 1.0);
        }
        cb *= s;
        cr *= s;
    }

    let out_rgb = to_rgb_709(y, cb, cr);
    return clamp(out_rgb, vec3(0.0), vec3(max_val));
}

// ---- per-pixel colour effects on straight colour (`Image::map_rgb`)

fn color_op(op: u32, c: vec3<f32>) -> vec3<f32> {
    switch op {
        case OP_BRIGHTNESS_CONTRAST: {
            let br = u.p0.x; let co = u.p0.y;
            return dec((enc(c) - 0.5) * co + 0.5 + br);
        }
        case OP_PROC_AMP: {
            let br = u.p0.x; let co = u.p0.y; let hue = u.p0.z; let sat = u.p0.w;
            var hsl = rgb_to_hsl(enc(c));
            hsl.x = fract_euclid(hsl.x + hue);
            hsl.y = clamp(hsl.y * sat, 0.0, 1.0);
            return dec((hsl_to_rgb(hsl.x, hsl.y, hsl.z) - 0.5) * co + 0.5 + br);
        }
        case OP_TINT: {
            let bl = u.p0.xyz; let wh = u.p1.xyz; let amt = u.p0.w;
            let l = linear_to_srgb1(max(luma709(c), 0.0));
            let t = bl + (wh - bl) * l;
            let e = enc(c);
            return dec(e + (t - e) * amt);
        }
        case OP_BLACK_WHITE: {
            return vec3(luma709(c));
        }
        case OP_COLOR_BALANCE: {
            let e = enc(c);
            let l = 0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z;
            let ws = (1.0 - l) * (1.0 - l);
            let wh = l * l;
            let wm = 1.0 - ws - wh;
            var o = e + u.p0.xyz * ws + u.p1.xyz * max(wm, 0.0) + u.p2.xyz * wh;
            if u.i1.x != 0u {
                let l2 = 0.2126 * o.x + 0.7152 * o.y + 0.0722 * o.z;
                o = o + (l - l2);
            }
            return dec(o);
        }
        case OP_THREE_WAY: {
            if u.i1.x != 0u {
                return c;
            }
            let e = enc(c);
            let l = 0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z;
            let ts = clamp((l - u.p3.x) / max(u.p3.y - u.p3.x, 1e-4), 0.0, 1.0);
            let th = clamp((l - u.p3.z) / max(u.p3.w - u.p3.z, 1e-4), 0.0, 1.0);
            var ws = 1.0 - ts * ts * (3.0 - 2.0 * ts);
            var wh = th * th * (3.0 - 2.0 * th);
            var wm = max(1.0 - ws - wh, 0.0);
            let total = ws + wm + wh;
            ws = ws / total;
            wh = wh / total;
            wm = wm / total;
            let lvl = u.p0.w * ws + u.p1.w * wm + u.p2.w * wh;
            let o = e + u.p0.xyz * ws + u.p1.xyz * wm + u.p2.xyz * wh + vec3(lvl);
            let l2 = 0.2126 * o.x + 0.7152 * o.y + 0.0722 * o.z;
            // no upper clamp: HDR values keep their headroom
            let r = max(vec3(l2) + (o - vec3(l2)) * u.p4.x, vec3(0.0));
            return vec3(srgb_to_linear1(r.x), srgb_to_linear1(r.y), srgb_to_linear1(r.z));
        }
        case OP_LEAVE_COLOR: {
            let amt = u.p0.x; let kh = u.p0.y; let tol = u.p0.z; let soft = u.p0.w;
            let h = rgb_to_hsl(enc(c)).x;
            let d = min(abs(h - kh), 1.0 - abs(h - kh)) * 2.0;
            let keep = 1.0 - clamp((d - tol) / soft, 0.0, 1.0);
            let l = luma709(c);
            let k = amt * (1.0 - keep);
            return c + (l - c) * k;
        }
        case OP_CHANGE_TO_COLOR: {
            let fh = u.p0.x; let th = u.p0.y; let tol = u.p0.z; let soft = u.p0.w;
            var hsl = rgb_to_hsl(enc(c));
            let d = min(abs(hsl.x - fh), 1.0 - abs(hsl.x - fh));
            let w = 1.0 - clamp((d - tol) / soft, 0.0, 1.0);
            hsl.x = fract_euclid(hsl.x + (th - fh) * w);
            return dec(hsl_to_rgb(hsl.x, hsl.y, hsl.z));
        }
        case OP_COLOR_PASS: {
            let e = enc(c);
            let k = e - u.p0.xyz;
            let d = sqrt(k.x * k.x + k.y * k.y + k.z * k.z);
            let passes = (d <= u.p0.w * 1.2) != (u.i1.x != 0u);
            if passes {
                return c;
            }
            return vec3(luma709(c));
        }
        case OP_GAMMA: {
            let e = enc(c);
            let g = u.p0.x;
            return dec(vec3(powf(max(e.x, 0.0), g), powf(max(e.y, 0.0), g), powf(max(e.z, 0.0), g)));
        }
        case OP_LEVELS: {
            let ib = u.p0.x; let iw = u.p0.y; let ob = u.p0.z; let ow = u.p0.w; let g = u.p1.x;
            let v = clamp((enc(c) - ib) / (iw - ib), vec3(0.0), vec3(1.0));
            return dec(ob + vec3(powf(v.x, g), powf(v.y, g), powf(v.z, g)) * (ow - ob));
        }
        case OP_EXTRACT: {
            let lo = u.p0.x; let hi = u.p0.y; let soft = u.p0.z;
            let l = linear_to_srgb1(max(luma709(c), 0.0));
            // Hard cutoffs avoid both division by zero and an artificial narrow fade
            // that amplifies transfer-function rounding relative to the CPU reference.
            var inside = select(0.0, 1.0, l > lo && l < hi);
            if soft > 0.0 {
                inside = min(clamp((l - lo) / soft, 0.0, 1.0), clamp((hi - l) / soft, 0.0, 1.0));
            }
            return vec3(select(inside, 1.0 - inside, u.i1.x != 0u));
        }
        case OP_INVERT: {
            let ch = u.i1.x;
            let blend = u.p0.x;
            let e = enc(c);
            var o = e;
            if ch == 0u || ch == 1u { o.x = 1.0 - e.x; }
            if ch == 0u || ch == 2u { o.y = 1.0 - e.y; }
            if ch == 0u || ch == 3u { o.z = 1.0 - e.z; }
            return dec(o + (e - o) * blend);
        }
        case OP_POSTERIZE: {
            let n = u.p0.x;
            let e = enc(c) * n;
            return dec(vec3(round_away(e.x), round_away(e.y), round_away(e.z)) / n);
        }
        case OP_ASC_CDL: {
            let e = enc(c);
            let s = u.p0.xyz; let o = u.p1.xyz; let pw = max(u.p2.xyz, vec3(0.0)); let sat = u.p0.w;
            let q = clamp(e * s + o, vec3(0.0), vec3(1.0));
            let v = vec3(powf(q.x, pw.x), powf(q.y, pw.y), powf(q.z, pw.z));
            let l = luma709(v);
            return dec(clamp(l + sat * (v - l), vec3(0.0), vec3(1.0)));
        }
        case OP_CHANNEL_MIX: {
            let v = enc(c);
            let r = u.p0; let g = u.p1; let b = u.p2;
            return dec(clamp(vec3(r.x * v.x + r.y * v.y + r.z * v.z + r.w, g.x * v.x + g.y * v.y + g.z * v.z + g.w, b.x * v.x + b.y * v.y + b.z * v.z + b.w), vec3(0.0), vec3(1.0)));
        }
        case OP_COLOR_REPLACE: {
            let v = enc(c);
            let t = u.p0.xyz; let sim = u.p0.w;
            let dd = v - t;
            let d = sqrt(dd.x * dd.x + dd.y * dd.y + dd.z * dd.z);
            let k = 1.0 - smoothstep_fx(sim * 0.85, max(sim, 1e-4), d);
            if k <= 0.0 {
                return c;
            }
            var repl = u.p1.xyz;
            if u.i1.x == 0u {
                let rh = u.p2.xyz;
                repl = hsl_to_rgb(rh.x, rh.y, rgb_to_hsl(v).z);
            }
            return dec(v + (repl - v) * k);
        }
        default: {
            return c;
        }
    }
}

fn lumetri_op(c: vec3<f32>, p: vec2<i32>) -> vec3<f32> {
    let s = size();
    let creative_on = u.i1.x != 0u;
    let vignette_on = u.i1.y != 0u;

    // white balance + exposure in linear light
    let ge = u.p0.xyz;
    let lin = c * ge;
    var v = enc(lin);

    // whites / blacks: endpoints
    let b0 = u.p0.w;
    let w0 = u.p1.x;
    let denom = max(w0 - b0, 1e-3);
    v = (v - vec3(b0)) / denom;

    // highlights / shadows: luma-weighted lift/compress, hue preserving
    let sh_k = u.p1.y;
    let hl_k = u.p1.z;
    let l = luma709(v);
    let ws_val = clamp(1.0 - l, 0.0, 1.0);
    let ws = ws_val * ws_val * ws_val;
    let whl_val = clamp(l, 0.0, 1.0);
    let whl = whl_val * whl_val * whl_val;
    let nl = max(l + sh_k * ws + hl_k * whl, 0.0);
    // below a luma of 0.02 (LIFT_LUMA_FLOOR in effects.rs) the hue-preserving scale nl / l is held
    // at that luma's and the rest of the lift is added equally (lift_scale in effects.rs)
    var k = 1.0;
    if l > 1e-5 {
        k = min(nl / l, 1.0 + max(nl - l, 0.0) / 0.02);
    }
    let add = nl - max(l, 0.0) * k;
    v = v * k + vec3(add);

    // contrast: smooth S-curve around mid grey
    let contrast = u.p1.w;
    if abs(contrast) > 1e-4 {
        let k = 1.0 + contrast;
        let q = clamp(v, vec3(0.0), vec3(1.0));
        let sc = q * q * (vec3(3.0) - 2.0 * q);
        if k >= 1.0 {
            v = q + (sc - q) * (k - 1.0);
        } else {
            v = vec3(0.5) + (q - vec3(0.5)) * k;
        }
    }

    // faded film: lift blacks and compress
    let faded = u.p2.x;
    if faded > 0.0 {
        v = v * (1.0 - 0.25 * faded) + vec3(0.12 * faded);
    }

    // split tone
    if creative_on {
        let st_k = u.p4.xyz;
        let ht_k = u.p5.xyz;
        let l2 = clamp(luma709(v), 0.0, 1.0);
        v = v + st_k * (1.0 - l2) + ht_k * l2;
    }

    // saturation & vibrance
    let sat = u.p2.y;
    let vib = u.p2.z;
    let l3 = luma709(v);
    let cur_sat = max(max(v.x, v.y), v.z) - min(min(v.x, v.y), v.z);
    let sat_mult = sat * (1.0 + vib * (1.0 - clamp(cur_sat, 0.0, 1.0)));
    v = vec3(l3) + (v - vec3(l3)) * sat_mult;

    // vignette
    let va = u.p2.w;
    if vignette_on && abs(va) > 1e-4 {
        let vmid = u.p3.x;
        let vfeather = u.p3.y;
        let vround_aspect = u.p3.z;
        let w = f32(s.x);
        let h = f32(s.y);
        let nx = (f32(p.x) / w - 0.5) * 2.0 * vround_aspect;
        let ny = (f32(p.y) / h - 0.5) * 2.0;
        let d = sqrt(nx * nx + ny * ny) / 1.4142135623730951;
        let edge = clamp((d - vmid * 0.9) / (max(vfeather, 0.01) * 0.9), 0.0, 1.0);
        let e2 = edge * edge * (3.0 - 2.0 * edge);
        let k = 1.0 + va * 0.2 * e2;
        if va < 0.0 {
            v = v * max(k, 0.0);
        } else {
            v = v + (vec3(1.0) - v) * (k - 1.0);
        }
    }

    return dec(v);
}

// One output pixel of every op but the running-sum box blur.
fn pixel(op: u32, p: vec2<i32>) -> vec4<f32> {
    let s = size();
    let pc = vec2<f32>(p) + 0.5;
    if op >= OP_BOKEH_DOWN && op <= OP_BOKEH_UP {
        return bokeh(op, p);
    }
    switch op {
        case OP_INVERT_ALPHA: {
            let o = ld(p);
            let a = o.a;
            let na = 1.0 - a;
            // (the CPU's threshold; `na / a` is only used when a > 1e-6)
            var k = 0.0;
            if a > 1e-6 {
                k = na / a;
            }
            let blend = u.p0.x;
            return vec4(o.rgb * k, na * (1.0 - blend) + a * blend);
        }
        case OP_ALPHA_ADJUST: {
            let o = ld(p);
            let c = select(o.rgb / o.a, vec3(0.0), o.a <= 1e-6);
            var a = select(o.a, 1.0, u.i1.x != 0u);
            if u.i1.y != 0u {
                a = 1.0 - a;
            }
            a = clamp(a * u.p0.x, 0.0, 1.0);
            if u.i1.z != 0u {
                return vec4(vec3(srgb_to_linear1(a)), 1.0);
            }
            return vec4(c * a, a);
        }
        case OP_BOX: {
            // one box pass along x (i1.z = 0) or y (1): mean over 2r+1 pixels, clamped to the
            // edge (repeat) or skipping pixels outside, as `effects::box_rows`
            let r = i32(u.i1.x);
            let repeat = u.i1.y != 0u;
            let vertical = u.i1.z != 0u;
            let n = select(s.x, s.y, vertical);
            let x = select(p.x, p.y, vertical);
            var acc = vec4(0.0);
            for (var i = x - r; i <= x + r; i++) {
                if repeat || (i >= 0 && i < n) {
                    let j = clamp(i, 0, n - 1);
                    acc += ld(select(vec2(j, p.y), vec2(p.x, j), vertical));
                }
            }
            return acc * (1.0 / f32(2 * r + 1));
        }
        case OP_DIRECTIONAL: {
            let steps = u.i1.x;
            let dx = u.p0.x; let dy = u.p0.y;
            var acc = vec4(0.0);
            for (var i = 0u; i < steps; i++) {
                let t = f32(i) / f32(steps - 1u) - 0.5;
                acc += sample_clamped(pc.x + dx * t, pc.y + dy * t);
            }
            return acc / f32(steps);
        }
        case OP_UNSHARP: {
            // src: the blurred image, aux: the original. Each colour channel on its own, as
            // `effects::unsharp_boxes`, written as vector math: FXC (DX12 without dxcompiler.dll)
            // aborts on a write to `o[k]` inside a loop ("internal error: compilation aborted
            // unexpectedly"), which took the whole `fx` pipeline down with it.
            let o = textureLoad(aux, p, 0);
            let bq = ld(p);
            let amount = u.p0.x; let th = u.p0.y;
            let d = o.rgb - bq.rgb;
            let sharpened = max(o.rgb + d * amount, vec3(0.0));
            return vec4(select(o.rgb, sharpened, abs(d) >= vec3(th * o.a)), o.a);
        }
        case OP_CROP: {
            let x0 = u.p0.x; let x1 = u.p0.y; let y0 = u.p0.z; let y1 = u.p0.w; let fe = u.p1.x;
            let d = min(min(pc.x - x0, x1 - pc.x), min(pc.y - y0, y1 - pc.y));
            var a: f32;
            if fe > 0.0 {
                a = clamp(d / fe, 0.0, 1.0);
            } else {
                a = clamp(d + 0.5, 0.0, 1.0);
            }
            let o = ld(p);
            return select(o, o * a, a < 1.0);
        }
        case OP_RESAMPLE: {
            // inverse map p0 = (a b c d), p1 = (e f opacity valid); rect i1 = x0 x1 y0 y1
            if u.p1.w == 0.0 || u32(p.x) < u.i1.x || u32(p.x) >= u.i1.y || u32(p.y) < u.i1.z || u32(p.y) >= u.i1.w {
                return vec4(0.0);
            }
            let m0 = u.p0; let m1 = u.p1;
            let uu = m0.x * pc.x + m0.z * pc.y + m1.x;
            let vv = m0.y * pc.x + m0.w * pc.y + m1.y;
            if uu < -1.0 || vv < -1.0 || uu > f32(s.x) + 1.0 || vv > f32(s.y) + 1.0 {
                return vec4(0.0);
            }
            return sample_bilinear(uu, vv) * m1.z;
        }
        case OP_HFLIP: {
            return ld(vec2(s.x - 1 - p.x, p.y));
        }
        case OP_VFLIP: {
            return ld(vec2(p.x, s.y - 1 - p.y));
        }
        case OP_MIRROR: {
            let c = u.p0.xy; let nrm = u.p0.zw;
            let d = (pc.x - c.x) * nrm.x + (pc.y - c.y) * nrm.y;
            if d > 0.0 {
                return sample_bilinear(pc.x - 2.0 * d * nrm.x, pc.y - 2.0 * d * nrm.y);
            }
            return ld(p);
        }
        case OP_OFFSET: {
            let w = f32(s.x); let h = f32(s.y);
            // dx, dy in 0..w / 0..h, so the shifted coordinate is within (-w, w + 0.5)
            var uu = pc.x - u.p0.x;
            var vv = pc.y - u.p0.y;
            if uu < 0.0 { uu += w; }
            if uu >= w { uu -= w; }
            if vv < 0.0 { vv += h; }
            if vv >= h { vv -= h; }
            let q = sample_clamped(uu, vv);
            let o = ld(p);
            return q + (o - q) * u.p0.z;
        }
        case OP_VIGNETTE: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let amt = u.p0.x;
            if abs(amt) < 1e-5 {
                return o;
            }
            let mid = u.p0.y;
            let round = u.p0.z;
            let feather = u.p0.w;
            let tgt = u.p1.xyz;
            let w = f32(s.x);
            let h = f32(s.y);
            let aspect = w / h;
            var nx = pc.x / w * 2.0 - 1.0;
            let ny = pc.y / h * 2.0 - 1.0;
            if round > 0.0 {
                nx *= 1.0 + (aspect - 1.0) * round;
            }
            let p_exp = select(2.0, 2.0 + (-round) * 6.0, round < 0.0);
            let d = powf(powf(abs(nx), p_exp) + powf(abs(ny), p_exp), 1.0 / p_exp) / powf(2.0, 1.0 / p_exp);
            let edge = smoothstep_fx(mid - feather * 0.5, mid + feather * 0.5, d);
            let c = o.rgb / a;
            let ec = enc(c);
            let res = dec(ec + (tgt - ec) * (edge * abs(amt)));
            return vec4(res * a, a);
        }
        case OP_VIDEO_LIMITER: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let v = vec3(linear_to_enc_limiter(c.x), linear_to_enc_limiter(c.y), linear_to_enc_limiter(c.z));
            let max_val = u.p0.x;
            let comp = u.p0.y;
            let axis = u.i1.x;
            let warn = u.i1.y != 0u;
            let wc = u.p0.zw;
            let wc_b = u.p1.x;
            let warning_col = vec3(wc.x, wc.y, wc_b);
            let out_enc = limit_video(v, max_val, comp, axis);
            let diff = abs(v - out_enc);
            if warn && (diff.x > 1e-4 || diff.y > 1e-4 || diff.z > 1e-4) {
                return vec4(warning_col * a, a);
            }
            let res = vec3(enc_to_linear_limiter(out_enc.x), enc_to_linear_limiter(out_enc.y), enc_to_linear_limiter(out_enc.z));
            return vec4(res * a, a);
        }
        case OP_LUMETRI: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = lumetri_op(c, p);
            return vec4(res * a, a);
        }
        case OP_HALATION: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let threshold = u.p0.x;
            let intensity = u.p0.y;
            let warmth = u.p0.z;
            let tint = vec3(1.0, 0.48 - 0.28 * warmth, 0.14 - 0.10 * warmth);
            var acc = 0.0;
            var wsum = 0.0;
            for (var dy = -2; dy <= 2; dy++) {
                for (var dx = -2; dx <= 2; dx++) {
                    let wt = exp(-f32(dx * dx + dy * dy) * 0.35);
                    let q = ld_clamped(p + vec2(dx * 2, dy * 2));
                    if q.a > 1e-6 {
                        let l = luma709(q.rgb / q.a);
                        acc += max(l - threshold, 0.0) * wt;
                    }
                    wsum += wt;
                }
            }
            let bleed = (acc / max(wsum, 1e-6)) * intensity;
            let res = max(o.rgb / a + tint * bleed, vec3(0.0));
            return vec4(res * a, a);
        }
        case OP_FILM_GRAIN: {
            let o = ld(p);
            let a = o.a;
            let amt = u.p0.x;
            if a <= 1e-6 || amt <= 0.0 {
                return o;
            }
            let cell_size = max(u.p0.y, 0.5);
            let seed = u.i1.x;
            let e = enc(o.rgb / a);
            let l = clamp(0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z, 0.0, 1.0);
            let weight = 4.0 * l * (1.0 - l) + 0.25 * (1.0 - l);
            let gx = u32(floor(f32(p.x) / cell_size));
            let gy = u32(floor(f32(p.y) / cell_size));
            let n = (grain_hash(gx, gy, seed) + grain_hash(gx, gy, seed + 1337u)) - 1.0;
            let delta = n * amt * weight * 0.5;
            return vec4(dec(e + vec3(delta)) * a, a);
        }
        case OP_BLOOM: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let threshold = u.p0.x;
            let intensity = u.p0.y;
            let step_f = max(u.p0.z, 1.0) * 0.5;
            let e0 = threshold * 0.85;
            let e1 = threshold + 0.25;
            var acc = vec3(0.0);
            var wsum = 0.0;
            for (var dy = -2; dy <= 2; dy++) {
                for (var dx = -2; dx <= 2; dx++) {
                    let wt = exp(-f32(dx * dx + dy * dy) * 0.45);
                    let q = sample_clamped(pc.x + f32(dx) * step_f, pc.y + f32(dy) * step_f);
                    if q.a > 1e-6 {
                        let qc = q.rgb / q.a;
                        let ql = luma709(qc);
                        let soft = smoothstep_fx(e0, e1, ql);
                        let excess = max(ql - e0, 0.0) * soft;
                        acc += qc * (excess / max(ql, 1e-5)) * wt;
                    }
                    wsum += wt;
                }
            }
            let glow = acc * (intensity / max(wsum, 1e-6));
            let res = max(o.rgb / a + glow, vec3(0.0));
            return vec4(res * a, a);
        }
        case OP_CHROMA_KEY: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let ek = clamp(u.p0.xyz, vec3(0.0), vec3(1.0));
            let kcc = ycbcr_chroma_709(ek);
            let sim = max(u.p0.w, 0.0);
            let sm = max(u.p1.x, 1e-4);
            let sp = clamp(u.p1.y, 0.0, 1.0);
            let ec = enc(o.rgb / a);
            let cc = ycbcr_chroma_709(ec);
            let diff = cc - kcc;
            let dist = sqrt(diff.x * diff.x + diff.y * diff.y);
            let mask = smoothstep_fx(sim, sim + sm, dist);
            var out_e = ec;
            if sp > 0.0 {
                if ek.y >= ek.z && ek.y >= ek.x {
                    let excess = max(ec.y - max(ec.x, ec.z), 0.0);
                    out_e = vec3(ec.x, ec.y - excess * sp, ec.z);
                } else if ek.z >= ek.x && ek.z >= ek.y {
                    let excess = max(ec.z - max(ec.x, ec.y), 0.0);
                    out_e = vec3(ec.x, ec.y, ec.z - excess * sp);
                } else {
                    let excess = max(ec.x - max(ec.y, ec.z), 0.0);
                    out_e = vec3(ec.x - excess * sp, ec.y, ec.z);
                }
            }
            let na = a * mask;
            return vec4(dec(out_e) * na, na);
        }
        case OP_STUDIO_RELIGHT: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let key_x = u.p0.x;
            let key_y = u.p0.y;
            let key_kelvin = u.p0.z;
            let key_intensity = u.p0.w;
            let rim_intensity = u.p1.x;
            let gx = (luma_encoded_at(p + vec2(1, 0)) - luma_encoded_at(p + vec2(-1, 0))) * 2.5;
            let gy = (luma_encoded_at(p + vec2(0, 1)) - luma_encoded_at(p + vec2(0, -1))) * 2.5;
            let n = normalize(vec3(-gx, -gy, 1.0));
            let ldir = normalize(vec3(key_x, key_y, 0.75));
            let ndotl = max(dot(n, ldir), 0.0);
            let uv = pc / vec2<f32>(s);
            let lpos = vec2<f32>(0.5 + key_x * 0.35, 0.5 + key_y * 0.35);
            let d = uv - lpos;
            let falloff = 1.0 / (1.0 + dot(d, d) * 1.4);
            let rim_edge = max(1.0 - max(n.z, 0.0), 0.0);
            let rim_factor = powf(rim_edge, 1.5) * rim_intensity * 1.2;
            let ktint = kelvin_to_rgb(key_kelvin);
            let rim_tint = vec3(0.88, 0.94, 1.0);
            let c = o.rgb / a;
            let cl = luma709(c);
            let key_term = ndotl * falloff * key_intensity * ktint * 0.65;
            let rim_term = rim_factor * rim_tint;
            let res = max(c * (vec3(1.0) + key_term * 0.75) + key_term * 0.08 + rim_term * (0.25 + cl), vec3(0.0));
            return vec4(res * a, a);
        }
        case OP_ANAMORPHIC_FLARE: {
            let o = ld(p);
            let a = o.a;
            let intensity = u.p0.y;
            if a <= 1e-6 || intensity <= 0.0 {
                return o;
            }
            let threshold = u.p0.x;
            let step_x = max(u.p0.z, 1.0) * 0.5;
            let wm = clamp(u.p0.w, 0.0, 1.0);
            let e0 = threshold * 0.85;
            let e1 = threshold + 0.25;
            let cool = vec3(0.28, 0.62, 1.0);
            let warm = vec3(1.0, 0.68, 0.28);
            let tint = cool + (warm - cool) * wm;
            var acc = 0.0;
            var src_acc = vec3(0.0);
            var wsum = 0.0;
            for (var dx = -12; dx <= 12; dx++) {
                let wt = exp(-abs(f32(dx)) * 0.22);
                let q = sample_clamped(pc.x + f32(dx) * step_x, pc.y);
                if q.a > 1e-6 {
                    let qc = q.rgb / q.a;
                    let ql = luma709(qc);
                    let soft = smoothstep_fx(e0, e1, ql);
                    let excess = max(ql - e0, 0.0) * soft;
                    acc += excess * wt;
                    src_acc += qc * ((excess / max(ql, 1e-5)) * wt);
                }
                wsum += wt;
            }
            let inv = intensity / max(wsum, 1e-5);
            let flare = tint * (acc * inv) + src_acc * (inv * 0.35);
            let res = max(o.rgb / a + flare, vec3(0.0));
            return vec4(res * a, a);
        }
        case OP_FILM_STOCK_2383: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let contrast = clamp(u.p0.x, 0.0, 2.0);
            let split_tone = u.p0.y;
            let saturation = u.p0.z;
            let halation = u.p0.w;
            var c = o.rgb / a;
            if halation > 1e-5 {
                var h_acc = 0.0;
                var h_wsum = 0.0;
                for (var dy = -2; dy <= 2; dy++) {
                    for (var dx = -2; dx <= 2; dx++) {
                        let wt = exp(-f32(dx * dx + dy * dy) * 0.4);
                        let q = ld_clamped(p + vec2(dx * 2, dy * 2));
                        if q.a > 1e-6 {
                            let ql = luma709(q.rgb / q.a);
                            h_acc += max(ql - 0.55, 0.0) * wt;
                        }
                        h_wsum += wt;
                    }
                }
                let bleed = (h_acc / max(h_wsum, 1e-5)) * halation * 0.55;
                c = max(c + vec3(1.0, 0.34, 0.08) * bleed, vec3(0.0));
            }
            let e = enc(c);
            let dye = vec3(
                0.94 * e.x + 0.05 * e.y + 0.01 * e.z,
                0.03 * e.x + 0.92 * e.y + 0.05 * e.z,
                0.01 * e.x + 0.06 * e.y + 0.93 * e.z
            );
            var v = e + (dye - e) * (clamp(split_tone, 0.0, 1.0) * 0.75);
            let q = clamp(v, vec3(0.0), vec3(1.0));
            let toe = q * q * (vec3(3.0) - 2.0 * q);
            let film_c = vec3(0.018) + toe * 0.945;
            v = q + (film_c - q) * min(contrast, 1.0);
            if contrast > 1.0 {
                let q2 = clamp(v, vec3(0.0), vec3(1.0));
                let s2 = q2 * q2 * (vec3(3.0) - 2.0 * q2);
                v = q2 + (s2 - q2) * ((contrast - 1.0) * 0.65);
            }
            let l = clamp(0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z, 0.0, 1.0);
            let sh_w = (1.0 - l) * (1.0 - l);
            let hi_w = l * l;
            let sh_push = vec3(-0.045, 0.018, 0.048);
            let hi_push = vec3(0.055, 0.022, -0.042);
            v = v + (sh_push * sh_w + hi_push * hi_w) * split_tone;
            let l2 = 0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z;
            v = vec3(l2) + (v - vec3(l2)) * saturation;
            return vec4(dec(v) * a, a);
        }
        case OP_DEPTH_BOKEH: {
            let o = ld(p);
            let a = o.a;
            let ap = max(u.p0.y, 0.0);
            if a <= 1e-6 || ap <= 1e-4 {
                return o;
            }
            let focus_dist = u.p0.x;
            let highlight_boost = u.p0.z;
            let db = clamp(u.p0.w, 0.0, 1.0);
            let nd = pc / vec2<f32>(s) - vec2(0.5);
            let radial = clamp(sqrt(dot(nd, nd)) * 1.4142135, 0.0, 1.0);
            let l_enc = clamp(linear_to_srgb1(max(luma709(o.rgb / a), 0.0)), 0.0, 1.0);
            let depth = clamp(radial * (1.0 - db) + (1.0 - l_enc) * db, 0.0, 1.0);
            let coc = clamp(abs(depth - focus_dist) * 2.2, 0.0, 1.0);
            let rad = coc * ap;
            if rad < 0.05 {
                return o;
            }
            let step_f = rad * 0.5;
            var acc = vec3(0.0);
            var wsum = 0.0;
            for (var dy = -2; dy <= 2; dy++) {
                for (var dx = -2; dx <= 2; dx++) {
                    let dist2 = dx * dx + dy * dy;
                    let in_disc = select(0.0, 1.0, dist2 <= 5);
                    let q = sample_clamped(pc.x + f32(dx) * step_f, pc.y + f32(dy) * step_f);
                    if q.a > 1e-6 && in_disc > 0.0 {
                        let qc = q.rgb / q.a;
                        let ql = luma709(qc);
                        let spec = 1.0 + highlight_boost * smoothstep_fx(0.45, 1.0, ql) * coc;
                        let wt = in_disc * spec;
                        acc += qc * wt;
                        wsum += wt;
                    }
                }
            }
            if wsum > 1e-5 {
                return vec4(max(acc / wsum, vec3(0.0)) * a, a);
            }
            return o;
        }
        case OP_SPIDERVERSE_STYLE: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let n_minus_1 = max(u.p0.x, 2.0) - 1.0;
            let scale = max(u.p0.y, 1.0);
            let es = max(u.p0.z, 0.0);
            let shift = max(u.p0.w, 0.0);
            let sr = sample_clamped(pc.x + shift, pc.y);
            let sb = sample_clamped(pc.x - shift, pc.y);
            let cr = select(o.x / a, sr.x / max(sr.a, 1e-5), sr.a > 1e-6);
            let cg = o.y / a;
            let cb = select(o.z / a, sb.z / max(sb.a, 1e-5), sb.a > 1e-6);
            let ec = enc(vec3(cr, cg, cb));
            let l_e = clamp(0.2126 * ec.x + 0.7152 * ec.y + 0.0722 * ec.z, 0.0, 1.0);
            let q_l = round_away(l_e * n_minus_1) / n_minus_1;
            let band_scale = min(q_l / max(l_e, 0.04), 2.0);
            let mult = 0.45 + 0.55 * band_scale;
            var cel = clamp(ec * mult, vec3(0.0), vec3(1.0));
            let cel_l = 0.2126 * cel.x + 0.7152 * cel.y + 0.0722 * cel.z;
            cel = clamp(vec3(cel_l) + (cel - vec3(cel_l)) * 1.18, vec3(0.0), vec3(1.0));
            let k_ink = 1.0 - max(max(cel.x, cel.y), cel.z);
            let inv_k = max(1.0 - k_ink, 1e-5);
            let c_ink = clamp((1.0 - cel.x - k_ink) / inv_k, 0.0, 1.0);
            let m_ink = clamp((1.0 - cel.y - k_ink) / inv_k, 0.0, 1.0);
            let y_ink = clamp((1.0 - cel.z - k_ink) / inv_k, 0.0, 1.0);
            let dc = halftone_dot(pc, 0.2617994, scale, c_ink);
            let dm = halftone_dot(pc, 1.3089969, scale, m_ink);
            let dy_d = halftone_dot(pc, 0.0, scale, y_ink);
            let dk = halftone_dot(pc, 0.7853982, scale, k_ink);
            let ht = vec3((1.0 - dc) * (1.0 - dk), (1.0 - dm) * (1.0 - dk), (1.0 - dy_d) * (1.0 - dk));
            let styled = cel + (ht - cel) * 0.38;
            let tl = luma_encoded_at(p + vec2(-1, -1));
            let tc = luma_encoded_at(p + vec2(0, -1));
            let tr = luma_encoded_at(p + vec2(1, -1));
            let ml = luma_encoded_at(p + vec2(-1, 0));
            let mr = luma_encoded_at(p + vec2(1, 0));
            let bl = luma_encoded_at(p + vec2(-1, 1));
            let bc = luma_encoded_at(p + vec2(0, 1));
            let br = luma_encoded_at(p + vec2(1, 1));
            let gx = -tl - 2.0 * ml - bl + tr + 2.0 * mr + br;
            let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            let mag = sqrt(gx * gx + gy * gy);
            let ink_edge = smoothstep_fx(0.18, 0.58, mag * es);
            let ink_col = vec3(0.03, 0.025, 0.05);
            return vec4(dec(styled + (ink_col - styled) * ink_edge) * a, a);
        }
        default: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            return vec4(color_op(op, o.rgb / a) * a, a);
        }
    }
}

@compute @workgroup_size(16, 16)
fn fx_px(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= u.i0.y || id.y >= u.i0.z {
        return;
    }
    let p = vec2<i32>(id.xy);
    textureStore(dst, p, pixel(u.i0.x, p));
}

// A box pass as a running sum along one row (i1.z = 0) or column (1) per invocation: O(1) per
// pixel for any radius, the arithmetic of `effects::box_rows`.
@compute @workgroup_size(64)
fn fx_run(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = size();
    let vertical = u.i1.z != 0u;
    let n = select(s.x, s.y, vertical);
    let lines = select(s.y, s.x, vertical);
    let line = i32(id.x);
    if line >= lines {
        return;
    }
    let r = i32(u.i1.x);
    let repeat = u.i1.y != 0u;
    let inv = 1.0 / f32(2 * r + 1);
    var acc = vec4(0.0);
    for (var i = -r; i <= r; i++) {
        if repeat || (i >= 0 && i < n) {
            let j = clamp(i, 0, n - 1);
            acc += ld(select(vec2(j, line), vec2(line, j), vertical));
        }
    }
    for (var x = 0; x < n; x++) {
        textureStore(dst, select(vec2(x, line), vec2(line, x), vertical), acc * inv);
        let out_i = x - r;
        let in_i = x + r + 1;
        if repeat || out_i >= 0 {
            let j = clamp(out_i, 0, n - 1);
            acc -= ld(select(vec2(j, line), vec2(line, j), vertical));
        }
        if repeat || in_i < n {
            let j = clamp(in_i, 0, n - 1);
            acc += ld(select(vec2(j, line), vec2(line, j), vertical));
        }
    }
}
