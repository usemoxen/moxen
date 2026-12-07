// Shared post-processing shader:
// 1. Bright-pass prefilter + 13-tap / Kawase downsample into HDR bloom pyramid
// 2. 9-tap tent upsample combining bloom pyramid levels
// 3. Final composite into Rune's UI pass:
//    - 1.1 s GPU camera move / zoom-and-crossfade transition (prev -> curr)
//    - HDR bloom addition (dark theme) / subtle atmospheric bloom (light theme)
//    - Reading-column legibility veil keeping headline + composer contrast crisp
//    - ACES Filmic tonemap (dark) / clean white-preserving compression (light)
//    - Blue-noise TPDF dithering against 8-bit banding + srgb_blend encoding

struct PostParams {
    size: vec2f,         // logical points (width, height)
    texel: vec2f,        // 1.0 / src texture pixels
    dark: f32,           // 1.0 dark, 0.0 light
    transition_p: f32,   // 0..1 eased progress (1.0 when settled)
    has_prev: f32,       // 1.0 while transitioning between two scenes
    bloom_strength: f32, // 0.0 when bloom disabled (Low quality)
    bloom_threshold: f32,
    srgb_blend: f32,     // Frame::srgb_blend()
    time: f32,
    opacity: f32,
};

@group(0) @binding(0) var<uniform> post: PostParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var prev_tex: texture_2d<f32>;
@group(0) @binding(3) var bloom_tex: texture_2d<f32>;
@group(0) @binding(4) var dither_tex: texture_2d<f32>;
@group(0) @binding(5) var smp_clamp: sampler;
@group(0) @binding(6) var smp_repeat: sampler;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
};

@vertex fn vs_full(@builtin(vertex_index) idx: u32) -> VsOut {
    let p = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = p[idx];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return VsOut(vec4f(pos, 0.0, 1.0), uv);
}

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c < vec3f(0.04045));
}

fn linear_to_srgb(c: vec3f) -> vec3f {
    let x = max(c, vec3f(0.0));
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055;
    return select(hi, lo, x < vec3f(0.0031308));
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Soft-knee HDR bright pass + Kawase downsample
@fragment fn fs_bloom_prefilter(v: VsOut) -> @location(0) vec4f {
    let t = post.texel;
    var c = textureSample(src_tex, smp_clamp, v.uv).rgb * 4.0;
    c += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x, -t.y)).rgb;
    c += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x, -t.y)).rgb;
    c += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x,  t.y)).rgb;
    c += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x,  t.y)).rgb;
    c = clamp(c * 0.125, vec3f(0.0), vec3f(12.0));
    if post.dark > 0.5 {
        let br = max(max(c.r, c.g), c.b);
        let knee = post.bloom_threshold * 0.5 + 1e-4;
        let soft = clamp(br - post.bloom_threshold + knee, 0.0, 2.0 * knee);
        let soft_k = (soft * soft) / (4.0 * knee + 1e-5);
        let contrib = max(soft_k, br - post.bloom_threshold) / max(br, 1e-4);
        return vec4f(clamp(c * contrib, vec3f(0.0), vec3f(8.0)), 1.0);
    } else {
        // In light mode, bloom only super-white emissive highlights (> 1.0) subtly
        let excess = clamp(c - vec3f(1.0), vec3f(0.0), vec3f(4.0));
        return vec4f(excess, 1.0);
    }
}

// Dual-filter Kawase downsample
@fragment fn fs_bloom_down(v: VsOut) -> @location(0) vec4f {
    let t = post.texel;
    var sum = textureSample(src_tex, smp_clamp, v.uv).rgb * 4.0;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x, -t.y)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x, -t.y)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x,  t.y)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x,  t.y)).rgb;
    return vec4f(sum * 0.125, 1.0);
}

// Dual-filter Kawase upsample (additive blend onto finer level)
@fragment fn fs_bloom_up(v: VsOut) -> @location(0) vec4f {
    let t = post.texel;
    var sum = textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x * 2.0, 0.0)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x * 2.0, 0.0)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(0.0, -t.y * 2.0)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(0.0,  t.y * 2.0)).rgb;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x, -t.y)).rgb * 2.0;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x, -t.y)).rgb * 2.0;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f(-t.x,  t.y)).rgb * 2.0;
    sum += textureSample(src_tex, smp_clamp, v.uv + vec2f( t.x,  t.y)).rgb * 2.0;
    return vec4f(sum / 12.0, 1.0);
}

fn aces_filmic(x: vec3f) -> vec3f {
    // Narkowicz ACES curve, normalized so dark canvas floor stays faithful
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3f(0.0), vec3f(1.0));
}

