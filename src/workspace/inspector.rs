use super::*;
use crate::app::ai_merge_actions::count;

impl App {
    pub(super) fn path_controls(&self, cx: &Context<Self>) -> Div {
        row()
            .justify_center()
            .gap_1()
            .child(outlined(
                simple("path-mode", "", cx, |app| app.tree_view = false)
                    .gap_1p5()
                    .child(icons::icon(
                        "icons/list.svg",
                        12.,
                        if !self.tree_view { TEXT } else { MUTED },
                    ))
                    .child(label("Path", if !self.tree_view { TEXT } else { MUTED })),
                !self.tree_view,
            ))
            .child(outlined(
                simple("tree-mode", "", cx, |app| app.tree_view = true)
                    .gap_1p5()
                    .child(icons::icon(
                        "icons/tree.svg",
                        12.,
                        if self.tree_view { TEXT } else { MUTED },
                    ))
                    .child(label("Tree", if self.tree_view { TEXT } else { MUTED })),
                self.tree_view,
            ))
    }

    pub(super) fn tree_indent_guides(depth: usize) -> impl IntoIterator<Item = Div> {
        (0..depth).map(|_| {
            div()
                .w(px(14.))
                .h_full()
                .flex_none()
                .flex()
                .justify_center()
                .child(div().w(px(1.)).h_full().bg(rgb(0x2f3542)))
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tree_folder_row(
        &self,
        id_prefix: &'static str,
        idx: usize,
        key: String,
        full_path: String,
        folder_label: String,
        depth: usize,
        file_count: usize,
        collapsed: bool,
        wip_staged: Option<bool>,
        row_h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let toggle_key = key.clone();
        let action_path = full_path.clone();
        let ctx_dir_path = format!("{}/", full_path.trim_end_matches('/'));
        row()
            .h(px(row_h))
            .w_full()
            .flex_shrink_0()
            .pr_1()
            .rounded_sm()
            .hover(|s| s.bg(rgb(0x2b313e)))
            .when(wip_staged == Some(false), |r| {
                r.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                        app.commit_menu = None;
                        app.ref_menu = None;
                        app.tab_menu = None;
                        app.file_menu = Some(FileContextMenu {
                            path: ctx_dir_path.clone(),
                            staged: false,
                            untracked: true,
                            commit_sha: None,
                            x: f32::from(event.position.x),
                            y: f32::from(event.position.y),
                        });
                        cx.notify();
                    }),
                )
            })
            .children(Self::tree_indent_guides(depth))
            .child(
                simple((id_prefix, idx), "", cx, move |app| {
                    if !app.collapsed_tree_folders.remove(&toggle_key) {
                        app.collapsed_tree_folders.insert(toggle_key.clone());
                    }
                })
                .flex_1()
                .min_w_0()
                .h_full()
                .px_1()
                .gap_1p5()
                .child(icons::icon(
                    if collapsed {
                        "icons/chevron-right.svg"
                    } else {
                        "icons/chevron-down.svg"
                    },
                    11.,
                    MUTED,
                ))
                .child(icons::icon("icons/folder.svg", 13., 0x8ea4c8))
                .child(
                    label(folder_label, 0xc7cedb)
                        .text_size(crate::tpx(12.))
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    label(file_count.to_string(), MUTED)
                        .text_size(crate::tpx(10.5))
                        .px_1(),
                ),
            )
            .when_some(wip_staged.filter(|_| self.real()), |r, staged| {
                let btn_id = if staged {
                    ("unstage-folder", idx)
                } else {
                    ("stage-folder", idx)
                };
                r.child(
                    simple(
                        btn_id,
                        if staged { "−" } else { "+" },
                        cx,
                        move |app| {
                            if staged {
                                app.action(
                                    "Unstage folder",
                                    &["reset", "HEAD", "--", &action_path],
                                );
                            } else if git::is_empty_dir_path(&app.repo.root, &action_path) {
                                app.stage_file_or_empty_dir(&action_path);
                            } else {
                                app.action("Stage folder", &["add", "--", &action_path]);
                            }
                        },
                    )
                    .px_1()
                    .text_color(rgb(if staged { 0xe0b25c } else { GREEN })),
                )
            })
    }

