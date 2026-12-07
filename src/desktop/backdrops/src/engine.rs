//! Core GPU backdrop renderer, adaptive quality controller, and GPU/CPU timing telemetry.

use std::time::Instant;

use rune::compose::DeviceKey;
use rune::wgpu;

use crate::bloom::{PostPipeline, PostTargets, PostUniforms};
use crate::catalog::{SceneId, SceneVariant};
use crate::scenes::{SceneRegistry, SceneUniforms};
use crate::sky;
use crate::textures::ProceduralTextures;
use crate::{BackdropTheme, PointerState, Quality};

/// Deterministic still-frame timestamp used when OS reduced motion is active.
pub const STILL_POSE: f32 = 14.0;
/// Duration of the GPU model-to-model camera/crossfade transition in seconds.
pub const TRANSITION_SECONDS: f32 = 1.1;
/// Pointer inactivity threshold before dropping offscreen redraw cadence from 60 to 30 fps.
pub const IDLE_SECONDS: f32 = 3.0;
/// Target GPU frame budget in milliseconds at 1440×900@2x before adaptive step-down.
pub const GPU_BUDGET_MS: f64 = 4.0;

#[derive(Clone, Copy, Debug)]
pub struct FrameInput {
    pub width_px: u32,
    pub height_px: u32,
    pub scale: f32,
    pub time: f32,
    pub dt: f32,
    pub theme: BackdropTheme,
    pub reduced_motion: bool,
    pub srgb_blend: bool,
    pub opacity: f32,
    pub pointer: PointerState,
    pub variant: SceneVariant,
    /// Optional wall-clock Unix timestamp (seconds) for deterministic captures; `None` uses live time.
    pub wall_clock_s: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct TimingSummary {
    pub frames: usize,
    pub cpu_p50_ms: f64,
    pub cpu_p99_ms: f64,
    pub gpu_p50_ms: Option<f64>,
    pub gpu_p99_ms: Option<f64>,
}

struct GpuState {
    key: DeviceKey,
    textures: ProceduralTextures,
    scenes: SceneRegistry,
    post: PostPipeline,
    targets: Option<PostTargets>,
    query_set: Option<wgpu::QuerySet>,
    query_resolve: Option<wgpu::Buffer>,
    query_readback: Option<wgpu::Buffer>,
    timestamp_period: f32,
    last_composite_bg: Option<wgpu::BindGroup>,
}

impl GpuState {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: DeviceKey,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let textures = ProceduralTextures::new(device, queue);
        let scenes = SceneRegistry::new(device, &textures);
        let post = PostPipeline::new(device, target_format);
        let has_ts = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let (query_set, query_resolve, query_readback, timestamp_period) = if has_ts {
            let qs = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("backdrop-ts-queries"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            });
            let resolve = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("backdrop-ts-resolve"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("backdrop-ts-readback"),
                size: 16,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            (
                Some(qs),
                Some(resolve),
                Some(readback),
                queue.get_timestamp_period(),
            )
        } else {
            (None, None, None, 1.0)
        };
        Self {
            key,
            textures,
            scenes,
            post,
            targets: None,
            query_set,
            query_resolve,
            query_readback,
            timestamp_period,
            last_composite_bg: None,
        }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let needs = self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if needs {
            self.targets = Some(PostTargets::new(device, width, height));
            self.last_composite_bg = None;
        }
    }
}

/// Self-contained GPU backdrop renderer managing scene state, 1.1 s GPU transitions,
/// adaptive quality, idle frame pacing, and timing telemetry.
pub struct BackdropEngine {
    scene: SceneId,
    prev_scene: Option<SceneId>,
    transition_elapsed: f32,
    explicit_transition_p: Option<f32>,
    requested_quality: Quality,
    effective_quality: Quality,
    adaptive: bool,
    over_budget_streak: u32,
    since_hdr_render: f32,
    last_render_key: Option<(SceneId, SceneVariant, BackdropTheme, Quality, u32, u32)>,
    gpu: Option<GpuState>,
    cpu_samples_ms: Vec<f64>,
    gpu_samples_ms: Vec<f64>,
}

