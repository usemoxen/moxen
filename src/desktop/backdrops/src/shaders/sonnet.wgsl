// Sonnet — the "little song", drawn as its own anatomy (faithful to TUI sonnet.ts).
// Fourteen silk light-strings woven into a sweeping diagonal ribbon that twists
// through itself across the viewport, coloured by the Shakespearean rhyme scheme
// (ABAB CDCD EFEF GG: rose, lavender, teal, amber, sky, mint, gold). Recites one
// line every 3 s in iambic pentameter with sympathetic rhyme-partner vibration,
// soft twilight bokeh discs drifting behind, and fingertip deflection under pointer.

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
const LINE_S: f32 = 3.0;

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

// Linearized Shakespearean rhyme palette matching TUI sonnet.ts
fn rhyme_color(group: i32, dark: bool) -> vec3f {
    if dark {
        let cols = array<vec3f, 7>(
            vec3f(1.00, 0.50, 0.60), // A rose
            vec3f(0.66, 0.56, 1.00), // B lavender
            vec3f(0.36, 0.86, 0.84), // C luminous teal
            vec3f(1.00, 0.72, 0.38), // D warm amber
            vec3f(0.48, 0.70, 1.00), // E sky
            vec3f(0.52, 0.95, 0.68), // F mint
            vec3f(1.00, 0.86, 0.56), // G volta gold
        );
        return srgb_to_linear(cols[clamp(group, 0, 6)]);
    } else {
        let cols = array<vec3f, 7>(
            vec3f(0.76, 0.24, 0.42), // A rosewood
            vec3f(0.44, 0.28, 0.78), // B amethyst
            vec3f(0.08, 0.52, 0.50), // C deep teal
            vec3f(0.78, 0.40, 0.12), // D amber ochre
            vec3f(0.18, 0.44, 0.80), // E cerulean
            vec3f(0.12, 0.56, 0.34), // F sage mint
            vec3f(0.70, 0.48, 0.08), // G antique gold
        );
        return srgb_to_linear(cols[clamp(group, 0, 6)]);
    }
}

// Sweeping diagonal silk ribbon matching TUI sonnet.ts: rises gently from lower-left to upper-right
// and twists gracefully through itself so all 14 coloured strands fan open cleanly.
fn ribbon_spine(ux: f32, t: f32, h: f32) -> vec2f {
    let centre = h * (0.64 - 0.40 * ux)
        + sin(ux * 4.2 + t * 0.11) * h * 0.068
        + sin(ux * 8.8 - t * 0.16) * h * 0.022;
    let twist = sin(ux * 2.5 - t * 0.07 + 1.15);
    return vec2f(centre, twist);
}

