#![forbid(unsafe_code)]

//! Capability spike tests verifying what Rune's `Compositor` + `El::effect` GPU path supports
//! on this machine's real GPU (both Rune's default native Metal backend and wgpu).

use std::sync::{Arc, Mutex};

use rune::native_surface::{ByteFrame, ColorInfo, Format};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::runtime::{Env, Runtime};
use rune::{Compositor, Cx, El, Frame, NativeSurface, wgpu};

const SLOT: u32 = 42;

fn run_compositor_once<C: Compositor<(u32, u32)> + 'static>(
    mut comp: C,
    width: u32,
    height: u32,
    frames: usize,
) -> Option<(Vec<u8>, C, wgpu::AdapterInfo, wgpu::Features)> {
    let features = comp.features();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = Gpu::try_with_features(instance, None, features).ok()?;
    let info = gpu.device.adapter_info();
    let enabled = gpu.device.features();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    fn view(&(w, h): &(u32, u32), _: &mut Cx<(u32, u32)>) -> El {
        rune::effect(SLOT)
            .size(w as f32, h as f32)
            .effect_data([1.0, 0.0, 0.0, 0.0])
    }
    let mut rt = Runtime::new(
        (width, height),
        view,
        (width as f32, height as f32),
        Env::new(true, 1.0),
    );
    let target = Offscreen::new(&gpu.device, width, height);
    for i in 0..frames {
        rt.frame(if i == 0 { 0.0 } else { 1.0 / 60.0 });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut frame = Frame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &target.view,
            format: OFFSCREEN_FORMAT,
            size: (width, height),
            dt: if i == 0 { 0.0 } else { 1.0 / 60.0 },
            update_ms: 0.0,
            rt: &mut rt,
            ui: &mut renderer,
        };
        comp.render(&mut frame);
        if i + 1 == frames {
            target.copy(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
    }
    let pixels = target.read(&gpu.device);
    let _ = comp.summary(&gpu.device);
    comp.release_gpu();
    Some((pixels, comp, info, enabled))
}

/// (a) Multi-pass HDR (`Rgba16Float`) + bloom downsample/upsample + temporal accumulation + tonemap
/// composited inside Rune's `Renderer::draw_with` at an `El::effect` slot.
#[test]
fn spike_a_multipass_hdr_bloom_temporal_and_timestamps() {
    struct HdrBloom {
        timestamps_supported: Arc<Mutex<bool>>,
        gpu_ns: Arc<Mutex<Option<u64>>>,
        query_set: Option<wgpu::QuerySet>,
        query_resolve: Option<wgpu::Buffer>,
        query_readback: Option<wgpu::Buffer>,
        timestamp_period: f32,
        hdr: Option<wgpu::Texture>,
        bloom: Option<wgpu::Texture>,
        accum: [Option<wgpu::Texture>; 2],
        frame_idx: usize,
        gen_pipe: Option<wgpu::RenderPipeline>,
        bloom_pipe: Option<wgpu::RenderPipeline>,
        blit_pipe: Option<wgpu::RenderPipeline>,
        sampler: Option<wgpu::Sampler>,
    }

    impl Compositor<(u32, u32)> for HdrBloom {
        fn features(&self) -> wgpu::Features {
            wgpu::Features::TIMESTAMP_QUERY
        }

        fn render(&mut self, f: &mut Frame<'_, (u32, u32)>) {
            let Some(slot) = f.effect_slot(SLOT) else {
                f.draw_ui();
                return;
            };
            let w = (slot.rect[2].round() as u32).max(1);
            let h = (slot.rect[3].round() as u32).max(1);
            let has_ts = f
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
            *self.timestamps_supported.lock().unwrap() = has_ts;
            if self.gen_pipe.is_none() {
                let wgsl = r#"
                    struct VsOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
                    @vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
                        let p = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
                        let pos = p[i];
                        return VsOut(vec4f(pos, 0., 1.), pos * 0.5 + 0.5);
                    }
                    // Pass 1: bright HDR spot (> 1.0) in the center
                    @fragment fn fs_hdr(v: VsOut) -> @location(0) vec4f {
                        let d = length(v.uv - vec2f(0.5, 0.5));
                        let hot = smoothstep(0.18, 0.0, d) * 6.0;
                        return vec4f(hot, hot * 0.5, hot * 0.15, 1.0);
                    }
                    @group(0) @binding(0) var src_tex: texture_2d<f32>;
                    @group(0) @binding(1) var src_smp: sampler;
                    // Pass 2: wide box/tent blur into half-res bloom target
                    @fragment fn fs_bloom(v: VsOut) -> @location(0) vec4f {
                        let ts = vec2f(textureDimensions(src_tex));
                        let o = 2.0 / ts;
                        var acc = vec4f(0.0);
                        acc += textureSample(src_tex, src_smp, v.uv + vec2f(-o.x, -o.y));
                        acc += textureSample(src_tex, src_smp, v.uv + vec2f( o.x, -o.y));
                        acc += textureSample(src_tex, src_smp, v.uv + vec2f(-o.x,  o.y));
                        acc += textureSample(src_tex, src_smp, v.uv + vec2f( o.x,  o.y));
                        return acc * 0.25;
                    }
                    @group(0) @binding(2) var bloom_tex: texture_2d<f32>;
                    @group(0) @binding(3) var prev_tex: texture_2d<f32>;
                    // Pass 3: combine HDR + bloom + temporal feedback, ACES tonemap
                    @fragment fn fs_blit(v: VsOut) -> @location(0) vec4f {
                        let hdr = textureSample(src_tex, src_smp, v.uv).rgb;
                        let blm = textureSample(bloom_tex, src_smp, v.uv).rgb;
                        let prev = textureSample(prev_tex, src_smp, v.uv).rgb;
                        let x = hdr + blm * 0.8 + prev * 0.15;
                        let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
                        return vec4f(clamp(mapped, vec3f(0.0), vec3f(1.0)), 1.0);
                    }
                "#;
                let module = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-hdr"),
                    source: wgpu::ShaderSource::Wgsl(wgsl.into()),
                });
                let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
                let mk_tex = |label, tw, th| {
                    f.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: tw,
                            height: th,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: hdr_fmt,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                };
                self.hdr = Some(mk_tex("hdr", w, h));
                self.bloom = Some(mk_tex("bloom", (w / 2).max(1), (h / 2).max(1)));
                self.accum = [Some(mk_tex("accum0", w, h)), Some(mk_tex("accum1", w, h))];
                self.sampler = Some(f.device.create_sampler(&wgpu::SamplerDescriptor {
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                }));
                let mk_pipe = |entry, target_fmt| {
                    f.device
                        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some(entry),
                            layout: None,
                            vertex: wgpu::VertexState {
                                module: &module,
                                entry_point: Some("vs"),
                                compilation_options: Default::default(),
                                buffers: &[],
                            },
                            fragment: Some(wgpu::FragmentState {
                                module: &module,
                                entry_point: Some(entry),
                                compilation_options: Default::default(),
                                targets: &[Some(wgpu::ColorTargetState {
                                    format: target_fmt,
                                    blend: None,
                                    write_mask: wgpu::ColorWrites::ALL,
                                })],
                            }),
                            primitive: Default::default(),
                            depth_stencil: None,
                            multisample: Default::default(),
                            multiview_mask: None,
                            cache: None,
                        })
                };
                self.gen_pipe = Some(mk_pipe("fs_hdr", hdr_fmt));
                self.bloom_pipe = Some(mk_pipe("fs_bloom", hdr_fmt));
                self.blit_pipe = Some(mk_pipe("fs_blit", f.format));
                if has_ts {
                    self.timestamp_period = f.queue.get_timestamp_period();
                    self.query_set = Some(f.device.create_query_set(&wgpu::QuerySetDescriptor {
                        label: Some("spike-ts"),
                        ty: wgpu::QueryType::Timestamp,
                        count: 2,
                    }));
                    self.query_resolve = Some(f.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("spike-ts-resolve"),
                        size: 16,
                        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                        mapped_at_creation: false,
                    }));
                    self.query_readback = Some(f.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("spike-ts-read"),
                        size: 16,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    }));
                }
            }
            let hdr_view = self.hdr.as_ref().unwrap().create_view(&Default::default());
            let bloom_view = self
                .bloom
                .as_ref()
                .unwrap()
                .create_view(&Default::default());
            let prev_view = self.accum[self.frame_idx % 2]
                .as_ref()
                .unwrap()
                .create_view(&Default::default());
            let next_view = self.accum[(self.frame_idx + 1) % 2]
                .as_ref()
                .unwrap()
                .create_view(&Default::default());
            let smp = self.sampler.as_ref().unwrap();
            let ts_writes = self
                .query_set
                .as_ref()
                .map(|qs| wgpu::RenderPassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: Some(1),
                });
            // Pass 1: HDR scene
            {
                let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("hdr"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &hdr_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: ts_writes,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(self.gen_pipe.as_ref().unwrap());
                pass.draw(0..3, 0..1);
            }
            // Pass 2: half-res bloom
            let bloom_bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bloom_pipe.as_ref().unwrap().get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&hdr_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(smp),
                    },
                ],
            });
            {
                let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bloom"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &bloom_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(self.bloom_pipe.as_ref().unwrap());
                pass.set_bind_group(0, &bloom_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            // Also populate next temporal buffer (copy bloom into accum for proof)
            {
                let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("accum"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &next_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(self.bloom_pipe.as_ref().unwrap());
                pass.set_bind_group(0, &bloom_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if let (Some(qs), Some(res), Some(rb)) =
                (&self.query_set, &self.query_resolve, &self.query_readback)
            {
                f.encoder.resolve_query_set(qs, 0..2, res, 0);
                f.encoder.copy_buffer_to_buffer(res, 0, rb, 0, 16);
            }
            let blit_bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.blit_pipe.as_ref().unwrap().get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&hdr_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(smp),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&bloom_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&prev_view),
                    },
                ],
            });
            let blit_pipe = self.blit_pipe.as_ref().unwrap();
            let clear = f.rt.clear_color();
            f.ui.prepare(
                f.device,
                f.queue,
                &mut f.rt.text.atlas,
                &f.rt.instances,
                f.size,
            );
            f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
                if site.mark != SLOT {
                    return;
                }
                pass.set_pipeline(blit_pipe);
                pass.set_bind_group(0, &blit_bg, &[]);
                pass.draw(0..3, 0..1);
            });
            self.frame_idx += 1;
        }

        fn summary(&mut self, device: &wgpu::Device) -> Option<String> {
            let rb = self.query_readback.as_ref()?;
            let slice = rb.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            rx.recv().ok()?.ok()?;
            let data = slice.get_mapped_range().ok()?;
            let t0 = u64::from_ne_bytes(data[0..8].try_into().unwrap());
            let t1 = u64::from_ne_bytes(data[8..16].try_into().unwrap());
            drop(data);
            rb.unmap();
            let ns = ((t1.saturating_sub(t0)) as f64 * f64::from(self.timestamp_period)) as u64;
            *self.gpu_ns.lock().unwrap() = Some(ns);
            Some(format!("gpu_ns={ns}"))
        }
    }

    let ts_ok = Arc::new(Mutex::new(false));
    let gpu_ns = Arc::new(Mutex::new(None));
    let comp = HdrBloom {
        timestamps_supported: Arc::clone(&ts_ok),
        gpu_ns: Arc::clone(&gpu_ns),
        query_set: None,
        query_resolve: None,
        query_readback: None,
        timestamp_period: 1.0,
        hdr: None,
        bloom: None,
        accum: [None, None],
        frame_idx: 0,
        gen_pipe: None,
        bloom_pipe: None,
        blit_pipe: None,
        sampler: None,
    };
    let Some((pixels, _, info, _)) = run_compositor_once(comp, 64, 64, 2) else {
        eprintln!("SKIPPED: no GPU adapter available");
        return;
    };
    // Center pixel (32, 32) should be bright warm HDR tonemapped (> 200 red, < 255 green)
    let center = ((32 * 64 + 32) * 4) as usize;
    let corner = 0usize;
    eprintln!(
        "spike_a adapter={:?} backend={:?} center_rgba={:?} corner_rgba={:?} ts_supported={} gpu_ns={:?}",
        info.name,
        info.backend,
        &pixels[center..center + 4],
        &pixels[corner..corner + 4],
        *ts_ok.lock().unwrap(),
        *gpu_ns.lock().unwrap()
    );
    assert!(
        pixels[center] > 200,
        "center red should be bright HDR tonemapped"
    );
    assert!(pixels[center] > pixels[center + 2], "warm tint: red > blue");
    assert!(pixels[corner] < 10, "corner should remain dark");
}

