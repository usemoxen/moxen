// Astra — "per aspera ad astra": interstellar voyage on a 36 s loop
// (drop-out arrival -> cruise -> spool-up -> hyperspace jump).
// True 3D instanced star streaks that blue-shift and elongate along radial
// perspective rays during jump, turning sapphire hyperspace tunnel, destination
// star / pulsar with cool horizontal anamorphic lens flare, and pointer steering.

struct SceneUniforms {
    size: vec2f,
    time: f32,
    dark: f32,
    quality: f32,
    variant: f32, // 5 = cruise, 6 = jump, 7 = arrive, else live 36s voyage loop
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
const LOOP_S: f32 = 36.0;

const QUAD = array<vec2f, 6>(
    vec2f(0.0, -1.0), vec2f(0.0, 1.0), vec2f(1.0, -1.0),
    vec2f(1.0, -1.0), vec2f(0.0, 1.0), vec2f(1.0, 1.0),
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

// Effective loop time `s` (0..36), warp factor (0..1), and voyage travel distance
fn voyage_state() -> vec4f {
    let v = i32(round(u.variant));
    var t_eff = u.time;
    if v == 5 {
        // Cruise
        t_eff = 10.0 + (u.time % 10.0);
    } else if v == 6 {
        // Full hyperspace jump
        t_eff = 30.5 + (u.time % 4.0);
    } else if v == 7 {
        // Drop-out arrival with sweeping pulsar
        t_eff = 36.0 * 4.0 + 1.4 + (u.time % 2.5);
    }
    let voyage = floor(t_eff / LOOP_S);
    let s = t_eff - voyage * LOOP_S;
    // Warp intensity: 1.0 during jump (28..36), ramps down 0..2.2, ramps up 24..28
    var warp = 0.0;
    if s < 2.2 {
        warp = 1.0 - smoothstep(0.0, 2.2, s);
    } else if s >= 24.0 && s < 28.5 {
        let k = smoothstep(24.0, 28.5, s);
        warp = k * k;
    } else if s >= 28.5 {
        warp = 1.0;
    }
    // Travel distance in depth units (smooth monotonic advance)
    let dist = voyage * 18.0 + s * 0.14 + warp * 2.2 * max(s - 24.0, 0.0) * 0.45;
    let arrival_flash = select(0.0, exp(-s * 2.2), s < 2.5) * select(1.0, 0.25, v == 5);
    return vec4f(s, warp, dist, arrival_flash);
}

fn vanishing_point() -> vec2f {
    // Vanishing point sits cleanly in the upper-right, steered subtly by pointer
    let base = u.size * vec2f(0.81, 0.28);
    if u.pointer_active > 0.01 {
        return mix(base, u.pointer, 0.14 * u.pointer_active);
    }
    return base;
}

fn flight_bank() -> f32 {
    let idle_bank = 0.03 * sin(u.time * 0.18);
    if u.pointer_active > 0.01 {
        let ptr_bank = (u.pointer.x / max(u.size.x, 1.0) - 0.5) * 0.16;
        return mix(idle_bank, ptr_bank, u.pointer_active);
    }
    return idle_bank;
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

// Cool horizontal anamorphic lens flare + optical core
fn anamorphic_flare(dp: vec2f, radius: f32, col_tint: vec3f, power: f32) -> vec3f {
    let d = length(dp);
    let core = exp(-(d * d) / (radius * radius * 0.58)) * 1.18;
    let halo = exp(-d / (radius * 2.4)) * 0.30;
    // Delicate horizontal cyan-blue anamorphic cinema streak
    let streak_x = exp(-abs(dp.x) / (radius * 11.5));
    let streak_y = exp(-(dp.y * dp.y) / max(radius * radius * 0.075, 1.0));
    let streak = streak_x * streak_y * 0.52;
    let blue_tint = srgb_to_linear(vec3f(0.38, 0.72, 1.00));
    return (vec3f(1.0, 0.98, 0.96) * core + col_tint * halo + blue_tint * streak) * power;
}

@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let st = voyage_state();
    let s = st.x;
    let warp = st.y;
    let flash = st.w;

    let vp = vanishing_point();
    let rel = in.pt - vp;
    let r = max(length(rel), 1.0);
    let ang = atan2(rel.y, rel.x);
    let min_dim = min(u.size.x, u.size.y);

    var col = canvas_lin;

    // Turning hyperspace tunnel during spool-up and jump (log-polar radial vortex)
    let tunnel_vis = smoothstep(0.05, 0.65, warp);
    if tunnel_vis > 0.005 {
        let log_r = log(r / (min_dim * 0.08) + 0.15);
        let u_ang = ang / TAU + u.time * 0.045;
        let t1 = textureSampleLevel(noise_tex, smp_repeat, vec2f(u_ang * 4.0, log_r * 0.22 - u.time * 0.55), 1.9);
        let t2 = textureSampleLevel(noise_tex, smp_repeat, vec2f(u_ang * 9.0 - 0.3, log_r * 0.38 - u.time * 0.95), 1.6);
        let ribs = smoothstep(0.32, 0.88, t1.r) * (0.45 + 0.70 * t2.b);
        let radial_env = smoothstep(18.0, 110.0, r) * exp(-r / (min_dim * 0.82));
        let tun_dark = mix(
            srgb_to_linear(vec3f(0.08, 0.30, 0.86)),
            srgb_to_linear(vec3f(0.42, 0.82, 1.00)),
            t2.r,
        );
        let tun_light = mix(
            srgb_to_linear(vec3f(0.22, 0.44, 0.86)),
            srgb_to_linear(vec3f(0.38, 0.64, 0.94)),
            t2.r,
        );
        if dark {
            col += tun_dark * ribs * radial_env * tunnel_vis * 0.28;
        } else {
            col = mix(col, tun_light, clamp(ribs * radial_env * tunnel_vis * 0.18, 0.0, 0.22));
        }
    }

    // Subtle cool interstellar haze around the vanishing point
    let vp_glow = exp(-(r * r) / (min_dim * min_dim * 0.16));
    if dark {
        col += srgb_to_linear(vec3f(0.08, 0.18, 0.44)) * vp_glow * (0.22 + 0.35 * warp);
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.84, 0.90, 0.98)), vp_glow * (0.22 + 0.18 * warp));
    }

    // Destination star / pulsar ahead of the ship (grows during cruise, blooms at arrival)
    let dest_vis = 1.0 - smoothstep(0.45, 0.92, warp);
    if dest_vis > 0.01 {
        let dest_pos = vp + vec2f(min_dim * 0.04, -min_dim * 0.03);
        let dp = in.pt - dest_pos;
        let is_pulsar = i32(round(u.variant)) == 7 || (i32(floor(u.time / LOOP_S)) % 3 == 2);
        let star_r = (6.5 + smoothstep(2.0, 26.0, s) * 5.0) * (1.0 + flash * 0.6);
        let star_tint = select(
            srgb_to_linear(vec3f(0.56, 0.78, 1.00)),
            srgb_to_linear(vec3f(0.32, 0.62, 1.00)),
            is_pulsar,
        );
        let fl = anamorphic_flare(dp, star_r, star_tint, dest_vis * (0.78 + flash * 0.5));
        if dark {
            col += fl;
        } else {
            let l_star = srgb_to_linear(vec3f(0.16, 0.38, 0.78));
            let k = clamp(length(fl) * 0.42, 0.0, 0.72);
            col = mix(col, l_star, k);
        }

        // Sweeping twin pulsar lighthouse beams on arrival / pulsar destination
        if is_pulsar {
            let beam_a = u.time * 0.85 + 0.5;
            let bd = vec2f(cos(beam_a), sin(beam_a));
            let along = abs(dot(dp, bd));
            let across = abs(dot(dp, vec2f(-bd.y, bd.x)));
            let cone = exp(-(across * across) / (18.0 + along * along * 0.008)) * exp(-along / 260.0);
            let p_c = select(srgb_to_linear(vec3f(0.24, 0.52, 0.90)), srgb_to_linear(vec3f(0.42, 0.80, 1.00)), dark);
            if dark {
                col += p_c * cone * dest_vis * 0.28;
            } else {
                col = mix(col, p_c, clamp(cone * dest_vis * 0.18, 0.0, 0.22));
            }
        }
    }

    // Soft azure drop-out arrival flash
    if flash > 0.01 {
        let f_env = exp(-r / (min_dim * 0.55)) * flash;
        if dark {
            col += srgb_to_linear(vec3f(0.45, 0.78, 1.00)) * f_env * 0.48;
        } else {
            col = mix(col, srgb_to_linear(vec3f(0.75, 0.88, 1.00)), f_env * 0.25);
        }
    }

    return vec4f(col, 1.0);
}