    pub(super) fn inspector(&self, cx: &Context<Self>, width: Pixels) -> Div {
        let panel = column()
            .w(width)
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL));
        let inspected: Option<(Option<&str>, &git::Commit)> = if let Some(commit) = self
            .selected
            .and_then(|index| self.repo.commits.get(index))
        {
            Some((None, commit))
        } else if let Some((stash_ref, commit)) = &self.selected_stash {
            Some((Some(stash_ref.as_str()), commit))
        } else {
            None
        };
        if let Some((stash_label, commit)) = inspected {
            let id = commit.id.clone();
            let short = &commit.id[..commit.id.len().min(7)];
            let stash_ref_owned = stash_label.map(str::to_string);
            let paths = if self.show_all_commit_files && stash_label.is_none() {
                self.all_commit_files.as_deref().unwrap_or_default()
            } else {
                &self.commit_files
            };
            let mut visible_paths = paths.iter().collect::<Vec<_>>();
            if self.reverse_file_order {
                visible_paths.reverse();
            }
            return panel
                .child(
                    row()
                        .h(px(36.))
                        .justify_center()
                        .gap_2()
                        .bg(rgb(SELECTED))
                        .child(format!(
                            "{} in working directory",
                            count(self.repo.change_count(), "file change")
                        ))
                        .child(outlined(
                            simple("work-changes", "View Changes", cx, Self::working_tree),
                            false,
                        )),
                )
                .when_some(
                    self.compare_commit.and_then(|c| self.repo.commits.get(c)),
                    |p, other| {
                        let other_short: String = other.id.chars().take(7).collect();
                        p.child(
                            row()
                                .h(px(30.))
                                .px_3()
                                .gap_2()
                                .bg(rgb(0x213a44))
                                .border_b_1()
                                .border_color(rgb(BORDER))
                                .child(label(format!("Comparing {other_short} ↔ {short}"), TEAL).text_size(crate::tpx(12.)))
                                .child(spacer())
                                .child(outlined(
                                    simple("clear-compare", "Clear", cx, |app| {
                                        if let Some(sel) = app.selected {
                                            app.select_commit(sel);
                                        }
                                    })
                                    .text_size(crate::tpx(11.)),
                                    false,
                                )),
                        )
                    },
                )
                .child(
                    row()
                        .h(px(36.))
                        .px_3()
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(if let Some(ref sref) = stash_ref_owned {
                            label(format!("stash: {sref}"), 0xffe39e).into_any_element()
                        } else {
                            let sha_click = id.clone();
                            button(
                                "commit-header-sha",
                                format!("commit: {short}"),
                                cx,
                                move |app, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(sha_click.clone()));
                                    app.notice = format!(
                                        "Copied commit SHA: {}",
                                        &sha_click[..sha_click.len().min(7)]
                                    );
                                    app.error = false;
                                },
                            )
                            .px_1()
                            .text_color(rgb(TEXT))
                            .into_any_element()
                        })
                        .when_some(self.commit_signature.as_ref().filter(|(id, status, _)| {
                            *id == commit.id && !status.is_empty() && status != "N"
                        }), |hdr, (_, status, signer)| {
                            let (badge_text, bg, fg) = match status.as_str() {
                                "G" => ("✓ Verified", 0x264b39, 0x9ef0b5),
                                "U" => ("✓ Signed", 0x3b4834, 0xd8f0b5),
                                "B" | "R" => ("✗ Invalid Sig", 0x572b30, 0xfa9f99),
                                _ => ("Signed", 0x4b4228, 0xf0d68a),
                            };
                            let text = if signer.is_empty() {
                                badge_text.to_string()
                            } else {
                                format!("{badge_text} · {}", signer)
                            };
                            hdr.child(
                                label(text, fg)
                                    .bg(rgb(bg))
                                    .px_2()
                                    .ml_2()
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.5))
                                    .truncate(),
                            )
                        })
                        .child(spacer())
                        .when_some(stash_ref_owned.clone(), |hdr, sref| {
                            let s_apply = sref.clone();
                            let s_pop = sref.clone();
                            let s_drop = sref.clone();
                            hdr.child(outlined(
                                button(
                                    "explain-stash-ai",
                                    if self.ai_busy { "✦ …" } else { "✦ Explain stash" },
                                    cx,
                                    |app, _, cx| app.explain_stash_ai(cx),
                                )
                                .px_1p5()
                                .text_size(crate::tpx(11.))
                                .text_color(rgb(0xc4b5fd)),
                                false,
                            ))
                            .child(simple("insp-stash-apply", "Apply", cx, move |app| {
                                app.action("Apply stash", &["stash", "apply", &s_apply]);
                            }))
                            .child(simple("insp-stash-pop", "Pop", cx, move |app| {
                                app.dialog("Pop stash", &s_pop);
                            }))
                            .child(
                                simple("insp-stash-drop", "Drop", cx, move |app| {
                                    app.dialog("Drop stash", &s_drop);
                                })
                                .text_color(rgb(0xe87b7b)),
                            )
                        })
                        .when(stash_ref_owned.is_none(), |hdr| {
                            let full_msg = if commit.body.trim().is_empty() {
                                commit.subject.clone()
                            } else {
                                format!("{}\n\n{}", commit.subject, commit.body.trim())
                            };
                            hdr.child(
                                button("copy-id", "Copy ID", cx, move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(id.clone()))
                                })
                                .px_1()
                                .text_size(crate::tpx(11.)),
                            )
                            .child(
                                button("copy-msg", "Copy Message", cx, move |app, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(full_msg.clone()));
                                    app.notice = "Commit message copied".into();
                                    app.error = false;
                                })
                                .px_1()
                                .text_size(crate::tpx(11.)),
                            )
                            .child(
                                row()
                                    .id("commit-actions")
                                    .px_1p5()
                                    .min_h(px(24.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x414a5c)))
                                    .text_size(crate::tpx(11.))
                                    .child("Actions")
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|app, event: &gpui::MouseDownEvent, _, cx| {
                                            if let Some(commit_index) = app.selected {
                                                app.file_menu = None;
                                                app.ref_menu = None;
                                                app.commit_menu = Some(CommitContextMenu {
                                                    commit_index,
                                                    x: f32::from(event.position.x) - 240.,
                                                    y: f32::from(event.position.y) + 12.,
                                                    reset_submenu: false,
                                                });
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            )
                        }),
                )
                .child(
                    column()
                        .px_3()
                        .pt_3()
                        .gap_3()
                        .child(
                            column()
                                .id("commit-msg-card")
                                .h(px(132.))
                                .rounded_md()
                                .bg(rgb(BACKGROUND))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .p_3()
                                .gap_1p5()
                                .overflow_y_scroll()
                                .child(
                                    label(commit.subject.clone(), TEXT)
                                        .text_size(px(13.5 * self.zoom_scale())),
                                )
                                .when(!commit.body.trim().is_empty(), |card| {
                                    card.child(
                                        label(commit.body.clone(), MUTED)
                                            .text_size(px(11.5 * self.zoom_scale())),
                                    )
                                }),
                        )
                        .when(stash_ref_owned.is_none(), |details| {
                            details.child(
                                row()
                                    .gap_2()
                                    .child(outlined(
                                        button(
                                            "explain-commit-ai",
                                            if self.ai_busy { "✦ …" } else { "✦ Explain" },
                                            cx,
                                            |app, _, cx| app.explain_commit_ai(cx),
                                        )
                                        .px_1p5()
                                        .text_size(crate::tpx(11.))
                                        .text_color(rgb(0xc4b5fd)),
                                        false,
                                    ))
                                    .child(outlined(
                                        button(
                                            "recompose-commit-ai",
                                            if self.ai_busy { "✦ …" } else { "✦ Recompose" },
                                            cx,
                                            |app, _, cx| app.recompose_commit_ai(cx),
                                        )
                                        .px_1p5()
                                        .text_size(crate::tpx(11.))
                                        .text_color(rgb(0xc4b5fd)),
                                        false,
                                    ))
                            )
                        })
                        .when(!commit.refs.is_empty(), |details| {
                            let (pills, _) =
                                parse_ref_pills_with_remotes(&commit.refs, &self.repo.remotes);
                            details.when(!pills.is_empty(), |d| {
                                d.child(
                                    row()
                                        .flex_wrap()
                                        .gap_1p5()
                                        .children(pills.into_iter().map(|pill| {
                                            let (bg, fg) = match pill.kind {
                                                RefPillKind::Head => (0x245f6c, 0xf4ffff),
                                                RefPillKind::Tag => (0x5c4820, 0xffe39e),
                                                RefPillKind::Branch => (0x2b3b52, 0xd0e2ff),
                                            };
                                            let display = pill.display_name().to_string();
                                            row()
                                                .gap_1()
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .bg(rgb(bg))
                                                .when(pill.kind == RefPillKind::Tag, |r| {
                                                    r.child(icons::icon("icons/tag.svg", 10., fg))
                                                })
                                                .child(
                                                    label(display, fg)
                                                        .text_size(crate::tpx(11.))
                                                        .whitespace_nowrap(),
                                                )
                                                .when(pill.has_local, |r| {
                                                    r.child(icons::icon("icons/laptop.svg", 10., fg))
                                                })
                                                .when(pill.has_remote, |r| {
                                                    r.child(icons::icon("icons/cloud.svg", 10., fg))
                                                })
                                        })),
                                )
                            })
                        })
                        .child(
                            row()
                                .gap_2()
                                .child({
                                    let avatar_seed = if !commit.author_email.is_empty() {
                                        commit.author_email.as_str()
                                    } else {
                                        commit.author.as_str()
                                    };
                                    div()
                                        .size(px(36.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .overflow_hidden()
                                        .bg(rgb(0xf0f2f5))
                                        .child(identicon_avatar(avatar_seed, 36., false))
                                })
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(commit.author.clone())
                                        .child(
                                            label(format!("authored {}", commit.date), MUTED)
                                                .text_size(crate::tpx(12.)),
                                        ),
                                )
                                .when(commit.parents.len() == 1, |r| {
                                    let pid = commit.parents[0].clone();
                                    let pshort: String = pid.chars().take(6).collect();
                                    r.child(
                                        row()
                                            .gap_1()
                                            .child(label("parent:", MUTED).text_size(crate::tpx(11.5)))
                                            .child(
                                                simple("commit-parent-inline", pshort, cx, move |app| {
                                                    app.select_parent(&pid);
                                                })
                                                .px_1()
                                                .text_size(crate::tpx(11.5))
                                                .text_color(rgb(TEXT)),
                                            ),
                                    )
                                }),
                        )
                        .when(
                            !commit.committer.is_empty()
                                && (commit.committer != commit.author
                                    || commit.committed_date != commit.date),
                            |details| {
                                details.child(
                                    row()
                                        .gap_2()
                                        .child(
                                            div()
                                                .size(px(36.))
                                                .flex_shrink_0()
                                                .rounded_md()
                                                .overflow_hidden()
                                                .bg(rgb(0xf0f2f5))
                                                .child(identicon_avatar(&commit.committer, 36., false)),
                                        )
                                        .child(
                                            column()
                                                .child(label(commit.committer.clone(), TEXT))
                                                .child(
                                                    label(
                                                        format!("committed {}", commit.committed_date),
                                                        MUTED,
                                                    )
                                                    .text_size(crate::tpx(12.)),
                                                ),
                                        ),
                                )
                            },
                        )
                        .when(!git::parse_coauthors(&commit.body).is_empty(), |details| {
                            let coauthors = git::parse_coauthors(&commit.body).join(", ");
                            details.child(
                                label(format!("Co-authored by {coauthors}"), MUTED)
                                    .text_size(crate::tpx(11.)),
                            )
                        })
                        .when(commit.parents.len() > 1, |details| {
                            details.child(
                                row()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(label("Parents", MUTED))
                                    .children(commit.parents.iter().enumerate().map(
                                        |(index, parent)| {
                                            let id = parent.clone();
                                            let short: String = parent.chars().take(7).collect();
                                            simple(
                                                ("commit-parent", index),
                                                short,
                                                cx,
                                                move |app| app.select_parent(&id),
                                            )
                                        },
                                    )),
                            )
                        })
                        .child({
                            let mut added = 0usize;
                            let mut modified = 0usize;
                            let mut deleted = 0usize;
                            let mut renamed = 0usize;
                            let mut total_ins = 0usize;
                            let mut total_del = 0usize;
                            for p in &self.commit_files {
                                match self.commit_file_statuses.get(p).copied().unwrap_or('M') {
                                    'A' => added += 1,
                                    'D' => deleted += 1,
                                    'R' | 'C' => renamed += 1,
                                    _ => modified += 1,
                                }
                                if let Some(&(ins, del)) = self.commit_file_stats.get(p) {
                                    total_ins += ins;
                                    total_del += del;
                                }
                            }
                            row()
                                .pt_2()
                                .gap_3()
                                .flex_wrap()
                                .when(added > 0, |r| {
                                    r.child(label(format!("+ {added} added"), GREEN).text_size(crate::tpx(12.)))
                                })
                                .when(modified > 0, |r| {
                                    r.child(label(format!("✎ {modified} modified"), 0xe0b25c).text_size(crate::tpx(12.)))
                                })
                                .when(deleted > 0, |r| {
                                    r.child(label(format!("− {deleted} deleted"), 0xe87b7b).text_size(crate::tpx(12.)))
                                })
                                .when(renamed > 0, |r| {
                                    r.child(label(format!("→ {renamed} renamed"), TEAL).text_size(crate::tpx(12.)))
                                })
                                .when(
                                    added == 0 && modified == 0 && deleted == 0 && renamed == 0,
                                    |r| r.child(label("0 changed files", MUTED).text_size(crate::tpx(12.))),
                                )
                                .when(total_ins > 0 || total_del > 0, |r| {
                                    r.child(
                                        row()
                                            .gap_1p5()
                                            .font_family(crate::code_font())
                                            .text_size(crate::tpx(11.))
                                            .when(total_ins > 0, |s| {
                                                s.child(label(format!("+{total_ins}"), GREEN))
                                            })
                                            .when(total_del > 0, |s| {
                                                s.child(label(format!("−{total_del}"), 0xe87b7b))
                                            }),
                                    )
                                })
                        })
                        .child(
                            row()
                                .gap_2()
                                .justify_between()
                                .child(outlined(
                                    simple(
                                        "commit-file-order",
                                        if self.reverse_file_order {
                                            "Z–A"
                                        } else {
                                            "A–Z"
                                        },
                                        cx,
                                        |app| app.reverse_file_order = !app.reverse_file_order,
                                    ),
                                    false,
                                ))
                                .child(self.path_controls(cx))
                                .when(self.real(), |controls| {
                                    controls.child(checkbox(
                                        "view-all-commit-files",
                                        self.show_all_commit_files,
                                        "View all files",
                                        cx,
                                        Self::toggle_all_commit_files,
                                    ))
                                }),
                        ),
                )
                .child({
                    let commit_sha = commit.id.clone();
                    let list_rows: std::rc::Rc<Vec<FileTreeRow>> = std::rc::Rc::new(if self.tree_view {
                        let path_refs: Vec<&str> = visible_paths.iter().map(|p| p.as_str()).collect();
                        flatten_file_tree(
                            &path_refs,
                            "commit",
                            &self.collapsed_tree_folders,
                            self.reverse_file_order,
                        )
                    } else {
                        visible_paths
                            .into_iter()
                            .enumerate()
                            .map(|(orig_index, p)| FileTreeRow::File {
                                path: p.clone(),
                                name: p.clone(),
                                depth: 0,
                                orig_index,
                            })
                            .collect()
                    });
                    let total_rows = list_rows.len();
                    let is_tree = self.tree_view;
                    gpui::uniform_list(
                        "commit-files",
                        total_rows,
                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                            let mut items = Vec::with_capacity(range.len());
                            for row_idx in range {
                                let Some(trow) = list_rows.get(row_idx) else {
                                    continue;
                                };
                                match trow {
                                    FileTreeRow::Folder {
                                        key,
                                        full_path,
                                        label: folder_label,
                                        depth,
                                        file_count,
                                        collapsed,
                                    } => {
                                        items.push(
                                            app.tree_folder_row(
                                                "commit-tree-dir",
                                                row_idx,
                                                key.clone(),
                                                full_path.clone(),
                                                folder_label.clone(),
                                                *depth,
                                                *file_count,
                                                *collapsed,
                                                None,
                                                28.,
                                                cx,
                                            )
                                            .into_any_element(),
                                        );
                                    }
                                    FileTreeRow::File {
                                        path,
                                        name,
                                        depth,
                                        orig_index,
                                    } => {
                                        let selected = app.file == *path;
                                        let target = path.clone();
                                        let ctx_target = path.clone();
                                        let ctx_sha = commit_sha.clone();
                                        let status_opt = app
                                            .commit_file_statuses
                                            .get(path)
                                            .copied()
                                            .or_else(|| {
                                                app.commit_files
                                                    .binary_search(path)
                                                    .ok()
                                                    .map(|_| 'M')
                                            });
                                        let (badge, badge_color) = match status_opt {
                                            Some('A') => ("+", GREEN),
                                            Some('D') => ("−", 0xe87b7b),
                                            Some('R') | Some('C') => ("→", TEAL),
                                            Some(_) => ("✎", 0xe0b25c),
                                            None => (" ", MUTED),
                                        };
                                        let item_row = row()
                                            .h(px(28.))
                                            .w_full()
                                            .flex_shrink_0()
                                            .children(Self::tree_indent_guides(*depth))
                                            .child(
                                                simple(("commit-file", *orig_index), "", cx, move |app| {
                                                    app.select_file(target.clone(), false)
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Right,
                                                    cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                        app.commit_menu = None;
                                                        app.ref_menu = None;
                                                        app.tab_menu = None;
                                                        app.file_menu = Some(FileContextMenu {
                                                            path: ctx_target.clone(),
                                                            staged: false,
                                                            untracked: false,
                                                            commit_sha: Some(ctx_sha.clone()),
                                                            x: f32::from(ev.position.x),
                                                            y: f32::from(ev.position.y),
                                                        });
                                                        cx.notify();
                                                    }),
                                                )
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .gap_1p5()
                                                .when(selected, |item| item.bg(rgb(SELECTED)))
                                                .child(label(badge, badge_color).w(px(14.)).flex_none())
                                                .child({
                                                    if !is_tree {
                                                        if let Some((dir, fname)) = path.rsplit_once('/') {
                                                            row()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .child(label(format!("{dir}/"), MUTED))
                                                                .child(label(fname.to_string(), TEXT))
                                                        } else {
                                                            row()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .child(label(path.clone(), TEXT))
                                                        }
                                                    } else {
                                                        row()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .child(label(name.clone(), TEXT))
                                                    }
                                                })
                                                .when_some(
                                                    app.commit_file_stats
                                                        .get(path)
                                                        .copied()
                                                        .filter(|&(ins, del)| ins > 0 || del > 0),
                                                    |item, (ins, del)| {
                                                        item.child(
                                                            row()
                                                                .flex_none()
                                                                .gap_1()
                                                                .font_family(crate::code_font())
                                                                .text_size(crate::tpx(10.5))
                                                                .when(ins > 0, |s| {
                                                                    s.child(label(format!("+{ins}"), GREEN))
                                                                })
                                                                .when(del > 0, |s| {
                                                                    s.child(label(format!("−{del}"), 0xe87b7b))
                                                                }),
                                                        )
                                                    },
                                                ),
                                            );
                                        items.push(item_row.into_any_element());
                                    }
                                }
                            }
                            items
                        }),
                    )
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .px_3()
                    .pt_2()
                });
        }

        let staged_count = self
            .repo
            .files
            .iter()
            .filter(|file| file.is_staged())
            .count();
        let can_commit = self.can_commit();
        panel
            .child(
                row()
                    .h(px(36.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .when(self.real() && self.repo.change_count() > 0, |header| {
                        header.child(
                            hinted(outlined(
                                simple("discard-all", "", cx, |app| {
                                    app.dialog("Discard all changes", "");
                                })
                                .child(icons::icon("icons/trash.svg", 14., DANGER)),
                                false,
                            ), "discard-all", cx),
                        )
                    })
                    .child(spacer())
                    .child(format!("{} on", count(self.repo.change_count(), "file change")))
                    .child(
                        label(self.repo.branch.clone(), TEXT)
                            .px_2()
                            .bg(rgb(0x245f6c))
                            .rounded_sm(),
                    )
                    .child(spacer()),
            )
            .when(self.repo.non_utf8_changes > 0, |panel| {
                panel.child(
                    div()
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .bg(rgb(0x3a2f1d))
                        .child(label(
                            format!(
                                "{} with names that are not valid UTF-8, not shown here.",
                                count(self.repo.non_utf8_changes, "changed file")
                            ),
                            0xf2c97d,
                        )),
                )
            })
            .when(self.is_detached_head(), |panel| {
                panel.child(
                    row()
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .gap_2()
                        .bg(rgb(0x3a2f1d))
                        .border_b_1()
                        .border_color(rgb(0x6b5328))
                        .child(label("⚠ You are in a detached HEAD state", 0xf2c97d).text_size(crate::tpx(11.5)))
                        .child(spacer())
                        .child(outlined(
                            simple("detached-create-branch", "Create branch", cx, |app| {
                                app.dialog("Create branch", "");
                            })
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(0xf2c97d)),
                            false,
                        )),
                )
            })
            // A squash merge, a pick without a commit, or a stash can conflict
            // without leaving an operation that Git itself could abort.
            .when(
                self.real() && self.repo.pending_operation.is_none() && self.repo.has_conflicts(),
                |panel| {
                    panel.child(
                        column()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .child(label("Resolve the conflicts, then commit", TEXT))
                            .when(self.task.is_none(), |notice| {
                                notice.child(row().child(outlined(simple("abort-conflicts", "Abort…", cx, |app| {
                                    app.dialog(
                                        "Abort conflicted changes",
                                        "Return conflicted and staged files to the last commit? Staged changes made earlier are discarded too. Saved stashes are kept.",
                                    );
                                }).text_color(rgb(DANGER)), false)))
                            }),
                    )
                },
            )
            .when_some(self.repo.pending_operation, |panel, operation| {
                let idle = self.task.is_none();
                let conflicted = self.repo.has_conflicts();
                let name = operation.name();
                let state = self.repo.operation_state.as_ref();
                let continue_text = if operation == git::PendingOperation::Merge {
                    "Complete Merge".to_owned()
                } else {
                    format!("Continue {name}")
                };
                panel.child(
                    column()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .flex_shrink_0()
                        .bg(rgb(0x2b3140))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(label(
                            state.map_or_else(|| format!("{name} in progress"), |state| state.title.clone()),
                            TEXT,
                        ))
                        .when_some(state.filter(|_| conflicted), |notice, state| {
                            let side = |id, name, color, text: &str| row()
                                .id(id)
                                .items_start()
                                .gap_1p5()
                                .text_size(crate::tpx(11.5))
                                .child(label(name, color).w(px(60.)).flex_shrink_0())
                                .child(label(text.to_owned(), MUTED).min_w_0().flex_1());
                            notice
                                .child(side("operation-current", "Current", GREEN, &state.current))
                                .child(side("operation-incoming", "Incoming", 0x7aa2f7, &state.incoming))
                        })
                        .child(
                            label(
                                if conflicted {
                                    "Resolve every conflicted file to continue."
                                } else if operation == git::PendingOperation::Merge {
                                    "No conflicts left. Complete the merge to commit the staged files."
                                } else {
                                    "No conflicts left. Continue when the staged files are right."
                                },
                                MUTED,
                            )
                            .text_size(crate::tpx(11.5)),
                        )
                        .when(idle, |notice| {
                            notice.child(
                                row()
                                    .gap_2()
                                    .when(!conflicted, |buttons| {
                                        buttons.child(primary(simple("continue-operation", continue_text, cx, App::continue_operation), true))
                                    })
                                    .when(operation.can_skip(), |buttons| {
                                        buttons.child(outlined(simple("skip-operation", "Skip Commit…", cx, |app| {
                                            app.dialog("Skip commit", "Skip the current commit and discard any changes made while resolving it?");
                                        }), false))
                                    })
                                    .child(outlined(simple("abort-operation", "Abort…", cx, move |app| {
                                        app.dialog("Abort operation", &format!("Abort {name} and discard any changes made while resolving conflicts?"));
                                    }).text_color(rgb(DANGER)), false)),
                            )
                        }),
                )
            })
            .child(
                row()
                    .flex_shrink_0()
                    .py_3()
                    .px_3()
                    .gap_2()
                    .justify_between()
                    .child(outlined(
                        simple(
                            "working-file-order",
                            if self.reverse_file_order {
                                "Z–A"
                            } else {
                                "A–Z"
                            },
                            cx,
                            |app| app.reverse_file_order = !app.reverse_file_order,
                        ),
                        false,
                    ))
                    .child(self.path_controls(cx))
                    .when(self.real(), |r| {
                        r.child(outlined(
                            simple("toggle-ignored-files", "Ignored", cx, |app| {
                                app.session.preferences.show_ignored_files =
                                    !app.session.preferences.show_ignored_files;
                                app.save();
                            }),
                            self.session.preferences.show_ignored_files,
                        ))
                    }),
            )
            .when(
                self.repo.files.len() > 5
                    || (self.session.preferences.show_ignored_files
                        && self.repo.ignored_files.len() > 5),
                |panel| {
                let ff_focused = self.editing == Some(Field::FileFilter);
                panel.child(
                    div().flex_shrink_0().px_3().pb_2().child(
                        row()
                            .h(px(28.))
                            .px_2()
                            .gap_1p5()
                            .rounded_sm()
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(if ff_focused { 0x5b82c4 } else { BORDER }))
                            .child(
                                self.borderless_input(
                                    Field::FileFilter,
                                    "Filter changed files…",
                                    &self.file_filter,
                                    false,
                                    cx,
                                )
                                .flex_1()
                                .h_full(),
                            )
                            .when(self.file_filter.is_empty(), |r| {
                                r.child(icons::icon("icons/search.svg", 13., MUTED))
                            })
                            .when(!self.file_filter.is_empty(), |r| {
                                r.child(
                                    simple("clear-file-filter", "×", cx, |app| {
                                        app.file_filter.clear();
                                    })
                                    .px_1()
                                    .text_color(rgb(MUTED)),
                                )
                            }),
                    ),
                )
            })
            .child(
                column()
                    .id("working-files")
                    .relative()
                    .flex_1()
                    .min_h(px(150.))
                    .overflow_hidden()
                    .px(px(self.session.preferences.ui_metrics.panel_pad))
                    .child(
                        gpui::canvas(
                            {
                                let h_cell = self.working_files_height.clone();
                                move |bounds, _, _| {
                                    h_cell.set(f32::from(bounds.size.height));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when(self.repo.has_conflicts(), |panel| {
                        let conflict_indices: std::rc::Rc<Vec<usize>> = std::rc::Rc::new(
                            self.repo
                                .files
                                .iter()
                                .enumerate()
                                .filter_map(|(i, file)| file.is_conflicted().then_some(i))
                                .collect(),
                        );
                        let conflict_count = conflict_indices.len();
                        let row_h = self.session.preferences.ui_metrics.file_row_h;
                        let list_h = ((conflict_count as f32) * row_h).min(112.).max(row_h);
                        panel.child(
                            column()
                                .flex_shrink_0()
                                .child(
                                    row()
                                        .h(px(self.session.preferences.ui_metrics.section_header_h))
                                        .border_b_1()
                                        .border_color(rgb(BORDER))
                                        .child(label(
                                            format!("Conflicted Files ({})", conflict_count + self.repo.non_utf8_conflicts),
                                            0xf59e0b,
                                        ))
                                        .child(spacer())
                                        .when(self.real(), |header| header.child(self.ai_merge_button("ai-merge", cx))),
                                )
                                .child(
                                    gpui::uniform_list(
                                        "conflicted-files",
                                        conflict_count,
                                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                                            let row_h = app.session.preferences.ui_metrics.file_row_h;
                                            let mut out = Vec::with_capacity(range.len());
                                            for index in range {
                                                let Some(&file_idx) = conflict_indices.get(index) else {
                                                    continue;
                                                };
                                                let Some(file) = app.repo.files.get(file_idx) else {
                                                    continue;
                                                };
                                                let path = file.path.clone();
                                                let ours_path = path.clone();
                                                let theirs_path = path.clone();
                                                let external_path = path.clone();
                                                out.push(
                                                    row()
                                                        .flex_shrink_0()
                                                        .gap_1()
                                                        .h(px(row_h))
                                                        .w_full()
                                                        .child(
                                                            simple(("open-conflict", index), "", cx, move |app| {
                                                                app.resolve_file(path.clone());
                                                            })
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .gap_1p5()
                                                            .child(label("!", 0xf59e0b))
                                                            .child(label(file.path.clone(), TEXT).truncate()),
                                                        )
                                                        .child(outlined(simple(("conflict-ours", index), "Current", cx, move |app| {
                                                            app.resolve_conflict_side(&ours_path, false);
                                                        }).flex_shrink_0().text_size(crate::tpx(10.5)).min_h(px(20.)).px_1p5(), false))
                                                        .child(outlined(simple(("conflict-theirs", index), "Incoming", cx, move |app| {
                                                            app.resolve_conflict_side(&theirs_path, true);
                                                        }).flex_shrink_0().text_size(crate::tpx(10.5)).min_h(px(20.)).px_1p5(), false))
                                                        .child(outlined(simple(("external-conflict", index), "External", cx, move |app| {
                                                            app.external_merge(&external_path);
                                                        }).flex_shrink_0().text_size(crate::tpx(10.5)).min_h(px(20.)).px_1p5(), false))
                                                        .into_any_element(),
                                                );
                                            }
                                            out
                                        }),
                                    )
                                    .h(px(list_h))
                                    .w_full(),
                                )
                                .when(self.repo.non_utf8_conflicts > 0, |col| {
                                    col.child(label("Use the terminal for paths with invalid UTF-8.", MUTED))
                                }),
                        )
                    })
                    .children([false, true].into_iter().map(|staged| {
                        let file_q = self.file_filter.trim().to_lowercase();
                        let mut file_indices: Vec<usize> = self
                            .repo
                            .files
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, file)| {
                                let in_group = if staged {
                                    file.is_staged()
                                } else {
                                    file.is_unstaged()
                                };
                                (in_group
                                    && (file_q.is_empty()
                                        || file.path.to_lowercase().contains(&file_q)))
                                .then_some(idx)
                            })
                            .collect();
                        if self.reverse_file_order {
                            file_indices.reverse();
                        }
                        let file_count_total = file_indices.len();
                        let group = if staged { "Staged" } else { "Unstaged" };
                        let group_open = if staged {
                            self.staged_open
                        } else {
                            self.unstaged_open
                        };
                        let ignored_open =
                            self.session.preferences.show_ignored_files && self.ignored_open;
                        let has_below_open = if staged {
                            ignored_open
                        } else {
                            self.staged_open || ignored_open
                        };
                        let unstaged_h = self
                            .session
                            .preferences
                            .unstaged_height
                            .clamp(64.0, 520.0);
                        let staged_h = self
                            .session
                            .preferences
                            .staged_height
                            .clamp(64.0, 520.0);
                        let pane_h = if staged { staged_h } else { unstaged_h };
                        let pair_staged_next = !staged && self.staged_open && ignored_open;
                        let has_files = file_count_total > 0;
                        let mut pane = column().min_w_0();
                        if !group_open {
                            pane = pane.flex_shrink_0();
                        } else if has_below_open {
                            pane = pane.h(px(pane_h)).min_h(px(64.)).flex_shrink();
                        } else {
                            pane = pane.flex_1().min_h(px(64.));
                        }
                        pane
                            .child(
                                row()
                                    .h(px(self.session.preferences.ui_metrics.section_header_h))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        simple(
                                            ("toggle-file-group", staged as usize),
                                            "",
                                            cx,
                                            move |app| {
                                                if staged {
                                                    app.staged_open = !app.staged_open;
                                                } else {
                                                    app.unstaged_open = !app.unstaged_open;
                                                }
                                            },
                                        )
                                        .px_0()
                                        .gap_1p5()
                                        .child(icons::icon(
                                            if group_open {
                                                "icons/chevron-down.svg"
                                            } else {
                                                "icons/chevron-right.svg"
                                            },
                                            12.,
                                            MUTED,
                                        ))
                                        .child(label(
                                            format!("{group} Files ({file_count_total})"),
                                            TEXT,
                                        )),
                                    )
                                    .child(spacer())
                                    .when(staged && staged_count > 0 && self.real(), |header| {
                                        header.child(outlined(
                                            button(
                                                "review-staged",
                                                "✦ Review",
                                                cx,
                                                |app, _, cx| app.review_staged_ai(None, cx),
                                            )
                                            .mr_1()
                                            .flex_shrink_0()
                                            .text_color(rgb(if self.ai_busy { MUTED } else { TEXT })),
                                            false,
                                        ))
                                    })
                                    .when(has_files && !self.repo.has_conflicts(), |header| {
                                        header.child(outlined(
                                            simple(
                                                ("stage-group", staged as usize),
                                                if staged {
                                                    "Unstage All"
                                                } else {
                                                    "Stage All Changes"
                                                },
                                                cx,
                                                move |app| {
                                                    if staged {
                                                        app.action(
                                                            "Unstage all",
                                                            &["reset", "--mixed", "HEAD"],
                                                        );
                                                    } else {
                                                        app.stage_all_changes_with_empty_dirs();
                                                    }
                                                },
                                            )
                                            .text_color(rgb(GREEN)),
                                            false,
                                        ))
                                    }),
                            )
                            .when(group_open, |sec| {
                                let dir_prefix = if staged {
                                    "wip-s-tree-dir"
                                } else {
                                    "wip-u-tree-dir"
                                };
                                let list_id = if staged {
                                    "staged-files-list"
                                } else {
                                    "unstaged-files-list"
                                };
                                let tree_rows: Option<std::rc::Rc<Vec<FileTreeRow>>> = if self.tree_view {
                                    let path_refs: Vec<&str> = file_indices
                                        .iter()
                                        .filter_map(|&idx| self.repo.files.get(idx).map(|f| f.path.as_str()))
                                        .collect();
                                    let scope = if staged { "wip-s" } else { "wip-u" };
                                    Some(std::rc::Rc::new(flatten_file_tree(
                                        &path_refs,
                                        scope,
                                        &self.collapsed_tree_folders,
                                        self.reverse_file_order,
                                    )))
                                } else {
                                    None
                                };
                                let file_indices = std::rc::Rc::new(file_indices);
                                let total_rows = tree_rows
                                    .as_ref()
                                    .map_or(file_indices.len(), |r| r.len());
                                sec.child(
                                    gpui::uniform_list(
                                        list_id,
                                        total_rows,
                                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                                            let row_h = app.session.preferences.ui_metrics.file_row_h;
                                            let render_wip_file = |index: usize,
                                                                   file: &git::File,
                                                                   display_name: String,
                                                                   depth: usize,
                                                                   cx: &Context<Self>| {
                                                let target = file.path.clone();
                                                let stage_target = target.clone();
                                                let ctx_target = target.clone();
                                                let is_untracked = file.index == '?';
                                                let row_group = SharedString::from(format!(
                                                    "{}:{target}",
                                                    if staged { "wip-s-row" } else { "wip-u-row" }
                                                ));
                                                let btn_id = SharedString::from(format!(
                                                    "{}:{target}",
                                                    if staged { "unstage" } else { "stage" }
                                                ));
                                                let is_selected = app.file == target && app.staged_diff == staged;
                                                let change = if staged { file.index } else { file.work };
                                                let (glyph, glyph_color) = match change {
                                                    '?' | 'A' => ("+", GREEN),
                                                    'D' => ("−", 0xe87b7b),
                                                    'U' => ("!", 0xf59e0b),
                                                    _ => ("✎", 0xe0b25c),
                                                };
                                                row()
                                                    .id(row_group.clone())
                                                    .group(row_group.clone())
                                                    .relative()
                                                    .h(px(row_h))
                                                    .w_full()
                                                    .flex_shrink_0()
                                                    .rounded_sm()
                                                    .when(is_selected, |r| r.bg(rgb(0x2e3b56)))
                                                    .when(!is_selected, |r| {
                                                        r.hover(|s| s.bg(rgb(0x2b3342)))
                                                    })
                                                    .children(Self::tree_indent_guides(depth))
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Right,
                                                        cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                            app.commit_menu = None;
                                                            app.file_menu = Some(FileContextMenu {
                                                                path: ctx_target.clone(),
                                                                staged,
                                                                untracked: is_untracked,
                                                                commit_sha: None,
                                                                x: f32::from(event.position.x),
                                                                y: f32::from(event.position.y),
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        row()
                                                            .id((group, index))
                                                            .h_full()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .px_2()
                                                            .gap_1p5()
                                                            .overflow_hidden()
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    app.editing = None;
                                                                    app.select_file(
                                                                        target.clone(),
                                                                        staged,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(
                                                                if file.path.ends_with('/') {
                                                                    icons::icon(
                                                                        "icons/folder.svg",
                                                                        12.,
                                                                        GREEN,
                                                                    )
                                                                    .into_any_element()
                                                                } else {
                                                                    label(glyph, glyph_color)
                                                                        .w(px(12.))
                                                                        .flex_none()
                                                                        .into_any_element()
                                                                },
                                                            )
                                                            .child({
                                                                let is_dir_entry =
                                                                    display_name.ends_with('/');
                                                                let clean_disp = display_name
                                                                    .trim_end_matches('/');
                                                                if let Some((dir_part, base)) =
                                                                    clean_disp.rsplit_once('/')
                                                                {
                                                                    let suffix = if is_dir_entry {
                                                                        "/"
                                                                    } else {
                                                                        ""
                                                                    };
                                                                    row()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .gap_1p5()
                                                                        .overflow_hidden()
                                                                        .whitespace_nowrap()
                                                                        .child(
                                                                            row()
                                                                                .min_w_0()
                                                                                .overflow_hidden()
                                                                                .whitespace_nowrap()
                                                                                .child(label(
                                                                                    format!("{dir_part}/"),
                                                                                    MUTED,
                                                                                ))
                                                                                .child(label(
                                                                                    format!("{base}{suffix}"),
                                                                                    TEXT,
                                                                                )),
                                                                        )
                                                                        .when(is_dir_entry, |r| {
                                                                            r.child(
                                                                                label("empty", MUTED)
                                                                                    .text_size(crate::tpx(10.))
                                                                                    .px_1()
                                                                                    .rounded_sm()
                                                                                    .bg(rgb(0x232934)),
                                                                            )
                                                                        })
                                                                } else {
                                                                    row()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .gap_1p5()
                                                                        .overflow_hidden()
                                                                        .whitespace_nowrap()
                                                                        .child(label(
                                                                            display_name,
                                                                            TEXT,
                                                                        ))
                                                                        .when(is_dir_entry, |r| {
                                                                            r.child(
                                                                                label("empty", MUTED)
                                                                                    .text_size(crate::tpx(10.))
                                                                                    .px_1()
                                                                                    .rounded_sm()
                                                                                    .bg(rgb(0x232934)),
                                                                            )
                                                                        })
                                                                }
                                                            }),
                                                    )
                                                    .child(
                                                        row()
                                                            .id(btn_id)
                                                            .absolute()
                                                            .right_1()
                                                            .opacity(0.)
                                                            .group_hover(row_group, |s| s.opacity(1.))
                                                            .h(px(20.))
                                                            .px_2()
                                                            .flex_shrink_0()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .border_1()
                                                            .border_color(rgb(if staged {
                                                                0xb85c5c
                                                            } else {
                                                                0x3d8b5a
                                                            }))
                                                            .bg(rgb(if staged {
                                                                0x4a2428
                                                            } else {
                                                                0x204731
                                                            }))
                                                            .hover(|s| {
                                                                s.bg(rgb(if staged {
                                                                    0x632e34
                                                                } else {
                                                                    0x295e40
                                                                }))
                                                            })
                                                            .text_size(crate::tpx(10.5))
                                                            .text_color(rgb(if staged {
                                                                0xffc2c2
                                                            } else {
                                                                0xbef5d0
                                                            }))
                                                            .child(if staged {
                                                                "Unstage"
                                                            } else {
                                                                "Stage"
                                                            })
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    app.editing = None;
                                                                    if staged {
                                                                        app.action(
                                                                            "Unstage file",
                                                                            &[
                                                                                "restore",
                                                                                "--staged",
                                                                                "--",
                                                                                &stage_target,
                                                                            ],
                                                                        );
                                                                    } else {
                                                                        app.stage_file_or_empty_dir(&stage_target);
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                    .into_any_element()
                                            };

                                            let mut out = Vec::with_capacity(range.len());
                                            if let Some(trows) = &tree_rows {
                                                for row_idx in range {
                                                    let Some(trow) = trows.get(row_idx) else {
                                                        continue;
                                                    };
                                                    match trow {
                                                        FileTreeRow::Folder {
                                                            key,
                                                            full_path,
                                                            label: folder_label,
                                                            depth,
                                                            file_count,
                                                            collapsed,
                                                        } => {
                                                            out.push(
                                                                app.tree_folder_row(
                                                                    dir_prefix,
                                                                    row_idx,
                                                                    key.clone(),
                                                                    full_path.clone(),
                                                                    folder_label.clone(),
                                                                    *depth,
                                                                    *file_count,
                                                                    *collapsed,
                                                                    Some(staged),
                                                                    row_h,
                                                                    cx,
                                                                )
                                                                .into_any_element(),
                                                            );
                                                        }
                                                        FileTreeRow::File {
                                                            name,
                                                            depth,
                                                            orig_index,
                                                            ..
                                                        } => {
                                                            if let Some(&repo_idx) = file_indices.get(*orig_index) {
                                                                if let Some(file) = app.repo.files.get(repo_idx) {
                                                                    out.push(render_wip_file(
                                                                        *orig_index,
                                                                        file,
                                                                        name.clone(),
                                                                        *depth,
                                                                        cx,
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                for index in range {
                                                    if let Some(&repo_idx) = file_indices.get(index) {
                                                        if let Some(file) = app.repo.files.get(repo_idx) {
                                                            out.push(render_wip_file(
                                                                index,
                                                                file,
                                                                file.path.clone(),
                                                                0,
                                                                cx,
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                            out
                                        }),
                                    )
                                    .flex_1()
                                    .w_full()
                                    .min_h_0(),
                                )
                            })
                            .when(group_open && has_below_open, |sec| {
                                sec.child(
                                    div()
                                        .id(if staged {
                                            "resize-staged-ignored"
                                        } else {
                                            "resize-unstaged-staged"
                                        })
                                        .h(px(7.))
                                        .w_full()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .cursor_ns_resize()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                app.staging_resize_next_initial = if pair_staged_next {
                                                    Some(staged_h)
                                                } else {
                                                    None
                                                };
                                                app.resizing = Some((
                                                    if staged {
                                                        ResizeTarget::StagedFiles
                                                    } else {
                                                        ResizeTarget::UnstagedFiles
                                                    },
                                                    f32::from(ev.position.y),
                                                    pane_h,
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .w(px(48.))
                                                .h(px(2.))
                                                .rounded_full()
                                                .bg(rgb(0x454c59))
                                                .hover(|s| s.bg(rgb(0x6b768a))),
                                        ),
                                )
                            })
                    }))
                    .when(self.session.preferences.show_ignored_files, |col| {
                        let file_q = self.file_filter.trim().to_lowercase();
                        let mut ignored: Vec<&String> = self
                            .repo
                            .ignored_files
                            .iter()
                            .filter(|p| {
                                file_q.is_empty() || p.to_lowercase().contains(&file_q)
                            })
                            .collect();
                        if self.reverse_file_order {
                            ignored.reverse();
                        }
                        let ignored_open = self.ignored_open;
                        let mut pane = column().min_w_0();
                        if !ignored_open {
                            pane = pane.flex_shrink_0();
                        } else {
                            pane = pane.flex_1().min_h(px(64.));
                        }
                        col.child(
                            pane.child(
                                row()
                                    .h(px(self.session.preferences.ui_metrics.section_header_h))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        simple(
                                            "toggle-ignored-group",
                                            "",
                                            cx,
                                            |app| {
                                                app.ignored_open = !app.ignored_open;
                                            },
                                        )
                                        .px_0()
                                        .gap_1p5()
                                        .child(icons::icon(
                                            if ignored_open {
                                                "icons/chevron-down.svg"
                                            } else {
                                                "icons/chevron-right.svg"
                                            },
                                            12.,
                                            MUTED,
                                        ))
                                        .child(label(
                                            format!("Ignored Files ({})", ignored.len()),
                                            TEXT,
                                        )),
                                    ),
                            )
                            .when(ignored_open, |sec| {
                                let ignored_indices: Vec<usize> = self
                                    .repo
                                    .ignored_files
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, p)| {
                                        (file_q.is_empty() || p.to_lowercase().contains(&file_q))
                                            .then_some(i)
                                    })
                                    .collect();
                                let mut ignored_indices = ignored_indices;
                                if self.reverse_file_order {
                                    ignored_indices.reverse();
                                }
                                let tree_rows: Option<std::rc::Rc<Vec<FileTreeRow>>> = if self.tree_view {
                                    let cleaned: Vec<String> = ignored_indices
                                        .iter()
                                        .filter_map(|&i| {
                                            self.repo
                                                .ignored_files
                                                .get(i)
                                                .map(|p| p.trim_end_matches('/').to_string())
                                        })
                                        .collect();
                                    let path_refs: Vec<&str> =
                                        cleaned.iter().map(String::as_str).collect();
                                    Some(std::rc::Rc::new(flatten_file_tree(
                                        &path_refs,
                                        "wip-i",
                                        &self.collapsed_tree_folders,
                                        self.reverse_file_order,
                                    )))
                                } else {
                                    None
                                };
                                let ignored_indices = std::rc::Rc::new(ignored_indices);
                                let total_rows = tree_rows
                                    .as_ref()
                                    .map_or(ignored_indices.len(), |r| r.len());
                                sec.child(
                                    gpui::uniform_list(
                                        "ignored-files-list",
                                        total_rows,
                                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                                            let row_h = app.session.preferences.ui_metrics.file_row_h;
                                            let render_ignored_row = |index: usize,
                                                                      full_path: &str,
                                                                      display_name: String,
                                                                      depth: usize,
                                                                      cx: &Context<Self>| {
                                                let is_dir = full_path.ends_with('/');
                                                let target = full_path.to_string();
                                                let ctx_target = target.clone();
                                                row()
                                                    .h(px(row_h))
                                                    .w_full()
                                                    .flex_shrink_0()
                                                    .children(Self::tree_indent_guides(depth))
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Right,
                                                        cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                            app.commit_menu = None;
                                                            app.file_menu = Some(FileContextMenu {
                                                                path: ctx_target.clone(),
                                                                staged: false,
                                                                untracked: true,
                                                                commit_sha: None,
                                                                x: f32::from(event.position.x),
                                                                y: f32::from(event.position.y),
                                                            });
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        simple(
                                                            ("ignored-file", index),
                                                            "",
                                                            cx,
                                                            move |app| {
                                                                app.select_file(
                                                                    target.clone(),
                                                                    false,
                                                                );
                                                            },
                                                        )
                                                        .min_w_0()
                                                        .flex_1()
                                                        .gap_1p5()
                                                        .overflow_hidden()
                                                        .child(
                                                            if is_dir {
                                                                icons::icon(
                                                                    "icons/folder.svg",
                                                                    12.,
                                                                    MUTED,
                                                                )
                                                                .into_any_element()
                                                            } else {
                                                                label("∅", MUTED)
                                                                    .w(px(12.))
                                                                    .flex_none()
                                                                    .into_any_element()
                                                            },
                                                        )
                                                        .child(
                                                            if let Some((dir_part, base)) =
                                                                display_name
                                                                    .trim_end_matches('/')
                                                                    .rsplit_once('/')
                                                            {
                                                                let suffix =
                                                                    if is_dir { "/" } else { "" };
                                                                row()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .child(label(
                                                                        format!("{dir_part}/"),
                                                                        MUTED,
                                                                    ))
                                                                    .child(label(
                                                                        format!("{base}{suffix}"),
                                                                        0xb0b8c5,
                                                                    ))
                                                            } else {
                                                                row()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .child(label(
                                                                        display_name,
                                                                        0xb0b8c5,
                                                                    ))
                                                            },
                                                        ),
                                                    )
                                                    .into_any_element()
                                            };

                                            let mut out = Vec::with_capacity(range.len());
                                            if let Some(trows) = &tree_rows {
                                                for row_idx in range {
                                                    let Some(trow) = trows.get(row_idx) else {
                                                        continue;
                                                    };
                                                    match trow {
                                                        FileTreeRow::Folder {
                                                            key,
                                                            full_path,
                                                            label: folder_label,
                                                            depth,
                                                            file_count,
                                                            collapsed,
                                                        } => {
                                                            out.push(
                                                                app.tree_folder_row(
                                                                    "wip-i-tree-dir",
                                                                    row_idx,
                                                                    key.clone(),
                                                                    full_path.clone(),
                                                                    folder_label.clone(),
                                                                    *depth,
                                                                    *file_count,
                                                                    *collapsed,
                                                                    None,
                                                                    row_h,
                                                                    cx,
                                                                )
                                                                .into_any_element(),
                                                            );
                                                        }
                                                        FileTreeRow::File {
                                                            name,
                                                            depth,
                                                            orig_index,
                                                            ..
                                                        } => {
                                                            if let Some(&repo_idx) = ignored_indices.get(*orig_index) {
                                                                if let Some(orig) = app.repo.ignored_files.get(repo_idx) {
                                                                    let display = if orig.ends_with('/') {
                                                                        format!("{name}/")
                                                                    } else {
                                                                        name.clone()
                                                                    };
                                                                    out.push(render_ignored_row(
                                                                        *orig_index,
                                                                        orig,
                                                                        display,
                                                                        *depth,
                                                                        cx,
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                for index in range {
                                                    if let Some(&repo_idx) = ignored_indices.get(index) {
                                                        if let Some(p) = app.repo.ignored_files.get(repo_idx) {
                                                            out.push(render_ignored_row(
                                                                index,
                                                                p,
                                                                p.clone(),
                                                                0,
                                                                cx,
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                            out
                                        }),
                                    )
                                    .flex_1()
                                    .w_full()
                                    .min_h_0(),
                                )
                            }),
                        )
                    }),
            )
            // Git itself commits the result of a merge or rebase, so the
            // commit form would only compete with the button that finishes it.
            .when(self.repo.pending_operation.is_none(), |panel| panel.child({
                let commit_box_h = self
                    .session
                    .preferences
                    .commit_box_height
                    .clamp(88.0, 360.0);
                column()
                    .px_3()
                    .pb_3()
                    .gap_2()
                    // In a short window the message box gives way to the files.
                    .flex_shrink()
                    .min_h_0()
                    .child(
                        div()
                            .id("resize-commit-box")
                            .flex_shrink_0()
                            .h(px(7.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_ns_resize()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                    app.commit_resize_wf_initial = app.working_files_height.get();
                                    app.resizing = Some((
                                        ResizeTarget::CommitBox,
                                        f32::from(ev.position.y),
                                        commit_box_h,
                                    ));
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(px(48.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(rgb(0x454c59))
                                    .hover(|s| s.bg(rgb(0x6b768a))),
                            ),
                    )
                    .when(!self.real(), |form| {
                        form.child(simple(
                            "open-sample",
                            "Open a repository",
                            cx,
                            Self::pick_open,
                        ))
                    })
                    .child(
                        row()
                            .h(px(31.))
                            .children(
                                [
                                    ("tab-commit-box", "Commit", "icons/commit.svg", false),
                                    ("tab-stash-box", "Stash", "icons/stash.svg", true),
                                ]
                                .into_iter()
                                .map(|(id, title, icon, stash)| {
                                    let active = self.stash_tab_active == stash;
                                    let color = if active { TEXT } else { MUTED };
                                    row()
                                        .id(id)
                                        .h_full()
                                        .px_2()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .border_color(rgb(BORDER))
                                        .when(active, |tab| {
                                            tab.border_t_1().border_l_1().border_r_1()
                                        })
                                        .when(!active, |tab| {
                                            tab.border_b_1().hover(|tab| tab.bg(rgb(HEADER)))
                                        })
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.stash_tab_active = stash;
                                            cx.notify();
                                        }))
                                        .child(icons::icon(icon, 14., color))
                                        .child(label(title, color))
                                }),
                            )
                            .child(spacer().h_full().border_b_1().border_color(rgb(BORDER))),
                    )
                    .when(self.stash_tab_active, |form| {
                        let has_changes = self.real() && self.repo.change_count() > 0;
                        form.child(
                            checkbox(
                                "stash-untracked-opt",
                                self.stash_include_untracked,
                                "Include untracked files",
                                cx,
                                |app| {
                                    app.stash_include_untracked = !app.stash_include_untracked;
                                },
                            )
                            .px_0(),
                        )
                        .child({
                            let stash_focused = self.editing == Some(Field::StashMessage);
                            let stash_box_h = (commit_box_h - 40.0).max(72.0);
                            column()
                                .h(px(stash_box_h))
                                .min_h(px(72.))
                                .flex_shrink()
                                .bg(rgb(BACKGROUND))
                                .border_1()
                                .border_color(rgb(if stash_focused { 0x5b82c4 } else { BORDER }))
                                .rounded_md()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .flex_1()
                                        .min_h_0()
                                        .px_2p5()
                                        .py_2()
                                        .gap_2()
                                        .child(
                                            self.borderless_input(
                                                Field::StashMessage,
                                                "Stash message (optional)",
                                                &self.stash_message,
                                                true,
                                                cx,
                                            )
                                            .flex_1()
                                            .h_full(),
                                        )
                                        .child(outlined(
                                            button(
                                                "generate-stash-ai",
                                                if self.ai_busy { "…" } else { "✦" },
                                                cx,
                                                |app, _, cx| app.generate_stash_message_ai(cx),
                                            )
                                            .px_1p5()
                                            .min_h(px(22.))
                                            .text_size(crate::tpx(12.))
                                            .text_color(rgb(0xc4b5fd)),
                                            false,
                                        )),
                                )
                        })
                        .child(primary(
                            simple(
                                "inline-stash-submit",
                                if self.repo.has_conflicts() {
                                    "Resolve conflicts before stashing"
                                } else if has_changes {
                                    "Stash Changes"
                                } else {
                                    "No changes to stash"
                                },
                                cx,
                                |app| {
                                    if !app.real() || app.task.is_some() || app.repo.change_count() == 0 {
                                        return;
                                    }
                                    if app.repo.has_conflicts() {
                                        app.notice = "Resolve conflicted files before stashing changes.".into();
                                        app.error = true;
                                        return;
                                    }
                                    let msg = app.stash_message.trim().to_string();
                                    let mut args: Vec<&str> = vec!["stash", "push"];
                                    if app.stash_include_untracked {
                                        args.push("-u");
                                    }
                                    if !msg.is_empty() {
                                        args.push("-m");
                                        args.push(&msg);
                                    }
                                    app.action("Stash", &args);
                                    app.stash_message.clear();
                                    app.stash_tab_active = false;
                                },
                            )
                            .w_full()
                            .justify_center()
                            .h(px(39.)),
                            has_changes && !self.repo.has_conflicts(),
                        ))
                    })
                    .when(!self.stash_tab_active, |form| {
                        form.child(
                            checkbox(
                                "amend",
                                self.draft_before_amend.is_some(),
                                "Amend previous commit",
                                cx,
                                Self::toggle_amend,
                            )
                            .px_0(),
                        )
                    .child({
                        let remaining = 72isize - self.summary.chars().count() as isize;
                        let count_color = if remaining < 0 {
                            0xfa9f99
                        } else if remaining < 10 {
                            0xf0c674
                        } else {
                            MUTED
                        };
                        let commit_focused = matches!(
                            self.editing,
                            Some(Field::Summary | Field::Description)
                        );
                        column()
                            .h(px(commit_box_h))
                            .min_h(px(72.))
                            .flex_shrink()
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(if commit_focused { 0x5b82c4 } else { BORDER }))
                            .rounded_md()
                            .overflow_hidden()
                            .child(
                                row()
                                    .h(px(34.))
                                    .flex_shrink_0()
                                    .px_2p5()
                                    .gap_2()
                                    .border_b_1()
                                    .border_color(rgb(0x2a303c))
                                    .child(
                                        self.borderless_input(
                                            Field::Summary,
                                            "Commit summary",
                                            &self.summary,
                                            false,
                                            cx,
                                        )
                                        .flex_1()
                                        .h_full(),
                                    )
                                    .child(
                                        label(remaining.to_string(), count_color)
                                            .text_size(crate::tpx(11.5))
                                            .font_family(crate::code_font()),
                                    )
                                    .child(outlined(
                                        button(
                                            "generate-commit-ai",
                                            if self.ai_busy { "…" } else { "✦" },
                                            cx,
                                            |app, _, cx| app.generate_commit_message_ai(cx),
                                        )
                                        .px_1p5()
                                        .min_h(px(22.))
                                        .text_size(crate::tpx(12.))
                                        .text_color(rgb(0xc4b5fd)),
                                        false,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .px_2p5()
                                    .py_2()
                                    .child(
                                        self.borderless_input(
                                            Field::Description,
                                            "Description",
                                            &self.description,
                                            true,
                                            cx,
                                        )
                                        .size_full(),
                                    ),
                            )
                    })
                    .child(
                        column()
                            .gap_1()
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        simple(
                                            "toggle-commit-opts",
                                            "",
                                            cx,
                                            |app| app.commit_options_open = !app.commit_options_open,
                                        )
                                        .px_0()
                                        .gap_1()
                                        .text_size(crate::tpx(12.))
                                        .text_color(rgb(MUTED))
                                        .child(icons::icon(
                                            if self.commit_options_open {
                                                "icons/chevron-down.svg"
                                            } else {
                                                "icons/chevron-right.svg"
                                            },
                                            12.,
                                            MUTED,
                                        ))
                                        .child(label("Commit options", MUTED)),
                                    )
                                    .child(spacer())
                                    .when(self.real() && !self.repo.files.is_empty(), |r| {
                                        let has_staged =
                                            self.repo.files.iter().any(git::File::is_staged);
                                        r.child(outlined(
                                            button(
                                                "compose-commits-ai",
                                                if self.ai_busy {
                                                    "✦ Composing…"
                                                } else {
                                                    "✦ Compose commits with AI"
                                                },
                                                cx,
                                                |app, _, cx| app.compose_commits_ai(cx),
                                            )
                                            .h(px(24.))
                                            .px_2()
                                            .text_size(crate::tpx(11.5))
                                            .text_color(rgb(if has_staged {
                                                0xc4b5fd
                                            } else {
                                                MUTED
                                            })),
                                            false,
                                        ))
                                    }),
                            )
                            .when(self.commit_options_open, |opts| {
                                opts.child(
                                    checkbox(
                                        "opt-no-verify",
                                        self.commit_no_verify,
                                        "Bypass Git hooks (--no-verify)",
                                        cx,
                                        |app| app.commit_no_verify = !app.commit_no_verify,
                                    )
                                    .text_size(crate::tpx(12.)),
                                )
                                .child(
                                    checkbox(
                                        "opt-signoff",
                                        self.commit_signoff,
                                        "Add Signed-off-by (--signoff)",
                                        cx,
                                        |app| app.commit_signoff = !app.commit_signoff,
                                    )
                                    .text_size(crate::tpx(12.)),
                                )
                                .child(
                                    checkbox(
                                        "opt-no-gpg",
                                        self.commit_no_gpg_sign,
                                        "Skip GPG signing (--no-gpg-sign)",
                                        cx,
                                        |app| app.commit_no_gpg_sign = !app.commit_no_gpg_sign,
                                    )
                                    .text_size(crate::tpx(12.)),
                                )
                                .when(self.real(), |opts| {
                                    opts.child(
                                        outlined(
                                            simple(
                                                "load-commit-template",
                                                "Load commit.template",
                                                cx,
                                                Self::load_commit_template,
                                            )
                                            .text_size(crate::tpx(11.)),
                                            false,
                                        ),
                                    )
                                })
                            }),
                    )
                    .when_some(self.active_missing_hooks_warning().cloned(), |col, warn| {
                        let cmd_copy = warn.install_hint.clone();
                        col.child(
                            column()
                                .w_full()
                                .p_2()
                                .gap_1()
                                .rounded_md()
                                .bg(rgb(0x2e2516))
                                .border_1()
                                .border_color(rgb(0x7c5c20))
                                .child(
                                    row()
                                        .w_full()
                                        .gap_1p5()
                                        .items_center()
                                        .child(
                                            label(
                                                format!("⚠ Git hooks not installed ({})", warn.tool),
                                                0xf5b942,
                                            )
                                            .text_size(crate::tpx(11.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD),
                                        )
                                        .child(spacer())
                                        .child(
                                            simple("dismiss-hooks-warn", "Dismiss", cx, |app| {
                                                app.hooks_warning_dismissed
                                                    .insert(app.repo.root.clone());
                                            })
                                            .text_size(crate::tpx(10.5))
                                            .text_color(rgb(MUTED)),
                                        ),
                                )
                                .child(
                                    label(warn.detail, 0xe8d5a8)
                                        .text_size(crate::tpx(11.)),
                                )
                                .child(
                                    row()
                                        .w_full()
                                        .gap_1p5()
                                        .items_center()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .px_1p5()
                                                .py(px(2.))
                                                .rounded_sm()
                                                .bg(rgb(0x1f1910))
                                                .border_1()
                                                .border_color(rgb(0x523e18))
                                                .font_family(crate::code_font())
                                                .text_size(crate::tpx(10.5))
                                                .text_color(rgb(0xf5d487))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(warn.install_hint),
                                        )
                                        .child(outlined(
                                            button(
                                                "copy-hooks-cmd",
                                                "Copy",
                                                cx,
                                                move |app, _, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        cmd_copy.clone(),
                                                    ));
                                                    app.show_toast(
                                                        ToastVariant::Success,
                                                        "Copied Command",
                                                        cmd_copy.clone(),
                                                        2200,
                                                    );
                                                },
                                            )
                                            .text_size(crate::tpx(10.5)),
                                            false,
                                        )),
                                ),
                        )
                    })
                    .child({
                        let has_unstaged = self.real()
                            && staged_count == 0
                            && self.draft_before_amend.is_none()
                            && self.repo.pending_operation.is_none()
                            && !self.repo.has_conflicts()
                            && self.repo.files.iter().any(git::File::is_unstaged);
                        let submit_label = if self.draft_before_amend.is_some() {
                            "Amend previous commit".to_owned()
                        } else if staged_count > 0 {
                            format!(
                                "Commit {staged_count} staged file{}",
                                if staged_count == 1 { "" } else { "s" }
                            )
                        } else if self.repo.change_count() == 0 {
                            "No changes to commit".into()
                        } else {
                            "Stage changes to commit".into()
                        };
                        let submit_fg = if can_commit {
                            0xe6f8ea
                        } else if has_unstaged {
                            TEXT
                        } else {
                            MUTED
                        };
                        let submit_bg = if can_commit {
                            0x245238
                        } else if has_unstaged {
                            0x26342e
                        } else {
                            BACKGROUND
                        };
                        let submit_border = if can_commit {
                            GREEN
                        } else if has_unstaged {
                            0x3d664f
                        } else {
                            BORDER
                        };
                        row()
                            .gap_2()
                            .child(
                                simple("commit-submit", "", cx, |app| {
                                    if app.can_commit() {
                                        app.commit();
                                    } else if app.real()
                                        && app.draft_before_amend.is_none()
                                        && app.repo.pending_operation.is_none()
                                        && !app.repo.has_conflicts()
                                        && app.repo.files.iter().any(git::File::is_unstaged)
                                    {
                                        let has_staged = app.repo.files.iter().any(git::File::is_staged);
                                        if !has_staged {
                                            app.stage_all_changes_with_empty_dirs();
                                        }
                                    }
                                })
                                .flex_1()
                                .justify_center()
                                .gap_2()
                                .h(px(39.))
                                .rounded_sm()
                                .bg(rgb(submit_bg))
                                .border_1()
                                .border_color(rgb(submit_border))
                                .child(icons::icon("icons/commit.svg", 14., submit_fg))
                                .child(label(submit_label, submit_fg)),
                            )
                            .when(can_commit && self.draft_before_amend.is_none(), |r| {
                                r.child(outlined(
                                    simple("commit-and-push", "", cx, Self::commit_and_push)
                                        .h(px(39.))
                                        .px_3()
                                        .gap_1()
                                        .child(icons::icon("icons/push.svg", 13., TEAL))
                                        .child(label("Push", TEAL)),
                                    false,
                                ))
                            })
                    })
                    })
            }))
    }

    pub(crate) fn can_commit(&self) -> bool {
        self.real()
            && self.task.is_none()
            && self.repo.pending_operation.is_none()
            && !self.repo.has_conflicts()
            && !self.summary.trim().is_empty()
            && (self.draft_before_amend.is_some() || self.repo.files.iter().any(git::File::is_staged))
    }

    pub(crate) fn save_commit_archive(&mut self, cx: &mut Context<Self>) {
        let Some(revision) = self
            .selected
            .filter(|_| self.real())
            .and_then(|index| self.repo.commits.get(index))
            .map(|c| c.id.clone())
        else {
            return;
        };
        let root = self.repo.root.clone();
        let name = format!(
            "{}-{}.zip",
            git::name(&root),
            &revision[..revision.len().min(7)]
        );
        let picker = cx.prompt_for_new_path(std::path::Path::new(&root), Some(&name));
        self.dialog = None;
        cx.spawn(async move |app, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            let dest = path.to_string_lossy().into_owned();
                            git::export_commit_archive(&root, &revision, &dest)?;
                            Ok(format!("Archive saved to {}", path.display()))
                        })
                        .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => return,
            };
            let _ = app.update(cx, |app, cx| {
                app.error = result.is_err();
                app.notice = result.unwrap_or_else(|error| error);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn save_commit_patch(&mut self, cx: &mut Context<Self>) {
        let Some(revision) = self
            .selected
            .filter(|_| self.real())
            .and_then(|index| self.repo.commits.get(index))
            .map(|c| c.id.clone())
        else {
            return;
        };
        let root = self.repo.root.clone();
        let name = format!("{}.patch", &revision[..revision.len().min(7)]);
        let picker = cx.prompt_for_new_path(std::path::Path::new(&root), Some(&name));
        self.dialog = None;
        cx.spawn(async move |app, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            let patch = git::commit_patch(&root, &revision)?;
                            if patch.is_empty() {
                                return Err("This commit has no changes to export".into());
                            }
                            git::export_patch(&path, &patch)?;
                            Ok(format!("Patch saved to {}", path.display()))
                        })
                        .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => return,
            };
            let _ = app.update(cx, |app, cx| {
                app.error = result.is_err();
                app.notice = result.unwrap_or_else(|error| error);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn save_wip_patch(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        let root = self.repo.root.clone();
        let picker = cx.prompt_for_new_path(std::path::Path::new(&root), Some("wip.patch"));
        self.dialog = None;
        cx.spawn(async move |app, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            let patch = git::wip_patch(&root)?;
                            if patch.is_empty() {
                                return Err("There are no tracked changes to export as a patch.".into());
                            }
                            git::export_patch(&path, &patch)?;
                            Ok(format!("Patch saved to {}", path.display()))
                        })
                        .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => return,
            };
            let _ = app.update(cx, |app, cx| {
                app.error = result.is_err();
                app.notice = result.unwrap_or_else(|error| error);
                cx.notify();
            });
        })
        .detach();
    }

}
