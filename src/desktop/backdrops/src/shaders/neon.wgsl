// Neon (Ne, Z=10) — architectural noble-gas light sculpture in a quiet obsidian gallery.
// Uses analytical gradient-normalized smooth curves (zero polyline kinks, <1 ms GPU) for
// two hand-bent continuous neon glass tubes sweeping across the right flank in authentic
// 585–640 nm vermilion-scarlet, coral-amber, and electric crimson-magenta halation,
// carrying slow-drifting Liesegang plasma striations, soft midnight-cobalt gallery haze,
// a seamless diffused matte-glass floor sheen, and smooth-fading pointer ionization.

struct SceneUniforms {
    size: vec2f,
    time: f32,
    dark: f32,
    quality: f32,
    variant: f32,
    pointer: vec2f,
    pointer_vel: vec2f,
    pointer_active: f32,
    scale: f32,
    extra: vec4f,
    sky: vec4f,
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318530;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) pt: vec2f,
};

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let tri = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = tri[vi];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return VsOut(vec4f(pos, 0.0, 1.0), uv * u.size);
}

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c < vec3f(0.04045));
}

fn tube_a_x(s: f32, w: f32, t: f32) -> f32 {
    let ph = 0.25 + t * 0.07;
    return w * (0.77 + 0.105 * sin(s * PI * 1.45 + ph) - 0.032 * cos(s * PI * 2.0 + 0.3));
}

fn tube_a_dx_ds(s: f32, w: f32, t: f32) -> f32 {
    let ph = 0.25 + t * 0.07;
    return w * (0.105 * PI * 1.45 * cos(s * PI * 1.45 + ph) + 0.032 * PI * 2.0 * sin(s * PI * 2.0 + 0.3));
}

// Analytical Tube A: sweeping vertical architectural S-arch in the right third.
// Uses two Newton closest-point projections onto the clamped curve for C1-seamless Euclidean distance.
fn eval_tube_a(p: vec2f, w: f32, h: f32, t: f32) -> vec4f {
    let y0 = h * 0.09;
    let y1 = h * 0.83;
    let span = max(y1 - y0, 1.0);
    let s_raw = (p.y - y0) / span;
    var s = clamp(s_raw, 0.0, 1.0);
    for (var it = 0; it < 2; it++) {
        let cx = tube_a_x(s, w, t);
        let cy = y0 + s * span;
        let tx = tube_a_dx_ds(s, w, t);
        let ty = span;
        let step = ((p.x - cx) * tx + (p.y - cy) * ty) / max(tx * tx + ty * ty, 1.0);
        s = clamp(s + step, 0.0, 1.0);
    }
    let pt_c = vec2f(tube_a_x(s, w, t), y0 + s * span);
    let d = length(p - pt_c);
    let z = sin(s * PI * 1.5 - 0.3 + t * 0.09);
    return vec4f(d, s, z, s_raw);
}

fn tube_b_y(s: f32, h: f32, t: f32) -> f32 {
    let ph = 0.20 + t * 0.08;
    return h * (0.69 - 0.48 * s + 0.105 * sin(s * PI * 1.25 + ph));
}

fn tube_b_dy_ds(s: f32, h: f32, t: f32) -> f32 {
    let ph = 0.20 + t * 0.08;
    return h * (-0.48 + 0.105 * PI * 1.25 * cos(s * PI * 1.25 + ph));
}

// Analytical Tube B: companion sweeping diagonal arc weaving across Tube A.
fn eval_tube_b(p: vec2f, w: f32, h: f32, t: f32) -> vec4f {
    let x0 = w * 0.59;
    let x1 = w * 0.94;
    let span = max(x1 - x0, 1.0);
    let s_raw = (p.x - x0) / span;
    var s = clamp(s_raw, 0.0, 1.0);
    for (var it = 0; it < 2; it++) {
        let cx = x0 + s * span;
        let cy = tube_b_y(s, h, t);
        let tx = span;
        let ty = tube_b_dy_ds(s, h, t);
        let step = ((p.x - cx) * tx + (p.y - cy) * ty) / max(tx * tx + ty * ty, 1.0);
        s = clamp(s + step, 0.0, 1.0);
    }
    let pt_c = vec2f(x0 + s * span, tube_b_y(s, h, t));
    let d = length(p - pt_c);
    let z = cos(s * PI * 1.4 + 0.4 - t * 0.08);
    return vec4f(d, s, z, s_raw);
}

