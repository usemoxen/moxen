//! Shared HDR render targets, dual-Kawase bloom pyramid, and final composite/tonemap pass.

use rune::wgpu;

use crate::textures::ProceduralTextures;

const BLOOM_LEVELS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PostUniforms {
    pub size: [f32; 2],
    pub texel: [f32; 2],
    pub dark: f32,
    pub transition_p: f32,
    pub has_prev: f32,
    pub bloom_strength: f32,
    pub bloom_threshold: f32,
    pub srgb_blend: f32,
    pub time: f32,
    pub opacity: f32,
}

impl PostUniforms {
    pub fn to_bytes(self) -> [u8; 48] {
        let vals = [
            self.size[0],
            self.size[1],
            self.texel[0],
            self.texel[1],
            self.dark,
            self.transition_p,
            self.has_prev,
            self.bloom_strength,
            self.bloom_threshold,
            self.srgb_blend,
            self.time,
            self.opacity,
        ];
        let mut out = [0u8; 48];
        for (v, chunk) in vals.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()) {
            chunk.copy_from_slice(&v.to_ne_bytes());
        }
        out
    }
}

pub struct PostTargets {
    pub width: u32,
    pub height: u32,
    pub _hdr_curr: wgpu::Texture,
    pub hdr_curr_view: wgpu::TextureView,
    pub _hdr_prev: wgpu::Texture,
    pub hdr_prev_view: wgpu::TextureView,
    pub _depth: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
    pub _bloom_tex: [wgpu::Texture; BLOOM_LEVELS],
    pub bloom_views: [wgpu::TextureView; BLOOM_LEVELS],
    pub bloom_dims: [(u32, u32); BLOOM_LEVELS],
}

impl PostTargets {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let mk_hdr = |label, tw, th| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: tw,
                    height: th,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let hdr_curr = mk_hdr("backdrop-hdr-curr", w, h);
        let hdr_prev = mk_hdr("backdrop-hdr-prev", w, h);
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop-depth"),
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

        let mut dims = [(1u32, 1u32); BLOOM_LEVELS];
        let mut bw = w;
        let mut bh = h;
        for d in &mut dims {
            bw = bw.div_ceil(2).max(1);
            bh = bh.div_ceil(2).max(1);
            *d = (bw, bh);
        }
        let bloom_tex = [
            mk_hdr("backdrop-bloom-0", dims[0].0, dims[0].1),
            mk_hdr("backdrop-bloom-1", dims[1].0, dims[1].1),
            mk_hdr("backdrop-bloom-2", dims[2].0, dims[2].1),
            mk_hdr("backdrop-bloom-3", dims[3].0, dims[3].1),
        ];
        let bloom_views = [
            bloom_tex[0].create_view(&Default::default()),
            bloom_tex[1].create_view(&Default::default()),
            bloom_tex[2].create_view(&Default::default()),
            bloom_tex[3].create_view(&Default::default()),
        ];
        let hdr_curr_view = hdr_curr.create_view(&Default::default());
        let hdr_prev_view = hdr_prev.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        Self {
            width: w,
            height: h,
            _hdr_curr: hdr_curr,
            hdr_curr_view,
            _hdr_prev: hdr_prev,
            hdr_prev_view,
            _depth: depth,
            depth_view,
            _bloom_tex: bloom_tex,
            bloom_views,
            bloom_dims: dims,
        }
    }
}

pub struct PostPipeline {
    pub bgl: wgpu::BindGroupLayout,
    pub prefilter: wgpu::RenderPipeline,
    pub down: wgpu::RenderPipeline,
    pub up: wgpu::RenderPipeline,
    pub composite: wgpu::RenderPipeline,
    pub composite_format: wgpu::TextureFormat,
    /// Dedicated uniform buffers per pass (1 prefilter + 3 down + 3 up + 1 composite = 8)
    /// so queue writes never clobber an earlier pass's texel size in the same encoder.
    pub ubufs: [wgpu::Buffer; 8],
}

