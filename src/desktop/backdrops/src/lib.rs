#![forbid(unsafe_code)]

//! GPU-accelerated model backdrop scenes for the Moxen Agent Rune desktop app.
//!
//! Owns all 13 model scenes, WGSL shaders, procedural mipmapped textures, HDR + Dual-Kawase
//! bloom post-processing, GPU camera/crossfade transitions, adaptive quality, and the
//! model-to-scene catalog (`scene_for_model`).

pub mod bloom;
pub mod catalog;
pub mod compositor;
pub mod engine;
pub mod scenes;
pub mod sky;
pub mod textures;

pub use catalog::{SceneId, SceneVariant, scene_for_model};
pub use compositor::{BackdropCompositor, effect_data, effect_data_with};
pub use engine::{BackdropEngine, FrameInput, STILL_POSE, TRANSITION_SECONDS, TimingSummary};

/// Default `El::effect` slot tag reserved for the New thread backdrop.
pub const SLOT: u32 = 1;

/// Backdrop theme matching `moxen_ui::Theme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackdropTheme {
    #[default]
    Dark,
    Light,
}

impl BackdropTheme {
    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

/// Quality tier controlling resolution scale, particle counts, shader octaves, compute, and bloom.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Ultra-cheap tier: half-res, no bloom, no compute, reduced particles/octaves.
    Low,
    /// Default balanced tier: native resolution HDR + Dual-Kawase bloom.
    #[default]
    Standard,
    /// Full Retina HDR + full particles + compute + Dual-Kawase bloom.
    High,
}

impl Quality {
    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "cheap" => Some(Self::Low),
            "standard" | "default" | "medium" => Some(Self::Standard),
            "high" | "ultra" => Some(Self::High),
            _ => None,
        }
    }

    pub const fn step_down(self) -> Self {
        match self {
            Self::High => Self::Standard,
            Self::Standard | Self::Low => Self::Low,
        }
    }
}

/// Pointer position, velocity, idle age, and smooth visibility strength (`0..=1`) in logical slot points.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub active: bool,
    pub idle_seconds: f32,
    /// Smoothly decays to `0.0` once the pointer stops moving so idle cursors never leave frozen artifacts.
    pub strength: f32,
}
