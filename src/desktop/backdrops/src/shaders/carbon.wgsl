// Carbon (C, Z=6) — architectural sp2 graphene honeycomb lattice and a floating
// 3D ray-traced brilliant-cut diamond crystal. Sweeping caustic beams (and the
// pointer inspection light) catch graphene bond edges and carbon vertices in
// silver-white specular glints and prismatic dispersion, while the rotating
// 17-facet convex diamond polyhedron traces front-face Fresnel reflections,
// bevelled facet edges, internal pavilion reflections, and R/G/B Cauchy fire.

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

// Spectral prism rainbow lookup for diamond dispersion (t in 0..1)
fn prism_color(t: f32) -> vec3f {
    let r = 0.5 + 0.5 * cos(TAU * (t + 0.00));
    let g = 0.5 + 0.5 * cos(TAU * (t + 0.33));
    let b = 0.5 + 0.5 * cos(TAU * (t + 0.67));
    return srgb_to_linear(vec3f(0.18 + 0.82 * r, 0.22 + 0.78 * g, 0.26 + 0.74 * b));
}

// Hexagonal graphene lattice SDF: returns vec4f(edge_dist, vertex_dist, cell_x, cell_y)
fn hex_lattice(p_in: vec2f, scale: f32) -> vec4f {
    let r = vec2f(1.0, 1.7320508);
    let h = r * 0.5;
    let p = p_in / scale;

    let a = p - r * floor(p / r + 0.5);
    let b = (p - h) - r * floor((p - h) / r + 0.5);

    let gv = select(b, a, dot(a, a) < dot(b, b));
    let id = p - gv;

    let ag = abs(gv);
    // Distance from hex center to boundary (circumradius = 1/sqrt(3) = 0.57735, apothem = 0.5)
    let hex_d = max(dot(ag, normalize(r)), ag.x);
    let edge_dist = abs(0.5 - hex_d) * scale;

    // Nearest carbon atom vertex (6 corners of the hexagon at distance 1/sqrt(3))
    // In folded first quadrant, vertices sit at (0.5, 0.288675) and (0.0, 0.57735)
    let d_v1 = length(ag - vec2f(0.5, 0.28867513));
    let d_v2 = length(ag - vec2f(0.0, 0.57735027));
    let vert_dist = min(d_v1, d_v2) * scale;

    return vec4f(edge_dist, vert_dist, id.x, id.y);
}

// 3D rotation helper (yaw around Y, pitch around X, slight roll around Z)
fn rot_diamond(v: vec3f, yaw: f32, pitch: f32, roll: f32) -> vec3f {
    // Roll Z
    let cr = cos(roll);
    let sr = sin(roll);
    let v1 = vec3f(v.x * cr - v.y * sr, v.x * sr + v.y * cr, v.z);
    // Pitch X
    let cp = cos(pitch);
    let sp = sin(pitch);
    let v2 = vec3f(v1.x, v1.y * cp - v1.z * sp, v1.y * sp + v1.z * cp);
    // Yaw Y
    let cy = cos(yaw);
    let sy = sin(yaw);
    return vec3f(v2.x * cy + v2.z * sy, v2.y, -v2.x * sy + v2.z * cy);
}

// Exact convex-polyhedron ray intersection for a 17-facet brilliant-cut diamond:
// 1 flat table + 8 angled crown bezel facets + 8 deep pavilion facets.
struct DiamondHit {
    hit: bool,
    t_near: f32,
    t_far: f32,
    n_near: vec3f,
    n_far: vec3f,
    edge_sharp: f32,
    facet_id: f32,
};

