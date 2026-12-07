// Mythos — Fable unpinned at night: 26 bioluminescent nocturnal moths of myth and omen.
// Faithful to TUI mythos.ts / lepidoptera.ts: moths gather restlessly into the same launch-art
// numeral "5" along the right flank, hovering and fanning their wings while luminous constellation
// threads join neighbour to neighbour along the "5". Six mythic species (Luna, Atlas,
// Death's-head, Emperor, Rosy Maple, Ghost) glow in HDR halos and are drawn to the pointer lamp.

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
const LOOP_S: f32 = 36.0;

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

// Same 26-point "5" formation as Fable
fn five_slot(id: u32, w: f32, h: f32) -> vec2f {
    let idx = id % 26u;
    var u_pt: vec2f;
    if idx < 6u {
        let f = f32(idx) / 5.0;
        u_pt = vec2f(mix(0.90, 0.26, f), 0.05 + sin(f * PI) * 0.01);
    } else if idx < 10u {
        let f = f32(idx - 6u) / 3.0;
        u_pt = vec2f(mix(0.24, 0.18, f), mix(0.14, 0.42, f));
    } else {
        let f = f32(idx - 10u) / 15.0;
        let a = -2.35 + f * 4.48;
        u_pt = vec2f(0.51 + cos(a) * 0.41, 0.66 + sin(a) * 0.32);
    }
    let jitter = vec2f(hash(idx * 37u + 5u) - 0.5, hash(idx * 37u + 11u) - 0.5) * 0.038;
    let p = u_pt + jitter;

    let plate_h = h * 0.80;
    let plate_w = plate_h * 0.68;
    let left = w - plate_w - w * 0.055;
    let top = h * 0.10;
    return vec2f(left + p.x * plate_w, top + p.y * plate_h);
}

fn moth_settle(id: u32, t: f32) -> f32 {
    let seed = id * 29u + 0x3770u;
    let stagger = (hash(seed) - 0.5) * 0.10;
    let cycle = fract((t + 16.0) / LOOP_S + stagger);
    return smoothstep(0.18, 0.38, cycle) * (1.0 - smoothstep(0.76, 0.94, cycle));
}

fn moth_pos(id: u32, w: f32, h: f32, t: f32) -> vec2f {
    let seed = id * 29u + 0x3770u;
    let settle = moth_settle(id, t);
    let slot = five_slot(id, w, h);

    // Restless hover even while holding the "5" (unpinned!)
    let sp = 0.52 + hash(seed + 1u) * 0.45;
    let ph = hash(seed + 2u) * TAU;
    let hover = vec2f(cos(t * sp * 1.4 + ph), sin(t * sp * 1.8 - ph)) * 8.5;

    let wander_cx = w * (0.20 + 0.72 * hash(seed + 3u));
    let wander_cy = h * (0.14 + 0.72 * hash(seed + 4u));
    let r = 56.0 + hash(seed + 5u) * 84.0;
    let free_p = vec2f(
        wander_cx + cos(t * sp + ph) * r + sin(t * sp * 0.65 - ph) * 28.0,
        wander_cy + sin(t * sp * 1.2 + ph) * r * 0.72,
    );
    var p = mix(free_p, slot + hover, settle);

    // No guardrails: ALL moths are drawn toward the pointer's warm lantern when moving
    if u.pointer_active > 0.01 {
        let dp = u.pointer - p;
        let d = length(dp);
        if d < 280.0 && d > 18.0 {
            let pull = (1.0 - d / 280.0) * u.pointer_active;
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

    // Midnight indigo-violet nocturnal mist behind the "5" constellation
    let plate_h = h * 0.80;
    let plate_w = plate_h * 0.68;
    let plate_cx = w - plate_w * 0.5 - w * 0.055;
    let n1 = textureSampleLevel(noise_tex, smp_repeat, in.pt / 420.0 + vec2f(t * 0.004, -t * 0.0025), 1.8).rg;
    let mist = smoothstep(0.30, 0.86, n1.r);
    let hush_d = length((in.pt - vec2f(plate_cx, h * 0.50)) / vec2f(plate_w * 0.88, plate_h * 0.65));
    let hush = exp(-hush_d * hush_d * 1.45);

    var col = canvas_lin;
    if dark {
        col += srgb_to_linear(vec3f(0.11, 0.09, 0.28)) * hush * (0.28 + 0.30 * mist);
        col += srgb_to_linear(vec3f(0.06, 0.14, 0.24)) * mist * 0.05 * smoothstep(0.3, 1.0, in.pt.x / w);
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.91, 0.90, 0.96)), hush * (0.26 + 0.20 * mist));
    }

    // Luminous constellation threads joining consecutive neighbours along the "5" while it holds
    // Tightly bounded to the "5" plate box and chained in a single 26-point pass for <2 ms Retina GPU
    let plate_left = w - plate_w - w * 0.055;
    if in.pt.x > plate_left - 24.0 && in.pt.x < w - w * 0.02 && in.pt.y > h * 0.06 && in.pt.y < h * 0.94 {
        var web = 0.0;
        var prev_s = moth_settle(0u, t);
        var prev_p = moth_pos(0u, w, h, t);
        for (var e = 1u; e < 26u; e++) {
            let curr_s = moth_settle(e, t);
            let curr_p = moth_pos(e, w, h, t);
            let s_hold = min(prev_s, curr_s);
            if s_hold >= 0.15 {
                let d = seg_d(in.pt, prev_p, curr_p);
                if d < 10.0 {
                    let hold_a = smoothstep(0.15, 0.65, s_hold);
                    web += (exp(-(d * d) / 1.5) * 0.52 + exp(-d / 5.5) * 0.10) * hold_a;
                }
            }
            prev_s = curr_s;
            prev_p = curr_p;
        }
        let thread_c = select(
            srgb_to_linear(vec3f(0.34, 0.26, 0.60)),
            srgb_to_linear(vec3f(0.56, 0.68, 0.96)),
            dark,
        );
        if dark {
            col += thread_c * web * 0.42;
        } else {
            col = mix(col, thread_c, clamp(web * 0.22, 0.0, 0.28));
        }
    }

    // Warm golden pointer lantern (fades smoothly to 0 when cursor is idle)
    if u.pointer_active > 0.01 {
        let dl = length(in.pt - u.pointer);
        if dl < 240.0 {
            let edge_f = smoothstep(240.0, 26.0, dl) * u.pointer_active;
            let glow = (exp(-(dl * dl) / 380.0) * 0.72 + exp(-dl / 64.0) * 0.26) * edge_f;
            let lamp_c = select(
                srgb_to_linear(vec3f(0.92, 0.68, 0.26)),
                srgb_to_linear(vec3f(1.00, 0.80, 0.42)),
                dark,
            );
            if dark {
                col += lamp_c * glow * 0.58;
            } else {
                col = mix(col, lamp_c, clamp(glow * 0.20, 0.0, 0.26));
            }
        }
    }

    return vec4f(max(col, vec3f(0.0)), 1.0);
}

