// Haiku GPU compute 2D shallow-water wave-equation pond simulation (256x64 Rgba16Float).
// Ping-pongs between two storage textures:
//   r = current wave height h(t)
//   g = previous wave height h(t - dt)
//   b = surface slope dh/dx (for normal-mapped reflection refraction)
//   a = surface slope dh/dy (for specular moonlight/daylight wave crests)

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

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var pond_in: texture_2d<f32>;
@group(1) @binding(1) var pond_out: texture_storage_2d<rgba16float, write>;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318530;

fn seed_ring(uv: vec2f, center: vec2f, age: f32, aspect: f32) -> f32 {
    if age < 0.0 || age > 6.5 {
        return 0.0;
    }
    let d_vec = vec2f((uv.x - center.x) * aspect, uv.y - center.y);
    let d = length(d_vec);
    let r = age * 0.42;
    let env = exp(-pow((d - r) / 0.14, 2.0)) * exp(-age * 0.42);
    return sin((d - r) * 34.0) * env;
}

@compute @workgroup_size(8, 8)
fn cs_pond(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(pond_out);
    if gid.x >= dims.x || gid.y >= dims.y {
        return;
    }

    let ix = i32(gid.x);
    let iy = i32(gid.y);
    let mx = i32(dims.x) - 1;
    let my = i32(dims.y) - 1;

    let uv = (vec2f(f32(gid.x), f32(gid.y)) + 0.5) / vec2f(f32(dims.x), f32(dims.y));
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let water_y = h * 0.83;
    let pond_h = max(h - water_y, 1.0);
    // Perspective foreshortening: pond ripples appear ~4.4x wider than tall
    let aspect = (w / pond_h) / 4.4;

    let reset = u.extra.y > 0.5 || u.extra.x <= 0.0001;
    if reset {
        // Seed crisp physical interference waves from the two frog plops + pointer touch
        let a1 = fract(u.time / 8.5) * 8.5;
        let a2 = fract((u.time + 4.3) / 11.4) * 11.4;
        var h0 = seed_ring(uv, vec2f(0.76, 0.38), a1, aspect) * 0.45
            + seed_ring(uv, vec2f(0.32, 0.56), a2, aspect) * 0.32;
        var h_dx = (seed_ring(uv + vec2f(0.004, 0.0), vec2f(0.76, 0.38), a1, aspect)
            - seed_ring(uv - vec2f(0.004, 0.0), vec2f(0.76, 0.38), a1, aspect)) * 1.4;
        var h_dy = (seed_ring(uv + vec2f(0.0, 0.016), vec2f(0.76, 0.38), a1, aspect)
            - seed_ring(uv - vec2f(0.0, 0.016), vec2f(0.76, 0.38), a1, aspect)) * 1.4;
        h_dx += (seed_ring(uv + vec2f(0.004, 0.0), vec2f(0.32, 0.56), a2, aspect)
            - seed_ring(uv - vec2f(0.004, 0.0), vec2f(0.32, 0.56), a2, aspect)) * 1.0;
        h_dy += (seed_ring(uv + vec2f(0.0, 0.016), vec2f(0.32, 0.56), a2, aspect)
            - seed_ring(uv - vec2f(0.0, 0.016), vec2f(0.32, 0.56), a2, aspect)) * 1.0;

        if u.pointer_active > 0.01 {
            let p_uv = vec2f(
                clamp(u.pointer.x / w, 0.0, 1.0),
                clamp((u.pointer.y - water_y) / pond_h, 0.0, 1.0),
            );
            let pa = 0.85 + 0.35 * sin(u.time * 1.4);
            h0 += seed_ring(uv, p_uv, pa, aspect) * 0.38 * u.pointer_active;
            h_dx += (seed_ring(uv + vec2f(0.004, 0.0), p_uv, pa, aspect)
                - seed_ring(uv - vec2f(0.004, 0.0), p_uv, pa, aspect)) * 1.1 * u.pointer_active;
            h_dy += (seed_ring(uv + vec2f(0.0, 0.016), p_uv, pa, aspect)
                - seed_ring(uv - vec2f(0.0, 0.016), p_uv, pa, aspect)) * 1.1 * u.pointer_active;
        }
        textureStore(pond_out, vec2i(ix, iy), vec4f(h0, h0 * 0.96, h_dx, h_dy));
        return;
    }

    // 5-point stencil 2D shallow-water wave equation
    let c = textureLoad(pond_in, vec2i(ix, iy), 0);
    let l = textureLoad(pond_in, vec2i(max(ix - 1, 0), iy), 0).r;
    let r = textureLoad(pond_in, vec2i(min(ix + 1, mx), iy), 0).r;
    let d = textureLoad(pond_in, vec2i(ix, max(iy - 1, 0)), 0).r;
    let up = textureLoad(pond_in, vec2i(ix, min(iy + 1, my)), 0).r;

    let h_c = c.r;
    let h_prev = c.g;
    let lap = (l + r + d + up) - 4.0 * h_c;

    // Absorbing boundary sponge along pond borders so waves never hard-reflect noisily
    let edge_x = min(uv.x, 1.0 - uv.x);
    let edge_y = min(uv.y, 1.0 - uv.y);
    let sponge = smoothstep(0.0, 0.05, edge_x) * smoothstep(0.0, 0.08, edge_y);
    let damp = mix(0.92, 0.986, sponge);

    var h_next = clamp((2.0 * h_c - h_prev + 0.22 * lap) * damp, -1.6, 1.6);

    // Excite periodic frog plop impulses
    let f1 = fract(u.time / 8.5) * 8.5;
    if f1 < 0.12 {
        let dist1 = length(vec2f((uv.x - 0.76) * aspect, uv.y - 0.38));
        h_next += exp(-(dist1 * dist1) / 0.006) * 0.55 * sin(f1 * PI / 0.12);
    }
    let f2 = fract((u.time + 4.3) / 11.4) * 11.4;
    if f2 < 0.12 {
        let dist2 = length(vec2f((uv.x - 0.32) * aspect, uv.y - 0.56));
        h_next += exp(-(dist2 * dist2) / 0.005) * 0.42 * sin(f2 * PI / 0.12);
    }

    // Live pointer water touch ripples (fades smoothly to 0 when cursor stops)
    if u.pointer_active > 0.01 && u.pointer.y > water_y - 24.0 {
        let p_uv = vec2f(
            clamp(u.pointer.x / w, 0.0, 1.0),
            clamp((u.pointer.y - water_y) / pond_h, 0.0, 1.0),
        );
        let dp = length(vec2f((uv.x - p_uv.x) * aspect, uv.y - p_uv.y));
        let speed_boost = clamp(length(u.pointer_vel) * 0.002 + 0.25, 0.25, 0.9);
        h_next += exp(-(dp * dp) / 0.0045) * 0.28 * speed_boost * sin(u.time * 9.0) * u.pointer_active;
    }

    let dh_dx = (r - l) * 1.5;
    let dh_dy = (up - d) * 1.5;
    textureStore(pond_out, vec2i(ix, iy), vec4f(h_next, h_c, dh_dx, dh_dy));
}
