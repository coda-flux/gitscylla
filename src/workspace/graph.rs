use super::*;

impl App {
    pub(super) fn history(&self, cx: &Context<Self>) -> Div {
        let wip = self.selected.is_none() && self.selected_stash.is_none();
        let graph_cache = self
            .graph_cache
            .as_ref()
            .map(|(_, _, c)| c.clone())
            .unwrap_or_else(|| {
                let pinned_sha = self.pinned_branch.as_ref().map(|(_, sha)| sha.as_str());
                std::rc::Rc::new(GraphCache::new(&self.repo.commits, pinned_sha))
            });
        let m = self.session.preferences.ui_metrics.clone();
        let max_lanes = graph_cache.max_lanes;
        let lane_step: f32 = m.graph_lane_step;
        let auto_graph_w: f32 = (56. + max_lanes.max(2) as f32 * lane_step).max(88.);
        let graph_w: f32 = if self.session.preferences.graph_col_width > 0.0 {
            self.session.preferences.graph_col_width.clamp(72., 320.)
        } else {
            auto_graph_w
        };
        let ref_w: f32 = self.session.preferences.ref_col_width.clamp(80., 360.);
        let author_w: f32 = self.session.preferences.author_col_width.clamp(70., 280.);
        let date_w: f32 = self.session.preferences.date_col_width.clamp(70., 260.);
        let sha_w: f32 = self.session.preferences.sha_col_width.clamp(56., 160.);
        let pipeline_w: f32 = self.session.preferences.pipeline_col_width.clamp(64., 240.);
        let row_h: f32 = crate::grow(m.graph_row_h);
        let node_sz: f32 = m.graph_node_size;
        let subject_font: f32 = m.commit_subject_font;
        let meta_font: f32 = m.commit_meta_font;
        let mid_y: f32 = row_h / 2.;
        let lane_x = move |lane: usize| 28. + lane.min(7) as f32 * lane_step;

        let show_ref = self.session.preferences.show_col_ref;
        let show_author = self.session.preferences.show_col_author;
        let show_date = self.session.preferences.show_col_date;
        let show_sha = self.session.preferences.show_col_sha;
        let has_gitlab_repo = self.has_associated_gitlab_repo();
        let show_pipeline = self.session.preferences.show_col_pipeline && has_gitlab_repo;
        let visible_cols: Vec<crate::GraphColumn> =
            crate::normalized_graph_columns(&self.session.preferences.graph_col_order)
                .into_iter()
                .filter(|c| match c {
                    crate::GraphColumn::Ref => show_ref,
                    crate::GraphColumn::Graph | crate::GraphColumn::Message => true,
                    crate::GraphColumn::Pipeline => show_pipeline,
                    crate::GraphColumn::Author => show_author,
                    crate::GraphColumn::Date => show_date,
                    crate::GraphColumn::Sha => show_sha,
                })
                .collect();
        let msg_pos = visible_cols
            .iter()
            .position(|&c| c == crate::GraphColumn::Message)
            .unwrap_or(0);
        let settings_width = 29.;
        let trailing_column_inset = if msg_pos + 1 < visible_cols.len() {
            settings_width
        } else {
            0.
        };
        let col_width = move |col: crate::GraphColumn| -> f32 {
            match col {
                crate::GraphColumn::Ref => ref_w,
                crate::GraphColumn::Graph => graph_w,
                crate::GraphColumn::Pipeline => pipeline_w,
                crate::GraphColumn::Author => author_w,
                crate::GraphColumn::Date => date_w,
                crate::GraphColumn::Sha => sha_w,
                crate::GraphColumn::Message => 0.0,
            }
        };
        let mut title = row()
            .h(px(m.graph_header_h))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(0x2d323c))
            .text_size(crate::tpx(11.))
            .text_color(rgb(MUTED));
        let drag_src_pos = self
            .dragging_graph_col
            .and_then(|src| visible_cols.iter().position(|&c| c == src));
        for (pos, &col) in visible_cols.iter().enumerate() {
            let is_dragging = self.dragging_graph_col == Some(col);
            let is_drop_target = self.dragging_graph_col.is_some()
                && !is_dragging
                && self.hover_graph_col == Some(col);
            let drop_on_left = is_drop_target && drag_src_pos.is_some_and(|sp| pos < sp);
            let drop_on_right = is_drop_target && drag_src_pos.is_some_and(|sp| pos > sp);
            let w = col_width(col);
            if col != crate::GraphColumn::Message && pos > msg_pos {
                title = title.child(self.v_resize_handle(
                    col.resize_id(),
                    ResizeTarget::GraphCol(col, true),
                    w,
                    cx,
                ));
            }
            let mut hdr = div()
                .id(col.header_id())
                .h_full()
                .flex()
                .items_center()
                .pl_2()
                .pr_1()
                .cursor_pointer()
                .overflow_hidden()
                .whitespace_nowrap()
                .hover(|s| s.bg(rgb(0x282e3a)))
                .when(is_dragging, |s| {
                    s.bg(rgb(0x243b44)).text_color(rgb(TEAL))
                })
                .when(drop_on_left, |s| {
                    s.border_l_2().border_color(rgb(TEAL)).bg(rgb(0x24323c))
                })
                .when(drop_on_right, |s| {
                    s.border_r_2().border_color(rgb(TEAL)).bg(rgb(0x24323c))
                })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        app.dragging_graph_col = Some(col);
                        app.hover_graph_col = Some(col);
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(move |app, ev: &gpui::MouseMoveEvent, _, cx| {
                    if ev.pressed_button != Some(gpui::MouseButton::Left) {
                        return;
                    }
                    if app.dragging_graph_col.is_some() && app.hover_graph_col != Some(col) {
                        app.hover_graph_col = Some(col);
                        cx.notify();
                    }
                }))
                .child(if col == GraphColumn::Pipeline && self.repo_host() == Some(GitHost::GitHub) { "ACTIONS" } else { col.header_label() });
            if col == crate::GraphColumn::Message {
                hdr = hdr.flex_1().min_w_0();
            } else {
                hdr = hdr.w(px(w)).flex_shrink_0();
            }
            title = title.child(hdr);
            if col != crate::GraphColumn::Message && pos < msg_pos {
                title = title.child(self.v_resize_handle(
                    col.resize_id(),
                    ResizeTarget::GraphCol(col, false),
                    w,
                    cx,
                ));
            }
        }
        let title = title.child(
            simple("graph-cols-toggle", "", cx, |app| {
                app.graph_columns_open = !app.graph_columns_open;
            })
            .min_h(crate::room(20.))
            .w(px(settings_width))
            .flex_shrink_0()
            .justify_center()
            .child(icons::icon(
                "icons/settings.svg",
                13.,
                if self.graph_columns_open { TEAL } else { MUTED },
            )),
        );
        let visible_cols = std::rc::Rc::new(visible_cols);
        let solo_ids = self.solo_branch.as_ref().map(|(_, ids)| ids);
        let is_hidden_commit = |id: &str| {
            self.hidden_branches
                .values()
                .any(|ids| ids.contains(id))
        };
        let query = self.commit_search.trim().to_lowercase();
        let mut visible_items: Vec<GraphListItem> = Vec::with_capacity(self.repo.commits.len() + 8);
        if query.is_empty() {
            visible_items.push(GraphListItem::Wip);
            if !self.hide_stashes_in_graph {
                for s_idx in 0..self.repo.stashes.len().min(5) {
                    visible_items.push(GraphListItem::Stash(s_idx));
                }
            }
        }
        let mut match_count = 0usize;
        for (index, c) in self.repo.commits.iter().enumerate() {
            if solo_ids.is_none_or(|ids| ids.contains(&c.id))
                && !is_hidden_commit(&c.id)
                && (query.is_empty()
                    || c.subject.to_lowercase().contains(&query)
                    || c.author.to_lowercase().contains(&query)
                    || c.refs.to_lowercase().contains(&query)
                    || c.id.to_lowercase().starts_with(&query))
            {
                match_count += 1;
                visible_items.push(GraphListItem::Commit(index));
            }
        }
        if self.repo.has_more_commits {
            visible_items.push(GraphListItem::LoadMore);
        } else if self.real() && !self.repo.has_head && self.repo.commits.is_empty() {
            visible_items.push(GraphListItem::EmptyRepo);
        }
        let visible_items = std::rc::Rc::new(visible_items);
        let total_items = visible_items.len();
        let history = gpui::uniform_list(
            "history",
            total_items,
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let mut out = Vec::with_capacity(range.len());
                let work_lane = graph_cache.work_lane;
                let x0 = lane_x(work_lane.unwrap_or(0));
                let work_color = lane_color(work_lane.unwrap_or(0));
                for slot_idx in range {
                    let Some(&item) = visible_items.get(slot_idx) else {
                        continue;
                    };
                    match item {
                        GraphListItem::Wip => {
                            let wip_graph = row()
                                .relative()
                                .w(px(graph_w + 3.))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .when(work_lane.is_some(), |r| {
                                    r.child(
                                        div()
                                            .absolute()
                                            .left(px(x0 - 1.))
                                            .top(px(mid_y))
                                            .bottom_0()
                                            .w(px(2.))
                                            .bg(rgb(work_color)),
                                    )
                                })
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(x0 - 9.))
                                        .top(px(mid_y - 9.))
                                        .size(px(18.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(rgb(TEAL))
                                        .bg(rgb(BACKGROUND))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .size(px(10.))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(rgb(0x3a6f70)),
                                        ),
                                );
                            let wip_msg = div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .pl_3()
                                .border_l_1()
                                .border_color(rgb(0x282d36))
                                .child(
                                    label("// WIP", MUTED)
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_sm()
                                        .bg(rgb(0x202630))
                                        .border_1()
                                        .border_color(rgb(0x323a48))
                                        .font_family(crate::code_font())
                                        .text_size(crate::tpx(11.)),
                                )
                                .when(app.repo.change_count() > 0, |r| {
                                    let mut added = 0usize;
                                    let mut modified = 0usize;
                                    let mut deleted = 0usize;
                                    let mut renamed = 0usize;
                                    let mut conflicted = app.repo.non_utf8_conflicts;
                                    for f in &app.repo.files {
                                        if f.is_conflicted() {
                                            conflicted += 1;
                                            continue;
                                        }
                                        let code = if f.work != ' ' { f.work } else { f.index };
                                        match code {
                                            '?' | 'A' => added += 1,
                                            'D' => deleted += 1,
                                            'R' | 'C' => renamed += 1,
                                            _ => modified += 1,
                                        }
                                    }
                                    r.when(conflicted > 0, |r| {
                                        r.child(
                                            label(format!("! {conflicted}"), 0xf59e0b)
                                                .text_size(crate::tpx(12.)),
                                        )
                                    })
                                    .when(added > 0, |r| {
                                        r.child(
                                            label(format!("+ {added}"), GREEN)
                                                .text_size(crate::tpx(12.)),
                                        )
                                    })
                                    .when(modified > 0, |r| {
                                        r.child(
                                            label(format!("✎ {modified}"), 0xe0b25c)
                                                .text_size(crate::tpx(12.)),
                                        )
                                    })
                                    .when(deleted > 0, |r| {
                                        r.child(
                                            label(format!("− {deleted}"), 0xe87b7b)
                                                .text_size(crate::tpx(12.)),
                                        )
                                    })
                                    .when(renamed > 0, |r| {
                                        r.child(
                                            label(format!("→ {renamed}"), TEAL)
                                                .text_size(crate::tpx(12.)),
                                        )
                                    })
                                    .when(app.repo.non_utf8_changes > 0, |r| {
                                        r.child(
                                            label(
                                                format!("⚠ {} hidden", app.repo.non_utf8_changes),
                                                0xf2c97d,
                                            )
                                            .text_size(crate::tpx(12.)),
                                        )
                                    })
                                });
                            let mut wip_graph_opt = Some(wip_graph);
                            let mut wip_msg_opt = Some(wip_msg);
                            let mut wip_row = row()
                                .id("wip")
                                .h(px(row_h))
                                .w_full()
                                .pr(px(trailing_column_inset))
                                .flex_shrink_0()
                                .cursor_pointer()
                                .bg(rgb(if wip { SELECTED } else { BACKGROUND }))
                                .hover(|s| s.bg(rgb(if wip { SELECTED } else { 0x242a35 })))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.editing = None;
                                    app.working_tree();
                                    cx.notify();
                                }))
                                .on_mouse_down(
                                    gpui::MouseButton::Right,
                                    cx.listener(|app, ev: &gpui::MouseDownEvent, _, cx| {
                                        app.editing = None;
                                        app.working_tree();
                                        app.commit_menu = None;
                                        app.file_menu = None;
                                        app.tab_menu = None;
                                        app.ref_menu = Some(RefContextMenu {
                                            kind: "WIP actions",
                                            value: "Working Directory".into(),
                                            x: f32::from(ev.position.x),
                                            y: f32::from(ev.position.y),
                                        });
                                        cx.notify();
                                    }),
                                );
                            for &col in visible_cols.iter() {
                                match col {
                                    crate::GraphColumn::Graph => {
                                        if let Some(el) = wip_graph_opt.take() {
                                            wip_row = wip_row.child(el);
                                        }
                                    }
                                    crate::GraphColumn::Message => {
                                        if let Some(el) = wip_msg_opt.take() {
                                            wip_row = wip_row.child(el);
                                        }
                                    }
                                    other => {
                                        wip_row = wip_row.child(
                                            div().w(px(col_width(other) + 3.)).flex_shrink_0(),
                                        );
                                    }
                                }
                            }
                            out.push(wip_row.into_any_element());
                        }
                        GraphListItem::EmptyRepo => {
                            out.push(
                                row()
                                    .id("graph-empty-repo")
                                    .h(px(row_h))
                                    .w_full()
                                    .flex_shrink_0()
                                    .px_4()
                                    .gap_3()
                                    .bg(rgb(0x1f2530))
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(icons::icon("icons/folder.svg", 13., TEAL))
                                    .child(
                                        label(
                                            "This repository has no commits yet — stage files or create an initial commit to start branching.",
                                            MUTED,
                                        )
                                        .text_size(crate::tpx(11.5))
                                        .truncate(),
                                    )
                                    .child(spacer())
                                    .child(outlined(
                                        simple(
                                            "create-initial-commit",
                                            "Create Initial Commit",
                                            cx,
                                            |app| {
                                                app.action(
                                                    "Commit",
                                                    &[
                                                        "commit",
                                                        "--allow-empty",
                                                        "-m",
                                                        "Initial commit",
                                                    ],
                                                );
                                            },
                                        )
                                        .h(crate::room(22.))
                                        .px_2p5()
                                        .text_size(crate::tpx(11.))
                                        .text_color(rgb(GREEN)),
                                        false,
                                    ))
                                    .into_any_element(),
                            );
                        }
                        GraphListItem::Stash(s_idx) => {
                            let Some(stash) = app.repo.stashes.get(s_idx) else {
                                continue;
                            };
                            let stash_ref =
                                stash.split(':').next().unwrap_or("stash@{0}").to_string();
                            let raw_msg = stash
                                .split_once(':')
                                .map(|(_, rest)| rest.trim())
                                .unwrap_or(stash);
                            let stash_msg = raw_msg
                                .strip_prefix("On ")
                                .and_then(|s| s.split_once(": "))
                                .map(|(_, msg)| msg)
                                .unwrap_or(raw_msg)
                                .to_string();
                            let stash_click = stash_ref.clone();
                            let stash_rclick = stash_ref.clone();
                            let is_selected_stash = app
                                .selected_stash
                                .as_ref()
                                .is_some_and(|(r, _)| r == &stash_ref);
                            let mut stash_graph_opt = Some(
                                row()
                                    .relative()
                                    .w(px(graph_w + 3.))
                                    .h_full()
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .when(work_lane.is_some(), |rail| rail.child(
                                        div()
                                            .absolute()
                                            .left(px(x0 - 1.))
                                            .top_0()
                                            .bottom_0()
                                            .w(px(2.))
                                            .bg(rgb(work_color)),
                                    ))
                                    .child(
                                        row()
                                            .absolute()
                                            .left(px(x0 - 8.))
                                            .top(px(mid_y - 8.))
                                            .size(px(16.))
                                            .justify_center()
                                            .rounded(px(4.))
                                            .border_1()
                                            .border_color(rgb(TEAL))
                                            .bg(rgb(0x1f2d34))
                                            .child(icons::icon("icons/stash.svg", 10., TEAL)),
                                    ),
                            );
                            let mut stash_msg_opt = Some(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .pl_3()
                                    .border_l_1()
                                    .border_color(rgb(0x282d36))
                                    .child(
                                        label(stash_msg, TEXT)
                                            .text_size(px(12. * app.zoom_scale()))
                                            .truncate(),
                                    ),
                            );
                            let mut stash_row = row()
                                .id(("graph-stash", s_idx))
                                .h(px(row_h))
                                .w_full()
                                .pr(px(trailing_column_inset))
                                .flex_shrink_0()
                                .cursor_pointer()
                                .when(is_selected_stash, |s| s.bg(rgb(SELECTED)))
                                .hover(|s| s.bg(rgb(0x283140)))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.select_stash(&stash_click);
                                    cx.notify();
                                }))
                                .on_mouse_down(
                                    gpui::MouseButton::Right,
                                    cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                        app.commit_menu = None;
                                        app.file_menu = None;
                                        app.ref_menu = Some(RefContextMenu {
                                            kind: "Stash actions",
                                            value: stash_rclick.clone(),
                                            x: f32::from(event.position.x),
                                            y: f32::from(event.position.y) + 6.,
                                        });
                                        cx.notify();
                                    }),
                                );
                            for &col in visible_cols.iter() {
                                match col {
                                    crate::GraphColumn::Graph => {
                                        if let Some(el) = stash_graph_opt.take() {
                                            stash_row = stash_row.child(el);
                                        }
                                    }
                                    crate::GraphColumn::Message => {
                                        if let Some(el) = stash_msg_opt.take() {
                                            stash_row = stash_row.child(el);
                                        }
                                    }
                                    other => {
                                        stash_row = stash_row.child(
                                            div().w(px(col_width(other) + 3.)).flex_shrink_0(),
                                        );
                                    }
                                }
                            }
                            out.push(stash_row.into_any_element());
                        }
                        GraphListItem::Commit(index) => {
                            let Some(commit) = app.repo.commits.get(index) else {
                                continue;
                            };
                            let Some(row_graph) = graph_cache.rows.get(index) else {
                                continue;
                            };
                            let lane = row_graph.lane;
                            let node_x = lane_x(lane);
                            let node_color = lane_color(lane);
                            let mut rail = div()
                                .relative()
                                .w(px(graph_w + 3.))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden();

                            let (mut ref_pills, is_head_commit) =
                                parse_ref_pills_with_remotes(&commit.refs, &app.repo.remotes);
                            if app.hide_tags_in_graph {
                                ref_pills.retain(|p| p.kind != RefPillKind::Tag);
                            }
                            // Without a branch, nothing else shows which commit is checked out.
                            let is_detached_here = !is_head_commit && is_current_commit(&commit.refs);
                            let shown_refs = usize::from(!is_detached_here);
                            let extra_refs = ref_pills.len().saturating_sub(shown_refs);
                            let has_refs = !ref_pills.is_empty() || is_detached_here;
                            let is_node_hovered =
                                matches!(app.hovered_commit, Some((i, _, _)) if i == index);
                            let is_selected_commit = app.selected == Some(index);
                            let inferred_branch =
                                if !has_refs && (is_node_hovered || is_selected_commit) {
                                    row_graph.branch_name.clone()
                                } else {
                                    None
                                };
                            let draw_ref_line = has_refs || inferred_branch.is_some();
                            let ref_line_dim = !has_refs;

                            // Precompute vector segments for smooth anti-aliased Bezier graph rendering.
                            let lane_count = row_graph
                                .before
                                .len()
                                .max(row_graph.after.len())
                                .max(lane + 1)
                                .min(8);
                            let mut straight_rails: Vec<(f32, bool, bool, u32)> = Vec::new();
                            for i in 0..lane_count {
                                let before_occ = row_graph.before.get(i).copied().unwrap_or(false);
                                let after_occ = row_graph.after.get(i).copied().unwrap_or(false);
                                let handled_by_incoming =
                                    i != lane && row_graph.incoming.contains(&i);
                                let starts_from_outgoing = i != lane
                                    && row_graph.edges.contains(&i)
                                    && (!before_occ || handled_by_incoming);
                                let has_top = !handled_by_incoming && before_occ;
                                let has_bot = !starts_from_outgoing && after_occ;
                                if has_top || has_bot {
                                    straight_rails.push((
                                        lane_x(i),
                                        has_top,
                                        has_bot,
                                        lane_color(i),
                                    ));
                                }
                            }
                            let incoming_curves: Vec<(f32, u32)> = row_graph
                                .incoming
                                .iter()
                                .copied()
                                .filter(|&from_lane| from_lane != lane)
                                .map(|from_lane| (lane_x(from_lane), lane_color(from_lane)))
                                .collect();
                            let outgoing_curves: Vec<(f32, u32)> = row_graph
                                .edges
                                .iter()
                                .copied()
                                .filter(|&target| target != lane)
                                .map(|target| (lane_x(target), lane_color(target)))
                                .collect();

                            rail = rail.child(
                                gpui::canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let ox = f32::from(bounds.origin.x);
                                        let oy = f32::from(bounds.origin.y);
                                        let h = f32::from(bounds.size.height);
                                        let top_y = oy;
                                        let mid = oy + h * 0.5;
                                        let bot_y = oy + h;
                                        let half_h = h * 0.5;
                                        let stroke_w = px(2.0);

                                        // 1. Continuous vertical rails (no seam at mid_y).
                                        for &(lx, has_top, has_bot, color) in &straight_rails {
                                            let y0 = if has_top { top_y } else { mid };
                                            let y1 = if has_bot { bot_y } else { mid };
                                            let mut pb = gpui::PathBuilder::stroke(stroke_w);
                                            pb.move_to(gpui::point(px(ox + lx), px(y0)));
                                            pb.line_to(gpui::point(px(ox + lx), px(y1)));
                                            if let Ok(path) = pb.build() {
                                                window.paint_path(path, rgb(color));
                                            }
                                        }

                                        // 2. Smooth equal-axis circular-arc incoming branch curves (top_y -> node).
                                        const KAPPA: f32 = 0.552_284_8;
                                        for &(x_from, color) in &incoming_curves {
                                            let dx = node_x - x_from;
                                            let adx = dx.abs();
                                            let sign = dx.signum();
                                            let r = adx.min(half_h);
                                            let k = r * KAPPA;
                                            let mut pb = gpui::PathBuilder::stroke(stroke_w);
                                            pb.move_to(gpui::point(px(ox + x_from), px(top_y)));
                                            if half_h > r + 0.01 {
                                                pb.line_to(gpui::point(
                                                    px(ox + x_from),
                                                    px(mid - r),
                                                ));
                                            }
                                            pb.cubic_bezier_to(
                                                gpui::point(px(ox + x_from + sign * r), px(mid)),
                                                gpui::point(px(ox + x_from), px(mid - r + k)),
                                                gpui::point(
                                                    px(ox + x_from + sign * (r - k)),
                                                    px(mid),
                                                ),
                                            );
                                            if adx > r + 0.01 {
                                                pb.line_to(gpui::point(px(ox + node_x), px(mid)));
                                            }
                                            if let Ok(path) = pb.build() {
                                                window.paint_path(path, rgb(color));
                                            }
                                        }

                                        // 3. Smooth equal-axis circular-arc outgoing branch/merge curves (node -> bot_y).
                                        for &(x_to, color) in &outgoing_curves {
                                            let dx = x_to - node_x;
                                            let adx = dx.abs();
                                            let sign = dx.signum();
                                            let r = adx.min(half_h);
                                            let k = r * KAPPA;
                                            let mut pb = gpui::PathBuilder::stroke(stroke_w);
                                            pb.move_to(gpui::point(px(ox + node_x), px(mid)));
                                            if adx > r + 0.01 {
                                                pb.line_to(gpui::point(
                                                    px(ox + x_to - sign * r),
                                                    px(mid),
                                                ));
                                            }
                                            pb.cubic_bezier_to(
                                                gpui::point(px(ox + x_to), px(mid + r)),
                                                gpui::point(
                                                    px(ox + x_to - sign * (r - k)),
                                                    px(mid),
                                                ),
                                                gpui::point(px(ox + x_to), px(mid + r - k)),
                                            );
                                            if half_h > r + 0.01 {
                                                pb.line_to(gpui::point(px(ox + x_to), px(bot_y)));
                                            }
                                            if let Ok(path) = pb.build() {
                                                window.paint_path(path, rgb(color));
                                            }
                                        }

                                        // 4. Horizontal ref connector from left edge to commit node.
                                        if draw_ref_line {
                                            let mut pb = gpui::PathBuilder::stroke(stroke_w);
                                            pb.move_to(gpui::point(px(ox), px(mid)));
                                            pb.line_to(gpui::point(px(ox + node_x), px(mid)));
                                            if let Ok(path) = pb.build() {
                                                let col = if ref_line_dim {
                                                    rgba((node_color << 8) | 0x73)
                                                } else {
                                                    rgb(node_color)
                                                };
                                                window.paint_path(path, col);
                                            }
                                        }
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            );

                        // Commit node: small solid dot for merge commits, dark ring for root, avatar ring for normal.
                        let is_merge = commit.parents.len() > 1;
                        let is_root = commit.parents.is_empty();
                        let node_inner = if is_merge {
                            div()
                                .size(px(9.))
                                .rounded_full()
                                .bg(rgb(node_color))
                        } else if is_root {
                            div()
                                .size(px(node_sz))
                                .rounded_full()
                                .border_2()
                                .border_color(rgb(node_color))
                                .bg(rgb(0x12151a))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px((node_sz * 0.28).max(4.))).rounded_full().bg(rgb(TEXT)))
                        } else {
                            let seed = avatar_seed(&commit.author, &commit.author_email);
                            div()
                                .size(px(node_sz))
                                .rounded_full()
                                .overflow_hidden()
                                .border_2()
                                .border_color(rgb(node_color))
                                .bg(rgb(0xf0f2f5))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(identicon_avatar(seed, (node_sz - 4.).max(8.), true))
                        };
                        let hit_sz = (node_sz + 2.).max(20.);
                        let node_el = div()
                            .id(("graph-node", index))
                            .absolute()
                            .left(px(node_x - hit_sz / 2.))
                            .top(px(mid_y - hit_sz / 2.))
                            .size(px(hit_sz))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                if *hovered {
                                    if !matches!(app.hovered_commit, Some((i, _, _)) if i == index) {
                                        app.hovered_commit = Some((index, 320., 160.));
                                        cx.notify();
                                    }
                                } else if matches!(app.hovered_commit, Some((i, _, _)) if i == index) {
                                    app.hovered_commit = None;
                                    cx.notify();
                                }
                            }))
                            .on_mouse_move(cx.listener(
                                move |app, ev: &gpui::MouseMoveEvent, _, cx| {
                                    let mx = f32::from(ev.position.x);
                                    let my = f32::from(ev.position.y);
                                    let changed = match app.hovered_commit {
                                        Some((i, ox, oy)) => {
                                            i != index || (ox - mx).abs() > 2. || (oy - my).abs() > 2.
                                        }
                                        None => true,
                                    };
                                    if changed {
                                        app.hovered_commit = Some((index, mx, my));
                                        cx.notify();
                                    }
                                },
                            ))
                            .child(node_inner);
                        rail = rail.child(node_el);

                        let body_preview = if app.session.preferences.show_commit_descriptions {
                            commit
                                .body
                                .lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty())
                                .unwrap_or("")
                                .to_string()
                        } else {
                            String::new()
                        };
                        let ref_cell_bounds = std::rc::Rc::new(std::cell::Cell::new((0.0_f32, 0.0_f32)));
                        let ref_bounds_measure = ref_cell_bounds.clone();
                        let ref_bounds_hover = ref_cell_bounds.clone();
                        let ref_bounds_move = ref_cell_bounds.clone();
                        let mut ref_cell_opt = Some(
                            row()
                                .id(("ref-cell", index))
                                .debug_selector(move || format!("ref-cell-{index}")) // Only used by tests.
                                .relative()
                                .w(px(ref_w + 3.))
                                .h_full()
                                .flex_shrink_0()
                                .pl_2()
                                .gap_1()
                                .overflow_hidden()
                                .when(extra_refs > 0, |cell| {
                                    cell.child(
                                        gpui::canvas(
                                            move |bounds, _, _| {
                                                ref_bounds_measure.set((
                                                    f32::from(bounds.origin.x) + 8.,
                                                    f32::from(bounds.origin.y + bounds.size.height),
                                                ));
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                        if *hovered {
                                            let (bx, by) = ref_bounds_hover.get();
                                            if bx > 0. || by > 0. {
                                                app.hovered_ref_commit = Some((index, bx, by));
                                                cx.notify();
                                            }
                                        } else if !app.hovered_ref_popover && app.ref_menu.is_none()
                                            && matches!(app.hovered_ref_commit, Some((i, _, _)) if i == index) {
                                                app.hovered_ref_commit = None;
                                                cx.notify();
                                            }
                                    }))
                                    .on_mouse_move(cx.listener(
                                        move |app, ev: &gpui::MouseMoveEvent, _, cx| {
                                            let (bx, by) = ref_bounds_move.get();
                                            let (x, y) = if bx > 0. || by > 0. {
                                                (bx, by)
                                            } else {
                                                (f32::from(ev.position.x), f32::from(ev.position.y) + 12.)
                                            };
                                            let changed = !matches!(
                                                app.hovered_ref_commit,
                                                Some((i, _, _)) if i == index
                                            );
                                            if changed {
                                                app.hovered_ref_commit = Some((index, x, y));
                                                cx.notify();
                                            }
                                        },
                                    ))
                                })
                                .when(is_detached_here, |cell| {
                                    cell.child(
                                        label("✓ HEAD", 0xf4ffff)
                                            .debug_selector(|| "detached-head".into()) // Only used by tests.
                                            .flex_none()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .bg(rgb(0x245f6c))
                                            .border_1()
                                            .border_color(rgb(TEAL))
                                            .text_size(crate::tpx(11.)),
                                    )
                                })
                                .when(has_refs, |cell| {
                                    cell.children(ref_pills.into_iter().take(shown_refs).enumerate().map(
                                        |(pill_idx, pill)| {
                                            let kind = pill.kind;
                                            let display_name = pill.display_name().to_string();
                                            let name = pill.name;
                                            let (bg, hover_bg, hover_border, fg, prefix) = match kind {
                                                RefPillKind::Head => (0x245f6c, 0x2e7585, TEAL, 0xf4ffff, "✓ "),
                                                RefPillKind::Tag => (0x5c4820, 0x765c29, 0xffe39e, 0xffe39e, ""),
                                                RefPillKind::Branch => (0x2b3b52, 0x394f6e, 0x7fb4ff, 0xd0e2ff, ""),
                                            };
                                            let track = if matches!(
                                                kind,
                                                RefPillKind::Head | RefPillKind::Branch
                                            ) {
                                                app.repo.ahead_behind.get(&name).map(|(a, b)| {
                                                    match (*a, *b) {
                                                        (a, 0) => format!(" ↑{a}"),
                                                        (0, b) => format!(" ↓{b}"),
                                                        (a, b) => format!(" ↑{a} ↓{b}"),
                                                    }
                                                })
                                            } else {
                                                None
                                            };
                                            let is_remote = kind == RefPillKind::Branch
                                                && !pill.has_local
                                                && (pill.has_remote || app.repo.remote_branches.contains(&name));
                                            let mr_match = if matches!(
                                                kind,
                                                RefPillKind::Head | RefPillKind::Branch
                                            ) && !app.gitlab_mrs.is_empty()
                                            {
                                                let bare = name
                                                    .split_once('/')
                                                    .filter(|(r, _)| {
                                                        app.repo.remotes.iter().any(|rem| {
                                                            rem.split_whitespace().next() == Some(*r)
                                                        })
                                                    })
                                                    .map(|(_, b)| b)
                                                    .unwrap_or(name.as_str());
                                                app.gitlab_mrs
                                                    .iter()
                                                    .find(|m| m.source_branch == bare && !m.from_fork)
                                                    .cloned()
                                            } else {
                                                None
                                            };
                                            let name_rclick = name.clone();
                                            let name_dbl = name.clone();
                                            row()
                                                .id(("ref-pill", index * 4 + pill_idx))
                                                .debug_selector(move || format!("ref-pill-{index}"))
                                                .min_w_0()
                                                .gap(px(3.))
                                                .bg(rgb(bg))
                                                .border_1()
                                                .border_color(rgb(if is_head_commit && kind == RefPillKind::Head {
                                                    TEAL
                                                } else {
                                                    bg
                                                }))
                                                .hover(move |s| s.bg(rgb(hover_bg)).border_color(rgb(hover_border)))
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .text_size(crate::tpx(11.))
                                                .cursor_pointer()
                                                .when(kind == RefPillKind::Tag, |p| {
                                                    p.child(icons::icon("icons/tag.svg", 10., fg))
                                                })
                                                .child(
                                                    label(
                                                        format!(
                                                            "{prefix}{display_name}{}",
                                                            track.as_deref().unwrap_or("")
                                                        ),
                                                        fg,
                                                    )
                                                    .min_w_0()
                                                    .truncate(),
                                                )
                                                .when(pill.has_local, |p| {
                                                    p.child(icons::icon("icons/laptop.svg", 10., fg))
                                                })
                                                .when(pill.has_remote, |p| {
                                                    p.child(icons::icon("icons/cloud.svg", 10., fg))
                                                })
                                                .when_some(mr_match, |p, mr| {
                                                    let number = mr.number();
                                                    p.child(
                                                        div()
                                                            .id(("ref-mr-badge", index * 4 + pill_idx))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .bg(rgb(0x284b3a))
                                                            .text_size(crate::tpx(9.5))
                                                            .text_color(rgb(0xd8f5dc))
                                                            .cursor_pointer()
                                                            .child(number)
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(move |app, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    app.open_gitlab_mr(mr.clone());
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    )
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Right,
                                                    cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                        cx.stop_propagation();
                                                        app.commit_menu = None;
                                                        app.file_menu = None;
                                                        let menu_kind = match kind {
                                                            RefPillKind::Tag => "Tag actions",
                                                            RefPillKind::Branch if is_remote => {
                                                                "Remote branch actions"
                                                            }
                                                            RefPillKind::Head | RefPillKind::Branch => {
                                                                "Branch actions"
                                                            }
                                                        };
                                                        app.ref_menu = Some(RefContextMenu {
                                                            kind: menu_kind,
                                                            value: name_rclick.clone(),
                                                            x: f32::from(event.position.x),
                                                            y: f32::from(event.position.y) + 6.,
                                                        });
                                                        cx.notify();
                                                    }),
                                                )
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                        if event.click_count >= 2 {
                                                            cx.stop_propagation();
                                                            match kind {
                                                                RefPillKind::Tag => {
                                                                    let tag_ref = format!("refs/tags/{name_dbl}");
                                                                    app.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
                                                                }
                                                                RefPillKind::Branch if is_remote => {
                                                                    app.checkout_remote_branch(&name_dbl);
                                                                }
                                                                RefPillKind::Branch => {
                                                                    app.action("Checkout", &["switch", "--", &name_dbl]);
                                                                }
                                                                RefPillKind::Head => {}
                                                            }
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                        },
                                    ))
                                    .when(extra_refs > 0, |cell| {
                                        cell.child(
                                            label(format!("+{extra_refs}"), TEXT)
                                                .debug_selector(move || format!("more-refs-{index}"))
                                                .flex_shrink_0()
                                                .px_1()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .bg(rgb(0x2b3446))
                                                .border_1()
                                                .border_color(rgb(0x414d63))
                                                .text_size(crate::tpx(10.5)),
                                        )
                                    })
                                    .child(div().flex_1().h(px(2.)).bg(rgb(node_color)))
                                })
                                .when_some(inferred_branch, |cell, bname| {
                                    cell.child(
                                        row()
                                            .flex_shrink_0()
                                            .gap(px(3.))
                                            .bg(rgb(0x1f2633))
                                            .border_1()
                                            .border_color(rgb(node_color))
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .text_size(crate::tpx(11.))
                                            .opacity(0.5)
                                            .child(icons::icon(
                                                "icons/git-branch.svg",
                                                10.,
                                                MUTED,
                                            ))
                                            .child(label(bname, MUTED).whitespace_nowrap()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(2.))
                                            .bg(rgb(node_color))
                                            .opacity(0.45),
                                    )
                                }),
                        );
                        let show_inline_date = !show_date
                            && !commit.date.is_empty()
                            && (index == 0
                                || app
                                    .repo
                                    .commits
                                    .get(index.saturating_sub(1))
                                    .is_some_and(|prev| prev.date != commit.date));
                        let mut rail_opt = Some(rail);
                        let mut commit_pipelines: Vec<gitlab::GitLabPipeline> = app
                            .gitlab_pipelines_by_sha
                            .get(&commit.id)
                            .map(|pipelines| gitlab::shown_pipelines(pipelines))
                            .unwrap_or_default();
                        let mut msg_cell_opt = Some(
                            row()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .gap_2()
                                .pl_3()
                                .pr_2()
                                .border_l_1()
                                .border_color(rgb(0x282d36))
                                .overflow_hidden()
                                .child(
                                    label(
                                        commit.subject.clone(),
                                        if commit.parents.len() > 1 { 0xa8b0be } else { TEXT },
                                    )
                                        .text_size(px(subject_font * app.zoom_scale()))
                                        .min_w_0()
                                        .truncate(),
                                )
                                .when(!body_preview.is_empty(), |r| {
                                    r.child(
                                        label(body_preview, MUTED)
                                            .text_size(px(meta_font * app.zoom_scale()))
                                            .min_w_0()
                                            .max_w(gpui::relative(0.4))
                                            .truncate(),
                                    )
                                })
                                .when(show_inline_date, |r| {
                                    r.child(spacer()).child(
                                        label(commit.date.clone(), MUTED)
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .bg(rgb(0x232936))
                                            .text_size(px((meta_font - 0.5).max(8.5) * app.zoom_scale()))
                                            .whitespace_nowrap(),
                                    )
                                }),
                        );
                        let mut commit_row = row()
                            .id(("commit", index))
                            .h(px(row_h))
                            .w_full()
                            .pr(px(trailing_column_inset))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(0x283140)))
                            .when(app.selected == Some(index), |element| {
                                element.bg(rgb(SELECTED))
                            })
                            .when(app.compare_commit == Some(index), |element| {
                                element.bg(rgb(0x213a44))
                            })
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                    app.commit_menu = None;
                                    if event.modifiers.platform || event.modifiers.control {
                                        app.toggle_compare_commit(index);
                                    } else {
                                        app.select_commit(index);
                                        if event.click_count >= 2 {
                                            if let Some(first) = app.commit_files.first().cloned() {
                                                app.select_file(first, false);
                                            }
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Right,
                                cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                    app.branch_menu_open = false;
                                    app.pull_menu_open = false;
                                    app.select_commit(index);
                                    app.commit_menu = Some(CommitContextMenu {
                                        commit_index: index,
                                        x: f32::from(event.position.x),
                                        y: f32::from(event.position.y),
                                        reset_submenu: false,
                                    });
                                    cx.notify();
                                }),
                            );
                        for &col in visible_cols.iter() {
                            match col {
                                crate::GraphColumn::Ref => {
                                    if let Some(el) = ref_cell_opt.take() {
                                        commit_row = commit_row.child(el);
                                    }
                                }
                                crate::GraphColumn::Graph => {
                                    if let Some(el) = rail_opt.take() {
                                        commit_row = commit_row.child(el);
                                    }
                                }
                                crate::GraphColumn::Message => {
                                    if let Some(el) = msg_cell_opt.take() {
                                        commit_row = commit_row.child(el);
                                    }
                                }
                                crate::GraphColumn::Pipeline => {
                                    let pipes = std::mem::take(&mut commit_pipelines);
                                    let multi = pipes.len() > 1;
                                    let extra_pipes = pipes.len().saturating_sub(3);
                                    let pipe_cell = row()
                                        .w(px(pipeline_w + 3.))
                                        .h_full()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .gap_1()
                                        .items_center()
                                        .overflow_hidden()
                                        .children(pipes.into_iter().take(3).enumerate().map(
                                            |(pi, pipeline)| {
                                                let (sym, status_lbl, fg, bg) =
                                                    pipeline.status_display();
                                                let text = if multi {
                                                    sym.to_string()
                                                } else {
                                                    format!("{sym} {status_lbl}")
                                                };
                                                div()
                                                    .id(("commit-pipeline", index * 4 + pi))
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded_sm()
                                                    .bg(rgb(bg))
                                                    .text_size(crate::tpx(app.session.preferences.ui_metrics.pipeline_badge_font))
                                                    .text_color(rgb(fg))
                                                    .cursor_pointer()
                                                    .child(text)
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |app, _, _, cx| {
                                                            cx.stop_propagation();
                                                            app.open_gitlab_pipeline(
                                                                pipeline.clone(),
                                                            );
                                                            cx.notify();
                                                        }),
                                                    )
                                            },
                                        ))
                                        .when(extra_pipes > 0, |r| {
                                            r.child(
                                                label(format!("+{extra_pipes}"), MUTED)
                                                    .text_size(crate::tpx(10.))
                                                    .flex_shrink_0(),
                                            )
                                        });
                                    commit_row = commit_row.child(pipe_cell);
                                }
                                crate::GraphColumn::Author => {
                                    commit_row = commit_row.child(
                                        label(commit.author.clone(), MUTED)
                                            .w(px(author_w + 3.))
                                            .flex_shrink_0()
                                            .pl_2()
                                            .text_size(px(meta_font * app.zoom_scale()))
                                            .truncate(),
                                    );
                                }
                                crate::GraphColumn::Date => {
                                    commit_row = commit_row.child(
                                        label(commit.date.clone(), MUTED)
                                            .w(px(date_w + 3.))
                                            .flex_shrink_0()
                                            .pl_2()
                                            .text_size(px(meta_font * app.zoom_scale()))
                                            .truncate(),
                                    );
                                }
                                crate::GraphColumn::Sha => {
                                    let short_sha: String = commit.id.chars().take(7).collect();
                                    commit_row = commit_row.child(
                                        label(short_sha, MUTED)
                                            .w(px(sha_w + 3.))
                                            .flex_shrink_0()
                                            .pl_2()
                                            .font_family(crate::code_font())
                                            .text_size(px(meta_font * app.zoom_scale())),
                                    );
                                }
                            }
                        }
                        out.push(commit_row.into_any_element());
                        }
                        GraphListItem::LoadMore => {
                            out.push(
                                row()
                                    .h(px(row_h))
                                    .w_full()
                                    .px_3()
                                    .child(simple(
                                        "older-commits",
                                        "Load older commits",
                                        cx,
                                        Self::load_older_commits,
                                    ))
                                    .into_any_element(),
                            );
                        }
                    }
                }
                out
            }),
        )
        .track_scroll(self.history_scroll.clone())
        .flex_1()
        .h_full()
        .min_h_0();
        column()
            .flex_1()
            .min_w_0()
            .h_full()
            .when_some(crate::graph_font(), |el, f| el.font_family(f))
            .when(self.commit_search_open, |col| {
                col.child(
                    row()
                        .h(crate::room(34.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_2()
                        .bg(rgb(PANEL))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(
                            self.input(
                                Field::CommitSearch,
                                "Search commits by message, author, branch, or SHA…",
                                &self.commit_search,
                                cx,
                            )
                            .flex_1(),
                        )
                        .child(
                            label(
                                format!("{match_count} of {} commits", self.repo.commits.len()),
                                MUTED,
                            )
                            .text_size(crate::tpx(11.)),
                        )
                        .child(outlined(
                            simple("commit-search-prev", "↑", cx, |app| {
                                app.jump_commit_search(false);
                            }),
                            false,
                        ))
                        .child(outlined(
                            simple("commit-search-next", "↓", cx, |app| {
                                app.jump_commit_search(true);
                            }),
                            false,
                        ))
                        .child(simple("close-commit-search", "×", cx, |app| {
                            app.commit_search_open = false;
                            app.commit_search.clear();
                        })),
                )
            })
            .when_some(self.pinned_branch.as_ref().map(|(b, _)| b.clone()), |col, pinned_name| {
                col.child(
                    row()
                        .h(crate::room(30.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_2()
                        .bg(rgb(0x23333d))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(label(format!("Pinned to left: {pinned_name}"), TEAL))
                        .child(spacer())
                        .child(outlined(
                            simple("unpin-branch", "Unpin", cx, |app| {
                                app.pinned_branch = None;
                                app.graph_cache = None;
                            })
                            .text_size(crate::tpx(11.)),
                            false,
                        )),
                )
            })
            .when_some(self.solo_branch.as_ref().map(|(b, _)| b.clone()), |col, solo_name| {
                col.child(
                    row()
                        .h(crate::room(30.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_2()
                        .bg(rgb(0x253d47))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(label(format!("Soloing branch: {solo_name}"), TEAL))
                        .child(spacer())
                        .child(outlined(
                            simple("stop-solo", "Stop Soloing", cx, |app| {
                                app.solo_branch = None;
                            })
                            .text_size(crate::tpx(11.)),
                            false,
                        )),
                )
            })
            .when(!self.hidden_branches.is_empty(), |col| {
                let mut names: Vec<&str> = self.hidden_branches.keys().map(String::as_str).collect();
                names.sort_unstable();
                let summary = names.join(", ");
                col.child(
                    row()
                        .h(crate::room(30.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_2()
                        .bg(rgb(0x2c2a3a))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(label(format!("Hidden branches: {summary}"), 0xc4b5fd))
                        .child(spacer())
                        .child(outlined(
                            simple("show-hidden-branches", "Show All", cx, |app| {
                                app.hidden_branches.clear();
                            })
                            .text_size(crate::tpx(11.)),
                            false,
                        )),
                )
            })
            .child(title)
            .when(self.graph_columns_open, |col| {
                col.child(
                    row()
                        .h(crate::room(28.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_3()
                        .bg(rgb(HEADER))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .text_size(crate::tpx(11.))
                        .child(label("Graph columns:", MUTED))
                        .child(checkbox("col-ref", show_ref, "Branch / Tag", cx, |app| {
                            app.session.preferences.show_col_ref =
                                !app.session.preferences.show_col_ref;
                            app.save();
                        }))
                        .child(checkbox("col-author", show_author, "Author", cx, |app| {
                            app.session.preferences.show_col_author =
                                !app.session.preferences.show_col_author;
                            app.save();
                        }))
                        .child(checkbox("col-date", show_date, "Date", cx, |app| {
                            app.session.preferences.show_col_date =
                                !app.session.preferences.show_col_date;
                            app.save();
                        }))
                        .child(checkbox("col-sha", show_sha, "SHA", cx, |app| {
                            app.session.preferences.show_col_sha =
                                !app.session.preferences.show_col_sha;
                            app.save();
                        }))
                        .when(has_gitlab_repo, |bar| {
                            bar.child(checkbox(
                                "col-pipeline",
                                self.session.preferences.show_col_pipeline,
                                if self.repo_host() == Some(GitHost::GitHub) { "Actions" } else { "Pipeline" },
                                cx,
                                |app| {
                                    app.session.preferences.show_col_pipeline =
                                        !app.session.preferences.show_col_pipeline;
                                    app.save();
                                },
                            ))
                        })
                        .child(spacer())
                        .child(label("Drag headers to reorder", MUTED).text_size(crate::tpx(10.5)))
                        .child(outlined(
                            simple("reset-graph-cols", "Reset Layout", cx, |app| {
                                app.session.preferences.graph_col_order =
                                    crate::default_graph_col_order();
                                app.session.preferences.ref_col_width = 156.0;
                                app.session.preferences.graph_col_width = 0.0;
                                app.session.preferences.author_col_width = 120.0;
                                app.session.preferences.date_col_width = 136.0;
                                app.session.preferences.sha_col_width = 72.0;
                                app.session.preferences.pipeline_col_width = 96.0;
                                app.save();
                            })
                            .text_size(crate::tpx(10.5)),
                            false,
                        )),
                )
            })
            .child(history)
            .when(self.terminal_open, |col| col.child(self.terminal_panel(true, cx)))
    }

}
