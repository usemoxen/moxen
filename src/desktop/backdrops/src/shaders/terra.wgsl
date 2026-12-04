// Terra — Earthrise seen from lunar orbit.
// Scrolling curved cratered lunar horizon along the bottom; above in the
// upper-right hangs a 3D raycast Earth with oceans, specular sun-glint,
// multi-biome continents, polar ice, drifting clouds with soft shadows,
// Rayleigh atmospheric limb scattering, night-side golden city lights, and
// a polar aurora. The pointer acts as the Sun, swinging daylight around both.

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

fn sun_dir(earth_c: vec2f, earth_r: f32, t: f32) -> vec3f {
    // Classic Apollo crescent/gibbous angle from upper-left-front, drifting gently
    var s = normalize(vec3f(-0.74 + 0.14 * sin(t * 0.04), 0.34, 0.56));
    if u.pointer_active > 0.5 {
        let px = (u.pointer.x - earth_c.x) / max(earth_r * 1.4, 1.0);
        let py = -(u.pointer.y - earth_c.y) / max(earth_r * 1.4, 1.0);
        s = normalize(vec3f(clamp(px, -2.5, 2.5), clamp(py, -2.5, 2.5), 0.72));
    }
    return s;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;

    let earth_r = min(w, h) * 0.215;
    let earth_c = vec2f(w * 0.82, h * 0.28);
    let sun = sun_dir(earth_c, earth_r, t);
    let half_v = normalize(sun + vec3f(0.0, 0.0, 1.0));

    // Curved lunar horizon along the bottom
    let hx_norm = (in.pt.x - w * 0.56) / w;
    let ridge_n = sample_n(vec2f(in.pt.x / 360.0 + t * 0.008, 0.17), 1.0).r;
    let horizon_y = h * 0.845 + hx_norm * hx_norm * h * 0.14 + (ridge_n - 0.5) * 14.0;

    var col = canvas_lin;

    // Quiet starfield above the lunar horizon (dark theme)
    if dark && in.pt.y < horizon_y {
        let cell = floor(in.pt / 26.0);
        let rnd = hash21(cell);
        if rnd > 0.92 {
            let sp = (cell + vec2f(hash21(cell + 19.1), hash21(cell + 43.7))) * 26.0;
            let sd = length(in.pt - sp);
            let tw = 0.55 + 0.45 * sin(t * (0.9 + rnd * 1.5) + rnd * 25.0);
            col += vec3f(0.75, 0.82, 1.0) * exp(-sd * sd * 2.0) * tw * 0.32;
        }
    }

    // 3D Earth + Rayleigh atmospheric halo
    let rel = in.pt - earth_c;
    let r_norm = length(rel) / max(earth_r, 1.0);

    // Outer Rayleigh blue scattering halo around the sunlit limb
    if r_norm > 0.96 && r_norm < 1.38 {
        let dir2 = normalize(rel + vec2f(1e-5));
        let sun_side = smoothstep(-0.35, 0.72, dot(vec3f(dir2.x, -dir2.y, 0.0), sun));
        let h_out = max(r_norm - 1.0, 0.0);
        let atmo = (exp(-h_out / 0.045) * 0.95 + exp(-h_out / 0.14) * 0.25) * (0.18 + 0.82 * sun_side);
        let air_c = select(
            srgb_to_linear(vec3f(0.26, 0.52, 0.92)),
            srgb_to_linear(vec3f(0.30, 0.62, 1.00)),
            dark,
        );
        if dark {
            col += air_c * atmo * 0.68;
        } else {
            col = mix(col, air_c, clamp(atmo * 0.28, 0.0, 0.34));
        }
    }

    if r_norm < 1.006 {
        let aa = smoothstep(1.005, 0.994, r_norm);
        let nx = rel.x / max(earth_r, 1.0);
        let ny = -rel.y / max(earth_r, 1.0); // +y north
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let n = vec3f(nx, ny, nz);

        let lon = atan2(nx, nz) + t * 0.022 + 1.1;
        let lat = asin(clamp(ny, -1.0, 1.0));
        let uv_s = vec2f(lon / TAU, lat / PI + 0.5);

        // Broad sweeping continents + realistic oceans
        let w_n = sample_n(uv_s * vec2f(1.15, 0.75), 1.6).rg;
        let elev_n = sample_n(uv_s * vec2f(1.35, 0.88) + (w_n - 0.5) * 0.09, 0.8);
        let detail = sample_n(uv_s * vec2f(4.8, 3.0), 0.6).r;
        let abs_lat = abs(lat) / (PI * 0.5);
        let land_val = elev_n.r * 0.78 + detail * 0.18 - abs_lat * 0.08;
        let is_land = smoothstep(0.515, 0.555, land_val);
        let polar_ice = smoothstep(0.78, 0.88, abs_lat + (elev_n.r - 0.5) * 0.10);

        // Biome colours (deep sapphire ocean, lush forests, Sahara tan, polar ice)
        let ocean_c = mix(
            srgb_to_linear(vec3f(0.02, 0.10, 0.30)),
            srgb_to_linear(vec3f(0.04, 0.22, 0.48)),
            smoothstep(0.30, 0.52, land_val),
        );
        let desert_belt = smoothstep(0.12, 0.25, abs_lat) * (1.0 - smoothstep(0.36, 0.50, abs_lat))
            * smoothstep(0.38, 0.66, w_n.g);
        let forest_c = mix(
            srgb_to_linear(vec3f(0.09, 0.27, 0.11)),
            srgb_to_linear(vec3f(0.19, 0.33, 0.15)),
            smoothstep(0.15, 0.55, abs_lat),
        );
        let desert_c = srgb_to_linear(vec3f(0.64, 0.52, 0.34));
        let ice_c = srgb_to_linear(vec3f(0.90, 0.94, 0.98));

        var surf = mix(ocean_c, mix(forest_c, desert_c, desert_belt), is_land);
        surf = mix(surf, ice_c, polar_ice);

        // Airy sweeping trade-wind cloud bands
        let cw = sample_n(uv_s * vec2f(1.5, 1.0) + vec2f(t * 0.004, 0.0), 1.6).rg;
        let cn = sample_n(uv_s * vec2f(2.6, 1.5) + (cw - 0.5) * 0.14 + vec2f(t * 0.008, 0.0), 1.1);
        let clouds = smoothstep(0.50, 0.84, cn.r * 0.78 + cn.b * 0.26);
        let cn_sh = sample_n(uv_s * vec2f(2.6, 1.5) + (cw - 0.5) * 0.14 + vec2f(t * 0.008 - sun.x * 0.010, -sun.y * 0.007), 1.3);
        let cloud_sh = smoothstep(0.54, 0.84, cn_sh.r * 0.78 + cn_sh.b * 0.26) * (1.0 - clouds) * 0.26;
        surf *= (1.0 - cloud_sh);

        // Natural solar illumination + whisper-soft twilight scattering + ocean glint
        let ndotl = dot(n, sun);
        let day = smoothstep(-0.10, 0.26, ndotl);
        let diff = max(ndotl, 0.0);
        let twilight = exp(-pow((ndotl + 0.01) / 0.12, 2.0));
        let ocean_spec = pow(max(dot(n, half_v), 0.0), 48.0) * (1.0 - is_land) * (1.0 - clouds) * (1.0 - polar_ice) * day;

        let cloud_c = srgb_to_linear(vec3f(0.95, 0.97, 1.00));
        let lit_surf = mix(surf, cloud_c, clouds * 0.68) * (0.012 + 1.06 * diff)
            + srgb_to_linear(vec3f(1.00, 0.88, 0.70)) * ocean_spec * 0.65
            + srgb_to_linear(vec3f(0.88, 0.42, 0.22)) * twilight * 0.028;

        // Rayleigh atmospheric Fresnel rim scatter
        let fresnel = pow(max(1.0 - nz, 0.0), 3.0);
        let limb_air = srgb_to_linear(vec3f(0.28, 0.62, 1.00)) * fresnel * (0.08 + 0.92 * day) * 0.92;

        // Night hemisphere: golden coastal city clusters + subtle polar aurora oval
        let night = 1.0 - smoothstep(-0.18, 0.04, ndotl);
        let city_n = sample_n(uv_s * vec2f(18.0, 10.0), 0.0);
        let coastal = is_land * (1.0 - smoothstep(0.55, 0.74, land_val));
        let cities = pow(max(city_n.a, 0.0), 7.5) * (coastal * 1.4 + is_land * 0.35)
            * (1.0 - polar_ice) * (1.0 - clouds * 0.75) * night;
        let city_col = srgb_to_linear(vec3f(1.00, 0.72, 0.32)) * cities * 2.2;

        let aur_band = exp(-pow((lat / (PI * 0.5) - 0.74) / 0.055, 2.0));
        let aur_w = sample_n(vec2f(lon * 2.0 + t * 0.12, lat * 4.0), 0.5).b;
        let aurora_col = srgb_to_linear(vec3f(0.24, 0.96, 0.58)) * aur_band * smoothstep(0.42, 0.85, aur_w) * night * 0.45;

        var planet = lit_surf + limb_air + city_col + aurora_col;
        if !dark {
            // Keep light-theme Earth's night side a graceful cool twilight slate instead of harsh black
            planet = max(planet, srgb_to_linear(vec3f(0.14, 0.20, 0.34)) * (1.0 - day) * 0.85 + limb_air * 0.6);
        }
        col = mix(col, planet, aa);
    }

    // Smoothly filtered cratered grey lunar horizon along the bottom (no moire)
    if in.pt.y >= horizon_y - 2.0 {
        let h_aa = smoothstep(horizon_y - 1.5, horizon_y + 1.5, in.pt.y);
        let dy = max(in.pt.y - horizon_y, 0.5);
        let depth = (h * 0.22) / (dy + 38.0);
        let gx = (in.pt.x - w * 0.5) * depth * 0.0014 + t * 0.006;
        let gy = depth * 0.24;
        // Distance-aware mip LOD eliminates perspective aliasing completely
        let lod = clamp(1.2 + depth * 0.85, 1.2, 4.8);

        let reg1 = sample_n(vec2f(gx, gy), lod);
        let reg_dx = sample_n(vec2f(gx + 0.022, gy), lod).r - reg1.r;
        let reg_dy = sample_n(vec2f(gx, gy + 0.022), lod).r - reg1.r;
        let ground_n = normalize(vec3f(-reg_dx * 3.2, 1.0, -reg_dy * 3.2));
        let relief_lit = clamp(0.42 + dot(ground_n, normalize(vec3f(sun.x, 0.55, 0.35))) * 0.65, 0.14, 1.0);

        // Smooth analytical craters scattered along the regolith
        var crater_shade = 0.0;
        for (var ci = 0; ci < 6; ci++) {
            let cf = f32(ci);
            let cx = fract(0.11 + cf * 0.173 - t * 0.0025) * w;
            let cy = horizon_y + 22.0 + (hash21(vec2f(cf, 3.1)) * (h - horizon_y - 32.0));
            let cr = 26.0 + hash21(vec2f(cf, 7.7)) * 44.0;
            let d_c = vec2f((in.pt.x - cx) / cr, (in.pt.y - cy) / (cr * 0.26));
            let r_c = length(d_c);
            if r_c < 1.35 {
                let rim = exp(-pow((r_c - 0.94) / 0.14, 2.0));
                let bowl = 1.0 - smoothstep(0.15, 0.92, r_c);
                let side = clamp(d_c.x * sun.x, -1.0, 1.0);
                crater_shade += rim * (0.14 + 0.16 * side) - bowl * (0.16 - 0.12 * side);
            }
        }

        let lunar_base = select(
            srgb_to_linear(vec3f(0.78, 0.80, 0.84)),
            srgb_to_linear(vec3f(0.24, 0.25, 0.29)),
            dark,
        );
        let horizon_rim = exp(-dy / 3.5) * select(0.06, 0.12, dark);
        let lunar_col = lunar_base * clamp(relief_lit + crater_shade, 0.08, 1.15) + vec3f(horizon_rim);
        col = mix(col, lunar_col, h_aa);
    }

    return vec4f(col, 1.0);
}