/// (b) Sampled procedural texture with mipmaps (`mip_level_count > 1`) and trilinear filtering.
#[test]
fn spike_b_mipmapped_sampled_textures() {
    struct MipTest {
        pipe: Option<wgpu::RenderPipeline>,
        bg: Option<wgpu::BindGroup>,
    }

    impl Compositor<(u32, u32)> for MipTest {
        fn render(&mut self, f: &mut Frame<'_, (u32, u32)>) {
            let Some(_slot) = f.effect_slot(SLOT) else {
                f.draw_ui();
                return;
            };
            if self.pipe.is_none() {
                // 32x32 texture with 4 mip levels: mip 0 = pure red, mip 1 = pure green, mip 2 = pure blue, mip 3 = white
                let tex = f.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mip-test"),
                    size: wgpu::Extent3d {
                        width: 32,
                        height: 32,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 4,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let colors: [[u8; 4]; 4] = [
                    [255, 0, 0, 255],
                    [0, 255, 0, 255],
                    [0, 0, 255, 255],
                    [255, 255, 255, 255],
                ];
                for (mip, rgba) in colors.iter().enumerate() {
                    let dim = 32u32 >> mip;
                    let mut buf = Vec::with_capacity((dim * dim * 4) as usize);
                    for _ in 0..(dim * dim) {
                        buf.extend_from_slice(rgba);
                    }
                    f.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &tex,
                            mip_level: mip as u32,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &buf,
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
                }
                let view = tex.create_view(&Default::default());
                let smp = f.device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: wgpu::AddressMode::Repeat,
                    address_mode_v: wgpu::AddressMode::Repeat,
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                });
                let wgsl = r#"
                    struct VsOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
                    @vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
                        let p = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
                        let pos = p[i];
                        return VsOut(vec4f(pos, 0., 1.), pos * 0.5 + 0.5);
                    }
                    @group(0) @binding(0) var tex: texture_2d<f32>;
                    @group(0) @binding(1) var smp: sampler;
                    @fragment fn fs(v: VsOut) -> @location(0) vec4f {
                        // Left half samples mip 0 (red), right half samples mip 2 (blue)
                        let lod = select(0.0, 2.0, v.uv.x > 0.5);
                        return textureSampleLevel(tex, smp, v.uv, lod);
                    }
                "#;
                let module = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-mip"),
                    source: wgpu::ShaderSource::Wgsl(wgsl.into()),
                });
                let pipe = f
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("spike-mip-pipe"),
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: &module,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &module,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: f.format,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &pipe.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&smp),
                        },
                    ],
                });
                self.pipe = Some(pipe);
                self.bg = Some(bg);
            }
            let pipe = self.pipe.as_ref().unwrap();
            let bg = self.bg.as_ref().unwrap();
            let clear = f.rt.clear_color();
            f.ui.prepare(
                f.device,
                f.queue,
                &mut f.rt.text.atlas,
                &f.rt.instances,
                f.size,
            );
            f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
                if site.mark != SLOT {
                    return;
                }
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            });
        }
    }

    let Some((pixels, _, _, _)) = run_compositor_once(
        MipTest {
            pipe: None,
            bg: None,
        },
        32,
        32,
        1,
    ) else {
        return;
    };
    let left = ((16 * 32 + 6) * 4) as usize;
    let right = ((16 * 32 + 26) * 4) as usize;
    eprintln!(
        "spike_b left={:?} right={:?}",
        &pixels[left..left + 4],
        &pixels[right..right + 4]
    );
    assert!(
        pixels[left] > 240 && pixels[left + 2] < 10,
        "left samples mip 0 (red)"
    );
    assert!(
        pixels[right + 2] > 240 && pixels[right] < 10,
        "right samples mip 2 (blue)"
    );
}