struct StreakOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,   // x: 0=tail..1=head, y: -1..1 across width
    @location(1) tint: vec4f,
    @location(2) warp: f32,
};

@vertex fn vs_streak(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> StreakOut {
    let seed = id * 17u + 0xa57au;
    let st = voyage_state();
    let warp = st.y;
    let travel = st.z;

    // 3D cylindrical distribution around the flight axis (keeps immediate VP ring clean)
    let theta = hash(seed) * TAU + flight_bank();
    let rad_3d = 0.14 + pow(max(hash(seed + 1u), 0.0001), 0.72) * 1.85;
    let z0 = hash(seed + 2u);
    let speed_mul = 0.75 + hash(seed + 3u) * 0.65;
    // Wrap Z in (0.08..1.08) as the ship flies forward
    let z_head = 0.08 + fract(z0 - travel * 0.09 * speed_mul);
    let streak_dz = (0.006 + warp * 0.22) * speed_mul;
    let z_tail = min(z_head + streak_dz, 1.18);

    let vp = vanishing_point();
    let focal = min(u.size.x, u.size.y) * 0.52;
    let dir2 = vec2f(cos(theta), sin(theta)) * rad_3d * focal;
    let p_head = vp + dir2 / z_head;
    let p_tail = vp + dir2 / z_tail;

    let seg = p_head - p_tail;
    let seg_len = length(seg);
    let axis = select(vec2f(cos(theta), sin(theta)), seg / max(seg_len, 1e-4), seg_len > 0.5);
    let perp = vec2f(-axis.y, axis.x);

    let depth_near = 1.0 - smoothstep(0.12, 1.05, z_head);
    let width = (1.1 + hash(seed + 4u) * 1.4) * (0.65 + depth_near * 0.85);
    // Guarantee minimum circular dot size when cruising slowly
    let draw_tail = select(p_head - axis * (width * 2.0), p_tail, seg_len > width * 2.0);

    let q = QUAD[vi];
    let world = mix(draw_tail, p_head, q.x) + perp * (q.y * width);
    let ndc = vec2f(world.x / u.size.x * 2.0 - 1.0, 1.0 - world.y / u.size.y * 2.0);

    let hue = hash(seed + 5u);
    let dark = u.dark > 0.5;
    var base_c: vec3f;
    if dark {
        if hue < 0.55 {
            base_c = srgb_to_linear(vec3f(0.76, 0.88, 1.00)); // cool blue-white
        } else if hue < 0.85 {
            base_c = srgb_to_linear(vec3f(0.46, 0.76, 1.00)); // cyan-sapphire
        } else {
            base_c = srgb_to_linear(vec3f(0.98, 0.90, 0.78)); // warm distant star
        }
        // Doppler blue-shift at hyperspace jump
        base_c = mix(base_c, srgb_to_linear(vec3f(0.48, 0.84, 1.00)) * 1.45, warp * 0.65);
    } else {
        if hue < 0.65 {
            base_c = srgb_to_linear(vec3f(0.16, 0.36, 0.74));
        } else {
            base_c = srgb_to_linear(vec3f(0.24, 0.50, 0.82));
        }
    }

    let alpha = depth_near * smoothstep(0.08, 0.16, z_head) * select(0.76, 0.92, dark);
    return StreakOut(vec4f(ndc, 0.0, 1.0), q, vec4f(base_c, alpha), warp);
}

@fragment fn fs_streak(in: StreakOut) -> @location(0) vec4f {
    let across = abs(in.uv.y);
    let core_y = exp(-across * across * 5.2);
    // Smooth tapered tail -> hot incandescent blue-white head during warp; circular dot when cruising
    var profile: f32;
    if in.warp > 0.08 {
        let head = pow(max(in.uv.x, 0.0), 1.65) * smoothstep(1.0, 0.92, in.uv.x);
        profile = core_y * head;
    } else {
        let d2 = dot(vec2f((in.uv.x - 0.5) * 2.0, in.uv.y), vec2f((in.uv.x - 0.5) * 2.0, in.uv.y));
        if d2 > 1.0 { discard; }
        profile = exp(-d2 * 6.0);
    }
    let hot_head = smoothstep(0.75, 0.98, in.uv.x) * in.warp;
    let rgb = mix(in.tint.rgb, vec3f(1.25, 1.32, 1.45), hot_head * select(0.0, 0.7, u.dark > 0.5));
    let a = clamp(profile * in.tint.a, 0.0, 1.0);
    return vec4f(rgb * a, a);
}
