// Argon (Ar, Z=18) — serene open noble-gas blue-violet plasma discharge (415-420 nm).
// Faithful to TUI argon.ts: NO hard toy plasma glass sphere. A quiet, jewel-like ionized
// core rests in the upper-right inside a soft atmospheric containment haze; sinuous
// blue-violet & periwinkle plasma tendrils drift lazily outward into open dark space and
// flower into delicate lilac-orchid corona kisses as they fade. Moving the pointer gently
// bends nearby plasma tendrils with a soft electrostatic touch (fading to zero when idle).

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

// Evaluate one open-space sinuous plasma filament radiating from the ionized core
// and dissipating smoothly into a soft lilac corona bloom at `reach`.
// Returns vec3f(filament_core, soft_violet_veil, corona_bloom)
fn eval_tendril(
    rel: vec2f,
    dir: vec2f,
    r_start: f32,
    reach: f32,
    seed: f32,
    t: f32,
    energy: f32,
    sway_amp: f32,
    px: f32,
) -> vec3f {
    let perp = vec2f(-dir.y, dir.x);
    let along = dot(rel, dir);
    let across_raw = dot(rel, perp);

    var core = 0.0;
    var veil = 0.0;
    var bloom = 0.0;

    if along > r_start * 0.4 && along < reach + 42.0 {
        let s = clamp((along - r_start) / max(reach - r_start, 1.0), 0.0, 1.0);
        // Silky, dreamy fluid plasma curve (low-frequency smooth sway, zero jagged zig-zags)
        let n = textureSampleLevel(
            noise_tex,
            smp_repeat,
            vec2f(s * 0.48 - t * 0.06 + seed * 0.37, seed * 0.21 + t * 0.015),
            1.6,
        ).rg - 0.5;
        let env = sin(s * PI * 0.90);
        let wave = (
            sin(s * 3.1 - t * 0.65 + seed * 4.3) * 22.0
            + sin(s * 5.6 + t * 0.85 - seed * 2.7) * 5.5
            + n.r * 16.0
        ) * env * sway_amp;

        let d = abs(across_raw - wave);
        let end_mask = smoothstep(r_start * 0.4, r_start + 22.0, along)
            * smoothstep(reach + 20.0, reach * 0.58, along);
        let pulse = 0.76 + 0.24 * sin(s * 4.8 - t * 1.4 + seed * 5.1);

        // Broadening soft volumetric plasma plume (never sharp cartoon lightning)
        let w_core = max(3.0, px * 2.0) + s * 7.5;
        core += exp(-(d * d) / (w_core * w_core)) * end_mask * pulse * energy * (1.0 - s * 0.55);
        veil += (exp(-d / (18.0 + s * 14.0)) * 0.34 + exp(-d / (46.0 + s * 20.0)) * 0.14) * end_mask * pulse * energy;

        // Soft secondary plasma wisp branching gently on select filaments
        if fract(seed * 3.17) > 0.55 && s > 0.40 {
            let bs = (s - 0.40) / 0.60;
            let side = select(-1.0, 1.0, fract(seed * 7.31) > 0.5);
            let b_off = wave + side * (bs * 32.0 + sin(bs * 3.5 - t * 0.8 + seed) * 5.0);
            let bd = abs(across_raw - b_off);
            let b_mask = smoothstep(0.40, 0.56, s) * smoothstep(reach + 10.0, reach * 0.62, along);
            let bw = 3.2 + bs * 6.5;
            core += exp(-(bd * bd) / (bw * bw)) * b_mask * 0.36 * energy;
            veil += exp(-bd / 20.0) * b_mask * 0.16 * energy;
        }
    }

    // Whisper-soft, varied lilac corona wisp diffusing at the tendril tip (never uniform bright dots)
    let tip_sway = (sin(3.1 - t * 0.65 + seed * 4.3) * 8.0) * sway_amp;
    let tip_pos = dir * (reach * 0.88) + perp * tip_sway;
    let tip_d = length(rel - tip_pos);
    let kiss_var = 0.25 + 0.75 * fract(seed * 2.37);
    if tip_d < 86.0 {
        bloom = (exp(-(tip_d * tip_d) / 680.0) * 0.28 + exp(-tip_d / 36.0) * 0.12)
            * smoothstep(86.0, 10.0, tip_d) * energy * kiss_var;
    }

    return vec3f(core, veil, bloom);
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let min_dim = min(w, h);
    let t = u.time;
    let px = 1.0 / max(u.scale, 1.0);

    // Argon 415–420 nm noble-gas emission spectrum (faithful to TUI argon.ts)
    let violet     = srgb_to_linear(vec3f(0.48, 0.28, 0.96)); // primary 415 nm blue-violet
    let periwinkle = srgb_to_linear(vec3f(0.28, 0.54, 1.00)); // cool electric periwinkle
    let orchid     = srgb_to_linear(vec3f(0.76, 0.36, 0.96)); // delicate lilac-orchid corona
    let hot_core   = srgb_to_linear(vec3f(0.92, 0.90, 1.00)); // soft white-lavender center

    // Ionized nucleus breathing in open upper-right space (well clear of headline)
    let center = vec2f(w * 0.78, h * 0.40);
    let field_r = min_dim * 0.38;
    let r_start = min_dim * 0.032;

    let rel = in.pt - center;
    let dist = length(rel);
    let rn = dist / max(field_r, 1.0);

    var col = canvas_lin;

    // Soft open-space atmospheric containment veil — NO hard glass circle outline!
    let n_mist = textureSampleLevel(
        noise_tex,
        smp_repeat,
        in.pt / (min_dim * 0.65) + vec2f(t * 0.004, -t * 0.003),
        1.8,
    ).rg;
    let aura_core = exp(-rn * rn * 1.45);
    let aura_ring = exp(-pow((rn - 0.86) / 0.28, 2.0)) * 0.38; // whisper-soft outer ionization shell
    let aura = (aura_core * 0.65 + aura_ring) * (0.78 + 0.36 * n_mist.r);

    // Slow periodic noble-gas surge every 20 s
    let surge = pow(max(sin(t * (TAU / 20.0)), 0.0), 10.0) * 0.32;

    if dark {
        col += mix(violet, periwinkle, 0.35 + 0.25 * n_mist.g) * aura * (0.14 + surge * 0.06);
    } else {
        col = mix(col, srgb_to_linear(vec3f(0.84, 0.85, 0.97)), clamp(aura * 0.22, 0.0, 0.26));
    }

    // 8 sinuous open-space plasma tendrils radiating organically into the dark
    let count = select(8, 5, u.quality < 0.5);
    var t_core = 0.0;
    var t_veil = 0.0;
    var t_bloom = 0.0;

    if rn < 1.55 {
        for (var i = 0; i < 8; i++) {
            if i >= count { break; }
            let fi = f32(i);
            let base_ang = fi * (TAU / f32(count))
                + 0.35 * sin(t * 0.14 + fi * 1.7)
                + t * 0.025 * select(-1.0, 1.0, (i & 1) == 0);
            var dir = vec2f(cos(base_ang), sin(base_ang));
            // Organic varied reach (a couple stretch gracefully leftward/downward like the TUI)
            var reach = field_r * (0.78 + 0.34 * fract(sin(fi * 12.9898) * 43758.5453));
            var energy = (0.78 + 0.24 * sin(t * 0.65 + fi * 2.1)) * (1.0 + surge * 0.45);
            var sway = 0.92;

            // Gentle pointer electrostatic attraction (decays smoothly to 0 when cursor stops)
            if u.pointer_active > 0.01 {
                let p_rel = u.pointer - center;
                let p_dist = length(p_rel);
                if p_dist > 12.0 && p_dist < field_r * 1.9 {
                    let p_dir = p_rel / p_dist;
                    let align = max(dot(dir, p_dir), 0.0);
                    let bend = pow(align, 3.0) * 0.68 * u.pointer_active;
                    dir = normalize(mix(dir, p_dir, bend));
                    reach = mix(reach, clamp(p_dist, field_r * 0.45, field_r * 1.35), bend * 0.65);
                    energy *= (1.0 + bend * 0.65);
                    sway *= (1.0 - bend * 0.35);
                }
            }

            let res = eval_tendril(rel, dir, r_start, reach, fi + 1.3, t, energy, sway, px);
            t_core += res.x;
            t_veil += res.y;
            t_bloom += res.z;
        }
    }

    // One graceful trailing ambient filament sweeping softly toward the upper-left (echoing TUI argon)
    if u.quality >= 0.5 {
        let amb_dir = normalize(vec2f(-0.82, -0.34 + 0.08 * sin(t * 0.18)));
        let amb = eval_tendril(rel, amb_dir, r_start * 2.2, field_r * 1.28, 9.7, t * 0.8, 0.42, 1.15, px);
        t_core += amb.x * 0.65;
        t_veil += amb.y * 0.72;
        t_bloom += amb.z * 0.55;
    }

    // Delicate jewel-like ionized nucleus (soft violet-white glow, never a stark white orb)
    let core_pulse = 0.88 + 0.12 * sin(t * 1.4) + surge * 0.25;
    let nuc_r = r_start * 1.15;
    let nuc_d = dist / max(nuc_r, 1.0);
    let nuc_inner = exp(-nuc_d * nuc_d * 1.8) * core_pulse;
    let nuc_halo = exp(-nuc_d * 0.55) * 0.36 * core_pulse;

    // Soft electrostatic touch bloom around moving pointer
    var ptr_bloom = 0.0;
    if u.pointer_active > 0.01 {
        let dp = length(in.pt - u.pointer);
        if dp < 120.0 {
            ptr_bloom = (exp(-(dp * dp) / 420.0) * 0.55 + exp(-dp / 36.0) * 0.22) * smoothstep(120.0, 12.0, dp) * u.pointer_active;
        }
    }

    if dark {
        let fil_c = mix(violet, periwinkle, clamp(t_core * 0.42, 0.0, 0.68));
        col += fil_c * (t_core * 0.58 + t_veil * 0.46);
        col += hot_core * pow(max(t_core, 0.0), 2.2) * 0.26;
        col += orchid * (t_bloom * 0.62 + ptr_bloom * 0.68);
        col += mix(violet, hot_core, 0.65) * nuc_inner * 0.75 + periwinkle * nuc_halo * 0.42;
    } else {
        let l_violet = srgb_to_linear(vec3f(0.32, 0.18, 0.74));
        let l_blue   = srgb_to_linear(vec3f(0.16, 0.36, 0.78));
        let l_orchid = srgb_to_linear(vec3f(0.56, 0.20, 0.74));
        col = mix(col, l_violet, clamp(t_veil * 0.26, 0.0, 0.32));
        col = mix(col, l_blue, clamp(t_core * 0.42, 0.0, 0.56));
        col = mix(col, l_orchid, clamp((t_bloom + ptr_bloom) * 0.28, 0.0, 0.36));
        col = mix(col, l_violet, clamp(nuc_inner * 0.46 + nuc_halo * 0.18, 0.0, 0.60));
    }

    return vec4f(col, 1.0);
}
