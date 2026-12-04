//! Model-to-scene catalog matching `src/tui/ui/scenes/catalog.ts`.

/// All 13 model backdrop scenes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum SceneId {
    #[default]
    Opus = 0,
    Sonnet = 1,
    Sol = 2,
    Haiku = 3,
    Fable = 4,
    Mythos = 5,
    Astra = 6,
    Terra = 7,
    Luna = 8,
    Hydrogen = 9,
    Neon = 10,
    Argon = 11,
    Carbon = 12,
}

impl SceneId {
    /// All 13 scenes in display order (prototype hero four first, then the remaining nine).
    pub const ALL: [SceneId; 13] = [
        SceneId::Opus,
        SceneId::Sonnet,
        SceneId::Sol,
        SceneId::Haiku,
        SceneId::Fable,
        SceneId::Mythos,
        SceneId::Astra,
        SceneId::Terra,
        SceneId::Luna,
        SceneId::Hydrogen,
        SceneId::Neon,
        SceneId::Argon,
        SceneId::Carbon,
    ];

    /// Canonical lowercase slug matching TUI scene filenames.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Sonnet => "sonnet",
            Self::Sol => "sol",
            Self::Haiku => "haiku",
            Self::Fable => "fable",
            Self::Mythos => "mythos",
            Self::Astra => "astra",
            Self::Terra => "terra",
            Self::Luna => "luna",
            Self::Hydrogen => "hydrogen",
            Self::Neon => "neon",
            Self::Argon => "argon",
            Self::Carbon => "carbon",
        }
    }

    /// Display label for contact sheets and diagnostics.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Opus => "Opus",
            Self::Sonnet => "Sonnet",
            Self::Sol => "Sol",
            Self::Haiku => "Haiku",
            Self::Fable => "Fable",
            Self::Mythos => "Mythos",
            Self::Astra => "Astra",
            Self::Terra => "Terra",
            Self::Luna => "Luna",
            Self::Hydrogen => "Hydrogen",
            Self::Neon => "Neon",
            Self::Argon => "Argon",
            Self::Carbon => "Carbon",
        }
    }

    /// Parse a scene slug (case-insensitive).
    pub fn from_slug(s: &str) -> Option<Self> {
        let lower = s.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|id| id.slug() == lower)
    }

    /// Decode from a packed index (`0..13`).
    pub const fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(Self::Opus),
            1 => Some(Self::Sonnet),
            2 => Some(Self::Sol),
            3 => Some(Self::Haiku),
            4 => Some(Self::Fable),
            5 => Some(Self::Mythos),
            6 => Some(Self::Astra),
            7 => Some(Self::Terra),
            8 => Some(Self::Luna),
            9 => Some(Self::Hydrogen),
            10 => Some(Self::Neon),
            11 => Some(Self::Argon),
            12 => Some(Self::Carbon),
            _ => None,
        }
    }
}

/// Optional sub-scene variant for scenes with seasonal, phase, or voyage sub-states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum SceneVariant {
    /// Default live behavior (e.g. calendar season for Haiku, full voyage loop for Astra).
    #[default]
    Default = 0,
    // Haiku seasons
    HaikuSpring = 1,
    HaikuSummer = 2,
    HaikuAutumn = 3,
    HaikuWinter = 4,
    // Astra voyage legs
    AstraCruise = 5,
    AstraJump = 6,
    AstraArrive = 7,
    // Opus comet moment
    OpusComet = 8,
    // Sol solar eruption moment
    SolEruption = 9,
    // Luna phases / aurora prominence
    LunaAurora = 10,
    LunaCrescent = 11,
}

impl SceneVariant {
    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "default" | "" => Some(Self::Default),
            "spring" | "haiku-spring" => Some(Self::HaikuSpring),
            "summer" | "haiku-summer" => Some(Self::HaikuSummer),
            "autumn" | "fall" | "haiku-autumn" => Some(Self::HaikuAutumn),
            "winter" | "haiku-winter" => Some(Self::HaikuWinter),
            "cruise" | "astra-cruise" => Some(Self::AstraCruise),
            "jump" | "warp" | "astra-jump" => Some(Self::AstraJump),
            "arrive" | "arrival" | "astra-arrive" => Some(Self::AstraArrive),
            "comet" | "opus-comet" => Some(Self::OpusComet),
            "eruption" | "sol-eruption" => Some(Self::SolEruption),
            "aurora" | "luna-aurora" => Some(Self::LunaAurora),
            "crescent" | "luna-crescent" => Some(Self::LunaCrescent),
            _ => None,
        }
    }

    pub const fn from_index(index: u32) -> Self {
        match index {
            1 => Self::HaikuSpring,
            2 => Self::HaikuSummer,
            3 => Self::HaikuAutumn,
            4 => Self::HaikuWinter,
            5 => Self::AstraCruise,
            6 => Self::AstraJump,
            7 => Self::AstraArrive,
            8 => Self::OpusComet,
            9 => Self::SolEruption,
            10 => Self::LunaAurora,
            11 => Self::LunaCrescent,
            _ => Self::Default,
        }
    }
}

