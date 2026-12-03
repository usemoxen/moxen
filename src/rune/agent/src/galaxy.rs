use rune::{Compositor, Frame, compose::DeviceKey, wgpu};

use crate::State;

pub const SLOT: u32 = 1;
const STARS: u32 = 2_000;
const STILL_POSE: f32 = 14.;
const CAMERA_SECONDS: f32 = 1.1;

#[derive(Default)]
pub struct Galaxy {
    gpu: Option<GpuScene>,
    progress: Option<f32>,
    time: f32,
    animating: bool,
}

impl Compositor<State> for Galaxy {
    fn render(&mut self, f: &mut Frame<'_, State>) {
        let Some(slot) = f.effect_slot(SLOT) else {
            self.animating = false;
            self.progress = None;
            f.draw_ui();
            return;
        };
        let [left, top, width, height] = slot.rect;
        let scale = slot.scale;
        let [dark, still, opus, _] = slot.data;
        let target = opus > 0.5;
        let reduced = still > 0.5;
        // The native host skips compositor calls while covered. Do not catch up that elapsed time.
        let dt = (f.dt as f32).clamp(0., 0.05);
        let destination = if target { 1. } else { 0. };
        let mut p = self.progress.unwrap_or(destination);
        if reduced {
            p = destination;
        } else if target {
            p = (p + dt / CAMERA_SECONDS).min(1.);
        } else {
            p = (p - dt / CAMERA_SECONDS).max(0.);
        }
        self.progress = Some(p);
        self.animating = !reduced && (target || p > 0.);
        if p <= 0. || width <= 0. || height <= 0. {
            f.draw_ui();
            return;
        }
        if !reduced {
            self.time += dt;
        }
        let amount = p * p * (3. - 2. * p);
        let held = if reduced { STILL_POSE } else { self.time };
        let zoom = if target {
            0.82 + 0.18 * amount
        } else {
            1. + 0.50 * (1. - amount)
        };
        let pointer = f.rt.pointer().and_then(|(x, y)| {
            let x = x - left / scale;
            let y = y - top / scale;
            (!reduced && x >= 0. && y >= 0. && x < width / scale && y < height / scale)
                .then_some((x, y))
        });
        let (x, y) = pointer.unwrap_or_default();
        let values = [
            width / scale,
            height / scale,
            held,
            dark,
            amount,
            zoom,
            f32::from(f.srgb_blend()),
            0.,
            x,
            y,
            f32::from(pointer.is_some()),
            0.,
        ];
        let mut bytes = [0; 48];
        for (value, chunk) in values.iter().zip(bytes.chunks_exact_mut(4)) {
            chunk.copy_from_slice(&value.to_ne_bytes());
        }
        let key = f.device_key();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| gpu.key != key || gpu.format != f.format)
        {
            self.gpu = Some(GpuScene::new(f.device, key, f.format));
        }
        let gpu = self.gpu.as_ref().expect("GPU scene just initialized");
        f.write_buffer(&gpu.buffer, 0, &bytes);
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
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
            pass.set_viewport(
                left - site.origin[0],
                top - site.origin[1],
                width,
                height,
                0.,
                1.,
            );
            pass.set_pipeline(&gpu.sky);
            pass.set_bind_group(0, &gpu.uniforms, &[]);
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&gpu.stars);
            pass.draw(0..6, 0..STARS);
        });
    }

    fn animating(&self) -> bool {
        self.animating
    }

    fn draws_own(&self) -> bool {
        self.progress.is_some_and(|p| p > 0.)
    }

    fn release_gpu(&mut self) {
        self.gpu = None;
    }
}

struct GpuScene {
    key: DeviceKey,
    format: wgpu::TextureFormat,
    buffer: wgpu::Buffer,
    uniforms: wgpu::BindGroup,
    sky: wgpu::RenderPipeline,
    stars: wgpu::RenderPipeline,
}

impl GpuScene {
    fn new(device: &wgpu::Device, key: DeviceKey, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Opus backdrop"),
            source: wgpu::ShaderSource::Wgsl(include_str!("galaxy.wgsl").into()),
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Galaxy frame"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniforms = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &uniforms_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&uniforms_layout)],
            immediate_size: 0,
        });
        let pipeline = |vertex, fragment, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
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
        let sky = pipeline("sky_vertex", "sky_fragment", None);
        let stars = pipeline(
            "star_vertex",
            "star_fragment",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        Self {
            key,
            format,
            buffer,
            uniforms,
            sky,
            stars,
        }
    }
}
