//! The provider brand marks, drawn only to identify a provider.
//!
//! The Claude and OpenCode marks come from Simple Icons (CC0-1.0), their
//! path data unmodified; the Codex, OpenAI, Antigravity and Mistral marks
//! come from Lobe Icons (MIT), their path data unmodified. The marks are trademarks of their respective
//! owners and appear here solely to identify the providers, in the
//! colours the theme records for each. Providers without a mark draw a
//! monogram instead.

use rune::{Color, Icon};

use crate::Palette;

/// The colour a provider's mark draws in: the theme's own tone for that
/// provider, or the quiet ink for one the theme has no tone for.
pub fn color(kind: &str, t: Palette) -> Color {
    match kind {
        "claude" => t.provider_claude,
        "codex" => t.provider_codex,
        "opencode" => t.provider_opencode,
        // The brands' own colours (Simple Icons): Git's orange-red, GitLab's
        // orange; GitHub's mark is drawn in the ink.
        "git" => crate::tokens::rgb(0xf05033),
        "gitlab" => crate::tokens::rgb(0xfc6d26),
        "github" => t.ink_1,
        // OpenAI's mark is drawn in the ink, as GitHub's is; Antigravity in
        // Google's blue and Mistral in its orange, the brands' own tones.
        "chatgpt" => t.ink_1,
        "antigravity" => crate::tokens::rgb(0x4285f4),
        "vibe" => crate::tokens::rgb(0xfa500f),
        "harness" => t.ink_1,
        _ => t.ink_2,
    }
}

/// A filled brand mark on the 24-unit Simple Icons grid.
macro_rules! mark {
    ($name:ident, $body:literal) => {
        pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: $body,
        };
    };
}

mark!(
    CLAUDE,
    r#"<path d="m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z"/>"#
);
mark!(OPENCODE, r#"<path d="M22 24H2V0h20zM17 4.8H7v14.4h10z"/>"#);
mark!(
    OPENAI,
    r#"<path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"/>"#
);
mark!(
    ANTIGRAVITY,
    r#"<path d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/>"#
);
mark!(
    MISTRAL,
    r#"<path clip-rule="evenodd" d="M3.428 3.4h3.429v3.428h3.429v3.429h-.002 3.431V6.828h3.427V3.4h3.43v13.714H24v3.429H13.714v-3.428h-3.428v-3.429h-3.43v3.428h3.43v3.429H0v-3.429h3.428V3.4zm10.286 13.715h3.428v-3.429h-3.427v3.429z"/>"#
);
mark!(
    CODEX,
    r#"<path clip-rule="evenodd" d="M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z"/>"#
);

// Forge and Git marks for the Version control settings page: Simple Icons
// (CC0-1.0), the same path data as the v3 settings mockups.
mark!(
    GIT,
    r#"<path d="M13.09 23.549a1.54 1.54 0 0 1-2.18 0L.451 13.089a1.54 1.54 0 0 1 0-2.179l7.191-7.19 2.733 2.733a1.85 1.85 0 0 0 .964 2.326v6.66a1.849 1.849 0 1 0 1.54 0V8.957l2.508 2.508a1.85 1.85 0 1 0 1.09-1.09l-2.634-2.634a1.85 1.85 0 0 0-2.378-2.377L8.73 2.63 10.91.451a1.54 1.54 0 0 1 2.179 0l10.459 10.46a1.54 1.54 0 0 1 0 2.179z"/>"#
);
mark!(
    GITHUB,
    r#"<path d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"/>"#
);
mark!(
    GITLAB,
    r#"<path d="m23.6004 9.5927-.0337-.0862L20.3.9814a.851.851 0 0 0-.3362-.405.8748.8748 0 0 0-.9997.0539.8748.8748 0 0 0-.29.4399l-2.2055 6.748H7.5375l-2.2057-6.748a.8573.8573 0 0 0-.29-.4412.8748.8748 0 0 0-.9997-.0537.8585.8585 0 0 0-.3362.4049L.4332 9.5015l-.0325.0862a6.0657 6.0657 0 0 0 2.0119 7.0105l.0113.0087.03.0213 4.976 3.7264 2.462 1.8633 1.4995 1.1321a1.0085 1.0085 0 0 0 1.2197 0l1.4995-1.1321 2.4619-1.8633 5.006-3.7489.0125-.01a6.0682 6.0682 0 0 0 2.0094-7.003z"/>"#
);

/// The brand mark a provider id draws, if it has one.
pub fn mark(id: &str) -> Option<&'static Icon> {
    match id {
        "claude" => Some(&CLAUDE),
        "opencode" => Some(&OPENCODE),
        "codex" => Some(&CODEX),
        // ChatGPT signs in to OpenAI's models; Vibe is Mistral's client.
        "chatgpt" => Some(&OPENAI),
        "antigravity" => Some(&ANTIGRAVITY),
        "vibe" => Some(&MISTRAL),
        // Moxen's own harness draws Moxen's mark.
        "harness" => Some(&crate::icons::MARK),
        "git" => Some(&GIT),
        "github" => Some(&GITHUB),
        "gitlab" => Some(&GITLAB),
        _ => None,
    }
}

