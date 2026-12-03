#![forbid(unsafe_code)]

use moxen_ui::{Theme, tokens};
use rune::{AppSpec, Cx, El, col, text};

fn view(_: &(), cx: &mut Cx<()>) -> El {
    let theme = if cx.system_dark() {
        Theme::Dark
    } else {
        Theme::Light
    };
    let t = theme.palette();
    col()
        .w_full()
        .h_full()
        .center()
        .fill(t.surface_canvas)
        .child(
            text("Moxen Agent")
                .font(tokens::type_::TITLE)
                .color(t.ink_1),
        )
}

fn main() {
    rune::App::new(AppSpec {
        fonts: tokens::FONTS,
        families: tokens::FAMILIES,
        min_size: Some((960.0, 600.0)),
        ..AppSpec::new("Moxen Agent", (1440.0, 900.0), || (), view)
    })
    .srgb_blend(true)
    .run();
}
