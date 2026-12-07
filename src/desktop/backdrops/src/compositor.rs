//! `rune::Compositor<S>` integration for `moxen-backdrops`.

use rune::{Compositor, Frame, wgpu};

use crate::catalog::{SceneId, SceneVariant};
use crate::engine::{BackdropEngine, FrameInput};
use crate::{BackdropTheme, PointerState, Quality, SLOT};

/// Pack backdrop parameters into `El::effect(SLOT).effect_data(...)`.
///
/// Layout:
/// - `[0]`: `1.0` dark theme, `0.0` light theme
/// - `[1]`: `1.0` reduced motion / still frame, `0.0` animated
/// - `[2]`: scene index (`0.0..13.0`), or `-1.0` when the model has no backdrop scene
/// - `[3]`: variant index (`0..11`) + quality override in high nibble (`0` = default, `1` = low, `2` = standard, `3` = high)
pub fn effect_data(dark: bool, reduced_motion: bool, scene: Option<SceneId>) -> [f32; 4] {
    effect_data_with(dark, reduced_motion, scene, SceneVariant::Default, None)
}

/// Pack backdrop parameters including an explicit `SceneVariant` and optional `Quality` override.
pub fn effect_data_with(
    dark: bool,
    reduced_motion: bool,
    scene: Option<SceneId>,
    variant: SceneVariant,
    quality: Option<Quality>,
) -> [f32; 4] {
    let scene_code = scene.map_or(-1.0, |id| (id as u32) as f32);
    let q_bits = match quality {
        None => 0u32,
        Some(Quality::Low) => 1,
        Some(Quality::Standard) => 2,
        Some(Quality::High) => 3,
    };
    let packed = (variant as u32) | (q_bits << 8);
    [
        f32::from(dark),
        f32::from(reduced_motion),
        scene_code,
        packed as f32,
    ]
}

fn decode_effect_data(
    data: [f32; 4],
) -> (
    BackdropTheme,
    bool,
    Option<SceneId>,
    SceneVariant,
    Option<Quality>,
) {
    let theme = if data[0] > 0.5 {
        BackdropTheme::Dark
    } else {
        BackdropTheme::Light
    };
    let reduced = data[1] > 0.5;
    let scene = if data[2] < -0.5 {
        None
    } else {
        SceneId::from_index(data[2].round().max(0.0) as u32)
    };
    let packed = data[3].round().max(0.0) as u32;
    let variant = SceneVariant::from_index(packed & 0xff);
    let quality = match (packed >> 8) & 0x3 {
        1 => Some(Quality::Low),
        2 => Some(Quality::Standard),
        3 => Some(Quality::High),
        _ => None,
    };
    (theme, reduced, scene, variant, quality)
}

/// Rune `Compositor<S>` that renders any of the 13 GPU model backdrops into `El::effect(SLOT)`.
pub struct BackdropCompositor {
    slot: u32,
    engine: BackdropEngine,
    time: f32,
    animating: bool,
    drew_backdrop: bool,
    pointer: PointerState,
    last_pointer_pos: Option<(f32, f32)>,
    override_quality: Option<Quality>,
    timestamps_recorded: bool,
}

impl Default for BackdropCompositor {
    fn default() -> Self {
        Self::new(SLOT)
    }
}

impl BackdropCompositor {
    pub fn new(slot: u32) -> Self {
        let mut engine = BackdropEngine::new(SceneId::Opus);
        // Optional env var override for testing cheap quality tier (`MOXEN_BACKDROP_QUALITY=low|standard|high`)
        let env_quality = std::env::var("MOXEN_BACKDROP_QUALITY")
            .ok()
            .and_then(|s| Quality::from_slug(&s));
        if let Some(q) = env_quality {
            engine.set_quality(q, false);
        }
        Self {
            slot,
            engine,
            time: 0.0,
            animating: false,
            drew_backdrop: false,
            pointer: PointerState::default(),
            last_pointer_pos: None,
            override_quality: env_quality,
            timestamps_recorded: false,
        }
    }

    pub fn with_quality(mut self, quality: Quality, adaptive: bool) -> Self {
        self.engine.set_quality(quality, adaptive);
        self.override_quality = Some(quality);
        self
    }
}

