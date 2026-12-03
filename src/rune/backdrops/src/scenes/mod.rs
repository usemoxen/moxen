//! Scene uniform layout and lazy pipeline registry for all 13 model scenes.

pub mod astra;
pub mod lepidoptera;
pub mod luna;
pub mod opus;

use rune::wgpu;

use crate::catalog::{SceneId, SceneVariant};
use crate::textures::ProceduralTextures;
use crate::{BackdropTheme, PointerState, Quality};

/// 64-byte uniform buffer shared by every scene shader.
#[derive(Clone, Copy, Debug)]
pub struct SceneUniforms {
    pub size: [f32; 2],
    pub time: f32,
    pub dark: f32,
    pub quality: f32,
    pub variant: f32,
    pub pointer: [f32; 2],
    pub pointer_vel: [f32; 2],
    pub pointer_active: f32,
    pub scale: f32,
    pub extra: [f32; 4],
}

impl SceneUniforms {
    pub const BYTE_SIZE: u64 = 64;

    #[allow(clippy::too_many_arguments)]
    pub fn from_input(
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        time: f32,
        theme: BackdropTheme,
        quality: Quality,
        variant: SceneVariant,
        pointer: PointerState,
    ) -> Self {
        Self {
            size: [width_pt.max(1.0), height_pt.max(1.0)],
            time,
            dark: match theme {
                BackdropTheme::Dark => 1.0,
                BackdropTheme::Light => 0.0,
            },
            quality: match quality {
                Quality::Low => 0.0,
                Quality::Standard => 1.0,
                Quality::High => 2.0,
            },
            variant: (variant as u32) as f32,
            pointer: [pointer.x, pointer.y],
            pointer_vel: [pointer.vx, pointer.vy],
            pointer_active: if pointer.active { 1.0 } else { 0.0 },
            scale,
            extra: [0.0; 4],
        }
    }

    pub fn to_bytes(self) -> [u8; 64] {
        let vals = [
            self.size[0],
            self.size[1],
            self.time,
            self.dark,
            self.quality,
            self.variant,
            self.pointer[0],
            self.pointer[1],
            self.pointer_vel[0],
            self.pointer_vel[1],
            self.pointer_active,
            self.scale,
            self.extra[0],
            self.extra[1],
            self.extra[2],
            self.extra[3],
        ];
        let mut out = [0u8; 64];
        for (v, chunk) in vals.iter().zip(out.chunks_exact_mut(4)) {
            chunk.copy_from_slice(&v.to_ne_bytes());
        }
        out
    }
}

/// Simple fullscreen fragment-shader pipeline helper for single-pass HDR scenes.
#[allow(dead_code)]
pub struct FullscreenScene {
    pipe: wgpu::RenderPipeline,
    label: &'static str,
}

#[allow(dead_code)]
impl FullscreenScene {
    pub fn new(
        device: &wgpu::Device,
        scene_bgl: &wgpu::BindGroupLayout,
        label: &'static str,
        wgsl: &str,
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
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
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
        Self { pipe, label }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bg: &wgpu::BindGroup,
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(self.label),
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
        pass.set_pipeline(&self.pipe);
        pass.draw(0..3, 0..1);
    }
}

pub struct SceneRegistry {
    pub bgl: wgpu::BindGroupLayout,
    pub ubuf_curr: wgpu::Buffer,
    pub ubuf_prev: wgpu::Buffer,
    pub bg_curr: wgpu::BindGroup,
    pub bg_prev: wgpu::BindGroup,
    opus: Option<opus::OpusPipeline>,
    sonnet: Option<FullscreenScene>,
    sol: Option<FullscreenScene>,
    haiku: Option<FullscreenScene>,
    fable: Option<lepidoptera::LepidopteraPipeline>,
    mythos: Option<lepidoptera::LepidopteraPipeline>,
    astra: Option<astra::AstraPipeline>,
    terra: Option<FullscreenScene>,
    luna: Option<luna::LunaPipeline>,
    hydrogen: Option<FullscreenScene>,
    neon: Option<FullscreenScene>,
    argon: Option<FullscreenScene>,
    carbon: Option<FullscreenScene>,
}

