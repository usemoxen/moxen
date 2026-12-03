// Argon (Ar, Z=18) — serene noble-gas blue-violet plasma globe (415-420 nm).
// A crystal glass containment sphere in the upper-right houses a pulsing central
// Tesla electrode radiating sinuous violet, periwinkle, and orchid plasma
// tendrils that flower into lilac corona kisses against the inner glass wall.
// The pointer acts as an electrostatic touch bending tendrils and igniting a
// bright lavender contact bloom.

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

// Evaluate a single sinuous plasma tendril from the central electrode (r = r_core)
// to the inner glass wall (r = r_wall) at base direction `dir`.
// Returns vec3f(core_filament, violet_halo, corona_kiss)
fn eval_tendril(
    rel: vec2f,
    dir: vec2f,
    r_core: f32,
    r_wall: f32,
    seed: f32,
    t: f32,
    energy: f32,
    amp_scale: f32,
) -> vec3f {
    let perp = vec2f(-dir.y, dir.x);
    let along = dot(rel, dir);
    let across_raw = dot(rel, perp);

    var core = 0.0;
    var halo = 0.0;

    if along > r_core * 0.6 && along < r_wall + 14.0 {
        let s = clamp((along - r_core) / max(r_wall - r_core, 1.0), 0.0, 1.0);
        let env = sin(s * PI);
        let n = textureSampleLevel(
            noise_tex,
            smp_repeat,
            vec2f(s * 1.45 - t * 0.22 + seed * 0.37, seed * 0.19 + t * 0.03),
            0.6,
        ).rg - 0.5;
        let wave = (
            sin(s * 7.2 - t * 2.1 + seed * 4.3) * 15.0
            + sin(s * 14.5 + t * 3.4 - seed * 2.7) * 5.5
            + n.r * 28.0
        ) * env * amp_scale;

        let d = abs(across_raw - wave);
        let end_mask = smoothstep(r_core * 0.75, r_core + 6.0, along)
            * smoothstep(r_wall + 3.0, r_wall - 4.0, along);
        // Traveling plasma ionization pulse from electrode outward to glass
        let pulse = 0.72 + 0.34 * sin(s * 9.0 - t * 4.2 + seed * 5.1);

        let w_core = 1.45 + 0.75 * (1.0 - s);
        core += exp(-(d * d) / (w_core * w_core)) * end_mask * pulse * energy;
        halo += (exp(-d / 10.5) * 0.40 + exp(-d / 28.0) * 0.12) * end_mask * pulse * energy;

        // Subtle secondary side branch emerging past halfway on selected tendrils
        if fract(seed * 3.17) > 0.42 && s > 0.42 {
            let bs = (s - 0.42) / 0.58;
            let side = select(-1.0, 1.0, fract(seed * 7.31) > 0.5);
            let b_off = wave + side * (bs * 34.0 + sin(bs * 9.0 - t * 3.0 + seed) * 5.0);
            let bd = abs(across_raw - b_off);
            let b_mask = smoothstep(0.42, 0.52, s) * smoothstep(r_wall + 2.0, r_wall - 6.0, along);
            core += exp(-(bd * bd) / 1.35) * b_mask * 0.62 * energy;
            halo += exp(-bd / 8.0) * b_mask * 0.22 * energy;
        }
    }

    // Lilac-orchid corona kiss flattening along the inner glass wall where the tendril touches
    let tip_pos = dir * r_wall;
    let d_radial = abs(dot(rel - tip_pos, dir));
    let d_tang = abs(dot(rel - tip_pos, perp));
    let kiss_d = length(vec2f(d_radial * 1.9, d_tang * 0.72));
    let kiss = (exp(-(kiss_d * kiss_d) / 52.0) * 1.35 + exp(-kiss_d / 18.0) * 0.40)
        * smoothstep(56.0, 4.0, kiss_d) * energy;

    return vec3f(core, halo, kiss);
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let min_dim = min(w, h);
    let t = u.time;

    // Argon 415-420 nm noble-gas emission palette
    let violet     = srgb_to_linear(vec3f(0.52, 0.30, 1.00)); // #854DFF primary 415 nm violet
    let periwinkle = srgb_to_linear(vec3f(0.28, 0.58, 1.00)); // #4794FF cool electric blue
    let orchid     = srgb_to_linear(vec3f(0.78, 0.34, 0.98)); // #C757FA corona kiss lilac
    let hot_core   = srgb_to_linear(vec3f(0.95, 0.92, 1.00)); // incandescent white-lavender
    let glass_tint = srgb_to_linear(vec3f(0.56, 0.72, 1.00));

    let center = vec2f(w * 0.77, h * 0.40);
    let r_globe = min_dim * 0.325;
    let r_core = r_globe * 0.135;

    let rel = in.pt - center;
    let dist = length(rel);
    let rn = dist / max(r_globe, 1.0);

    var col = canvas_lin;

    // Quiet noble-gas ambient aura tightly cradling the glass globe
    let d_aura = dist / (r_globe * 1.65);
    if dark {
        let indigo_aura = srgb_to_linear(vec3f(0.08, 0.09, 0.30)) * exp(-d_aura * d_aura * 1.4) * 0.36;
        let vio_aura = violet * exp(-d_aura * d_aura * 3.0) * 0.08;
        col += indigo_aura + vio_aura;
    } else {
        let wash = srgb_to_linear(vec3f(0.93, 0.94, 0.99));
        col = mix(col, wash, exp(-d_aura * d_aura * 1.5) * 0.42);
    }

    // Distant serene ambient noble-gas micro-sparks in the dark room (very restrained)
    let cell = floor(in.pt / 56.0);
    let h_cell = fract(sin(dot(cell, vec2f(127.1, 311.7))) * 43758.5453);
    if h_cell > 0.94 && rn > 1.12 {
        let sp = (cell + vec2f(
            0.25 + 0.5 * fract(h_cell * 17.3),
            0.25 + 0.5 * fract(h_cell * 43.1),
        )) * 56.0;
        let sd = length(in.pt - sp);
        let tw = 0.45 + 0.55 * sin(t * 1.1 + h_cell * 40.0);
        let dot_v = exp(-sd * sd * 0.65) * tw * smoothstep(1.12, 1.38, rn);
        if dark {
            col += mix(periwinkle, violet, fract(h_cell * 9.7)) * dot_v * 0.35;
        } else {
            col = mix(col, violet * 0.72, clamp(dot_v * 0.25, 0.0, 0.30));
        }
    }

    // Pointer direction & touch strength
    let ptr_active = u.pointer_active > 0.5;
    let ptr_rel = u.pointer - center;
    let ptr_dist = max(length(ptr_rel), 1.0);
    let ptr_dir = ptr_rel / ptr_dist;
    let ptr_ang = atan2(ptr_dir.y, ptr_dir.x);
    let ptr_influence = select(0.0, smoothstep(r_globe * 2.8, r_globe * 0.8, ptr_dist), ptr_active);

    // Evaluate globe interior + plasma tendrils + glass shell when near sphere
    if rn < 1.48 {
        let inside = smoothstep(1.004, 0.988, rn);
        let z_sphere = sqrt(max(1.0 - min(rn * rn, 1.0), 0.0));
        let fresnel = pow(max(1.0 - z_sphere, 0.0), 3.4);

        // Subtle interior gas glow and smooth glass chamber shading
        let gas_n = textureSampleLevel(
            noise_tex,
            smp_repeat,
            rel / (r_globe * 1.9) + vec2f(t * 0.014, -t * 0.011),
            1.2,
        ).rg;
        let inner_gas = (0.35 + 0.65 * gas_n.r) * exp(-rn * rn * 1.35) * inside;

        var plasma = vec3f(0.0);
        var rim_kiss_boost = 0.0;
        if rn < 1.04 {
            // 10 sinuous plasma tendrils drifting organically around the glass sphere
            let count = select(10, 7, u.quality < 0.5);
            for (var i = 0; i < count; i++) {
                let fi = f32(i);
                let base_ang = fi * (TAU / f32(count)) + sin(t * 0.24 + fi * 1.7) * 0.24 + t * 0.065;
                // Gently bend nearby tendrils toward the electrostatic pointer touch
                var ang = base_ang;
                if ptr_influence > 0.01 {
                    let d_ang = atan2(sin(ptr_ang - ang), cos(ptr_ang - ang));
                    let pull = exp(-(d_ang * d_ang) / 0.85) * 0.52 * ptr_influence;
                    ang += d_ang * pull;
                }
                let dir = vec2f(cos(ang), sin(ang));
                // 3D depth variation so some tendrils sit slightly closer/brighter
                let depth_e = 0.66 + 0.34 * sin(t * 0.42 + fi * 2.3);
                let tv = eval_tendril(rel, dir, r_core, r_globe * 0.985, fi + 1.3, t, depth_e, 1.0);
                let tint = mix(periwinkle, violet, 0.35 + 0.55 * fract(fi * 0.618));
                plasma += tint * (tv.x * 1.35 + tv.y * 0.68)
                    + hot_core * pow(max(tv.x, 0.0), 2.2) * 0.92
                    + mix(orchid, violet, 0.28) * tv.z * 1.08;
                rim_kiss_boost += tv.z;
            }

            // Dedicated intense master plasma arc locked to pointer electrostatic touch
            if ptr_influence > 0.01 {
                let touch_r = min(ptr_dist, r_globe * 0.99);
                let tv_p = eval_tendril(rel, ptr_dir, r_core, touch_r, 17.7, t * 1.35, 1.45 * ptr_influence, 0.72);
                plasma += mix(orchid, periwinkle, 0.35) * (tv_p.x * 1.6 + tv_p.y * 0.85)
                    + hot_core * pow(max(tv_p.x, 0.0), 2.0) * 1.35
                    + orchid * tv_p.z * 1.55;
                // Broad lavender capacitive palm glow hugging the outer glass wall at touch point
                let wall_pt = ptr_dir * r_globe * 0.99;
                let dw = length(rel - wall_pt);
                let palm = (exp(-(dw * dw) / 260.0) * 0.95 + exp(-dw / 34.0) * 0.38) * ptr_influence;
                plasma += mix(orchid, hot_core, 0.35) * palm;
                rim_kiss_boost += palm * 1.4;
            }
        }

        // Central Tesla electrode sphere + glowing ionization sheath
        let d_el = dist / max(r_core, 1.0);
        let el_pulse = 0.86 + 0.14 * sin(t * 2.4);
        let sheath = (exp(-pow(max(d_el - 1.0, 0.0) * 4.5, 2.0)) * 1.55
            + exp(-max(d_el - 1.0, 0.0) * 2.1) * 0.48) * el_pulse;
        let el_mask = smoothstep(1.04, 0.92, d_el);
        // Metallic electrode shading (top-left catchlight)
        let el_n = vec3f(rel / max(r_core, 1.0), sqrt(max(1.0 - min(d_el * d_el, 1.0), 0.0)));
        let el_spec = pow(max(dot(el_n, normalize(vec3f(-0.48, -0.58, 0.66))), 0.0), 22.0);
        let el_col = mix(
            srgb_to_linear(vec3f(0.05, 0.04, 0.12)),
            mix(violet, hot_core, 0.58),
            el_spec * 0.85 + pow(max(1.0 - el_n.z, 0.0), 2.4) * 0.60,
        );

        // Sleek curved blown-glass specular crescent hugging the upper-left curvature
        let ang_g = atan2(rel.y, rel.x);
        let d_ang_cres = atan2(sin(ang_g - (-2.38)), cos(ang_g - (-2.38)));
        let cres_r = exp(-pow((rn - 0.865) * 22.0, 2.0));
        let cres_a = exp(-pow(d_ang_cres * 2.6, 2.0));
        let spec_crescent = cres_r * cres_a * inside;
        // Subtle opposite lower-right internal bounce glint
        let d_ang_b = atan2(sin(ang_g - 0.78), cos(ang_g - 0.78));
        let bounce_glint = exp(-pow((rn - 0.91) * 26.0, 2.0)) * exp(-pow(d_ang_b * 3.2, 2.0)) * inside * 0.32;

        // Whisper-soft thin lab glass rim brightest where studio light & corona kisses hit it
        let rim_ring = exp(-pow((rn - 0.994) * 95.0, 2.0));
        let rim_lit = 0.45 + 0.55 * max(dot(normalize(rel + vec2f(1e-4)), normalize(vec2f(-0.6, -0.65))), 0.0)
            + min(rim_kiss_boost * 0.65, 1.2);
        let outer_halo = exp(-max(rn - 1.0, 0.0) * 11.0) * smoothstep(0.96, 1.0, rn) * smoothstep(1.45, 1.03, rn);

        if dark {
            // Subtle dark glass chamber tint
            col = mix(col, srgb_to_linear(vec3f(0.03, 0.03, 0.09)), inside * 0.48);
            col += mix(violet, periwinkle, 0.45) * inner_gas * 0.22;
            col += plasma * inside;
            // Electrode sits cleanly at center
            col = mix(col, el_col, el_mask);
            col += (mix(orchid, violet, 0.4) * sheath + hot_core * exp(-pow((d_el - 1.0) * 7.0, 2.0)) * 0.95);
            // Crystal glass shell Fresnel, sleek specular crescent & seamless outer rim glow
            col += glass_tint * (fresnel * 0.24 * inside + rim_ring * 0.28 * rim_lit + (spec_crescent * 0.42 + bounce_glint * 0.30));
            col += mix(violet, periwinkle, 0.5) * outer_halo * 0.14;
        } else {
            // Light theme: luminous blown-glass crystal orb with vivid royal violet & sapphire ink tendrils
            let orb_fill = srgb_to_linear(vec3f(0.945, 0.955, 0.995));
            col = mix(col, orb_fill, inside * 0.70);
            col = mix(col, srgb_to_linear(vec3f(0.84, 0.87, 0.98)), inner_gas * 0.32);

            let p_e = max(max(plasma.r, plasma.g), plasma.b);
            let p_a = clamp(1.0 - exp(-p_e * 1.18), 0.0, 0.95) * inside;
            let p_ink = mix(plasma / max(p_e, 1e-4), violet, 0.22) * 0.78;
            col = mix(col, p_ink, p_a);

            let l_el = mix(
                srgb_to_linear(vec3f(0.14, 0.12, 0.32)),
                srgb_to_linear(vec3f(0.76, 0.72, 0.98)),
                el_spec * 0.88 + pow(max(1.0 - el_n.z, 0.0), 2.5) * 0.35,
            );
            col = mix(col, l_el, el_mask);
            col = mix(col, orchid * 0.82, clamp(sheath * 0.40, 0.0, 0.65));

            // Crisp translucent glass Fresnel rim + white specular crescent
            col = mix(col, srgb_to_linear(vec3f(0.32, 0.42, 0.78)), clamp((fresnel * 0.28 * inside + rim_ring * 0.44 * rim_lit), 0.0, 0.62));
            col = mix(col, vec3f(1.0), clamp((spec_crescent * 0.90 + bounce_glint * 0.50), 0.0, 0.90));
        }
    }

    return vec4f(col, 1.0);
}
