// Opus — the magnum opus: a grand two-arm logarithmic spiral galaxy turning in the dark.
// Faithful to the TUI palette & restraint: deep cosmic canvas, domain-warped plum/indigo
// nebula, Anthropic clay & warm ivory spiral arms with concave dark dust lanes, soft
// 8-spike diffraction nucleus, matched-winding instanced starfield, occasional twin-tail
// comet, and smooth-fading pointer gravitational lens.

struct SceneUniforms {
    size: vec2f,       // logical points (w, h)
    time: f32,         // seconds
    dark: f32,         // 1.0 dark, 0.0 light
    quality: f32,      // 0.0 low, 1.0 standard, 2.0 high
    variant: f32,      // SceneVariant index (8.0 = force comet)
    pointer: vec2f,    // logical points
    pointer_vel: vec2f,
    pointer_active: f32, // smooth 0..1 strength (decays to 0 when idle)
    scale: f32,
    extra: vec4f,
    sky: vec4f,
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

struct StarState {
    pos_off: vec2f,
    vel: vec2f,
    energy: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(1) @binding(0) var<storage, read> star_sim: array<StarState>;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318530;
// Spiral arm winding constant shared by gas arms AND star placement so stars sit inside arms.
const SPIRAL_K: f32 = 2.65;
const DISC_TILT_Y: f32 = 0.44;

const QUAD = array<vec2f, 6>(
    vec2f(-1.0, -1.0), vec2f(-1.0, 1.0), vec2f(1.0, -1.0),
    vec2f(1.0, -1.0),  vec2f(-1.0, 1.0), vec2f(1.0, 1.0),
);

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c < vec3f(0.04045));
}

fn galaxy_centre() -> vec2f {
    let base = u.size * vec2f(0.76, 0.34);
    return mix(base, u.pointer, 0.025 * u.pointer_active);
}

fn galaxy_radius() -> f32 {
    return min(u.size.x, u.size.y) * 0.62;
}

fn galaxy_tilt() -> f32 {
    let lean = (u.pointer.x / max(u.size.x, 1.0) - 0.5) * 0.08 * u.pointer_active;
    return -0.36 + lean;
}

struct SkyOut {
    @builtin(position) clip: vec4f,
    @location(0) pt: vec2f,
};

@vertex fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyOut {
    let tri = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = tri[vi];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return SkyOut(vec4f(pos, 0.0, 1.0), uv * u.size);
}

fn sample_soft(p: vec2f, lod: f32) -> vec4f {
    return textureSampleLevel(noise_tex, smp_repeat, p, lod);
}

fn spike_beam(p: vec2f, dir: vec2f, span: f32, width: f32) -> f32 {
    let along = abs(dot(p, dir));
    let across = abs(dot(p, vec2f(-dir.y, dir.x)));
    let radial = exp(-along / (span * 0.34)) * (1.0 - smoothstep(span * 0.72, span, along));
    let thin = exp(-(across * across) / (width * width));
    return radial * thin;
}

