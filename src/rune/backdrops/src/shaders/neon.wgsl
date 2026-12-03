// Neon (Ne, Z=10) — high-voltage noble-gas discharge (585-640 nm) in a
// midnight-cobalt obsidian darkroom. Three interlocking 3D-projected precessing
// neon orbital rings with moving plasma striations around a pulsing cathode core,
// braided left-flank plasma tubes, rippled obsidian floor reflections, and forked
// capacitive high-voltage plasma arcs leaping to the pointer.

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

// Evaluate distance and plasma striation on a 3D-tilted projected orbital ring.
// Returns vec3f(core_intensity, halo_intensity, depth_factor)
fn eval_ring(
    pt: vec2f,
    center: vec2f,
    rad: f32,
    roll: f32,
    squash: f32,
    striation_freq: f32,
    striation_speed: f32,
    t: f32,
    s_px: f32,
) -> vec3f {
    let rel = pt - center;
    let cr = cos(roll);
    let sr = sin(roll);
    // Rotate into ellipse local frame
    let ex = rel.x * cr + rel.y * sr;
    let ey = -rel.x * sr + rel.y * cr;

    // Distance to ellipse (rad, rad * squash) via accurate gradient normalization
    let rx = rad;
    let ry = max(rad * squash, 8.0 * s_px);
    let nx = ex / rx;
    let ny = ey / ry;
    let ell = sqrt(nx * nx + ny * ny);
    let grad_len = max(length(vec2f(nx / rx, ny / ry)), 1e-4);
    let dist = abs(ell - 1.0) / grad_len;

    let ang = atan2(ny, nx);
    // Depth cue: lower-front half (sin(ang) > 0) sits closer to viewer than back half
    let depth = 0.68 + 0.36 * sin(ang);
    // Counter-rotating moving plasma striations (classic neon discharge beads)
    let stria = 0.72 + 0.34 * sin(ang * striation_freq - t * striation_speed);
    // High-energy orbiting discharge packet
    let packet = pow(max(0.5 + 0.5 * cos(ang - t * striation_speed * 0.25), 0.0), 10.0) * 0.95;
    let mod_val = (stria + packet) * depth;

    let core_w = 1.65 * max(s_px, 0.55) * depth;
    let core = exp(-(dist * dist) / (core_w * core_w)) * mod_val;
    let halo = (exp(-dist / (11.0 * s_px * depth)) * 0.40 + exp(-dist / (32.0 * s_px)) * 0.11) * mod_val;
    return vec3f(core, halo, depth);
}