impl SceneRegistry {
    pub fn new(device: &wgpu::Device, textures: &ProceduralTextures) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-scene-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mk_ubuf = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: SceneUniforms::BYTE_SIZE,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let ubuf_curr = mk_ubuf("backdrop-scene-ubuf-curr");
        let ubuf_prev = mk_ubuf("backdrop-scene-ubuf-prev");
        let mk_bg = |label, ubuf: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&textures.noise_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&textures.linear_repeat),
                    },
                ],
            })
        };
        let bg_curr = mk_bg("backdrop-scene-bg-curr", &ubuf_curr);
        let bg_prev = mk_bg("backdrop-scene-bg-prev", &ubuf_prev);
        Self {
            bgl,
            ubuf_curr,
            ubuf_prev,
            bg_curr,
            bg_prev,
            opus: None,
            sonnet: None,
            sol: None,
            haiku: None,
            fable: None,
            mythos: None,
            astra: None,
            terra: None,
            luna: None,
            hydrogen: None,
            neon: None,
            argon: None,
            carbon: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: SceneId,
        uniforms: SceneUniforms,
        quality: Quality,
        is_prev: bool,
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let ubuf = if is_prev {
            &self.ubuf_prev
        } else {
            &self.ubuf_curr
        };
        let bg = if is_prev {
            &self.bg_prev
        } else {
            &self.bg_curr
        };
        queue.write_buffer(ubuf, 0, &uniforms.to_bytes());
        let dark = uniforms.dark > 0.5;
        match scene {
            SceneId::Sonnet => {
                let pipe = self.sonnet.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-sonnet",
                        include_str!("../shaders/sonnet.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Sol => {
                let pipe = self.sol.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-sol",
                        include_str!("../shaders/sol.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Haiku => {
                let pipe = self.haiku.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-haiku",
                        include_str!("../shaders/haiku.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Fable => {
                let pipe = self.fable.get_or_insert_with(|| {
                    lepidoptera::LepidopteraPipeline::new(
                        device,
                        &self.bgl,
                        "backdrop-fable",
                        include_str!("../shaders/fable.wgsl"),
                        22,
                        false,
                    )
                });
                pipe.draw(encoder, target, bg, dark, quality, ts);
            }
            SceneId::Mythos => {
                let pipe = self.mythos.get_or_insert_with(|| {
                    lepidoptera::LepidopteraPipeline::new(
                        device,
                        &self.bgl,
                        "backdrop-mythos",
                        include_str!("../shaders/mythos.wgsl"),
                        20,
                        true,
                    )
                });
                pipe.draw(encoder, target, bg, dark, quality, ts);
            }
            SceneId::Astra => {
                let pipe = self
                    .astra
                    .get_or_insert_with(|| astra::AstraPipeline::new(device, &self.bgl));
                pipe.draw(encoder, target, bg, dark, quality, ts);
            }
            SceneId::Terra => {
                let pipe = self.terra.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-terra",
                        include_str!("../shaders/terra.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Luna => {
                let pipe = self
                    .luna
                    .get_or_insert_with(|| luna::LunaPipeline::new(device, &self.bgl));
                pipe.draw(encoder, target, bg, dark, quality, ts);
            }
            SceneId::Hydrogen => {
                let pipe = self.hydrogen.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-hydrogen",
                        include_str!("../shaders/hydrogen.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Neon => {
                let pipe = self.neon.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-neon",
                        include_str!("../shaders/neon.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Argon => {
                let pipe = self.argon.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-argon",
                        include_str!("../shaders/argon.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Carbon => {
                let pipe = self.carbon.get_or_insert_with(|| {
                    FullscreenScene::new(
                        device,
                        &self.bgl,
                        "backdrop-carbon",
                        include_str!("../shaders/carbon.wgsl"),
                    )
                });
                pipe.draw(encoder, target, bg, ts);
            }
            SceneId::Opus => {
                let pipe = self
                    .opus
                    .get_or_insert_with(|| opus::OpusPipeline::new(device, &self.bgl));
                pipe.draw(encoder, target, bg, dark, quality, ts);
            }
        }
    }
}