impl<S: 'static> Compositor<S> for BackdropCompositor {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::TIMESTAMP_QUERY
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        let Some(slot) = f.effect_slot(self.slot) else {
            self.animating = false;
            self.drew_backdrop = false;
            f.draw_ui();
            return;
        };
        let [left, top, width, height] = slot.rect;
        let scale = slot.scale.max(0.5);
        let opacity = slot.opacity;
        let (theme, reduced, scene_opt, variant, data_quality) = decode_effect_data(slot.data);
        let Some(scene) = scene_opt else {
            self.animating = false;
            self.drew_backdrop = false;
            f.draw_ui();
            return;
        };
        if width <= 0.0 || height <= 0.0 {
            self.animating = false;
            self.drew_backdrop = false;
            f.draw_ui();
            return;
        }

        if let Some(q) = data_quality.or(self.override_quality) {
            self.engine.set_quality(q, false);
        }

        // The native host skips compositor calls while occluded; clamp dt to avoid time jumps.
        let dt = (f.dt as f32).clamp(0.0, 0.05);
        self.engine.set_scene(scene, reduced);
        self.engine.step_transition(dt, reduced);
        if !reduced {
            self.time += dt;
        }
        self.animating = !reduced;
        self.drew_backdrop = true;

        // Track pointer relative to the slot in logical points + idle timer for 30 fps idle pacing.
        let pt_w = width / scale;
        let pt_h = height / scale;
        let ptr_opt = f.rt.pointer().and_then(|(x, y)| {
            let lx = x - left / scale;
            let ly = y - top / scale;
            (!reduced && lx >= 0.0 && ly >= 0.0 && lx < pt_w && ly < pt_h).then_some((lx, ly))
        });
        match ptr_opt {
            Some((lx, ly)) => {
                let (vx, vy) = match self.last_pointer_pos {
                    Some((px, py)) => (lx - px, ly - py),
                    None => (0.0, 0.0),
                };
                if vx.hypot(vy) > 0.25 {
                    self.pointer.idle_seconds = 0.0;
                    self.pointer.strength = (self.pointer.strength + dt * 6.0).min(1.0);
                } else {
                    self.pointer.idle_seconds += dt;
                    if self.pointer.idle_seconds > 0.35 {
                        self.pointer.strength = (self.pointer.strength - dt * 0.85).max(0.0);
                    }
                }
                self.pointer.x = lx;
                self.pointer.y = ly;
                self.pointer.vx = vx;
                self.pointer.vy = vy;
                self.pointer.active = self.pointer.strength > 0.001;
                self.last_pointer_pos = Some((lx, ly));
            }
            None => {
                self.pointer.vx = 0.0;
                self.pointer.vy = 0.0;
                self.pointer.idle_seconds += dt;
                self.pointer.strength = (self.pointer.strength - dt * 1.4).max(0.0);
                self.pointer.active = self.pointer.strength > 0.001;
                self.last_pointer_pos = None;
            }
        }

        let input = FrameInput {
            width_px: width.round().max(1.0) as u32,
            height_px: height.round().max(1.0) as u32,
            scale,
            time: self.time,
            dt,
            theme,
            reduced_motion: reduced,
            srgb_blend: f.srgb_blend(),
            opacity,
            pointer: self.pointer,
            variant,
            wall_clock_s: None,
        };
        let key = f.device_key();
        // Record timestamps for headless summary diagnostics
        let record_ts = true;
        self.timestamps_recorded = record_ts;
        self.engine.encode_offscreen(
            f.device, f.queue, f.encoder, key, f.format, input, record_ts,
        );

        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &f.rt.instances,
            f.size,
        );
        let slot_id = self.slot;
        let engine = &self.engine;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark != slot_id {
                return;
            }
            pass.set_viewport(
                left - site.origin[0],
                top - site.origin[1],
                width,
                height,
                0.0,
                1.0,
            );
            engine.draw_composite(pass);
        });
    }

    fn animating(&self) -> bool {
        self.animating
    }

    fn draws_own(&self) -> bool {
        self.drew_backdrop
    }

    fn release_gpu(&mut self) {
        self.engine.release_gpu();
    }

    fn summary(&mut self, device: &wgpu::Device) -> Option<String> {
        if self.timestamps_recorded {
            let _ = self.engine.read_last_gpu_ms(device);
        }
        let stats = self.engine.timing_summary();
        if stats.frames == 0 {
            return None;
        }
        let gpu_part = match (stats.gpu_p50_ms, stats.gpu_p99_ms) {
            (Some(p50), Some(p99)) => format!(", gpu p50={p50:.2}ms p99={p99:.2}ms"),
            _ => String::new(),
        };
        Some(format!(
            "backdrop {} ({:?}): {} frames, cpu p50={:.2}ms p99={:.2}ms{}",
            self.engine.scene().slug(),
            self.engine.quality(),
            stats.frames,
            stats.cpu_p50_ms,
            stats.cpu_p99_ms,
            gpu_part
        ))
    }
}
