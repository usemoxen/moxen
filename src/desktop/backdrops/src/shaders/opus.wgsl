// Opus — two-arm logarithmic spiral galaxy with silky domain-warped nebula,
// dark dust lanes, crisp 8-spike Claude nucleus, instanced Gaussian/diffraction stars,
// occasional comet, and subtle pointer gravitational lens.
// Renders linear HDR into Rgba16Float (fed into Dual-Kawase bloom + ACES + dither).

struct SceneUniforms {
    size: vec2f,       // logical points (w, h)
    time: f32,         // seconds
    dark: f32,         // 1.0 dark, 0.0 light
    quality: f32,      // 0.0 low, 1.0 standard, 2.0 high
    variant: f32,      // SceneVariant index (8.0 = force comet)
    pointer: vec2f,    // logical points
    pointer_vel: vec2f,
    pointer_active: f32,
    scale: f32,
    extra: vec4f,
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
    let base = u.size * vec2f(0.85, 0.19);
    return mix(base, u.pointer, 0.025 * u.pointer_active);
}

fn galaxy_radius() -> f32 {
    return min(u.size.x, u.size.y) * 0.78;
}

fn galaxy_tilt() -> f32 {
    let lean = select(0.0, (u.pointer.x / max(u.size.x, 1.0) - 0.5) * 0.08, u.pointer_active > 0.5);
    return -0.40 + lean;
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
    let radial = exp(-along / (span * 0.36)) * (1.0 - smoothstep(span * 0.72, span, along));
    let thin = exp(-(across * across) / (width * width));
    return radial * thin;
}

