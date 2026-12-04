// Luna — the Moon seen from Earth orbit (Terra turned around).
// Pass 1 (sky): curving night-side Earth horizon glittering with golden city
// lights under a thin blue Rayleigh limb & green 557.7 nm airglow; above in
// the upper-right hangs the 3D Moon with real near-side maria (Procellarum,
// Imbrium, Serenitatis, Tranquillitatis, Crisium...), Tycho & Copernicus rays,
// fine crater relief, earthshine on the unlit side, and pointer-driven phases.
// Pass 2 (ribbon meshes): 5 layered triangle-strip folded aurora curtain meshes
// rising above Earth's curved horizon in emerald-green -> teal -> violet emission.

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
};

@group(0) @binding(0) var<uniform> u: SceneUniforms;
@group(0) @binding(1) var noise_tex: texture_2d<f32>;
@group(0) @binding(2) var smp_repeat: sampler;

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
    return h * 0.855 + hx * hx * h * 0.22;
}

fn unit_latlon(lat_deg: f32, lon_deg: f32) -> vec3f {
    let la = lat_deg * DEG;
    let lo = lon_deg * DEG;
    return vec3f(cos(la) * sin(lo), sin(la), cos(la) * cos(lo));
}

// Authentic near-side lunar albedo: 11 major maria + Tycho & Copernicus bright rayed craters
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
    let craters = sample_n(vec2f(n.x * 8.5 + 0.1, n.y * 8.5 + 0.4), 0.0).g;
    let mottle = 0.84 + 0.28 * micro.r + (craters - 0.5) * 0.12;

    let highland = srgb_to_linear(vec3f(0.72, 0.70, 0.66));
    let mare_c   = srgb_to_linear(vec3f(0.28, 0.29, 0.32));
    var col = mix(highland, mare_c, mare) * mottle;

    // Bright young rayed craters: Tycho (-43.3, -11.4) and Copernicus (9.6, -20.1)
    let tycho = unit_latlon(-43.3, -11.4);
    let ct = dot(n, tycho);
    let dt = acos(clamp(ct, -1.0, 1.0));
    let t_core = smoothstep(0.040, 0.014, dt) * 0.55;
    let t_dir = n - tycho * ct;
    let t_bear = atan2(t_dir.y, t_dir.x) / TAU;
    let t_ray = smoothstep(0.56, 0.86, sample_n(vec2f(t_bear * 5.0, 0.33), 0.2).b)
        * max(0.0, 1.0 - dt / 0.95) * smoothstep(0.015, 0.06, dt) * 0.26;

    let cop = unit_latlon(9.6, -20.1);
    let cc = dot(n, cop);
    let dc = acos(clamp(cc, -1.0, 1.0));
    let c_core = smoothstep(0.042, 0.016, dc) * 0.48;
    let c_dir = n - cop * cc;
    let c_bear = atan2(c_dir.y, c_dir.x) / TAU;
    let c_ray = smoothstep(0.58, 0.86, sample_n(vec2f(c_bear * 4.5, 0.71), 0.2).b)
        * max(0.0, 1.0 - dc / 0.48) * smoothstep(0.015, 0.05, dc) * 0.22;

    col += srgb_to_linear(vec3f(0.95, 0.94, 0.90)) * (t_core + t_ray + c_core + c_ray);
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

    let horiz = earth_horizon_y(in.pt.x, w, h);
    let alt = horiz - in.pt.y; // > 0 above Earth's horizon

    var col = canvas_lin;

    // Quiet stars above Earth's night limb
    if dark && alt > 6.0 {
        let cell = floor(in.pt / 24.0);
        let rnd = hash21(cell);
        if rnd > 0.915 {
            let sp = (cell + vec2f(hash21(cell + 13.7), hash21(cell + 37.9))) * 24.0;
            let sd = length(in.pt - sp);
            let tw = 0.55 + 0.45 * sin(t * (1.0 + rnd * 1.8) + rnd * 24.0);
            col += vec3f(0.76, 0.84, 1.0) * exp(-sd * sd * 2.0) * tw * 0.36;
        }
    }

    // Thin blue Rayleigh atmosphere + faint green 557.7 nm airglow hugging Earth's horizon
    if alt > -3.0 && alt < 110.0 {
        let h_pos = max(alt, 0.0);
        let blue_limb = exp(-h_pos / 11.0) * 0.72 + exp(-h_pos / 34.0) * 0.16;
        let airglow = exp(-pow((h_pos - 22.0) / 5.5, 2.0)) * 0.32;
        let air_c = select(srgb_to_linear(vec3f(0.24, 0.48, 0.86)), srgb_to_linear(vec3f(0.26, 0.56, 1.00)), dark);
        let ag_c  = select(srgb_to_linear(vec3f(0.16, 0.62, 0.44)), srgb_to_linear(vec3f(0.28, 0.88, 0.52)), dark);
        if dark {
            col += air_c * blue_limb * 0.58 + ag_c * airglow * 0.52;
        } else {
            col = mix(col, air_c, clamp(blue_limb * 0.20, 0.0, 0.24));
            col = mix(col, ag_c, clamp(airglow * 0.14, 0.0, 0.16));
        }
    }

    // 3D Moon in the upper-right with authentic maria, Tycho rays, earthshine & pointer phases
    let moon_r = min(w, h) * 0.195;
    let moon_c = vec2f(w * 0.82, h * 0.26);
    let mrel = in.pt - moon_c;
    let mr = length(mrel) / max(moon_r, 1.0);

    // Subtle moonlight halo around the Moon
    if mr > 0.96 && mr < 1.8 {
        let mh = exp(-(mr - 1.0) * 4.5) * 0.14;
        let mc = select(srgb_to_linear(vec3f(0.62, 0.68, 0.80)), srgb_to_linear(vec3f(0.68, 0.76, 0.94)), dark);
        if dark {
            col += mc * mh;
        } else {
            col = mix(col, mc, mh * 0.45);
        }
    }

    if mr < 1.006 {
        let aa = smoothstep(1.005, 0.994, mr);
        let nx = mrel.x / max(moon_r, 1.0);
        let ny = -mrel.y / max(moon_r, 1.0);
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
        let n = vec3f(nx, ny, nz);

        // Phase angle: waxing gibbous by default, thin silver crescent for variant 11, or pointer-driven
        let is_crescent = i32(round(u.variant)) == 11;
        var sun = select(
            normalize(vec3f(0.76, 0.22, 0.60)),   // waxing gibbous
            normalize(vec3f(0.86, 0.18, -0.48)),  // dramatic crescent
            is_crescent,
        );
        if u.pointer_active > 0.5 {
            let px = (u.pointer.x - moon_c.x) / max(moon_r * 1.5, 1.0);
            let py = -(u.pointer.y - moon_c.y) / max(moon_r * 1.5, 1.0);
            sun = normalize(vec3f(clamp(px, -2.5, 2.5), clamp(py, -2.5, 2.5), 0.45));
        }

        let alb = lunar_albedo(n);
        // Lommel-Seeliger-like lunar regolith diffuse (flatter near full, crisp terminator)
        let ndotl = max(dot(n, sun), 0.0);
        let lommel = ndotl / max(ndotl + nz * 0.65, 0.15);
        let lit = smoothstep(0.0, 0.16, ndotl) * (0.25 + 0.85 * lommel);

        // Cool blue-silver earthshine softly illuminating the dark side
        let earthshine_amt = select(0.11, 0.19, is_crescent);
        let earthshine = srgb_to_linear(vec3f(0.45, 0.58, 0.84)) * earthshine_amt * (0.6 + 0.4 * nz);

        var moon_c_lin = alb * (lit * select(0.95, 1.18, dark)) + alb * earthshine;
        if !dark {
            // Crisp lunar slate contrast on pure white canvas
            moon_c_lin = mix(srgb_to_linear(vec3f(0.24, 0.28, 0.36)) * (0.65 + 0.35 * alb.r), alb * 1.05, smoothstep(0.0, 0.20, ndotl));
        }
        col = mix(col, moon_c_lin, aa);
    }

    // Curving night-side Earth along the bottom with glittering golden city webs
    if alt <= 2.0 {
        let e_aa = smoothstep(2.0, -1.2, alt);
        let dy = max(-alt, 0.0);
        let depth = (h * 0.24) / (dy + 42.0);
        let gx = (in.pt.x - w * 0.5) * depth * 0.0018 + t * 0.005;
        let gy = depth * 0.26;
        let lod = clamp(0.8 + depth * 0.6, 0.8, 3.8);

        let land_n = sample_n(vec2f(gx * 0.8, gy * 0.8), lod).r;
        let city_n = sample_n(vec2f(gx * 5.2, gy * 5.2), clamp(lod - 0.5, 0.0, 2.5));
        let cities = pow(max(city_n.a, 0.0), 6.2) * smoothstep(0.42, 0.68, land_n) * smoothstep(0.0, 18.0, dy);
        let limb_blue = exp(-dy / 16.0);

        var earth_col: vec3f;
        if dark {
            earth_col = srgb_to_linear(vec3f(0.03, 0.05, 0.11))
                + srgb_to_linear(vec3f(0.18, 0.42, 0.84)) * limb_blue * 0.28
                + srgb_to_linear(vec3f(1.00, 0.72, 0.32)) * cities * 2.4;
        } else {
            earth_col = srgb_to_linear(vec3f(0.32, 0.40, 0.54))
                + srgb_to_linear(vec3f(0.28, 0.54, 0.90)) * limb_blue * 0.34
                + srgb_to_linear(vec3f(1.00, 0.80, 0.42)) * cities * 1.4;
        }
        col = mix(col, earth_col, e_aa);
    }

    return vec4f(col, 1.0);
}