@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);

    // Subtle pointer gravitational lens distortion (decays smoothly to 0 when cursor is idle)
    var pt = in.pt;
    var einstein_ring = 0.0;
    if u.pointer_active > 0.01 {
        let dp = pt - u.pointer;
        let dist = length(dp);
        let r_e = 38.0;
        if dist > 4.0 && dist < 200.0 {
            let deflect = (r_e * r_e) / (dist * dist + r_e * r_e * 0.55) * smoothstep(200.0, 26.0, dist) * u.pointer_active;
            pt -= dp * deflect * 0.36;
            einstein_ring = exp(-pow((dist - r_e * 0.68) / 3.2, 2.0)) * 0.14 * u.pointer_active;
        }
    }

    let c = galaxy_centre();
    let rad = galaxy_radius();
    let tilt = galaxy_tilt();
    let ct = cos(tilt);
    let st = sin(tilt);

    let rel = pt - c;
    let r_screen = length(rel) / max(rad, 1.0);

    // Domain-warped deep cosmic nebula (soft, low-frequency, dark plum & midnight indigo)
    let uv_n = rel / max(rad, 1.0) * 0.44;
    let w1 = sample_soft(uv_n * 0.55 + vec2f(u.time * 0.0025, -u.time * 0.0018), 2.1).rg;
    let w2 = sample_soft(uv_n * 0.90 + (w1 - 0.5) * 0.22 + vec2f(-u.time * 0.0018, u.time * 0.0014), 1.4);
    let cloud = smoothstep(0.24, 0.86, w2.r);

    // Elliptical galaxy disc coordinates
    let gx = rel.x * ct + rel.y * st;
    let gy = (-rel.x * st + rel.y * ct) / DISC_TILT_Y;
    let r_disc = length(vec2f(gx, gy)) / max(rad, 1.0);
    let theta = atan2(gy, gx);

    // Two-arm logarithmic spiral density wave matching vs_star's SPIRAL_K winding
    let pattern_rot = u.time * 0.012;
    let psi = 2.0 * (theta - pattern_rot - SPIRAL_K * log(r_disc + 0.055));
    let arm_wave = max(0.5 + 0.5 * cos(psi), 0.0);
    let arm_soft = pow(arm_wave, 1.9);
    let arm_core = pow(arm_wave, 4.0);

    // Differential rotation for gaseous arm wisps and dark dust lanes
    let shear = u.time * 0.018 / (r_disc + 0.28);
    let cs = cos(shear);
    let sn = sin(shear);
    let rot_uv = vec2f(gx * cs - gy * sn, gx * sn + gy * cs) / max(rad, 1.0);
    let gas_n = sample_soft(rot_uv * 1.45 + vec2f(0.17, 0.61), 0.9);
    let dust_n = sample_soft(rot_uv * 2.20 + (gas_n.rg - 0.5) * 0.20, 0.6);

    let disc_env = exp(-r_disc * 2.15) * smoothstep(1.38, 0.14, r_disc);
    let arm_glow = (arm_soft * 0.55 + arm_core * 0.65) * disc_env * (0.48 + 0.72 * gas_n.r);

    // Rich dark dust lane hugging the inner concave edge of each spiral arm
    let dust_wave = pow(max(0.5 + 0.5 * cos(psi + 0.72), 0.0), 3.2);
    let dust_absorb = dust_wave * smoothstep(0.08, 0.38, r_disc) * smoothstep(1.15, 0.22, r_disc)
        * smoothstep(0.28, 0.78, dust_n.b) * 0.64;

    // Distant ambient nebula pools (deep plum lower-left, midnight indigo upper-right, warm clay core)
    let d_plum   = length((pt - vec2f(u.size.x * 0.28, u.size.y * 0.78)) / (rad * 1.25));
    let d_indigo = length((pt - (c + vec2f(0.12, -0.10) * rad)) / (rad * 1.15));
    let d_clay   = length((pt - c) / (rad * 0.52));
    let neb_p = exp(-d_plum * d_plum * 1.9) * (0.55 + 0.50 * cloud);
    let neb_i = exp(-d_indigo * d_indigo * 2.1) * (0.55 + 0.45 * w2.g);
    let neb_c = exp(-d_clay * d_clay * 2.6) * (0.65 + 0.40 * gas_n.r);

    // Warm, restrained galactic core bulge + delicate 8-spike Claude diffraction spark
    let bulge = exp(-r_screen * r_screen * 95.0) * 0.72 + exp(-r_screen * 9.5) * 0.24;
    let pulse = 0.92 + 0.08 * sin(u.time * 0.85);
    let spin = 0.10 + u.time * 0.022;
    let d1 = vec2f(cos(spin), sin(spin));
    let d2 = vec2f(cos(spin + 0.785398), sin(spin + 0.785398));
    let d1p = vec2f(-d1.y, d1.x);
    let d2p = vec2f(-d2.y, d2.x);
    let spark_primary = max(spike_beam(rel, d1, 30.0 * pulse, 1.05), spike_beam(rel, d1p, 30.0 * pulse, 1.05));
    let spark_diag = max(spike_beam(rel, d2, 18.0 * pulse, 0.85), spike_beam(rel, d2p, 18.0 * pulse, 0.85));
    let spark = max(spark_primary, spark_diag * 0.65);

    // Occasional twin-tail comet (forced when variant == 8)
    let comet_period = 36.0;
    let comet_phase = select(fract(u.time / comet_period), 0.36, u.variant > 7.5 && u.variant < 8.5);
    var comet_col = vec3f(0.0);
    if comet_phase > 0.15 && comet_phase < 0.62 {
        let cu = (comet_phase - 0.15) / 0.47;
        let head = u.size * vec2f(0.14 + cu * 0.52, 0.12 + cu * 0.32 + sin(cu * PI) * 0.04);
        let dp_c = pt - head;
        let tail_dir = normalize(vec2f(-0.85, -0.52));
        let perp = vec2f(-tail_dir.y, tail_dir.x);
        let along = dot(dp_c, tail_dir);
        let across = dot(dp_c, perp);
        let env_t = smoothstep(0.0, 0.12, cu) * smoothstep(1.0, 0.84, cu);
        let coma = exp(-dot(dp_c, dp_c) / 10.0) * 1.25 + exp(-length(dp_c) / 9.0) * 0.28;
        let ion = select(0.0, exp(-along / 96.0) * exp(-(across * across) / (8.0 + along * 0.38)), along > 0.0);
        let dust_curve = across - along * along * 0.0009;
        let dust_t = select(0.0, exp(-along / 70.0) * exp(-(dust_curve * dust_curve) / (18.0 + along * 0.9)), along > 0.0);
        comet_col = (
            srgb_to_linear(vec3f(1.0, 0.96, 0.90)) * coma
            + srgb_to_linear(vec3f(0.38, 0.72, 1.0)) * ion * 0.52
            + srgb_to_linear(vec3f(0.95, 0.74, 0.54)) * dust_t * 0.34
        ) * env_t;
    }

    var color: vec3f;
    if dark {
        // Properly linearized Anthropic clay / warm ivory / deep plum / midnight indigo palette
        let plum   = srgb_to_linear(vec3f(0.28, 0.12, 0.26));
        let indigo = srgb_to_linear(vec3f(0.14, 0.15, 0.34));
        let clay   = srgb_to_linear(vec3f(0.84, 0.45, 0.30));
        let ivory  = srgb_to_linear(vec3f(1.00, 0.91, 0.80));
        let copper = srgb_to_linear(vec3f(0.66, 0.34, 0.24));

        var col = canvas_lin;
        col += plum * neb_p * 0.45;
        col += indigo * neb_i * 0.42;
        col += copper * neb_c * 0.32;

        // Warm dusty clay/amber inner spiral arms fading into muted rose-indigo outer arms
        let arm_tint = mix(
            mix(indigo * 1.15, clay, smoothstep(0.92, 0.12, r_disc)),
            ivory,
            smoothstep(0.34, 0.04, r_disc) * 0.58,
        );
        col += arm_tint * arm_glow * 0.68;
        col *= (1.0 - dust_absorb);

        // Warm creamy core + subtle 8-spike diffraction star (no white blowout)
        col += mix(clay, ivory, 0.78) * bulge * 0.72;
        col += ivory * spark * 0.62;
        col += comet_col * 0.80;
        col += srgb_to_linear(vec3f(0.65, 0.78, 1.0)) * einstein_ring;
        color = col;
    } else {
        let wash_v = srgb_to_linear(vec3f(0.46, 0.34, 0.64));
        let wash_b = srgb_to_linear(vec3f(0.30, 0.40, 0.70));
        let wash_c = srgb_to_linear(vec3f(0.76, 0.40, 0.26));
        let arm_ink = mix(wash_v, wash_c, smoothstep(0.90, 0.12, r_disc));

        var col = vec3f(1.0);
        col = mix(col, wash_v, clamp(neb_p * 0.14, 0.0, 0.18));
        col = mix(col, wash_b, clamp(neb_i * 0.12, 0.0, 0.16));
        col = mix(col, wash_c, clamp(neb_c * 0.18, 0.0, 0.24));
        col = mix(col, arm_ink, clamp(arm_glow * 0.32 * (1.0 - dust_absorb * 0.35), 0.0, 0.38));
        col = mix(col, srgb_to_linear(vec3f(0.70, 0.36, 0.24)), clamp(bulge * 0.44, 0.0, 0.54));
        col = mix(col, srgb_to_linear(vec3f(0.54, 0.22, 0.14)), clamp(spark * 0.48, 0.0, 0.58));
        col = mix(col, srgb_to_linear(vec3f(0.22, 0.44, 0.76)), clamp(length(comet_col) * 0.25, 0.0, 0.42));
        color = col;
    }

    return vec4f(color, 1.0);
}

