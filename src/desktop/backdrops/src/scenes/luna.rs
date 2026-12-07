//! Luna pipeline: Moon + night Earth sky pass + real triangle-strip folded aurora ribbon meshes.

use rune::wgpu;

use crate::Quality;

const AURORA_SEGMENTS: u32 = 96;

pub struct LunaPipeline {
    sky: wgpu::RenderPipeline,
    aurora_dark: wgpu::RenderPipeline,
    aurora_light: wgpu::RenderPipeline,
}

impl LunaPipeline {
    pub fn new(
        device: &wgpu::Device,
        scene_bgl: &wgpu::BindGroupLayout,
        earth_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-luna-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/luna.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-luna-layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(earth_bgl)],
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
            sky: mk("luna-sky", "vs_sky", "fs_sky", None),
            aurora_dark: mk("luna-aurora-dark", "vs_aurora", "fs_aurora", Some(additive)),
            aurora_light: mk(
                "luna-aurora-light",
                "vs_aurora",
                "fs_aurora",
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bg: &wgpu::BindGroup,
        earth_bg: &wgpu::BindGroup,
        dark: bool,
        quality: Quality,
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let layers = match quality {
            Quality::High => 4,
            Quality::Standard => 3,
            Quality::Low => 2,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-luna"),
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
        pass.set_bind_group(1, earth_bg, &[]);
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(if dark {
            &self.aurora_dark
        } else {
            &self.aurora_light
        });
        pass.draw(0..(AURORA_SEGMENTS * 6), 0..layers);
    }
}
