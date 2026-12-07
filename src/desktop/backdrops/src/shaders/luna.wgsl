// Luna — the Moon seen from Earth orbit (Terra turned around, faithful to TUI luna.ts).
// Pass 1 (sky): curving night-side Earth horizon sampling the real Natural Earth coastline
// texture for clustered golden cities (no radial stripes!) under a thin blue Rayleigh limb &
// green 557.7 nm airglow; above in the upper-right hangs the 3D Moon in tonight's real phase
// (u.sky.z) with 11 authentic near-side maria, Tycho & Copernicus rays, and blue-silver earthshine.
// Pass 2 (aurora): restrained, delicate folded aurora curtain ribbons hugging the Earth limb
// cleanly below the Recent list.

struct SceneUniforms {
    size: vec2f,
    time: f32,
    dark: f32,
    quality: f32,
    variant: f32, // 10 = intense aurora, 11 = dramatic crescent with earthshine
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
const DEG: f32 = 0.0174532925;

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

fn earth_horizon_y(x: f32, w: f32, h: f32) -> f32 {
    let hx = (x - w * 0.50) / max(w, 1.0);
    return h * 0.865 + hx * hx * h * 0.20;
}

fn unit_latlon(lat_deg: f32, lon_deg: f32) -> vec3f {
    let la = lat_deg * DEG;
    let lo = lon_deg * DEG;
    return vec3f(cos(la) * sin(lo), sin(la), cos(la) * cos(lo));
}

// Authentic near-side lunar albedo: 11 major maria + subtle Tycho & Copernicus bright rayed craters
fn lunar_albedo(n: vec3f) -> vec3f {
    let m_lat = array<f32, 11>(20.0, 3.0, 33.0, 28.0, 8.0, 17.0, -8.0, -21.0, -24.0, 56.0, 13.0);
    let m_lon = array<f32, 11>(-50.0, -58.0, -16.0, 17.0, 31.0, 59.0, 51.0, -17.0, -39.0, 2.0, 4.0);
    let m_rad = array<f32, 11>(18.0, 14.0, 16.0, 10.0, 12.0, 7.5, 8.5, 9.5, 6.5, 8.0, 5.0);

    let shore_n = (sample_n(vec2f(n.x * 1.4 + 0.2, n.y * 1.4 + 0.5), 0.7).r - 0.5) * 0.065;
    var mare = 0.0;
    for (var i = 0; i < 11; i++) {
        let mv = unit_latlon(m_lat[i], m_lon[i]);
        let c = dot(n, mv) + shore_n;
        let cos_r = cos(m_rad[i] * 1.32 * DEG);
        mare = max(mare, smoothstep(cos_r - 0.025, cos_r + 0.020, c));
    }

    let micro = sample_n(vec2f(n.x * 3.8 + 0.3, n.y * 3.8 + n.z * 1.2), 0.3);
    let craters = sample_n(vec2f(n.x * 9.0 + 0.1, n.y * 9.0 + 0.4), 0.0).g;
    let mottle = 0.85 + 0.26 * micro.r + (craters - 0.5) * 0.14;

    let highland = srgb_to_linear(vec3f(0.66, 0.65, 0.62));
    let mare_c   = srgb_to_linear(vec3f(0.24, 0.25, 0.28));
    var col = mix(highland, mare_c, mare) * mottle;

    // Subtle Tycho (-43.3, -11.4) and Copernicus (9.6, -20.1) ejecta rays
    let tycho = unit_latlon(-43.3, -11.4);
    let ct = dot(n, tycho);
    let dt = acos(clamp(ct, -1.0, 1.0));
    let t_core = smoothstep(0.036, 0.012, dt) * 0.36;
    let t_dir = n - tycho * ct;
    let t_bear = atan2(t_dir.y, t_dir.x) / TAU;
    let t_ray = smoothstep(0.58, 0.88, sample_n(vec2f(t_bear * 5.0, 0.33), 0.2).b)
        * max(0.0, 1.0 - dt / 0.88) * smoothstep(0.015, 0.06, dt) * 0.15;

    let cop = unit_latlon(9.6, -20.1);
    let cc = dot(n, cop);
    let dc = acos(clamp(cc, -1.0, 1.0));
    let c_core = smoothstep(0.036, 0.014, dc) * 0.30;
    let c_dir = n - cop * cc;
    let c_bear = atan2(c_dir.y, c_dir.x) / TAU;
    let c_ray = smoothstep(0.60, 0.88, sample_n(vec2f(c_bear * 4.5, 0.71), 0.2).b)
        * max(0.0, 1.0 - dc / 0.44) * smoothstep(0.015, 0.05, dc) * 0.12;

    col += srgb_to_linear(vec3f(0.90, 0.89, 0.86)) * (t_core + t_ray + c_core + c_ray);
    return col;
}

struct SkyOut {
    @builtin(position) clip: vec4f,
    @location(0) pt: vec2f,
};

@vertex fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyOut {
    let tri = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    let pos = tri[vi];
    let uv = vec2f(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return SkyOut(vec4f(pos, 0.0, 1.0), uv * u.size);
}

@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;
    let px = 1.0 / max(u.scale, 1.0);

    let horiz = earth_horizon_y(in.pt.x, w, h);
    let alt = horiz - in.pt.y; // > 0 above Earth's horizon

    var col = canvas_lin;

    // Quiet stars above Earth's night limb
    if dark && alt > 6.0 {
        let cell = floor(in.pt / 26.0);
        let rnd = hash21(cell);
        if rnd > 0.925 {
            let sp = (cell + vec2f(hash21(cell + 13.7), hash21(cell + 37.9))) * 26.0;
            let sd = length(in.pt - sp);
            let tw = 0.58 + 0.42 * sin(t * (0.9 + rnd * 1.6) + rnd * 24.0);
            col += srgb_to_linear(vec3f(0.76, 0.84, 1.0)) * exp(-sd * sd * 2.2) * tw * 0.30;
        }
    }

    // Thin blue Rayleigh atmosphere + delicate green 557.7 nm airglow hugging Earth's curved limb
    if alt > -3.0 && alt < 88.0 {
        let h_pos = max(alt, 0.0);
        let blue_limb = exp(-h_pos / 9.5) * 0.58 + exp(-h_pos / 28.0) * 0.12;
        let airglow = exp(-pow((h_pos - 18.0) / 4.8, 2.0)) * 0.24;
        let air_c = select(srgb_to_linear(vec3f(0.24, 0.48, 0.86)), srgb_to_linear(vec3f(0.24, 0.52, 0.96)), dark);
        let ag_c  = select(srgb_to_linear(vec3f(0.16, 0.62, 0.44)), srgb_to_linear(vec3f(0.24, 0.84, 0.48)), dark);
        if dark {
            col += air_c * blue_limb * 0.46 + ag_c * airglow * 0.38;
        } else {
            col = mix(col, air_c, clamp(blue_limb * 0.18, 0.0, 0.22));
            col = mix(col, ag_c, clamp(airglow * 0.12, 0.0, 0.14));
        }
    }

    // 3D Moon in the upper-right in tonight's REAL phase (from u.sky.z)
    let moon_r = min(w, h) * 0.185;
    let moon_c = vec2f(w * 0.80, h * 0.27);
    let mrel = in.pt - moon_c;
    let mr = length(mrel) / max(moon_r, 1.0);

    // Whisper-soft moonlight halo
    if mr > 0.96 && mr < 1.65 {
        let mh = exp(-(mr - 1.0) * 5.0) * 0.09;
        let mc = select(srgb_to_linear(vec3f(0.62, 0.68, 0.80)), srgb_to_linear(vec3f(0.68, 0.76, 0.94)), dark);
        if dark {
            col += mc * mh;
        } else {
            col = mix(col, mc, mh * 0.40);
        }
    }

    let aa_m = max(px / max(moon_r, 1.0) * 1.4, 0.003);
    if mr < 1.0 + aa_m {
        let aa = smoothstep(1.0 + aa_m, 1.0 - aa_m, mr);
        let nx = mrel.x / max(moon_r, 1.0);
        let ny = -mrel.y / max(moon_r, 1.0);
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let n = vec3f(nx, ny, nz);

        // Live phase angle from u.sky.z (0=new, pi/2=first quarter, pi=full, 3pi/2=last quarter)
        let is_crescent = i32(round(u.variant)) == 11;
        let phase = select(u.sky.z, 0.92, is_crescent);
        var sun = normalize(vec3f(sin(phase), 0.14 * sin(phase * 0.5), -cos(phase)));
        if u.pointer_active > 0.01 {
            let px_p = (u.pointer.x - moon_c.x) / max(moon_r * 1.5, 1.0);
            let py_p = -(u.pointer.y - moon_c.y) / max(moon_r * 1.5, 1.0);
            let ptr_s = normalize(vec3f(clamp(px_p, -2.5, 2.5), clamp(py_p, -2.5, 2.5), 0.45));
            sun = normalize(mix(sun, ptr_s, u.pointer_active));
        }

        let alb = lunar_albedo(n);
        let ndotl = max(dot(n, sun), 0.0);
        let lommel = ndotl / max(ndotl + nz * 0.68, 0.16);
        let lit = smoothstep(0.0, 0.14, ndotl) * (0.22 + 0.84 * lommel);

        // Earthshine is naturally stronger around new Moon (when Earth seen from the Moon is nearly full)
        let earth_fullness = 0.5 + 0.5 * cos(phase);
        let earthshine_amt = 0.075 + 0.095 * earth_fullness;
        let earthshine = srgb_to_linear(vec3f(0.45, 0.58, 0.84)) * earthshine_amt * (0.65 + 0.35 * nz);

        var moon_c_lin = alb * (lit * select(0.92, 0.96, dark)) + alb * earthshine;
        if !dark {
            moon_c_lin = mix(srgb_to_linear(vec3f(0.24, 0.28, 0.36)) * (0.65 + 0.35 * alb.r), alb * 1.02, smoothstep(0.0, 0.20, ndotl));
        }
        col = mix(col, moon_c_lin, aa);
    }

    // Curving night-side Earth along the bottom with realistic fine ISS pinpoint city clusters
    // on real Natural Earth land & coastlines (zero radial stripes, zero big oval dots!)
    let e_aa_w = max(px * 1.3, 1.1);
    if alt <= e_aa_w {
        let e_aa = smoothstep(e_aa_w, -e_aa_w, alt);
        let dy = max(-alt, 0.0);
        // Map lower curve to an orbital patch of Earth (~52° lon span, ~24° lat span)
        let nx_e = (in.pt.x - w * 0.5) / max(w, 1.0);
        let ny_e = dy / max(h * 0.22, 1.0);
        let lon_deg = (u.sky.y * (180.0 / PI)) + 180.0 + nx_e * 56.0 + t * 0.14;
        let lat_deg = clamp(46.0 - ny_e * 22.0, -70.0, 75.0);
        let uv_e = vec2f(lon_deg / 360.0 + 0.5, 0.5 - lat_deg / 180.0);
        let e_mask = textureSampleLevel(earth_tex, earth_smp, uv_e, 0.0);

        // Two scales of organic clustered ISS city pinpoints with realistic dark rural pockets
        let map_p = vec2f(in.pt.x + t * 2.2, in.pt.y) / max(min(w, h) / 900.0, 0.55);
        let cluster_n = sample_n(uv_e * vec2f(11.0, 5.5), 0.5).rg;
        let fine_n = sample_n(uv_e * vec2f(24.0, 12.0), 0.2).r;
        let land_w = clamp(e_mask.g * 1.45 + e_mask.r * 0.38, 0.0, 1.0) * smoothstep(0.24, 0.64, e_mask.r);
        let metro_env = smoothstep(0.46, 0.82, cluster_n.r * 0.72 + fine_n * 0.28) * land_w;

        // Layer 1: primary metropolitan clusters (fine 11 pt cells)
        let g1 = map_p / 11.0;
        let c1 = floor(g1);
        let f1 = fract(g1) - 0.5;
        let r1 = hash21(c1);
        let j1 = (vec2f(hash21(c1 + 11.3), hash21(c1 + 37.9)) - 0.5) * 0.68;
        let d1 = length(f1 - j1);
        let tw1 = 0.78 + 0.22 * sin(t * 2.0 + r1 * 30.0);
        let has1 = smoothstep(0.72, 0.94, r1 + metro_env * 0.56) * step(0.18, metro_env);
        let pt1 = exp(-(d1 * d1) / 0.022) * has1 * tw1;

        // Layer 2: dense sparkling town/corridor dust (5.5 pt cells)
        let g2 = map_p / 5.5;
        let c2 = floor(g2);
        let f2 = fract(g2) - 0.5;
        let r2 = hash21(c2 + 73.1);
        let j2 = (vec2f(hash21(c2 + 23.7), hash21(c2 + 59.3)) - 0.5) * 0.72;
        let d2 = length(f2 - j2);
        let has2 = smoothstep(0.78, 0.96, r2 + metro_env * 0.48) * step(0.22, metro_env);
        let pt2 = exp(-(d2 * d2) / 0.026) * has2 * 0.62;

        let limb_fade = smoothstep(0.0, 12.0, dy);
        let city_pts = (pt1 + pt2) * limb_fade;
        let urban_haze = smoothstep(0.56, 0.90, cluster_n.r) * land_w * smoothstep(0.0, 16.0, dy) * 0.14;
        let limb_blue = exp(-dy / 14.0);

        var earth_col: vec3f;
        if dark {
            earth_col = srgb_to_linear(vec3f(0.022, 0.038, 0.088))
                + srgb_to_linear(vec3f(0.16, 0.36, 0.76)) * limb_blue * 0.24
                + srgb_to_linear(vec3f(1.00, 0.76, 0.38)) * (city_pts * 0.95 + urban_haze * 0.30);
        } else {
            earth_col = srgb_to_linear(vec3f(0.32, 0.40, 0.54))
                + srgb_to_linear(vec3f(0.28, 0.54, 0.90)) * limb_blue * 0.30
                + srgb_to_linear(vec3f(1.00, 0.80, 0.44)) * (city_pts * 0.72 + urban_haze * 0.22);
        }
        col = mix(col, earth_col, e_aa);
    }

    return vec4f(col, 1.0);
}

// ---------- Pass 2: Restrained 3D-folded Aurora Curtain Ribbon Meshes ----------
// Hugs Earth's curved horizon delicately so Recent rows above stay 100% crisp.

const SEGMENTS: u32 = 96u;

struct RibbonOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) fold: f32,
    @location(2) @interpolate(flat) layer: u32,
};