fn string_y(i: i32, ux: f32, t: f32, h: f32, pluck_amp: f32) -> f32 {
    let sp = ribbon_spine(ux, t, h);
    let off = (f32(i) - 6.5) / 6.5;
    let fan = h * 0.145;
    var y = sp.x + off * fan * sp.y + sin(ux * 12.0 + f32(i) * 0.70 + t * 0.40) * 1.8;
    // Travelling pluck harmonic wave
    let vib = pluck_amp * sin(ux * PI * 8.0 - t * 11.0) * sin(clamp(ux, 0.0, 1.0) * PI) * 7.0;
    y += vib;
    // Pointer fingertip deflection (fades smoothly to 0 when idle)
    if u.pointer_active > 0.01 {
        let px = ux * u.size.x;
        let dx = px - u.pointer.x;
        let dy = y - u.pointer.y;
        let d = sqrt(dx * dx + dy * dy);
        if d < 120.0 {
            let k = (1.0 - d / 120.0) * u.pointer_active;
            let push = k * k * 24.0 * sign(dy + 0.001);
            y += push + clamp(u.pointer_vel.y, -10.0, 10.0) * k * k * 1.4;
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
    let px = 1.0 / max(u.scale, 1.0);

    // Recitation clock: 14 lines × 3.0 s = 42 s full sonnet
    let cycle = LINE_S * 14.0;
    let t_mod = t - floor(t / cycle) * cycle;
    let active_line = i32(floor(t_mod / LINE_S)) % 14;
    let line_age = t_mod - f32(active_line) * LINE_S;
    let prev_line = (active_line + 13) % 14;
    let active_partner = rhyme_partner(active_line);
    // Gentle warm golden shift only during closing couplet (lines 12..13), keeping individual hues readable
    let volta = select(0.0, smoothstep(0.0, LINE_S * 0.9, t_mod - LINE_S * 12.0), active_line >= 12);

    let sp = ribbon_spine(ux, t, h);
    let d_ribbon = abs(in.pt.y - sp.x) / max(h * 0.22, 1.0);
    let ribbon_haze = exp(-d_ribbon * d_ribbon * 1.4);

    // Subtle twilight plum haze hugging the ribbon
    let n_soft = textureSampleLevel(noise_tex, smp_repeat, vec2f(ux * 1.1 + t * 0.004, uy * 1.1), 2.0).rg;
    var col = canvas_lin;
    if dark {
        let haze_tint = mix(srgb_to_linear(vec3f(0.28, 0.20, 0.42)), srgb_to_linear(vec3f(0.42, 0.30, 0.16)), volta * 0.6);
        col += haze_tint * ribbon_haze * (0.14 + 0.12 * n_soft.r);
        let dusk = smoothstep(0.35, 1.0, uy) * 0.045;
        col += srgb_to_linear(vec3f(0.16, 0.09, 0.20)) * dusk;
    } else {
        let wash = mix(srgb_to_linear(vec3f(0.64, 0.62, 0.88)), srgb_to_linear(vec3f(0.86, 0.74, 0.48)), volta * 0.6);
        col = mix(col, wash, clamp(ribbon_haze * 0.09 * (0.7 + 0.5 * n_soft.r), 0.0, 0.12));
    }

    // Large, whisper-soft out-of-focus bokeh circles drifting gently like the TUI
    let bokeh_count = select(7, 4, u.quality < 0.5);
    for (var b = 0; b < 7; b++) {
        if b >= bokeh_count { break; }
        let seed = u32(b) * 23u + 109u;
        let rad = 36.0 + hash(seed) * 58.0;
        let speed = 3.5 + hash(seed + 1u) * 5.5;
        let span = h + rad * 4.0;
        let by = h + rad * 2.0 - fract((hash(seed + 2u) * span + t * speed) / span) * span;
        let bx = w * (0.10 + hash(seed + 3u) * 0.84) + sin(t * 0.14 + f32(b) * 1.7) * 22.0;
        let dist = length(in.pt - vec2f(bx, by));
        if dist < rad + 12.0 {
            let disc = 1.0 - smoothstep(rad * 0.72, rad + 8.0, dist);
            let rim = smoothstep(rad * 0.55, rad * 0.94, dist) * disc;
            let bcol = rhyme_color(b % 7, dark);
            let lum = disc * 0.022 + rim * 0.020;
            if dark {
                col += bcol * lum;
            } else {
                col = mix(col, bcol, clamp(lum * 0.40, 0.0, 0.06));
            }
        }
    }

    // 14 coloured silk light-strings with smooth AA and distinct multi-hue separation
    let gold_col = rhyme_color(6, dark);
    let du = 1.5 / w;
    var light_acc = vec3f(0.0);
    var ink_alpha = 0.0;
    var ink_col = vec3f(0.0);

    if abs(in.pt.y - sp.x) < h * 0.24 + 48.0 {
        for (var i = 0; i < 14; i++) {
            var pluck = 0.0;
            if i == active_line {
                pluck = exp(-line_age * 1.10);
            } else if i == active_partner {
                pluck = 0.45 * exp(-max(line_age - 0.12, 0.0) * 1.20);
            } else if i == prev_line {
                pluck = 0.30 * exp(-(line_age + LINE_S) * 0.85);
            }
            if u.pointer_active > 0.01 {
                let pd = abs(in.pt.x - u.pointer.x);
                let near_p = exp(-pd * pd / (120.0 * 120.0)) * u.pointer_active;
                pluck = max(pluck, near_p * 0.35);
            }

            let y0 = string_y(i, ux, t, h, pluck);
            let y1 = string_y(i, ux + du, t, h, pluck);
            let slope = (y1 - y0) / 1.5;
            let perp_d = abs(in.pt.y - y0) / sqrt(1.0 + slope * slope);

            let base_c = rhyme_color(rhyme_group(i), dark);
            let scol = mix(base_c, gold_col, volta * 0.36);
            let is_reading = select(0.0, 1.0, i == active_line);

            // Silk filament profile: soft feathered ribbon thread rather than harsh laser wire
            let core_w = max(1.65, px * 1.4) + is_reading * 0.65 + pluck * 0.35;
            let core = exp(-(perp_d * perp_d) / (core_w * core_w));
            let halo_w = 7.5 + is_reading * 4.0 + pluck * 2.5;
            let halo = exp(-perp_d / halo_w);

            let gain = 0.22 + is_reading * 0.42 + pluck * 0.24;
            if dark {
                light_acc += scol * (core * gain * 0.72 + halo * gain * 0.14);
                if is_reading > 0.5 {
                    light_acc += mix(scol, vec3f(1.0, 0.96, 0.92), 0.55) * exp(-(perp_d * perp_d) / 1.2) * 0.24;
                }
            } else {
                let a = clamp(core * (0.42 + is_reading * 0.32 + pluck * 0.18) + halo * (0.04 + is_reading * 0.03), 0.0, 0.88);
                ink_col += scol * a;
                ink_alpha += a;
            }
        }

        // Ten iambic-pentameter syllable pearls lighting left-to-right along the recited line
        let syl_progress = clamp(line_age / LINE_S, 0.0, 1.0) * 10.0;
        let active_c = mix(rhyme_color(rhyme_group(active_line), dark), gold_col, volta * 0.36);
        let active_pluck = exp(-line_age * 1.10);
        for (var k = 0; k < 10; k++) {
            let kf = f32(k);
            if kf > syl_progress { break; }
            let birth = clamp((syl_progress - kf) * 1.8, 0.0, 1.0);
            let fade = exp(-max(syl_progress - kf - 0.5, 0.0) * 0.28);
            let stressed = (k % 2) == 1;
            let su = 0.09 + kf * 0.088;
            let sx = su * w;
            let sy = string_y(active_line, su, t, h, active_pluck);
            let d_s = length(in.pt - vec2f(sx, sy));
            let r_core = select(2.6, 4.4, stressed);
            let r_halo = select(11.0, 19.0, stressed);
            let orb = (exp(-(d_s * d_s) / (r_core * r_core)) * 1.05 + exp(-d_s / r_halo) * 0.22) * birth * fade;
            let weight = select(0.50, 0.92, stressed);
            if dark {
                light_acc += mix(active_c, vec3f(1.0, 0.97, 0.92), 0.48) * orb * weight * 0.92;
            } else {
                let a = clamp(orb * weight * 0.38, 0.0, 0.65);
                ink_col += active_c * a;
                ink_alpha += a;
            }
        }
    }

    if dark {
        // Soft crossover compression keeps all 14 rhyme hues distinct where the ribbon twists
        let peak = max(max(light_acc.r, light_acc.g), light_acc.b);
        let soft = light_acc / (1.0 + peak * 0.52);
        col += soft;
    } else if ink_alpha > 0.001 {
        let a = clamp(1.0 - exp(-ink_alpha * 0.85), 0.0, 0.85);
        col = mix(col, ink_col / max(ink_alpha, 1e-4), a);
    }

    return vec4f(col, 1.0);
}