impl BackdropEngine {
    /// Create a backdrop engine starting on `scene`.
    pub fn new(scene: SceneId) -> Self {
        Self {
            scene,
            prev_scene: None,
            transition_elapsed: TRANSITION_SECONDS,
            explicit_transition_p: None,
            requested_quality: Quality::Standard,
            effective_quality: Quality::Standard,
            adaptive: true,
            over_budget_streak: 0,
            since_hdr_render: 1.0,
            last_render_key: None,
            gpu: None,
            cpu_samples_ms: Vec::new(),
            gpu_samples_ms: Vec::new(),
        }
    }

    pub fn scene(&self) -> SceneId {
        self.scene
    }

    pub fn quality(&self) -> Quality {
        self.effective_quality
    }

    pub fn set_quality(&mut self, quality: Quality, adaptive: bool) {
        self.requested_quality = quality;
        self.effective_quality = quality;
        self.adaptive = adaptive;
        self.over_budget_streak = 0;
    }

    /// Switch to `next` with a 1.1 s GPU camera/crossfade transition (or immediately if `reduced_motion`).
    pub fn set_scene(&mut self, next: SceneId, reduced_motion: bool) {
        if next == self.scene {
            return;
        }
        if reduced_motion {
            self.prev_scene = None;
            self.transition_elapsed = TRANSITION_SECONDS;
        } else {
            self.prev_scene = Some(self.scene);
            self.transition_elapsed = 0.0;
        }
        self.scene = next;
        self.explicit_transition_p = None;
        self.last_render_key = None;
    }

    /// Force a specific mid-transition snapshot (`prev -> curr` at progress `0..=1`) for visual testing.
    pub fn set_explicit_transition(&mut self, prev: SceneId, curr: SceneId, progress: f32) {
        self.prev_scene = Some(prev);
        self.scene = curr;
        self.explicit_transition_p = Some(progress.clamp(0.0, 1.0));
        self.last_render_key = None;
    }

    pub fn is_transitioning(&self) -> bool {
        self.prev_scene.is_some()
    }

    /// Advance transition clock by `dt`.
    pub fn step_transition(&mut self, dt: f32, reduced_motion: bool) {
        if self.explicit_transition_p.is_some() {
            return;
        }
        if reduced_motion {
            self.prev_scene = None;
            self.transition_elapsed = TRANSITION_SECONDS;
            return;
        }
        if self.prev_scene.is_some() {
            self.transition_elapsed += dt;
            if self.transition_elapsed >= TRANSITION_SECONDS {
                self.prev_scene = None;
                self.transition_elapsed = TRANSITION_SECONDS;
            }
        }
    }