// ---------- Pass 2: Real 3D-folded Aurora Curtain Ribbon Meshes ----------
// Each ribbon instance is a triangle strip of SEGMENTS quads (SEGMENTS * 6 vertices)
// curving along Earth's magnetic horizon and undulating organically in space.

const SEGMENTS: u32 = 96u;

struct RibbonOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,        // x: along ribbon 0..1, y: 0=bottom bright edge..1=top fade
    @location(1) fold: f32,        // viewing-angle optical thickening where curtain folds edge-on
    @location(2) @interpolate(flat) layer: u32,
};

fn ribbon_point(s: f32, layer: u32, w: f32, h: f32, t: f32) -> vec3f {
    let lf = f32(layer);
    // Horizontal span curving across the horizon with organic sinusoidal magnetic folds
    let span_start = -0.06 + lf * 0.05;
    let span_end   = 1.06 - lf * 0.03;
    let base_x = mix(span_start, span_end, s) * w;
    let fold_x = sin(s * (5.2 + lf * 1.4) + t * (0.22 + lf * 0.05) + lf * 2.1) * (34.0 + lf * 8.0)
        + sin(s * 11.5 - t * 0.34 + lf * 1.3) * 14.0;
    let x = base_x + fold_x;

    // Base altitude hugs Earth's curved horizon, lifting gracefully on waves
    let horiz = earth_horizon_y(x, w, h);
    let base_alt = 18.0 + lf * 16.0
        + sin(s * (4.0 + lf * 0.9) - t * 0.19 + lf * 1.7) * 20.0
        + cos(s * 8.5 + t * 0.28 + lf) * 9.0;
    let y = horiz - base_alt;

    // Curtain height (taller when aurora variant is active)
    let boost = select(1.0, 1.45, i32(round(u.variant)) == 10);
    let height = (78.0 + lf * 26.0 + sin(s * 6.0 + t * 0.3 + lf) * 22.0) * boost;
    return vec3f(x, y, height);
}

