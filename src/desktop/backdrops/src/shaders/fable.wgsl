// Fable — illuminated natural-history specimen drawer.
// Warm dark archival drawer (or botanical plate in light theme) with subtle
// gallery lighting, hand-coloured butterflies and hawk moths rendered as
// instanced 3D-flapping botanical specimens with veins, eyespots, swallowtails,
// delicate drop shadows, and pointer repulsion (butterflies) / attraction (moths).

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
    let grain = (textureSampleLevel(noise_tex, smp_repeat, in.pt / 140.0, 0.4).a - 0.5) * 0.014;
    // Soft museum-case warm light lifting gently behind the right specimen display
    let spot_d = length((in.pt - vec2f(w * 0.84, h * 0.44)) / vec2f(w * 0.34, h * 0.48));
    let spot = exp(-spot_d * spot_d * 1.45);
    // Faint engraved plate frame rule in the far right margin
    let margin_x = w * 0.965;
    let margin_y0 = h * 0.08;
    let margin_y1 = h * 0.92;
    let rule = exp(-pow(in.pt.x - margin_x, 2.0) / 1.2)
        * smoothstep(margin_y0, margin_y0 + 18.0, in.pt.y)
        * smoothstep(margin_y1, margin_y1 - 18.0, in.pt.y);

    var col = canvas_lin;
    if dark {
        col += srgb_to_linear(vec3f(0.28, 0.21, 0.14)) * spot * 0.34 + grain * 0.45;
        col += srgb_to_linear(vec3f(0.52, 0.42, 0.28)) * rule * 0.16;
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.96, 0.93, 0.87)), spot * 0.65);
        col += vec3f(grain * 0.55);
        col = mix(col, srgb_to_linear(vec3f(0.72, 0.65, 0.54)), rule * 0.34);
    }
    return vec4f(max(col, vec3f(0.0)), 1.0);
}

// Specimen positions around the right specimen plate and subtle left periphery
fn pinned_slot(id: u32, w: f32, h: f32) -> vec2f {
    // Graceful specimen-plate arrangement hugging the right gallery flank and bottom-left margin
    let slots = array<vec2f, 22>(
        vec2f(0.84, 0.14), vec2f(0.91, 0.18), vec2f(0.78, 0.23), vec2f(0.87, 0.28),
        vec2f(0.94, 0.33), vec2f(0.81, 0.38), vec2f(0.90, 0.44), vec2f(0.83, 0.50),
        vec2f(0.93, 0.55), vec2f(0.86, 0.62), vec2f(0.79, 0.68), vec2f(0.91, 0.72),
        vec2f(0.84, 0.79), vec2f(0.93, 0.85), vec2f(0.76, 0.86), vec2f(0.11, 0.17),
        vec2f(0.08, 0.36), vec2f(0.13, 0.62), vec2f(0.09, 0.82), vec2f(0.18, 0.88),
        vec2f(0.72, 0.12), vec2f(0.68, 0.90),
    );
    let p = slots[id % 22u];
    return vec2f(p.x * w, p.y * h);
}

struct SpecOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) species: u32,
    @location(2) flap: f32,
    @location(3) settle: f32,
    @location(4) seed: f32,
};

