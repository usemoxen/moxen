struct Scene {
    size: vec2f,
    seconds: f32,
    dark: f32,
    amount: f32,
    zoom: f32,
    gamma_blend: f32,
    pad: f32,
    pointer: vec2f,
    pointer_active: f32,
    pad2: f32,
};
@group(0) @binding(0) var<uniform> scene: Scene;

const QUAD = array<vec2f, 6>(
    vec2f(0, 0), vec2f(0, 1), vec2f(1, 0),
    vec2f(1, 0), vec2f(0, 1), vec2f(1, 1),
);

fn pos(point: vec2f) -> vec4f {
    return vec4f(point / scene.size * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
}

fn output(rgb: vec3f, alpha: f32) -> vec4f {
    let linear = select(pow((rgb + 0.055) / 1.055, vec3f(2.4)), rgb / 12.92, rgb < vec3f(0.04045));
    return vec4f(select(linear, rgb, scene.gamma_blend > 0.5) * alpha, alpha);
}

fn centre() -> vec2f {
    let normal = scene.size * vec2f(0.86, 0.17);
    return mix(normal, scene.pointer, 0.03 * scene.pointer_active);
}
fn radius() -> f32 { return min(scene.size.x, scene.size.y) * 0.78; }
fn camera() -> vec2f { return scene.size * vec2f(0.70, 0.40); }

fn legibility(point: vec2f) -> f32 {
    let delta = (point - scene.size * 0.5) / vec2f(1, 1.25);
    let r = length(delta) / min(scene.size.x * 0.34, 460);
    return mix(0.17, 1.0, smoothstep(0.1, 1.04, r));
}

fn bloom(p: vec2f, centre: vec2f, radius: f32) -> f32 {
    let x = clamp(1.0 - length(p - centre) / radius, 0.0, 1.0);
    return x * x;
}

fn beam(p: vec2f, dir: vec2f, span: f32) -> f32 {
    let along = abs(dot(p, dir));
    let across = abs(dot(p, vec2f(-dir.y, dir.x)));
    return (1.0 - smoothstep(0.18, 1.05, across)) * (1.0 - smoothstep(span * 0.88, span, along));
}

struct Sky {
    @builtin(position) clip: vec4f,
    @location(0) point: vec2f,
};

@vertex fn sky_vertex(@builtin(vertex_index) vertex: u32) -> Sky {
    let p = QUAD[vertex] * scene.size;
    return Sky(pos(p), p);
}

@fragment fn sky_fragment(sky: Sky) -> @location(0) vec4f {
    let point = (sky.point - camera()) / scene.zoom + camera();
    let c = centre();
    let r = radius();
    let violet = bloom(point, c + vec2f(0.12, -0.07) * r, r * 1.06);
    let blue = bloom(point, c + vec2f(-0.15, 0.15) * r, r * 0.88);
    let clay = bloom(point, c, r * 0.63);
    let core = bloom(point, c, r * 0.13);
    let spin = 0.08 + scene.seconds * 0.035;
    let one = vec2f(cos(spin), sin(spin));
    let two = vec2f(cos(spin + 0.7854), sin(spin + 0.7854));
    let p = point - c;
    let spark = max(max(beam(p, one, 29), beam(p, vec2f(-one.y, one.x), 29)),
                    max(beam(p, two, 16), beam(p, vec2f(-two.y, two.x), 16)));
    let night = vec3f(16, 17, 20) / 255.0;
    let night_scene = night + vec3f(15, 8, 24) / 255.0 * violet
        + vec3f(6, 8, 23) / 255.0 * blue + vec3f(30, 12, 21) / 255.0 * clay;
    var dark = mix(night_scene, vec3f(1, 0.83, 0.79), min(1.0, core * 1.05));
    dark = mix(dark, vec3f(1, 0.97, 0.93), spark * 0.7);
    var light = vec3f(1) - vec3f(0.15, 0.19, 0.13) * violet
        - vec3f(0.09, 0.08, 0.03) * blue - vec3f(0.12, 0.13, 0.15) * clay;
    light = mix(light, vec3f(0.67, 0.45, 0.38), core * 0.9);
    light = mix(light, vec3f(0.55, 0.27, 0.18), spark * 0.38);
    let base = select(vec3f(1), night, scene.dark > 0.5);
    let color = select(light, dark, scene.dark > 0.5);
    return output(mix(base, color, scene.amount * legibility(sky.point)), 1.0);
}

fn hash(key: u32) -> f32 {
    var x = key;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return f32((x ^ (x >> 16u)) >> 8u) / 16777216.0;
}

struct Star {
    @builtin(position) clip: vec4f,
    @location(0) tint: vec4f,
};

@vertex fn star_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> Star {
    let seed = 8u * index + 29u;
    let r = pow(hash(seed), 0.62);
    let theta = 3.141593 * f32(index & 1u) + 2.45 * log(0.05 + r)
        + (hash(seed + 1u) - 0.5) * (0.25 + 0.68 * r)
        + scene.seconds * 0.031 / (0.3 + r);
    let orbit = radius() * r * vec2f(cos(theta), sin(theta) * 0.40);
    let p = centre() + vec2f(0.91 * orbit.x + 0.415 * orbit.y, -0.415 * orbit.x + 0.91 * orbit.y);
    let at = (p - camera()) * scene.zoom + camera();
    let glint = 0.55 + 0.45 * sin(scene.seconds * 1.25 + hash(seed + 2u) * 6.283185);
    let size = (0.7 + pow(hash(seed + 3u), 3.7) * 2.5) * scene.zoom;
    let hue = hash(seed + 4u);
    var light = vec3f(0.29, 0.22, 0.62);
    var dark = vec3f(0.64, 0.55, 0.96);
    if hue < 0.45 {
        light = vec3f(0.35, 0.20, 0.15);
        dark = vec3f(0.95, 0.89, 0.81);
    } else if hue < 0.82 {
        light = vec3f(0.74, 0.34, 0.18);
        dark = vec3f(0.90, 0.55, 0.41);
    }
    let tint = select(light, dark, scene.dark > 0.5);
    let near = max(0.0, 1.0 - distance(at, scene.pointer) / 140.0) * scene.pointer_active;
    let alpha = min(1.0, (1.0 - r * 0.63) * glint + near * 0.55) * scene.amount * legibility(at);
    return Star(pos(at + (QUAD[vertex] - vec2f(0.5)) * size), vec4f(tint, alpha));
}

@fragment fn star_fragment(star: Star) -> @location(0) vec4f {
    return output(star.tint.rgb, star.tint.a);
}