// Evaluates the entire neon tube assembly (rings + cathode core + left braided filaments)
// at any point `p` — called both directly above floor and mirrored for glossy floor reflections!
fn eval_neon_scene(p: vec2f, w: f32, h: f32, t: f32, dark: bool) -> vec3f {
    let min_dim = min(w, h);
    let s_px = clamp(min_dim / 900.0, 0.32, 1.5);
    let c = vec2f(w * 0.80, h * 0.35);
    let r_main = min_dim * 0.255;

    // Periodic high-voltage excitation surge every 18 s
    let surge = pow(max(sin(t * (TAU / 18.0)), 0.0), 12.0) * 0.45;

    let vermilion = srgb_to_linear(vec3f(1.00, 0.16, 0.04)); // 640 nm neon scarlet
    let magenta   = srgb_to_linear(vec3f(0.98, 0.08, 0.44)); // electric crimson-magenta halo
    let amber     = srgb_to_linear(vec3f(1.00, 0.48, 0.08)); // 585 nm hot yellow-orange sheath
    let hot_core  = select(
        srgb_to_linear(vec3f(0.96, 0.10, 0.16)),
        srgb_to_linear(vec3f(1.00, 0.95, 0.84)),
        dark,
    ); // incandescent plasma centerline (crisp crimson core in light theme)

    var acc = vec3f(0.0);

    // Ring 1: steeply tilted 640 nm vermilion-scarlet primary orbital
    let r1 = eval_ring(
        p, c, r_main,
        -0.44 + 0.09 * sin(t * 0.17),
        0.38 + 0.06 * sin(t * 0.23),
        8.0, 3.8, t, s_px,
    );
    acc += vermilion * (r1.x * 1.45 + r1.y * 0.55) + magenta * (r1.y * 0.52) + hot_core * pow(max(r1.x, 0.0), 2.4) * 0.85;

    // Ring 2: counter-tilted interlocking electric-magenta orbital
    let r2 = eval_ring(
        p, c, r_main * 0.94,
        0.54 + 0.09 * cos(t * 0.15),
        0.41 + 0.06 * cos(t * 0.21 + 1.1),
        7.0, -4.2, t, s_px,
    );
    acc += magenta * (r2.x * 1.35 + r2.y * 0.62) + vermilion * (r2.y * 0.28) + hot_core * pow(max(r2.x, 0.0), 2.4) * 0.78;

    // Ring 3: sleek equatorial 585 nm amber-vermilion plasma belt
    let r3 = eval_ring(
        p, c, r_main * 0.76,
        0.04 + 0.07 * sin(t * 0.19 + 2.0),
        0.24 + 0.05 * sin(t * 0.27),
        6.0, 5.2, t, s_px,
    );
    acc += amber * (r3.x * 1.30 + r3.y * 0.45) + vermilion * (r3.y * 0.40) + hot_core * pow(max(r3.x, 0.0), 2.4) * 0.82;

    // Pulsing cathode nucleus at center of the interlocking rings
    let dc = length(p - c) / s_px;
    if dc < 240.0 {
        let pulse = 0.85 + 0.15 * sin(t * 2.2) + surge;
        let core_orb = exp(-(dc * dc) / 55.0) * 1.6 + exp(-dc / 24.0) * 0.46;
        acc += (hot_core * exp(-(dc * dc) / 28.0) * 1.45 + mix(vermilion, magenta, 0.42) * core_orb) * pulse;
    }

    // Slender braided pair of undulating plasma filaments sweeping up the far-left flank
    if p.x < w * 0.22 {
        let uy = p.y / h;
        let base_x = w * (0.075 + 0.022 * sin(uy * 4.5 + t * 0.28));
        for (var k = 0; k < 2; k++) {
            let sgn = select(-1.0, 1.0, k == 0);
            let fx = base_x + sgn * (14.0 * s_px) * sin(uy * 10.5 - t * 0.85 + f32(k) * 0.6);
            let dx = abs(p.x - fx) / s_px;
            let wave = 0.70 + 0.38 * sin(uy * 18.0 - t * 3.8 * sgn);
            let fade_ends = smoothstep(0.02, 0.16, uy) * smoothstep(0.84, 0.70, uy);
            let tube_core = exp(-(dx * dx) / 2.2) * wave * fade_ends;
            let tube_halo = (exp(-dx / 10.5) * 0.32 + exp(-dx / 28.0) * 0.08) * wave * fade_ends;
            let tc = select(magenta, vermilion, k == 0);
            acc += tc * (tube_core * 1.2 + tube_halo * 0.62) + hot_core * pow(max(tube_core, 0.0), 2.5) * 0.65;
        }
    }

    acc *= (1.0 + surge);
    if !dark {
        acc *= 0.85;
    }
    return acc;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let floor_y = h * 0.82;

    var col = canvas_lin;

    // Cool midnight-cobalt darkroom atmosphere tightly hugged to the tubes so the reading column stays crisp
    let c = vec2f(w * 0.80, h * 0.35);
    let d_c = length((in.pt - c) / (min(w, h) * 0.52));
    if dark {
        let cobalt = srgb_to_linear(vec3f(0.03, 0.14, 0.38)) * exp(-d_c * d_c * 1.35) * 0.22;
        let mag_haze = srgb_to_linear(vec3f(0.58, 0.04, 0.26)) * exp(-d_c * d_c * 2.8) * 0.055;
        col += cobalt + mag_haze;
    } else {
        let cool_wash = srgb_to_linear(vec3f(0.94, 0.95, 0.98));
        col = mix(col, cool_wash, exp(-d_c * d_c * 1.6) * 0.26);
    }

    if in.pt.y < floor_y {
        let neon = eval_neon_scene(in.pt, w, h, t, dark);

        // Pointer high-voltage capacitive discharge arc from cathode core to cursor
        var arc_col = vec3f(0.0);
        if u.pointer_active > 0.5 {
            let a = c;
            let b = u.pointer;
            let ab = b - a;
            let len = max(length(ab), 1.0);
            let dir = ab / len;
            let perp = vec2f(-dir.y, dir.x);
            let proj = dot(in.pt - a, dir);
            let u_seg = clamp(proj / len, 0.0, 1.0);
            if proj > -16.0 && proj < len + 16.0 {
                let env = sin(u_seg * PI);
                let n_arc = textureSampleLevel(noise_tex, smp_repeat, vec2f(u_seg * 2.8 - t * 1.6, 0.37), 0.2).b - 0.5;
                let jag = (n_arc * 42.0 + sin(u_seg * 22.0 - t * 14.0) * 6.0) * env;
                let across = abs(dot(in.pt - a, perp) - jag);
                let bolt = exp(-(across * across) / 2.2) * 1.6 + exp(-across / 12.0) * 0.42;
                let end_mask = smoothstep(-8.0, 6.0, proj) * smoothstep(len + 8.0, len - 6.0, proj);
                let verm = srgb_to_linear(vec3f(1.00, 0.20, 0.08));
                let pink = srgb_to_linear(vec3f(1.00, 0.14, 0.52));
                arc_col += (mix(verm, pink, u_seg) * bolt + vec3f(1.0, 0.94, 0.86) * exp(-(across * across) / 0.8)) * end_mask;
            }
            // Hot capacitive contact glow at pointer tip
            let dp = length(in.pt - b);
            if dp < 60.0 {
                let tip = (exp(-(dp * dp) / 36.0) * 1.5 + exp(-dp / 16.0) * 0.45) * smoothstep(60.0, 6.0, dp);
                arc_col += srgb_to_linear(vec3f(1.00, 0.22, 0.52)) * tip;
            }
        }

        let total = neon + arc_col;
        if dark {
            col += total;
        } else {
            let energy = max(max(total.r, total.g), total.b);
            let ink_a = clamp(1.0 - exp(-energy * 1.15), 0.0, 0.96);
            let norm_c = total / max(energy, 1e-4);
            col = mix(col, norm_c * 0.86, ink_a);
        }
    } else {
        // Glossy rippled obsidian floor reflecting the neon tubes in liquid-glass streaks
        let depth = clamp((in.pt.y - floor_y) / max(h - floor_y, 1.0), 0.0, 1.0);
        let rn = textureSampleLevel(
            noise_tex,
            smp_repeat,
            vec2f(in.pt.x / 180.0, (in.pt.y - floor_y) / 22.0 - t * 0.02),
            0.7,
        ).rg;
        let rx = in.pt.x + (rn.r - 0.5) * (24.0 + depth * 36.0);
        let ry = floor_y - (in.pt.y - floor_y) * 3.35 + (rn.g - 0.5) * 14.0;
        let refl = eval_neon_scene(vec2f(rx, ry), w, h, t, dark);
        let atten = exp(-depth * 1.45) * (0.44 + 0.20 * rn.r);

        // Subtle darkroom floor horizon gleam
        let seam = exp(-pow((in.pt.y - floor_y) / 1.4, 2.0));
        if dark {
            col = mix(col, srgb_to_linear(vec3f(0.02, 0.03, 0.07)), 0.65);
            col += refl * atten;
            col += srgb_to_linear(vec3f(0.24, 0.36, 0.64)) * seam * 0.20;
        } else {
            col = mix(col, srgb_to_linear(vec3f(0.94, 0.95, 0.97)), 0.65);
            let r_e = max(max(refl.r, refl.g), refl.b);
            let ra = clamp(1.0 - exp(-r_e * atten * 1.05), 0.0, 0.52);
            col = mix(col, (refl / max(r_e, 1e-4)) * 0.85, ra);
            col = mix(col, srgb_to_linear(vec3f(0.76, 0.78, 0.84)), seam * 0.45);
        }
    }

    return vec4f(col, 1.0);
}