@vertex fn vs_specimen(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> SpecOut {
    let seed = id * 23u + 0xf4b1u;
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let species = id % 7u;
    let is_moth = species == 6u;

    // Gentle cycle: specimens fly free, then settle softly into the pinned plate and breathe
    let cycle = fract(t / 28.0 + hash(seed) * 0.12);
    let settle = smoothstep(0.18, 0.38, cycle) * (1.0 - smoothstep(0.74, 0.92, cycle));

    let pin = pinned_slot(id, w, h);
    let drift_r = 46.0 + hash(seed + 1u) * 65.0;
    let drift_sp = 0.28 + hash(seed + 2u) * 0.32;
    let ph = hash(seed + 3u) * TAU;
    let free_off = vec2f(
        cos(t * drift_sp + ph) * drift_r + sin(t * drift_sp * 0.6 - ph) * 28.0,
        sin(t * drift_sp * 1.15 + ph) * drift_r * 0.72,
    );
    var pos = pin + free_off * (1.0 - settle);

    // Pointer interaction: butterflies startle gently away, hawk moths lean toward the lamp
    if u.pointer_active > 0.5 {
        let dp = pos - u.pointer;
        let d = length(dp);
        if d < 180.0 && d > 1.0 {
            let k = (1.0 - d / 180.0);
            let dir = dp / d;
            pos += dir * select(44.0, -34.0, is_moth) * k * k;
        }
    }

    // Heading: upright when pinned, tangent to flight when flying
    let vel = vec2f(-sin(t * drift_sp + ph), cos(t * drift_sp * 1.15 + ph) * 0.72);
    let fly_angle = atan2(vel.y, vel.x) + PI * 0.5;
    let pin_angle = (hash(seed + 4u) - 0.5) * 0.24;
    let angle = mix(fly_angle, pin_angle, settle);

    // Wing flap foreshortening (calm open display when settled, lively beat in flight)
    let beat_f = select(5.8, 9.5, is_moth) + hash(seed + 5u) * 2.5;
    let flap_fly = 0.42 + 0.58 * abs(sin(t * beat_f + ph));
    let flap_pin = 0.86 + 0.12 * sin(t * 0.9 + ph);
    let flap = mix(flap_fly, flap_pin, settle);

    let sizes = array<f32, 7>(38.0, 32.0, 27.0, 24.0, 38.0, 31.0, 35.0);
    let radius = sizes[species] * (0.86 + 0.28 * hash(seed + 6u));

    let q = QUAD[vi];
    let ca = cos(angle);
    let sa = sin(angle);
    let rot_q = vec2f(q.x * ca - q.y * sa, q.x * sa + q.y * ca);
    let world = pos + rot_q * radius;
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return SpecOut(vec4f(ndc, 0.0, 1.0), q, species, flap, settle, hash(seed + 7u));
}

// Evaluates sculpted butterfly/moth wing silhouette: (forewing, hindwing, body+antennae)
fn wing_shape(p: vec2f, narrow: bool, has_tail: bool) -> vec3f {
    let ax = abs(p.x);
    let y = p.y;

    // Sweeping pointed forewing (wider span, graceful upward-outward sweep)
    let fw_c = select(vec2f(0.50, -0.24), vec2f(0.56, -0.15), narrow);
    let fw_r = select(vec2f(0.54, 0.27), vec2f(0.55, 0.16), narrow);
    let fw_rot_a = select(-0.46, -0.22, narrow);
    let cf = cos(fw_rot_a);
    let sf = sin(fw_rot_a);
    let fp = vec2f(ax - fw_c.x, y - fw_c.y);
    let fr = vec2f(fp.x * cf - fp.y * sf, fp.x * sf + fp.y * cf) / fw_r;
    // Slight wingtip taper so forewings look sculpted, never plump circles
    let taper = 1.0 + max(fr.x, 0.0) * 0.28;
    let d_fore = length(vec2f(fr.x, fr.y * taper)) - 1.0;
    let fore = (1.0 - smoothstep(-0.07, 0.06, d_fore)) * smoothstep(0.02, 0.10, ax);

    // Sculpted scalloped hindwing (+ graceful swallowtail extensions)
    let hw_c = select(vec2f(0.32, 0.22), vec2f(0.28, 0.16), narrow);
    let hw_r = select(vec2f(0.31, 0.34), vec2f(0.26, 0.21), narrow);
    let hp = (vec2f(ax, y) - hw_c) / hw_r;
    let scallop = 0.035 * sin(atan2(hp.y, hp.x) * 8.0);
    var d_hind = length(hp) - 1.0 + scallop;
    if has_tail {
        let tp = vec2f((ax - 0.22 - (y - 0.45) * 0.12) / 0.048, (y - 0.64) / 0.26);
        d_hind = min(d_hind, length(tp) - 1.0);
    }
    let hind = (1.0 - smoothstep(-0.07, 0.06, d_hind)) * smoothstep(0.02, 0.09, ax);

    // Slender thorax + abdomen + delicate curved antennae
    let body_d = length(vec2f(ax / 0.056, (y - 0.05) / 0.42)) - 1.0;
    var body = 1.0 - smoothstep(-0.14, 0.14, body_d);
    if y < -0.26 && y > -0.74 {
        let ay = (-y - 0.28) / 0.44;
        let ant_x = 0.04 + ay * ay * 0.22;
        let d_ant = abs(ax - ant_x);
        let ant = (1.0 - smoothstep(0.012, 0.028, d_ant)) * smoothstep(0.0, 0.12, ay) * smoothstep(1.0, 0.85, ay);
        body = max(body, ant * 0.78);
    }
    return vec3f(fore, hind, body);
}

@fragment fn fs_specimen(in: SpecOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let sp = in.species;
    let narrow = sp == 6u;
    let has_tail = sp == 0u || sp == 4u;

    // Subtle museum drop shadow offset down-right
    let sp_shadow = vec2f((in.local.x - 0.06) / max(in.flap, 0.25), in.local.y - 0.07);
    let sh_mask = wing_shape(sp_shadow, narrow, has_tail);
    let shadow_a = clamp(max(max(sh_mask.x, sh_mask.y), sh_mask.z) * (0.14 + 0.18 * in.settle), 0.0, 0.35);

    let p = vec2f(in.local.x / max(in.flap, 0.25), in.local.y);
    let m = wing_shape(p, narrow, has_tail);
    let wing_a = max(m.x, m.y);
    let mask = max(wing_a, m.z);

    if mask < 0.01 && shadow_a < 0.01 {
        discard;
    }

    let u_w = abs(p.x);
    let v_w = p.y;
    let fore = m.x >= m.y;

    // Hand-coloured botanical species pigments (in sRGB, converted to linear at end)
    var pig = vec3f(0.8);
    if sp == 0u {
        // Graphium: charcoal with chain of luminous teal-green panes
        let band = abs(v_w - (0.50 * u_w - 0.36)) < 0.14 && sin(u_w * 18.0) > -0.25;
        pig = select(vec3f(0.15, 0.16, 0.15), vec3f(0.24, 0.84, 0.68), band);
    } else if sp == 1u {
        // Red-banded: warm umber crossed by scarlet bar
        let bar = fore && abs(v_w + 0.16 - 0.32 * u_w) < 0.13;
        pig = select(vec3f(0.32, 0.19, 0.13), vec3f(0.92, 0.22, 0.14), bar);
    } else if sp == 2u {
        // Sulphur: sunlit yellow, orange-dipped forewing tips
        let tip = fore && u_w > 0.62 && v_w < -0.02;
        pig = select(vec3f(0.95, 0.82, 0.28), vec3f(0.96, 0.48, 0.14), tip);
    } else if sp == 3u {
        // Small Blue: iridescent cerulean edged dark slate
        let rim = u_w > 0.72 || abs(v_w) > 0.48;
        pig = select(vec3f(0.38, 0.62, 0.96), vec3f(0.18, 0.22, 0.32), rim);
    } else if sp == 4u {
        // Checkered swallowtail: obsidian with cream-gold spots
        let spot = sin(u_w * 15.0) * sin(v_w * 15.0 + 1.0) > 0.25;
        pig = select(vec3f(0.15, 0.14, 0.12), vec3f(0.94, 0.85, 0.56), spot);
    } else if sp == 5u {
        // Glasswing: pale peach with crimson eyespot on hindwing
        let eye_d = length(vec2f(u_w - 0.36, v_w - 0.26));
        let eye = !fore && eye_d < 0.12;
        pig = select(vec3f(0.90, 0.76, 0.66), vec3f(0.86, 0.22, 0.18), eye);
    } else {
        // Hawk moth: olive forewings with pale stripe, rose-pink hindwings
        let stripe = fore && abs(v_w - 0.35 * u_w + 0.12) < 0.08;
        pig = select(vec3f(0.88, 0.42, 0.52), select(vec3f(0.38, 0.44, 0.24), vec3f(0.82, 0.64, 0.66), stripe), fore);
    }

    // Subtle botanical wing venation
    let vein = smoothstep(0.86, 0.98, abs(sin(atan2(v_w + 0.05, u_w + 0.05) * 9.0))) * 0.22;
    pig *= (1.0 - vein);
    // Dark velvety thorax/abdomen
    pig = mix(pig, vec3f(0.14, 0.12, 0.10), m.z);

    // Subtle iridescent specular highlight as wings tilt
    let spec = pow(max(1.0 - abs(in.flap - 0.72) * 2.5, 0.0), 3.0) * 0.16;
    var lin = srgb_to_linear(clamp(pig + vec3f(spec), vec3f(0.0), vec3f(1.0)));
    if dark {
        lin *= 0.88; // restrained museum lighting in dark theme
    } else {
        lin *= 0.92;
    }

    let sh_col = select(srgb_to_linear(vec3f(0.72, 0.68, 0.62)), vec3f(0.0), dark);
    let out_a = clamp(max(mask * 0.92, shadow_a), 0.0, 1.0);
    let out_rgb = mix(sh_col, lin, clamp(mask / max(out_a, 1e-4), 0.0, 1.0));
    return vec4f(out_rgb * out_a, out_a);
}
