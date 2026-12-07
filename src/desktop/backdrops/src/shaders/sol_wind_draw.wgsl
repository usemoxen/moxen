// Sol GPU solar-wind streak renderer — reads live compute WindParticle buffer
// and draws velocity-aligned HDR plasma streaks (gold/amber -> electric cyan on bow shock).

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

struct WindParticle {
    pos: vec2f,
    vel: vec2f,
    life: f32,
    max_life: f32,
    shock_heat: f32,
    seed: f32,
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var<storage, read> wind: array<WindParticle>;

const QUAD = array<vec2f, 6>(
    vec2f(-1.0, -1.0), vec2f(-1.0, 1.0), vec2f(1.0, -1.0),
    vec2f(1.0, -1.0),  vec2f(-1.0, 1.0), vec2f(1.0, 1.0),
);

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c < vec3f(0.04045));
}

struct WindOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) color: vec4f,
};

@vertex fn vs_wind(@builtin(vertex_index) vi: u32, @builtin(instance_index) id: u32) -> WindOut {
    let p = wind[id];
    let q = QUAD[vi];
    let dark = u.dark > 0.5;

    let speed = max(length(p.vel), 1.0);
    let dir = p.vel / speed;
    let perp = vec2f(-dir.y, dir.x);

    let life_u = clamp(p.life / max(p.max_life, 0.1), 0.0, 1.0);
    let env = smoothstep(0.0, 0.10, life_u) * smoothstep(1.0, 0.45, life_u);

    // Keep solar wind whisper-delicate and hugging the coronal limb rather than filling the sky
    let sun_c = vec2f(u.size.x * 0.94, u.size.y * 1.24);
    let rad = min(u.size.x, u.size.y) * 0.62;
    let dist_s = length(p.pos - sun_c) / max(rad, 1.0);
    let near_corona = exp(-max(dist_s - 1.0, 0.0) * 2.6);
    let calm_x = smoothstep(u.size.x * 0.34, u.size.x * 0.72, p.pos.x);
    let calm = max(calm_x * near_corona, p.shock_heat);

    let len = (3.5 + min(speed * 0.022, 7.5)) * (0.75 + 0.55 * p.shock_heat);
    let thick = 0.85 + 0.45 * p.shock_heat;

    let world = p.pos + dir * (q.x * len) + perp * (q.y * thick);
    let ndc = vec2f(world.x / u.size.x * 2.0 - 1.0, 1.0 - world.y / u.size.y * 2.0);

    let gold = srgb_to_linear(vec3f(0.96, 0.58, 0.20));
    let amber = srgb_to_linear(vec3f(0.84, 0.32, 0.08));
    let cyan = srgb_to_linear(vec3f(0.32, 0.94, 0.78));

    let base_c = mix(gold, amber, life_u * 0.75);
    var rgb = mix(base_c, cyan * 1.25, clamp(p.shock_heat * 1.35, 0.0, 1.0));
    let alpha = env * calm * select(0.14, 0.24, dark) * (1.0 + p.shock_heat * 1.6);
    if !dark {
        rgb = mix(
            srgb_to_linear(vec3f(0.84, 0.42, 0.08)),
            srgb_to_linear(vec3f(0.06, 0.56, 0.54)),
            p.shock_heat,
        );
    }

    return WindOut(vec4f(ndc, 0.0, 1.0), q, vec4f(rgb, clamp(alpha, 0.0, 0.95)));
}

@fragment fn fs_wind(in: WindOut) -> @location(0) vec4f {
    let along = abs(in.local.x);
    let across = abs(in.local.y);
    let shape = exp(-across * across * 5.2) * smoothstep(1.0, 0.15, along);
    let a = shape * in.color.a;
    if a < 0.002 {
        discard;
    }
    return vec4f(in.color.rgb * a, a);
}