impl PostPipeline {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-post-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-post-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                smp_entry(5),
                smp_entry(6),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-post-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let mk = |entry, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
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
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let prefilter = mk("fs_bloom_prefilter", hdr_fmt, None);
        let down = mk("fs_bloom_down", hdr_fmt, None);
        let up = mk("fs_bloom_up", hdr_fmt, Some(additive));
        let composite = mk(
            "fs_composite",
            target_format,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let ubufs = std::array::from_fn(|i| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(if i == 7 {
                    "backdrop-post-composite-ubuf"
                } else {
                    "backdrop-post-bloom-ubuf"
                }),
                size: 48,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        Self {
            bgl,
            prefilter,
            down,
            up,
            composite,
            composite_format: target_format,
            ubufs,
        }
    }

    pub fn run_bloom(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        targets: &PostTargets,
        textures: &ProceduralTextures,
        base_uniforms: PostUniforms,
    ) {
        // Prefilter hdr_curr -> bloom[0]
        let mut u = base_uniforms;
        u.texel = [1.0 / targets.width as f32, 1.0 / targets.height as f32];
        queue.write_buffer(&self.ubufs[0], 0, &u.to_bytes());
        let bg0 = self.bind_group(
            device,
            &self.ubufs[0],
            &targets.hdr_curr_view,
            &targets.hdr_prev_view,
            &targets.bloom_views[1],
            textures,
        );
        draw_full(
            encoder,
            "bloom-prefilter",
            &targets.bloom_views[0],
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            &self.prefilter,
            &bg0,
        );

        // Downsample bloom[i] -> bloom[i+1]
        for i in 0..(BLOOM_LEVELS - 1) {
            let (sw, sh) = targets.bloom_dims[i];
            let mut du = base_uniforms;
            du.texel = [1.0 / sw as f32, 1.0 / sh as f32];
            queue.write_buffer(&self.ubufs[1 + i], 0, &du.to_bytes());
            let bg = self.bind_group(
                device,
                &self.ubufs[1 + i],
                &targets.bloom_views[i],
                &targets.hdr_prev_view,
                &targets.bloom_views[i],
                textures,
            );
            draw_full(
                encoder,
                "bloom-down",
                &targets.bloom_views[i + 1],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                &self.down,
                &bg,
            );
        }

        // Upsample bloom[i+1] -> bloom[i] (additive onto existing mip)
        for i in (0..(BLOOM_LEVELS - 1)).rev() {
            let (sw, sh) = targets.bloom_dims[i + 1];
            let mut uu = base_uniforms;
            uu.texel = [1.0 / sw as f32, 1.0 / sh as f32];
            queue.write_buffer(&self.ubufs[4 + i], 0, &uu.to_bytes());
            let bg = self.bind_group(
                device,
                &self.ubufs[4 + i],
                &targets.bloom_views[i + 1],
                &targets.hdr_prev_view,
                &targets.bloom_views[i + 1],
                textures,
            );
            draw_full(
                encoder,
                "bloom-up",
                &targets.bloom_views[i],
                wgpu::LoadOp::Load,
                &self.up,
                &bg,
            );
        }
    }

    pub fn composite_bind_group(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        targets: &PostTargets,
        textures: &ProceduralTextures,
        uniforms: PostUniforms,
    ) -> wgpu::BindGroup {
        queue.write_buffer(&self.ubufs[7], 0, &uniforms.to_bytes());
        self.bind_group(
            device,
            &self.ubufs[7],
            &targets.hdr_curr_view,
            &targets.hdr_prev_view,
            &targets.bloom_views[0],
            textures,
        )
    }

    fn bind_group(
        &self,
        device: &wgpu::Device,
        ubuf: &wgpu::Buffer,
        src: &wgpu::TextureView,
        prev: &wgpu::TextureView,
        bloom: &wgpu::TextureView,
        textures: &ProceduralTextures,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop-post-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(prev),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(bloom),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&textures.dither_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&textures.linear_clamp),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&textures.linear_repeat),
                },
            ],
        })
    }
}

fn draw_full(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    pipe: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bg, &[]);
    pass.draw(0..3, 0..1);
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn smp_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}
