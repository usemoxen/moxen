use rune::Color;

use crate::tokens::rgb;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Theme {
    Dark,
    Light,
}

macro_rules! palette {
    ($($name:ident: ($dark:expr, $da:expr), ($light:expr, $la:expr);)+) => {
        #[derive(Clone, Copy)]
        pub struct Palette { $(pub $name: Color,)+ }

        impl Theme {
            /// The desktop's own palette for this appearance, with no theme
            /// laid over (Moxen Dark, Moxen Light).
            pub fn own_palette(self) -> Palette {
                match self {
                    Self::Dark => Palette { $($name: rgb($dark).alpha($da),)+ },
                    Self::Light => Palette { $($name: rgb($light).alpha($la),)+ },
                }
            }

            pub fn palette(self) -> Palette {
                let base = self.own_palette();
                // The theme the app chose for this appearance, laid over.
                match crate::themes::chosen(self == Self::Light) {
                    Some(spec) => crate::themes::apply(base, spec),
                    None => base,
                }
            }
        }
    };
}

palette! {
    surface_sidebar: (0x0b0c0e, 1.0), (0xf2f2f4, 1.0);
    surface_canvas: (0x101114, 1.0), (0xffffff, 1.0);
    surface_panel: (0x111215, 1.0), (0xfbfbfc, 1.0);
    surface_raised: (0x17181c, 1.0), (0xf6f6f8, 1.0);
    surface_raised_2: (0x1d1f24, 1.0), (0xeeeff2, 1.0);
    surface_sunk: (0x0c0d10, 1.0), (0xf3f4f6, 1.0);
    surface_float: (0x1a1b20, 1.0), (0xffffff, 1.0);
    surface_inverse: (0xeceef1, 1.0), (0x15171b, 1.0);
    overlay_hover: (0xffffff, 0.045), (0x0f1219, 0.045);
    overlay_selected: (0xffffff, 0.075), (0x0f1219, 0.075);
    overlay_pressed: (0xffffff, 0.1), (0x0f1219, 0.1);
    ink_1: (0xeceef1, 1.0), (0x14161a, 1.0);
    ink_2: (0xa3a7af, 1.0), (0x565b64, 1.0);
    ink_3: (0x80848d, 1.0), (0x686d76, 1.0);
    ink_disabled: (0x4a4d55, 1.0), (0xb4b8be, 1.0);
    ink_inverse: (0x0d0e11, 1.0), (0xffffff, 1.0);
    line_1: (0xffffff, 0.065), (0x0f1219, 0.08);
    line_2: (0xffffff, 0.11), (0x0f1219, 0.13);
    line_rim: (0xffffff, 0.07), (0xffffff, 0.9);
    accent: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    accent_ink: (0x9fbaff, 1.0), (0x2452c4, 1.0);
    accent_soft: (0x7ea2ff, 0.13), (0x2f5fd6, 0.09);
    focus_ring: (0x7ea2ff, 0.75), (0x2f5fd6, 0.6);
    state_run: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    state_wait: (0xf2b551, 1.0), (0xd98a10, 1.0);
    state_wait_ink: (0xf6c675, 1.0), (0x9a5800, 1.0);
    state_wait_soft: (0xf2b551, 0.12), (0xd98a10, 0.09);
    state_wait_line: (0xf2b551, 0.32), (0xd98a10, 0.38);
    state_fail: (0xff7a6b, 1.0), (0xd23f31, 1.0);
    state_fail_ink: (0xff9a8e, 1.0), (0xb8352a, 1.0);
    state_fail_soft: (0xff7a6b, 0.11), (0xd23f31, 0.07);
    state_done: (0x80848d, 1.0), (0x686d76, 1.0);
    diff_add: (0x5fd39a, 1.0), (0x1c7a4b, 1.0);
    diff_add_soft: (0x5fd39a, 0.1), (0x1c7a4b, 0.08);
    diff_del: (0xff8a7e, 1.0), (0xc23a2e, 1.0);
    diff_del_soft: (0xff7a6b, 0.1), (0xc23a2e, 0.07);
    chart_series: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    chart_positive: (0x5fd39a, 1.0), (0x1c7a4b, 1.0);
    chart_negative: (0xff8a7e, 1.0), (0xc23a2e, 1.0);
    chart_grid: (0xffffff, 0.06), (0x0f1219, 0.07);
    syn_keyword: (0xc3a6ff, 1.0), (0x7a3fc4, 1.0);
    syn_string: (0x9fd8a8, 1.0), (0x2b7a3d, 1.0);
    syn_number: (0xf2c38b, 1.0), (0xa35a00, 1.0);
    syn_fn: (0x8fbcff, 1.0), (0x2452c4, 1.0);
    syn_type: (0x7fd4d0, 1.0), (0x0f7470, 1.0);
    syn_comment: (0x80848d, 1.0), (0x8a8f98, 1.0);
    syn_punct: (0xa3a7af, 1.0), (0x565b64, 1.0);
    scrim: (0x050608, 0.55), (0xf0f1f4, 0.5);
    provider_claude: (0xe0957a, 1.0), (0xb4553a, 1.0);
    provider_codex: (0xa9c4ea, 1.0), (0x2f5f9e, 1.0);
    provider_opencode: (0xc2adeb, 1.0), (0x6c4bb0, 1.0);
    effort: (0xd9b56a, 1.0), (0x8f6510, 1.0);
    mode_orchestrate: (0xc79bf2, 1.0), (0x8a3fc8, 1.0);
    mode_research: (0x7fd4c8, 1.0), (0x137467, 1.0);
    mode_review: (0xe6b86a, 1.0), (0x8f5d0c, 1.0);
    label_1: (0xb8714a, 1.0), (0xb4613a, 1.0);
    label_2: (0x4f74ad, 1.0), (0x3f68a8, 1.0);
    label_3: (0x5f8a4e, 1.0), (0x4d7a3c, 1.0);
    label_4: (0x8a63b0, 1.0), (0x7a52a8, 1.0);
    label_5: (0xa4813c, 1.0), (0x94711f, 1.0);
    ctx_messages: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    ctx_mcp: (0xb79cf0, 1.0), (0x7a52c8, 1.0);
    ctx_system: (0x7fcf9a, 1.0), (0x2f8a50, 1.0);
    ctx_skills: (0xe6b86a, 1.0), (0xb07a10, 1.0);
    ctx_mcp_ins: (0x5fc4b8, 1.0), (0x12857a, 1.0);
    ctx_tools: (0x8fb8e8, 1.0), (0x4c7fc0, 1.0);
    ctx_memory: (0xe79ac7, 1.0), (0xb8458a, 1.0);
    ctx_buffer: (0x6a6e78, 1.0), (0x9a9ea6, 1.0);
    chart_1: (0xe0957a, 1.0), (0xc4623f, 1.0);
    chart_2: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    chart_3: (0x7fcf9a, 1.0), (0x2f8a50, 1.0);
    chart_4: (0xc2adeb, 1.0), (0x7a52c8, 1.0);
    tool_read: (0x8fb3ff, 1.0), (0x2f5fd6, 1.0);
    tool_command: (0x7fcf9a, 1.0), (0x2f7a44, 1.0);
    tool_edit: (0xe6b86a, 1.0), (0x9a6a08, 1.0);
    money_in: (0x5fd39a, 1.0), (0x17804a, 1.0);
    money_in_soft: (0x5fd39a, 0.12), (0x17804a, 0.09);
    money_out_bar: (0xe0957a, 1.0), (0xc4623f, 1.0);
    chart_line: (0x9fbaff, 1.0), (0x2f5fd6, 1.0);
    cat_green: (0x6fcf97, 1.0), (0x1f8f55, 1.0);
    cat_orange: (0xf0a35e, 1.0), (0xc76a1c, 1.0);
    cat_brown: (0xc89a72, 1.0), (0x8f6444, 1.0);
    cat_yellow: (0xe8c35a, 1.0), (0xa07a08, 1.0);
    cat_blue: (0x7ea2ff, 1.0), (0x2f5fd6, 1.0);
    cat_red: (0xf07f7f, 1.0), (0xc53b3b, 1.0);
    cat_indigo: (0x9b9cf5, 1.0), (0x5052c8, 1.0);
    cat_pink: (0xec8fc0, 1.0), (0xb8458a, 1.0);
    cat_purple: (0xc2a0f0, 1.0), (0x7a52c8, 1.0);
    cat_teal: (0x5cc8c0, 1.0), (0x12857a, 1.0);
}
