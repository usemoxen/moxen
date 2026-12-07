// Haiku — the shortest form, so the quietest scene: mostly empty space.
// Faithful to TUI haiku.ts: black lacquer with maki-e gold/ink branch sweeping from top-right
// with dry-brush kasure texture, live northern-hemisphere seasonal kigo from u.sky.w
// (winter snow caps + drifting snowflakes in Dec–Feb, spring sakura, summer fireflies,
// autumn maple leaves), quiet dark pond reflection with Basho's unseen frog ripples
// (no harsh divider line), and the vermillion hanko seal resting by the right shoreline.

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
    sky: vec4f, // w = resolved season: 1=spring, 2=summer, 3=autumn, 4=winter
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var pond_tex: texture_2d<f32>;
@group(1) @binding(1) var pond_smp: sampler;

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

fn hash(key: u32) -> f32 {
    var x = key;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

// Curved arc segment distance returning vec3f(dist, param_h, signed_vertical_offset_from_centerline)
fn arc_dist(p: vec2f, a: vec2f, b: vec2f, bend: f32) -> vec3f {
    let ba = b - a;
    let len = max(length(ba), 1e-4);
    let dir = ba / len;
    let perp = vec2f(-dir.y, dir.x);
    let pa = p - a;
    let h = clamp(dot(pa, dir) / len, 0.0, 1.0);
    let bow = 4.0 * h * (1.0 - h) * bend;
    let closest = a + ba * h + perp * bow;
    return vec3f(length(p - closest), h, p.y - closest.y);
}

// Evaluates calligraphic sweeping branch coverage & snow-resting upper-edge weight:
// returns vec2f(ink_coverage, snow_cap_coverage).
fn eval_branch(p: vec2f, w: f32, h: f32, t: f32, px: f32) -> vec2f {
    if p.x < w * 0.54 || p.y > h * 0.44 || p.y < -20.0 {
        return vec2f(0.0);
    }
    let s = min(w, h);
    let sw1 = sin(t * 0.34) * 3.0;
    let sw2 = sin(t * 0.34 + 0.9) * 5.5;

    // One sweeping sumi-e gesture entering from the top-right, dipping then lifting delicately
    // at its tip (matching growBranch() in src/tui/ui/scenes/haiku.ts)
    let p0 = vec2f(w + 14.0, h * 0.115);
    let p1 = vec2f(w * 0.895, h * 0.118 + sw1 * 0.25);
    let p2 = vec2f(w * 0.795, h * 0.205 + sw1 * 0.65);
    let p3 = vec2f(w * 0.695, h * 0.255 + sw2 * 0.88);
    let p4 = vec2f(w * 0.610, h * 0.222 + sw2 * 1.05);

    // Organic irregular twigs sprouting mostly upward/outward
    let u1 = vec2f(w * 0.855, h * 0.068 + sw1 * 0.45);
    let u2 = vec2f(w * 0.810, h * 0.040 + sw2 * 0.58);
    let d1 = vec2f(w * 0.840, h * 0.255 + sw1 * 0.60);
    let d2 = vec2f(w * 0.795, h * 0.312 + sw2 * 0.82);
    let m1 = vec2f(w * 0.735, h * 0.178 + sw2 * 0.74);
    let m2 = vec2f(w * 0.668, h * 0.165 + sw2 * 0.90);
    let r1 = vec2f(w * 0.930, h * 0.195 + sw1 * 0.32);

    let seg_a = array<vec2f, 11>(p0, p1, p2, p3, p1, u1, p2, d1, p2, p3, p0);
    let seg_b = array<vec2f, 11>(p1, p2, p3, p4, u1, u2, d1, d2, m1, m2, r1);
    let bends = array<f32, 11>(-9.0, 12.0, 10.0, -7.0, -6.0, -4.0, 8.0, 6.0, -7.0, -5.0, 9.0);
    let w0    = array<f32, 11>(6.4, 4.8, 3.3, 1.8, 2.2, 1.15, 2.3, 1.15, 1.6, 1.15, 2.4);
    let w1    = array<f32, 11>(4.8, 3.3, 1.8, 0.55, 1.15, 0.42, 1.15, 0.42, 0.45, 0.38, 0.72);

    // Dry-brush kasure (bristle texture breaking naturally along the stroke)
    let brush_n = textureSampleLevel(noise_tex, smp_repeat, p / 68.0, 0.3).rb;
    let kasure = 0.62 + 0.44 * smoothstep(0.20, 0.72, brush_n.x);
    let stroke_scale = max(s / 900.0, 0.62) * 1.18;
    let aa = max(0.85, px * 1.1);

    var cov = 0.0;
    var snow = 0.0;
    for (var i = 0; i < 11; i++) {
        let sd = arc_dist(p, seg_a[i], seg_b[i], bends[i] * stroke_scale);
        let half_w = mix(w0[i], w1[i], sd.y) * stroke_scale * (0.86 + 0.28 * brush_n.y);
        let a = (1.0 - smoothstep(half_w - aa, half_w + aa, sd.x)) * kasure;
        cov = max(cov, a);

        // Snow cap clings delicately along the upper half of thicker boughs & twigs
        if sd.z < half_w * 0.25 && half_w > 1.1 {
            let cap_d = abs(sd.z + half_w * 0.55);
            let cap_h = half_w * (0.58 + 0.35 * brush_n.x);
            let along_ok = smoothstep(half_w * 1.15 + aa, half_w * 0.35, abs(sd.x - abs(sd.z)) + sd.x * 0.35);
            let sc = (1.0 - smoothstep(cap_h - aa, cap_h + aa * 1.4, cap_d))
                * smoothstep(half_w + aa * 2.0, half_w * 0.55, sd.x)
                * smoothstep(0.28, 0.68, brush_n.x)
                * along_ok;
            snow = max(snow, sc);
        }
    }
    return vec2f(cov, snow);
}

// Quiet, delicate perspective pond ripples (Basho's frog kireji)
fn eval_ripples(p: vec2f, water_y: f32, w: f32, t: f32) -> vec2f {
    var wave = 0.0;
    var slope = 0.0;
    for (var s = 0; s < 2; s++) {
        let period = 18.0;
        let offset = f32(s) * 9.0;
        let slot = floor((t + offset) / period);
        let age = (t + offset) - slot * period;
        if age > 0.0 && age < 6.0 {
            let rx = w * (0.24 + 0.58 * hash(u32(slot + 100.0) * 13u + u32(s) * 7u));
            let ry = water_y + 22.0 + 38.0 * hash(u32(slot + 100.0) * 29u + u32(s) * 5u);
            let d_ell = length(vec2f((p.x - rx), (p.y - ry) * 5.6));
            let fade = exp(-age * 0.54) * smoothstep(0.0, 0.20, age);
            for (var ring = 0; ring < 3; ring++) {
                let rad = (age - f32(ring) * 0.48) * 54.0;
                if rad > 1.0 {
                    let dr = d_ell - rad;
                    let ring_w = 1.65 + age * 0.55;
                    let env = exp(-(dr * dr) / (ring_w * ring_w));
                    wave += env * fade * (0.55 - f32(ring) * 0.14);
                    slope += (-dr / max(ring_w, 0.5)) * env * fade * 0.45;
                }
            }
        }
    }
    if u.pointer_active > 0.01 && u.pointer.y > water_y - 36.0 {
        let ry = max(u.pointer.y, water_y + 10.0);
        let d_ell = length(vec2f(p.x - u.pointer.x, (p.y - ry) * 5.6));
        let phase = fract(t * 0.50);
        let rad = phase * 96.0;
        let dr = d_ell - rad;
        let env = exp(-(dr * dr) / 30.0) * (1.0 - phase) * u.pointer_active;
        wave += env * 0.65;
        slope += (-dr / 7.5) * env;
    }
    return vec2f(wave, slope);
}

fn leaf_eval(local: vec2f, size: f32) -> vec2f {
    let lx = local.x / max(size, 1.0);
    let ly = local.y / max(size, 1.0);
    let half_w = 0.56 * sin(clamp((ly + 1.1) / 2.2, 0.0, 1.0) * PI) * (1.0 - 0.18 * ly);
    let in_y = smoothstep(1.12, 0.95, abs(ly));
    let body = (1.0 - smoothstep(half_w - 0.12, half_w + 0.14, abs(lx))) * in_y;
    let vein = (1.0 - smoothstep(0.03, 0.10, abs(lx))) * in_y * 0.42;
    return vec2f(body, vein);
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let px = 1.0 / max(u.scale, 1.0);
    let water_y = h * 0.83;

    // Live calendar season (northern hemisphere) from u.sky.w, or explicit SceneVariant override:
    // 1 = spring, 2 = summer, 3 = autumn, 4 = winter
    let season = i32(round(u.sky.w));
    let is_spring = season == 1;
    let is_summer = season == 2;
    let is_winter = season == 4;

    var col = canvas_lin;

    // Whisper-subtle lacquer / washi warmth behind the top-right branch
    let n_paper = textureSampleLevel(noise_tex, smp_repeat, in.pt / 240.0, 1.2).r;
    if dark {
        let corner_glow = exp(-length((in.pt - vec2f(w * 0.90, h * 0.14)) / (min(w, h) * 0.52)));
        let tint = select(vec3f(0.14, 0.12, 0.09), vec3f(0.11, 0.13, 0.17), is_winter);
        col += srgb_to_linear(tint) * corner_glow * 0.14;
    } else {
        let corner_warm = exp(-length((in.pt - vec2f(w * 0.90, h * 0.14)) / (min(w, h) * 0.58)));
        col = mix(col, srgb_to_linear(vec3f(0.96, 0.95, 0.92)), corner_warm * 0.30 + (n_paper - 0.5) * 0.012);
    }

    // Muted antique gold-sumi ink matching TUI haiku.ts (INK = [0.50, 0.42, 0.30])
    let ink_col = select(
        srgb_to_linear(vec3f(0.36, 0.29, 0.20)),
        srgb_to_linear(vec3f(0.56, 0.47, 0.34)),
        dark,
    );
    let snow_cap_col = select(
        srgb_to_linear(vec3f(0.76, 0.81, 0.89)),
        srgb_to_linear(vec3f(0.84, 0.88, 0.95)),
        dark,
    );

    // Above water: calligraphic branch + seasonal buds/snow + vermillion hanko chop
    let sky_mask = smoothstep(water_y + 4.0, water_y - 3.0, in.pt.y);
    if sky_mask > 0.001 {
        if in.pt.x > w * 0.54 && in.pt.y < h * 0.44 {
            let br = eval_branch(in.pt, w, h, t, px);
            if br.x > 0.002 {
                col = mix(col, ink_col, clamp(br.x * 0.84, 0.0, 0.88) * sky_mask);
            }
            if is_winter && br.y > 0.002 {
                col = mix(col, snow_cap_col, clamp(br.y * 0.78, 0.0, 0.84) * sky_mask);
            }
        }

        // Clinging seasonal blossoms/leaves on twig nodes (spring cherry, summer sage, autumn maple)
        if !is_winter {
            let bud_c = select(
                select(
                    srgb_to_linear(vec3f(0.84, 0.30, 0.14)), // autumn maple
                    srgb_to_linear(vec3f(0.24, 0.42, 0.24)), // summer sage
                    is_summer,
                ),
                srgb_to_linear(vec3f(0.96, 0.68, 0.78)),     // spring sakura
                is_spring,
            );
            let buds = array<vec2f, 6>(
                vec2f(w * 0.810, h * 0.044), vec2f(w * 0.855, h * 0.072),
                vec2f(w * 0.735, h * 0.180), vec2f(w * 0.668, h * 0.168),
                vec2f(w * 0.795, h * 0.312), vec2f(w * 0.614, h * 0.222),
            );
            for (var b = 0; b < 6; b++) {
                let d_b = length(in.pt - buds[b]);
                if d_b < 14.0 {
                    let g = exp(-(d_b * d_b) / 22.0) * 0.52 * sky_mask;
                    col = mix(col, bud_c, g);
                }
            }
        }

        // Crisp vermillion hanko chop resting quietly near the right shoreline
        let seal_c = vec2f(w * 0.915, water_y - 26.0);
        let ds = abs(in.pt - seal_c);
        let seal_half = 9.0;
        let aa_s = max(0.55, px * 0.7);
        let in_seal = (1.0 - smoothstep(seal_half - aa_s, seal_half + aa_s, max(ds.x, ds.y))) * sky_mask;
        if in_seal > 0.01 {
            // Carved interior kanji-like strokes (inspired by TUI hanko seal)
            let frame_in = smoothstep(seal_half - 2.3, seal_half - 1.5, max(ds.x, ds.y));
            let s_local = in.pt - seal_c;
            let bar_bot = (1.0 - smoothstep(0.7, 1.3, abs(s_local.y - 3.2))) * smoothstep(5.2, 4.4, abs(s_local.x));
            let bar_l = (1.0 - smoothstep(0.7, 1.3, abs(s_local.x + 3.4))) * smoothstep(4.2, 3.4, abs(s_local.y + 0.3));
            let bar_m = (1.0 - smoothstep(0.7, 1.3, abs(s_local.x))) * smoothstep(4.2, 3.4, abs(s_local.y + 0.5));
            let bar_r = (1.0 - smoothstep(0.7, 1.3, abs(s_local.x - 3.4))) * smoothstep(4.2, 3.4, abs(s_local.y + 0.3));
            let carve = max(max(bar_bot, bar_l), max(bar_m, bar_r));
            let hanko_red = select(
                srgb_to_linear(vec3f(0.74, 0.16, 0.11)),
                srgb_to_linear(vec3f(0.80, 0.18, 0.12)),
                dark,
            );
            let hanko_carve = select(srgb_to_linear(vec3f(0.92, 0.88, 0.84)), canvas_lin * 1.1, dark);
            let stamp_c = mix(hanko_red * (0.78 + 0.22 * frame_in), hanko_carve, carve * 0.72);
            col = mix(col, stamp_c, in_seal * 0.88);
        }
    }

    // Still dark pond along the bottom — soft transition, zero hard horizontal rule
    let water_mask = smoothstep(water_y - 3.0, water_y + 5.0, in.pt.y);
    if water_mask > 0.001 {
        let depth = clamp((in.pt.y - water_y) / max(h - water_y, 1.0), 0.0, 1.0);
        let pond_uv = vec2f(clamp(in.pt.x / w, 0.0, 1.0), depth);
        let pde = select(vec4f(0.0), textureSampleLevel(pond_tex, pond_smp, pond_uv, 0.0), u.quality >= 0.5);
        let rip = eval_ripples(in.pt, water_y, w, t);
        let water_n = textureSampleLevel(
            noise_tex,
            smp_repeat,
            vec2f(in.pt.x / 190.0 + t * 0.006, (in.pt.y - water_y) / 38.0 - t * 0.010),
            0.9,
        ).rg;

        // Whisper-quiet lacquer-indigo pond surface (barely lifted from canvas, matching TUI restraint)
        let pond_tint = select(
            srgb_to_linear(vec3f(0.91, 0.93, 0.96)),
            srgb_to_linear(vec3f(0.075, 0.090, 0.125)),
            dark,
        );
        let shore_band = exp(-depth * 3.4);
        var water_col = mix(col, pond_tint, (0.24 + 0.22 * shore_band) * select(0.50, 0.78, dark));

        // Wavering reflection of the branch (and snow caps in winter)
        let distort_x = (water_n.r - 0.5) * 14.0 + rip.y * 6.5 + pde.b * 14.0;
        let distort_y = (water_n.g - 0.5) * 6.0 + rip.x * 4.0 + pde.a * 9.0;
        let refl_pt = vec2f(in.pt.x + distort_x, water_y - (in.pt.y - water_y) * 2.1 + distort_y);
        if refl_pt.x > w * 0.54 && refl_pt.y < h * 0.44 {
            let br_r = eval_branch(refl_pt, w, h, t, px * 1.4);
            let fade_d = (1.0 - depth * 0.72) * 0.34;
            if br_r.x > 0.002 {
                water_col = mix(water_col, ink_col, br_r.x * fade_d);
            }
            if is_winter && br_r.y > 0.002 {
                water_col = mix(water_col, snow_cap_col, br_r.y * fade_d * 0.85);
            }
        }

        // Delicate understated silver-slate speculars on wave crests (no harsh grey glare oval)
        let spec_c = select(
            srgb_to_linear(vec3f(0.28, 0.40, 0.58)),
            srgb_to_linear(vec3f(0.62, 0.68, 0.78)),
            dark,
        );
        let pde_spec = max(pde.a * 0.16 + pde.b * 0.07, 0.0) + abs(pde.r) * 0.05;
        let ripple_spec = clamp(rip.x * 0.24 + max(rip.y, 0.0) * 0.12 + pde_spec * 0.36, 0.0, 0.36);
        if dark {
            water_col += spec_c * ripple_spec * (1.0 - depth * 0.45);
        } else {
            water_col = mix(water_col, spec_c, ripple_spec * 0.32);
        }

        // Ultra-faint mist band at the shoreline (never a hard vector line)
        let mist_a = exp(-pow((in.pt.y - water_y) / 3.8, 2.0)) * select(0.10, 0.08, dark);
        water_col = mix(water_col, spec_c, mist_a);
        col = mix(col, water_col, water_mask);
    }

    // Seasonal falling kigo: 34 gentle winter snowflakes, spring sakura, summer fireflies, autumn maple
    let max_n = select(select(16, 34, is_winter), 12, u.quality < 0.5);
    for (var i = 0; i < 34; i++) {
        if i >= max_n { break; }
        let seed = u32(i) * 17u + 0x4a1cu;
        let sp = 0.42 + hash(seed) * 0.58;
        let sw = hash(seed + 1u) * TAU;
        let c_pick = hash(seed + 2u);

        if is_summer {
            let fx = w * (0.08 + 0.86 * hash(seed + 3u)) + sin(t * 0.32 * sp + sw) * 44.0;
            let fy = water_y - 12.0 - hash(seed + 4u) * (h * 0.34) + cos(t * 0.48 * sp + sw) * 18.0;
            let pulse = pow(max(0.5 + 0.5 * sin(t * (1.0 + sp) + sw), 0.0), 2.2);
            let d = length(in.pt - vec2f(fx, fy));
            if d < 46.0 {
                let fall = smoothstep(44.0, 4.0, d);
                let glow = (exp(-(d * d) / 5.5) * 1.15 + exp(-d / 9.5) * 0.20) * fall * pulse;
                let ff_c = select(
                    srgb_to_linear(vec3f(0.38, 0.64, 0.14)),
                    srgb_to_linear(vec3f(0.75, 1.00, 0.42)),
                    dark,
                );
                if dark {
                    col += ff_c * glow * 0.85;
                } else {
                    col = mix(col, ff_c, clamp(glow * 0.42, 0.0, 0.60));
                }
            }
            continue;
        }

        let fall = fract(hash(seed + 4u) + t * select(0.016, 0.020, is_winter) * sp);
        var lx = fract(hash(seed + 3u) + sin(t * 0.45 * sp + sw) * 0.028) * w;
        let ly = fall * (water_y + 10.0);
        if u.pointer_active > 0.01 {
            let dp = length(vec2f(lx, ly) - u.pointer);
            if dp < 120.0 {
                lx += clamp(u.pointer_vel.x, -12.0, 12.0) * (1.0 - dp / 120.0) * 2.0 * u.pointer_active;
            }
        }
        let d_p = in.pt - vec2f(lx, ly);
        if abs(d_p.x) > 16.0 || abs(d_p.y) > 16.0 { continue; }

        if is_winter {
            // Feather-soft drifting snowflakes melting silently above the pond
            let r_snow = 1.1 + hash(seed + 5u) * 2.0;
            let d = length(d_p);
            let flake = exp(-(d * d) / (r_snow * r_snow * 1.45))
                * smoothstep(water_y + 4.0, water_y - 18.0, ly)
                * (0.28 + 0.48 * hash(seed + 7u));
            let snow_c = select(
                srgb_to_linear(vec3f(0.56, 0.64, 0.78)),
                srgb_to_linear(vec3f(0.84, 0.89, 0.97)),
                dark,
            );
            col = mix(col, snow_c, flake * select(0.48, 0.62, dark));
        } else {
            let ang = hash(seed + 6u) * TAU + t * 0.52 * sp;
            let ca = cos(ang);
            let sa = sin(ang);
            let rot = vec2f(d_p.x * ca - d_p.y * sa, d_p.x * sa + d_p.y * ca);
            let sz = select(5.2 + hash(seed + 5u) * 4.0, 4.0 + hash(seed + 5u) * 2.8, is_spring);
            let lv = leaf_eval(rot, sz);
            if lv.x > 0.01 {
                var leaf_c: vec3f;
                if is_spring {
                    leaf_c = select(
                        srgb_to_linear(vec3f(0.88, 0.44, 0.56)),
                        srgb_to_linear(vec3f(1.00, 0.74, 0.82)),
                        dark,
                    );
                } else {
                    if c_pick < 0.46 {
                        leaf_c = select(srgb_to_linear(vec3f(0.76, 0.24, 0.14)), srgb_to_linear(vec3f(0.88, 0.34, 0.20)), dark);
                    } else if c_pick < 0.78 {
                        leaf_c = select(srgb_to_linear(vec3f(0.80, 0.44, 0.14)), srgb_to_linear(vec3f(0.92, 0.56, 0.22)), dark);
                    } else {
                        leaf_c = select(srgb_to_linear(vec3f(0.60, 0.44, 0.16)), srgb_to_linear(vec3f(0.78, 0.64, 0.34)), dark);
                    }
                }
                let fade_water = smoothstep(water_y + 6.0, water_y - 12.0, ly);
                let shaded = leaf_c * (1.0 - lv.y * 0.30);
                col = mix(col, shaded, lv.x * 0.82 * fade_water);
            }
        }
    }

    return vec4f(col, 1.0);
}