fn ribbon_point(s: f32, layer: u32, w: f32, h: f32, t: f32) -> vec3f {
    let lf = f32(layer);
    let span_start = -0.04 + lf * 0.06;
    let span_end   = 1.04 - lf * 0.04;
    let base_x = mix(span_start, span_end, s) * w;
    let fold_x = sin(s * (4.8 + lf * 1.3) + t * (0.18 + lf * 0.04) + lf * 2.1) * (28.0 + lf * 7.0)
        + sin(s * 10.2 - t * 0.28 + lf * 1.3) * 11.0;
    let x = base_x + fold_x;

    let horiz = earth_horizon_y(x, w, h);
    let base_alt = 10.0 + lf * 10.0
        + sin(s * (3.8 + lf * 0.8) - t * 0.16 + lf * 1.7) * 12.0
        + cos(s * 7.5 + t * 0.22 + lf) * 6.0;
    let y = horiz - base_alt;

    // Compact, graceful curtain height hugging the horizon well clear of Recent rows
    let boost = select(1.0, 1.55, i32(round(u.variant)) == 10);
    let height = (40.0 + lf * 14.0 + sin(s * 5.5 + t * 0.24 + lf) * 12.0) * boost;
    return vec3f(x, y, height);
}

@vertex fn vs_aurora(@builtin(vertex_index) vi: u32, @builtin(instance_index) layer: u32) -> RibbonOut {
    let quad_idx = vi / 6u;
    let corner = vi % 6u;
    let c_x = array<u32, 6>(0u, 0u, 1u, 1u, 0u, 1u)[corner];
    let c_y = array<f32, 6>(0.0, 1.0, 0.0, 0.0, 1.0, 1.0)[corner];

    let s = f32(quad_idx + c_x) / f32(SEGMENTS);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;

    let pt = ribbon_point(s, layer, w, h, t);
    let pt_next = ribbon_point(min(s + 0.01, 1.0), layer, w, h, t);
    let dx = abs(pt_next.x - pt.x);
    let fold = clamp(16.0 / max(dx + 6.0, 6.0), 0.35, 1.9);

    let tilt_x = (pt.x - w * 0.5) * 0.05 * c_y;
    let world = vec2f(pt.x + tilt_x, pt.y - pt.z * c_y);
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return RibbonOut(vec4f(ndc, 0.0, 1.0), vec2f(s, c_y), fold, layer);
}