struct MothOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) species: u32,
    @location(2) flap: f32,
    @location(3) pulse: f32,
};

@vertex fn vs_specimen(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> MothOut {
    let seed = id * 29u + 0x3770u;
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let species = id % 6u;

    let pos = moth_pos(id, w, h, t);
    let settle = moth_settle(id, t);
    let sp = 0.52 + hash(seed + 1u) * 0.45;
    let ph = hash(seed + 2u) * TAU;
    let vel = vec2f(-sin(t * sp + ph), cos(t * sp * 1.2 + ph) * 0.72);
    let fly_angle = atan2(vel.y, vel.x) + PI * 0.5;
    let hover_angle = sin(t * 0.9 + ph) * 0.14;
    let angle = mix(fly_angle, hover_angle, settle);

    let beat = 5.4 + hash(seed + 6u) * 3.0;
    let flap_fly = 0.42 + 0.58 * abs(sin(t * beat + ph));
    let flap_hold = 0.74 + 0.22 * sin(t * 2.2 + ph);
    let flap = mix(flap_fly, flap_hold, settle);
    let pulse = 0.74 + 0.26 * sin(t * (1.2 + hash(seed + 7u)) + ph);

    let scale_k = clamp(min(w, h) / 900.0, 0.58, 1.32);
    let sizes = array<f32, 6>(40.0, 42.0, 35.0, 37.0, 29.0, 33.0);
    let radius = sizes[species] * (0.86 + 0.24 * hash(seed + 8u)) * scale_k;

    let q = QUAD[vi];
    let ca = cos(angle);
    let sa = sin(angle);
    let rot_q = vec2f(q.x * ca - q.y * sa, q.x * sa + q.y * ca);
    let world = pos + rot_q * radius;
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return MothOut(vec4f(ndc, 0.0, 1.0), q, species, flap, pulse);
}

@fragment fn fs_specimen(in: MothOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let sp = in.species;
    let p = vec2f(in.local.x / max(in.flap, 0.28), in.local.y);
    let ax = abs(p.x);
    let y = p.y;
    let aa = max(length(vec2f(dpdx(in.local.x), dpdy(in.local.y))) * 1.4, 0.022);

    let is_luna = sp == 0u;
    let is_atlas = sp == 1u;
    let narrow = sp == 2u;

    // Sculpted nocturnal moth forewing
    let fw_c = select(vec2f(0.45, -0.20), vec2f(0.52, -0.14), narrow);
    let fw_r = select(vec2f(0.48, 0.25), vec2f(0.50, 0.15), narrow);
    let fw_a = select(-0.34, -0.18, narrow);
    let cf = cos(fw_a);
    let sf = sin(fw_a);
    let fp = vec2f(ax - fw_c.x, y - fw_c.y);
    let fr = vec2f(fp.x * cf - fp.y * sf, fp.x * sf + fp.y * cf) / fw_r;
    let d_fore = length(vec2f(fr.x, fr.y * (1.0 + max(fr.x, 0.0) * 0.26))) - 1.0;
    let fore = (1.0 - smoothstep(-aa, aa, d_fore)) * smoothstep(0.015, 0.08, ax);

    // Hindwing (+ sweeping Luna tails)
    let hw_c = vec2f(0.27, 0.19);
    let hw_r = select(vec2f(0.28, 0.29), vec2f(0.24, 0.22), narrow);
    var d_hind = length((vec2f(ax, y) - hw_c) / hw_r) - 1.0;
    if is_luna {
        let tx = ax - 0.18 - sin((y - 0.36) * 3.8) * 0.06;
        let tp = vec2f(tx / 0.044, (y - 0.62) / 0.33);
        d_hind = min(d_hind, length(tp) - 1.0);
    }
    let hind = (1.0 - smoothstep(-aa, aa, d_hind)) * smoothstep(0.015, 0.08, ax);

    // Velvety moth thorax & abdomen
    let body_d = length(vec2f(ax / 0.062, (y - 0.03) / 0.36)) - 1.0;
    let body = 1.0 - smoothstep(-aa * 2.0, aa * 2.0, body_d);
    let mask = max(max(fore, hind), body);

    // Bioluminescent halo & subtle scale-dust shimmer around each nocturnal moth
    let rd = length(in.local);
    let halo = exp(-rd * rd * 4.4) * smoothstep(1.0, 0.50, rd) * 0.26 * in.pulse;
    if mask < 0.01 && halo < 0.004 {
        discard;
    }

    var pig = vec3f(0.7);
    var glow_c = vec3f(0.6, 0.9, 0.7);
    if sp == 0u {
        // Luna moth: luminous pale celadon-jade with rose-amber eyespots
        let eye = smoothstep(0.11, 0.05, length(vec2f(ax - 0.34, y + 0.16)));
        pig = mix(vec3f(0.54, 0.92, 0.68), vec3f(0.95, 0.70, 0.42), eye);
        glow_c = vec3f(0.42, 0.94, 0.70);
    } else if sp == 1u {
        // Atlas moth: cinnamon-amber wings with pale translucent windows
        let win = smoothstep(0.13, 0.06, length(vec2f(ax - 0.42, y + 0.14)));
        pig = mix(vec3f(0.76, 0.40, 0.24), vec3f(0.96, 0.94, 0.88), win);
        glow_c = vec3f(0.92, 0.56, 0.30);
    } else if sp == 2u {
        // Death's-head hawkmoth: dusky slate forewings, saffron hindwings, skull thorax mark
        let skull = body * smoothstep(0.08, 0.03, length(vec2f(ax, y + 0.12)));
        pig = mix(select(vec3f(0.92, 0.72, 0.24), vec3f(0.32, 0.28, 0.38), fore >= hind), vec3f(0.96, 0.92, 0.80), skull);
        glow_c = vec3f(0.88, 0.70, 0.32);
    } else if sp == 3u {
        // Emperor moth: violet-slate wings with staring ringed eyespots
        let ed = length(vec2f(ax - 0.36, y + 0.12));
        let ring = smoothstep(0.15, 0.10, ed) * smoothstep(0.05, 0.09, ed);
        let pupil = smoothstep(0.07, 0.03, ed);
        pig = mix(vec3f(0.50, 0.42, 0.68), vec3f(0.94, 0.78, 0.40), ring);
        pig = mix(pig, vec3f(0.10, 0.10, 0.20), pupil);
        glow_c = vec3f(0.68, 0.54, 0.96);
    } else if sp == 4u {
        // Rosy Maple moth: rose-pink borders, butter-yellow interior
        let edge = smoothstep(0.32, 0.56, ax);
        pig = mix(vec3f(0.96, 0.86, 0.38), vec3f(0.96, 0.44, 0.66), edge);
        glow_c = vec3f(0.96, 0.48, 0.72);
    } else {
        // Ghost moth: pearlescent moon-white with lavender luminescence
        pig = vec3f(0.84, 0.88, 0.96);
        glow_c = vec3f(0.62, 0.74, 1.00);
    }

    if is_atlas {
        let rim = smoothstep(0.66, 0.86, ax);
        pig = mix(pig, vec3f(0.94, 0.84, 0.72), rim * 0.35);
    }

    let vein = smoothstep(0.84, 0.98, abs(sin(atan2(y + 0.05, ax + 0.05) * 8.0))) * 0.20;
    pig *= (1.0 - vein);

    let pig_lin = srgb_to_linear(pig);
    let glow_lin = srgb_to_linear(glow_c);

    if dark {
        let rgb = pig_lin * mask * 0.86 * in.pulse + glow_lin * halo * 0.85;
        return vec4f(rgb, clamp(mask + halo, 0.0, 1.0));
    } else {
        let a = clamp(mask * 0.80 + halo * 0.16, 0.0, 0.88);
        let l_col = mix(glow_lin * 0.65, pig_lin * 0.82, clamp(mask / max(a, 1e-4), 0.0, 1.0));
        return vec4f(l_col * a, a);
    }
}
