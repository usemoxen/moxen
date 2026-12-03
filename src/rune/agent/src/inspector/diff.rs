//! The Diff tab: the thread's whole patch through rune-kit's DiffView, with
//! the file list, +/- counts, per-file folding and the split/unified toggle
//! the kit carries, over a summary line of its own.

use moxen_agent_data::{
    git::{Patch, PatchFile},
    model::ThreadId,
};
use moxen_ui::{Theme, tokens::type_};
use rune::{El, col, row, text};
use rune_kit::diff::{DiffMode, DiffState, DiffView, FoldRow};

use moxen_agent_data::model::ThreadSource;

use crate::State;

/// The thread's patch, as the kit's own diff model parses it.
pub fn state(s: &State, id: ThreadId) -> DiffState {
    match s.inspector.source.tree_patch(id) {
        Some(Patch::Ready(files)) if !files.is_empty() => {
            DiffState::new(rune_kit::diff::parse(&patch_text(&files)))
        }
        _ => DiffState::new(Vec::new()),
    }
}

/// The data crate's parsed patch lines, back as one unified `git diff`
/// text: the kit's parser reads the same thing the server sent.
fn patch_text(files: &[PatchFile]) -> String {
    let mut out = String::new();
    for file in files {
        out.push_str(&format!("diff --git a/{0} b/{0}\n", file.path));
        for line in &file.lines {
            if line.sign == '@' {
                // A hunk header carries its own @@ line whole.
                out.push_str(&line.text);
            } else {
                out.push(line.sign);
                out.push_str(&line.text);
            }
            out.push('\n');
        }
    }
    out
}

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let files = match s.inspector.source.tree_patch(id) {
        Some(Patch::Ready(files)) => files,
        _ => vec![],
    };
    if files.is_empty() {
        return super::tasks::empty(theme);
    }
    let (added, deleted) = files.iter().fold((0, 0), |(a, d), file| {
        (a + file.additions, d + file.deletions)
    });
    // The summary line: how many files, and the two counts.
    let summary = row()
        .key("diff-summary")
        .w_full()
        .items_center()
        .gap(10.)
        .child(
            text(format!("{} {}", files.len(), message_files(files.len())))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(
            text(format!("+{added}"))
                .font(type_::UI_MEDIUM)
                .color(t.diff_add),
        )
        .child(
            text(format!("\u{2212}{deleted}"))
                .font(type_::UI_MEDIUM)
                .color(t.diff_del),
        );
    // The split/unified toggle, as the kit's own modes spell them.
    let mut modes = row().gap(4.).padding(2.).radius(6.).fill(t.surface_sunk);
    for (mode, label) in [(DiffMode::Unified, "Unified"), (DiffMode::Split, "Split")] {
        let chosen = s.inspector.diff.mode() == mode;
        modes = modes.child(
            moxen_ui::controls::button(
                row().h(20.).px(8.).items_center().radius(4.),
                &format!("diff-mode-{}", label.to_lowercase()),
                label,
                t,
            )
            .fill(if chosen {
                t.surface_float
            } else {
                rune::Color::TRANSPARENT
            })
            .checked(chosen)
            .on_press(move |s: &mut State| s.inspector.diff.set_mode(mode))
            .child(
                text(label)
                    .font(type_::SMALL)
                    .color(if chosen { t.ink_1 } else { t.ink_2 }),
            ),
        );
    }
    let diff_view = DiffView::new(
        |s: &State| &s.inspector.diff,
        |s: &mut State| &mut s.inspector.diff,
    )
    .key("inspector-diff")
    .fold_row(FoldRow::Summary)
    .build(s, &moxen_ui::kit::kit(theme));
    col()
        .key("inspector-diff-tab")
        .w_full()
        .gap(10.)
        .child(summary)
        .child(modes)
        .child(
            col()
                .w_full()
                .border_sides([1., 1., 1., 1.], t.line_1)
                .radius(8.)
                .clip_soft(0.)
                .child(diff_view)
                .min_h(200.)
                .max_h(560.),
        )
}

fn message_files(count: usize) -> &'static str {
    if count == 1 { "file" } else { "files" }
}