@vertex fn vs_aurora(@builtin(vertex_index) vi: u32, @builtin(instance_index) layer: u32) -> RibbonOut {
    let quad_idx = vi / 6u;
    let corner = vi % 6u;
    // 2 triangles per segment: (0,0)-(0,1)-(1,0), (1,0)-(0,1)-(1,1)
    let c_x = array<u32, 6>(0u, 0u, 1u, 1u, 0u, 1u)[corner];
    let c_y = array<f32, 6>(0.0, 1.0, 0.0, 0.0, 1.0, 1.0)[corner];

    let s = f32(quad_idx + c_x) / f32(SEGMENTS);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let t = u.time;

    let pt = ribbon_point(s, layer, w, h, t);
    let pt_next = ribbon_point(min(s + 0.01, 1.0), layer, w, h, t);
    // Where the folded ribbon turns edge-on (`dx` small), optical thickness spikes (real aurora physics!)
    let dx = abs(pt_next.x - pt.x);
    let fold = clamp(18.0 / max(dx + 6.0, 6.0), 0.35, 2.2);

    // Slight upper-curtain magnetic tilt radiating away from center
    let tilt_x = (pt.x - w * 0.5) * 0.06 * c_y;
    let world = vec2f(pt.x + tilt_x, pt.y - pt.z * c_y);
    let ndc = vec2f(world.x / w * 2.0 - 1.0, 1.0 - world.y / h * 2.0);
    return RibbonOut(vec4f(ndc, 0.0, 1.0), vec2f(s, c_y), fold, layer);
}