@fragment fn fs_aurora(in: RibbonOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let lf = f32(in.layer);
    let s = in.uv.x;
    let v = in.uv.y;
    let t = u.time;

    let rays1 = sample_n(vec2f(s * 6.5 + t * 0.022 + lf * 0.31, v * 0.25 - t * 0.035), 0.5).b;
    let rays2 = sample_n(vec2f(s * 15.0 - t * 0.035 + lf * 0.73, v * 0.35), 0.3).r;
    let shimmer = (0.35 + 0.80 * smoothstep(0.28, 0.88, rays1)) * (0.55 + 0.60 * rays2);

    let vert = smoothstep(0.0, 0.16, v) * pow(max(1.0 - v, 0.0), 2.1);
    let ends = smoothstep(0.0, 0.12, s) * smoothstep(1.0, 0.88, s);
    let intensity = vert * ends * shimmer * in.fold;

    let green  = srgb_to_linear(vec3f(0.18, 0.90, 0.54));
    let teal   = srgb_to_linear(vec3f(0.14, 0.72, 0.82));
    let violet = srgb_to_linear(vec3f(0.56, 0.26, 0.88));

    var tint = mix(green, teal, smoothstep(0.14, 0.50, v));
    tint = mix(tint, violet, smoothstep(0.46, 0.88, v));

    // Restrained atmospheric emission (luminous without blowing out text above)
    let boost = select(0.22, 0.42, i32(round(u.variant)) == 10);
    if dark {
        let rgb = tint * intensity * boost;
        return vec4f(rgb, clamp(intensity * 0.35, 0.0, 1.0));
    } else {
        let l_tint = mix(
            srgb_to_linear(vec3f(0.05, 0.58, 0.44)),
            srgb_to_linear(vec3f(0.44, 0.22, 0.72)),
            smoothstep(0.18, 0.82, v),
        );
        let a = clamp(intensity * boost * 0.85, 0.0, 0.45);
        return vec4f(l_tint * a, a);
    }
}