/// (c) Compute shader writing BOTH a storage buffer (particles) and a `Rgba16Float` storage texture,
/// then read by a render pass on the same `CommandEncoder`.
#[test]
fn spike_c_compute_storage_buffer_and_storage_texture() {
    struct ComputeTest {
        cs_pipe: Option<wgpu::ComputePipeline>,
        cs_bg: Option<wgpu::BindGroup>,
        rs_pipe: Option<wgpu::RenderPipeline>,
        rs_bg: Option<wgpu::BindGroup>,
    }

    impl Compositor<(u32, u32)> for ComputeTest {
        fn render(&mut self, f: &mut Frame<'_, (u32, u32)>) {
            let Some(_slot) = f.effect_slot(SLOT) else {
                f.draw_ui();
                return;
            };
            if self.cs_pipe.is_none() {
                let particles = f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("particles"),
                    size: 16 * 4,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                let sim_tex = f.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("sim-tex"),
                    size: wgpu::Extent3d {
                        width: 32,
                        height: 32,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let sim_view = sim_tex.create_view(&Default::default());
                let cs_wgsl = r#"
                    @group(0) @binding(0) var<storage, read_write> particles: array<vec4f>;
                    @group(0) @binding(1) var out_tex: texture_storage_2d<rgba16float, write>;
                    @compute @workgroup_size(8, 8, 1)
                    fn main(@builtin(global_invocation_id) id: vec3u) {
                        if id.x < 4u && id.y == 0u {
                            particles[id.x] = vec4f(0.0, 1.0, 0.25, 1.0);
                        }
                        if id.x < 32u && id.y < 32u {
                            textureStore(out_tex, vec2i(id.xy), vec4f(0.1, 0.85, 0.4, 1.0));
                        }
                    }
                "#;
                let cs_mod = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-cs"),
                    source: wgpu::ShaderSource::Wgsl(cs_wgsl.into()),
                });
                let cs_pipe = f
                    .device
                    .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("spike-cs-pipe"),
                        layout: None,
                        module: &cs_mod,
                        entry_point: Some("main"),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                let cs_bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &cs_pipe.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: particles.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&sim_view),
                        },
                    ],
                });
                let rs_wgsl = r#"
                    struct VsOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
                    @vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
                        let p = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
                        let pos = p[i];
                        return VsOut(vec4f(pos, 0., 1.), pos * 0.5 + 0.5);
                    }
                    @group(0) @binding(0) var<storage, read> particles: array<vec4f>;
                    @group(0) @binding(1) var sim_tex: texture_2d<f32>;
                    @fragment fn fs(v: VsOut) -> @location(0) vec4f {
                        let c = textureLoad(sim_tex, vec2i(v.uv * 31.0), 0);
                        let p = particles[0];
                        return vec4f(c.r, p.g * c.g, p.b + c.b, 1.0);
                    }
                "#;
                let rs_mod = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-cs-rs"),
                    source: wgpu::ShaderSource::Wgsl(rs_wgsl.into()),
                });
                let rs_pipe = f
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("spike-cs-rs-pipe"),
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: &rs_mod,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &rs_mod,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: f.format,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let rs_bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &rs_pipe.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: particles.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&sim_view),
                        },
                    ],
                });
                self.cs_pipe = Some(cs_pipe);
                self.cs_bg = Some(cs_bg);
                self.rs_pipe = Some(rs_pipe);
                self.rs_bg = Some(rs_bg);
            }
            {
                let mut cpass = f.encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("spike-compute"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(self.cs_pipe.as_ref().unwrap());
                cpass.set_bind_group(0, self.cs_bg.as_ref().unwrap(), &[]);
                cpass.dispatch_workgroups(4, 4, 1);
            }
            let pipe = self.rs_pipe.as_ref().unwrap();
            let bg = self.rs_bg.as_ref().unwrap();
            let clear = f.rt.clear_color();
            f.ui.prepare(
                f.device,
                f.queue,
                &mut f.rt.text.atlas,
                &f.rt.instances,
                f.size,
            );
            f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
                if site.mark != SLOT {
                    return;
                }
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            });
        }
    }

    let Some((pixels, _, _, _)) = run_compositor_once(
        ComputeTest {
            cs_pipe: None,
            cs_bg: None,
            rs_pipe: None,
            rs_bg: None,
        },
        32,
        32,
        1,
    ) else {
        return;
    };
    let mid = ((16 * 32 + 16) * 4) as usize;
    eprintln!("spike_c mid={:?}", &pixels[mid..mid + 4]);
    assert!(
        pixels[mid + 1] > 200,
        "green channel from compute particle + storage texture"
    );
    assert!(
        pixels[mid + 2] > 140,
        "blue channel combines particle (0.25) + storage tex (0.4)"
    );
}