fn reading_scrim(uv: vec2f) -> f32 {
    // Calm ellipse behind the centered reading column (headline + composer + recent list)
    let pt = uv * post.size;
    let delta = (pt - vec2f(post.size.x * 0.49, post.size.y * 0.54)) / vec2f(1.0, 1.38);
    let r = length(delta) / max(min(post.size.x * 0.36, 490.0), 1.0);
    let strength = select(0.76, 0.74, post.dark > 0.5);
    return (1.0 - smoothstep(0.12, 1.08, r)) * strength;
}

@fragment fn fs_composite(v: VsOut) -> @location(0) vec4f {
    let dark = post.dark > 0.5;
    let canvas_srgb = select(vec3f(1.0), vec3f(16.0, 17.0, 20.0) / 255.0, dark);
    let canvas_lin = srgb_to_linear(canvas_srgb);

    var hdr: vec3f;
    var bloom_uv = v.uv;
    var bloom_scale = 1.0;
    if post.has_prev > 0.5 {
        // 1.1 s GPU camera move matching the prototype's camera transition:
        // outgoing zooms forward toward camera (1.0 -> 1.42), incoming settles in
        // smoothly (1.14 -> 1.0) so both UVs stay strictly within [0, 1] with zero
        // rectangular border clipping, and bloom tracks the incoming scene cleanly.
        let p = post.transition_p;
        let pivot = vec2f(0.74, 0.38);
        let prev_scale = 1.0 + p * 0.42;
        let curr_scale = 1.14 - p * 0.14;
        let uv_prev = clamp((v.uv - pivot) / prev_scale + pivot, vec2f(0.0), vec2f(1.0));
        let uv_curr = clamp((v.uv - pivot) / curr_scale + pivot, vec2f(0.0), vec2f(1.0));
        let c_prev = textureSample(prev_tex, smp_clamp, uv_prev).rgb;
        let c_curr = textureSample(src_tex, smp_clamp, uv_curr).rgb;
        hdr = mix(c_prev, c_curr, p);
        bloom_uv = uv_curr;
        bloom_scale = p;
        // Subtle localized luminance breath centered on the focal pivot (never lifts dark floor)
        let d_piv = length((v.uv - pivot) * vec2f(1.6, 1.0));
        let breath = sin(p * 3.14159265) * exp(-d_piv * d_piv * 3.2);
        if dark {
            hdr += vec3f(0.62, 0.72, 0.96) * breath * 0.025;
        } else {
            hdr = mix(hdr, vec3f(1.0), breath * 0.12);
        }
    } else {
        hdr = textureSample(src_tex, smp_clamp, v.uv).rgb;
    }

    if post.bloom_strength > 0.001 {
        let bloom = clamp(textureSample(bloom_tex, smp_clamp, bloom_uv).rgb, vec3f(0.0), vec3f(8.0));
        hdr += bloom * (post.bloom_strength * bloom_scale);
    }
    hdr = clamp(hdr, vec3f(0.0), vec3f(24.0));

    // Soft legibility scrim over the centered reading column
    let scrim = reading_scrim(v.uv);
    hdr = mix(hdr, canvas_lin, scrim);

    var srgb: vec3f;
    if dark {
        // Preserve exact #101114 canvas floor while tonemapping HDR highlights cleanly
        let above = clamp(hdr - canvas_lin, vec3f(0.0), vec3f(24.0));
        let mapped = canvas_lin + aces_filmic(above * 1.08) * (1.0 - canvas_lin);
        srgb = linear_to_srgb(mapped);
    } else {
        // Preserve crisp #FFFFFF canvas while gently compressing any HDR highlights
        let comp = hdr / (vec3f(1.0) + max(hdr - vec3f(1.0), vec3f(0.0)) * 0.5);
        srgb = linear_to_srgb(clamp(comp, vec3f(0.0), vec3f(1.0)));
    }

    // Triangular blue-noise TPDF dither (+/- 0.75 / 255) to eliminate 8-bit gradient banding
    let px = v.clip.xy;
    let d1 = textureSample(dither_tex, smp_repeat, px / 64.0).rgb;
    let d2 = textureSample(dither_tex, smp_repeat, (px + vec2f(29.0, 47.0)) / 64.0).rgb;
    let tpdf = (d1 + d2 - vec3f(1.0)) * (0.75 / 255.0);
    srgb = clamp(srgb + tpdf, vec3f(0.0), vec3f(1.0));

    let out_rgb = select(srgb_to_linear(srgb), srgb, post.srgb_blend > 0.5);
    return vec4f(out_rgb * post.opacity, post.opacity);
}