fn intersect_diamond(ro: vec3f, rd: vec3f) -> DiamondHit {
    var t0 = -1e6;
    var t1 = 1e6;
    var n_near = vec3f(0.0, 1.0, 0.0);
    var n_far = vec3f(0.0, -1.0, 0.0);
    var fid = 0.0;

    // Plane 0: top table facet (y <= 0.44)
    {
        let n = vec3f(0.0, 1.0, 0.0);
        let d = 0.44;
        let denom = dot(rd, n);
        let numer = d - dot(ro, n);
        if abs(denom) < 1e-5 {
            if numer < 0.0 {
                return DiamondHit(false, 0.0, 0.0, n_near, n_far, 0.0, 0.0);
            }
        } else {
            let t_p = numer / denom;
            if denom < 0.0 {
                if t_p > t0 { t0 = t_p; n_near = n; fid = 0.0; }
            } else {
                if t_p < t1 { t1 = t_p; n_far = n; }
            }
        }
    }

    // 8 crown bezel facets (tilted outward & up)
    for (var i = 0; i < 8; i++) {
        let ang = f32(i) * (TAU / 8.0);
        let n = normalize(vec3f(cos(ang) * 0.62, 0.785, sin(ang) * 0.62));
        let d = 0.68;
        let denom = dot(rd, n);
        let numer = d - dot(ro, n);
        if abs(denom) < 1e-5 {
            if numer < 0.0 {
                return DiamondHit(false, 0.0, 0.0, n_near, n_far, 0.0, 0.0);
            }
        } else {
            let t_p = numer / denom;
            if denom < 0.0 {
                if t_p > t0 { t0 = t_p; n_near = n; fid = 1.0 + f32(i); }
            } else {
                if t_p < t1 { t1 = t_p; n_far = n; }
            }
        }
    }

    // 8 pavilion facets (deep pointed culet below girdle, offset by half step for star-cut brilliance)
    for (var i = 0; i < 8; i++) {
        let ang = (f32(i) + 0.5) * (TAU / 8.0);
        let n = normalize(vec3f(cos(ang) * 0.79, -0.613, sin(ang) * 0.79));
        let d = 0.66;
        let denom = dot(rd, n);
        let numer = d - dot(ro, n);
        if abs(denom) < 1e-5 {
            if numer < 0.0 {
                return DiamondHit(false, 0.0, 0.0, n_near, n_far, 0.0, 0.0);
            }
        } else {
            let t_p = numer / denom;
            if denom < 0.0 {
                if t_p > t0 { t0 = t_p; n_near = n; fid = 9.0 + f32(i); }
            } else {
                if t_p < t1 { t1 = t_p; n_far = n; }
            }
        }
    }

    if t0 > t1 || t1 < 0.0 {
        return DiamondHit(false, 0.0, 0.0, n_near, n_far, 0.0, 0.0);
    }

    // Compute exact 3D facet edge proximity on BOTH the front face (exterior bevels)
    // and the far exit face (seen refracted through the transparent crystal!).
    let p_hit = ro + rd * t0;
    let p_far = ro + rd * t1;
    var min_margin = 10.0;
    var min_far = 10.0;
    {
        let m = 0.44 - p_hit.y;
        if abs(fid - 0.0) > 0.5 { min_margin = min(min_margin, abs(m)); }
        let mf = abs(0.44 - p_far.y);
        if mf > 0.001 { min_far = min(min_far, mf); }
    }
    for (var i = 0; i < 8; i++) {
        let ang = f32(i) * (TAU / 8.0);
        let n = normalize(vec3f(cos(ang) * 0.62, 0.785, sin(ang) * 0.62));
        if abs(fid - (1.0 + f32(i))) > 0.5 {
            min_margin = min(min_margin, abs(0.68 - dot(p_hit, n)));
        }
        let mf = abs(0.68 - dot(p_far, n));
        if mf > 0.001 { min_far = min(min_far, mf); }
    }
    for (var i = 0; i < 8; i++) {
        let ang = (f32(i) + 0.5) * (TAU / 8.0);
        let n = normalize(vec3f(cos(ang) * 0.79, -0.613, sin(ang) * 0.79));
        if abs(fid - (9.0 + f32(i))) > 0.5 {
            min_margin = min(min_margin, abs(0.66 - dot(p_hit, n)));
        }
        let mf = abs(0.66 - dot(p_far, n));
        if mf > 0.001 { min_far = min(min_far, mf); }
    }
    // Pack front edge sharpness + subtle refracted internal facet lines
    let edge_sharp = exp(-min_margin * 92.0) + exp(-min_far * 76.0) * 0.36;
    return DiamondHit(true, t0, t1, n_near, n_far, edge_sharp, fid);
}

