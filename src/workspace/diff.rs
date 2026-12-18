use super::*;

impl App {
    pub(super) fn jump_diff_hunk(&mut self, forward: bool) {
        let Some(data) = self.comparison_data.as_ref() else {
            return;
        };
        if data.hunks.is_empty() {
            return;
        }
        let len = data.hunks.len();
        let next = match self.comparison_hunk {
            Some(i) if forward => (i + 1) % len,
            Some(i) => (i + len - 1) % len,
            None if forward => 0,
            None => len - 1,
        };
        self.scroll_to_diff_hunk(next, data.hunks[next]);
    }

    pub(super) fn scroll_to_diff_hunk(&mut self, index: usize, row: usize) {
        self.comparison_hunk = Some(index);
        self.comparison_list.scroll_to_item_at_fraction(row, 2. / 3.);
    }

    pub(super) fn jump_diff_search(&mut self, forward: bool) {
        let query = self.diff_search.trim().to_lowercase();
        if query.is_empty() {
            self.diff_search_match = None;
            return;
        }
        let matches: Vec<usize> = if let Some(Ok(lines)) = &self.blame_lines {
            lines
                .iter()
                .enumerate()
                .filter_map(|(idx, bl)| {
                    (bl.text.to_lowercase().contains(&query)
                        || bl.summary.to_lowercase().contains(&query)
                        || bl.author.to_lowercase().contains(&query))
                    .then_some(idx)
                })
                .collect()
        } else if self.file_view {
            if let Some(Ok(text)) = &self.file_contents {
                text.lines()
                    .enumerate()
                    .filter_map(|(idx, line)| line.to_lowercase().contains(&query).then_some(idx))
                    .collect()
            } else {
                Vec::new()
            }
        } else if let Some(data) = self.comparison_data.as_ref() {
            data.rows
                .iter()
                .enumerate()
                .filter_map(|(idx, (old, new))| {
                    let hit_old = old
                        .as_ref()
                        .is_some_and(|(_, text, _)| text.to_lowercase().contains(&query));
                    let hit_new = new
                        .as_ref()
                        .is_some_and(|(_, text, _)| text.to_lowercase().contains(&query));
                    (hit_old || hit_new).then_some(idx)
                })
                .collect()
        } else {
            Vec::new()
        };
        if matches.is_empty() {
            self.diff_search_match = None;
            return;
        }
        let target = match self.diff_search_match {
            Some(cur) => {
                if forward {
                    matches
                        .iter()
                        .copied()
                        .find(|&idx| idx > cur)
                        .unwrap_or(matches[0])
                } else {
                    matches
                        .iter()
                        .rev()
                        .copied()
                        .find(|&idx| idx < cur)
                        .unwrap_or(*matches.last().unwrap())
                }
            }
            None => matches[0],
        };
        self.diff_search_match = Some(target);
        if self.blame_lines.is_some() {
            self.blame_scroll
                .scroll_to_item(target, gpui::ScrollStrategy::Center);
        } else if self.file_view {
            self.file_view_scroll
                .scroll_to_item(target, gpui::ScrollStrategy::Center);
        } else {
            self.comparison_list.scroll_to(gpui::ListOffset {
                item_ix: target,
                offset_in_item: px(0.),
            });
        }
    }

    pub(super) fn jump_commit_search(&mut self, forward: bool) {
        let query = self.commit_search.trim().to_lowercase();
        let solo_ids = self.solo_branch.as_ref().map(|(_, ids)| ids);
        let matches: Vec<usize> = self
            .repo
            .commits
            .iter()
            .enumerate()
            .filter(|(_, commit)| {
                solo_ids.is_none_or(|ids| ids.contains(&commit.id))
                    && !self
                        .hidden_branches
                        .values()
                        .any(|ids| ids.contains(&commit.id))
                    && (query.is_empty()
                        || commit.subject.to_lowercase().contains(&query)
                        || commit.author.to_lowercase().contains(&query)
                        || commit.refs.to_lowercase().contains(&query)
                        || commit.id.to_lowercase().starts_with(&query))
            })
            .map(|(i, _)| i)
            .collect();
        if matches.is_empty() {
            return;
        }
        let target = match self.selected {
            Some(cur) => {
                if forward {
                    matches
                        .iter()
                        .copied()
                        .find(|&i| i > cur)
                        .unwrap_or(matches[0])
                } else {
                    matches
                        .iter()
                        .rev()
                        .copied()
                        .find(|&i| i < cur)
                        .unwrap_or(*matches.last().unwrap())
                }
            }
            None => {
                if forward {
                    matches[0]
                } else {
                    *matches.last().unwrap()
                }
            }
        };
        self.select_commit(target);
        self.scroll_history_to_commit(target);
    }

    pub(crate) fn working_tree(&mut self) {
        self.selected = None;
        self.selected_stash = None;
        self.file.clear();
        self.tab = "Graph".into();
    }