@fragment fn fs_aurora(in: RibbonOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let lf = f32(in.layer);
    let s = in.uv.x;
    let v = in.uv.y; // 0 = bright lower oxygen edge, 1 = sheer upper violet fade
    let t = u.time;

    // Fine vertical magnetic-field-aligned curtains shimmering along the ribbon
    let rays1 = sample_n(vec2f(s * 6.5 + t * 0.025 + lf * 0.31, v * 0.25 - t * 0.04), 0.4).b;
    let rays2 = sample_n(vec2f(s * 16.0 - t * 0.04 + lf * 0.73, v * 0.35), 0.2).r;
    let shimmer = (0.35 + 0.85 * smoothstep(0.25, 0.88, rays1)) * (0.55 + 0.65 * rays2);

    // Crisp luminous lower boundary -> soft exponential vertical decay
    let vert = smoothstep(0.0, 0.14, v) * pow(max(1.0 - v, 0.0), 1.85);
    let ends = smoothstep(0.0, 0.10, s) * smoothstep(1.0, 0.90, s);
    let intensity = vert * ends * shimmer * in.fold;

    // Authentic atmospheric emission spectrum by altitude:
    // 557.7 nm emerald-green base -> cyan-teal mid -> 427.8/630 nm violet-magenta upper rays
    let green  = srgb_to_linear(vec3f(0.18, 0.96, 0.56));
    let teal   = srgb_to_linear(vec3f(0.14, 0.78, 0.86));
    let violet = srgb_to_linear(vec3f(0.62, 0.26, 0.94));

    var tint = mix(green, teal, smoothstep(0.12, 0.48, v));
    tint = mix(tint, violet, smoothstep(0.42, 0.88, v));

    let boost = select(0.42, 0.62, i32(round(u.variant)) == 10);
    if dark {
        let rgb = tint * intensity * boost;
        return vec4f(rgb, clamp(intensity * 0.45, 0.0, 1.0));
    } else {
        // Luminous translucent watercolor aurora veil on light theme
        let l_tint = mix(
            srgb_to_linear(vec3f(0.05, 0.62, 0.46)),
            srgb_to_linear(vec3f(0.46, 0.22, 0.76)),
            smoothstep(0.18, 0.82, v),
        );
        let a = clamp(intensity * boost * 0.68, 0.0, 0.62);
        return vec4f(l_tint * a, a);
    }
}