/// The monogram a provider without a mark draws, as the prototype spells
/// them.
pub fn monogram(id: &str) -> Option<&'static str> {
    match id {
        "antigravity" => Some("Ag"),
        "vibe" => Some("Vi"),
        "chatgpt" => Some("Ch"),
        "acp" => Some("AC"),
        "harness" => Some("Mx"),
        _ => None,
    }
}

/// Every provider the settings surface lists resolves to a mark or a
/// monogram, so no provider ever falls back to a bare placeholder.
pub const KNOWN: [&str; 8] = [
    "claude",
    "codex",
    "opencode",
    "antigravity",
    "vibe",
    "chatgpt",
    "acp",
    "harness",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_a_mark_or_a_monogram() {
        for id in KNOWN {
            assert!(
                mark(id).is_some() || monogram(id).is_some(),
                "{id} has neither a mark nor a monogram"
            );
        }
    }

    /// Each mark's path data parses completely, into drawn elements: a mark
    /// whose path stops early or draws nothing leaves a blank icon slot.
    #[test]
    fn every_marks_path_parses_into_drawn_elements() {
        for id in [
            "claude",
            "opencode",
            "codex",
            "chatgpt",
            "antigravity",
            "vibe",
            "git",
            "github",
            "gitlab",
        ] {
            let icon = mark(id).expect("mark");
            let start = icon.body.find("d=\"").expect("d attribute") + 3;
            let end = start + icon.body[start..].find('"').expect("closing quote");
            let d = &icon.body[start..end];
            struct Drawn(usize);
            impl rune_core::shape::SvgPathSink for Drawn {
                fn is_empty(&self) -> bool {
                    self.0 == 0
                }
                fn move_to(&mut self, _: [f32; 2]) {
                    self.0 += 1;
                }
                fn line_to(&mut self, _: [f32; 2]) {
                    self.0 += 1;
                }
                fn quad_to(&mut self, _: [f32; 2], _: [f32; 2]) {
                    self.0 += 1;
                }
                fn curve_to(&mut self, _: [f32; 2], _: [f32; 2], _: [f32; 2]) {
                    self.0 += 1;
                }
                fn arc_to(
                    &mut self,
                    _: [f32; 2],
                    _: f32,
                    _: f32,
                    _: f32,
                    _: bool,
                    _: bool,
                    _: [f32; 2],
                ) {
                    self.0 += 1;
                }
                fn close(&mut self) {
                    self.0 += 1;
                }
            }
            let mut drawn = Drawn(0);
            let parsed = rune_core::shape::parse_svg_path(d, &mut drawn);
            assert!(parsed.is_some(), "{id}: path data has a syntax error");
            assert!(drawn.0 > 0, "{id}: path data draws nothing");
        }
    }
}
