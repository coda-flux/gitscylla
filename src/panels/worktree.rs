//! The “Add worktree” form.

use super::*;
use gpui::div;
use crate::app::worktree_actions::{short_ref, WorktreeForm, WorktreeMode};

const SHOWN_REFS: usize = 200;

impl App {
    pub(crate) fn worktree_form(&self, dialog: &Dialog, form: &WorktreeForm, cx: &Context<Self>) -> Div {
        let small = |text: String, color| label(text, color).text_size(crate::tpx(12.));
        let mode = |id: &'static str, text: &'static str, mode: WorktreeMode| {
            outlined(
                simple(id, text, cx, move |app| app.set_worktree_mode(mode)).text_size(crate::tpx(12.)),
                form.mode == mode,
            )
            .debug_selector(move || id.into()) // Only used by tests.
        };
        let refs = self.worktree_refs(form);
        let hidden = refs.len().saturating_sub(SHOWN_REFS);
        let list_title = match form.mode {
            WorktreeMode::NewBranch => "Start from",
            WorktreeMode::Existing => "Branch",
            WorktreeMode::Detached => "Check out",
        };
        let edited = dialog.extra != form.suggested;
        let message = form
            .failure
            .clone()
            .or_else(|| form.problem.clone().filter(|problem| !problem.is_empty()));
        column()
            .gap_3p5()
            .child(
                row()
                    .flex_wrap()
                    .gap_1p5()
                    .child(mode("worktree-new", "New branch", WorktreeMode::NewBranch))
                    .child(mode("worktree-existing", "Existing branch", WorktreeMode::Existing))
                    .child(mode("worktree-detached", "Just a commit (detached)", WorktreeMode::Detached)),
            )
            .when(form.mode == WorktreeMode::Detached, |col| {
                col.child(
                    small(
                        "For looking at or testing a version. New commits here won't belong to a branch, so create one first if you want to keep them.".into(),
                        MUTED,
                    )
                    .whitespace_normal()
                    .debug_selector(|| "worktree-detached-note".into()), // Only used by tests.
                )
            })
            .when(form.mode == WorktreeMode::NewBranch, |col| {
                col.child(
                    column()
                        .gap_1p5()
                        .child(small("Branch name".into(), MUTED))
                        .child(self.dialog_input(Field::Value, "e.g. feature/login", &dialog.value, false, cx)),
                )
            })
            .child(
                column()
                    .gap_1p5()
                    .child(
                        row()
                            .gap_2()
                            .child(small(list_title.into(), MUTED))
                            .child(small(short_ref(&form.start), TEAL).flex_1().min_w_0().truncate()),
                    )
                    .child(self.dialog_input(
                        Field::WorktreeSearch,
                        if form.mode == WorktreeMode::Existing { "Search branches…" } else { "Search branches and tags, or enter a commit…" },
                        &form.search,
                        false,
                        cx,
                    ))
                    .child(
                        column()
                            .id("worktree-refs")
                            // The form keeps its height when the name field above comes and goes.
                            .h(px(match form.mode {
                                WorktreeMode::NewBranch => 150.,
                                WorktreeMode::Existing => 223.,
                                WorktreeMode::Detached => 173.,
                            }))
                            .overflow_y_scroll()
                            .p_1()
                            .rounded_sm()
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .when(refs.is_empty(), |list| list.child(small("Nothing matches.".into(), MUTED).p_2()))
                            .children(refs.into_iter().take(SHOWN_REFS).enumerate().map(|(index, item)| {
                                let selected = item.reference == form.start;
                                let reference = item.reference.clone();
                                let name = item.label.clone();
                                let used = item.used_by.is_some();
                                row()
                                    .id(("worktree-ref", index))
                                    .debug_selector(move || format!("worktree-ref:{name}")) // Only used by tests.
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_1()
                                    .gap_2()
                                    .rounded_sm()
                                    .when(selected, |item| item.bg(rgb(SELECTED)))
                                    .when(!used, |item| {
                                        item.cursor_pointer()
                                            .when(!selected, |item| item.hover(|style| style.bg(rgb(0x232833))))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.choose_worktree_start(&reference);
                                                cx.notify();
                                            }))
                                    })
                                    .child(
                                        small(item.label, if used { MUTED } else { TEXT }).flex_1().min_w_0().truncate(),
                                    )
                                    .when(!item.kind.is_empty(), |row| {
                                        row.child(label(item.kind, MUTED).text_size(crate::tpx(11.)))
                                    })
                                    .when_some(item.used_by, |row, tree| {
                                        let here = tree.path == self.repo.root;
                                        let path = tree.path.clone();
                                        row.child(
                                            label(
                                                if here {
                                                    "open here".to_owned()
                                                } else if tree.missing {
                                                    "in a missing worktree".to_owned()
                                                } else {
                                                    format!("in {}", tree.name())
                                                },
                                                MUTED,
                                            )
                                            .text_size(crate::tpx(11.)),
                                        )
                                        .when(!here, |row| {
                                            row.child(
                                                simple(
                                                    ("worktree-open", index),
                                                    if tree.missing { "Clear…" } else { "Open" },
                                                    cx,
                                                    move |app| app.open_worktree(&path),
                                                )
                                                .text_size(crate::tpx(11.))
                                                .text_color(rgb(TEAL)),
                                            )
                                        })
                                    })
                            }))
                            .when(hidden > 0, |list| {
                                list.child(small(format!("{hidden} more. Search to narrow the list."), MUTED).p_2())
                            }),
                    ),
            )
            .child(
                column()
                    .gap_1p5()
                    .child(
                        row()
                            .child(small("Folder".into(), MUTED))
                            .child(spacer())
                            .when(edited, |row| {
                                row.child(
                                    simple("worktree-suggest", "Use suggested folder", cx, |app| {
                                        let parent = app.dialog.as_ref().and_then(|d| d.worktree.as_ref()).map(|f| f.parent.clone());
                                        if let Some(parent) = parent {
                                            app.set_worktree_parent(parent);
                                        }
                                    })
                                    .text_size(crate::tpx(11.))
                                    .text_color(rgb(TEAL)),
                                )
                            }),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                self.dialog_input(
                                    Field::Extra,
                                    "Filled in when you choose a branch",
                                    &dialog.extra,
                                    false,
                                    cx,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                            .child(outlined(
                                simple("browse-worktree", "Browse…", cx, |app| {
                                    app.pending_pick = Some(crate::PendingPick::WorktreeParent);
                                })
                                .h(crate::room(34.))
                                .px_3(),
                                false,
                            )),
                    )
                    .child(
                        label(
                            if dialog.extra.is_empty() {
                                format!("New worktrees go in {}", form.parent)
                            } else {
                                format!("Creates {}", crate::platform::expand_tilde(dialog.extra.trim()))
                            },
                            MUTED,
                        )
                            .text_size(crate::tpx(11.))
                            .whitespace_normal(),
                    )
                    .when_some(form.note, |col, note| {
                        col.child(small(note.into(), 0xe5c07b).whitespace_normal())
                    }),
            )
            .child(checkbox("worktree-open-after", !form.keep_closed, "Open it when it is created", cx, |app| {
                if let Some(form) = app.dialog.as_mut().and_then(|dialog| dialog.worktree.as_mut()) {
                    form.keep_closed = !form.keep_closed;
                }
            }))
            .child(div().min_h(px(18.)).when_some(message, |place, message| {
                place.child(small(message, 0xff8888).whitespace_normal().debug_selector(|| "worktree-problem".into()))
            }))
    }
}
