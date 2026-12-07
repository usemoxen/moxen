// Fable — illuminated natural-history specimen drawer (faithful to TUI fable.ts / lepidoptera.ts).
// 26 hand-coloured butterflies and hawk moths fly free across a dark archival drawer,
// gather and settle heads-up into the launch-art numeral "5" along the right flank with
// subtle engraved plate marks beside them, hold the formation, and burst apart again.
// Butterflies startle gently away from a moving pointer; hawk moths lean toward it.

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
    let grain = (textureSampleLevel(noise_tex, smp_repeat, in.pt / 130.0, 0.4).a - 0.5) * 0.012;

    // Warm archival velvet drawer lighting softly lifting behind the "5" specimen plate
    let plate_h = h * 0.80;
    let plate_w = plate_h * 0.68;
    let plate_cx = w - plate_w * 0.5 - w * 0.055;
    let plate_cy = h * 0.50;
    let spot_d = length((in.pt - vec2f(plate_cx, plate_cy)) / vec2f(plate_w * 0.85, plate_h * 0.65));
    let spot = exp(-spot_d * spot_d * 1.45);

    var col = canvas_lin;
    if dark {
        col += srgb_to_linear(vec3f(0.24, 0.19, 0.13)) * spot * 0.24 + grain * 0.35;
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.96, 0.93, 0.88)), spot * 0.55);
        col += vec3f(grain * 0.45);
    }
    return vec4f(max(col, vec3f(0.0)), 1.0);
}

// 26 specimen slots tracing the iconic launch-art numeral "5" (top bar, stem, sweeping bowl)
// matching fivePath() in src/tui/ui/scenes/lepidoptera.ts.
fn five_slot(id: u32, w: f32, h: f32) -> vec2f {
    let idx = id % 26u;
    var u_pt: vec2f;
    if idx < 6u {
        // Top bar: right to left (0.90 -> 0.26, y = 0.05)
        let f = f32(idx) / 5.0;
        u_pt = vec2f(mix(0.90, 0.26, f), 0.05 + sin(f * PI) * 0.01);
    } else if idx < 10u {
        // Angled vertical stem down-left: (0.24, 0.13) -> (0.18, 0.43)
        let f = f32(idx - 6u) / 3.0;
        u_pt = vec2f(mix(0.24, 0.18, f), mix(0.14, 0.42, f));
    } else {
        // Bowl arc: swinging out to the right and curving back underneath
        let f = f32(idx - 10u) / 15.0;
        let a = -2.35 + f * 4.48;
        u_pt = vec2f(0.51 + cos(a) * 0.41, 0.66 + sin(a) * 0.32);
    }
    // Slight organic naturalist-plate stagger so slots never look mechanically rigid
    let jitter = vec2f(hash(idx * 31u + 3u) - 0.5, hash(idx * 31u + 7u) - 0.5) * 0.032;
    let p = u_pt + jitter;

    let plate_h = h * 0.80;
    let plate_w = plate_h * 0.68;
    let left = w - plate_w - w * 0.055;
    let top = h * 0.10;
    return vec2f(left + p.x * plate_w, top + p.y * plate_h);
}

struct SpecOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) species: u32,
    @location(2) @interpolate(flat) spec_id: u32,
    @location(3) flap: f32,
    @location(4) settle: f32,
    @location(5) seed: f32,
};

