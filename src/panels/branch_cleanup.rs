//! The “Clean Up Branches” panel.

use super::*;
use crate::app::{ai_merge_actions::count, branch_cleanup::BranchCleanup};

impl App {
    pub(crate) fn branch_cleanup_modal(&self, cleanup: &BranchCleanup, cx: &Context<Self>) -> Div {
        let small = |text: String, color| label(text, color).text_size(crate::tpx(12.));
        let checking = cleanup.is_checking() || self.fetch.is_some();
        let chosen = cleanup.chosen();
        let lost: usize = chosen.iter().filter(|branch| !branch.is_safe()).map(|branch| branch.unique).sum();
        let empty = git::FinishedBranches::default();
        let (found, problem) = match &cleanup.found {
            Ok(found) => (found, None),
            Err(error) => (&empty, Some(error.clone())),
        };
        let safe: Vec<String> =
            found.branches.iter().filter(|branch| branch.is_safe()).map(|branch| branch.name.clone()).collect();
        let base = found.base.clone();
        column()
            .w(crate::room(640.))
            .max_w(gpui::relative(0.96))
            .max_h_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .flex_shrink_0()
                    .child(label("Clean Up Branches", TEXT).text_size(crate::tpx(18.)))
                    .child(spacer())
                    .child(simple("close-branch-cleanup", "×", cx, |app| app.branch_cleanup = None)),
            )
            .child(
                small(
                    "Local branches that are merged, or whose branch on the server was deleted. Branches on the server are not touched.".into(),
                    MUTED,
                )
                .whitespace_normal(),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .child(outlined(
                        simple("cleanup-select-safe", "Select all merged", cx, move |app| {
                            if let Some(cleanup) = &mut app.branch_cleanup {
                                cleanup.selected = safe.iter().cloned().collect();
                            }
                        })
                        .text_size(crate::tpx(12.)),
                        false,
                    ))
                    .child(outlined(
                        simple("cleanup-select-none", "Select none", cx, |app| {
                            if let Some(cleanup) = &mut app.branch_cleanup {
                                cleanup.selected.clear();
                            }
                        })
                        .text_size(crate::tpx(12.)),
                        false,
                    ))
                    .child(spacer())
                    .child(outlined(
                        simple("cleanup-refresh", if checking { "Checking…" } else { "Fetch and check again" }, cx, move |app| {
                            if !checking {
                                app.refresh_branch_cleanup();
                            }
                        })
                        .text_size(crate::tpx(12.)),
                        false,
                    )),
            )
            .child(
                column()
                    .id("cleanup-list")
                    .min_h(px(120.))
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .p_1()
                    .rounded_sm()
                    .bg(rgb(BACKGROUND))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .when(found.branches.is_empty(), |list| {
                        let (text, color) = match problem {
                            Some(problem) => (problem, 0xff8888),
                            None if checking => (cleanup.checking_text(), MUTED),
                            None => ("Nothing to clean up.".into(), MUTED),
                        };
                        list.child(small(text, color).p_2().whitespace_normal())
                    })
                    .children(found.branches.iter().enumerate().map(|(index, branch)| {
                        let name = branch.name.clone();
                        let commits = count(branch.unique, "commit");
                        let (state, color) = if branch.unique == 0 {
                            (format!("Merged into {base}"), GREEN)
                        } else if branch.included {
                            (format!("Its changes are already in {base}"), GREEN)
                        } else {
                            (format!("{commits} not in {base}"), 0xe5c07b)
                        };
                        let state = if branch.gone { format!("{state}  ·  deleted on the server") } else { state };
                        row()
                            .flex_shrink_0()
                            .gap_2()
                            .px_1()
                            .py_1()
                            .child(checkbox(("cleanup-branch", index), cleanup.selected.contains(&name), "", cx, move |app| {
                                if let Some(cleanup) = &mut app.branch_cleanup {
                                    if !cleanup.selected.remove(&name) {
                                        cleanup.selected.insert(name.clone());
                                    }
                                }
                            }))
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .child(label(branch.name.clone(), TEXT).truncate())
                                    .child(
                                        label(format!("{}  ·  {}", branch.age, branch.subject), MUTED)
                                            .text_size(crate::tpx(11.))
                                            .truncate(),
                                    ),
                            )
                            .child(label(state, color).flex_shrink_0().text_size(crate::tpx(11.)))
                    })),
            )
            // Always takes up its space, so that ticking a branch doesn't move the buttons.
            .child(gpui::div().flex_shrink_0().min_h(px(18.)).when(lost > 0, |place| {
                place.child(
                    small(format!("{} may exist only on the selected branches, and would be lost.", count(lost, "commit")), 0xff8888)
                        .debug_selector(|| "cleanup-warning".into()), // Only used by tests.
                )
            }))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .child(spacer())
                    .child(outlined(simple("cleanup-cancel", "Cancel", cx, |app| app.branch_cleanup = None), false))
                    .child({
                        let text = match chosen.len() {
                            0 => "Delete Branches".to_owned(),
                            1 => "Delete 1 Branch".to_owned(),
                            n => format!("Delete {n} Branches"),
                        };
                        let delete = simple("cleanup-delete", text, cx, App::delete_finished_branches);
                        if chosen.is_empty() {
                            outlined(delete, false).text_color(rgb(MUTED))
                        } else {
                            outlined(delete, false).text_color(rgb(DANGER))
                        }
                    }),
            )
    }
}
