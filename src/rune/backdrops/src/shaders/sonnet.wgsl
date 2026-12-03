// Sonnet — fourteen strings of light woven into a sweeping silk ribbon (ABAB CDCD EFEF GG).
// Recites one line at a time in iambic pentameter (10 syllables, stressed beats brighter),
// rings with travelling pluck waves and sympathetic rhyme-partner vibration, turns gold
// at the closing couplet (volta), drifts soft rim-lit bokeh behind, and bends/strums under pointer.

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
const LINE_S: f32 = 2.6;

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

fn hash(n: u32) -> f32 {
    var x = n;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

fn rhyme_group(i: i32) -> i32 {
    // ABAB CDCD EFEF GG
    let tbl = array<i32, 14>(0, 1, 0, 1, 2, 3, 2, 3, 4, 5, 4, 5, 6, 6);
    return tbl[clamp(i, 0, 13)];
}

fn rhyme_partner(i: i32) -> i32 {
    let tbl = array<i32, 14>(2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 13, 12);
    return tbl[clamp(i, 0, 13)];
}

fn rhyme_color(group: i32, dark: bool) -> vec3f {
    if dark {
        let cols = array<vec3f, 7>(
            vec3f(0.46, 0.62, 1.00), // A sapphire-periwinkle
            vec3f(0.76, 0.52, 1.00), // B lavender
            vec3f(0.32, 0.88, 0.84), // C luminous teal
            vec3f(1.00, 0.64, 0.36), // D warm amber
            vec3f(0.54, 0.78, 1.00), // E sky
            vec3f(0.98, 0.48, 0.74), // F rose
            vec3f(1.00, 0.82, 0.42), // G volta gold
        );
        return cols[clamp(group, 0, 6)];
    } else {
        let cols = array<vec3f, 7>(
            vec3f(0.18, 0.36, 0.84), // A cobalt
            vec3f(0.46, 0.24, 0.78), // B amethyst
            vec3f(0.06, 0.50, 0.48), // C deep teal
            vec3f(0.78, 0.36, 0.12), // D terracotta amber
            vec3f(0.16, 0.46, 0.78), // E cerulean
            vec3f(0.72, 0.20, 0.46), // F rosewood
            vec3f(0.70, 0.44, 0.04), // G antique gold
        );
        return cols[clamp(group, 0, 6)];
    }
}

fn ribbon_spine(ux: f32, t: f32, h: f32) -> vec2f {
    // Sweeps along the bottom, rising cleanly up the far-right flank clear of Recent rows
    let u3 = ux * ux * ux;
    let centre = h * (0.955 - 0.24 * u3)
        + sin(ux * 3.4 + t * 0.14) * h * 0.026
        + sin(ux * 7.2 - t * 0.19) * h * 0.009;
    let twist = cos(ux * 5.0 - t * 0.22 + 0.55);
    return vec2f(centre, twist);
}

fn string_y(i: i32, ux: f32, t: f32, h: f32, pluck_amp: f32) -> f32 {
    let sp = ribbon_spine(ux, t, h);
    let off = (f32(i) - 6.5) / 6.5;
    let fan = h * 0.044;
    var y = sp.x + off * fan * sp.y + sin(ux * 11.0 + f32(i) * 0.65 + t * 0.45) * 1.4;
    // Travelling pluck harmonic wave
    let vib = pluck_amp * sin(ux * PI * 9.0 - t * 13.0) * sin(clamp(ux, 0.0, 1.0) * PI) * 8.5;
    y += vib;
    // Pointer fingertip deflection
    if u.pointer_active > 0.5 {
        let px = ux * u.size.x;
        let dx = px - u.pointer.x;
        let dy = y - u.pointer.y;
        let d = sqrt(dx * dx + dy * dy);
        if d < 110.0 {
            let k = 1.0 - d / 110.0;
            let push = k * k * 24.0 * sign(dy + 0.001);
            y += push + clamp(u.pointer_vel.y, -10.0, 10.0) * k * k * 1.6;
        }
    }
    return y;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let ux = in.pt.x / w;
    let uy = in.pt.y / h;
    let t = u.time;

    // Recitation clock: 14 lines × LINE_S seconds
    let cycle = LINE_S * 14.0;
    let t_mod = t - floor(t / cycle) * cycle;
    let active_line = i32(floor(t_mod / LINE_S)) % 14;
    let line_age = t_mod - f32(active_line) * LINE_S;
    let prev_line = (active_line + 13) % 14;
    let active_partner = rhyme_partner(active_line);
    let volta = select(0.0, clamp((t_mod - LINE_S * 12.0) / LINE_S, 0.0, 1.0), active_line >= 12);

    let sp = ribbon_spine(ux, t, h);
    let d_ribbon = abs(in.pt.y - sp.x) / max(h * 0.14, 1.0);
    let ribbon_haze = exp(-d_ribbon * d_ribbon * 1.6);

    // Subtle twilight/watercolor haze hugging the ribbon
    let n_soft = textureSampleLevel(noise_tex, smp_repeat, vec2f(ux * 1.1 + t * 0.005, uy * 1.1), 2.0).rg;
    var col = canvas_lin;
    if dark {
        let haze_tint = mix(vec3f(0.10, 0.08, 0.24), vec3f(0.24, 0.16, 0.07), volta);
        col += haze_tint * ribbon_haze * (0.38 + 0.35 * n_soft.r);
        let dusk = smoothstep(0.45, 1.0, uy) * 0.025;
        col += vec3f(0.14, 0.08, 0.22) * dusk;
    } else {
        let wash = mix(vec3f(0.56, 0.58, 0.88), vec3f(0.86, 0.72, 0.42), volta);
        col = mix(col, wash, clamp(ribbon_haze * 0.10 * (0.7 + 0.5 * n_soft.r), 0.0, 0.14));
    }

    // Soft rim-lit bokeh discs drifting upward in the lower-right/lower-left atmosphere
    let bokeh_count = select(9, 4, u.quality < 0.5);
    for (var b = 0; b < 9; b++) {
        if b >= bokeh_count { break; }
        let seed = u32(b) * 19u + 101u;
        let rad = 16.0 + hash(seed) * 34.0;
        let speed = 5.0 + hash(seed + 1u) * 9.0;
        let span = h + rad * 4.0;
        let by = h + rad * 2.0 - fract((hash(seed + 2u) * span + t * speed) / span) * span;
        let bx = w * (0.08 + hash(seed + 3u) * 0.88) + sin(t * 0.18 + f32(b) * 1.7) * 26.0;
        let dist = length(in.pt - vec2f(bx, by));
        if dist < rad + 8.0 {
            let disc = 1.0 - smoothstep(rad * 0.65, rad + 6.0, dist);
            let rim = smoothstep(rad * 0.40, rad * 0.92, dist) * disc;
            let bcol = rhyme_color(b % 7, dark);
            let lum = (disc * 0.018 + rim * 0.026) * smoothstep(0.15, 0.72, uy);
            if dark {
                col += bcol * lum;
            } else {
                col = mix(col, bcol, clamp(lum * 0.45, 0.0, 0.07));
            }
        }
    }

    // 14 silk light strings — fast vertical band early-out skips ~80% of screen pixels
    let gold_col = select(vec3f(0.76, 0.52, 0.08), vec3f(1.0, 0.84, 0.44), dark);
    let du = 1.5 / w;
    var light_acc = vec3f(0.0);
    var ink_alpha = 0.0;
    var ink_col = vec3f(0.0);

    if abs(in.pt.y - sp.x) < h * 0.14 + 48.0 {
        for (var i = 0; i < 14; i++) {
            var pluck = 0.0;
            if i == active_line {
                pluck = exp(-line_age * 1.15);
            } else if i == active_partner {
                pluck = 0.48 * exp(-max(line_age - 0.10, 0.0) * 1.25);
            } else if i == prev_line {
                pluck = 0.35 * exp(-(line_age + LINE_S) * 0.9);
            }
            if u.pointer_active > 0.5 {
                let pd = abs(in.pt.x - u.pointer.x);
                let near_p = exp(-pd * pd / (120.0 * 120.0));
                pluck = max(pluck, near_p * 0.35);
            }

            let y0 = string_y(i, ux, t, h, pluck);
            let y1 = string_y(i, ux + du, t, h, pluck);
            let slope = (y1 - y0) / 1.5;
            let perp_d = abs(in.pt.y - y0) / sqrt(1.0 + slope * slope);

            let base_c = rhyme_color(rhyme_group(i), dark);
            let scol = mix(base_c, gold_col, volta * 0.72);
            let is_reading = select(0.0, 1.0, i == active_line);

            let core_w = select(1.05, 0.88, dark) + is_reading * 0.42 + pluck * 0.28;
            let core = exp(-(perp_d * perp_d) / (core_w * core_w));
            let halo_w = 5.0 + is_reading * 3.2 + pluck * 2.5;
            let halo = exp(-perp_d / halo_w);

            let gain = 0.34 + is_reading * 0.58 + pluck * 0.36;
            if dark {
                light_acc += scol * (core * gain * 0.92 + halo * gain * 0.11);
                if is_reading > 0.5 {
                    light_acc += vec3f(1.0, 0.96, 0.90) * exp(-(perp_d * perp_d) / 0.42) * 0.45;
                }
            } else {
                let a = clamp(core * (0.48 + is_reading * 0.36 + pluck * 0.20) + halo * (0.045 + is_reading * 0.04), 0.0, 0.92);
                ink_col += scol * a;
                ink_alpha += a;
            }
        }

        // Ten iambic-pentameter syllable pearls lighting left-to-right along the recited line
        let syl_progress = clamp(line_age / LINE_S, 0.0, 1.0) * 10.0;
        let active_c = mix(rhyme_color(rhyme_group(active_line), dark), gold_col, volta * 0.72);
        let active_pluck = exp(-line_age * 1.15);
        for (var k = 0; k < 10; k++) {
            let kf = f32(k);
            if kf > syl_progress { break; }
            let birth = clamp((syl_progress - kf) * 1.8, 0.0, 1.0);
            let fade = exp(-max(syl_progress - kf - 0.5, 0.0) * 0.24);
            let stressed = (k % 2) == 1;
            let su = 0.09 + kf * 0.088;
            let sx = su * w;
            let sy = string_y(active_line, su, t, h, active_pluck);
            let d_s = length(in.pt - vec2f(sx, sy));
            let r_core = select(3.0, 5.0, stressed);
            let r_halo = select(13.0, 22.0, stressed);
            let orb = (exp(-(d_s * d_s) / (r_core * r_core)) * 1.45 + exp(-d_s / r_halo) * 0.28) * birth * fade;
            let weight = select(0.55, 1.0, stressed);
            if dark {
                light_acc += mix(active_c, vec3f(1.0, 0.97, 0.92), 0.52) * orb * weight * 1.25;
            } else {
                let a = clamp(orb * weight * 0.52, 0.0, 0.85);
                ink_col += active_c * a;
                ink_alpha += a;
            }
        }
    }

    if dark {
        // Soft-compress dense twist crossovers so individual rhyme hues stay rich and jewel-like
        col += light_acc / (vec3f(1.0) + light_acc * 0.28);
    } else if ink_alpha > 0.001 {
        let avg_ink = ink_col / ink_alpha;
        let blended = 1.0 - exp(-ink_alpha * 0.88);
        col = mix(col, avg_ink, clamp(blended, 0.0, 0.92));
    }

    return vec4f(col, 1.0);
}