/// (d) Indexed mesh + vertex buffer + instanced buffer + Depth32Float offscreen pass blitted into slot.
#[test]
fn spike_d_mesh_vertex_instanced_and_depth() {
    struct MeshDepthTest {
        color_tex: Option<wgpu::Texture>,
        depth_tex: Option<wgpu::Texture>,
        vb: Option<wgpu::Buffer>,
        ib: Option<wgpu::Buffer>,
        inst: Option<wgpu::Buffer>,
        mesh_pipe: Option<wgpu::RenderPipeline>,
        blit_pipe: Option<wgpu::RenderPipeline>,
        blit_bg: Option<wgpu::BindGroup>,
    }

    impl Compositor<(u32, u32)> for MeshDepthTest {
        fn render(&mut self, f: &mut Frame<'_, (u32, u32)>) {
            let Some(slot) = f.effect_slot(SLOT) else {
                f.draw_ui();
                return;
            };
            let w = (slot.rect[2].round() as u32).max(1);
            let h = (slot.rect[3].round() as u32).max(1);
            if self.mesh_pipe.is_none() {
                let color_tex = f.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mesh-color"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let depth_tex = f.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mesh-depth"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth32Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                // Unit quad vertices (xy)
                let verts: [f32; 8] = [-0.8, -0.8, 0.8, -0.8, 0.8, 0.8, -0.8, 0.8];
                let mut vbytes = Vec::with_capacity(32);
                for v in verts {
                    vbytes.extend_from_slice(&v.to_ne_bytes());
                }
                let vb = f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("vb"),
                    size: vbytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                f.queue.write_buffer(&vb, 0, &vbytes);

                let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
                let mut ibytes = Vec::with_capacity(12);
                for idx in indices {
                    ibytes.extend_from_slice(&idx.to_ne_bytes());
                }
                let ib = f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ib"),
                    size: 16,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                f.queue.write_buffer(&ib, 0, &ibytes);

                // Instance 0: z = 0.2 (FRONT), GREEN. Drawn FIRST.
                // Instance 1: z = 0.8 (BACK),  RED.   Drawn SECOND -> must be occluded by depth test!
                let instances: [f32; 8] = [
                    0.2, 0.0, 1.0, 0.0, // front green
                    0.8, 1.0, 0.0, 0.0, // back red
                ];
                let mut inst_bytes = Vec::with_capacity(32);
                for v in instances {
                    inst_bytes.extend_from_slice(&v.to_ne_bytes());
                }
                let inst = f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("inst"),
                    size: inst_bytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                f.queue.write_buffer(&inst, 0, &inst_bytes);

                let wgsl = r#"
                    struct VsOut { @builtin(position) pos: vec4f, @location(0) col: vec3f }
                    @vertex fn vs(
                        @location(0) xy: vec2f,
                        @location(1) z_rgb: vec4f,
                    ) -> VsOut {
                        return VsOut(vec4f(xy, z_rgb.x, 1.0), z_rgb.yzw);
                    }
                    @fragment fn fs(v: VsOut) -> @location(0) vec4f {
                        return vec4f(v.col, 1.0);
                    }
                "#;
                let module = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-mesh"),
                    source: wgpu::ShaderSource::Wgsl(wgsl.into()),
                });
                let mesh_pipe = f
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("spike-mesh-pipe"),
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: &module,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[
                                Some(wgpu::VertexBufferLayout {
                                    array_stride: 8,
                                    step_mode: wgpu::VertexStepMode::Vertex,
                                    attributes: &[wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32x2,
                                        offset: 0,
                                        shader_location: 0,
                                    }],
                                }),
                                Some(wgpu::VertexBufferLayout {
                                    array_stride: 16,
                                    step_mode: wgpu::VertexStepMode::Instance,
                                    attributes: &[wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32x4,
                                        offset: 0,
                                        shader_location: 1,
                                    }],
                                }),
                            ],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &module,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: wgpu::TextureFormat::Rgba16Float,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(true),
                            depth_compare: Some(wgpu::CompareFunction::Less),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let blit_wgsl = r#"
                    struct VsOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
                    @vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
                        let p = array<vec2f, 3>(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
                        let pos = p[i];
                        return VsOut(vec4f(pos, 0., 1.), pos * 0.5 + 0.5);
                    }
                    @group(0) @binding(0) var t: texture_2d<f32>;
                    @group(0) @binding(1) var s: sampler;
                    @fragment fn fs(v: VsOut) -> @location(0) vec4f { return textureSample(t, s, v.uv); }
                "#;
                let blit_mod = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("spike-blit"),
                    source: wgpu::ShaderSource::Wgsl(blit_wgsl.into()),
                });
                let blit_pipe = f
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("spike-blit-pipe"),
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: &blit_mod,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &blit_mod,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: f.format,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let view = color_tex.create_view(&Default::default());
                let smp = f.device.create_sampler(&Default::default());
                let blit_bg = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &blit_pipe.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&smp),
                        },
                    ],
                });
                self.color_tex = Some(color_tex);
                self.depth_tex = Some(depth_tex);
                self.vb = Some(vb);
                self.ib = Some(ib);
                self.inst = Some(inst);
                self.mesh_pipe = Some(mesh_pipe);
                self.blit_pipe = Some(blit_pipe);
                self.blit_bg = Some(blit_bg);
            }
            let cview = self
                .color_tex
                .as_ref()
                .unwrap()
                .create_view(&Default::default());
            let dview = self
                .depth_tex
                .as_ref()
                .unwrap()
                .create_view(&Default::default());
            {
                let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mesh-depth"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &cview,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &dview,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(self.mesh_pipe.as_ref().unwrap());
                pass.set_vertex_buffer(0, self.vb.as_ref().unwrap().slice(..));
                pass.set_vertex_buffer(1, self.inst.as_ref().unwrap().slice(..));
                pass.set_index_buffer(
                    self.ib.as_ref().unwrap().slice(..),
                    wgpu::IndexFormat::Uint16,
                );
                pass.draw_indexed(0..6, 0, 0..2);
            }
            let blit_pipe = self.blit_pipe.as_ref().unwrap();
            let blit_bg = self.blit_bg.as_ref().unwrap();
            let clear = f.rt.clear_color();
            f.ui.prepare(
                f.device,
                f.queue,
                &mut f.rt.text.atlas,
                &f.rt.instances,
                f.size,
            );
            f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
                if site.mark != SLOT {
                    return;
                }
                pass.set_pipeline(blit_pipe);
                pass.set_bind_group(0, blit_bg, &[]);
                pass.draw(0..3, 0..1);
            });
        }
    }

    let Some((pixels, _, _, _)) = run_compositor_once(
        MeshDepthTest {
            color_tex: None,
            depth_tex: None,
            vb: None,
            ib: None,
            inst: None,
            mesh_pipe: None,
            blit_pipe: None,
            blit_bg: None,
        },
        32,
        32,
        1,
    ) else {
        return;
    };
    let mid = ((16 * 32 + 16) * 4) as usize;
    eprintln!("spike_d mid={:?}", &pixels[mid..mid + 4]);
    assert!(
        pixels[mid + 1] > 240 && pixels[mid] < 10,
        "front green instance must occlude back red instance"
    );
}

