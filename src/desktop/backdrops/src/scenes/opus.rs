//! Opus spiral galaxy scene pipeline:
//! - `@compute` star/tidal-deflection simulation (`opus_sim.wgsl`, 4,096 particles, bypassed in Low)
//! - Domain-warped nebula & dust-lane sky pass (`vs_sky` / `fs_sky`)
//! - Instanced Gaussian/diffraction star pass reading live compute state (`vs_star` / `fs_star`)

use rune::wgpu;

use crate::Quality;

const MAX_STARS: u32 = 4_096;
const STAR_STRIDE: u64 = 32; // StarState = 8 * f32

pub struct OpusPipeline {
    sim_pipe: wgpu::ComputePipeline,
    sim_bg: wgpu::BindGroup,
    star_ro_bg: wgpu::BindGroup,
    sky: wgpu::RenderPipeline,
    stars_dark: wgpu::RenderPipeline,
    stars_light: wgpu::RenderPipeline,
}

impl OpusPipeline {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        let star_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop-opus-stars-storage"),
            size: u64::from(MAX_STARS) * STAR_STRIDE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sim_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-opus-sim-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let star_ro_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-opus-star-ro-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let sim_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop-opus-sim-bg"),
            layout: &sim_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: star_buf.as_entire_binding(),
            }],
        });
        let star_ro_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop-opus-star-ro-bg"),
            layout: &star_ro_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: star_buf.as_entire_binding(),
            }],
        });

        let sim_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-opus-sim-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/opus_sim.wgsl").into()),
        });
        let sim_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-opus-sim-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&sim_bgl)],
            immediate_size: 0,
        });
        let sim_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("backdrop-opus-sim"),
            layout: Some(&sim_layout),
            module: &sim_shader,
            entry_point: Some("cs_main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-opus-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/opus.wgsl").into()),
        });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-opus-sky-layout"),
            bind_group_layouts: &[Some(scene_bgl)],
            immediate_size: 0,
        });
        let star_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-opus-star-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&star_ro_bgl)],
            immediate_size: 0,
        });

        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let mk = |label, layout: &wgpu::PipelineLayout, vs, fs, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: hdr_fmt,
                        blend,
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
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        Self {
            sim_pipe,
            sim_bg,
            star_ro_bg,
            sky: mk("opus-sky", &sky_layout, "vs_sky", "fs_sky", None),
            stars_dark: mk(
                "opus-stars-dark",
                &star_layout,
                "vs_star",
                "fs_star",
                Some(additive),
            ),
            stars_light: mk(
                "opus-stars-light",
                &star_layout,
                "vs_star",
                "fs_star",
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
        }
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bg: &wgpu::BindGroup,
        dark: bool,
        quality: Quality,
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let stars = match quality {
            Quality::High => MAX_STARS,
            Quality::Standard => 2_560,
            Quality::Low => 700,
        };

        // Run GPU compute tidal/Keplerian simulation in Standard and High (bypassed in Low)
        if quality != Quality::Low {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("backdrop-opus-compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.sim_pipe);
            cpass.set_bind_group(0, bg, &[]);
            cpass.set_bind_group(1, &self.sim_bg, &[]);
            cpass.dispatch_workgroups(stars.div_ceil(64), 1, 1);
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-opus"),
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
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);

        pass.set_pipeline(if dark {
            &self.stars_dark
        } else {
            &self.stars_light
        });
        pass.set_bind_group(1, &self.star_ro_bg, &[]);
        pass.draw(0..6, 0..stars);
    }
}
