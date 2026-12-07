// Hydrogen (H, Z=1) — star-forming H II emission nebula glowing in Balmer lines:
// H-alpha crimson-rose (656 nm), H-beta luminous turquoise-cyan (486 nm), and
// H-gamma violet-indigo (434 nm). Soft multi-octave volumetric emission clouds
// and dark molecular-dust pillars with directional backlit UV ionization rims
// around an upper-right O-star nursery, leaving the reading column calm.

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

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) pt: vec2f,
};

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let tri = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = tri[vi];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return VsOut(vec4f(pos, 0.0, 1.0), uv * u.size);
}

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c < vec3f(0.04045));
}

fn hash21(p: vec2f) -> f32 {
    let q = fract(p * vec2f(127.1, 311.7));
    let r = q + dot(q, q + 34.5);
    return fract(r.x * r.y);
}

fn sample_n(p: vec2f, lod: f32) -> vec4f {
    return textureSampleLevel(noise_tex, smp_repeat, p, lod);
}

// Smooth volumetric 3-octave nebula density (no harsh contour rings)
fn nebula_fbm(p: vec2f, t: f32) -> f32 {
    let a = sample_n(p * 0.45 + vec2f(t * 0.002, -t * 0.0015), 2.2).r;
    let b = sample_n(p * 0.95 + vec2f(-t * 0.002, t * 0.002) + vec2f(a * 0.08, -a * 0.06), 1.4).r;
    let c = sample_n(p * 2.05 + vec2f(b * 0.05, a * 0.05), 0.7).r;
    return a * 0.52 + b * 0.33 + c * 0.15;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let min_dim = min(w, h);

    // O-star nursery cavity in the upper right, sweeping gently down the right margin
    let cav_c = vec2f(w * 0.82, h * 0.28);
    let rel = (in.pt - cav_c) / max(min_dim * 0.58, 1.0);
    let r_cav = length(rel * vec2f(0.88, 1.02));
    let to_cav = normalize(cav_c - in.pt + vec2f(1e-4));

    let q = (in.pt - cav_c) / max(min_dim * 0.75, 1.0);
    let fbm_main = nebula_fbm(q, t);
    let fbm_sec  = nebula_fbm(q * 1.25 + vec2f(3.7, 1.9), t * 0.8);

    // Tight, graceful spatial envelope so the left & reading column stay calm cosmic dark
    let main_env = exp(-r_cav * r_cav * 1.32);
    let rim_env  = exp(-pow((r_cav - 0.60) / 0.36, 2.0));
    let tail_env = exp(-length((in.pt - vec2f(w * 0.68, h * 0.84)) / vec2f(w * 0.30, h * 0.24))) * 0.34;
    let total_env = clamp(main_env + tail_env, 0.0, 1.15);

    // Volumetric glowing gas cloud + inner H-beta cyan heart
    let cloud = smoothstep(0.26, 0.84, fbm_main) * (0.44 * main_env + 0.56 * rim_env + 0.45 * tail_env);
    let inner_cyan = exp(-r_cav * r_cav * 3.3) * (0.42 + 0.62 * fbm_sec);

    // Organic dark molecular-dust pillars with real directional backlit UV ionization rims
    let dust_here = smoothstep(0.50, 0.78, nebula_fbm(q * 1.35 + vec2f(1.3, 4.2), t * 0.5));
    let dust_toward = smoothstep(
        0.50,
        0.78,
        nebula_fbm(q * 1.35 + vec2f(1.3, 4.2) + to_cav * 0.055, t * 0.5),
    );
    let dust_absorb = dust_here * smoothstep(0.18, 0.72, r_cav) * total_env * 0.68;
    // Where dark dust drops off facing the O-star cavity, UV light ignites a soft glowing rim
    let backlit_rim = max(dust_here - dust_toward, 0.0) * rim_env * 3.2;

    let pulse = 0.93 + 0.07 * sin(t * 0.35 + fbm_sec * 3.0);

    // Pointer hot O-type star UV ionization field
    var ptr_ion = 0.0;
    var ptr_star = 0.0;
    if u.pointer_active > 0.01 {
        let dp = in.pt - u.pointer;
        let pd = length(dp);
        if pd < 230.0 {
            let fade = smoothstep(230.0, 16.0, pd) * u.pointer_active;
            ptr_ion = exp(-pd / 88.0) * fade * (0.55 + 0.65 * fbm_main);
            let sx = exp(-abs(dp.y) * 0.85) * exp(-abs(dp.x) / 22.0);
            let sy = exp(-abs(dp.x) * 0.85) * exp(-abs(dp.y) / 22.0);
            ptr_star = (exp(-(pd * pd) / 12.0) * 1.2 + (sx + sy) * 0.45) * u.pointer_active;
        }
    }

    // Authentic Balmer emission lines
    let h_alpha = srgb_to_linear(vec3f(0.94, 0.20, 0.42)); // 656 nm crimson-rose
    let h_coral = srgb_to_linear(vec3f(1.00, 0.56, 0.64)); // warm ionized edge
    let h_beta  = srgb_to_linear(vec3f(0.16, 0.84, 0.96)); // 486 nm turquoise-cyan
    let h_gamma = srgb_to_linear(vec3f(0.32, 0.22, 0.84)); // 434 nm emission violet
    let o_star  = srgb_to_linear(vec3f(0.84, 0.94, 1.00));

    var col = canvas_lin;
    if dark {
        let veil_c = mix(h_gamma, h_alpha, smoothstep(0.28, 0.76, fbm_sec));
        var neb = veil_c * cloud * 0.34;
        neb += h_beta * inner_cyan * 0.36 * pulse;
        neb *= (1.0 - dust_absorb);
        neb += mix(h_coral, h_beta, smoothstep(0.75, 0.20, r_cav) * 0.6) * backlit_rim * pulse * 0.58;
        neb += mix(h_beta, h_alpha, 0.35) * ptr_ion * 0.42 + o_star * ptr_star * 1.05;
        col += neb;
    } else {
        // Airy watercolor rose & turquoise emission washes on pure white
        let l_veil = mix(srgb_to_linear(vec3f(0.46, 0.34, 0.80)), srgb_to_linear(vec3f(0.86, 0.28, 0.46)), smoothstep(0.28, 0.76, fbm_sec));
        let l_cyan = srgb_to_linear(vec3f(0.10, 0.64, 0.78));
        col = mix(col, l_veil, clamp(cloud * 0.30 * (1.0 - dust_absorb * 0.4), 0.0, 0.32));
        col = mix(col, l_cyan, clamp(inner_cyan * 0.28, 0.0, 0.26));
        col = mix(col, srgb_to_linear(vec3f(0.86, 0.32, 0.48)), clamp(backlit_rim * 0.30, 0.0, 0.28));
        col = mix(col, l_cyan, clamp(ptr_ion * 0.22, 0.0, 0.25));
        col = mix(col, srgb_to_linear(vec3f(0.16, 0.42, 0.80)), clamp(ptr_star * 0.48, 0.0, 0.68));
    }

    // Crisp pinpoint stars (strictly inside cell bounds so never clipped)
    let cell = floor(in.pt / 32.0);
    let rnd = hash21(cell);
    let prob = select(0.92, 0.80, r_cav < 0.72);
    if rnd > prob {
        let sp = (cell + vec2f(0.2 + 0.6 * hash21(cell + 19.3), 0.2 + 0.6 * hash21(cell + 47.1))) * 32.0;
        let sd = length(in.pt - sp);
        let tw = 0.60 + 0.40 * sin(t * (1.1 + rnd * 1.6) + rnd * 29.0);
        let star_v = exp(-sd * sd * 1.5) * tw;
        if dark {
            col += mix(o_star, h_coral, hash21(cell + 9.2) * 0.22) * star_v * 0.72;
        } else {
            col = mix(col, srgb_to_linear(vec3f(0.14, 0.38, 0.74)), clamp(star_v * 0.55, 0.0, 0.65));
        }
    }

    // Five unclipped newborn O-type hero stars with delicate optical 4-point diffraction spikes
    let h_pos = array<vec2f, 5>(
        vec2f(0.84, 0.24), vec2f(0.77, 0.34), vec2f(0.91, 0.38),
        vec2f(0.69, 0.20), vec2f(0.87, 0.54),
    );
    let h_span = array<f32, 5>(17.0, 14.0, 13.0, 11.0, 12.0);
    for (var hs = 0; hs < 5; hs++) {
        let dp = in.pt - vec2f(h_pos[hs].x * w, h_pos[hs].y * h);
        let sd = length(dp);
        if sd < 52.0 {
            let tw = 0.76 + 0.24 * sin(t * (0.9 + f32(hs) * 0.35) + f32(hs) * 2.1);
            let core = exp(-sd * sd / 6.2) * 0.96 + exp(-sd / 11.0) * 0.16;
            let sx = exp(-abs(dp.y) * 1.25) * exp(-abs(dp.x) / h_span[hs]);
            let sy = exp(-abs(dp.x) * 1.25) * exp(-abs(dp.y) / h_span[hs]);
            let sv = (core + (sx + sy) * 0.36) * tw;
            if dark {
                col += o_star * sv;
            } else {
                col = mix(col, srgb_to_linear(vec3f(0.16, 0.42, 0.78)), clamp(sv * 0.38, 0.0, 0.55));
            }
        }
    }

    return vec4f(col, 1.0);
}
