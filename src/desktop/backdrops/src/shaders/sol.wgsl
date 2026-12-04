// Sol — the Sun cresting the bottom-right corner like dawn from close orbit.
// 3D sphere-projected boiling granulation, physical limb darkening, rotating sunspots,
// chromosphere rim, silky radial coronal streamers, graceful magnetic prominence loops,
// solar wind, and a sunward-lit blue planet with glowing bow shock under the pointer.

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

    // Sun tucked cleanly into bottom-right so Recent rows stay completely legible
    let rad = min(w, h) * 0.47;
    let sun_c = vec2f(w * 0.99, h * 1.12);
    let rel = in.pt - sun_c;
    let dist = length(rel);
    let r_norm = dist / max(rad, 1.0);
    let alt = r_norm - 1.0;
    let angle = atan2(rel.y, rel.x);

    var col = canvas_lin;

    // Quiet deep-space stars far from the Sun (dark theme only)
    if dark && r_norm > 1.65 {
        let cell = floor(in.pt / 28.0);
        let rnd = hash21(cell);
        if rnd > 0.91 {
            let star_pos = (cell + vec2f(hash21(cell + 17.3), hash21(cell + 41.7))) * 28.0;
            let sd = length(in.pt - star_pos);
            let tw = 0.55 + 0.45 * sin(t * (1.1 + rnd * 1.8) + rnd * 30.0);
            let glare_mask = smoothstep(1.65, 2.35, r_norm);
            col += vec3f(0.68, 0.76, 1.0) * exp(-sd * sd * 1.9) * tw * glare_mask * 0.42;
        }
    }

    // Silky radial corona, atmospheric glow, magnetic prominence loops, and subtle solar wind
    if alt > -0.02 {
        let h_pos = max(alt, 0.0);
        let glare = exp(-h_pos / 0.46) * 0.85 + exp(-h_pos / 1.15) * 0.18;

        // Long stretched radial coronal streamers (low radial freq + soft mip = silky rays)
        let u_ang = angle / TAU;
        let s1 = sample_n(vec2f(u_ang * 4.5 + 0.13, h_pos * 0.10 - t * 0.012), 1.6);
        let s2 = sample_n(vec2f(u_ang * 11.0 + 0.71, h_pos * 0.16 - t * 0.022), 1.3);
        let rays = pow(max(smoothstep(0.28, 0.86, s1.r) * 0.65 + smoothstep(0.35, 0.90, s2.r) * 0.55, 0.0), 1.5);
        let corona = exp(-h_pos / 0.36) * (0.12 + 0.88 * rays);
        let chromo = exp(-h_pos / 0.018) * 1.20 + exp(-h_pos / 0.065) * 0.35;

        // Graceful magnetic plasma prominence arches along the north-west limb
        let erupt_phase = select(fract(t / 28.0), 0.45, u.variant > 8.5 && u.variant < 9.5);
        let erupt_lift = smoothstep(0.20, 0.55, erupt_phase) * (1.0 - smoothstep(0.65, 0.95, erupt_phase));
        var prom_core = 0.0;
        var prom_halo = 0.0;
        let prom_angles = array<f32, 3>(-2.55, -2.18, -1.78);
        let prom_spans  = array<f32, 3>(0.11, 0.14, 0.09);
        let prom_heights = array<f32, 3>(0.12, 0.18 + erupt_lift * 0.16, 0.10);
        for (var k = 0; k < 3; k++) {
            let da = angle - prom_angles[k];
            let span = prom_spans[k];
            if abs(da) < span * 1.35 && h_pos < prom_heights[k] * 1.5 {
                let u_arch = da / span;
                let base_h = prom_heights[k] * pow(max(1.0 - u_arch * u_arch, 0.0), 0.78);
                let sway = sin(u_arch * 2.4 + t * 0.55 + f32(k) * 2.1) * 0.006;
                let d_loop = abs(h_pos - (base_h + sway));
                let loop_w = 0.007 + 0.005 * (1.0 - abs(u_arch));
                let mask = smoothstep(1.12, 0.85, abs(u_arch));
                let knot = 0.78 + 0.32 * sin(abs(u_arch) * 9.0 - t * 1.8 + f32(k));
                prom_core += exp(-(d_loop * d_loop) / (loop_w * loop_w)) * mask * knot;
                prom_halo += exp(-d_loop / 0.032) * mask * 0.35;
            }
        }

        // Sparse crisp solar-wind motes flowing radially outward (parted around pointer)
        var wind_pt = rel;
        if u.pointer_active > 0.5 {
            let dp = in.pt - u.pointer;
            let pd = length(dp);
            if pd < 105.0 && pd > 1.0 {
                wind_pt += (dp / pd) * (105.0 - pd) * 0.52;
            }
        }
        let w_ang = atan2(wind_pt.y, wind_pt.x) / TAU;
        let w_rad = length(wind_pt) / max(rad, 1.0) - 1.0;
        let wind_n = sample_n(vec2f(w_ang * 14.0, w_rad * 0.65 - t * 0.09), 0.5);
        let wind_mote = pow(max(wind_n.a, 0.0), 9.5) * exp(-max(w_rad, 0.0) / 0.65) * smoothstep(0.03, 0.14, w_rad);

        if dark {
            let c_inner = srgb_to_linear(vec3f(1.00, 0.86, 0.54));
            let c_outer = srgb_to_linear(vec3f(0.95, 0.42, 0.10));
            let c_glare = srgb_to_linear(vec3f(0.55, 0.22, 0.05));
            let c_prom  = srgb_to_linear(vec3f(1.00, 0.36, 0.16));
            let corona_c = mix(c_inner, c_outer, smoothstep(0.0, 0.42, h_pos));
            col += c_glare * glare * 0.36;
            col += corona_c * (corona * 0.45 + chromo * 0.72);
            col += c_prom * (prom_core * 1.15 + prom_halo * 0.45);
            col += c_inner * wind_mote * 1.4;
        } else {
            let c_wash   = srgb_to_linear(vec3f(0.98, 0.74, 0.48));
            let c_stream = srgb_to_linear(vec3f(0.86, 0.45, 0.14));
            let c_prom   = srgb_to_linear(vec3f(0.82, 0.26, 0.10));
            col = mix(col, c_wash, clamp(glare * 0.16, 0.0, 0.20));
            col = mix(col, c_stream, clamp(corona * 0.26 + chromo * 0.36, 0.0, 0.54));
            col = mix(col, c_prom, clamp(prom_core * 0.68 + prom_halo * 0.18, 0.0, 0.78));
            col = mix(col, c_stream, clamp(wind_mote * 0.85, 0.0, 0.45));
        }
    }

    // Photosphere disc: true sRGB-calibrated fiery amber-gold convection cells + rotating sunspots
    if r_norm < 1.008 {
        let edge_aa = smoothstep(1.006, 0.996, r_norm);
        let nx = rel.x / max(rad, 1.0);
        let ny = rel.y / max(rad, 1.0);
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let mu = nz;

        let lon = atan2(nx, nz) + t * 0.012;
        let lat = asin(clamp(ny, -1.0, 1.0));
        let surf_uv = vec2f(lon / TAU, lat / PI);

        // Multi-scale Worley solar granulation + supergranulation mottle
        let g1 = sample_n(surf_uv * vec2f(5.5, 2.8) + vec2f(t * 0.003, -t * 0.002), 0.3);
        let g2 = sample_n(surf_uv * vec2f(13.0, 6.5) + (g1.rb - 0.5) * 0.06 - vec2f(t * 0.005, t * 0.002), 0.0);
        let gran = mix(g1.g, g2.g, 0.50);
        let mottle = 0.80 + 0.38 * g1.r;
        let cell_bright = smoothstep(0.12, 0.88, gran) * mottle;
        let faculae = smoothstep(0.62, 0.92, g2.b) * smoothstep(0.52, 0.10, mu) * 0.38;

        // Rotating sunspots (umbra + penumbra)
        let n_vec = vec3f(nx, ny, nz);
        var spot_dark = 0.0;
        let spot_lats = array<f32, 3>(-0.30, -0.52, -0.16);
        let spot_lons = array<f32, 3>(-0.38, -0.78, -0.10);
        let spot_rads = array<f32, 3>(0.048, 0.036, 0.030);
        for (var s = 0; s < 3; s++) {
            let slon = spot_lons[s] + t * 0.014;
            let slat = spot_lats[s];
            let sv = vec3f(cos(slat) * sin(slon), sin(slat), cos(slat) * cos(slon));
            let ang_d = acos(clamp(dot(n_vec, sv), -1.0, 1.0));
            let sr = spot_rads[s];
            let penumbra = (1.0 - smoothstep(sr * 0.45, sr * 1.50, ang_d)) * 0.44;
            let umbra = (1.0 - smoothstep(sr * 0.14, sr * 0.54, ang_d)) * 0.54;
            spot_dark = max(spot_dark, penumbra + umbra);
        }

        // Physical limb darkening calibrated in linear space from rich sRGB solar hues
        let limb = 0.28 + 0.72 * pow(max(mu, 0.0001), 0.58);
        let c_core = srgb_to_linear(vec3f(1.00, 0.95, 0.78)); // #FFF2C7
        let c_mid  = srgb_to_linear(vec3f(0.99, 0.67, 0.21)); // #FCAB36
        let c_edge = srgb_to_linear(vec3f(0.86, 0.34, 0.05)); // #DB570D
        let c_rim  = srgb_to_linear(vec3f(0.58, 0.14, 0.02)); // #942405

        var surf = mix(c_rim, c_edge, smoothstep(0.0, 0.34, limb));
        surf = mix(surf, c_mid, smoothstep(0.28, 0.72, limb));
        surf = mix(surf, c_core, smoothstep(0.68, 1.00, limb));
        surf *= (0.72 + 0.52 * cell_bright);
        surf += srgb_to_linear(vec3f(1.00, 0.85, 0.48)) * faculae * 0.55;
        surf *= (1.0 - spot_dark * 0.82);

        if dark {
            // Subtle HDR boost for dark-mode solar bloom while keeping rich tangerine hue
            surf *= 1.32;
        }
        col = mix(col, surf, edge_aa);
    }

    // Pointer interaction: tiny sunward-lit blue planet with magnetic bow shock
    if u.pointer_active > 0.5 {
        let dp = in.pt - u.pointer;
        let pr = 11.0;
        let d_p = length(dp);
        let to_sun = normalize(sun_c - u.pointer);
        if d_p < pr * 3.4 {
            let cos_s = dot(normalize(dp + vec2f(1e-5)), to_sun);
            let shock_r = pr * (1.72 + 0.55 * (1.0 - max(cos_s, 0.0)));
            let shock = exp(-pow((d_p - shock_r) / 2.4, 2.0)) * smoothstep(-0.15, 0.75, cos_s);
            let aurora_c = select(srgb_to_linear(vec3f(0.10, 0.56, 0.52)), srgb_to_linear(vec3f(0.32, 0.96, 0.76)), dark);
            if dark {
                col += aurora_c * shock * 0.95;
            } else {
                col = mix(col, aurora_c, clamp(shock * 0.55, 0.0, 0.6));
            }
        }
        if d_p < pr + 1.0 {
            let p_aa = smoothstep(pr + 0.8, pr - 0.6, d_p);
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
