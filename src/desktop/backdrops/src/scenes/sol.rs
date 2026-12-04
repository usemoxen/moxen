//! Sol scene pipeline:
//! - `@compute` solar-wind plasma particle stream (`sol_wind.wgsl`, up to 1,600 particles, bypassed in Low)
//! - Close-orbit solar photosphere, corona, prominences & ocean planet (`sol.wgsl`)
//! - Instanced velocity-aligned solar-wind streak pass (`sol_wind_draw.wgsl`)

use rune::wgpu;

use crate::Quality;

const MAX_WIND: u32 = 1_600;
const WIND_STRIDE: u64 = 32; // WindParticle = 8 * f32

pub struct SolPipeline {
    sim_pipe: wgpu::ComputePipeline,
    sim_bg: wgpu::BindGroup,
    wind_ro_bg: wgpu::BindGroup,
    sun_pipe: wgpu::RenderPipeline,
    wind_dark: wgpu::RenderPipeline,
    wind_light: wgpu::RenderPipeline,
}

impl SolPipeline {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        let wind_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop-sol-wind-storage"),
            size: u64::from(MAX_WIND) * WIND_STRIDE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sim_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-sol-sim-bgl"),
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
        let wind_ro_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-sol-wind-ro-bgl"),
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
            label: Some("backdrop-sol-sim-bg"),
            layout: &sim_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wind_buf.as_entire_binding(),
            }],
        });
        let wind_ro_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop-sol-wind-ro-bg"),
            layout: &wind_ro_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wind_buf.as_entire_binding(),
            }],
        });

        let sim_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-sol-wind-sim-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/sol_wind.wgsl").into()),
        });
        let sim_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-sol-sim-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&sim_bgl)],
            immediate_size: 0,
        });
        let sim_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("backdrop-sol-wind-sim"),
            layout: Some(&sim_layout),
            module: &sim_shader,
            entry_point: Some("cs_wind"),
            compilation_options: Default::default(),
            cache: None,
        });

        let sun_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-sol-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/sol.wgsl").into()),
        });
        let sun_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-sol-sun-layout"),
            bind_group_layouts: &[Some(scene_bgl)],
            immediate_size: 0,
        });
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let sun_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("backdrop-sol-sun"),
            layout: Some(&sun_layout),
            vertex: wgpu::VertexState {
                module: &sun_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &sun_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: hdr_fmt,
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

        let wind_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-sol-wind-draw-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/sol_wind_draw.wgsl").into()),
        });
        let wind_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-sol-wind-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&wind_ro_bgl)],
            immediate_size: 0,
        });
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let mk_wind = |label, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&wind_layout),
                vertex: wgpu::VertexState {
                    module: &wind_shader,
                    entry_point: Some("vs_wind"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &wind_shader,
                    entry_point: Some("fs_wind"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: hdr_fmt,
                        blend: Some(blend),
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

        Self {
            sim_pipe,
            sim_bg,
            wind_ro_bg,
            sun_pipe,
            wind_dark: mk_wind("backdrop-sol-wind-dark", additive),
            wind_light: mk_wind(
                "backdrop-sol-wind-light",
                wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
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
        let count = match quality {
            Quality::High => MAX_WIND,
            Quality::Standard => 1_024,
            Quality::Low => 0,
        };

        if count > 0 {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("backdrop-sol-wind-compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.sim_pipe);
            cpass.set_bind_group(0, bg, &[]);
            cpass.set_bind_group(1, &self.sim_bg, &[]);
            cpass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-sol"),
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
        pass.set_pipeline(&self.sun_pipe);
        pass.draw(0..3, 0..1);

        if count > 0 {
            pass.set_pipeline(if dark {
                &self.wind_dark
            } else {
                &self.wind_light
            });
            pass.set_bind_group(1, &self.wind_ro_bg, &[]);
            pass.draw(0..6, 0..count);
        }
    }
}
