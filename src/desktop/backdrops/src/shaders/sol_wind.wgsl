// Sol GPU compute solar-wind particle simulation — 1,600 charged plasma
// particles streaming outward along Parker-spiral coronal streamlines from the
// solar limb and deflecting around the pointer planet's magnetosphere bow shock.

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
    extra: vec4f, // x = dt, y = reset_flag
    sky: vec4f,
};

struct WindParticle {
    pos: vec2f,
    vel: vec2f,
    life: f32,
    max_life: f32,
    shock_heat: f32, // 0 = solar gold/amber, 1 = bow-shock ionized cyan-mint
    seed: f32,
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var<storage, read_write> wind: array<WindParticle>;

const PI: f32 = 3.14159265;

fn hash(key: u32) -> f32 {
    var x = key;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

fn spawn_particle(id: u32, sun_c: vec2f, rad: f32, age_frac: f32, erupt: f32) -> WindParticle {
    let s0 = hash(id * 17u + 3u);
    let s1 = hash(id * 17u + 11u);
    let s2 = hash(id * 17u + 29u);
    let ang = PI * (0.92 + s0 * 0.64);
    let dir = vec2f(cos(ang), sin(ang));
    let speed = (125.0 + s1 * 185.0) * (1.0 + erupt * 0.45);
    let max_life = 2.4 + s2 * 3.4;
    let life = age_frac * max_life;
    let tang = vec2f(-dir.y, dir.x);
    let travel = speed * life;
    let start = sun_c + dir * (rad * (1.01 + s2 * 0.05));
    let pos = start + dir * travel + tang * (travel * travel * 0.00018);
    let vel = dir * speed + tang * (speed * travel * 0.00036);
    return WindParticle(pos, vel, life, max_life, 0.0, s0);
}

@compute @workgroup_size(64)
fn cs_wind(@builtin(global_invocation_id) gid: vec3u) {
    let id = gid.x;
    let total = arrayLength(&wind);
    if id >= total {
        return;
    }

    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let rad = min(w, h) * 0.62;
    let sun_c = vec2f(w * 0.94, h * 1.24);
    let erupt = select(0.0, 1.0, u.variant > 8.5 && u.variant < 9.5);
    let dt = select(u.extra.x, 1.0 / 60.0, u.extra.x <= 0.0001);

    var p = wind[id];
    let reset = u.extra.y > 0.5 || u.extra.x <= 0.0001 || p.max_life <= 0.1;
    if reset {
        let phase = fract(hash(id * 31u + 7u) + u.time * (0.18 + hash(id * 13u + 5u) * 0.16));
        p = spawn_particle(id, sun_c, rad, phase, erupt);
        if u.pointer_active > 0.01 {
            let dp = p.pos - u.pointer;
            let d = length(dp);
            let bow_r = 46.0;
            if d < bow_r && d > 0.5 {
                let n = dp / d;
                let str = smoothstep(bow_r, 16.0, d) * u.pointer_active;
                p.pos += n * (bow_r - d) * 0.85 * u.pointer_active;
                let tang = vec2f(-n.y, n.x);
                let sgn = select(-1.0, 1.0, dot(p.vel, tang) >= 0.0);
                p.vel = normalize(p.vel + (tang * sgn * 240.0 + n * 160.0) * u.pointer_active) * length(p.vel) * (1.0 + 0.25 * u.pointer_active);
                p.shock_heat = str;
            }
        }
        wind[id] = p;
        return;
    }

    p.life += dt;
    if p.life >= p.max_life
        || p.pos.x < -80.0
        || p.pos.y < -80.0
        || p.pos.x > w + 80.0
        || p.pos.y > h + 80.0
    {
        p = spawn_particle(id, sun_c, rad, 0.0, erupt);
        wind[id] = p;
        return;
    }

    let rel_s = p.pos - sun_c;
    let dist_s = max(length(rel_s), 1.0);
    let radial = rel_s / dist_s;
    let spiral_t = vec2f(-radial.y, radial.x);
    p.vel += (radial * 42.0 + spiral_t * 14.0) * dt;

    var heat_target = 0.0;
    if u.pointer_active > 0.01 {
        let dp = p.pos - u.pointer;
        let d = length(dp);
        let bow_r = 52.0;
        if d < bow_r && d > 1.0 {
            let n = dp / d;
            let str = smoothstep(bow_r, 16.0, d) * u.pointer_active;
            let tang = vec2f(-n.y, n.x);
            let sgn = select(-1.0, 1.0, dot(p.vel, tang) >= 0.0);
            p.vel += (n * 1100.0 + tang * sgn * 820.0) * str * dt;
            heat_target = str;
        }
    }

    p.pos += p.vel * dt;
    p.shock_heat = mix(p.shock_heat, heat_target, clamp(dt * 8.0, 0.0, 1.0));
    wind[id] = p;
}
