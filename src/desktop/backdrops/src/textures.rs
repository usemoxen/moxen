//! Procedural textures generated once per GPU device:
//! - 256×256 tileable 4-channel noise texture with a full mipmap chain:
//!   - R: seamless multi-octave value/Perlin FBM
//!   - G: seamless Worley/cellular distance (granulation, water caustics, plasma cells)
//!   - B: seamless ridged FBM (filaments, dust lanes, aurora folds)
//!   - A: high-frequency micro-detail noise
//! - 64×64 quasirandom blue-noise / R2 dither texture for banding-free 8-bit output.

use rune::wgpu;

use crate::sky;

const NOISE_SIZE: u32 = 256;
const NOISE_MIPS: u32 = 9; // 256 -> 1
const DITHER_SIZE: u32 = 64;

pub struct ProceduralTextures {
    pub _noise: wgpu::Texture,
    pub noise_view: wgpu::TextureView,
    pub _dither: wgpu::Texture,
    pub dither_view: wgpu::TextureView,
    pub _earth: wgpu::Texture,
    pub earth_view: wgpu::TextureView,
    pub linear_repeat: wgpu::Sampler,
    pub linear_clamp: wgpu::Sampler,
    pub earth_sampler: wgpu::Sampler,
}

impl ProceduralTextures {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let noise_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop-procedural-noise"),
            size: wgpu::Extent3d {
                width: NOISE_SIZE,
                height: NOISE_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: NOISE_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let mut mip0 = generate_noise_rgba(NOISE_SIZE);
        let mut dim = NOISE_SIZE;
        for level in 0..NOISE_MIPS {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &noise_tex,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &mip0,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(dim * 4),
                    rows_per_image: Some(dim),
                },
                wgpu::Extent3d {
                    width: dim,
                    height: dim,
                    depth_or_array_layers: 1,
                },
            );
            if dim > 1 {
                mip0 = downsample_2x(&mip0, dim);
                dim /= 2;
            }
        }

        let dither_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop-blue-noise"),
            size: wgpu::Extent3d {
                width: DITHER_SIZE,
                height: DITHER_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let dither_data = generate_dither_rgba(DITHER_SIZE);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dither_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &dither_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(DITHER_SIZE * 4),
                rows_per_image: Some(DITHER_SIZE),
            },
            wgpu::Extent3d {
                width: DITHER_SIZE,
                height: DITHER_SIZE,
                depth_or_array_layers: 1,
            },
        );

        let earth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop-natural-earth-mask"),
            size: wgpu::Extent3d {
                width: sky::EARTH_TEX_W,
                height: sky::EARTH_TEX_H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let earth_data = sky::generate_earth_mask_rgba();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &earth_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &earth_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(sky::EARTH_TEX_W * 4),
                rows_per_image: Some(sky::EARTH_TEX_H),
            },
            wgpu::Extent3d {
                width: sky::EARTH_TEX_W,
                height: sky::EARTH_TEX_H,
                depth_or_array_layers: 1,
            },
        );

        let linear_repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop-linear-repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let linear_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop-linear-clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let earth_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop-earth-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let noise_view = noise_tex.create_view(&Default::default());
        let dither_view = dither_tex.create_view(&Default::default());
        let earth_view = earth_tex.create_view(&Default::default());
        Self {
            _noise: noise_tex,
            noise_view,
            _dither: dither_tex,
            dither_view,
            _earth: earth_tex,
            earth_view,
            linear_repeat,
            linear_clamp,
            earth_sampler,
        }
    }
}

fn hash2i(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) >> 8) as f32 / 16_777_216.0
}

fn tile_value_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let x = u * period as f32;
    let y = v * period as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let wrap = |c: i32| c.rem_euclid(period);
    let x0 = wrap(ix);
    let x1 = wrap(ix + 1);
    let y0 = wrap(iy);
    let y1 = wrap(iy + 1);
    let n00 = hash2i(x0, y0, seed);
    let n10 = hash2i(x1, y0, seed);
    let n01 = hash2i(x0, y1, seed);
    let n11 = hash2i(x1, y1, seed);
    let nx0 = n00 + (n10 - n00) * sx;
    let nx1 = n01 + (n11 - n01) * sx;
    nx0 + (nx1 - nx0) * sy
}