// High-contrast studio environment map with crisp scintillation flashes
fn diamond_env(dir: vec3f, light_dir: vec3f, t: f32) -> f32 {
    let k1 = pow(max(dot(dir, light_dir), 0.0), 28.0) * 3.2;
    let l2 = normalize(vec3f(0.68, -0.35, 0.64));
    let k2 = pow(max(dot(dir, l2), 0.0), 22.0) * 2.1;
    let l3 = normalize(vec3f(-0.42, 0.78, -0.46));
    let k3 = pow(max(dot(dir, l3), 0.0), 16.0) * 1.5;
    let l4 = normalize(vec3f(0.15, -0.82, -0.55));
    let k4 = pow(max(dot(dir, l4), 0.0), 20.0) * 1.6;
    let bands = pow(max(0.5 + 0.5 * sin(dir.x * 15.0 + dir.y * 9.0 + t * 0.45), 0.0), 10.0) * 0.55;
    return k1 + k2 + k3 + k4 + bands;
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4f {
    let dark = u.dark > 0.5;
    let canvas_lin = select(vec3f(1.0), srgb_to_linear(vec3f(16.0, 17.0, 20.0) / 255.0), dark);
    let w = max(u.size.x, 1.0);
    let h = max(u.size.y, 1.0);
    let min_dim = min(w, h);
    let t = u.time;

    var col = canvas_lin;

    // Diamond anchor in upper-right
    let d_center = vec2f(w * 0.78, h * 0.36);
    let d_radius = min_dim * 0.245;

    // -------------------------------------------------------------------------
    // 1. Architectural sp2 graphene honeycomb lattice across the field
    // -------------------------------------------------------------------------
    let hex_scale = max(min_dim * 0.058, 36.0);
    let hex = hex_lattice(in.pt - vec2f(w * 0.5, h * 0.5) + vec2f(t * 2.2, -t * 1.1), hex_scale);
    let bond = exp(-pow(hex.x / 1.15, 2.0));
    let vertex = exp(-pow(hex.y / 2.25, 2.0));

    // Calm center reading-column vignette so headline & composer stay serene
    let vc = (in.pt - vec2f(w * 0.44, h * 0.50)) / vec2f(w * 0.34, h * 0.38);
    let read_calm = 0.28 + 0.72 * smoothstep(0.35, 1.35, length(vc));

    // Two slow sweeping diagonal caustic light beams catching graphene bonds
    let u_diag1 = (in.pt.x * 0.74 + in.pt.y * 0.67) / w;
    let beam1_pos = fract(t * 0.028 + 0.24) * 2.2 - 0.5;
    let beam1 = exp(-pow((u_diag1 - beam1_pos) * 5.2, 2.0));

    let u_diag2 = (in.pt.x * 0.45 - in.pt.y * 0.89) / w;
    let beam2_pos = fract(t * 0.019 + 0.72) * 2.2 - 0.9;
    let beam2 = exp(-pow((u_diag2 - beam2_pos) * 4.4, 2.0)) * 0.72;

    // Pointer pinpoint inspection light refracting caustics across the hex lattice
    var ptr_caustic = 0.0;
    var ptr_hue = 0.0;
    if u.pointer_active > 0.5 {
        let dp = in.pt - u.pointer;
        let pd = length(dp);
        ptr_caustic = exp(-pd / 165.0) * 1.15 + exp(-(pd * pd) / 1400.0) * 0.65;
        ptr_hue = atan2(dp.y, dp.x) / TAU + pd * 0.003;
    }

    let caustic = ((beam1 + beam2) * 0.78 * read_calm) + ptr_caustic * (0.55 + 0.45 * read_calm);
    let spec_hue = fract(u_diag1 * 2.4 + (hex.z * 0.13 + hex.w * 0.07) + ptr_hue);
    let disp_c = prism_color(spec_hue);

    if dark {
        let graphite_bond = srgb_to_linear(vec3f(0.13, 0.15, 0.20));
        let silver_glint = srgb_to_linear(vec3f(0.84, 0.89, 0.98));
        col += graphite_bond * (bond * 0.36 + vertex * 0.48) * read_calm;
        // Caustic specular reflection + chromatic diamond dispersion along illuminated bonds
        let lit = (bond * 0.82 + vertex * 1.28) * caustic;
        col += mix(silver_glint, disp_c, 0.50) * lit * 0.54;
        // Whisper-soft atmospheric silver-indigo glow around the sweeping beam
        col += mix(srgb_to_linear(vec3f(0.08, 0.11, 0.20)), disp_c * 0.14, 0.35) * caustic * 0.045;
    } else {
        let slate_bond = srgb_to_linear(vec3f(0.70, 0.73, 0.80));
        let lit_ink = mix(srgb_to_linear(vec3f(0.24, 0.28, 0.38)), disp_c * 0.78, 0.55);
        col = mix(col, slate_bond, clamp((bond * 0.22 + vertex * 0.30) * read_calm, 0.0, 0.34));
        col = mix(col, lit_ink, clamp((bond * 0.48 + vertex * 0.72) * caustic * 0.46, 0.0, 0.58));
    }

    // -------------------------------------------------------------------------
    // 2. External prismatic dispersion rays fanning from the diamond crystal
    // -------------------------------------------------------------------------
    let rel_d = in.pt - d_center;
    let dist_d = length(rel_d);
    if dist_d < d_radius * 2.55 {
        let ang = atan2(rel_d.y, rel_d.x);
        let rn = dist_d / max(d_radius, 1.0);
        var ray_acc = vec3f(0.0);
        for (var k = 0; k < 6; k++) {
            let fk = f32(k);
            let r_ang = fk * (TAU / 6.0) + t * 0.09 + sin(t * 0.22 + fk) * 0.12;
            let da = atan2(sin(ang - r_ang), cos(ang - r_ang));
            // Razor-sleek separated R/G/B angles for crisp optical diamond prism caustics
            let r_w = exp(-pow((da - 0.018) * 28.0, 2.0));
            let g_w = exp(-pow(da * 28.0, 2.0));
            let b_w = exp(-pow((da + 0.018) * 28.0, 2.0));
            let falloff = exp(-max(rn - 0.88, 0.0) * 2.15) * smoothstep(0.60, 0.96, rn) * smoothstep(2.5, 1.1, rn);
            let shimmer = 0.55 + 0.45 * sin(t * 1.1 + fk * 2.4);
            ray_acc += vec3f(r_w, g_w, b_w) * falloff * shimmer * 0.17;
        }
        // Subtle cool-diamond studio halo behind crystal
        let halo_d = exp(-rn * rn * 0.95);
        if dark {
            col += srgb_to_linear(vec3f(0.14, 0.18, 0.28)) * halo_d * 0.20;
            col += ray_acc * 1.35;
        } else {
            col = mix(col, srgb_to_linear(vec3f(0.92, 0.94, 0.98)), halo_d * 0.24);
            let re = max(max(ray_acc.r, ray_acc.g), ray_acc.b);
            col = mix(col, (ray_acc / max(re, 1e-4)) * 0.78, clamp(re * 1.6, 0.0, 0.34));
        }
    }

    // -------------------------------------------------------------------------
    // 3. Exact 3D ray-traced 17-facet brilliant-cut diamond crystal
    // -------------------------------------------------------------------------
    if dist_d < d_radius * 1.15 {
        let local_uv = rel_d / max(d_radius, 1.0);
        // Orthographic-perspective camera looking at the spinning diamond
        let ro_w = vec3f(local_uv.x * 1.08, -local_uv.y * 1.08, 3.0);
        let rd_w = normalize(vec3f(local_uv.x * 0.14, -local_uv.y * 0.14, -1.0));

        // Smooth architectural tumbling rotation (tilted so crown & pavilion both sparkle)
        let yaw = t * 0.26 + 0.45;
        let pitch = 0.46 + 0.11 * sin(t * 0.19);
        let roll = -0.22 + 0.05 * cos(t * 0.15);

        let ro = rot_diamond(ro_w, yaw, pitch, roll);
        let rd = normalize(rot_diamond(rd_w, yaw, pitch, roll));

        let hit = intersect_diamond(ro, rd);
        if hit.hit {
            // Dynamic studio light steered gently by the pointer
            var light_w = normalize(vec3f(-0.55, 0.68, 0.48));
            if u.pointer_active > 0.5 {
                let p_off = clamp((u.pointer - d_center) / (min_dim * 0.6), vec2f(-1.0), vec2f(1.0));
                light_w = normalize(vec3f(p_off.x * 0.85, -p_off.y * 0.85 + 0.35, 0.62));
            }
            let light_d = normalize(rot_diamond(light_w, yaw, pitch, roll));

            let n = hit.n_near;
            let v = -rd;
            let ndotv = max(dot(n, v), 0.0);
            // Diamond refractive index n ≈ 2.417 -> Schlick F0 ≈ 0.172 (high brilliance!)
            let fresnel = 0.172 + 0.828 * pow(max(1.0 - ndotv, 0.0), 4.0);

            // External specular crown reflection
            let refl_ext = reflect(rd, n);
            let spec_ext = diamond_env(refl_ext, light_d, t);

            // Artistic Cauchy R / G / B refracted internal bounce off pavilion back-facet
            let refr_r = refract(rd, n, 1.0 / 2.16);
            let refr_g = refract(rd, n, 1.0 / 2.42);
            let refr_b = refract(rd, n, 1.0 / 2.74);

            let bounce_r = reflect(refr_r, -hit.n_far);
            let bounce_g = reflect(refr_g, -hit.n_far);
            let bounce_b = reflect(refr_b, -hit.n_far);

            // Second internal reflection gives vivid diamond rainbow fire (sapphire, cyan, emerald, ruby)
            let fire_raw = vec3f(
                diamond_env(bounce_r, light_d, t),
                diamond_env(bounce_g, light_d, t + 0.18),
                diamond_env(bounce_b, light_d, t + 0.36),
            );
            let avg_f = (fire_raw.r + fire_raw.g + fire_raw.b) / 3.0;
            // Combine physical R/G/B separation with facet-angle prismatic glint
            let prism_glint = prism_color(fract(dot(bounce_g, vec3f(0.6, 0.8, 0.4)) * 1.6 + hit.facet_id * 0.19));
            let fire_vivid = mix(vec3f(avg_f), fire_raw, 2.3) + prism_glint * pow(max(avg_f * 0.45, 0.0), 1.4) * 0.85;

            // High-contrast jewel facet contrast (crisp dark internal reflections vs bright crown flashes)
            let facet_l = max(dot(n, light_d), 0.0);
            let facet_contrast = 0.08 + 0.42 * pow(facet_l, 1.4) + 0.16 * fract(hit.facet_id * 0.417);
            let bevel = hit.edge_sharp;
            let bevel_fire = mix(vec3f(0.94, 0.97, 1.00), prism_color(fract(hit.facet_id * 0.17 + t * 0.08)), 0.42);

            if dark {
                let body = srgb_to_linear(vec3f(0.04, 0.07, 0.13)) * (0.45 + facet_contrast * 1.5);
                let crystal = body * (1.0 - fresnel * 0.65)
                    + vec3f(0.92, 0.96, 1.00) * spec_ext * (0.38 + fresnel * 0.92)
                    + fire_vivid * 0.68
                    + bevel_fire * bevel * 1.15;
                col = crystal;
            } else {
                // Light theme: transparent sparkling jewel crystal on white paper
                // Crisp high-contrast glass facets (bright white crown + dark sapphire-slate pavilion shadows + rainbow fire)
                let sky_tint = mix(
                    srgb_to_linear(vec3f(0.76, 0.84, 0.96)),
                    vec3f(1.0),
                    clamp(facet_contrast * 1.65, 0.0, 1.0),
                );
                let dark_pavilion = srgb_to_linear(vec3f(0.18, 0.24, 0.38));
                let shadow_f = clamp(1.0 - facet_l * 0.95 - avg_f * 0.32, 0.0, 1.0);
                var crystal_l = mix(sky_tint, dark_pavilion, pow(shadow_f, 1.4) * 0.56);
                // Vivid sapphire / emerald / ruby internal rainbow flashes
                let fire_norm = fire_vivid / max(max(max(fire_vivid.r, fire_vivid.g), fire_vivid.b), 1e-4);
                crystal_l = mix(crystal_l, fire_norm * 0.88, clamp(avg_f * 0.42, 0.0, 0.62));
                // Brilliant white studio crown reflection + razor-sharp crystal bevel edges
                crystal_l = mix(crystal_l, vec3f(1.0), clamp(spec_ext * 0.58 + fresnel * 0.28, 0.0, 0.95));
                crystal_l = mix(crystal_l, srgb_to_linear(vec3f(0.16, 0.22, 0.36)), clamp(bevel * 0.72, 0.0, 0.82));
                col = crystal_l;
            }
        }
    }

    return vec4f(col, 1.0);
}