    fn eased_transition_p(&self) -> f32 {
        let raw = if let Some(p) = self.explicit_transition_p {
            p
        } else if self.prev_scene.is_some() {
            (self.transition_elapsed / TRANSITION_SECONDS).clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Cubic easeInOut matching the web prototype's camera move
        if raw < 0.5 {
            4.0 * raw * raw * raw
        } else {
            1.0 - (-2.0 * raw + 2.0).powi(3) / 2.0
        }
    }

    /// Record offscreen HDR + bloom passes into `encoder` and prepare the composite bind group.
    /// Call this BEFORE opening Rune's `Renderer::draw_with` pass.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        key: DeviceKey,
        target_format: wgpu::TextureFormat,
        input: FrameInput,
        record_timestamps: bool,
    ) {
        let cpu_start = Instant::now();
        let needs_rebuild = self
            .gpu
            .as_ref()
            .is_none_or(|g| g.key != key || g.post.composite_format != target_format);
        if needs_rebuild {
            self.gpu = Some(GpuState::new(device, queue, key, target_format));
            self.last_render_key = None;
        }

        let quality = self.effective_quality;
        // Full native Retina resolution for Standard and High so sharp geometry & SDFs stay crisp;
        // Low steps down to 0.5x when GPU budget is exceeded.
        let res_scale = match quality {
            Quality::High | Quality::Standard => 1.0,
            Quality::Low => 0.5,
        };
        let off_w = ((input.width_px as f32 * res_scale).round() as u32).max(1);
        let off_h = ((input.height_px as f32 * res_scale).round() as u32).max(1);

        let state_key = (
            self.scene,
            input.variant,
            input.theme,
            quality,
            off_w,
            off_h,
        );
        let state_changed = self.last_render_key != Some(state_key);
        self.since_hdr_render += input.dt.max(0.0);

        // Idle throttling: 60 fps while active or transitioning, 30 fps when pointer idle > 3s.
        let min_interval = if self.prev_scene.is_some()
            || input.pointer.active
            || input.pointer.idle_seconds < IDLE_SECONDS
        {
            1.0 / 60.5
        } else {
            1.0 / 30.2
        };
        let should_render_hdr = state_changed
            || self.prev_scene.is_some()
            || !input.reduced_motion && (self.since_hdr_render >= min_interval || input.dt == 0.0);

        let transition_p = self.eased_transition_p();
        let has_prev = self.prev_scene.is_some();
        let prev_scene = self.prev_scene;
        let curr_scene = self.scene;

        let gpu = self.gpu.as_mut().expect("GPU state initialized");
        gpu.ensure_targets(device, off_w, off_h);
        let targets = gpu.targets.as_ref().expect("targets initialized");

        let width_pt = input.width_px as f32 / input.scale.max(0.5);
        let height_pt = input.height_px as f32 / input.scale.max(0.5);
        let pose_time = if input.reduced_motion {
            STILL_POSE
        } else {
            input.time
        };
        let pointer = if input.reduced_motion {
            PointerState::default()
        } else {
            input.pointer
        };
        let bloom_enabled = quality != Quality::Low;

        if should_render_hdr || gpu.last_composite_bg.is_none() {
            self.since_hdr_render = 0.0;
            self.last_render_key = Some(state_key);

            let wall_s = input.wall_clock_s.unwrap_or_else(sky::now_unix_seconds);
            let mut uniforms = SceneUniforms::from_input(
                width_pt,
                height_pt,
                input.scale,
                pose_time,
                input.theme,
                quality,
                input.variant,
                pointer,
                sky::sky_uniforms(wall_s, input.variant),
            );
            uniforms.extra = [
                input.dt.clamp(0.0, 0.05),
                if state_changed { 1.0 } else { 0.0 },
                off_w as f32,
                off_h as f32,
            ];
            let ts = if record_timestamps {
                gpu.query_set
                    .as_ref()
                    .map(|qs| wgpu::RenderPassTimestampWrites {
                        query_set: qs,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: Some(1),
                    })
            } else {
                None
            };

            gpu.scenes.draw(
                device,
                queue,
                encoder,
                &targets.hdr_curr_view,
                curr_scene,
                uniforms,
                quality,
                false,
                ts,
            );

            if let Some(prev) = prev_scene {
                gpu.scenes.draw(
                    device,
                    queue,
                    encoder,
                    &targets.hdr_prev_view,
                    prev,
                    uniforms,
                    quality,
                    true,
                    None,
                );
            }

            let post_u = PostUniforms {
                size: [width_pt, height_pt],
                texel: [1.0 / off_w as f32, 1.0 / off_h as f32],
                dark: if input.theme == BackdropTheme::Dark {
                    1.0
                } else {
                    0.0
                },
                transition_p,
                has_prev: if has_prev { 1.0 } else { 0.0 },
                bloom_strength: if bloom_enabled {
                    if input.theme == BackdropTheme::Dark {
                        0.20
                    } else {
                        0.08
                    }
                } else {
                    0.0
                },
                bloom_threshold: 0.92,
                srgb_blend: if input.srgb_blend { 1.0 } else { 0.0 },
                time: pose_time,
                opacity: input.opacity,
            };

            if bloom_enabled {
                gpu.post
                    .run_bloom(device, queue, encoder, targets, &gpu.textures, post_u);
            }

            if record_timestamps
                && let (Some(qs), Some(resolve), Some(readback)) =
                    (&gpu.query_set, &gpu.query_resolve, &gpu.query_readback)
            {
                encoder.resolve_query_set(qs, 0..2, resolve, 0);
                encoder.copy_buffer_to_buffer(resolve, 0, readback, 0, 16);
            }

            gpu.last_composite_bg =
                Some(
                    gpu.post
                        .composite_bind_group(device, queue, targets, &gpu.textures, post_u),
                );
        }

        let cpu_ms = cpu_start.elapsed().as_secs_f64() * 1000.0;
        self.cpu_samples_ms.push(cpu_ms);
        if self.cpu_samples_ms.len() > 240 {
            self.cpu_samples_ms.remove(0);
        }
    }