fn tile_fbm(u: f32, v: f32, base_period: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut period = base_period;
    for oct in 0..octaves {
        sum += tile_value_noise(u, v, period, seed + oct * 31) * amp;
        norm += amp;
        amp *= 0.5;
        period *= 2;
    }
    sum / norm
}

fn tile_ridged(u: f32, v: f32, base_period: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut period = base_period;
    for oct in 0..octaves {
        let n = tile_value_noise(u, v, period, seed + oct * 47);
        let r = 1.0 - (n * 2.0 - 1.0).abs();
        sum += r * r * amp;
        norm += amp;
        amp *= 0.5;
        period *= 2;
    }
    sum / norm
}

fn tile_worley(u: f32, v: f32, cells: i32, seed: u32) -> f32 {
    let x = u * cells as f32;
    let y = v * cells as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let mut f1 = 9.0f32;
    let mut f2 = 9.0f32;
    for oy in -1..=1 {
        for ox in -1..=1 {
            let cx = ix + ox;
            let cy = iy + oy;
            let wx = cx.rem_euclid(cells);
            let wy = cy.rem_euclid(cells);
            let px = cx as f32 + 0.15 + 0.70 * hash2i(wx, wy, seed);
            let py = cy as f32 + 0.15 + 0.70 * hash2i(wx, wy, seed + 17);
            let d = (px - x).hypot(py - y);
            if d < f1 {
                f2 = f1;
                f1 = d;
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    // Cell interior distance from border (bright centers, dark intergranular lanes).
    ((f2 - f1) * 1.4).clamp(0.0, 1.0)
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn generate_noise_rgba(size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let inv = 1.0 / size as f32;
    for y in 0..size {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..size {
            let u = (x as f32 + 0.5) * inv;
            let fbm = tile_fbm(u, v, 8, 5, 0x1011);
            let worley = tile_worley(u, v, 12, 0x2022) * 0.7 + tile_worley(u, v, 24, 0x2099) * 0.3;
            let ridged = tile_ridged(u, v, 8, 4, 0x3033);
            let fine = tile_fbm(u, v, 32, 3, 0x4044);
            let idx = ((y * size + x) * 4) as usize;
            out[idx] = to_u8(fbm);
            out[idx + 1] = to_u8(worley);
            out[idx + 2] = to_u8(ridged);
            out[idx + 3] = to_u8(fine);
        }
    }
    out
}

fn downsample_2x(src: &[u8], size: u32) -> Vec<u8> {
    let next = (size / 2).max(1);
    let mut out = vec![0u8; (next * next * 4) as usize];
    for y in 0..next {
        for x in 0..next {
            let mut acc = [0u32; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(size - 1);
                    let sy = (y * 2 + dy).min(size - 1);
                    let si = ((sy * size + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += u32::from(src[si + c]);
                    }
                }
            }
            let di = ((y * next + x) * 4) as usize;
            for c in 0..4 {
                out[di + c] = ((acc[c] + 2) / 4) as u8;
            }
        }
    }
    out
}

/// High-frequency blue-noise-like tile via Interleaved Gradient Noise + spatial high-pass jitter.
fn generate_dither_rgba(size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32;
            let fy = y as f32;
            let ign = |ox: f32, oy: f32| -> f32 {
                (52.982_918 * (0.067_110_56 * (fx + ox) + 0.005_837_15 * (fy + oy)).fract()).fract()
            };
            let idx = ((y * size + x) * 4) as usize;
            out[idx] = to_u8(ign(0.0, 0.0));
            out[idx + 1] = to_u8(ign(17.0, 31.0));
            out[idx + 2] = to_u8(ign(43.0, 11.0));
            out[idx + 3] = to_u8(hash2i(x as i32, y as i32, 0x9999));
        }
    }
    out
}