fn shade_tube(
    res: vec4f,
    primary: vec3f,
    halo_c: vec3f,
    core_c: vec3f,
    t: f32,
    phase: f32,
    surge: f32,
    s_px: f32,
    px: f32,
    dark: bool,
) -> vec3f {
    let d = res.x;
    let s = res.y;
    let s_raw = res.w;
    let depth = 0.80 + 0.22 * res.z;
    // Taper ONLY the tight glass bore at the tips using projected `s`;
    // outer volumetric halo uses purely continuous Euclidean distance `d` (zero cutoff seams!)
    let tip_fade = smoothstep(0.0, 0.12, s) * smoothstep(1.0, 0.88, s);
    let stria = 0.86 + 0.14 * sin(s * 32.0 - t * 2.1 + phase);
    let wave = 1.0 + surge * 0.50 * exp(-pow((s - fract(t * 0.20 + phase)) * 5.0, 2.0));
    let mod_bore = tip_fade * stria * wave * depth;
    let mod_halo = wave * depth;

    let bore_w = max(4.2 * s_px * depth, px * 2.2);
    let inner_w = bore_w * 0.45;
    let bore = exp(-(d * d) / (bore_w * bore_w));
    let inner = exp(-(d * d) / (inner_w * inner_w));
    let near_halo = exp(-d / (22.0 * s_px * depth));
    let wide_halo = exp(-d / (74.0 * s_px));
    let room_spill = exp(-d / (185.0 * s_px));

    if dark {
        return primary * (bore * 0.88 * mod_bore + near_halo * 0.32 * mod_halo)
            + halo_c * (wide_halo * 0.17 + room_spill * 0.05) * mod_halo
            + core_c * inner * 0.58 * mod_bore;
    } else {
        return primary * (bore * 0.78 * mod_bore + near_halo * 0.20 * mod_halo)
            + halo_c * (wide_halo * 0.09) * mod_halo;
    }
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let min_dim = min(w, h);
    let s_px = clamp(min_dim / 900.0, 0.55, 1.35);
    let px = 1.0 / max(u.scale, 1.0);
    let t = u.time;

    let surge = pow(max(sin(t * (TAU / 18.0)), 0.0), 10.0);

    // Authentic Ne 585–640 nm spectral palette
    let vermilion = srgb_to_linear(vec3f(1.00, 0.22, 0.08)); // 640 nm neon red-orange
    let coral     = srgb_to_linear(vec3f(1.00, 0.46, 0.16)); // 585 nm warm amber-coral
    let magenta   = srgb_to_linear(vec3f(0.88, 0.10, 0.36)); // electric crimson-rose halation
    let core_hot  = srgb_to_linear(vec3f(1.00, 0.92, 0.84)); // warm incandescent plasma centerline
    let cobalt    = srgb_to_linear(vec3f(0.08, 0.15, 0.32)); // cool midnight-cobalt room contrast

    var col = canvas_lin;

    // Quiet midnight-cobalt architectural atmosphere so warm neon stays vibrant, never brown
    let room_n = textureSampleLevel(noise_tex, smp_repeat, in.pt / (min_dim * 0.85) + vec2f(t * 0.003, 0.0), 2.2).rg;
    let sculpt_d = length((in.pt - vec2f(w * 0.78, h * 0.44)) / vec2f(w * 0.34, h * 0.50));
    let room_env = exp(-sculpt_d * sculpt_d * 1.15);
    if dark {
        col += cobalt * (0.14 + 0.10 * room_n.r) * exp(-length((in.pt - vec2f(w * 0.65, h * 0.30)) / (min_dim * 0.85)));
        col += magenta * room_env * (0.042 + 0.022 * room_n.g + surge * 0.014);
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.98, 0.91, 0.90)), clamp(room_env * 0.24, 0.0, 0.26));
    }

    // Analytical evaluation of both infinitely-smooth bent neon tubes
    let ta = eval_tube_a(in.pt, w, h, t);
    let tb = eval_tube_b(in.pt, w, h, t);
    let light_a = shade_tube(ta, vermilion, magenta, core_hot, t, 0.0, surge, s_px, px, dark);
    let light_b = shade_tube(tb, coral, vermilion, core_hot, t, 2.3, surge, s_px, px, dark);

    // Seamless velvety matte-glass floor sheen along the bottom (no hard horizon line)
    let floor_zone = smoothstep(h * 0.76, h * 0.99, in.pt.y);
    var floor_spill = vec3f(0.0);
    if floor_zone > 0.005 {
        let refl_y = h * 0.84 - (in.pt.y - h * 0.84) * 1.55;
        let blur_off = (room_n.r - 0.5) * 34.0 * floor_zone;
        let refl_pt = vec2f(in.pt.x + blur_off, refl_y);
        let ra = eval_tube_a(refl_pt, w, h, t);
        let rb = eval_tube_b(refl_pt, w, h, t);
        let ga = exp(-ra.x / (56.0 * s_px)) * 0.42 + exp(-ra.x / (145.0 * s_px)) * 0.15;
        let gb = exp(-rb.x / (56.0 * s_px)) * 0.36 + exp(-rb.x / (145.0 * s_px)) * 0.13;
        floor_spill = (mix(vermilion, magenta, 0.44) * ga + mix(coral, vermilion, 0.45) * gb) * floor_zone * 0.24;
    }

    // Subtle capacitive ionized glow under moving pointer (fades cleanly to zero when idle)
    var ptr_glow = vec3f(0.0);
    if u.pointer_active > 0.01 {
        let dp = length(in.pt - u.pointer);
        if dp < 170.0 {
            let fade = smoothstep(170.0, 14.0, dp) * u.pointer_active;
            let ion = (exp(-(dp * dp) / 360.0) * 0.44 + exp(-dp / 44.0) * 0.22) * fade;
            ptr_glow = mix(vermilion, magenta, 0.48) * ion * 0.70 + core_hot * exp(-(dp * dp) / 52.0) * fade * 0.24;
        }
    }

    if dark {
        let total = light_a + light_b * 0.84 + floor_spill + ptr_glow;
        let peak = max(max(total.r, total.g), total.b);
        col += total / (1.0 + peak * 0.24);
    } else {
        let ink_a = clamp(length(light_a) * 0.74, 0.0, 0.85);
        let ink_b = clamp(length(light_b) * 0.64, 0.0, 0.78);
        let ink_p = clamp(length(ptr_glow) * 0.45, 0.0, 0.45);
        col = mix(col, srgb_to_linear(vec3f(0.86, 0.20, 0.12)), ink_a);
        col = mix(col, srgb_to_linear(vec3f(0.88, 0.36, 0.14)), ink_b);
        col = mix(col, srgb_to_linear(vec3f(0.82, 0.16, 0.36)), ink_p);
    }

    return vec4f(col, 1.0);
}
