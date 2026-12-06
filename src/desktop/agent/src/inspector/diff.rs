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

use crate::State;

/// The thread's patch, as the kit's own diff model parses it.
pub fn state(s: &State, id: ThreadId) -> DiffState {
    match s.source.server().tree_patch(id) {
        Some(Patch::Ready(files)) if !files.is_empty() => {
            let mut state = DiffState::new(rune_kit::diff::parse(&patch_text(&files)));
            // The first file stands open; the rest wait collapsed behind
            // their summary rows, the way the review surface reads a patch.
            for at in 1..files.len() {
                state.set_collapsed(at, true);
            }
            state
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
    let files = match s.source.server().tree_patch(id) {
        Some(Patch::Ready(files)) if !files.is_empty() => files,
        patch => return empty(theme, patch),
    };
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

/// The tab with no patch to show, in the card Agents and Background use:
/// what will show here, or that it is being read, or why it could not be.
pub(super) fn empty(theme: Theme, patch: Option<Patch>) -> El {
    use crate::words::{message, own};
    let (title, body) = match &patch {
        None | Some(Patch::Loading) => (
            own("Reading the changes", "Leyendo los cambios"),
            own(
                "The files this thread changed, against where it started.",
                "Los archivos que cambió este hilo, frente a donde empezó.",
            )
            .to_string(),
        ),
        Some(Patch::Failed(why)) => (
            own(
                "Couldn't read the changes",
                "No se pudieron leer los cambios",
            ),
            why.clone(),
        ),
        Some(Patch::Missing | Patch::Ready(_)) => (
            own("No changes yet", "Todavía no hay cambios"),
            message("side.turns_that_change_files_aded").to_string(),
        ),
    };
    super::tasks::empty_state(theme, "diff-empty", &moxen_ui::icons::EDIT, title, &body)
}

fn message_files(count: usize) -> &'static str {
    if count == 1 { "file" } else { "files" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rebuilt_patch_parses_to_every_file() {
        let s = crate::State::default();
        let id = s.inspector.thread;
        let Some(Patch::Ready(files)) = s.source.server().tree_patch(id) else {
            panic!("the mock has a patch");
        };
        let parsed = rune_kit::diff::parse(&patch_text(&files));
        let names: Vec<String> = parsed
            .iter()
            .map(|f| f.new_path.clone().unwrap_or_default())
            .collect();
        assert_eq!(
            names,
            ["tests/picker.rs", "src/model_picker.rs", "src/workspace.rs"],
            "every fixture file must survive the rebuild"
        );
        let state = state(&s, id);
        assert!(!state.collapsed(0));
        assert!(state.collapsed(1) && state.collapsed(2));
    }
}