    pub(crate) fn open_preferences(&mut self) {
        self.settings = true;
        self.ssh_keys = git::list_ssh_public_keys();
        self.identity_name = git::run(&self.repo.root, &["config", "user.name"])
            .unwrap_or_default()
            .trim()
            .into();
        self.identity_email = git::run(&self.repo.root, &["config", "user.email"])
            .unwrap_or_default()
            .trim()
            .into();
        self.gpg_sign = git::run(&self.repo.root, &["config", "commit.gpgsign"])
            .map(|v| v.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let fmt = git::run(&self.repo.root, &["config", "gpg.format"])
            .unwrap_or_default()
            .trim()
            .to_string();
        self.gpg_format = if fmt.is_empty() { "openpgp".into() } else { fmt };
        self.gpg_signing_key = git::run(&self.repo.root, &["config", "user.signingkey"])
            .unwrap_or_default()
            .trim()
            .into();
    }


    pub(super) fn comparison(&self, cx: &Context<Self>) -> Div {
        let data = self.comparison_data.as_ref().expect("prepared comparison");
        let layout = self.session.diff_layout;
        let _revision = self
            .selected
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.as_str())
            .unwrap_or("HEAD");
        let edit_path = std::path::Path::new(&self.repo.root).join(&self.file);
        let toolbar = row()
            .h(px(46.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .child(outlined(
                simple(
                    "edit-file",
                    "✎ Edit in Working Directory",
                    cx,
                    move |app| {
                        if app.real() {
                            if let Err(error) = crate::platform::open_in_editor(
                                &edit_path,
                                &app.session.preferences.external_editor,
                            ) {
                                app.notice = error;
                                app.error = true;
                            }
                        }
                    },
                ),
                false,
            ))
            .child(outlined(
                simple("ext-difftool", "External Diff", cx, |app| {
                    if app.real() && !app.file.is_empty() {
                        let chosen = if app.session.preferences.external_diff_tool == "<Use Merge Tool>" {
                            app.session.preferences.external_merge_tool.as_str()
                        } else {
                            app.session.preferences.external_diff_tool.as_str()
                        };
                        let mut args: Vec<String> = vec![
                            "--literal-pathspecs".into(),
                            "difftool".into(),
                            "--no-prompt".into(),
                        ];
                        if let Some(tool) = crate::git_difftool_name(chosen) {
                            args.push("--tool".into());
                            args.push(tool.into());
                        }
                        if let Some((base, rev)) = app.compare_commit.and_then(|base_idx| {
                            let base_id = app.repo.commits.get(base_idx)?.id.clone();
                            let head_id = app.active_file_revision()?.to_string();
                            Some((base_id, head_id))
                        }) {
                            args.push("--end-of-options".into());
                            args.push(base);
                            args.push(rev);
                        } else if let Some((_, stash_commit)) = app.selected_stash.as_ref() {
                            let stash_id = stash_commit.id.clone();
                            let parent_spec = format!("{stash_id}^");
                            args.push("--end-of-options".into());
                            args.push(parent_spec);
                            args.push(stash_id);
                        } else if let Some(rev) = app.active_file_revision().map(str::to_string) {
                            let parent_spec = format!("{rev}^");
                            let base = if git::run(
                                &app.repo.root,
                                &["rev-parse", "--verify", "--end-of-options", &parent_spec],
                            )
                            .is_ok()
                            {
                                parent_spec
                            } else {
                                "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into()
                            };
                            args.push("--end-of-options".into());
                            args.push(base);
                            args.push(rev);
                        } else if app.staged_diff {
                            args.push("--cached".into());
                        }
                        args.push("--".into());
                        args.push(app.file.clone());
                        let root = app.repo.root.clone();
                        app.start("External diff", root, args, false);
                    }
                }),
                false,
            ))
            .child(spacer())
            .child(outlined(
                simple("file-view", "File View", cx, Self::show_selected_file),
                self.file_view,
            ))
            .child(outlined(
                simple("diff-view", "Diff View", cx, |app| {
                    app.file_view = false;
                    app.file_inspection = None;
                    app.blame_lines = None;
                }),
                !self.file_view && self.file_inspection.is_none() && self.blame_lines.is_none(),
            ))
            .child(spacer())
            .child(outlined(
                simple("blame-toggle", "Blame", cx, |app| app.toggle_blame()),
                self.blame_lines.is_some(),
            ))
            .child(outlined(
                simple("history-toggle", "History", cx, |app| app.open_file_history()),
                self.file_history_state.is_some(),
            ))
            .when(!data.hunks.is_empty(), |bar| {
                let text = match self.comparison_hunk {
                    Some(i) => format!("{}/{}", i + 1, data.hunks.len()),
                    None => format!("{} hunks", data.hunks.len()),
                };
                bar.child(label(text, MUTED).text_size(crate::tpx(11.)).px_1())
            })
            .children(
                [("previous-hunk", "↑", false), ("next-hunk", "↓", true)]
                    .into_iter()
                    .map(|(id, icon, forward)| {
                        let data = data.clone();
                        outlined(
                            simple(id, icon, cx, move |app| {
                                let hunks = &data.hunks;
                                if hunks.is_empty() {
                                    return;
                                }
                                let index = match (app.comparison_hunk, forward) {
                                    (None, true) => 0,
                                    (None, false) => hunks.len() - 1,
                                    (Some(index), true) => (index + 1).min(hunks.len() - 1),
                                    (Some(index), false) => index.saturating_sub(1),
                                };
                                app.file_view = false;
                                app.file_inspection = None;
                                app.blame_lines = None;
                                app.scroll_to_diff_hunk(index, hunks[index]);
                            })
                            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                if *hovered {
                                    app.hovered_tab = Some((HoveredTab::Toolbar(id), 560.));
                                } else if matches!(
                                    app.hovered_tab,
                                    Some((HoveredTab::Toolbar(cur), _)) if cur == id
                                ) {
                                    app.hovered_tab = None;
                                }
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |app, ev: &gpui::MouseMoveEvent, _, cx| {
                                if matches!(
                                    app.hovered_tab,
                                    Some((HoveredTab::Toolbar(cur), _)) if cur == id
                                ) {
                                    app.hovered_tab = Some((
                                        HoveredTab::Toolbar(id),
                                        (f32::from(ev.position.x) - 100.).max(8.),
                                    ));
                                    cx.notify();
                                }
                            })),
                            false,
                        )
                    }),
            )
            .children(
                [
                    (DiffLayout::Hunks, "Hunks"),
                    (DiffLayout::Inline, "Inline"),
                    (DiffLayout::Split, "Split"),
                ]
                .into_iter()
                .map(|(mode, name)| {
                    outlined(
                        simple(name, name, cx, move |app| {
                            app.file_view = false;
                            app.file_inspection = None;
                            app.comparison_hunk = None;
                            if app.session.diff_layout != mode {
                                let was_hunks = app.session.diff_layout == DiffLayout::Hunks;
                                let is_hunks = mode == DiffLayout::Hunks;
                                app.session.diff_layout = mode;
                                app.comparison_data = None;
                                if was_hunks != is_hunks {
                                    app.reload_current_diff();
                                }
                            }
                            app.save();
                        }),
                        layout == mode,
                    )
                }),
            )
            .child(outlined(
                simple("whitespace", "¶", cx, |app| {
                    app.session.ignore_whitespace = !app.session.ignore_whitespace;
                    app.comparison_data = None;
                    app.comparison_hunk = None;
                    app.whitespace_diff = app
                        .session
                        .ignore_whitespace
                        .then(|| app.load_whitespace_diff());
                    app.save();
                })
                .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                    if *hovered {
                        app.hovered_tab = Some((HoveredTab::Toolbar("whitespace"), 720.));
                    } else if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("whitespace"), _))
                    ) {
                        app.hovered_tab = None;
                    }
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                    if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("whitespace"), _))
                    ) {
                        app.hovered_tab = Some((
                            HoveredTab::Toolbar("whitespace"),
                            (f32::from(ev.position.x) - 100.).max(8.),
                        ));
                        cx.notify();
                    }
                })),
                self.session.ignore_whitespace,
            ))
            .child(outlined(
                simple("word-wrap", "≡", cx, |app| {
                    app.session.preferences.word_wrap = !app.session.preferences.word_wrap;
                    app.save();
                })
                .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                    if *hovered {
                        app.hovered_tab = Some((HoveredTab::Toolbar("word-wrap"), 760.));
                    } else if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("word-wrap"), _))
                    ) {
                        app.hovered_tab = None;
                    }
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                    if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("word-wrap"), _))
                    ) {
                        app.hovered_tab = Some((
                            HoveredTab::Toolbar("word-wrap"),
                            (f32::from(ev.position.x) - 100.).max(8.),
                        ));
                        cx.notify();
                    }
                })),
                self.session.preferences.word_wrap,
            ))
            .child(outlined(
                simple("minimap-toggle", "Map", cx, |app| {
                    app.session.preferences.show_minimap = !app.session.preferences.show_minimap;
                    app.save();
                })
                .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                    if *hovered {
                        app.hovered_tab = Some((HoveredTab::Toolbar("minimap"), 760.));
                    } else if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("minimap"), _))
                    ) {
                        app.hovered_tab = None;
                    }
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                    if matches!(
                        app.hovered_tab,
                        Some((HoveredTab::Toolbar("minimap"), _))
                    ) {
                        app.hovered_tab = Some((
                            HoveredTab::Toolbar("minimap"),
                            (f32::from(ev.position.x) - 100.).max(8.),
                        ));
                        cx.notify();
                    }
                })),
                self.session.preferences.show_minimap,
            ));
        let code_zoom = self.zoom_scale();
        let code_font = self.session.preferences.ui_metrics.diff_font * code_zoom;
        let code_font_scale = (self.session.preferences.ui_metrics.diff_font / 13.0) * code_zoom;
        let code_row_h = (self.session.preferences.ui_metrics.diff_line_h * code_zoom)
            .round()
            .max(12.0);
        let content = column()
            .id("diff-scroll")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&self.diff_scroll)
            .font_family(crate::code_font())
            .text_size(crate::tpx(code_font));
        let inspection = self
            .file_inspection
            .as_ref()
            .map(|(_, result)| result)
            .or(self.file_contents.as_ref().filter(|_| self.file_view));
        let show_nums = self.session.preferences.show_line_numbers;
        let wrap = self.session.preferences.word_wrap;
        let syntax = self.session.preferences.syntax_highlighting && self.file_inspection.is_none();
        let content = if let Some(blame_res) = &self.blame_lines {
            let syntax_on = self.session.preferences.syntax_highlighting;
            match blame_res {
                Ok(lines) if !wrap => {
                    let total_lines = lines.len();
                    let min_ts = lines.iter().map(|b| b.timestamp).min().unwrap_or(0);
                    let max_ts = lines.iter().map(|b| b.timestamp).max().unwrap_or(0);
                    let ts_span = (max_ts - min_ts).max(1) as f64;
                    let blame_row_h = (20.0 * code_zoom).round().max(13.0);
                    let num_w = line_num_col_width(total_lines, code_zoom);
                    let blame_list = gpui::uniform_list(
                        "blame-list",
                        total_lines,
                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                            let Some(Ok(lines)) = &app.blame_lines else {
                                return Vec::new();
                            };
                            let tab_sz = app.session.preferences.tab_size;
                            let mut out = Vec::with_capacity(range.len());
                            for idx in range {
                                let Some(bl) = lines.get(idx) else {
                                    continue;
                                };
                                let first_in_group = idx == 0
                                    || lines.get(idx - 1).is_none_or(|prev| prev.sha != bl.sha);
                                let age_ratio =
                                    ((bl.timestamp - min_ts) as f64 / ts_span).clamp(0.0, 1.0);
                                let age_bar_color = if age_ratio >= 0.85 {
                                    0xf5c542
                                } else if age_ratio >= 0.65 {
                                    0xe08a3c
                                } else if age_ratio >= 0.40 {
                                    0x2fa4b8
                                } else if age_ratio >= 0.15 {
                                    0x4b6a88
                                } else {
                                    0x2d3544
                                };
                                let mut hl_state = syntax::HighlightState::Normal;
                                let styled = syntax::styled_line_with_state(
                                    syntax::expand_tabs(&bl.text, tab_sz),
                                    &app.file,
                                    syntax_on,
                                    &mut hl_state,
                                );
                                let summary_trunc: String = if bl.summary.chars().count() > 28 {
                                    format!("{}…", bl.summary.chars().take(27).collect::<String>())
                                } else {
                                    bl.summary.clone()
                                };
                                let blame_sha = bl.sha.clone();
                                let is_search_hit =
                                    app.diff_search_open && app.diff_search_match == Some(idx);
                                out.push(
                                    row()
                                        .h(px(blame_row_h))
                                        .w_full()
                                        .overflow_hidden()
                                        .px_2()
                                        .bg(rgb(BACKGROUND))
                                        .when(is_search_hit, |r| {
                                            r.border_l_2().border_color(rgb(0xf5c542))
                                        })
                                        .child(
                                            row()
                                                .id(("blame-gutter", idx))
                                                .w(px((334.0 * code_zoom).round().max(240.0)))
                                                .h_full()
                                                .flex_none()
                                                .gap_2()
                                                .pr_2()
                                                .border_r(px(3.))
                                                .border_color(rgb(age_bar_color))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(0x252c39)))
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |app, _, _, cx| {
                                                        app.jump_to_blame_commit(&blame_sha);
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(16.))
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .when(first_in_group, |d| {
                                                            d.child(
                                                                div()
                                                                    .size(px(14.))
                                                                    .rounded_full()
                                                                    .overflow_hidden()
                                                                    .bg(rgb(0xf0f2f5))
                                                                    .child(identicon_avatar(
                                                                        &bl.author,
                                                                        14.,
                                                                        true,
                                                                    )),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    label(bl.line_no.to_string(), MUTED)
                                                        .w(px(num_w))
                                                        .flex_none()
                                                        .text_right()
                                                        .whitespace_nowrap()
                                                        .overflow_hidden(),
                                                )
                                                .child(
                                                    label(
                                                        if first_in_group {
                                                            summary_trunc
                                                        } else {
                                                            String::new()
                                                        },
                                                        TEXT,
                                                    )
                                                    .flex_1()
                                                    .text_size(px(11.0 * code_zoom))
                                                    .overflow_hidden()
                                                    .whitespace_nowrap(),
                                                )
                                                .child(
                                                    label(
                                                        if first_in_group {
                                                            bl.date.clone()
                                                        } else {
                                                            String::new()
                                                        },
                                                        MUTED,
                                                    )
                                                    .w(px((74.0 * code_zoom).round().max(56.0)))
                                                    .text_size(px(11.0 * code_zoom))
                                                    .flex_none()
                                                    .text_right(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .pl_3()
                                                .child(
                                                    div()
                                                        .ml(px(-app.diff_hscroll))
                                                        .text_color(rgb(TEXT))
                                                        .whitespace_nowrap()
                                                        .child(styled),
                                                ),
                                        )
                                        .into_any_element(),
                                );
                            }
                            out
                        }),
                    )
                    .track_scroll(self.blame_scroll.clone())
                    .flex_1()
                    .h_full()
                    .min_h_0()
                    .font_family(crate::code_font())
                    .text_size(crate::tpx(code_font));
                    if self.session.preferences.show_minimap && total_lines > 0 {
                        let tab_sz = self.session.preferences.tab_size;
                        let mut mm_state = syntax::HighlightState::Normal;
                        let mm_lines = std::rc::Rc::new(
                            lines
                                .iter()
                                .map(|bl| MinimapLine {
                                    spans: minimap_syntax_spans(
                                        &bl.text,
                                        &self.file,
                                        tab_sz,
                                        syntax_on,
                                        &mut mm_state,
                                    ),
                                    kind: 0,
                                })
                                .collect::<Vec<_>>(),
                        );
                        let minimap = self.file_code_minimap(
                            "blame-minimap",
                            mm_lines,
                            self.blame_scroll.clone(),
                            blame_row_h,
                            cx,
                        );
                        row()
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .child(blame_list)
                            .child(minimap)
                            .into_any_element()
                    } else {
                        blame_list.into_any_element()
                    }
                }
                Ok(lines) => {
                    let mut hl_state = syntax::HighlightState::Normal;
                    let mut prev_sha = "";
                    let min_ts = lines.iter().map(|b| b.timestamp).min().unwrap_or(0);
                    let max_ts = lines.iter().map(|b| b.timestamp).max().unwrap_or(0);
                    let ts_span = (max_ts - min_ts).max(1) as f64;
                    let mut rows_el = Vec::with_capacity(lines.len());
                    for bl in lines {
                        let first_in_group = bl.sha.as_str() != prev_sha;
                        prev_sha = bl.sha.as_str();
                        let age_ratio = ((bl.timestamp - min_ts) as f64 / ts_span).clamp(0.0, 1.0);
                        let age_bar_color = if age_ratio >= 0.85 {
                            0xf5c542
                        } else if age_ratio >= 0.65 {
                            0xe08a3c
                        } else if age_ratio >= 0.40 {
                            0x2fa4b8
                        } else if age_ratio >= 0.15 {
                            0x4b6a88
                        } else {
                            0x2d3544
                        };
                        let tab_sz = self.session.preferences.tab_size;
                        let styled = syntax::styled_line_with_state(
                            syntax::expand_tabs(&bl.text, tab_sz),
                            &self.file,
                            syntax_on,
                            &mut hl_state,
                        );
                        let summary_trunc: String = if bl.summary.chars().count() > 28 {
                            format!("{}…", bl.summary.chars().take(27).collect::<String>())
                        } else {
                            bl.summary.clone()
                        };
                        let blame_sha = bl.sha.clone();
                        let blame_idx = rows_el.len();
                        rows_el.push(
                            row()
                                .min_h(px((20.0 * code_zoom).round().max(13.0)))
                                .px_2()
                                .bg(rgb(BACKGROUND))
                                .child(
                                    row()
                                        .id(("blame-gutter", blame_idx))
                                        .w(px((334.0 * code_zoom).round().max(240.0)))
                                        .flex_none()
                                        .gap_2()
                                        .pr_2()
                                        .border_r(px(3.))
                                        .border_color(rgb(age_bar_color))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(0x252c39)))
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |app, _, _, cx| {
                                                app.jump_to_blame_commit(&blame_sha);
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .w(px(16.))
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(first_in_group, |d| {
                                                    d.child(
                                                        div()
                                                            .size(px(14.))
                                                            .rounded_full()
                                                            .overflow_hidden()
                                                            .bg(rgb(0xf0f2f5))
                                                            .child(identicon_avatar(
                                                                &bl.author,
                                                                14.,
                                                                true,
                                                            )),
                                                    )
                                                }),
                                        )
                                        .child(
                                            label(bl.line_no.to_string(), MUTED)
                                                .w(px(line_num_col_width(lines.len(), code_zoom)))
                                                .flex_none()
                                                .text_right()
                                                .whitespace_nowrap()
                                                .overflow_hidden(),
                                        )
                                        .child(
                                            label(
                                                if first_in_group {
                                                    summary_trunc
                                                } else {
                                                    String::new()
                                                },
                                                TEXT,
                                            )
                                            .flex_1()
                                            .text_size(px(11.0 * code_zoom))
                                            .overflow_hidden()
                                            .whitespace_nowrap(),
                                        )
                                        .child(
                                            label(
                                                if first_in_group {
                                                    bl.date.clone()
                                                } else {
                                                    String::new()
                                                },
                                                MUTED,
                                            )
                                            .w(px((74.0 * code_zoom).round().max(56.0)))
                                            .text_size(px(11.0 * code_zoom))
                                            .flex_none()
                                            .text_right(),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .pl_3()
                                        .text_color(rgb(TEXT))
                                        .when(!wrap, |l| l.whitespace_nowrap())
                                        .child(styled),
                                ),
                        );
                    }
                    content.children(rows_el).into_any_element()
                }
                Err(err) => content
                    .child(label(err.clone(), 0xe87b7b).px_3())
                    .into_any_element(),
            }
        } else if let Some(result) = inspection {
            if !wrap {
                let text = result.as_ref().unwrap_or_else(|error| error);
                let lines: std::rc::Rc<Vec<String>> =
                    std::rc::Rc::new(text.lines().map(str::to_string).collect());
                let total_lines = lines.len();
                let file_num_w = line_num_col_width(total_lines, code_font_scale);
                let show_file_nums = show_nums && self.file_view && self.file_inspection.is_none();
                let file_list = gpui::uniform_list(
                    "file-view-list",
                    total_lines,
                    cx.processor(move |app, range: std::ops::Range<usize>, _, _| {
                        let tab_sz = app.session.preferences.tab_size;
                        let mut out = Vec::with_capacity(range.len());
                        for idx in range {
                            let Some(line) = lines.get(idx) else {
                                continue;
                            };
                            let mut hl_state = syntax::HighlightState::Normal;
                            let styled = syntax::styled_line_with_state(
                                syntax::expand_tabs(line, tab_sz),
                                &app.file,
                                syntax,
                                &mut hl_state,
                            );
                            let is_search_hit =
                                app.diff_search_open && app.diff_search_match == Some(idx);
                            out.push(
                                row()
                                    .h(px(code_row_h))
                                    .w_full()
                                    .overflow_hidden()
                                    .when(is_search_hit, |r| {
                                        r.border_l_2().border_color(rgb(0xf5c542))
                                    })
                                    .when(show_file_nums, |r| {
                                        r.child(
                                            label((idx + 1).to_string(), MUTED)
                                                .w(px(file_num_w))
                                                .flex_none()
                                                .text_right()
                                                .pr_2()
                                                .whitespace_nowrap()
                                                .overflow_hidden(),
                                        )
                                    })
                                    .child(
                                        div()
                                            .w(px((10.0 * code_zoom).round().max(8.0)))
                                            .flex_none(),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .ml(px(-app.diff_hscroll))
                                                    .text_color(rgb(TEXT))
                                                    .whitespace_nowrap()
                                                    .child(styled),
                                            ),
                                    )
                                    .into_any_element(),
                            );
                        }
                        out
                    }),
                )
                .track_scroll(self.file_view_scroll.clone())
                .flex_1()
                .h_full()
                .min_h_0()
                .font_family(crate::code_font())
                .text_size(crate::tpx(code_font));
                if self.session.preferences.show_minimap && total_lines > 0 {
                    let tab_sz = self.session.preferences.tab_size;
                    let mut mm_state = syntax::HighlightState::Normal;
                    let mm_lines = std::rc::Rc::new(
                        text.lines()
                            .map(|line| MinimapLine {
                                spans: minimap_syntax_spans(
                                    line,
                                    &self.file,
                                    tab_sz,
                                    syntax,
                                    &mut mm_state,
                                ),
                                kind: 0,
                            })
                            .collect::<Vec<_>>(),
                    );
                    let minimap = self.file_code_minimap(
                        "file-minimap",
                        mm_lines,
                        self.file_view_scroll.clone(),
                        code_row_h,
                        cx,
                    );
                    row()
                        .flex_1()
                        .h_full()
                        .min_h_0()
                        .child(file_list)
                        .child(minimap)
                        .into_any_element()
                } else {
                    file_list.into_any_element()
                }
            } else {
                content
                    .children(
                        {
                            let mut hl_state = syntax::HighlightState::Normal;
                            let text = result.as_ref().unwrap_or_else(|error| error);
                            let line_count = text.lines().count();
                            let file_num_w = line_num_col_width(line_count, code_font_scale);
                            text.lines()
                                .enumerate()
                                .map(move |(idx, line)| {
                                    let styled = syntax::styled_line_with_state(
                                        syntax::expand_tabs(line, self.session.preferences.tab_size),
                                        &self.file,
                                        syntax,
                                        &mut hl_state,
                                    );
                                    row()
                                        .min_h(px(code_row_h))
                                        .when(show_nums && self.file_view && self.file_inspection.is_none(), |r| {
                                            r.child(
                                                label((idx + 1).to_string(), MUTED)
                                                    .w(px(file_num_w))
                                                    .flex_none()
                                                    .text_right()
                                                    .pr_2()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden(),
                                            )
                                        })
                                        .child(
                                            div()
                                                .w(px((10.0 * code_zoom).round().max(8.0)))
                                                .flex_none(),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_color(rgb(TEXT))
                                                .child(styled),
                                        )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .into_any_element()
            }
        } else if let Some(bin) = &self.binary_file {
            let size_summary = match (bin.old_size, bin.new_size) {
                (Some(old_s), Some(new_s)) => {
                    let delta = new_s as i64 - old_s as i64;
                    let delta_str = if delta > 0 {
                        format!(" (+{})", git::format_byte_size(delta as u64))
                    } else if delta < 0 {
                        format!(" (−{})", git::format_byte_size((-delta) as u64))
                    } else {
                        " (unchanged size)".into()
                    };
                    format!(
                        "{}  →  {}{delta_str}",
                        git::format_byte_size(old_s),
                        git::format_byte_size(new_s)
                    )
                }
                (None, Some(new_s)) => {
                    format!("Added binary file · {}", git::format_byte_size(new_s))
                }
                (Some(old_s), None) => {
                    format!("Deleted binary file · {}", git::format_byte_size(old_s))
                }
                (None, None) => "Binary file cannot be displayed as text".into(),
            };
            let is_wip_bin = self.real()
                && self.selected.is_none()
                && self.selected_stash.is_none()
                && self.file_history_state.is_none();
            let bin_path_open = bin.path.clone();
            let bin_path_finder = bin.path.clone();
            let bin_path_stage = bin.path.clone();
            let staged_bin = self.staged_diff;
            let old_preview_opt = bin.old_preview_path.clone();
            let preview_opt = bin.preview_path.clone();
            let old_label = match (bin.old_size, bin.old_dims) {
                (Some(s), Some((w, h))) => {
                    format!("Before · {w}×{h} · {}", git::format_byte_size(s))
                }
                (Some(s), None) => format!("Before · {}", git::format_byte_size(s)),
                (None, Some((w, h))) => format!("Before · {w}×{h}"),
                (None, None) => "Before".into(),
            };
            let new_label = match (bin.new_size, bin.new_dims) {
                (Some(s), Some((w, h))) => {
                    format!("After · {w}×{h} · {}", git::format_byte_size(s))
                }
                (Some(s), None) => format!("After · {}", git::format_byte_size(s)),
                (None, Some((w, h))) => format!("After · {w}×{h}"),
                (None, None) => "After".into(),
            };
            let both_previews =
                !self.file_view && old_preview_opt.is_some() && preview_opt.is_some();
            div()
                .id("binary-file-scroll")
                .flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    column()
                        .max_w(px(if both_previews { 820. } else { 560. }))
                        .items_center()
                        .gap_3()
                        .p_6()
                        .rounded_lg()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(icons::icon("icons/file.svg", 28., MUTED))
                        .child(label(bin.kind, TEXT).text_size(crate::tpx(15.)))
                        .child(label(bin.path.clone(), MUTED).text_size(crate::tpx(12.)))
                        .child(
                            label(size_summary, TEAL)
                                .font_family(crate::code_font())
                                .text_size(crate::tpx(12.)),
                        )
                        .when_some(
                            (!both_previews).then_some(bin.new_dims.or(bin.old_dims)).flatten(),
                            |card, (w, h)| {
                                card.child(
                                    label(format!("{w} × {h} px"), MUTED)
                                        .font_family(crate::code_font())
                                        .text_size(crate::tpx(11.)),
                                )
                            },
                        )
                        .when(both_previews, |card| {
                            let old_p = old_preview_opt.clone().unwrap();
                            let new_p = preview_opt.clone().unwrap();
                            card.child(
                                row()
                                    .gap_4()
                                    .items_start()
                                    .child(
                                        column()
                                            .items_center()
                                            .gap_1p5()
                                            .child(label(old_label.clone(), 0xe87b7b).text_size(crate::tpx(11.)))
                                            .child(
                                                div()
                                                    .p_2()
                                                    .rounded_md()
                                                    .bg(rgb(BACKGROUND))
                                                    .border_1()
                                                    .border_color(rgb(0x6e363c))
                                                    .child(
                                                        gpui::img(old_p)
                                                            .max_w(px(360.))
                                                            .max_h(px(280.))
                                                            .object_fit(gpui::ObjectFit::Contain),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        column()
                                            .items_center()
                                            .gap_1p5()
                                            .child(label(new_label.clone(), GREEN).text_size(crate::tpx(11.)))
                                            .child(
                                                div()
                                                    .p_2()
                                                    .rounded_md()
                                                    .bg(rgb(BACKGROUND))
                                                    .border_1()
                                                    .border_color(rgb(0x2f6848))
                                                    .child(
                                                        gpui::img(new_p)
                                                            .max_w(px(360.))
                                                            .max_h(px(280.))
                                                            .object_fit(gpui::ObjectFit::Contain),
                                                    ),
                                            ),
                                    ),
                            )
                        })
                        .when(!both_previews, |card| {
                            card.when_some(preview_opt.or(old_preview_opt), |card, img_path| {
                                card.child(
                                    div()
                                        .p_2()
                                        .rounded_md()
                                        .bg(rgb(BACKGROUND))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .child(
                                            gpui::img(img_path)
                                                .max_w(px(460.))
                                                .max_h(px(300.))
                                                .object_fit(gpui::ObjectFit::Contain),
                                        ),
                                )
                            })
                        })
                        .child(
                            row()
                                .gap_2()
                                .pt_1()
                                .child(outlined(
                                    simple("bin-open-default", "Open with Default App", cx, move |app| {
                                        let full = std::path::Path::new(&app.repo.root).join(&bin_path_open);
                                        if let Err(err) = crate::platform::open_path(&full) {
                                            app.notice = format!("Could not open file: {err}");
                                            app.error = true;
                                        }
                                    }),
                                    false,
                                ))
                                .child(outlined(
                                    simple("bin-show-finder", crate::platform::REVEAL_LABEL, cx, move |app| {
                                        let full = std::path::Path::new(&app.repo.root).join(&bin_path_finder);
                                        if let Err(err) = crate::platform::reveal_in_file_manager(&full) {
                                            app.notice = format!("Could not reveal file: {err}");
                                            app.error = true;
                                        }
                                    }),
                                    false,
                                ))
                                .when(is_wip_bin, |r| {
                                    let is_conflicted_bin = self
                                        .repo
                                        .files
                                        .iter()
                                        .any(|f| f.path == bin_path_stage && f.is_conflicted());
                                    r.child(outlined(
                                        if is_conflicted_bin {
                                            simple(
                                                "bin-resolve-conflict",
                                                "Resolve Conflict",
                                                cx,
                                                move |app| app.resolve_file(bin_path_stage.clone()),
                                            )
                                            .text_color(rgb(0xf59e0b))
                                        } else {
                                            simple(
                                                "bin-stage-toggle",
                                                if staged_bin { "Unstage File" } else { "Stage File" },
                                                cx,
                                                move |app| {
                                                    if staged_bin {
                                                        app.action(
                                                            "Unstage file",
                                                            &["restore", "--staged", "--", &bin_path_stage],
                                                        );
                                                    } else {
                                                        app.action("Stage file", &["add", "--", &bin_path_stage]);
                                                    }
                                                },
                                            )
                                            .text_color(rgb(GREEN))
                                        },
                                        false,
                                    ))
                                }),
                        ),
                )
                .into_any_element()
        } else if self.file.ends_with('/')
            || (self.real()
                && !self.repo.submodules.iter().any(|s| s == &self.file)
                && std::path::Path::new(&self.repo.root)
                    .join(self.file.trim_end_matches('/'))
                    .is_dir())
        {
            let dir_rel = self.file.trim_end_matches('/').to_string();
            let dir_display = format!("{dir_rel}/");
            let is_empty_dir = self.real() && git::is_empty_dir_path(&self.repo.root, &dir_rel);
            let dir_for_stage = dir_display.clone();
            let dir_for_keep = dir_display.clone();
            let dir_for_finder = dir_rel.clone();
            let dir_for_delete = dir_display.clone();
            div()
                .id("empty-dir-scroll")
                .flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    column()
                        .max_w(px(540.))
                        .items_center()
                        .gap_3()
                        .p_6()
                        .rounded_lg()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(icons::icon("icons/folder.svg", 30., TEAL))
                        .child(
                            label(
                                if is_empty_dir {
                                    "Empty Directory"
                                } else {
                                    "Directory"
                                },
                                TEXT,
                            )
                            .text_size(crate::tpx(15.)),
                        )
                        .child(
                            label(dir_display, TEAL)
                                .font_family(crate::code_font())
                                .text_size(crate::tpx(12.5)),
                        )
                        .child(
                            label(
                                if is_empty_dir {
                                    "Git tracks file contents rather than empty folders. Add a .gitkeep placeholder file to stage and track this directory in Git."
                                } else {
                                    "This path is a directory in the working tree."
                                },
                                MUTED,
                            )
                            .text_size(crate::tpx(12.)),
                        )
                        .child(
                            row()
                                .gap_2()
                                .pt_1()
                                .flex_wrap()
                                .justify_center()
                                .when(is_empty_dir, |r| {
                                    r.child(outlined(
                                        simple(
                                            "dir-stage-gitkeep",
                                            "Add .gitkeep & Stage",
                                            cx,
                                            move |app| {
                                                app.create_gitkeep_in_dir(&dir_for_stage, true);
                                            },
                                        )
                                        .text_color(rgb(GREEN)),
                                        false,
                                    ))
                                    .child(outlined(
                                        simple(
                                            "dir-create-gitkeep",
                                            "Create .gitkeep",
                                            cx,
                                            move |app| {
                                                app.create_gitkeep_in_dir(&dir_for_keep, false);
                                            },
                                        ),
                                        false,
                                    ))
                                })
                                .child(outlined(
                                    button(
                                        "dir-show-finder",
                                        crate::platform::REVEAL_LABEL,
                                        cx,
                                        move |app, _, cx| {
                                            let full = std::path::Path::new(&app.repo.root)
                                                .join(&dir_for_finder);
                                            cx.reveal_path(&full);
                                        },
                                    ),
                                    false,
                                ))
                                .when(is_empty_dir, |r| {
                                    r.child(outlined(
                                        simple(
                                            "dir-delete-empty",
                                            "Delete Empty Directory",
                                            cx,
                                            move |app| {
                                                app.dialog(
                                                    "Discard file changes",
                                                    &dir_for_delete,
                                                );
                                                if let Some(d) = &mut app.dialog {
                                                    d.extra = "untracked".into();
                                                }
                                            },
                                        )
                                        .text_color(rgb(0xe87b7b)),
                                        false,
                                    ))
                                }),
                        ),
                )
                .into_any_element()
        } else {
            let entity = cx.entity();
            let data = data.clone();
            let total_rows = data.rows.len();
            let list_data = data.clone();
            let list_el = gpui::list(self.comparison_list.clone(), move |index, _, cx| {
                entity.update(cx, |app, cx| {
                    let z = app.zoom_scale();
                    let diff_font = app.session.preferences.ui_metrics.diff_font;
                    app.comparison_row(&list_data, index, cx)
                        .w_full()
                        .font_family(crate::code_font())
                        .text_size(px(diff_font * z))
                        .into_any_element()
                })
            })
            .flex_1()
            .h_full()
            .min_h_0();
            let rb_measure = self.diff_ruler_bounds.clone();
            let rb_click = self.diff_ruler_bounds.clone();
            let spans = std::rc::Rc::new(data.ruler_spans.clone());
            let minimap_lines = std::rc::Rc::new(data.minimap_lines.clone());
            let show_minimap = self.session.preferences.show_minimap;
            let ruler_w = if show_minimap { 84. } else { 16. };
            let list_for_ruler = self.comparison_list.clone();
            let overview_ruler = div()
                .id("diff-overview-ruler")
                .relative()
                .w(px(ruler_w))
                .h_full()
                .flex_none()
                .bg(rgb(0x161a22))
                .border_l_1()
                .border_color(rgb(BORDER))
                .cursor_pointer()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let (top_y, bottom_y) = rb_click.get();
                        let mouse_y = f32::from(ev.position.y);
                        let ruler_h = (bottom_y - top_y).max(1.0);
                        let row_h = (app.session.preferences.ui_metrics.diff_line_h
                            * app.zoom_scale())
                        .round()
                        .max(12.0);
                        let visible_rows = (ruler_h / row_h).max(1.0);
                        let count = app.comparison_list.item_count();
                        let count_f = count as f32;
                        let max_top = (count_f - visible_rows).max(0.0);
                        let cur_off = app.comparison_list.logical_scroll_top();
                        let cur_top_f = cur_off.item_ix as f32
                            + (f32::from(cur_off.offset_in_item) / row_h).clamp(0.0, 1.0);
                        let grab_offset = if app.session.preferences.show_minimap {
                            let mm = MinimapLayout::compute(count, visible_rows, cur_top_f, ruler_h);
                            let rel_y = (mouse_y - top_y).clamp(0.0, ruler_h);
                            let cur_lens_top = top_y + mm.lens_top;
                            let cur_lens_bot = top_y + mm.lens_top + mm.lens_h;
                            if mouse_y >= cur_lens_top - 4.0 && mouse_y <= cur_lens_bot + 4.0 {
                                // Store pixel grab offset inside lens for 1:1 dragging
                                rel_y - mm.lens_top
                            } else {
                                let click_row = mm.row_for_rel_y(rel_y);
                                let desired_top =
                                    (click_row - visible_rows * 0.5).clamp(0.0, max_top);
                                let item_ix = (desired_top.floor() as usize)
                                    .min(count.saturating_sub(1));
                                let offset_in_item = px((desired_top - item_ix as f32) * row_h);
                                app.comparison_list.scroll_to(gpui::ListOffset {
                                    item_ix,
                                    offset_in_item,
                                });
                                let next_mm = MinimapLayout::compute(
                                    count,
                                    visible_rows,
                                    desired_top,
                                    ruler_h,
                                );
                                rel_y - next_mm.lens_top
                            }
                        } else {
                            let effective_rows = count_f.max(visible_rows).max(1.0);
                            let scale = ruler_h / effective_rows;
                            let lens_rows = visible_rows.min(count_f.max(1.0));
                            let cur_lens_top = top_y + cur_top_f * scale;
                            let cur_lens_bot = top_y + (cur_top_f + lens_rows) * scale;
                            let click_row = ((mouse_y - top_y) / scale).clamp(0.0, effective_rows);
                            // Allow a small 4px grab margin around the lens for very long files.
                            if mouse_y >= cur_lens_top - 4.0 && mouse_y <= cur_lens_bot + 4.0 {
                                click_row - cur_top_f
                            } else {
                                let desired_top =
                                    (click_row - visible_rows * 0.5).clamp(0.0, max_top);
                                let item_ix = (desired_top.floor() as usize)
                                    .min(count.saturating_sub(1));
                                let offset_in_item = px((desired_top - item_ix as f32) * row_h);
                                app.comparison_list.scroll_to(gpui::ListOffset {
                                    item_ix,
                                    offset_in_item,
                                });
                                click_row - desired_top
                            }
                        };
                        app.dragging_diff_ruler = Some((top_y, bottom_y, grab_offset));
                        cx.notify();
                    }),
                )
                .child(
                    gpui::canvas(
                        move |bounds, _, _| {
                            let top = f32::from(bounds.origin.y);
                            let bot = top + f32::from(bounds.size.height);
                            rb_measure.set((top, bot));
                        },
                        move |bounds, _, window, _| {
                            let x0 = f32::from(bounds.origin.x);
                            let top = f32::from(bounds.origin.y);
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height).max(1.0);
                            let visible_rows_f = (h / code_row_h).max(1.0);
                            let effective_rows = (total_rows as f32).max(visible_rows_f).max(1.0);
                            let inner_x = x0 + 1.5;
                            let inner_w = (w - 3.0).max(2.0);
                            let cur_off = list_for_ruler.logical_scroll_top();
                            let cur_top_f = cur_off.item_ix as f32
                                + (f32::from(cur_off.offset_in_item) / code_row_h).clamp(0.0, 1.0);
                            let mm_layout =
                                MinimapLayout::compute(total_rows, visible_rows_f, cur_top_f, h);

                            // 1. Paint subtle per-span diff background bands & left-edge ticks.
                            for &(start_row, end_row, has_del, has_add) in spans.iter() {
                                if show_minimap {
                                    let raw_y0 =
                                        top + (start_row as f32) * MINIMAP_ROW_PITCH - mm_layout.scroll_y;
                                    let raw_y1 =
                                        top + (end_row as f32) * MINIMAP_ROW_PITCH - mm_layout.scroll_y;
                                    if raw_y1 < top || raw_y0 >= top + h {
                                        continue;
                                    }
                                    let y0 = raw_y0.max(top);
                                    let y1 = raw_y1.min(top + h);
                                    let tick_h = (y1 - y0).max(1.5).min((top + h - y0).max(1.0));
                                    let band_col = if has_del && has_add {
                                        gpui::rgba(0xe5c07b22)
                                    } else if has_del {
                                        gpui::rgba(0xd8566628)
                                    } else {
                                        gpui::rgba(0x39b57a28)
                                    };
                                    window.paint_quad(gpui::fill(
                                        gpui::Bounds::new(
                                            gpui::point(px(x0), px(y0)),
                                            gpui::size(px(w), px(tick_h)),
                                        ),
                                        band_col,
                                    ));
                                    let edge_w = 3.0;
                                    if has_del && has_add {
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(x0 + 1.0), px(y0)),
                                                gpui::size(px(edge_w * 0.5), px(tick_h)),
                                            ),
                                            rgb(0xd85666),
                                        ));
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(x0 + 1.0 + edge_w * 0.5), px(y0)),
                                                gpui::size(px(edge_w * 0.5), px(tick_h)),
                                            ),
                                            rgb(0x39b57a),
                                        ));
                                    } else {
                                        let col = if has_del { 0xd85666 } else { 0x39b57a };
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(x0 + 1.0), px(y0)),
                                                gpui::size(px(edge_w), px(tick_h)),
                                            ),
                                            rgb(col),
                                        ));
                                    }
                                } else {
                                    let y0 = top + (start_row as f32 / effective_rows) * h;
                                    let raw_h = ((end_row - start_row) as f32 / effective_rows) * h;
                                    let tick_h = if end_row - start_row == 1 {
                                        (raw_h - 0.5).clamp(1.5, code_row_h.max(2.0))
                                    } else {
                                        (raw_h - 0.5).max(2.0)
                                    }
                                    .min((top + h - y0).max(1.0));
                                    if has_del && has_add {
                                        let half_w = inner_w * 0.5;
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(inner_x), px(y0)),
                                                gpui::size(px(half_w), px(tick_h)),
                                            ),
                                            rgb(0xd85666),
                                        ));
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(inner_x + half_w), px(y0)),
                                                gpui::size(px(half_w), px(tick_h)),
                                            ),
                                            rgb(0x39b57a),
                                        ));
                                    } else {
                                        let col = if has_del { 0xd85666 } else { 0x39b57a };
                                        window.paint_quad(gpui::fill(
                                            gpui::Bounds::new(
                                                gpui::point(px(inner_x), px(y0)),
                                                gpui::size(px(inner_w), px(tick_h)),
                                            ),
                                            rgb(col),
                                        ));
                                    }
                                }
                            }

                            // 1b. Paint fixed-pitch (1px line + 1px gap) syntax-highlighted minimap bars.
                            if show_minimap {
                                paint_minimap_bars(
                                    window,
                                    x0,
                                    top,
                                    w,
                                    h,
                                    &minimap_lines,
                                    &mm_layout,
                                );
                            }

                            // 2. Paint high-contrast visible range lens.
                            let (lens_top, lens_bot, lens_h) = if show_minimap {
                                let lt = (top + mm_layout.lens_top).clamp(top, top + h);
                                let lb = (lt + mm_layout.lens_h).clamp(lt, top + h);
                                (lt, lb, (lb - lt).max(4.0))
                            } else {
                                let scale = h / effective_rows;
                                let lens_rows = if total_rows > 0 {
                                    visible_rows_f.min(total_rows as f32)
                                } else {
                                    visible_rows_f
                                };
                                let lt = (top + cur_top_f * scale).clamp(top, top + h);
                                let lb = (top + (cur_top_f + lens_rows) * scale).clamp(lt, top + h);
                                (lt, lb, (lb - lt).max(2.0))
                            };

                            if total_rows as f32 > visible_rows_f {
                                if lens_top > top + 0.5 {
                                    window.paint_quad(gpui::fill(
                                        gpui::Bounds::new(
                                            gpui::point(px(x0), px(top)),
                                            gpui::size(px(w), px(lens_top - top)),
                                        ),
                                        gpui::rgba(0x0a0d127a),
                                    ));
                                }
                                if lens_bot < top + h - 0.5 {
                                    window.paint_quad(gpui::fill(
                                        gpui::Bounds::new(
                                            gpui::point(px(x0), px(lens_bot)),
                                            gpui::size(px(w), px((top + h) - lens_bot)),
                                        ),
                                        gpui::rgba(0x0a0d127a),
                                    ));
                                }
                            }

                            let lens_bounds = gpui::Bounds::new(
                                gpui::point(px(x0), px(lens_top)),
                                gpui::size(px(w), px(lens_h)),
                            );
                            window.paint_quad(gpui::quad(
                                lens_bounds,
                                px(2.),
                                gpui::rgba(0x88b4ff2e),
                                gpui::Edges::all(px(1.5)),
                                rgb(0x7aa8f8),
                                gpui::BorderStyle::Solid,
                            ));
                        },
                    )
                    .size_full(),
                );
            div()
                .flex()
                .flex_row()
                .flex_1()
                .h_full()
                .min_h_0()
                .min_w_0()
                .child(list_el)
                .child(overview_ruler)
                .into_any_element()
        };
        let history_sidebar = self.file_history_state.as_ref().map(|hist| {
            let selected_idx = hist.selected_idx;
            column()
                .id("file-history-list")
                .w(px(290.))
                .flex_none()
                .h_full()
                .bg(rgb(PANEL))
                .border_r_1()
                .border_color(rgb(BORDER))
                .overflow_y_scroll()
                .children(hist.entries.iter().enumerate().map(|(idx, entry)| {
                    let is_sel = idx == selected_idx;
                    row()
                        .id(("fh-commit", idx))
                        .px_3()
                        .py_2()
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(if is_sel { SELECTED } else { PANEL }))
                        .hover(|s| s.bg(rgb(SELECTED)))
                        .cursor_pointer()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |app, _, _, cx| {
                                app.select_file_history_commit(idx);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .size(px(22.))
                                .rounded_full()
                                .overflow_hidden()
                                .flex_none()
                                .bg(rgb(0xf0f2f5))
                                .child(identicon_avatar(&entry.author, 22., true)),
                        )
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            label(entry.subject.clone(), TEXT)
                                                .flex_1()
                                                .text_size(crate::tpx(12.))
                                                .overflow_hidden()
                                                .whitespace_nowrap(),
                                        )
                                        .child(
                                            label(entry.short_sha.clone(), MUTED)
                                                .flex_none()
                                                .font_family(crate::code_font())
                                                .text_size(crate::tpx(11.)),
                                        ),
                                )
                                .child(
                                    label(
                                        format!("{} by {}", entry.date, entry.author),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.))
                                    .overflow_hidden()
                                    .whitespace_nowrap(),
                                ),
                        )
                }))
        });
        let is_conflicted_file = self.selected.is_none()
            && self.selected_stash.is_none()
            && self.file_history_state.is_none()
            && self
                .repo
                .files
                .iter()
                .any(|f| f.path == self.file && f.is_conflicted());
        let (hdr_badge, hdr_badge_color) = if self.file_history_state.is_some() {
            ("", TEXT)
        } else if is_conflicted_file {
            ("!", 0xf59e0b)
        } else {
            let status_char = self
                .commit_file_statuses
                .get(&self.file)
                .copied()
                .or_else(|| {
                    self.repo
                        .files
                        .iter()
                        .find(|f| f.path == self.file)
                        .map(|f| if self.staged_diff { f.index } else { f.work })
                })
                .unwrap_or('M');
            match status_char {
                '?' | 'A' => ("+", GREEN),
                'D' => ("−", 0xe87b7b),
                'R' | 'C' => ("→", TEAL),
                _ => ("✎", 0xe0b25c),
            }
        };
        let is_editing_file = self
            .file_editor
            .as_ref()
            .is_some_and(|e| e.path == self.file);
        let editor_dirty = self
            .file_editor
            .as_ref()
            .is_some_and(|e| e.path == self.file && e.dirty);
        let header_bar = row()
            .h(px(36.))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(BORDER))
            .px_3()
            .gap_2()
            .when(!hdr_badge.is_empty(), |hdr| {
                hdr.child(label(hdr_badge, hdr_badge_color))
            })
            .child(label(
                if self.file_history_state.is_some() {
                    format!("File History: {}", self.file)
                } else {
                    self.file.clone()
                },
                TEXT,
            ))
            .when(editor_dirty, |hdr| {
                hdr.child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded_sm()
                        .bg(rgb(0x3b2f17))
                        .text_size(crate::tpx(10.5))
                        .text_color(rgb(0xf59e0b))
                        .child("● Unsaved"),
                )
            })
            .child(spacer())
            .when(self.real(), |header| {
                let is_wip_file = self.selected.is_none()
                    && self.selected_stash.is_none()
                    && self.file_history_state.is_none();
                let staged_now = self.staged_diff;
                let file_for_stage = self.file.clone();
                let file_for_edit = self.file.clone();
                let can_edit_in_app = is_wip_file
                    && !is_conflicted_file
                    && self.binary_file.is_none()
                    && std::path::Path::new(&self.repo.root)
                        .join(&self.file)
                        .is_file();
                header
                    .when(is_editing_file, |hdr| {
                        hdr.child(outlined(
                            simple("editor-find-btn", "Find / Replace", cx, |app| {
                                app.open_editor_find(true);
                            })
                            .text_size(crate::tpx(11.5)),
                            false,
                        ))
                        .child(
                            simple("editor-save-btn", "Save (Cmd+S)", cx, |app| {
                                app.save_file_editor();
                            })
                            .bg(rgb(if editor_dirty { 0x1f6f4a } else { 0x263240 }))
                            .text_color(rgb(if editor_dirty { 0xffffff } else { MUTED }))
                            .px_2p5()
                            .py(px(2.))
                            .rounded_sm()
                            .text_size(crate::tpx(11.5)),
                        )
                        .when(editor_dirty, |hdr| {
                            hdr.child(outlined(
                                simple("editor-revert-btn", "Revert", cx, |app| {
                                    app.revert_file_editor();
                                })
                                .text_size(crate::tpx(11.5)),
                                false,
                            ))
                        })
                        .child(outlined(
                            simple("editor-done-btn", "View Diff", cx, |app| {
                                app.close_file_editor();
                            })
                            .text_size(crate::tpx(11.5)),
                            false,
                        ))
                    })
                    .when(!is_editing_file && can_edit_in_app, |hdr| {
                        hdr.child(outlined(
                            simple("diff-hdr-edit-file", "Edit File", cx, move |app| {
                                app.open_file_editor(file_for_edit.clone());
                            })
                            .text_color(rgb(TEAL))
                            .text_size(crate::tpx(11.5)),
                            false,
                        ))
                    })
                    .when(is_wip_file && !is_editing_file, |hdr| {
                        hdr.child(outlined(
                            if is_conflicted_file {
                                simple(
                                    "diff-hdr-resolve-conflict",
                                    "Resolve Conflict",
                                    cx,
                                    move |app| app.resolve_file(file_for_stage.clone()),
                                )
                                .text_color(rgb(0xf59e0b))
                            } else {
                                simple(
                                    "diff-hdr-stage-file",
                                    if staged_now {
                                        "Unstage File"
                                    } else {
                                        "Stage File"
                                    },
                                    cx,
                                    move |app| {
                                        if staged_now {
                                            app.action(
                                                "Unstage file",
                                                &["reset", "HEAD", "--", &file_for_stage],
                                            );
                                        } else {
                                            app.stage_file_or_empty_dir(&file_for_stage);
                                        }
                                    },
                                )
                                .text_color(rgb(if staged_now { 0xe0b25c } else { GREEN }))
                            },
                            false,
                        ))
                    })
                    .child(button(
                        "copy-file-path",
                        "Copy Path",
                        cx,
                        |app, _, cx| {
                            let path = std::path::Path::new(&app.repo.root).join(&app.file);
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                path.to_string_lossy().into_owned(),
                            ));
                            app.notice = "File path copied".into();
                            app.error = false;
                        },
                    ))
                    .when(
                        std::path::Path::new(&self.repo.root)
                            .join(&self.file)
                            .exists(),
                        |header| {
                            header.child(button(
                                "reveal-file",
                                crate::platform::REVEAL_LABEL,
                                cx,
                                |app, _, cx| {
                                    let path = std::path::Path::new(&app.repo.root).join(&app.file);
                                    cx.reveal_path(&path);
                                },
                            ))
                        },
                    )
                    .when_some(
                        self.active_file_revision()
                            .filter(|_| self.selected_stash.is_none())
                            .map(str::to_string),
                        |header, rev| {
                            let file_path = self.file.clone();
                            header.child(outlined(
                                simple("restore-file-ver", "Restore Version", cx, move |app| {
                                    app.dialog("Restore file version", &file_path);
                                    if let Some(d) = &mut app.dialog {
                                        d.extra = rev.clone();
                                    }
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                        },
                    )
            })
            .child(label(
                if self.binary_file.is_some() {
                    "BINARY"
                } else {
                    "UTF-8"
                },
                MUTED,
            ))
            .child(simple("close-file", "×", cx, |app| {
                if app.file_history_state.is_some() {
                    app.open_file_history();
                } else {
                    app.file.clear();
                    app.file_editor = None;
                    app.blame_lines = None;
                    app.file_view = false;
                    app.binary_file = None;
                    app.comparison_data = None;
                    app.whitespace_diff = None;
                    if matches!(
                        app.editing,
                        Some(
                            Field::FileEditor
                                | Field::EditorFind
                                | Field::EditorReplace
                                | Field::DiffSearch
                        )
                    ) {
                        app.editing = None;
                    }
                }
            }));

        if let Some(editor) = self.file_editor.as_ref().filter(|e| e.path == self.file) {
            let line_count = editor.text.split('\n').count().max(1);
            let char_count = editor.text.chars().count();
            let eol_label = if editor.eol == "\r\n" { "CRLF" } else { "LF" };
            let lang_label = syntax::language_label(&editor.path);
            let cur = editor.text.floor_char_boundary(self.cursor.min(editor.text.len()));
            let anc = editor
                .text
                .floor_char_boundary(self.selection_anchor.min(editor.text.len()));
            let cur_line = editor.text[..cur].bytes().filter(|&b| b == b'\n').count() + 1;
            let line_start = editor.text[..cur].rfind('\n').map_or(0, |i| i + 1);
            let cur_col = editor.text[line_start..cur].chars().count() + 1;
            let sel_chars = if self.editing == Some(Field::FileEditor) && cur != anc {
                editor.text[cur.min(anc)..cur.max(anc)].chars().count()
            } else {
                0
            };
            let gutter_digits = line_count.to_string().len().max(4);
            let editor_font = self.session.preferences.ui_metrics.editor_font;
            let gutter_w = ((gutter_digits as f32) * (editor_font * 0.67)
                + self.session.preferences.ui_metrics.editor_gutter_pad)
                .max(44.0);
            let gutter_text: String = (1..=line_count)
                .map(|n| format!("{n:>gutter_digits$}"))
                .collect::<Vec<_>>()
                .join("\n");
            let current_match_range = editor
                .find_current
                .and_then(|idx| editor.find_matches.get(idx).cloned());
            let match_status = if editor.find_query.is_empty() {
                String::new()
            } else if editor.find_matches.is_empty() {
                "No matches".to_string()
            } else {
                format!(
                    "{} / {}",
                    editor.find_current.map_or(1, |i| i + 1),
                    editor.find_matches.len()
                )
            };
            let find_bar = editor.find_open.then(|| {
                let case_on = editor.find_case_sensitive;
                let replace_open = editor.replace_open;
                let has_matches = !editor.find_matches.is_empty();
                column()
                    .w_full()
                    .flex_shrink_0()
                    .bg(rgb(0x1f242e))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .px_3()
                    .py_1p5()
                    .gap_1p5()
                    .child(
                        row()
                            .w_full()
                            .gap_1p5()
                            .items_center()
                            .child(
                                simple(
                                    "editor-toggle-replace",
                                    if replace_open { "▾" } else { "▸" },
                                    cx,
                                    |app| {
                                        if let Some(ed) = app.file_editor.as_mut() {
                                            ed.replace_open = !ed.replace_open;
                                        }
                                    },
                                )
                                .px_1()
                                .text_color(rgb(MUTED)),
                            )
                            .child(label("Find", MUTED).w(px(52.)).text_size(crate::tpx(11.5)))
                            .child(
                                div()
                                    .w(px(240.))
                                    .child(self.input(
                                        Field::EditorFind,
                                        "Find in file…",
                                        &editor.find_query,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .id("editor-find-case")
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(if case_on { TEAL } else { 0x3b4252 }))
                                    .bg(rgb(if case_on { 0x1a3840 } else { 0x181c24 }))
                                    .text_size(crate::tpx(11.))
                                    .text_color(rgb(if case_on { TEAL } else { MUTED }))
                                    .cursor_pointer()
                                    .child("Aa")
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|app, _, _, cx| {
                                            if let Some(ed) = app.file_editor.as_mut() {
                                                ed.find_case_sensitive = !ed.find_case_sensitive;
                                                ed.recompute_matches(0);
                                            }
                                            app.editor_reveal_cursor.set(true);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(outlined(
                                simple("editor-find-prev", "↑", cx, |app| {
                                    app.jump_editor_match(false);
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                            .child(outlined(
                                simple("editor-find-next", "↓", cx, |app| {
                                    app.jump_editor_match(true);
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                            .when(!match_status.is_empty(), |r| {
                                r.child(
                                    label(
                                        match_status.clone(),
                                        if has_matches { TEXT } else { 0xe87b7b },
                                    )
                                    .text_size(crate::tpx(11.)),
                                )
                            })
                            .child(spacer())
                            .child(simple("editor-find-close", "✕", cx, |app| {
                                app.close_editor_find();
                            })),
                    )
                    .when(replace_open, |col| {
                        col.child(
                            row()
                                .w_full()
                                .gap_1p5()
                                .items_center()
                                .child(div().w(px(20.)).flex_shrink_0())
                                .child(label("Replace", MUTED).w(px(52.)).text_size(crate::tpx(11.5)))
                                .child(
                                    div().w(px(240.)).child(self.input(
                                        Field::EditorReplace,
                                        "Replace with…",
                                        &editor.replace_query,
                                        cx,
                                    )),
                                )
                                .child(outlined(
                                    simple("editor-replace-one", "Replace", cx, |app| {
                                        app.replace_current_editor_match();
                                    })
                                    .text_size(crate::tpx(11.)),
                                    false,
                                ))
                                .child(outlined(
                                    simple("editor-replace-all", "Replace All", cx, |app| {
                                        app.replace_all_editor_matches();
                                    })
                                    .text_size(crate::tpx(11.)),
                                    false,
                                )),
                        )
                    })
            });
            return row().flex_1().min_w_0().h_full().child(
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(header_bar)
                    .when_some(find_bar, |col, bar| col.child(bar))
                    .child(
                        div()
                            .id("in-app-file-editor-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .bg(rgb(BACKGROUND))
                            .overflow_y_scroll()
                            .track_scroll(&self.editor_vscroll)
                            .on_scroll_wheel(cx.listener(|app, ev: &gpui::ScrollWheelEvent, _, cx| {
                                let (dx, dy) = match ev.delta {
                                    gpui::ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                                    gpui::ScrollDelta::Lines(l) => (l.x * 24., l.y * 24.),
                                };
                                // Pinned directional scrolling: lock each scroll gesture to a single axis
                                let horizontal = ev.modifiers.shift || dx.abs() > dy.abs() * 1.15;
                                if horizontal {
                                    let delta_x = if ev.modifiers.shift && dx.abs() < 0.01 {
                                        dy
                                    } else {
                                        dx
                                    };
                                    let mut off = app.editor_hscroll.offset();
                                    let max = app.editor_hscroll.max_offset();
                                    off.x = (off.x + px(delta_x)).clamp(-max.width, px(0.));
                                    app.editor_hscroll.set_offset(off);
                                } else {
                                    let mut off = app.editor_vscroll.offset();
                                    let max = app.editor_vscroll.max_offset();
                                    off.y = (off.y + px(dy)).clamp(-max.height, px(0.));
                                    app.editor_vscroll.set_offset(off);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .child(
                                row()
                                    .w_full()
                                    .min_h_full()
                                    .items_start()
                                    .font_family(crate::code_font())
                                    .text_size(crate::tpx(editor_font))
                                    .child(
                                        div()
                                            .w(px(gutter_w))
                                            .flex_shrink_0()
                                            .py_2()
                                            .px_2()
                                            .bg(rgb(0x161920))
                                            .border_r_1()
                                            .border_color(rgb(BORDER))
                                            .text_color(rgb(0x5b6475))
                                            .whitespace_nowrap()
                                            .child(gutter_text),
                                    )
                                    .child(
                                        div()
                                            .id("in-app-file-editor-hscroll")
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_x_scroll()
                                            .track_scroll(&self.editor_hscroll)
                                            .p_2()
                                            .child(self.code_editor_input(
                                                Field::FileEditor,
                                                &editor.path,
                                                "File contents…",
                                                &editor.text,
                                                Some(&editor.highlights),
                                                &editor.find_matches,
                                                current_match_range,
                                                Some(self.editor_vscroll.clone()),
                                                Some(self.editor_hscroll.clone()),
                                                self.editor_reveal_cursor.clone(),
                                                cx,
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .h(px(26.))
                            .flex_shrink_0()
                            .px_3()
                            .gap_3()
                            .items_center()
                            .bg(rgb(HEADER))
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .text_size(crate::tpx(11.))
                            .child(label("IN-APP EDITOR", TEAL).font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(label(lang_label, 0x89b4fa))
                            .child(label(
                                if sel_chars > 0 {
                                    format!("Ln {cur_line}, Col {cur_col} ({sel_chars} selected)")
                                } else {
                                    format!("Ln {cur_line}, Col {cur_col}")
                                },
                                TEXT,
                            ))
                            .child(label(format!("{line_count} lines · {char_count} chars"), MUTED))
                            .child(label(eol_label, MUTED))
                            .child(spacer())
                            .child(label(
                                "Cmd+F Find · Cmd+H Replace · Cmd+G Next · Cmd+Z Undo · Cmd+S Save",
                                MUTED,
                            )),
                    ),
            );
        }

        row()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(header_bar)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .min_w_0()
                            .when_some(history_sidebar, |r, sb| r.child(sb))
                            .child(
                                column()
                                    .flex_1()
                                    .h_full()
                                    .min_w_0()
                                    .min_h_0()
                                    .child(toolbar)
                                    .when(self.diff_search_open, |col| {
                                        let q = self.diff_search.trim().to_lowercase();
                                        let match_total = if q.is_empty() {
                                            0
                                        } else if let Some(Ok(lines)) = &self.blame_lines {
                                            lines
                                                .iter()
                                                .filter(|bl| {
                                                    bl.text.to_lowercase().contains(&q)
                                                        || bl.summary.to_lowercase().contains(&q)
                                                        || bl.author.to_lowercase().contains(&q)
                                                })
                                                .count()
                                        } else if self.file_view {
                                            self.file_contents
                                                .as_ref()
                                                .and_then(|r| r.as_ref().ok())
                                                .map(|t| {
                                                    t.lines()
                                                        .filter(|l| l.to_lowercase().contains(&q))
                                                        .count()
                                                })
                                                .unwrap_or(0)
                                        } else {
                                            data.rows
                                                .iter()
                                                .filter(|(old, new)| {
                                                    old.as_ref().is_some_and(|(_, t, _)| {
                                                        t.to_lowercase().contains(&q)
                                                    }) || new.as_ref().is_some_and(|(_, t, _)| {
                                                        t.to_lowercase().contains(&q)
                                                    })
                                                })
                                                .count()
                                        };
                                        col.child(
                                            row()
                                                .h(px(32.))
                                                .flex_shrink_0()
                                                .px_3()
                                                .gap_2()
                                                .bg(rgb(PANEL))
                                                .border_b_1()
                                                .border_color(rgb(BORDER))
                                                .child(
                                                    self.input(
                                                        Field::DiffSearch,
                                                        "Find in diff…",
                                                        &self.diff_search,
                                                        cx,
                                                    )
                                                    .w(px(260.)),
                                                )
                                                .child(
                                                    label(
                                                        if q.is_empty() {
                                                            String::new()
                                                        } else {
                                                            format!("{match_total} matches")
                                                        },
                                                        MUTED,
                                                    )
                                                    .text_size(crate::tpx(11.)),
                                                )
                                                .child(outlined(
                                                    simple("diff-find-prev", "↑", cx, |app| {
                                                        app.jump_diff_search(false);
                                                    })
                                                    .text_size(crate::tpx(11.)),
                                                    false,
                                                ))
                                                .child(outlined(
                                                    simple("diff-find-next", "↓", cx, |app| {
                                                        app.jump_diff_search(true);
                                                    })
                                                    .text_size(crate::tpx(11.)),
                                                    false,
                                                ))
                                                .child(spacer())
                                                .child(
                                                    simple("diff-find-close", "×", cx, |app| {
                                                        app.diff_search_open = false;
                                                        app.diff_search.clear();
                                                        app.diff_search_match = None;
                                                        if app.editing == Some(Field::DiffSearch) {
                                                            app.editing = None;
                                                        }
                                                    })
                                                    .text_color(rgb(MUTED)),
                                                ),
                                        )
                                    })
                                    .child({
                                        let tab_sz = self.session.preferences.tab_size;
                                        let max_chars = if let Some(Ok(lines)) = &self.blame_lines {
                                            lines
                                                .iter()
                                                .map(|b| syntax::expand_tabs(&b.text, tab_sz).chars().count())
                                                .max()
                                                .unwrap_or(0)
                                        } else if self.file_view {
                                            self.file_contents
                                                .as_ref()
                                                .and_then(|r| r.as_ref().ok())
                                                .map(|t| {
                                                    t.lines()
                                                        .map(|l| syntax::expand_tabs(l, tab_sz).chars().count())
                                                        .max()
                                                        .unwrap_or(0)
                                                })
                                                .unwrap_or(0)
                                        } else {
                                            data.max_line_chars
                                        };
                                        let char_w = 8.0 * code_zoom;
                                        let visible_code_w = if self.blame_lines.is_some() {
                                            420.0
                                        } else if !self.file_view && layout != DiffLayout::Inline {
                                            320.0
                                        } else {
                                            680.0
                                        };
                                        let content_px = max_chars as f32 * char_w + 48.0;
                                        let max_hscroll = if wrap || self.binary_file.is_some() {
                                            0.0
                                        } else {
                                            (content_px - visible_code_w).max(0.0)
                                        };
                                        let cur_hscroll = self.diff_hscroll.clamp(0.0, max_hscroll);
                                        let track_w = 560.0_f32;
                                        let thumb_frac = if content_px > 0.0 {
                                            (visible_code_w / content_px).clamp(0.12, 0.92)
                                        } else {
                                            1.0
                                        };
                                        let thumb_w = (track_w * thumb_frac).max(36.0);
                                        let travel = (track_w - thumb_w).max(1.0);
                                        let thumb_left = if max_hscroll > 0.0 {
                                            (cur_hscroll / max_hscroll) * travel
                                        } else {
                                            0.0
                                        };
                                        let scroll_entity = cx.entity();
                                        column()
                                            .id("diff-scroll-container")
                                            .relative()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .pt_2()
                                            .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                                                if !*hovered
                                                    && (app.hovered_diff_line.take().is_some()
                                                        | app.hovered_diff_line_btn.take().is_some())
                                                {
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                gpui::canvas(
                                                    |_, _, _| (),
                                                    move |bounds, _, window, _| {
                                                        let entity = scroll_entity.clone();
                                                        window.on_mouse_event(
                                                            move |ev: &gpui::ScrollWheelEvent, phase, window, cx| {
                                                                if phase != gpui::DispatchPhase::Capture
                                                                    || !bounds.contains(&ev.position)
                                                                {
                                                                    return;
                                                                }
                                                                let stop = entity.update(cx, |app, cx| {
                                                                    // Capture runs before the modal/popup receives the wheel event.
                                                                    if app.modal_focus.is_focused(window)
                                                                        || app.has_focused_popup()
                                                                        || app.ui_tuner_contains(ev.position)
                                                                    {
                                                                        return false;
                                                                    }
                                                                    let is_diff_list = !app.file_view
                                                                        && app.blame_lines.is_none()
                                                                        && app.file_inspection.is_none()
                                                                        && app.binary_file.is_none();
                                                                    let (raw_dx, raw_dy) = match ev.delta {
                                                                        gpui::ScrollDelta::Pixels(p) => {
                                                                            (f32::from(p.x), f32::from(p.y))
                                                                        }
                                                                        gpui::ScrollDelta::Lines(l) => {
                                                                            (l.x * 28.0, l.y * 28.0)
                                                                        }
                                                                    };
                                                                    if ev.modifiers.shift {
                                                                        if !app.session.preferences.word_wrap
                                                                            && max_hscroll > 0.0
                                                                        {
                                                                            let dx = if raw_dx.abs() > 0.01 {
                                                                                raw_dx
                                                                            } else {
                                                                                raw_dy
                                                                            };
                                                                            if dx.abs() > 0.01 {
                                                                                app.diff_hscroll =
                                                                                    (app.diff_hscroll - dx)
                                                                                        .clamp(0.0, max_hscroll);
                                                                                cx.notify();
                                                                            }
                                                                            return true;
                                                                        }
                                                                        return false;
                                                                    }
                                                                    let now = std::time::Instant::now();
                                                                    if matches!(ev.touch_phase, gpui::TouchPhase::Started)
                                                                        || app.diff_scroll_axis.is_some_and(|(_, t)| {
                                                                            now.duration_since(t)
                                                                                > Duration::from_millis(180)
                                                                        })
                                                                    {
                                                                        app.diff_scroll_axis = None;
                                                                    }
                                                                    let can_hscroll = !app.session.preferences.word_wrap
                                                                        && max_hscroll > 0.0;
                                                                    let locked_horiz = if !can_hscroll {
                                                                        false
                                                                    } else {
                                                                        match app.diff_scroll_axis {
                                                                            Some((is_h, _)) => {
                                                                                app.diff_scroll_axis = Some((is_h, now));
                                                                                is_h
                                                                            }
                                                                            None => {
                                                                                if raw_dx.abs() < 0.5 && raw_dy.abs() < 0.5
                                                                                {
                                                                                    return false;
                                                                                }
                                                                                let is_h =
                                                                                    raw_dx.abs() > raw_dy.abs() * 1.15;
                                                                                app.diff_scroll_axis = Some((is_h, now));
                                                                                is_h
                                                                            }
                                                                        }
                                                                    };
                                                                    if matches!(ev.touch_phase, gpui::TouchPhase::Ended) {
                                                                        app.diff_scroll_axis = None;
                                                                    }
                                                                    if locked_horiz {
                                                                        if raw_dx.abs() > 0.01 {
                                                                            app.diff_hscroll =
                                                                                (app.diff_hscroll - raw_dx)
                                                                                    .clamp(0.0, max_hscroll);
                                                                            cx.notify();
                                                                        }
                                                                        true
                                                                    } else if is_diff_list && raw_dy.abs() > 0.01 {
                                                                        let count = app.comparison_list.item_count();
                                                                        if count > 0 {
                                                                            let row_h = (app
                                                                                .session
                                                                                .preferences
                                                                                .ui_metrics
                                                                                .diff_line_h
                                                                                * app.zoom_scale())
                                                                            .round()
                                                                            .max(12.0);
                                                                            let (_, r_bot) = app.diff_ruler_bounds.get();
                                                                            let (r_top, _) = app.diff_ruler_bounds.get();
                                                                            let vp_h = (r_bot - r_top).max(row_h);
                                                                            let max_px =
                                                                                (count as f32 * row_h - vp_h).max(0.0);
                                                                            let cur =
                                                                                app.comparison_list.logical_scroll_top();
                                                                            let cur_px = cur.item_ix as f32 * row_h
                                                                                + f32::from(cur.offset_in_item);
                                                                            let new_px =
                                                                                (cur_px - raw_dy).clamp(0.0, max_px);
                                                                            let item_ix = ((new_px / row_h).floor()
                                                                                as usize)
                                                                                .min(count - 1);
                                                                            let offset_in_item =
                                                                                px(new_px - item_ix as f32 * row_h);
                                                                            app.comparison_list.scroll_to(
                                                                                gpui::ListOffset {
                                                                                    item_ix,
                                                                                    offset_in_item,
                                                                                },
                                                                            );
                                                                            cx.notify();
                                                                        }
                                                                        true
                                                                    } else {
                                                                        false
                                                                    }
                                                                });
                                                                if stop {
                                                                    cx.stop_propagation();
                                                                }
                                                            },
                                                        );
                                                    },
                                                )
                                                .absolute()
                                                .inset_0(),
                                            )
                                            .child(content)
                                            .when(max_hscroll > 0.0, |col| {
                                                col.child(
                                                    row()
                                                        .id("diff-hscroll-bar")
                                                        .h(px(12.))
                                                        .w_full()
                                                        .flex_shrink_0()
                                                        .px_2()
                                                        .bg(rgb(0x1a1e27))
                                                        .border_t_1()
                                                        .border_color(rgb(BORDER))
                                                        .child(
                                                            div()
                                                                .relative()
                                                                .w(px(track_w))
                                                                .h(px(8.))
                                                                .rounded_full()
                                                                .bg(rgb(0x232834))
                                                                .cursor_pointer()
                                                                .child(
                                                                    div()
                                                                        .id("diff-hscroll-thumb")
                                                                        .absolute()
                                                                        .top_0()
                                                                        .left(px(thumb_left))
                                                                        .w(px(thumb_w))
                                                                        .h(px(8.))
                                                                        .rounded_full()
                                                                        .bg(rgb(0x4c566a))
                                                                        .hover(|s| s.bg(rgb(0x6b7a94)))
                                                                        .on_mouse_down(
                                                                            gpui::MouseButton::Left,
                                                                            cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                                                cx.stop_propagation();
                                                                                app.dragging_diff_hscroll = Some((
                                                                                    f32::from(ev.position.x),
                                                                                    cur_hscroll,
                                                                                    max_hscroll,
                                                                                ));
                                                                                cx.notify();
                                                                            }),
                                                                        ),
                                                                ),
                                                        ),
                                                )
                                            })
                                    }),
                            ),
                    ),
            )
    }

    pub(super) fn comparison_row(&self, data: &ComparisonData, index: usize, cx: &Context<Self>) -> Div {
        let layout = self.session.diff_layout;
        let hunk_stageable = self.real()
            && self.selected.is_none()
            && self.selected_stash.is_none()
            && self.file_history_state.is_none()
            && !self.session.ignore_whitespace
            && !self.repo.files.iter().any(|f| f.path == self.file && f.is_conflicted());
        let reverse = self.staged_diff;
        let line_actionable = hunk_stageable;
        let (old, new) = &data.rows[index];
        if layout == DiffLayout::Hunks && old.is_none() && new.is_none() {
            let hunk = data
                .hunks
                .partition_point(|start| *start <= index)
                .saturating_sub(1);
            let action = if reverse {
                "Unstage Hunk"
            } else {
                "Stage Hunk"
            };
            let header_text = data
                .hunk_headers
                .get(hunk)
                .cloned()
                .unwrap_or_else(|| format!("Hunk {}", hunk + 1));
            let commit_revertable = self.real()
                && !hunk_stageable
                && !self.session.ignore_whitespace
                && (self.selected.is_some() || self.file_history_state.is_some());
            let z = self.zoom_scale();
            let row_h = (self.session.preferences.ui_metrics.diff_line_h * z)
                .round()
                .max(12.0);
            let btn_h = (row_h - 3.0).max(14.0);
            return row()
                .h(px(row_h))
                .flex_shrink_0()
                .px_3()
                .gap_1p5()
                .bg(rgb(SELECTED))
                .child(label(header_text, MUTED).text_size(px(11.0 * z)).flex_1())
                .when(commit_revertable, |row| {
                    row.child(outlined(
                        simple(("revert-hunk", hunk), "Revert Hunk", cx, move |app| {
                            if app.task.is_some() {
                                return;
                            }
                            match app.current_action_diff()
                                .and_then(|current| git::discard_hunk(&app.repo.root, &current, hunk))
                            {
                                Ok(()) => {
                                    app.start(
                                        "Revert Hunk",
                                        app.repo.root.clone(),
                                        Vec::new(),
                                        true,
                                    );
                                }
                                Err(error) => {
                                    app.notice = error;
                                    app.error = true;
                                }
                            }
                        })
                        .text_size(px(11. * z)),
                        false,
                    ))
                })
                .when(hunk_stageable, |row_el| {
                    row_el.when(!reverse, |row_el| {
                        row_el.child(
                            row()
                                .id(("discard-hunk", hunk))
                                .h(px(btn_h))
                                .px_1p5()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0xd9413d))
                                .hover(|s| s.bg(rgb(0xe6534f)))
                                .text_size(px(11. * z))
                                .text_color(rgb(0xffffff))
                                .child("Discard Hunk")
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if app.task.is_some() {
                                        return;
                                    }
                                    let result = app.current_action_diff().and_then(|current| {
                                        git::discard_hunk(&app.repo.root, &current, hunk)
                                    });
                                    match result {
                                        Ok(()) => app.start(
                                            "Discard Hunk",
                                            app.repo.root.clone(),
                                            Vec::new(),
                                            true,
                                        ),
                                        Err(error) => {
                                            app.notice = error;
                                            app.error = true;
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        row()
                            .id(("index-hunk", hunk))
                            .h(px(btn_h))
                            .px_1p5()
                            .rounded(px(3.))
                            .cursor_pointer()
                            .bg(rgb(if reverse { 0xd9413d } else { 0x09944a }))
                            .hover(move |s| s.bg(rgb(if reverse { 0xe6534f } else { 0x10b35a })))
                            .text_size(px(11. * z))
                            .text_color(rgb(0xffffff))
                            .child(action)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.task.is_some() {
                                    return;
                                }
                                let result = app.current_action_diff().and_then(|current| {
                                    git::apply_hunk(&app.repo.root, &current, hunk, reverse)
                                });
                                match result {
                                    Ok(()) => {
                                        app.start(action, app.repo.root.clone(), Vec::new(), true)
                                    }
                                    Err(error) => {
                                        app.notice = error;
                                        app.error = true;
                                    }
                                }
                                cx.notify();
                            })),
                    )
                });
        }
        let (old_state, new_state) = data
            .row_states
            .get(index)
            .copied()
            .unwrap_or((syntax::HighlightState::Normal, syntax::HighlightState::Normal));
        let tab_sz = self.session.preferences.tab_size;
        let (old_inline_bg, new_inline_bg) = if layout == DiffLayout::Inline {
            // Pair a removed row with the immediately following added row (or vice versa) for intra-line highlights.
            match (old, new) {
                (Some((_, o_text, true)), None) => {
                    if let Some((None, Some((_, n_text, true)))) = data.rows.get(index + 1) {
                        let o_exp = syntax::expand_tabs(o_text.as_ref(), tab_sz);
                        let n_exp = syntax::expand_tabs(n_text.as_ref(), tab_sz);
                        let (or, _) = syntax::intraline_diff_ranges(&o_exp, &n_exp);
                        (or.map(|r| (r, 0x7c3642)), None)
                    } else {
                        (None, None)
                    }
                }
                (None, Some((_, n_text, true))) if index > 0 => {
                    if let Some((Some((_, o_text, true)), None)) = data.rows.get(index - 1) {
                        let o_exp = syntax::expand_tabs(o_text.as_ref(), tab_sz);
                        let n_exp = syntax::expand_tabs(n_text.as_ref(), tab_sz);
                        let (_, nr) = syntax::intraline_diff_ranges(&o_exp, &n_exp);
                        (None, nr.map(|r| (r, 0x2f6b4f)))
                    } else {
                        (None, None)
                    }
                }
                _ => (None, None),
            }
        } else {
            match (old, new) {
                (Some((_, o_text, true)), Some((_, n_text, true))) => {
                    let o_exp = syntax::expand_tabs(o_text.as_ref(), tab_sz);
                    let n_exp = syntax::expand_tabs(n_text.as_ref(), tab_sz);
                    let (or, nr) = syntax::intraline_diff_ranges(&o_exp, &n_exp);
                    (or.map(|r| (r, 0x7c3642)), nr.map(|r| (r, 0x2f6b4f)))
                }
                _ => (None, None),
            }
        };
        let z = self.zoom_scale();
        let row_h = (self.session.preferences.ui_metrics.diff_line_h * z)
            .round()
            .max(12.0);
        let cell = |value: &ComparisonCell, addition: bool| {
            let stage = value.as_ref().and_then(|(number, _, changed)| {
                (line_actionable && *changed)
                    .then(|| data.changes.get(&(addition, *number)).copied())
                    .flatten()
            });
            let (number, value, changed) = value
                .as_ref()
                .map(|(number, value, changed)| (number.to_string(), value.clone(), *changed))
                .unwrap_or_default();
            let blank = number.is_empty();
            let syntax_on = self.session.preferences.syntax_highlighting;
            let mut state = if addition { new_state } else { old_state };
            let inline_bg = if addition {
                new_inline_bg.clone()
            } else {
                old_inline_bg.clone()
            };
            let is_cell_hovered =
                self.hovered_diff_line == Some((index, addition)) && stage.is_some();
            let is_btn_hovered =
                self.hovered_diff_line_btn == Some((index, addition)) && stage.is_some();
            let is_selected_row = line_actionable
                && !blank
                && self.diff_line_selection.is_some_and(|(a, b, sel_side)| {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    index >= lo
                        && index <= hi
                        && (layout != DiffLayout::Split || sel_side == addition)
                });
            let num_color = if is_selected_row { TEXT } else { MUTED };
            let cell_bg = if is_selected_row {
                if changed && addition {
                    0x2e524a
                } else if changed {
                    0x56394b
                } else {
                    0x26354d
                }
            } else if changed && addition {
                0x283e34
            } else if changed {
                0x492f38
            } else if blank {
                0x1e222b
            } else {
                BACKGROUND
            };
            let wrap = self.session.preferences.word_wrap;
            row()
                .id(("diff-cell", index * 2 + usize::from(addition)))
                .relative()
                .when(!wrap, |r| r.h_full().overflow_hidden())
                .flex_1()
                .min_w_0()
                .bg(rgb(cell_bg))
                .when(line_actionable && !blank, |r| {
                    r.on_mouse_move(cx.listener(move |app, _, _, cx| {
                        let mut changed_state = false;
                        let next_hover = stage.map(|_| (index, addition));
                        if app.hovered_diff_line != next_hover {
                            app.hovered_diff_line = next_hover;
                            if next_hover.is_none() {
                                app.hovered_diff_line_btn = None;
                            }
                            changed_state = true;
                        }
                        if app.dragging_diff_selection {
                            if let Some((anchor, head, side)) = app.diff_line_selection {
                                if head != index {
                                    app.diff_line_selection = Some((anchor, index, side));
                                    changed_state = true;
                                }
                            }
                        }
                        if changed_state {
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                            app.diff_line_menu = None;
                            if ev.modifiers.shift {
                                if let Some((anchor, _, side)) = app.diff_line_selection {
                                    app.diff_line_selection = Some((anchor, index, side));
                                } else {
                                    app.diff_line_selection = Some((index, index, addition));
                                }
                            } else {
                                app.diff_line_selection = Some((index, index, addition));
                                app.dragging_diff_selection = true;
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let (lo, hi, sel_side, is_multi) = match app.diff_line_selection {
                                Some((a, b, s)) => {
                                    let lo = a.min(b);
                                    let hi = a.max(b);
                                    if index >= lo
                                        && index <= hi
                                        && (layout != DiffLayout::Split || s == addition)
                                    {
                                        (lo, hi, s, lo != hi)
                                    } else {
                                        app.diff_line_selection = Some((index, index, addition));
                                        (index, index, addition, false)
                                    }
                                }
                                None => {
                                    app.diff_line_selection = Some((index, index, addition));
                                    (index, index, addition, false)
                                }
                            };
                            let mut targets = Vec::new();
                            if let Some(comp) = app.comparison_data.as_ref() {
                                for r_ix in lo..=hi {
                                    if let Some((o_cell, n_cell)) = comp.rows.get(r_ix) {
                                        if layout != DiffLayout::Split || !sel_side {
                                            if let Some((num, _, true)) = o_cell {
                                                if let Some(&t) = comp.changes.get(&(false, *num)) {
                                                    if !targets.contains(&t) {
                                                        targets.push(t);
                                                    }
                                                }
                                            }
                                        }
                                        if layout != DiffLayout::Split || sel_side {
                                            if let Some((num, _, true)) = n_cell {
                                                if let Some(&t) = comp.changes.get(&(true, *num)) {
                                                    if !targets.contains(&t) {
                                                        targets.push(t);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if !targets.is_empty() {
                                app.diff_line_menu = Some(crate::DiffLineContextMenu {
                                    targets,
                                    is_multi,
                                    reverse,
                                    x: f32::from(ev.position.x),
                                    y: f32::from(ev.position.y),
                                });
                            }
                            cx.notify();
                        }),
                    )
                })
                .when(line_actionable && blank, |r| {
                    r.on_mouse_move(cx.listener(|app, _, _, cx| {
                        if app.hovered_diff_line.take().is_some()
                            | app.hovered_diff_line_btn.take().is_some()
                        {
                            cx.notify();
                        }
                    }))
                })
                .when(blank, |r| {
                    r.child(
                        gpui::canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let x0 = f32::from(bounds.origin.x);
                                let y0 = f32::from(bounds.origin.y);
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);
                                let step = (8.0 * z).round().max(5.0);
                                // Align every 45-degree diagonal to continuous document-space
                                // `(x - x0) + (index * row_h + y - y0) = k * step` and extend
                                // past the row edges under a content mask so consecutive missing
                                // lines form one seamless, unbroken hatched block.
                                let doc_y0 = index as f32 * row_h;
                                let bleed = 2.0_f32;
                                let k_start = ((doc_y0 - bleed) / step).floor() as i64;
                                let k_end = ((w + doc_y0 + h + bleed) / step).ceil() as i64;
                                window.with_content_mask(
                                    Some(gpui::ContentMask { bounds }),
                                    |window| {
                                        for k in k_start..=k_end {
                                            let c = k as f32 * step;
                                            let x_bot = x0 + c - (doc_y0 + h + bleed);
                                            let x_top = x0 + c - (doc_y0 - bleed);
                                            let mut pb = gpui::PathBuilder::stroke(px(1.0));
                                            pb.move_to(gpui::point(px(x_bot), px(y0 + h + bleed)));
                                            pb.line_to(gpui::point(px(x_top), px(y0 - bleed)));
                                            if let Ok(path) = pb.build() {
                                                window.paint_path(path, rgb(0x2c3240));
                                            }
                                        }
                                    },
                                );
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .when(self.session.preferences.show_line_numbers, |r| {
                    let font_scale = (self.session.preferences.ui_metrics.diff_font / 13.0) * z;
                    let num_w = line_num_col_width(data.max_line_no, font_scale);
                    if layout == DiffLayout::Inline {
                        let old_num = old
                            .as_ref()
                            .map(|(n, _, _)| n.to_string())
                            .unwrap_or_default();
                        let new_num = new
                            .as_ref()
                            .map(|(n, _, _)| n.to_string())
                            .unwrap_or_default();
                        r.child(
                            label(old_num, num_color)
                                .w(px(num_w))
                                .flex_none()
                                .text_right()
                                .pr_2()
                                .whitespace_nowrap()
                                .overflow_hidden(),
                        )
                        .child(
                            label(new_num, num_color)
                                .w(px(num_w))
                                .flex_none()
                                .text_right()
                                .pr_2()
                                .whitespace_nowrap()
                                .overflow_hidden(),
                        )
                    } else {
                        r.child(
                            label(number, num_color)
                                .w(px(num_w))
                                .flex_none()
                                .text_right()
                                .pr_2()
                                .whitespace_nowrap()
                                .overflow_hidden(),
                        )
                    }
                })
                .child(
                    label(
                        if changed {
                            if addition {
                                "+"
                            } else {
                                "−"
                            }
                        } else {
                            ""
                        },
                        num_color,
                    )
                    .w(px((10.0 * z).round().max(8.0)))
                    .flex_none(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .text_color(rgb(TEXT))
                                .when(!self.session.preferences.word_wrap, |l| {
                                    l.ml(px(-self.diff_hscroll)).whitespace_nowrap()
                                })
                                .child(syntax::styled_line_with_state_and_bg(
                                    syntax::expand_tabs(value.as_ref(), tab_sz),
                                    &self.file,
                                    syntax_on,
                                    &mut state,
                                    inline_bg,
                                )),
                        ),
                )
                .when_some(stage.filter(|_| is_cell_hovered), |line, target| {
                    let symbol = if reverse { "-" } else { "+" };
                    let tooltip_text = if reverse {
                        "Unstage this line"
                    } else {
                        "Stage this line"
                    };
                    let btn_bg = if reverse { 0xd9413d } else { 0x09944a };
                    let btn_hover_bg = if reverse { 0xe6534f } else { 0x10b35a };
                    let btn_w = (18.0 * z).round().max(16.0);
                    let btn_h = (row_h - 1.0).max(14.0);
                    line.child(
                        row()
                            .id(("stage-line-overlay", target))
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .h(px(row_h))
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id(("stage-line", target))
                                    .w(px(btn_w))
                                    .h(px(btn_h))
                                    .rounded(px(3.))
                                    .bg(rgb(btn_bg))
                                    .hover(move |s| s.bg(rgb(btn_hover_bg)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                        let next = (*hovered).then_some((index, addition));
                                        if app.hovered_diff_line_btn != next {
                                            app.hovered_diff_line_btn = next;
                                            cx.notify();
                                        }
                                    }))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        |_, _, cx| {
                                            cx.stop_propagation();
                                        },
                                    )
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.hovered_diff_line_btn = None;
                                        cx.notify();
                                        if app.task.is_some() {
                                            return;
                                        }
                                        let res = app.current_action_diff().and_then(|current| {
                                            if reverse {
                                                git::unstage_line(&app.repo.root, &current, target)
                                            } else {
                                                git::stage_line(&app.repo.root, &current, target)
                                            }
                                        });
                                        match res {
                                            Ok(()) => {
                                                app.diff_line_selection = None;
                                                app.hovered_diff_line = None;
                                                app.start(
                                                    tooltip_text,
                                                    app.repo.root.clone(),
                                                    Vec::new(),
                                                    true,
                                                );
                                            }
                                            Err(error) => {
                                                app.notice = error;
                                                app.error = true;
                                            }
                                        }
                                    }))
                                    .child(
                                        label(symbol, 0xffffff)
                                            .text_size(px(12.0 * z))
                                            .line_height(px(btn_h)),
                                    ),
                            )
                            .when(is_btn_hovered, |r| {
                                r.child(
                                    div()
                                        .h(px(btn_h))
                                        .px_2()
                                        .rounded(px(3.))
                                        .bg(rgb(0x14171f))
                                        .border_1()
                                        .border_color(rgb(0x3a4354))
                                        .shadow_md()
                                        .flex()
                                        .items_center()
                                        .child(
                                            label(tooltip_text, 0xffffff)
                                                .text_size(px(11.0 * z))
                                                .whitespace_nowrap(),
                                        ),
                                )
                            }),
                    )
                })
        };
        let addition = old.is_none();
        let is_search_hit = self.diff_search_open && self.diff_search_match == Some(index);
        let wrap = self.session.preferences.word_wrap;
        let line = row()
            .when(wrap, |r| r.min_h(px(row_h)))
            .when(!wrap, |r| r.h(px(row_h)).overflow_hidden())
            .flex_shrink_0()
            .when(is_search_hit, |r| r.border_l_2().border_color(rgb(0xf5c542)));
        if layout == DiffLayout::Inline {
            line.child(cell(if addition { new } else { old }, addition))
        } else {
            line.child(cell(old, false))
                .child(div().w(px(1.)).h_full().bg(rgb(BORDER)))
                .child(cell(new, true))
        }
    }


    pub(super) fn scroll_diff_to_ruler_y(
        &mut self,
        mouse_y: f32,
        top_y: f32,
        bottom_y: f32,
        grab_offset_rows: f32,
    ) {
        let count = self.comparison_list.item_count();
        if count == 0 {
            return;
        }
        let ruler_h = (bottom_y - top_y).max(1.0);
        let row_h = (self.session.preferences.ui_metrics.diff_line_h * self.zoom_scale())
            .round()
            .max(12.0);
        let visible_rows = (ruler_h / row_h).max(1.0);
        let count_f = count as f32;
        let max_top = (count_f - visible_rows).max(0.0);
        if max_top <= 0.0 {
            self.comparison_list.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
            return;
        }
        let desired_top = if self.session.preferences.show_minimap {
            let mm = MinimapLayout::compute(count, visible_rows, 0.0, ruler_h);
            let rel_y = (mouse_y - top_y).clamp(0.0, ruler_h);
            mm.editor_top_for_lens_y(rel_y - grab_offset_rows)
        } else {
            let effective_rows = count_f.max(visible_rows);
            let scale = ruler_h / effective_rows;
            let click_row = ((mouse_y - top_y) / scale).clamp(0.0, effective_rows);
            (click_row - grab_offset_rows).clamp(0.0, max_top)
        };
        let item_ix = (desired_top.floor() as usize).min(count - 1);
        let offset_in_item = px((desired_top - item_ix as f32) * row_h);
        self.comparison_list.scroll_to(gpui::ListOffset {
            item_ix,
            offset_in_item,
        });
    }

    pub(super) fn file_code_minimap(
        &self,
        id: &'static str,
        lines: std::rc::Rc<Vec<MinimapLine>>,
        scroll: gpui::UniformListScrollHandle,
        row_h: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let total_lines = lines.len();
        let mb_measure = self.file_minimap_bounds.clone();
        let mb_click = self.file_minimap_bounds.clone();
        let scroll_click = scroll.clone();
        let scroll_paint = scroll;
        div()
            .id(id)
            .relative()
            .w(px(88.))
            .h_full()
            .flex_none()
            .bg(rgb(0x161a22))
            .border_l_1()
            .border_color(rgb(BORDER))
            .cursor_pointer()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |_, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let (top_y, bottom_y) = mb_click.get();
                    let h = (bottom_y - top_y).max(1.0);
                    let visible_rows = (h / row_h.max(1.0)).max(1.0);
                    let offset_y = -f32::from(scroll_click.0.borrow().base_handle.offset().y);
                    let cur_top_f = (offset_y / row_h.max(1.0)).max(0.0);
                    let mm = MinimapLayout::compute(total_lines, visible_rows, cur_top_f, h);
                    let rel_y = (f32::from(ev.position.y) - top_y).clamp(0.0, h);
                    let target = (mm.row_for_rel_y(rel_y).floor() as usize)
                        .min(total_lines.saturating_sub(1));
                    scroll_click.scroll_to_item(target, gpui::ScrollStrategy::Center);
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        let top = f32::from(bounds.origin.y);
                        let bot = top + f32::from(bounds.size.height);
                        mb_measure.set((top, bot));
                    },
                    move |bounds, _, window, _| {
                        let x0 = f32::from(bounds.origin.x);
                        let top = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height).max(1.0);
                        let visible_rows_f = (h / row_h.max(1.0)).max(1.0);
                        let offset_y = -f32::from(scroll_paint.0.borrow().base_handle.offset().y);
                        let cur_top_f = (offset_y / row_h.max(1.0)).max(0.0);
                        let mm = MinimapLayout::compute(total_lines, visible_rows_f, cur_top_f, h);
                        paint_minimap_bars(window, x0, top, w, h, &lines, &mm);

                        let lens_top = (top + mm.lens_top).clamp(top, top + h);
                        let lens_bot = (lens_top + mm.lens_h).clamp(lens_top, top + h);
                        let lens_h = (lens_bot - lens_top).max(4.0);
                        if total_lines as f32 > visible_rows_f {
                            let content_bot = (top + mm.content_h.min(h)).clamp(top, top + h);
                            if lens_top > top + 0.5 {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::new(
                                        gpui::point(px(x0), px(top)),
                                        gpui::size(px(w), px(lens_top - top)),
                                    ),
                                    gpui::rgba(0x0a0d1270),
                                ));
                            }
                            if lens_bot < content_bot - 0.5 {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::new(
                                        gpui::point(px(x0), px(lens_bot)),
                                        gpui::size(px(w), px(content_bot - lens_bot)),
                                    ),
                                    gpui::rgba(0x0a0d1270),
                                ));
                            }
                            window.paint_quad(gpui::fill(
                                gpui::Bounds::new(
                                    gpui::point(px(x0), px(lens_top)),
                                    gpui::size(px(w), px(lens_h)),
                                ),
                                gpui::rgba(0x9cb3d91c),
                            ));
                            window.paint_quad(gpui::fill(
                                gpui::Bounds::new(
                                    gpui::point(px(x0), px(lens_top)),
                                    gpui::size(px(w), px(1.0)),
                                ),
                                gpui::rgba(0x8a95a866),
                            ));
                            window.paint_quad(gpui::fill(
                                gpui::Bounds::new(
                                    gpui::point(px(x0), px((lens_bot - 1.0).max(lens_top))),
                                    gpui::size(px(w), px(1.0)),
                                ),
                                gpui::rgba(0x8a95a866),
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }

}