/// (e) Check `NativeSurface` import in `Frame::surface_texture`.
#[test]
fn spike_e_native_surface_import() {
    struct SurfaceProbe {
        surface: NativeSurface,
        imported_dims: Arc<Mutex<Option<(u32, u32)>>>,
    }
    impl Compositor<(u32, u32)> for SurfaceProbe {
        fn render(&mut self, f: &mut Frame<'_, (u32, u32)>) {
            if let Ok(Some(imp)) = f.surface_texture(&self.surface) {
                let sz = imp.texture().size();
                *self.imported_dims.lock().unwrap() = Some((sz.width, sz.height));
            }
            f.draw_ui();
        }
    }
    let surface = NativeSurface::new();
    let mut bgra = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        bgra.extend_from_slice(&[200, 100, 50, 255]);
    }
    surface
        .push_bytes(
            ByteFrame {
                width: 16,
                height: 16,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [bgra, Vec::new()],
            },
            1,
        )
        .unwrap();
    let dims = Arc::new(Mutex::new(None));
    let Some(_) = run_compositor_once(
        SurfaceProbe {
            surface,
            imported_dims: Arc::clone(&dims),
        },
        32,
        32,
        1,
    ) else {
        return;
    };
    assert_eq!(*dims.lock().unwrap(), Some((16, 16)));
}
