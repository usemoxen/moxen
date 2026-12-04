//! Haiku scene pipeline:
//! - `@compute` 2D shallow-water wave-equation pond simulation (`haiku_pond.wgsl`,
//!   256x64 Rgba16Float ping-pong storage textures, bypassed in Low)
//! - Lacquer/maki-e branch, normal-refracted pond reflections, seasonal kigo,
//!   and vermillion hanko seal (`haiku.wgsl`)

use rune::wgpu;

use crate::Quality;

const POND_W: u32 = 256;
const POND_H: u32 = 64;

pub struct HaikuPipeline {
    sim_pipe: wgpu::ComputePipeline,
    // sim_bgs[0]: read A -> write B; sim_bgs[1]: read B -> write A
    sim_bgs: [wgpu::BindGroup; 2],
    // draw_bgs[0]: sample A; draw_bgs[1]: sample B
    draw_bgs: [wgpu::BindGroup; 2],
    render_pipe: wgpu::RenderPipeline,
    front: usize,
}

impl HaikuPipeline {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        let mk_tex = |label| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: POND_W,
                    height: POND_H,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            });
            tex.create_view(&wgpu::TextureViewDescriptor::default())
        };
        let view_a = mk_tex("backdrop-haiku-pond-a");
        let view_b = mk_tex("backdrop-haiku-pond-b");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop-haiku-pond-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let sim_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-haiku-sim-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-haiku-draw-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let mk_sim_bg = |label, src: &wgpu::TextureView, dst: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &sim_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(dst),
                    },
                ],
            })
        };
        let mk_draw_bg = |label, src: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &draw_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };

        let sim_bgs = [
            mk_sim_bg("backdrop-haiku-sim-ab", &view_a, &view_b),
            mk_sim_bg("backdrop-haiku-sim-ba", &view_b, &view_a),
        ];
        let draw_bgs = [
            mk_draw_bg("backdrop-haiku-draw-a", &view_a),
            mk_draw_bg("backdrop-haiku-draw-b", &view_b),
        ];

        let sim_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-haiku-pond-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/haiku_pond.wgsl").into()),
        });
        let sim_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-haiku-sim-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&sim_bgl)],
            immediate_size: 0,
        });
        let sim_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("backdrop-haiku-pond-sim"),
            layout: Some(&sim_layout),
            module: &sim_shader,
            entry_point: Some("cs_pond"),
            compilation_options: Default::default(),
            cache: None,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-haiku-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/haiku.wgsl").into()),
        });
        let render_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-haiku-render-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&draw_bgl)],
            immediate_size: 0,
        });
        let render_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("backdrop-haiku-render"),
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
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

        Self {
            sim_pipe,
            sim_bgs,
            draw_bgs,
            render_pipe,
            front: 0,
        }
    }

    pub fn draw(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bg: &wgpu::BindGroup,
        quality: Quality,
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        if quality != Quality::Low {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("backdrop-haiku-pond-compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.sim_pipe);
            cpass.set_bind_group(0, bg, &[]);
            cpass.set_bind_group(1, &self.sim_bgs[self.front], &[]);
            cpass.dispatch_workgroups(POND_W.div_ceil(8), POND_H.div_ceil(8), 1);
            // Flip ping-pong so the render pass samples the freshly written texture
            self.front ^= 1;
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-haiku"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: ts,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, bg, &[]);
        pass.set_bind_group(1, &self.draw_bgs[self.front], &[]);
        pass.set_pipeline(&self.render_pipe);
        pass.draw(0..3, 0..1);
    }
}