@vertex fn vs_specimen(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> SpecOut {
    let seed = id * 23u + 0xf4b1u;
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let species = id % 7u;
    let is_moth = species == 6u;

    // 36 s loop phased so the "5" is already cleanly forming/held at startup and STILL_POSE,
    // then scatters smoothly into free flight across the drawer and gathers back into the "5".
    let stagger = (hash(seed) - 0.5) * 0.09;
    let cycle = fract((t + 16.0) / LOOP_S + stagger);
    let settle = smoothstep(0.18, 0.36, cycle) * (1.0 - smoothstep(0.78, 0.94, cycle));

    let pin = five_slot(id, w, h);

    // Wide organic wandering flight path across the canvas while unpinned
    let wander_cx = w * (0.22 + 0.68 * hash(seed + 1u));
    let wander_cy = h * (0.14 + 0.72 * hash(seed + 2u));
    let drift_r = 62.0 + hash(seed + 3u) * 95.0;
    let drift_sp = 0.34 + hash(seed + 4u) * 0.36;
    let ph = hash(seed + 5u) * TAU;
    let free_pos = vec2f(
        wander_cx + cos(t * drift_sp + ph) * drift_r + sin(t * drift_sp * 0.62 - ph) * 34.0,
        wander_cy + sin(t * drift_sp * 1.18 + ph) * drift_r * 0.72,
    );
    var pos = mix(free_pos, pin, settle);

    // Pointer interaction (smoothly decays to 0 when cursor stops):
    // butterflies startle gently away, hawk moths lean toward the lamp
    if u.pointer_active > 0.01 {
        let dp = pos - u.pointer;
        let d = length(dp);
        if d < 185.0 && d > 1.0 {
            let k = (1.0 - d / 185.0) * u.pointer_active;
            let dir = dp / d;
            pos += dir * select(48.0, -38.0, is_moth) * k * k;
        }
    }

    // Heading: upright heads-up when pinned into the 5, tangent to velocity while flying
    let vel = vec2f(
        -sin(t * drift_sp + ph) * drift_sp * drift_r + cos(t * drift_sp * 0.62 - ph) * drift_sp * 0.62 * 34.0,
        cos(t * drift_sp * 1.18 + ph) * drift_sp * 1.18 * drift_r * 0.72,
    );
    let fly_angle = atan2(vel.y, vel.x) + PI * 0.5;
    let pin_angle = (hash(seed + 6u) - 0.5) * 0.16;
    let angle = mix(fly_angle, pin_angle, settle);

    // Wingbeat foreshortening: lively in flight, calm open display with subtle breath when pinned
    let beat_f = select(5.6, 9.2, is_moth) + hash(seed + 7u) * 2.4;
    let flap_fly = 0.36 + 0.64 * abs(sin(t * beat_f + ph));
    let flap_pin = 0.88 + 0.10 * sin(t * 0.8 + ph);
    let flap = mix(flap_fly, flap_pin, settle);

    let scale_k = clamp(min(w, h) / 900.0, 0.58, 1.32);
    let sizes = array<f32, 7>(37.0, 32.0, 26.0, 23.0, 37.0, 31.0, 34.0);
    let radius = sizes[species] * (0.88 + 0.22 * hash(seed + 8u)) * scale_k;

    let q = QUAD[vi];
    let ca = cos(angle);
    let sa = sin(angle);
    let rot_q = vec2f(q.x * ca - q.y * sa, q.x * sa + q.y * ca);
    let world = pos + rot_q * radius;
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return SpecOut(vec4f(ndc, 0.0, 1.0), q, species, id, flap, settle, hash(seed + 9u));
}

// Sculpted botanical butterfly/moth silhouette with smooth pixel-aware AA
fn wing_shape(p: vec2f, narrow: bool, has_tail: bool, aa: f32) -> vec3f {
    let ax = abs(p.x);
    let y = p.y;

    // Sweeping arched forewing with pointed apex and curved costal margin
    let fw_c = select(vec2f(0.46, -0.22), vec2f(0.54, -0.14), narrow);
    let fw_r = select(vec2f(0.49, 0.26), vec2f(0.52, 0.15), narrow);
    let fw_rot = select(-0.44, -0.22, narrow);
    let cf = cos(fw_rot);
    let sf = sin(fw_rot);
    let fp = vec2f(ax - fw_c.x, y - fw_c.y);
    let fr = vec2f(fp.x * cf - fp.y * sf, fp.x * sf + fp.y * cf) / fw_r;
    let taper = 1.0 + max(fr.x, 0.0) * 0.34;
    let arch = fr.y + max(fr.x, 0.0) * 0.14;
    let d_fore = length(vec2f(fr.x, arch * taper)) - 1.0;
    let fore = (1.0 - smoothstep(-aa, aa, d_fore)) * smoothstep(0.015, 0.085, ax);

    // Scalloped hindwing with optional graceful swallowtail extension
    let hw_c = select(vec2f(0.28, 0.20), vec2f(0.26, 0.15), narrow);
    let hw_r = select(vec2f(0.29, 0.33), vec2f(0.24, 0.20), narrow);
    let hp = (vec2f(ax, y) - hw_c) / hw_r;
    let scallop = 0.042 * sin(atan2(hp.y, hp.x) * 7.0);
    var d_hind = length(hp) - 1.0 + scallop;
    if has_tail {
        let tp = vec2f((ax - 0.21 - (y - 0.42) * 0.12) / 0.044, (y - 0.62) / 0.25);
        d_hind = min(d_hind, length(tp) - 1.0);
    }
    let hind = (1.0 - smoothstep(-aa, aa, d_hind)) * smoothstep(0.015, 0.08, ax);

    // Slender velvety thorax + abdomen + delicate curved antennae
    let body_d = length(vec2f(ax / 0.048, (y - 0.04) / 0.38)) - 1.0;
    var body = 1.0 - smoothstep(-aa * 2.0, aa * 2.0, body_d);
    if y < -0.24 && y > -0.70 {
        let ay = (-y - 0.26) / 0.42;
        let ant_x = 0.036 + ay * ay * 0.20;
        let d_ant = abs(ax - ant_x);
        let ant = (1.0 - smoothstep(0.008, 0.022 + aa * 0.5, d_ant)) * smoothstep(0.0, 0.12, ay) * smoothstep(1.0, 0.85, ay);
        body = max(body, ant * 0.72);
    }
    return vec3f(fore, hind, body);
}

// Tiny engraved 3x5 specimen plate digit (0..9), MSB = top-left (bit 14..0)
fn plate_digit(digit: u32, uv: vec2f) -> f32 {
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 { return 0.0; }
    let gx = u32(clamp(floor(uv.x * 3.0), 0.0, 2.0));
    let gy = u32(clamp(floor(uv.y * 5.0), 0.0, 4.0));
    let glyphs = array<u32, 10>(
        0x7B6Fu, // 0
        0x2C97u, // 1
        0x73E7u, // 2
        0x73CFu, // 3
        0x5BC9u, // 4
        0x79CFu, // 5
        0x79EFu, // 6
        0x7292u, // 7
        0x7BEFu, // 8
        0x7BCFu, // 9
    );
    let bit = 14u - (gy * 3u + gx);
    return select(0.0, 1.0, ((glyphs[digit % 10u] >> bit) & 1u) != 0u);
}

@fragment fn fs_specimen(in: SpecOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let sp = in.species;
    let narrow = sp == 6u;
    let has_tail = sp == 0u || sp == 4u;
    let aa = max(length(vec2f(dpdx(in.local.x), dpdy(in.local.y))) * 1.4, 0.022);

    // Subtle museum drop shadow offset down-right
    let sp_shadow = vec2f((in.local.x - 0.055) / max(in.flap, 0.24), in.local.y - 0.065);
    let sh_mask = wing_shape(sp_shadow, narrow, has_tail, aa * 1.6);
    let shadow_a = clamp(max(max(sh_mask.x, sh_mask.y), sh_mask.z) * (0.10 + 0.16 * in.settle), 0.0, 0.30);

    let p = vec2f(in.local.x / max(in.flap, 0.24), in.local.y);
    let m = wing_shape(p, narrow, has_tail, aa);
    let wing_a = max(m.x, m.y);
    let mask = max(wing_a, m.z);

    // Delicate tiny engraved plate number fading in quietly at lower-right when settled
    var num_a = 0.0;
    if in.settle > 0.40 && in.local.x > 0.56 && in.local.x < 0.96 && in.local.y > 0.66 && in.local.y < 0.92 {
        let num = in.spec_id + 1u;
        let d0 = plate_digit(num / 10u, vec2f((in.local.x - 0.60) / 0.14, (in.local.y - 0.69) / 0.20));
        let d1 = plate_digit(num % 10u, vec2f((in.local.x - 0.78) / 0.14, (in.local.y - 0.69) / 0.20));
        num_a = max(d0, d1) * smoothstep(0.40, 0.85, in.settle) * 0.28;
    }

    if mask < 0.01 && shadow_a < 0.01 && num_a < 0.01 {
        discard;
    }

    let u_w = abs(p.x);
    let v_w = p.y;
    let fore = m.x >= m.y;

    // Hand-coloured naturalist plate pigments (matching TUI fable.ts with smooth anti-aliased markings)
    var pig = vec3f(0.8);
    if sp == 0u {
        // Graphium: obsidian velvet with luminous teal-green window panes
        let band_d = abs(v_w - (0.50 * u_w - 0.34));
        let pane = smoothstep(0.16, 0.10, band_d) * smoothstep(-0.35, 0.15, sin(u_w * 16.0));
        pig = mix(select(vec3f(0.17, 0.18, 0.16), vec3f(0.14, 0.13, 0.12), fore), vec3f(0.28, 0.80, 0.66), pane);
    } else if sp == 1u {
        // Red-banded: warm umber crossed by a soft scarlet bar
        let bar = select(0.0, smoothstep(0.16, 0.09, abs(v_w + 0.14 - 0.30 * u_w)), fore);
        pig = mix(vec3f(0.29, 0.17, 0.12), vec3f(0.88, 0.22, 0.14), bar);
    } else if sp == 2u {
        // Sulphur: sunlit ochre-yellow dipped in tangerine at forewing tips
        let tip = select(0.0, smoothstep(0.56, 0.72, u_w) * smoothstep(0.06, -0.10, v_w), fore);
        pig = mix(vec3f(0.92, 0.80, 0.30), vec3f(0.95, 0.48, 0.14), tip);
    } else if sp == 3u {
        // Small Blue: slate-edged iridescent periwinkle-cerulean
        let rim = smoothstep(0.64, 0.80, u_w);
        pig = mix(vec3f(0.42, 0.60, 0.92), vec3f(0.18, 0.21, 0.30), rim);
    } else if sp == 4u {
        // Checkered swallowtail: velvet black with warm cream spot rows
        let spot = smoothstep(0.18, 0.45, sin(u_w * 13.0) * sin(v_w * 13.0 + 1.0));
        pig = mix(vec3f(0.15, 0.13, 0.11), vec3f(0.92, 0.84, 0.56), spot);
    } else if sp == 5u {
        // Glasswing: pale warm peach with crimson hindwing eyespot
        let eye = select(smoothstep(0.14, 0.07, length(vec2f(u_w - 0.34, v_w - 0.24))), 0.0, fore);
        pig = mix(vec3f(0.88, 0.74, 0.65), vec3f(0.84, 0.22, 0.18), eye);
    } else {
        // Hawk moth: narrow olive forewings with pale rose stripe, blush hindwings
        let stripe = select(0.0, smoothstep(0.10, 0.04, abs(v_w - 0.34 * u_w + 0.11)), fore);
        let fore_c = mix(vec3f(0.38, 0.44, 0.24), vec3f(0.80, 0.62, 0.65), stripe);
        pig = select(vec3f(0.85, 0.40, 0.48), fore_c, fore);
    }

    // Delicate dark scale veins & soft outer margin vignette so wings feel illustrated, never flat clipart
    let vein = smoothstep(0.84, 0.98, abs(sin(atan2(v_w + 0.06, u_w + 0.06) * 8.0))) * 0.24;
    let margin_shade = smoothstep(0.58, 0.96, length(vec2f(u_w, v_w * 1.1))) * 0.20;
    pig *= (1.0 - vein - margin_shade);
    pig = mix(pig, vec3f(0.14, 0.12, 0.10), m.z);

    let spec = pow(max(1.0 - abs(in.flap - 0.74) * 2.5, 0.0), 3.0) * 0.14;
    var lin = srgb_to_linear(clamp(pig + vec3f(spec), vec3f(0.0), vec3f(1.0)));
    lin *= select(0.88, 0.74, dark); // calm archival illumination in dark mode

    let sh_col = select(srgb_to_linear(vec3f(0.72, 0.68, 0.62)), vec3f(0.0), dark);
    let num_col = select(srgb_to_linear(vec3f(0.46, 0.38, 0.28)), srgb_to_linear(vec3f(0.62, 0.52, 0.38)), dark);

    var out_a = clamp(max(mask * 0.90, shadow_a), 0.0, 1.0);
    var out_rgb = mix(sh_col, lin, clamp(mask / max(out_a, 1e-4), 0.0, 1.0));
    if num_a > 0.01 && mask < 0.05 {
        out_a = max(out_a, num_a);
        out_rgb = mix(out_rgb, num_col, clamp(num_a / max(out_a, 1e-4), 0.0, 1.0));
    }
    return vec4f(out_rgb * out_a, out_a);
}