fn hash(key: u32) -> f32 {
    var x = key;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

struct StarOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) tint: vec4f,
    @location(2) hero: f32,
};

@vertex fn vs_star(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> StarOut {
    let seed = 11u * id + 37u;
    let c = galaxy_centre();
    let rad = galaxy_radius();
    let tilt = galaxy_tilt();
    let ct = cos(tilt);
    let st = sin(tilt);

    let is_bg = hash(seed + 9u) < 0.14;
    var p: vec2f;
    var r_norm: f32;
    if is_bg {
        // Sparse quiet deep-space background stars
        p = vec2f(hash(seed + 5u) * u.size.x, hash(seed + 6u) * u.size.y);
        r_norm = 0.88;
    } else {
        // Stars distributed organically within the two spiral arms (exact SPIRAL_K match!)
        r_norm = 0.075 + 0.98 * pow(max(hash(seed), 0.0001), 0.72);
        let arm = f32(id & 1u);
        // Gaussian-like angular scatter (sum of 2 uniforms) so arms read as organic star clouds, never polka-dot lines
        let g_rand = (hash(seed + 1u) + hash(seed + 13u) - 1.0);
        let spread = g_rand * (0.28 + 0.52 * r_norm);
        let theta = PI * arm + SPIRAL_K * log(0.055 + r_norm) + spread + u.time * 0.012;
        let ex = cos(theta) * r_norm * rad;
        let ey = sin(theta) * r_norm * rad * DISC_TILT_Y;
        p = c + vec2f(ex * ct - ey * st, ex * st + ey * ct);
    }

    let sim = star_sim[id];
    let use_sim = u.quality >= 0.5;
    if use_sim {
        p += sim.pos_off;
    }

    let hero = select(0.0, 1.0, hash(seed + 7u) > 0.988 && r_norm > 0.24);
    let twinkle = 0.62 + 0.38 * sin(u.time * (0.9 + hash(seed + 8u) * 1.3) + hash(seed + 2u) * TAU);
    let exc = select(0.0, sim.energy, use_sim);
    // Fine pinpoint stars rather than bloated polka-dots
    let base_r = 0.75 + pow(max(hash(seed + 3u), 0.0), 4.2) * 1.65 + hero * 3.0 + exc * 1.0;

    let hue = hash(seed + 4u);
    let dark = u.dark > 0.5;
    var tint_rgb: vec3f;
    if dark {
        if hue < 0.50 {
            tint_rgb = srgb_to_linear(vec3f(0.96, 0.88, 0.78)); // warm ivory
        } else if hue < 0.82 {
            tint_rgb = srgb_to_linear(vec3f(0.88, 0.52, 0.36)); // Anthropic clay
        } else {
            tint_rgb = srgb_to_linear(vec3f(0.68, 0.72, 0.96)); // cool starlight
        }
        if hero > 0.5 {
            tint_rgb *= 1.35;
        }
        if exc > 0.02 {
            tint_rgb = mix(tint_rgb, srgb_to_linear(vec3f(0.98, 0.88, 0.74)), exc * 0.55) * (1.0 + exc * 0.55);
        }
    } else {
        if hue < 0.50 {
            tint_rgb = srgb_to_linear(vec3f(0.32, 0.18, 0.14));
        } else if hue < 0.82 {
            tint_rgb = srgb_to_linear(vec3f(0.72, 0.30, 0.16));
        } else {
            tint_rgb = srgb_to_linear(vec3f(0.24, 0.22, 0.56));
        }
    }

    let near = max(0.0, 1.0 - distance(p, u.pointer) / 145.0) * u.pointer_active;
    let core_att = smoothstep(0.07, 0.24, r_norm);
    let bg_att = select(1.0, 0.36, is_bg);
    let alpha = clamp(((0.85 - r_norm * 0.45) * twinkle * core_att + (near + exc * 0.45) * 0.45) * bg_att, 0.0, 1.0)
        * select(0.52, 0.72, dark);

    let q = QUAD[vi];
    var local_world = q * base_r;
    if use_sim {
        let speed = length(sim.vel);
        if speed > 8.0 {
            let vdir = sim.vel / speed;
            let vperp = vec2f(-vdir.y, vdir.x);
            let stretch = 1.0 + min(speed * 0.018, 2.0);
            local_world = vdir * (q.x * base_r * stretch) + vperp * (q.y * base_r);
        }
    }
    let world = p + local_world;
    let ndc = vec2f(world.x / u.size.x * 2.0 - 1.0, 1.0 - world.y / u.size.y * 2.0);
    return StarOut(vec4f(ndc, 0.0, 1.0), q, vec4f(tint_rgb, alpha), hero);
}

@fragment fn fs_star(in: StarOut) -> @location(0) vec4f {
    let d2 = dot(in.local, in.local);
    if d2 > 1.0 {
        discard;
    }
    var glow = exp(-d2 * 8.5) * 0.90 + exp(-d2 * 3.0) * 0.12;
    if in.hero > 0.5 {
        let sx = exp(-abs(in.local.y) * 16.0) * exp(-abs(in.local.x) * 3.2);
        let sy = exp(-abs(in.local.x) * 16.0) * exp(-abs(in.local.y) * 3.2);
        glow = max(glow, (sx + sy) * 0.62);
    }
    let a = clamp(glow * in.tint.a, 0.0, 1.0);
    return vec4f(in.tint.rgb * a, a);
}
