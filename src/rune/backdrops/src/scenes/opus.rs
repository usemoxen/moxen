//! Opus spiral galaxy scene pipeline (sky nebula + instanced Gaussian/diffraction stars).

use rune::wgpu;

use crate::Quality;

pub struct OpusPipeline {
    sky: wgpu::RenderPipeline,
    stars_dark: wgpu::RenderPipeline,
    stars_light: wgpu::RenderPipeline,
}

impl OpusPipeline {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-opus-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/opus.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-opus-layout"),
            bind_group_layouts: &[Some(scene_bgl)],
            immediate_size: 0,
        });
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let mk = |label, vs, fs, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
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
            sky: mk("opus-sky", "vs_sky", "fs_sky", None),
            stars_dark: mk("opus-stars-dark", "vs_star", "fs_star", Some(additive)),
            stars_light: mk(
                "opus-stars-light",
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
            Quality::High => 3_200,
            Quality::Standard => 2_000,
            Quality::Low => 700,
        };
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
        pass.draw(0..6, 0..stars);
    }
}
