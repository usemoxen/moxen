// Mythos — Fable unpinned at night: bioluminescent nocturnal moths of myth and omen.
// Midnight indigo-violet mist, shimmering constellation threads joining neighbouring
// moths, six glowing moth species (Luna, Atlas, Death's-head, Emperor, Rosy Maple,
// Ghost) wrapped in HDR halos with scale-dust shimmer, and a warm pointer lantern
// that draws every moth toward the light.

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

const QUAD = array<vec2f, 6>(
    vec2f(-1.0, -1.0), vec2f(-1.0, 1.0), vec2f(1.0, -1.0),
    vec2f(1.0, -1.0),  vec2f(-1.0, 1.0), vec2f(1.0, 1.0),
);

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

fn moth_anchor(id: u32, w: f32, h: f32) -> vec2f {
    let slots = array<vec2f, 20>(
        vec2f(0.84, 0.14), vec2f(0.92, 0.21), vec2f(0.77, 0.27), vec2f(0.88, 0.34),
        vec2f(0.94, 0.42), vec2f(0.80, 0.48), vec2f(0.90, 0.56), vec2f(0.82, 0.65),
        vec2f(0.92, 0.72), vec2f(0.84, 0.81), vec2f(0.75, 0.87), vec2f(0.93, 0.88),
        vec2f(0.11, 0.16), vec2f(0.08, 0.38), vec2f(0.13, 0.64), vec2f(0.09, 0.84),
        vec2f(0.19, 0.90), vec2f(0.73, 0.12), vec2f(0.70, 0.76), vec2f(0.15, 0.26),
    );
    let p = slots[id % 20u];
    return vec2f(p.x * w, p.y * h);
}

fn moth_pos(id: u32, w: f32, h: f32, t: f32) -> vec2f {
    let seed = id * 29u + 0x3770u;
    let base = moth_anchor(id, w, h);
    let sp = 0.38 + hash(seed) * 0.42;
    let ph = hash(seed + 1u) * TAU;
    let r = 24.0 + hash(seed + 2u) * 34.0;
    var p = base + vec2f(
        cos(t * sp + ph) * r + sin(t * sp * 0.65 - ph) * 14.0,
        sin(t * sp * 1.2 + ph) * r * 0.75,
    );
    // No guardrails: ALL moths are drawn toward the pointer's warm lantern
    if u.pointer_active > 0.5 {
        let dp = u.pointer - p;
        let d = length(dp);
        if d < 280.0 && d > 18.0 {
            let pull = (1.0 - d / 280.0);
            p += (dp / d) * pull * pull * 72.0;
        }
    }
    return p;
}

fn seg_d(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
    return length(pa - ba * h);
}

struct BgOut {
    @builtin(position) clip: vec4f,
    @location(0) pt: vec2f,
};

@vertex fn vs_bg(@builtin(vertex_index) vi: u32) -> BgOut {
    let tri = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = tri[vi];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return BgOut(vec4f(pos, 0.0, 1.0), uv * u.size);
}

@fragment fn fs_bg(in: BgOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;

    // Midnight indigo-violet nocturnal mist hugging the right constellation
    let n1 = textureSampleLevel(noise_tex, smp_repeat, in.pt / 420.0 + vec2f(t * 0.005, -t * 0.003), 1.8).rg;
    let mist = smoothstep(0.32, 0.88, n1.r);
    let hush_d = length((in.pt - vec2f(w * 0.85, h * 0.46)) / vec2f(w * 0.32, h * 0.48));
    let hush = exp(-hush_d * hush_d * 1.4);

    var col = canvas_lin;
    if dark {
        col += srgb_to_linear(vec3f(0.11, 0.09, 0.28)) * hush * (0.32 + 0.36 * mist);
        col += srgb_to_linear(vec3f(0.06, 0.14, 0.24)) * mist * 0.06 * smoothstep(0.3, 1.0, in.pt.x / w);
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.91, 0.90, 0.96)), hush * (0.28 + 0.22 * mist));
    }

    // Delicate luminous constellation threads joining neighbouring moths on the right flank
    if in.pt.x > w * 0.62 {
        let edges = array<vec2u, 11>(
            vec2u(0u, 1u), vec2u(0u, 2u), vec2u(1u, 3u), vec2u(2u, 3u), vec2u(3u, 4u),
            vec2u(3u, 5u), vec2u(5u, 6u), vec2u(6u, 7u), vec2u(7u, 8u), vec2u(7u, 9u), vec2u(9u, 10u),
        );
        var web = 0.0;
        for (var e = 0; e < 11; e++) {
            let a = moth_pos(edges[e].x, w, h, t);
            let b = moth_pos(edges[e].y, w, h, t);
            let d = seg_d(in.pt, a, b);
            if d < 12.0 {
                let pulse = 0.55 + 0.45 * sin(t * 0.75 + f32(e) * 1.3);
                web += (exp(-(d * d) / 0.75) * 0.30 + exp(-d / 4.2) * 0.06) * pulse;
            }
        }
        let thread_c = select(srgb_to_linear(vec3f(0.42, 0.34, 0.68)), srgb_to_linear(vec3f(0.58, 0.54, 0.96)), dark);
        if dark {
            col += thread_c * web * 0.48;
            // Subtle drifting bioluminescent scale-dust motes in the nocturnal mist
            let dust_n = textureSampleLevel(noise_tex, smp_repeat, in.pt / 110.0 + vec2f(-t * 0.012, -t * 0.018), 0.2).a;
            let dust = pow(max(dust_n, 0.0), 10.0) * hush * smoothstep(0.62, 0.74, in.pt.x / w) * 0.65;
            col += srgb_to_linear(vec3f(0.58, 0.84, 0.96)) * dust;
        } else {
            col = mix(col, thread_c, clamp(web * 0.30, 0.0, 0.35));
        }
    }

    // Warm golden pointer lantern glow (seamless smoothstep fade so no radial cutoff)
    if u.pointer_active > 0.5 {
        let dl = length(in.pt - u.pointer);
        if dl < 240.0 {
            let fade = smoothstep(240.0, 28.0, dl);
            let lamp = (exp(-(dl * dl) / (44.0 * 44.0)) * 0.55 + exp(-dl / 82.0) * 0.22) * fade;
            let lc = srgb_to_linear(vec3f(1.00, 0.78, 0.42));
            if dark {
                col += lc * lamp * 0.68;
            } else {
                col = mix(col, srgb_to_linear(vec3f(0.95, 0.72, 0.28)), clamp(lamp * 0.24, 0.0, 0.28));
            }
        }
    }

    return vec4f(col, 1.0);
}

