// Sol — the Sun cresting the bottom-right corner like dawn from close orbit.
// Deep fiery amber/burnt-tangerine/crimson solar limb (faithful to TUI sol.ts restraint),
// rich multi-scale boiling granulation, magnetic faculae, rotating umbra/penumbra sunspots,
// delicate crimson chromosphere rim, calm silky coronal streamers, arched magnetic plasma
// prominence loops, and a sunward-lit ocean planet that fades away when the cursor is idle.

struct SceneUniforms {
    size: vec2f,
    time: f32,
    dark: f32,
    quality: f32,
    variant: f32, // 9.0 = force prominence eruption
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

fn hash21(p: vec2f) -> f32 {
    let q = fract(p * vec2f(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn sample_n(p: vec2f, lod: f32) -> vec4f {
    return textureSampleLevel(noise_tex, smp_repeat, p, lod);
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let px = 1.0 / max(u.scale, 1.0);

    // Monumental solar limb sweeping across the bottom-right corner (closer to TUI scale)
    let rad = min(w, h) * 0.62;
    let sun_c = vec2f(w * 0.94, h * 1.24);
    let rel = in.pt - sun_c;
    let dist = length(rel);
    let r_norm = dist / max(rad, 1.0);
    let alt = r_norm - 1.0;
    let angle = atan2(rel.y, rel.x);

    var col = canvas_lin;

    // Quiet deep-space stars far from the solar glare
    if dark && r_norm > 1.45 {
        let cell = floor(in.pt / 30.0);
        let rnd = hash21(cell);
        if rnd > 0.925 {
            let star_pos = (cell + vec2f(hash21(cell + 17.3), hash21(cell + 41.7))) * 30.0;
            let sd = length(in.pt - star_pos);
            let tw = 0.58 + 0.42 * sin(t * (1.0 + rnd * 1.6) + rnd * 30.0);
            let glare_mask = smoothstep(1.45, 2.15, r_norm);
            col += srgb_to_linear(vec3f(0.76, 0.80, 0.96)) * exp(-sd * sd * 2.2) * tw * glare_mask * 0.36;
        }
    }

    // Silky radial corona, warm atmospheric glare, and arched magnetic plasma prominences
    if alt > -0.02 {
        let h_pos = max(alt, 0.0);
        let glare = exp(-h_pos / 0.38) * 0.62 + exp(-h_pos / 1.05) * 0.14;

        let u_ang = angle / TAU;
        let s1 = sample_n(vec2f(u_ang * 5.0 + 0.13, h_pos * 0.12 - t * 0.010), 1.6);
        let s2 = sample_n(vec2f(u_ang * 12.0 + 0.71, h_pos * 0.18 - t * 0.018), 1.3);
        let rays = pow(max(smoothstep(0.30, 0.86, s1.r) * 0.62 + smoothstep(0.36, 0.90, s2.r) * 0.52, 0.0), 1.6);
        let corona = exp(-h_pos / 0.32) * (0.10 + 0.85 * rays);
        let chromo = exp(-h_pos / 0.014) * 0.95 + exp(-h_pos / 0.052) * 0.28;

        // Graceful magnetic plasma prominence loops arching along the upper solar limb
        let erupt_phase = select(fract(t / 32.0), 0.45, u.variant > 8.5 && u.variant < 9.5);
        let erupt_lift = smoothstep(0.22, 0.55, erupt_phase) * (1.0 - smoothstep(0.66, 0.95, erupt_phase));
        var prom_core = 0.0;
        var prom_halo = 0.0;
        let prom_angles = array<f32, 3>(-2.42, -2.02, -1.66);
        let prom_spans  = array<f32, 3>(0.095, 0.125, 0.085);
        let prom_heights = array<f32, 3>(0.11, 0.16 + erupt_lift * 0.14, 0.12);
        for (var k = 0; k < 3; k++) {
            let da = angle - prom_angles[k];
            let span = prom_spans[k];
            if abs(da) < span * 1.4 && h_pos < prom_heights[k] * 1.5 {
                let u_arch = da / span;
                let base_h = prom_heights[k] * pow(max(1.0 - u_arch * u_arch, 0.0), 0.76);
                let sway = sin(u_arch * 2.6 + t * 0.48 + f32(k) * 2.1) * 0.005;
                let d_loop = abs(h_pos - (base_h + sway));
                // Braided twin filament strands inside each prominence arch
                let braid = abs(h_pos - (base_h + sway + sin(u_arch * 5.0 - t * 1.2) * 0.008));
                let loop_w = 0.0085 + 0.005 * (1.0 - abs(u_arch));
                let mask = smoothstep(1.12, 0.82, abs(u_arch));
                let knot = 0.75 + 0.35 * sin(abs(u_arch) * 8.0 - t * 1.5 + f32(k));
                prom_core += (exp(-(d_loop * d_loop) / (loop_w * loop_w)) + exp(-(braid * braid) / (loop_w * loop_w * 0.8)) * 0.50) * mask * knot;
                prom_halo += exp(-d_loop / 0.034) * mask * 0.36;
            }
        }

        if dark {
            let c_inner = srgb_to_linear(vec3f(0.98, 0.68, 0.34));
            let c_outer = srgb_to_linear(vec3f(0.84, 0.30, 0.08));
            let c_glare = srgb_to_linear(vec3f(0.42, 0.15, 0.04));
            let c_prom  = srgb_to_linear(vec3f(0.98, 0.38, 0.18));
            let corona_c = mix(c_inner, c_outer, smoothstep(0.0, 0.40, h_pos));
            col += c_glare * glare * 0.32;
            col += corona_c * (corona * 0.34 + chromo * 0.58);
            col += c_prom * (prom_core * 0.95 + prom_halo * 0.36);
        } else {
            let c_wash   = srgb_to_linear(vec3f(0.98, 0.76, 0.52));
            let c_stream = srgb_to_linear(vec3f(0.84, 0.42, 0.14));
            let c_prom   = srgb_to_linear(vec3f(0.80, 0.24, 0.10));
            col = mix(col, c_wash, clamp(glare * 0.14, 0.0, 0.18));
            col = mix(col, c_stream, clamp(corona * 0.22 + chromo * 0.32, 0.0, 0.48));
            col = mix(col, c_prom, clamp(prom_core * 0.62 + prom_halo * 0.16, 0.0, 0.72));
        }
    }

    // Photosphere disc: deep warm amber-orange convection granulation, limb darkening & dark sunspots
    let aa_r = max(px / max(rad, 1.0) * 1.4, 0.0018);
    if r_norm < 1.0 + aa_r {
        let edge_aa = smoothstep(1.0 + aa_r, 1.0 - aa_r, r_norm);
        let nx = rel.x / max(rad, 1.0);
        let ny = rel.y / max(rad, 1.0);
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let mu = nz;

        let lon = atan2(nx, nz) + t * 0.010;
        let lat = asin(clamp(ny, -1.0, 1.0));
        let surf_uv = vec2f(lon / TAU, lat / PI);

        // Multi-scale convection granulation + supergranule ridges + magnetic filaments
        let g1 = sample_n(surf_uv * vec2f(6.0, 3.0) + vec2f(t * 0.0025, -t * 0.0015), 0.4);
        let g2 = sample_n(surf_uv * vec2f(16.0, 8.0) + (g1.rb - 0.5) * 0.06 - vec2f(t * 0.004, t * 0.0018), 0.0);
        let g3 = sample_n(surf_uv * vec2f(32.0, 16.0) + (g2.rg - 0.5) * 0.04, 0.0);
        let gran = mix(g1.g, g2.g, 0.52) * 0.78 + g3.b * 0.22;
        let mottle = 0.76 + 0.42 * g1.r;
        let cell_bright = smoothstep(0.14, 0.88, gran) * mottle;
        // Bright active magnetic faculae near the limb
        let faculae = smoothstep(0.58, 0.90, g2.b) * smoothstep(0.58, 0.08, mu) * 0.46;

        // Rotating sunspot groups (crisp dark umbra + striated penumbra)
        let n_vec = vec3f(nx, ny, nz);
        var spot_dark = 0.0;
        let spot_lats = array<f32, 4>(-0.42, -0.58, -0.28, -0.46);
        let spot_lons = array<f32, 4>(-0.32, -0.62, -0.14, -0.37);
        let spot_rads = array<f32, 4>(0.046, 0.034, 0.028, 0.022);
        for (var s = 0; s < 4; s++) {
            let slon = spot_lons[s] + t * 0.011;
            let slat = spot_lats[s];
            let sv = vec3f(cos(slat) * sin(slon), sin(slat), cos(slat) * cos(slon));
            let ang_d = acos(clamp(dot(n_vec, sv), -1.0, 1.0));
            let sr = spot_rads[s];
            let penumbra = (1.0 - smoothstep(sr * 0.42, sr * 1.55, ang_d)) * 0.48;
            let umbra = (1.0 - smoothstep(sr * 0.14, sr * 0.52, ang_d)) * 0.62;
            spot_dark = max(spot_dark, penumbra + umbra);
        }

        // Rich, deep warm solar palette (never washed-out lemon white)
        let limb = 0.18 + 0.82 * pow(max(mu, 0.0001), 0.68);
        let c_core = srgb_to_linear(vec3f(0.95, 0.64, 0.24)); // warm deep honey-amber
        let c_mid  = srgb_to_linear(vec3f(0.84, 0.38, 0.10)); // rich burnt tangerine
        let c_edge = srgb_to_linear(vec3f(0.56, 0.18, 0.04)); // deep rust crimson
        let c_rim  = srgb_to_linear(vec3f(0.28, 0.06, 0.02)); // dark chromospheric edge

        var surf = mix(c_rim, c_edge, smoothstep(0.0, 0.36, limb));
        surf = mix(surf, c_mid, smoothstep(0.28, 0.72, limb));
        surf = mix(surf, c_core, smoothstep(0.68, 1.00, limb));
        surf *= (0.64 + 0.62 * cell_bright);
        surf += srgb_to_linear(vec3f(1.00, 0.78, 0.42)) * faculae * 0.42;
        surf *= (1.0 - spot_dark * 0.88);
        // Subtle hot orange-red inner rim scatter
        let rim_glow = pow(max(1.0 - mu, 0.0), 4.0) * 0.22;
        surf += srgb_to_linear(vec3f(0.94, 0.32, 0.08)) * rim_glow;

        col = mix(col, surf, edge_aa);
    }

    // Pointer interaction: tiny sunward-lit ocean planet with magnetic bow shock (fades cleanly when idle)
    if u.pointer_active > 0.01 {
        let dp = in.pt - u.pointer;
        let pr = 10.0;
        let d_p = length(dp);
        let to_sun = normalize(sun_c - u.pointer);
        if d_p < pr * 3.2 {
            let cos_s = dot(normalize(dp + vec2f(1e-5)), to_sun);
            let shock_r = pr * (1.70 + 0.52 * (1.0 - max(cos_s, 0.0)));
            let shock = exp(-pow((d_p - shock_r) / 2.2, 2.0)) * smoothstep(-0.15, 0.75, cos_s) * u.pointer_active;
            let aurora_c = select(srgb_to_linear(vec3f(0.10, 0.56, 0.52)), srgb_to_linear(vec3f(0.32, 0.94, 0.76)), dark);
            if dark {
                col += aurora_c * shock * 0.80;
            } else {
                col = mix(col, aurora_c, clamp(shock * 0.50, 0.0, 0.55));
            }
        }
        if d_p < pr + 1.0 {
            let p_aa = smoothstep(pr + 0.8, pr - 0.6, d_p) * u.pointer_active;
            let pnx = dp.x / pr;
            let pny = dp.y / pr;
            let pnz = sqrt(max(1.0 - pnx * pnx - pny * pny, 0.0));
            let lit = max(dot(vec3f(pnx, pny, pnz), vec3f(to_sun, 0.35)), 0.0);
            let p_dark = srgb_to_linear(vec3f(0.04, 0.07, 0.16));
            let p_lit  = srgb_to_linear(vec3f(0.26, 0.62, 1.00));
            let planet_c = mix(p_dark, p_lit, lit)
                + srgb_to_linear(vec3f(0.55, 0.86, 1.0)) * pow(max(1.0 - pnz, 0.0), 3.0) * (0.25 + 0.75 * lit);
            col = mix(col, planet_c, p_aa);
        }
    }

    return vec4f(col, 1.0);
}