/// Family-word lookup table in the same priority order as `src/tui/ui/scenes/catalog.ts`.
const SCENE_BY_FAMILY: [(&str, SceneId); 13] = [
    ("haiku", SceneId::Haiku),
    ("opus", SceneId::Opus),
    ("fable", SceneId::Fable),
    ("mythos", SceneId::Mythos),
    ("sonnet", SceneId::Sonnet),
    ("astra", SceneId::Astra),
    ("sol", SceneId::Sol),
    ("terra", SceneId::Terra),
    ("luna", SceneId::Luna),
    ("hydrogen", SceneId::Hydrogen),
    ("neon", SceneId::Neon),
    ("argon", SceneId::Argon),
    ("carbon", SceneId::Carbon),
];

/// Returns true if `word` (ASCII lowercase) occurs in `haystack` bounded on both sides by
/// start/end of string or a non-ASCII-letter character — equivalent to `/(^|[^a-z])word([^a-z]|$)/i`.
fn contains_family_word(haystack_lower: &str, word: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let wlen = word.len();
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(word) {
        let abs = start + pos;
        let before_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphabetic();
        let after = abs + wlen;
        let after_ok = after == bytes.len() || !bytes[after].is_ascii_alphabetic();
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Resolve a model display name, slug, or provider-prefixed identifier to its backdrop scene.
///
/// Mirrors `sceneForModel` in `src/tui/ui/scenes/catalog.ts`: matches on whole ASCII family words
/// (bounded by non-letters), case-insensitively, so `"solution"` or `"console"` do not match
/// `"sol"`, while `"GPT-6.2-Sol"`, `"claude-opus-5-5"`, `"anthropic/claude-haiku-4-5"`, and
/// `"gemini-4-neon"` match their respective scenes.
pub fn scene_for_model(model: &str) -> Option<SceneId> {
    if model.is_empty() {
        return None;
    }
    let lower = model.to_ascii_lowercase();
    for (word, scene) in SCENE_BY_FAMILY {
        if contains_family_word(&lower, word) {
            return Some(scene);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_display_names_slugs_and_provider_prefixes() {
        let cases = [
            ("Opus 5.5", Some(SceneId::Opus)),
            ("Claude Opus 5", Some(SceneId::Opus)),
            ("claude-opus-5-5", Some(SceneId::Opus)),
            ("anthropic/claude-opus-5", Some(SceneId::Opus)),
            ("Sonnet 5.5", Some(SceneId::Sonnet)),
            ("claude-sonnet-5-5", Some(SceneId::Sonnet)),
            ("Haiku 4.5", Some(SceneId::Haiku)),
            ("Fable 5.1", Some(SceneId::Fable)),
            ("claude-mythos-5-1", Some(SceneId::Mythos)),
            ("GPT-6 Astra", Some(SceneId::Astra)),
            ("GPT-6.2-Sol", Some(SceneId::Sol)),
            ("openai/gpt-6.1-sol", Some(SceneId::Sol)),
            ("GPT-6 Terra", Some(SceneId::Terra)),
            ("gpt-6-luna", Some(SceneId::Luna)),
            ("Gemini 4 Hydrogen", Some(SceneId::Hydrogen)),
            ("gemini-4-neon", Some(SceneId::Neon)),
            ("Gemini 4 Argon", Some(SceneId::Argon)),
            ("google/gemini-4-carbon", Some(SceneId::Carbon)),
        ];
        for (input, expected) in cases {
            assert_eq!(scene_for_model(input), expected, "model={input}");
        }
    }

    #[test]
    fn rejects_partial_word_false_positives_and_unknown_models() {
        let rejects = [
            "",
            "solution-v2",
            "console-pro",
            "absolute",
            "carbonate",
            "astronaut",
            "terrain",
            "lunar",
            "neonic",
            "deepseek-v4-1-flash",
            "glm-5-3",
            "mistral-large-4",
            "qwen4-max",
        ];
        for input in rejects {
            assert_eq!(scene_for_model(input), None, "must not match: {input}");
        }
    }

    #[test]
    fn matches_family_word_after_earlier_false_positive_substring() {
        assert_eq!(scene_for_model("console-gpt-6.2-sol"), Some(SceneId::Sol));
        assert_eq!(scene_for_model("lunar-gpt-6-luna"), Some(SceneId::Luna));
    }

    #[test]
    fn round_trips_slugs_and_indices() {
        for (i, id) in SceneId::ALL.into_iter().enumerate() {
            assert_eq!(id as usize, i);
            assert_eq!(SceneId::from_index(i as u32), Some(id));
            assert_eq!(SceneId::from_slug(id.slug()), Some(id));
        }
        assert_eq!(SceneId::from_index(13), None);
    }
}