struct SpecOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) species: u32,
    @location(2) flap: f32,
    @location(3) phase: f32,
};

@vertex fn vs_specimen(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> SpecOut {
    let seed = id * 29u + 0x3770u;
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let species = id % 6u;

    let p0 = moth_pos(id, w, h, t);
    let p1 = moth_pos(id, w, h, t + 0.06);
    let vel = p1 - p0;
    let heading = atan2(vel.y, vel.x) + PI * 0.5;
    let ph = hash(seed + 4u) * TAU;
    let angle = mix(heading, (hash(seed + 5u) - 0.5) * 0.65, 0.55);

    // Restless nocturnal fanning beat
    let flap = 0.54 + 0.46 * abs(sin(t * (4.6 + hash(seed + 6u) * 3.0) + ph));
    // Larger quad bounds to carry the soft bioluminescent halo seamlessly
    let sizes = array<f32, 6>(46.0, 50.0, 42.0, 40.0, 32.0, 36.0);
    let radius = sizes[species] * (0.86 + 0.26 * hash(seed + 7u));

    let q = QUAD[vi];
    let ca = cos(angle);
    let sa = sin(angle);
    let rot_q = vec2f(q.x * ca - q.y * sa, q.x * sa + q.y * ca);
    let world = p0 + rot_q * radius;
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return SpecOut(vec4f(ndc, 0.0, 1.0), q, species, flap, ph);
}

fn moth_wings(p: vec2f, narrow: bool, long_tail: bool) -> vec3f {
    // Wing occupies inner ~0.62 of quad so outer ~0.38 holds seamless HDR halo
    let s = p * 1.58;
    let ax = abs(s.x);
    let y = s.y;

    let fw_c = select(vec2f(0.48, -0.22), vec2f(0.55, -0.14), narrow);
    let fw_r = select(vec2f(0.53, 0.27), vec2f(0.54, 0.16), narrow);
    let a = select(-0.40, -0.20, narrow);
    let cf = cos(a);
    let sf = sin(a);
    let fp = vec2f(ax - fw_c.x, y - fw_c.y);
    let fr = vec2f(fp.x * cf - fp.y * sf, fp.x * sf + fp.y * cf) / fw_r;
    let d_fore = length(vec2f(fr.x, fr.y * (1.0 + max(fr.x, 0.0) * 0.25))) - 1.0;
    let fore = (1.0 - smoothstep(-0.07, 0.07, d_fore)) * smoothstep(0.02, 0.09, ax);

    let hw_c = select(vec2f(0.32, 0.22), vec2f(0.28, 0.16), narrow);
    let hw_r = select(vec2f(0.32, 0.34), vec2f(0.25, 0.20), narrow);
    let hp = (vec2f(ax, y) - hw_c) / hw_r;
    var d_hind = length(hp) - 1.0;
    if long_tail {
        // Luna moth's signature long sweeping hindwing tails
        let tx = ax - 0.20 - max(y - 0.42, 0.0) * 0.16;
        let tp = vec2f(tx / 0.048, (y - 0.72) / 0.38);
        d_hind = min(d_hind, length(tp) - 1.0);
    }
    let hind = (1.0 - smoothstep(-0.07, 0.07, d_hind)) * smoothstep(0.02, 0.09, ax);

    let body_d = length(vec2f(ax / 0.075, (y - 0.04) / 0.44)) - 1.0;
    let body = 1.0 - smoothstep(-0.14, 0.14, body_d);
    return vec3f(fore, hind, body);
}

@fragment fn fs_specimen(in: SpecOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let sp = in.species;
    let narrow = sp == 2u || sp == 5u;
    let long_tail = sp == 0u;

    let glow_cols = array<vec3f, 6>(
        vec3f(0.44, 0.98, 0.62), // 0: Luna jade-mint
        vec3f(1.00, 0.52, 0.28), // 1: Atlas rust-amber
        vec3f(1.00, 0.80, 0.26), // 2: Death's-head gold
        vec3f(0.94, 0.70, 0.48), // 3: Emperor ochre-ivory
        vec3f(1.00, 0.46, 0.70), // 4: Rosy maple rose
        vec3f(0.74, 0.84, 1.00), // 5: Ghost silver-blue
    );
    let g_srgb = glow_cols[sp];
    let g_lin = srgb_to_linear(g_srgb);

    // Soft bioluminescent aura + shimmering scale-dust halo around each moth
    let rad_d = length(in.local);
    let pulse = 0.82 + 0.18 * sin(u.time * 1.4 + in.phase);
    let halo = exp(-rad_d * rad_d * 5.2) * smoothstep(1.0, 0.25, rad_d) * pulse;

    let p = vec2f(in.local.x / max(in.flap, 0.28), in.local.y);
    let m = moth_wings(p, narrow, long_tail);
    let mask = max(max(m.x, m.y), m.z);

    let s = p * 1.58;
    let uw = abs(s.x);
    let vw = s.y;
    let fore = m.x >= m.y;

    var pig = g_srgb;
    if sp == 0u {
        // Luna moth: pale celadon green, purple-brown leading margin, gold eyespots
        let lead = fore && vw < -0.32;
        let eye = length(vec2f(uw - select(0.36, 0.48, fore), vw - select(0.24, -0.14, fore))) < 0.085;
        pig = select(vec3f(0.58, 0.94, 0.64), vec3f(0.46, 0.28, 0.40), lead);
        pig = select(pig, vec3f(0.95, 0.82, 0.42), eye);
    } else if sp == 1u {
        // Atlas moth: rich rust with pale translucent windows & cream submarginal band
        let win = length(vec2f(uw - 0.44, vw - select(0.24, -0.15, fore))) < 0.08;
        let band = uw > 0.68 && uw < 0.77;
        pig = select(vec3f(0.64, 0.28, 0.15), vec3f(0.88, 0.74, 0.56), band);
        pig = select(pig, vec3f(0.98, 0.94, 0.88), win);
    } else if sp == 2u {
        // Death's-head hawkmoth: mottled dark forewings, yellow banded hindwings, skull thorax
        if fore {
            pig = select(vec3f(0.22, 0.18, 0.15), vec3f(0.44, 0.36, 0.28), sin(uw * 14.0 + vw * 9.0) > 0.5);
        } else {
            pig = select(vec3f(0.96, 0.78, 0.22), vec3f(0.14, 0.12, 0.10), abs(sin(uw * 11.0)) < 0.25);
        }
    } else if sp == 3u {
        // Emperor moth: smoky taupe with staring ringed eyespots
        let ed = length(vec2f(uw - select(0.36, 0.48, fore), vw - select(0.25, -0.16, fore)));
        pig = vec3f(0.56, 0.49, 0.44);
        if ed < 0.14 { pig = vec3f(0.94, 0.56, 0.22); }
        if ed < 0.095 { pig = vec3f(0.10, 0.08, 0.08); }
        if ed < 0.048 { pig = vec3f(0.96, 0.96, 0.92); }
    } else if sp == 4u {
        // Rosy maple moth: luminous rose-pink banded with butter yellow
        pig = select(vec3f(0.96, 0.44, 0.64), vec3f(0.98, 0.88, 0.36), abs(vw + 0.04) < 0.15);
    } else {
        // Ghost moth: translucent silver-white
        pig = vec3f(0.90, 0.93, 0.98);
    }

    // Body coloration (including Death's-head pale thorax skull mark)
    var body_c = vec3f(0.16, 0.14, 0.18);
    if sp == 2u && vw > -0.32 && vw < -0.06 {
        body_c = vec3f(0.94, 0.86, 0.56);
    }
    pig = mix(pig, body_c, m.z);

    let wing_lin = srgb_to_linear(pig);

    if dark {
        // Bioluminescent HDR moth + soft ambient glow (additive pass into Rgba16Float)
        let out_rgb = wing_lin * mask * 1.15 + g_lin * halo * 0.34;
        return vec4f(out_rgb, clamp(mask + halo * 0.4, 0.0, 1.0));
    } else {
        // Crisp nocturnal ink-and-jewel specimens with soft pastel halo on light canvas
        let a = clamp(mask * 0.88 + halo * 0.14, 0.0, 0.92);
        if a < 0.005 { discard; }
        let dark_pig = wing_lin * 0.72;
        let out_rgb = mix(g_lin * 0.78, dark_pig, clamp(mask / max(a, 1e-4), 0.0, 1.0));
        return vec4f(out_rgb * a, a);
    }
}
