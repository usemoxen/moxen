//! Instanced specimen-plate pipeline used by Fable (butterflies/hawk moths) and Mythos (luminous moths).

use rune::wgpu;

use crate::Quality;

pub struct LepidopteraPipeline {
    bg: wgpu::RenderPipeline,
    specimen_dark: wgpu::RenderPipeline,
    specimen_light: wgpu::RenderPipeline,
    base_count: u32,
}

impl LepidopteraPipeline {
    pub fn new(
        device: &wgpu::Device,
        scene_bgl: &wgpu::BindGroupLayout,
        label: &'static str,
        wgsl: &str,
        base_count: u32,
        additive_dark: bool,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(scene_bgl)],
            immediate_size: 0,
        });
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let mk = |entry_vs, entry_fs, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry_vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_fs),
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
        let dark_blend = if additive_dark {
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }
        } else {
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
        };
        Self {
            bg: mk("vs_bg", "fs_bg", None),
            specimen_dark: mk("vs_specimen", "fs_specimen", Some(dark_blend)),
            specimen_light: mk(
                "vs_specimen",
                "fs_specimen",
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            base_count,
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
            Quality::High => self.base_count,
            Quality::Standard => self.base_count,
            Quality::Low => (self.base_count / 2).max(8),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop-lepidoptera"),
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
        pass.set_pipeline(&self.bg);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(if dark {
            &self.specimen_dark
        } else {
            &self.specimen_light
        });
        pass.draw(0..6, 0..count);
    }
}
