// Terra — Earthrise seen from lunar orbit (faithful to TUI terra.ts + Natural Earth).
// Samples the real Natural Earth 1:110m coastline & coastal-proximity GPU texture,
// computes live Earth phase & rotation from u.sky (subsolar lat/lon + Moon phase),
// latitude-banded clouds (ITCZ + mid-latitude storm tracks), specular ocean sun-glint,
// coastal night-side cities, polar aurora, and a dark cratered lunar regolith horizon.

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
    sky: vec4f, // x = subsolar_lat_rad, y = subsolar_lon_rad, z = moon_phase_rad
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

@group(1) @binding(0) var earth_tex: texture_2d<f32>;
@group(1) @binding(1) var earth_smp: sampler;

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

// Live Earth illumination direction (complement of Moon's phase) + smooth pointer Sun
fn sun_dir(earth_c: vec2f, earth_r: f32) -> vec3f {
    let theta = u.sky.z;
    let d = u.sky.x;
    var s = normalize(vec3f(sin(-theta) * cos(d), sin(d), cos(theta) * cos(d)));
    if u.pointer_active > 0.01 {
        let px = (u.pointer.x - earth_c.x) / max(earth_r * 1.4, 1.0);
        let py = -(u.pointer.y - earth_c.y) / max(earth_r * 1.4, 1.0);
        let ptr_s = normalize(vec3f(clamp(px, -2.5, 2.5), clamp(py, -2.5, 2.5), 0.72));
        s = normalize(mix(s, ptr_s, u.pointer_active));
    }
    return s;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let px = 1.0 / max(u.scale, 1.0);

    let earth_r = min(w, h) * 0.21;
    let earth_c = vec2f(w * 0.80, h * 0.28);
    let sun = sun_dir(earth_c, earth_r);
    let half_v = normalize(sun + vec3f(0.0, 0.0, 1.0));
    // Face of Earth currently turned toward the Moon (matching TUI terra.ts)
    let centre_lon = u.sky.y + u.sky.z + t * 0.0025;

    // Gently domed lunar horizon curving down toward the sides (matching TUI terra.ts)
    let hx_norm = (in.pt.x - w * 0.55) / w;
    let ridge_n = sample_n(vec2f(in.pt.x / 420.0 + t * 0.004, 0.17), 1.2).r;
    let horizon_y = h * 0.835 + hx_norm * hx_norm * h * 0.18 + (ridge_n - 0.5) * 9.0;

    var col = canvas_lin;

    // Sparse faint stars above the lunar horizon
    if dark && in.pt.y < horizon_y {
        let cell = floor(in.pt / 28.0);
        let rnd = hash21(cell);
        if rnd > 0.935 {
            let sp = (cell + vec2f(hash21(cell + 19.1), hash21(cell + 43.7))) * 28.0;
            let sd = length(in.pt - sp);
            let tw = 0.60 + 0.40 * sin(t * (0.8 + rnd * 1.4) + rnd * 25.0);
            col += srgb_to_linear(vec3f(0.76, 0.82, 0.98)) * exp(-sd * sd * 2.2) * tw * 0.28;
        }
    }

    // 3D Earth + Rayleigh atmospheric scattering limb
    let rel = in.pt - earth_c;
    let r_norm = length(rel) / max(earth_r, 1.0);

    if r_norm > 0.96 && r_norm < 1.32 {
        let dir2 = normalize(rel + vec2f(1e-5));
        let sun_side = smoothstep(-0.35, 0.72, dot(vec3f(dir2.x, -dir2.y, 0.0), sun));
        let h_out = max(r_norm - 1.0, 0.0);
        let atmo = (exp(-h_out / 0.040) * 0.82 + exp(-h_out / 0.12) * 0.18) * (0.14 + 0.86 * sun_side);
        let air_c = select(
            srgb_to_linear(vec3f(0.26, 0.50, 0.90)),
            srgb_to_linear(vec3f(0.32, 0.60, 1.00)),
            dark,
        );
        if dark {
            col += air_c * atmo * 0.52;
        } else {
            col = mix(col, air_c, clamp(atmo * 0.24, 0.0, 0.30));
        }
    }

    let aa_r = max(px / max(earth_r, 1.0) * 1.4, 0.003);
    if r_norm < 1.0 + aa_r {
        let aa = smoothstep(1.0 + aa_r, 1.0 - aa_r, r_norm);
        let nx = rel.x / max(earth_r, 1.0);
        let ny = -rel.y / max(earth_r, 1.0); // +y north
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let n = vec3f(nx, ny, nz);

        let lat = asin(clamp(ny, -1.0, 1.0));
        let lon = atan2(nx, nz) + centre_lon;
        let lat_deg = lat * (180.0 / PI);
        let abs_lat_deg = abs(lat_deg);

        // Sample real Natural Earth 1:110m coastlines (R = land, G = coastal zone, B = interior)
        let uv_earth = vec2f(lon / TAU + 0.5, 0.5 - lat / PI);
        let e_mask = textureSampleLevel(earth_tex, earth_smp, uv_earth, 0.0);
        // Subtle organic coastline micro-detail strictly near the shoreline so real continents stay recognizable
        let micro = (sample_n(uv_earth * vec2f(18.0, 9.0), 0.2).r - 0.5) * 0.14;
        let land_val = e_mask.r + micro * (4.0 * e_mask.r * (1.0 - e_mask.r));
        let is_land = smoothstep(0.46, 0.56, land_val);
        let polar_ice = smoothstep(69.0, 76.0, abs_lat_deg) + smoothstep(-60.0, -67.0, lat_deg);
        let ice = clamp(polar_ice, 0.0, 1.0);

        // Biome colours matching TUI terra.ts: deep sapphire ocean, tropical/temperate green, Sahara/Arabia desert belts, polar ice
        let shelf = smoothstep(0.18, 0.48, e_mask.r);
        let ocean_c = mix(
            srgb_to_linear(vec3f(0.025, 0.095, 0.28)),
            srgb_to_linear(vec3f(0.045, 0.19, 0.42)),
            shelf * 0.7,
        );
        let biome_n = sample_n(uv_earth * vec2f(5.5, 3.0), 0.5).rg;
        let desert_belt = smoothstep(10.0, 20.0, abs_lat_deg)
            * (1.0 - smoothstep(30.0, 40.0, abs_lat_deg))
            * smoothstep(0.32, 0.62, biome_n.r);
        let tropical_c = srgb_to_linear(vec3f(0.09, 0.27, 0.09));
        let temperate_c = srgb_to_linear(vec3f(0.16, 0.30, 0.13));
        let tundra_c = srgb_to_linear(vec3f(0.28, 0.27, 0.22));
        var land_c = mix(tropical_c, temperate_c, smoothstep(12.0, 32.0, abs_lat_deg));
        land_c = mix(land_c, tundra_c, smoothstep(52.0, 66.0, abs_lat_deg));
        let desert_c = srgb_to_linear(vec3f(0.56, 0.46, 0.29));
        land_c = mix(land_c, desert_c, desert_belt);
        // Subtle relief modulation on land
        land_c *= (0.86 + 0.28 * biome_n.g);
        let ice_c = srgb_to_linear(vec3f(0.84, 0.88, 0.94));

        var surf = mix(ocean_c, land_c, is_land);
        surf = mix(surf, ice_c, ice);

        // Authentic latitude-banded clouds: ITCZ equatorial band + mid-latitude storm tracks, clearer over deserts
        let itcz = exp(-pow(lat_deg / 10.0, 2.0)) * 0.52;
        let storm = exp(-pow((abs_lat_deg - 52.0) / 13.0, 2.0)) * 0.62;
        let cloud_band = 0.24 + itcz + storm;
        let c_uv = uv_earth * vec2f(4.2, 2.4) + vec2f(t * 0.0022, 0.0);
        let cw = sample_n(c_uv * 0.55, 1.0).rg;
        let cn1 = sample_n(c_uv + (cw - 0.5) * 0.14, 0.6);
        let cn2 = sample_n(c_uv * 2.3 - vec2f(t * 0.003, 0.0), 0.3);
        let clouds = smoothstep(0.42, 0.78, cn1.r * cloud_band * 1.15 + cn2.b * 0.22) * 0.82;
        let cn_sh = sample_n(c_uv + (cw - 0.5) * 0.14 - vec2f(sun.x * 0.012, -sun.y * 0.008), 0.9);
        let cloud_sh = smoothstep(0.46, 0.80, cn_sh.r * cloud_band * 1.15) * (1.0 - clouds) * 0.24;
        surf *= (1.0 - cloud_sh);

        // Solar illumination + specular sun-glint on open water
        let ndotl = dot(n, sun);
        let day = smoothstep(-0.08, 0.24, ndotl);
        let diff = max(ndotl, 0.0);
        let twilight = exp(-pow((ndotl + 0.01) / 0.11, 2.0));
        let ocean_spec = pow(max(dot(n, half_v), 0.0), 54.0) * (1.0 - is_land) * (1.0 - clouds) * (1.0 - ice) * day;

        let cloud_c = srgb_to_linear(vec3f(0.92, 0.94, 0.97));
        let lit_surf = mix(surf, cloud_c, clouds * 0.72) * (0.02 + 1.02 * diff)
            + srgb_to_linear(vec3f(1.00, 0.90, 0.74)) * ocean_spec * 0.58
            + srgb_to_linear(vec3f(0.84, 0.38, 0.20)) * twilight * 0.025;

        // Thin Rayleigh blue atmosphere at the limb
        let fresnel = pow(max(1.0 - nz, 0.0), 3.2);
        let limb_air = srgb_to_linear(vec3f(0.30, 0.58, 1.00)) * fresnel * (0.10 + 0.90 * day) * 0.78;

        // Night hemisphere: golden coastal city clusters on real Natural Earth coastlines + polar aurora
        let night = 1.0 - smoothstep(-0.16, 0.05, ndotl);
        let city_n = sample_n(uv_earth * vec2f(28.0, 14.0), 0.0);
        let city_density = (e_mask.g * 1.55 + is_land * 0.28) * smoothstep(66.0, 56.0, abs_lat_deg);
        let cities = pow(max(city_n.a, 0.0), 7.2) * city_density * (1.0 - clouds * 0.75) * night;
        let city_col = srgb_to_linear(vec3f(1.00, 0.72, 0.36)) * cities * 2.0;

        let aur_band = exp(-pow((lat_deg - 68.0) / 5.5, 2.0)) + exp(-pow((lat_deg + 68.0) / 5.5, 2.0));
        let aur_w = sample_n(vec2f(lon * 1.8 + t * 0.08, lat * 4.0), 0.5).b;
        let aurora_col = srgb_to_linear(vec3f(0.24, 0.94, 0.56)) * aur_band * smoothstep(0.44, 0.85, aur_w) * night * 0.38;

        var planet = lit_surf + limb_air + city_col + aurora_col;
        if !dark {
            planet = max(planet, srgb_to_linear(vec3f(0.14, 0.20, 0.34)) * (1.0 - day) * 0.82 + limb_air * 0.55);
        }
        col = mix(col, planet, aa);
    }

    // Crisp, dark cratered lunar regolith horizon along the bottom (replacing wavy sand dunes)
    let h_aa_w = max(px * 1.3, 1.1);
    if in.pt.y >= horizon_y - h_aa_w {
        let h_aa = smoothstep(horizon_y - h_aa_w, horizon_y + h_aa_w, in.pt.y);
        let dy = max(in.pt.y - horizon_y, 0.5);
        let depth = (h * 0.20) / (dy + 26.0);
        let gx = (in.pt.x - w * 0.5) * depth * 0.0012 + t * 0.004;
        let gy = depth * 0.20;
        let lod = clamp(1.0 + depth * 0.75, 1.0, 4.4);

        let reg1 = sample_n(vec2f(gx * 1.4, gy * 1.4), lod);
        let reg2 = sample_n(vec2f(gx * 4.2, gy * 4.2), clamp(lod - 0.6, 0.2, 4.0));
        let reg_dx = sample_n(vec2f(gx * 1.4 + 0.018, gy * 1.4), lod).r - reg1.r;
        let reg_dy = sample_n(vec2f(gx * 1.4, gy * 1.4 + 0.018), lod).r - reg1.r;
        let ground_n = normalize(vec3f(-reg_dx * 2.2, 1.0, -reg_dy * 2.2));
        let relief_lit = clamp(0.46 + dot(ground_n, normalize(vec3f(sun.x, 0.52, 0.35))) * 0.54, 0.16, 0.96);
        let dust_grain = 0.88 + 0.24 * reg2.g;

        // Distinct perspective-foreshortened lunar craters with shadowed bowls & sunlit rims
        var crater_shade = 0.0;
        for (var ci = 0; ci < 9; ci++) {
            let cf = f32(ci);
            let cx = fract(0.08 + cf * 0.118 - t * 0.0018) * w;
            let cy = horizon_y + 18.0 + hash21(vec2f(cf, 3.1)) * max(h - horizon_y - 26.0, 16.0);
            let cr = 20.0 + hash21(vec2f(cf, 7.7)) * 46.0;
            let d_c = vec2f((in.pt.x - cx) / cr, (in.pt.y - cy) / (cr * 0.25));
            let r_c = length(d_c);
            if r_c < 1.35 {
                let rim = exp(-pow((r_c - 0.95) / 0.11, 2.0));
                let bowl = 1.0 - smoothstep(0.18, 0.90, r_c);
                let side = clamp(d_c.x * sun.x, -1.0, 1.0);
                crater_shade += rim * (0.14 + 0.22 * side) - bowl * (0.28 - 0.16 * side);
            }
        }

        // Restrained charcoal-slate lunar regolith matching TUI (never bright plastic grey)
        let lunar_base = select(
            srgb_to_linear(vec3f(0.76, 0.78, 0.82)),
            srgb_to_linear(vec3f(0.155, 0.160, 0.185)),
            dark,
        );
        let horizon_rim = exp(-dy / 2.8) * select(0.04, 0.06, dark);
        let lunar_col = lunar_base * dust_grain * clamp(relief_lit + crater_shade, 0.08, 1.12) + vec3f(horizon_rim);
        col = mix(col, lunar_col, h_aa);
    }

    return vec4f(col, 1.0);
}