@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);

    // Subtle pointer gravitational lens distortion
    var pt = in.pt;
    var einstein_ring = 0.0;
    if u.pointer_active > 0.5 {
        let dp = pt - u.pointer;
        let dist = length(dp);
        let r_e = 42.0;
        if dist > 4.0 && dist < 220.0 {
            let deflect = (r_e * r_e) / (dist * dist + r_e * r_e * 0.5) * smoothstep(220.0, 28.0, dist);
            pt -= dp * deflect * 0.42;
            einstein_ring = exp(-pow((dist - r_e * 0.68) / 3.5, 2.0)) * 0.18;
        }
    }

    let c = galaxy_centre();
    let rad = galaxy_radius();
    let tilt = galaxy_tilt();
    let ct = cos(tilt);
    let st = sin(tilt);

    // Silky, low-frequency cosmic nebula tightly enveloping the upper-right galaxy
    let rel = pt - c;
    let r_screen = length(rel) / max(rad, 1.0);
    let uv_n = rel / max(rad, 1.0) * 0.42;
    let w1 = sample_soft(uv_n * 0.55 + vec2f(u.time * 0.003, -u.time * 0.002), 2.2).rg;
    let w2 = sample_soft(uv_n * 0.85 + (w1 - 0.5) * 0.15 + vec2f(-u.time * 0.002, u.time * 0.0015), 1.6);
    let cloud = smoothstep(0.22, 0.88, w2.r);

    // Elliptical galaxy disc coordinates
    let gx = rel.x * ct + rel.y * st;
    let gy = (-rel.x * st + rel.y * ct) / 0.42;
    let r_disc = length(vec2f(gx, gy)) / max(rad, 1.0);
    let theta = atan2(gy, gx);

    // Two-arm logarithmic spiral density wave (clamp bases >= 0 before pow!)
    let pattern_rot = u.time * 0.012;
    let psi = 2.0 * (theta - pattern_rot) - log(r_disc + 0.042) * 2.85;
    let arm_wave = max(0.5 + 0.5 * cos(psi), 0.0);
    let arm_tight = pow(arm_wave, 3.2);

    // Differential rotation for gaseous arm wisps and dark dust lanes
    let shear = u.time * 0.020 / (r_disc + 0.24);
    let cs = cos(shear);
    let sn = sin(shear);
    let rot_uv = vec2f(gx * cs - gy * sn, gx * sn + gy * cs) / max(rad, 1.0);
    let gas_n = sample_soft(rot_uv * 1.15 + vec2f(0.17, 0.61), 1.0);
    let dust_n = sample_soft(rot_uv * 1.85 + (gas_n.rg - 0.5) * 0.16, 0.8);

    let disc_env = exp(-r_disc * 2.35) * smoothstep(1.30, 0.12, r_disc);
    let arm_glow = arm_tight * disc_env * (0.45 + 0.65 * gas_n.r);
    // Subtle dark dust lane hugging the inner concave edge of each spiral arm
    let dust_wave = pow(max(0.5 + 0.5 * cos(psi + 0.60), 0.0), 3.6);
    let dust_absorb = dust_wave * smoothstep(0.10, 0.45, r_disc) * smoothstep(1.10, 0.25, r_disc)
        * smoothstep(0.36, 0.80, dust_n.b) * 0.48;

    // Soft atmospheric nebula pools matching the prototype's plum / indigo / terracotta balance
    let d_violet = length((pt - (c + vec2f(0.11, -0.06) * rad)) / (rad * 0.92));
    let d_blue   = length((pt - (c + vec2f(-0.18, 0.14) * rad)) / (rad * 0.78));
    let d_clay   = length((pt - c) / (rad * 0.46));
    let neb_v = exp(-d_violet * d_violet * 2.3) * (0.68 + 0.40 * cloud);
    let neb_b = exp(-d_blue * d_blue * 2.5) * (0.65 + 0.40 * w2.g);
    let neb_c = exp(-d_clay * d_clay * 2.9) * (0.72 + 0.35 * gas_n.r);

    // Sculpted core bulge + razor-sharp 8-spike Claude diffraction spark
    let bulge = exp(-r_screen * r_screen * 185.0) * 1.15 + exp(-r_screen * 14.0) * 0.24;
    let pulse = 0.90 + 0.10 * sin(u.time * 0.85);
    let spin = 0.08 + u.time * 0.025;
    let d1 = vec2f(cos(spin), sin(spin));
    let d2 = vec2f(cos(spin + 0.785398), sin(spin + 0.785398));
    let d1p = vec2f(-d1.y, d1.x);
    let d2p = vec2f(-d2.y, d2.x);
    let spark_primary = max(spike_beam(rel, d1, 46.0 * pulse, 1.15), spike_beam(rel, d1p, 46.0 * pulse, 1.15));
    let spark_diag = max(spike_beam(rel, d2, 26.0 * pulse, 0.90), spike_beam(rel, d2p, 26.0 * pulse, 0.90));
    let spark = max(spark_primary, spark_diag * 0.72);

    // Occasional comet (forced when variant == 8)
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
        let coma = exp(-dot(dp_c, dp_c) / 12.0) * 1.65 + exp(-length(dp_c) / 10.0) * 0.36;
        let ion = select(0.0, exp(-along / 110.0) * exp(-(across * across) / (9.0 + along * 0.42)), along > 0.0);
        let dust_curve = across - along * along * 0.0009;
        let dust_t = select(0.0, exp(-along / 78.0) * exp(-(dust_curve * dust_curve) / (22.0 + along * 1.0)), along > 0.0);
        comet_col = (vec3f(1.0, 0.96, 0.90) * coma + vec3f(0.32, 0.68, 1.0) * ion * 0.62 + vec3f(1.0, 0.76, 0.54) * dust_t * 0.38) * env_t;
    }

    var color: vec3f;
    if dark {
        let plum   = vec3f(0.16, 0.05, 0.28);
        let indigo = vec3f(0.04, 0.08, 0.28);
        let clay   = vec3f(0.68, 0.24, 0.16);
        let ivory  = vec3f(1.0, 0.92, 0.84);
        let rose   = vec3f(0.72, 0.24, 0.38);

        var col = canvas_lin;
        col += plum * neb_v * 0.18;
        col += indigo * neb_b * 0.16;
        col += clay * neb_c * 0.18;
        let arm_tint = mix(mix(indigo * 1.5, clay * 0.95, smoothstep(0.85, 0.15, r_disc)), rose, gas_n.b * 0.28);
        col += arm_tint * arm_glow * 0.36;
        col *= (1.0 - dust_absorb);
        // Controlled HDR nucleus + crisp 8-spike Claude diffraction star
        col += mix(clay, ivory, 0.68) * bulge * 0.82;
        col += vec3f(1.55, 1.42, 1.28) * spark * 1.10;
        col += comet_col * 0.85;
        col += vec3f(0.65, 0.78, 1.0) * einstein_ring;
        color = col;
    } else {
        // Luminous editorial light theme matching new-opus-light.png
        let wash_v = vec3f(0.42, 0.32, 0.66);
        let wash_b = vec3f(0.28, 0.42, 0.74);
        let wash_c = vec3f(0.76, 0.40, 0.28);
        let arm_ink = mix(wash_v, wash_c, smoothstep(0.90, 0.12, r_disc));

        var col = vec3f(1.0);
        col = mix(col, wash_v, clamp(neb_v * 0.17, 0.0, 0.22));
        col = mix(col, wash_b, clamp(neb_b * 0.13, 0.0, 0.18));
        col = mix(col, wash_c, clamp(neb_c * 0.20, 0.0, 0.26));
        col = mix(col, arm_ink, clamp(arm_glow * 0.30 * (1.0 - dust_absorb * 0.35), 0.0, 0.36));
        col = mix(col, vec3f(0.70, 0.36, 0.26), clamp(bulge * 0.46, 0.0, 0.56));
        col = mix(col, vec3f(0.56, 0.22, 0.14), clamp(spark * 0.56, 0.0, 0.66));
        col = mix(col, vec3f(0.22, 0.44, 0.76), clamp(length(comet_col) * 0.25, 0.0, 0.45));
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

    let is_bg = hash(seed + 9u) < 0.08;
    var p: vec2f;
    var r_norm: f32;
    if is_bg {
        // Sparse distant background stars, quieter on the left
        p = vec2f(hash(seed + 5u) * u.size.x, hash(seed + 6u) * u.size.y);
        r_norm = 0.88;
    } else {
        // Keep the very inner core clear of additive pile-up so the 8-spike spark shines crisply
        r_norm = 0.065 + 0.935 * pow(max(hash(seed), 0.0001), 0.64);
        let arm = f32(id & 1u);
        let spread = (hash(seed + 1u) - 0.5) * (0.20 + 0.62 * r_norm) * 0.78;
        let theta = PI * arm + 2.65 * log(0.042 + r_norm) + spread
            + u.time * 0.026 / (0.28 + r_norm);
        let ex = cos(theta) * r_norm * rad;
        let ey = sin(theta) * r_norm * rad * 0.42;
        p = c + vec2f(ex * ct - ey * st, ex * st + ey * ct);
    }

    // Apply compute-simulated gravitational deflection & orbital wake velocity
    let sim = star_sim[id];
    let use_sim = u.quality >= 0.5;
    if use_sim {
        p += sim.pos_off;
    }

    let hero = select(0.0, 1.0, hash(seed + 7u) > 0.978 && r_norm > 0.25);
    let twinkle = 0.58 + 0.42 * sin(u.time * (1.0 + hash(seed + 8u) * 1.4) + hash(seed + 2u) * TAU);
    let exc = select(0.0, sim.energy, use_sim);
    let base_r = 0.95 + pow(max(hash(seed + 3u), 0.0), 3.6) * 2.5 + hero * 4.2 + exc * 1.35;

    let hue = hash(seed + 4u);
    let dark = u.dark > 0.5;
    var tint_rgb: vec3f;
    if dark {
        if hue < 0.45 {
            tint_rgb = vec3f(0.72, 0.66, 0.58); // warm ivory
        } else if hue < 0.80 {
            tint_rgb = vec3f(0.68, 0.36, 0.24); // Anthropic clay
        } else {
            tint_rgb = vec3f(0.42, 0.38, 0.78); // cool violet-blue
        }
        if hero > 0.5 {
            tint_rgb *= 1.85;
        }
        if exc > 0.02 {
            tint_rgb = mix(tint_rgb, vec3f(0.95, 0.82, 0.68), exc * 0.65) * (1.0 + exc * 0.75);
        }
    } else {
        if hue < 0.45 {
            tint_rgb = vec3f(0.32, 0.18, 0.14);
        } else if hue < 0.80 {
            tint_rgb = vec3f(0.72, 0.30, 0.16);
        } else {
            tint_rgb = vec3f(0.24, 0.20, 0.58);
        }
    }

    let near = max(0.0, 1.0 - distance(p, u.pointer) / 145.0) * u.pointer_active;
    let core_att = smoothstep(0.06, 0.22, r_norm);
    let bg_att = select(1.0, 0.42, is_bg);
    let alpha = clamp(((1.0 - r_norm * 0.55) * twinkle * core_att + (near + exc * 0.5) * 0.55) * bg_att, 0.0, 1.0)
        * select(0.58, 0.85, dark);

    let q = QUAD[vi];
    // Subtly elongate tidally-accelerated stars along their compute velocity vector
    var local_world = q * base_r;
    if use_sim {
        let speed = length(sim.vel);
        if speed > 8.0 {
            let vdir = sim.vel / speed;
            let vperp = vec2f(-vdir.y, vdir.x);
            let stretch = 1.0 + min(speed * 0.022, 2.4);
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
    var glow = exp(-d2 * 7.5) * 0.92 + exp(-d2 * 2.6) * 0.18;
    if in.hero > 0.5 {
        let sx = exp(-abs(in.local.y) * 15.0) * exp(-abs(in.local.x) * 2.8);
        let sy = exp(-abs(in.local.x) * 15.0) * exp(-abs(in.local.y) * 2.8);
        glow = max(glow, (sx + sy) * 0.72);
    }
    let a = clamp(glow * in.tint.a, 0.0, 1.0);
    return vec4f(in.tint.rgb * a, a);
}
