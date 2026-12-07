// Opus GPU compute simulation — integrates 4,096 spiral galaxy stars with
// Keplerian differential shear, pointer gravitational attraction/slingshot
// deflection, damped orbital restoration, and tidal excitation energy.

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
    extra: vec4f, // x = dt, y = reset_flag, z = off_w, w = off_h
    sky: vec4f,
};

struct StarState {
    pos_off: vec2f, // dynamic tidal displacement in logical points
    vel: vec2f,     // dynamic tidal velocity (pts/s)
    energy: f32,    // gravitational excitation 0..1
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var<storage, read_write> stars: array<StarState>;

const PI: f32 = 3.14159265;

fn hash(key: u32) -> f32 {
    var x = key;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) gid: vec3u) {
    let id = gid.x;
    let total = arrayLength(&stars);
    if id >= total {
        return;
    }

    let seed = 11u * id + 37u;
    let base_c = u.size * vec2f(0.76, 0.34);
    let c = mix(base_c, u.pointer, 0.025 * u.pointer_active);
    let rad = min(u.size.x, u.size.y) * 0.62;
    let lean = (u.pointer.x / max(u.size.x, 1.0) - 0.5) * 0.08 * u.pointer_active;
    let tilt = -0.36 + lean;
    let ct = cos(tilt);
    let st = sin(tilt);

    // Home Keplerian spiral position matching opus.wgsl
    let is_bg = hash(seed + 9u) < 0.14;
    var home: vec2f;
    if is_bg {
        home = vec2f(hash(seed + 5u) * u.size.x, hash(seed + 6u) * u.size.y);
    } else {
        let r_norm = 0.075 + 0.98 * pow(max(hash(seed), 0.0001), 0.72);
        let arm = f32(id & 1u);
        let g_rand = (hash(seed + 1u) + hash(seed + 13u) - 1.0);
        let spread = g_rand * (0.28 + 0.52 * r_norm);
        let theta = PI * arm + 2.65 * log(0.055 + r_norm) + spread + u.time * 0.012;
        let ex = cos(theta) * r_norm * rad;
        let ey = sin(theta) * r_norm * rad * 0.44;
        home = c + vec2f(ex * ct - ey * st, ex * st + ey * ct);
    }

    var st_p = stars[id];
    let dt = select(u.extra.x, 1.0 / 60.0, u.extra.x <= 0.0001);

    // On single-frame snapshot / fresh scene, compute instantaneous tidal equilibrium
    // around the pointer so headless captures also show crisp gravitational deflection.
    if u.extra.y > 0.5 || u.extra.x <= 0.0001 {
        st_p.pos_off = vec2f(0.0);
        st_p.vel = vec2f(0.0);
        st_p.energy = 0.0;
        if u.pointer_active > 0.01 {
            let dp = u.pointer - home;
            let dist = length(dp);
            if dist < 210.0 && dist > 2.0 {
                let fall = smoothstep(210.0, 22.0, dist) * u.pointer_active;
                let dir = dp / dist;
                let tang = vec2f(-dir.y, dir.x);
                // Gravitational lensing arc + swirl displacement around pointer well
                st_p.pos_off = (tang * 18.0 - dir * 10.0) * fall;
                st_p.vel = tang * (65.0 * fall);
                st_p.energy = clamp(fall * 0.95, 0.0, 1.0);
            }
        }
        stars[id] = st_p;
        return;
    }

    // Continuous interactive symplectic Euler integration
    let cur_pos = home + st_p.pos_off;
    var acc = -st_p.pos_off * 2.6 - st_p.vel * 2.4;
    var target_e = 0.0;

    if u.pointer_active > 0.01 {
        let dp = u.pointer - cur_pos;
        let dist2 = dot(dp, dp) + 900.0;
        let dist = sqrt(dist2);
        if dist < 230.0 {
            let fall = smoothstep(230.0, 24.0, dist) * u.pointer_active;
            let dir = dp / dist;
            let tang = vec2f(-dir.y, dir.x);
            // Tangential orbital slingshot + gentle radial pull (never collapses to a point)
            let grav_str = 140000.0 / dist2 * fall;
            acc += (dir * 0.45 + tang * 0.85) * grav_str + u.pointer_vel * (0.28 * fall);
            target_e = clamp(fall * 1.1, 0.0, 1.0);
        }
    }

    st_p.vel = clamp(st_p.vel + acc * dt, vec2f(-260.0), vec2f(260.0));
    st_p.pos_off = clamp(st_p.pos_off + st_p.vel * dt, vec2f(-72.0), vec2f(72.0));
    st_p.energy = mix(st_p.energy, target_e, clamp(dt * 4.5, 0.0, 1.0));

    stars[id] = st_p;
}