    /// Composite the finished backdrop inside Rune's `Renderer::draw_with` pass.
    pub fn draw_composite(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        let Some(bg) = &gpu.last_composite_bg else {
            return;
        };
        pass.set_pipeline(&gpu.post.composite);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Synchronously read back the last recorded GPU timestamp duration (for benchmarks / headless summary).
    pub fn read_last_gpu_ms(&mut self, device: &wgpu::Device) -> Option<f64> {
        let gpu = self.gpu.as_ref()?;
        let rb = gpu.query_readback.as_ref()?;
        let slice = rb.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let t0 = u64::from_ne_bytes(mapped[0..8].try_into().ok()?);
        let t1 = u64::from_ne_bytes(mapped[8..16].try_into().ok()?);
        drop(mapped);
        rb.unmap();
        let ms = (t1.saturating_sub(t0)) as f64 * f64::from(gpu.timestamp_period) / 1_000_000.0;
        self.record_gpu_sample(ms);
        Some(ms)
    }

    /// Feed a GPU timing sample into the adaptive quality controller.
    pub fn record_gpu_sample(&mut self, ms: f64) {
        self.gpu_samples_ms.push(ms);
        if self.gpu_samples_ms.len() > 240 {
            self.gpu_samples_ms.remove(0);
        }
        if !self.adaptive {
            return;
        }
        if ms > GPU_BUDGET_MS {
            self.over_budget_streak += 1;
            if self.over_budget_streak >= 5 {
                self.effective_quality = self.effective_quality.step_down();
                self.over_budget_streak = 0;
            }
        } else {
            self.over_budget_streak = 0;
        }
    }

    pub fn timing_summary(&self) -> TimingSummary {
        TimingSummary {
            frames: self.cpu_samples_ms.len(),
            cpu_p50_ms: percentile(&self.cpu_samples_ms, 0.50).unwrap_or(0.0),
            cpu_p99_ms: percentile(&self.cpu_samples_ms, 0.99).unwrap_or(0.0),
            gpu_p50_ms: percentile(&self.gpu_samples_ms, 0.50),
            gpu_p99_ms: percentile(&self.gpu_samples_ms, 0.99),
        }
    }

    pub fn release_gpu(&mut self) {
        self.gpu = None;
        self.last_render_key = None;
    }
}

fn percentile(samples: &[f64], q: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let idx = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted.get(idx).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_quality_steps_down_after_five_over_budget_frames() {
        let mut eng = BackdropEngine::new(SceneId::Opus);
        eng.set_quality(Quality::High, true);
        for _ in 0..4 {
            eng.record_gpu_sample(6.0);
            assert_eq!(eng.quality(), Quality::High);
        }
        eng.record_gpu_sample(6.0);
        assert_eq!(eng.quality(), Quality::Standard);
        for _ in 0..5 {
            eng.record_gpu_sample(6.0);
        }
        assert_eq!(eng.quality(), Quality::Low);
    }

    #[test]
    fn scene_change_triggers_1_1s_transition_unless_reduced_motion() {
        let mut eng = BackdropEngine::new(SceneId::Opus);
        eng.set_scene(SceneId::Sonnet, false);
        assert!(eng.is_transitioning());
        eng.step_transition(0.55, false);
        assert!(eng.is_transitioning());
        eng.step_transition(0.60, false);
        assert!(!eng.is_transitioning());

        eng.set_scene(SceneId::Sol, true);
        assert!(!eng.is_transitioning());
    }
}
