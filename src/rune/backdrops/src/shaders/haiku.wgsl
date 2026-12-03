// Haiku — black lacquer with maki-e (dark) / sumi-e on washi paper (light).
// Calligraphic dry-brush gold branch sweeping from the top right, still pond
// along the bottom with wavering branch reflections and Basho's frog ripples,
// seasonal kigo (autumn maple leaves, spring sakura, summer fireflies, winter snow),
// pointer pond ripples / gentle breeze, and the vermillion hanko seal.

struct SceneUniforms {
    size: vec2f,
    time: f32,
    dark: f32,
    quality: f32,
    variant: f32, // 0 or 3 = autumn, 1 = spring, 2 = summer, 4 = winter
    pointer: vec2f,
    pointer_vel: vec2f,
    pointer_active: f32,
    scale: f32,
    extra: vec4f,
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

// Curved arc segment distance (smooth quadratic bend via perpendicular bulge)
fn arc_dist(p: vec2f, a: vec2f, b: vec2f, bend: f32) -> vec2f {
    let ba = b - a;
    let len = max(length(ba), 1e-4);
    let dir = ba / len;
    let perp = vec2f(-dir.y, dir.x);
    let pa = p - a;
    let h = clamp(dot(pa, dir) / len, 0.0, 1.0);
    // Smooth parabolic bow peaking at midpoint h=0.5
    let bow = 4.0 * h * (1.0 - h) * bend;
    let closest = a + ba * h + perp * bow;
    return vec2f(length(p - closest), h);
}

// Evaluates calligraphic curved branch coverage (0..1) at logical point `p`
fn eval_branch(p: vec2f, w: f32, h: f32, t: f32) -> f32 {
    if p.x < w * 0.62 || p.y > h * 0.42 || p.y < -20.0 {
        return 0.0;
    }
    let s = min(w, h);
    let sw1 = sin(t * 0.40) * 4.0;
    let sw2 = sin(t * 0.40 + 0.8) * 7.5;

    // Graceful sweeping bough entering from top-right, dipping and lifting delicately at tip
    let p0 = vec2f(w + 12.0, h * 0.032);
    let p1 = vec2f(w * 0.905, h * 0.098 + sw1 * 0.30);
    let p2 = vec2f(w * 0.815, h * 0.148 + sw1 * 0.72);
    let p3 = vec2f(w * 0.730, h * 0.128 + sw2 * 0.95);
    let p4 = vec2f(w * 0.678, h * 0.095 + sw2 * 1.15);

    // Organic acute-angled sub-branches and fine rising/weeping twigs
    let u1 = vec2f(w * 0.855, h * 0.042 + sw1 * 0.50);
    let u2 = vec2f(w * 0.805, h * 0.018 + sw2 * 0.65);
    let d1 = vec2f(w * 0.855, h * 0.195 + sw1 * 0.65);
    let d2 = vec2f(w * 0.800, h * 0.255 + sw2 * 0.95);
    let d3 = vec2f(w * 0.768, h * 0.218 + sw2 * 0.90);
    let m1 = vec2f(w * 0.762, h * 0.072 + sw2 * 0.80);
    let r1 = vec2f(w * 0.935, h * 0.158 + sw1 * 0.35);
    let r2 = vec2f(w * 0.892, h * 0.228 + sw1 * 0.65);

    let seg_a = array<vec2f, 12>(p0, p1, p2, p3, p1, u1, p1, d1, p2, p2, p0, r1);
    let seg_b = array<vec2f, 12>(p1, p2, p3, p4, u1, u2, d1, d2, d3, m1, r1, r2);
    let bends = array<f32, 12>(10.0, 14.0, -9.0, -6.0, -7.0, -5.0, 9.0, 8.0, 7.0, -6.0, 8.0, 7.0);
    let w0    = array<f32, 12>(4.2, 3.0, 2.0, 1.1, 1.7, 0.95, 1.8, 1.0, 1.2, 1.15, 1.6, 0.95);
    let w1    = array<f32, 12>(3.0, 2.0, 1.1, 0.38, 0.95, 0.35, 1.0, 0.32, 0.35, 0.35, 0.95, 0.32);

    let brush_n = textureSampleLevel(noise_tex, smp_repeat, p / 75.0, 0.4).b;
    let kasure = 0.68 + 0.42 * smoothstep(0.20, 0.76, brush_n);
    let stroke_scale = s / 900.0;

    var cov = 0.0;
    for (var i = 0; i < 12; i++) {
        let sd = arc_dist(p, seg_a[i], seg_b[i], bends[i] * stroke_scale);
        let half_w = mix(w0[i], w1[i], sd.y) * stroke_scale;
        let a = (1.0 - smoothstep(half_w - 0.75, half_w + 0.85, sd.x)) * kasure;
        cov = max(cov, a);
    }
    return cov;
}

// Perspective pond ripple wave height & gradient at water pixel `p`
fn eval_ripples(p: vec2f, water_y: f32, w: f32, t: f32) -> vec2f {
    var wave = 0.0;
    var slope = 0.0;
    // Two periodic unseen frog splashes ("kireji") staggered cleanly
    for (var s = 0; s < 2; s++) {
        let period = 14.0;
        let offset = f32(s) * 7.0;
        let slot = floor((t + offset) / period);
        let age = (t + offset) - slot * period;
        if age > 0.0 && age < 6.5 {
            let rx = w * (0.18 + 0.62 * hash(u32(slot + 100.0) * 13u + u32(s) * 7u));
            let ry = water_y + 18.0 + 36.0 * hash(u32(slot + 100.0) * 29u + u32(s) * 5u);
            let d_ell = length(vec2f((p.x - rx), (p.y - ry) * 5.2));
            let fade = exp(-age * 0.48) * smoothstep(0.0, 0.18, age);
            for (var ring = 0; ring < 3; ring++) {
                let rad = (age - f32(ring) * 0.45) * 62.0;
                if rad > 1.0 {
                    let dr = d_ell - rad;
                    let ring_w = 2.0 + age * 0.75;
                    let env = exp(-(dr * dr) / (ring_w * ring_w));
                    wave += env * fade * (0.72 - f32(ring) * 0.18);
                    slope += (-dr / max(ring_w, 0.5)) * env * fade * 0.6;
                }
            }
        }
    }
    // Pointer ripple on the pond
    if u.pointer_active > 0.5 && u.pointer.y > water_y - 40.0 {
        let ry = max(u.pointer.y, water_y + 8.0);
        let d_ell = length(vec2f(p.x - u.pointer.x, (p.y - ry) * 5.2));
        let phase = fract(t * 0.55);
        let rad = phase * 110.0;
        let dr = d_ell - rad;
        let env = exp(-(dr * dr) / 38.0) * (1.0 - phase);
        wave += env * 0.9;
        slope += (-dr / 8.0) * env;
    }
    return vec2f(wave, slope);
}

// Pointed oval maple/sakura leaf SDF with delicate central midrib
fn leaf_eval(local: vec2f, size: f32) -> vec2f {
    let lx = local.x / max(size, 1.0);
    let ly = local.y / max(size, 1.0);
    // Pointed leaf contour: wider near base, tapering to pointed tip
    let half_w = 0.56 * sin(clamp((ly + 1.1) / 2.2, 0.0, 1.0) * PI) * (1.0 - 0.18 * ly);
    let in_y = smoothstep(1.12, 0.95, abs(ly));
    let body = (1.0 - smoothstep(half_w - 0.12, half_w + 0.14, abs(lx))) * in_y;
    let vein = (1.0 - smoothstep(0.03, 0.10, abs(lx))) * in_y * 0.45;
    return vec2f(body, vein);
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let water_y = h * 0.84;

    // Season selection: 1=spring, 2=summer, 4=winter, else autumn (default)
    let season = i32(round(u.variant));
    let is_spring = season == 1;
    let is_summer = season == 2;
    let is_winter = season == 4;

    var col = canvas_lin;

    // Subtle lacquer sheen / washi warmth in the far top-right behind the branch
    let n_paper = textureSampleLevel(noise_tex, smp_repeat, in.pt / 240.0, 1.2).r;
    if dark {
        let corner_glow = exp(-length((in.pt - vec2f(w * 0.92, h * 0.12)) / (min(w, h) * 0.55)));
        col += srgb_to_linear(vec3f(0.18, 0.15, 0.10)) * corner_glow * 0.18;
    } else {
        let corner_warm = exp(-length((in.pt - vec2f(w * 0.92, h * 0.12)) / (min(w, h) * 0.6)));
        col = mix(col, srgb_to_linear(vec3f(0.97, 0.95, 0.91)), corner_warm * 0.35 + (n_paper - 0.5) * 0.015);
    }

    let ink_col = select(
        srgb_to_linear(vec3f(0.46, 0.34, 0.16)), // sumi-gold dark ink on light paper
        srgb_to_linear(vec3f(0.76, 0.62, 0.36)), // maki-e antique gold on black lacquer
        dark,
    );

    if in.pt.y < water_y {
        // Above water: calligraphic branch (bounded strictly to top-right quadrant)
        if in.pt.x > w * 0.62 && in.pt.y < h * 0.34 {
            let br = eval_branch(in.pt, w, h, t);
            if br > 0.002 {
                col = mix(col, ink_col, clamp(br * 0.88, 0.0, 0.92));
            }
        }

        // Subtle blossoms / buds clinging to branch twigs in spring & winter
        if is_spring || is_winter {
            let bud_c = select(
                srgb_to_linear(vec3f(0.96, 0.66, 0.76)),
                srgb_to_linear(vec3f(0.86, 0.90, 0.96)),
                is_winter,
            );
            let buds = array<vec2f, 6>(
                vec2f(w * 0.815, h * 0.025), vec2f(w * 0.855, h * 0.055),
                vec2f(w * 0.745, h * 0.088), vec2f(w * 0.720, h * 0.145),
                vec2f(w * 0.795, h * 0.265), vec2f(w * 0.895, h * 0.255),
            );
            for (var b = 0; b < 6; b++) {
                let d_b = length(in.pt - buds[b]);
                if d_b < 14.0 {
                    let g = exp(-(d_b * d_b) / 28.0) * 0.55;
                    col = mix(col, bud_c, g);
                }
            }
        }

        // Iconic vermillion hanko seal resting by the right shoreline
        let seal_c = vec2f(w * 0.915, water_y - 24.0);
        let ds = abs(in.pt - seal_c);
        let seal_half = 8.0;
        let in_seal = (1.0 - smoothstep(seal_half - 0.6, seal_half + 0.6, max(ds.x, ds.y)));
        if in_seal > 0.01 {
            // Tiny carved interior chop motif so it reads as an authentic hanko stamp
            let border = smoothstep(seal_half - 2.4, seal_half - 1.5, max(ds.x, ds.y));
            let mark = (1.0 - smoothstep(0.7, 1.3, abs(ds.x - 1.8))) * smoothstep(5.5, 4.5, ds.y);
            let hanko_red = select(
                srgb_to_linear(vec3f(0.76, 0.18, 0.12)),
                srgb_to_linear(vec3f(0.86, 0.24, 0.16)),
                dark,
            );
            let stamp_k = clamp(0.72 + 0.28 * max(border, mark), 0.0, 1.0);
            col = mix(col, hanko_red * stamp_k, in_seal * 0.92);
        }
    } else {
        // Still pond surface: dark ink-indigo reflection + GPU wave-equation heightfield refraction
        let depth = clamp((in.pt.y - water_y) / max(h - water_y, 1.0), 0.0, 1.0);
        let pond_uv = vec2f(clamp(in.pt.x / w, 0.0, 1.0), depth);
        let pde = select(vec4f(0.0), textureSampleLevel(pond_tex, pond_smp, pond_uv, 0.0), u.quality >= 0.5);
        let rip = eval_ripples(in.pt, water_y, w, t);
        let water_n = textureSampleLevel(
            noise_tex,
            smp_repeat,
            vec2f(in.pt.x / 180.0 + t * 0.008, (in.pt.y - water_y) / 36.0 - t * 0.012),
            0.8,
        ).rg;

        // Subtle water surface tint + soft Fresnel sky reflection near the shore
        let pond_tint = select(
            srgb_to_linear(vec3f(0.89, 0.92, 0.96)),
            srgb_to_linear(vec3f(0.11, 0.15, 0.22)),
            dark,
        );
        let shore_band = exp(-depth * 3.8);
        col = mix(col, pond_tint, (0.28 + 0.34 * shore_band) * select(0.55, 0.85, dark));

        // Refracted, wavering reflection of the gold branch driven by real PDE surface normals (dh/dx, dh/dy)
        let distort_x = (water_n.r - 0.5) * 16.0 + rip.y * 8.0 + pde.b * 18.0;
        let distort_y = (water_n.g - 0.5) * 7.0 + rip.x * 5.0 + pde.a * 11.0;
        let refl_pt = vec2f(in.pt.x + distort_x, water_y - (in.pt.y - water_y) * 2.4 + distort_y);
        if refl_pt.x > w * 0.62 && refl_pt.y < h * 0.34 {
            let br_refl = eval_branch(refl_pt, w, h, t) * (1.0 - depth * 0.75) * 0.38;
            if br_refl > 0.002 {
                col = mix(col, ink_col, br_refl);
            }
        }

        // Crisp silver-blue specular highlights on real shallow-water wave slopes + concentric ripples
        let spec_c = select(
            srgb_to_linear(vec3f(0.24, 0.38, 0.60)),
            srgb_to_linear(vec3f(0.74, 0.84, 0.98)),
            dark,
        );
        let pde_spec = max(pde.a * 0.24 + pde.b * 0.10, 0.0) + abs(pde.r) * 0.08;
        let ripple_spec = clamp(rip.x * 0.34 + max(rip.y, 0.0) * 0.18 + pde_spec * 0.55, 0.0, 0.62);
        if dark {
            col += spec_c * ripple_spec * (1.0 - depth * 0.42);
        } else {
            col = mix(col, spec_c, ripple_spec * 0.38);
        }

        // Delicate shoreline meniscus line
        let line_a = exp(-pow((in.pt.y - water_y) / 1.15, 2.0));
        let line_c = select(
            srgb_to_linear(vec3f(0.35, 0.44, 0.58)),
            srgb_to_linear(vec3f(0.62, 0.70, 0.84)),
            dark,
        );
        col = mix(col, line_c, line_a * select(0.26, 0.32, dark));
    }

    // Seasonal falling kigo: autumn maple leaves, spring sakura, summer fireflies, winter snow
    let count = select(select(18, 26, is_winter), 10, u.quality < 0.5);
    for (var i = 0; i < 26; i++) {
        if i >= count { break; }
        let seed = u32(i) * 17u + 0x4a1cu;
        let sp = 0.45 + hash(seed) * 0.65;
        let sw = hash(seed + 1u) * TAU;
        let c_pick = hash(seed + 2u);

        if is_summer {
            // Bioluminescent fireflies drifting lazily over the lower air & pond
            let fx = w * (0.06 + 0.88 * hash(seed + 3u)) + sin(t * 0.35 * sp + sw) * 48.0;
            let fy = water_y - 12.0 - hash(seed + 4u) * (h * 0.36) + cos(t * 0.52 * sp + sw) * 20.0;
            let pulse = pow(max(0.5 + 0.5 * sin(t * (1.1 + sp) + sw), 0.0), 2.2);
            let d = length(in.pt - vec2f(fx, fy));
            if d < 54.0 {
                let fall = smoothstep(52.0, 4.0, d);
                let glow = (exp(-(d * d) / 6.0) * 1.35 + exp(-d / 10.5) * 0.24) * fall * pulse;
                let ff_c = select(
                    srgb_to_linear(vec3f(0.38, 0.64, 0.14)),
                    srgb_to_linear(vec3f(0.76, 1.00, 0.38)),
                    dark,
                );
                if dark {
                    col += ff_c * glow * 0.95;
                } else {
                    col = mix(col, ff_c, clamp(glow * 0.45, 0.0, 0.65));
                }
            }
            continue;
        }

        let fall = fract(hash(seed + 4u) + t * select(0.017, 0.024, is_winter) * sp);
        var lx = fract(hash(seed + 3u) + sin(t * 0.55 * sp + sw) * 0.032) * w;
        let ly = fall * (water_y + 12.0);
        // Gentle pointer breeze
        if u.pointer_active > 0.5 {
            let dp = length(vec2f(lx, ly) - u.pointer);
            if dp < 120.0 {
                lx += clamp(u.pointer_vel.x, -12.0, 12.0) * (1.0 - dp / 120.0) * 2.2;
            }
        }
        let d_p = in.pt - vec2f(lx, ly);
        if abs(d_p.x) > 16.0 || abs(d_p.y) > 16.0 { continue; }

        if is_winter {
            let r_snow = 1.6 + hash(seed + 5u) * 2.1;
            let d = length(d_p);
            let flake = (1.0 - smoothstep(r_snow * 0.4, r_snow + 0.8, d)) * smoothstep(water_y + 6.0, water_y - 12.0, ly);
            let snow_c = select(
                srgb_to_linear(vec3f(0.55, 0.64, 0.78)),
                srgb_to_linear(vec3f(0.86, 0.91, 0.98)),
                dark,
            );
            col = mix(col, snow_c, flake * select(0.55, 0.72, dark));
        } else {
            let ang = hash(seed + 6u) * TAU + t * 0.55 * sp;
            let ca = cos(ang);
            let sa = sin(ang);
            let rot = vec2f(d_p.x * ca - d_p.y * sa, d_p.x * sa + d_p.y * ca);
            let sz = select(5.8 + hash(seed + 5u) * 4.5, 4.4 + hash(seed + 5u) * 3.0, is_spring);
            let lv = leaf_eval(rot, sz);
            if lv.x > 0.01 {
                var leaf_c: vec3f;
                if is_spring {
                    leaf_c = select(
                        srgb_to_linear(vec3f(0.88, 0.44, 0.56)),
                        srgb_to_linear(vec3f(1.00, 0.72, 0.80)),
                        dark,
                    );
                } else {
                    // Autumn maple palette: vermillion, persimmon, antique gold
                    if c_pick < 0.46 {
                        leaf_c = select(srgb_to_linear(vec3f(0.76, 0.24, 0.14)), srgb_to_linear(vec3f(0.88, 0.34, 0.20)), dark);
                    } else if c_pick < 0.78 {
                        leaf_c = select(srgb_to_linear(vec3f(0.80, 0.44, 0.14)), srgb_to_linear(vec3f(0.92, 0.56, 0.22)), dark);
                    } else {
                        leaf_c = select(srgb_to_linear(vec3f(0.60, 0.44, 0.16)), srgb_to_linear(vec3f(0.78, 0.64, 0.34)), dark);
                    }
                }
                let fade_water = smoothstep(water_y + 8.0, water_y - 10.0, ly);
                let shaded = leaf_c * (1.0 - lv.y * 0.32);
                col = mix(col, shaded, lv.x * 0.86 * fade_water);
            }
        }
    }

    return vec4f(col, 1.0);
}
