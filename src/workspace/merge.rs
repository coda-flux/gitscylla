use super::*;

fn render_highlighted_code_line(
    line: &str,
    path: &str,
    tab_size: usize,
    syntax_on: bool,
    state: &mut syntax::HighlightState,
    default_color: u32,
    wrap: bool,
) -> Div {
    let expanded = syntax::expand_tabs(line, tab_size.clamp(1, 8));
    let mut styled = gpui::StyledText::new(if expanded.is_empty() {
        " ".to_string()
    } else {
        expanded.clone()
    });
    if syntax_on && !expanded.is_empty() {
        let spans = syntax::highlight_line_with_state(&expanded, path, state);
        if !spans.is_empty() {
            let highlights = spans.into_iter().map(|(range, color)| {
                (
                    range,
                    gpui::HighlightStyle {
                        color: Some(rgb(color).into()),
                        ..Default::default()
                    },
                )
            });
            styled = styled.with_highlights(highlights);
        }
    }
    let el = div()
        .flex_1()
        .min_w_0()
        .text_color(rgb(default_color))
        .child(styled);
    if wrap {
        el
    } else {
        el.whitespace_nowrap()
    }
}

impl App {
    pub(super) fn merge_conflict_view(&self, window: &Window, cx: &Context<Self>) -> Div {
        let Some(edit) = &self.merge else {
            return column().flex_1().size_full();
        };

        let total = edit.total_hunks();
        let resolved = edit.resolved_hunks();
        let no_markers = !edit.has_conflict_markers();
        let all_resolved = (total > 0 && resolved == total && no_markers) || (total == 0 && no_markers);
        let manually_edited = edit.is_manually_edited();
        let has_base = edit.has_base_lines();
        let path = edit.path.clone();
        let ours_label = edit.ours_label.clone();
        let theirs_label = edit.theirs_label.clone();
        let output_lines = edit.text.lines().count();
        let active_hunk = edit.active_hunk;

        let tab_size = self.session.preferences.tab_size;
        let syntax_on = self.session.preferences.syntax_highlighting;
        let code_font_size = crate::tpx(self.session.preferences.ui_metrics.merge_code_font);
        let expand_ctx = self.merge_expand_context;
        let wrap_lines = self.merge_wrap_lines;
        let show_base = self.merge_show_base;

        let win_h = f32::from(window.viewport_size().height);
        let max_output_h = (win_h - 260.0).max(180.0);
        let output_h = self
            .session
            .preferences
            .ui_metrics
            .merge_output_h
            .clamp(120.0, max_output_h);

        let conflicted_files: Vec<String> = self
            .repo
            .files
            .iter()
            .filter(|f| f.is_conflicted())
            .map(|f| f.path.clone())
            .collect();

        let mut ours_hl = syntax::HighlightState::default();
        let mut theirs_hl = syntax::HighlightState::default();
        let mut base_hl = syntax::HighlightState::default();

        let mut body = column().w_full().gap_1();
        let mut ours_line_no: usize = 1;
        let mut theirs_line_no: usize = 1;

        for (seg_idx, seg) in edit.segments.iter().enumerate() {
            match seg {
                git::ConflictSegment::Common(lines) => {
                    let n = lines.len();
                    let render_common = |oln: usize,
                                         tln: usize,
                                         text: &str,
                                         ohl: &mut syntax::HighlightState,
                                         thl: &mut syntax::HighlightState| {
                        let left_code = render_highlighted_code_line(
                            text,
                            &path,
                            tab_size,
                            syntax_on,
                            ohl,
                            0x9aa3b2,
                            wrap_lines,
                        );
                        let right_code = render_highlighted_code_line(
                            text,
                            &path,
                            tab_size,
                            syntax_on,
                            thl,
                            0x9aa3b2,
                            wrap_lines,
                        );
                        row()
                            .w_full()
                            .items_start()
                            .bg(rgb(0x181b21))
                            .border_b_1()
                            .border_color(rgb(0x1f232b))
                            .font_family(crate::code_font())
                            .text_size(code_font_size)
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .px_2()
                                    .py(px(1.))
                                    .gap_2()
                                    .border_r_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        label(format!("{oln:>4}"), 0x565f70)
                                            .flex_shrink_0()
                                            .whitespace_nowrap(),
                                    )
                                    .child(left_code),
                            )
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .px_2()
                                    .py(px(1.))
                                    .gap_2()
                                    .child(
                                        label(format!("{tln:>4}"), 0x565f70)
                                            .flex_shrink_0()
                                            .whitespace_nowrap(),
                                    )
                                    .child(right_code),
                            )
                    };

                    if expand_ctx || n <= 10 {
                        for (idx, text) in lines.iter().enumerate() {
                            body = body.child(render_common(
                                ours_line_no + idx,
                                theirs_line_no + idx,
                                text,
                                &mut ours_hl,
                                &mut theirs_hl,
                            ));
                        }
                    } else {
                        for (idx, text) in lines.iter().take(4).enumerate() {
                            body = body.child(render_common(
                                ours_line_no + idx,
                                theirs_line_no + idx,
                                text,
                                &mut ours_hl,
                                &mut theirs_hl,
                            ));
                        }
                        if syntax_on {
                            for text in &lines[4..n - 4] {
                                let expanded = syntax::expand_tabs(text, tab_size.clamp(1, 8));
                                let _ = syntax::highlight_line_with_state(&expanded, &path, &mut ours_hl);
                                let _ = syntax::highlight_line_with_state(&expanded, &path, &mut theirs_hl);
                            }
                        }
                        let skipped = n - 8;
                        body = body.child(
                            div()
                                .id(("merge-expand-ctx", seg_idx))
                                .flex()
                                .w_full()
                                .h(px(24.))
                                .justify_center()
                                .items_center()
                                .bg(rgb(0x1d2129))
                                .hover(|s| s.bg(rgb(0x252b36)))
                                .border_y_1()
                                .border_color(rgb(0x2b313d))
                                .cursor_pointer()
                                .child(
                                    label(
                                        format!("⋯ {skipped} unchanged lines (click to expand) ⋯"),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(10.5)),
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|app, _, _, cx| {
                                        app.merge_expand_context = true;
                                        cx.notify();
                                    }),
                                ),
                        );
                        for (offset, text) in lines[n - 4..].iter().enumerate() {
                            let idx = (n - 4) + offset;
                            body = body.child(render_common(
                                ours_line_no + idx,
                                theirs_line_no + idx,
                                text,
                                &mut ours_hl,
                                &mut theirs_hl,
                            ));
                        }
                    }
                    ours_line_no += n;
                    theirs_line_no += n;
                }
                git::ConflictSegment::Conflict(hunk) => {
                    let hid = hunk.id;
                    let choice = hunk.choice;
                    let is_active = total > 0 && hid == active_hunk;
                    let ours_on = choice.includes_ours();
                    let theirs_on = choice.includes_theirs();
                    let (badge_txt, badge_fg, badge_bg) = match choice {
                        git::HunkChoice::Unresolved => ("Unresolved", 0xf59e0b, 0x3b2f17),
                        git::HunkChoice::Ours => ("Current (A)", GREEN, 0x1a352a),
                        git::HunkChoice::Theirs => ("Incoming (B)", 0x7aa2f7, 0x1e2b45),
                        git::HunkChoice::BothOursFirst => ("Both (A + B)", TEAL, 0x18343a),
                        git::HunkChoice::BothTheirsFirst => ("Both (B + A)", TEAL, 0x18343a),
                        git::HunkChoice::Neither => ("Neither (Removed)", 0xe87b7b, 0x3b2226),
                    };

                    let hunk_header = div()
                        .id(("hunk-hdr", seg_idx))
                        .flex()
                        .w_full()
                        .h(px(32.))
                        .px_2p5()
                        .gap_1p5()
                        .items_center()
                        .bg(rgb(if is_active { 0x2a3140 } else { 0x232833 }))
                        .border_b_1()
                        .border_color(rgb(if is_active { TEAL } else { 0x343c4a }))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |app, _, _, cx| {
                                if let Some(edit) = &mut app.merge {
                                    edit.active_hunk = hid;
                                }
                                cx.notify();
                            }),
                        )
                        .child(
                            label(format!("Conflict #{}", hid + 1), if is_active { 0xffffff } else { TEXT })
                                .text_size(crate::tpx(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(badge_bg))
                                .text_size(crate::tpx(10.))
                                .text_color(rgb(badge_fg))
                                .child(badge_txt),
                        )
                        .child(spacer())
                        .child(
                            div()
                                .id(("hunk-ours", seg_idx))
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if ours_on { GREEN } else { 0x3e4756 }))
                                .bg(rgb(if ours_on { 0x1d3b2e } else { 0x1d222b }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(if ours_on { 0xc8f7dc } else { TEXT }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x254838)))
                                .child(if ours_on { "☑ Current (A)" } else { "☐ Current (A)" })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(edit) = &mut app.merge {
                                            edit.toggle_hunk_side(hid, false);
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(("hunk-theirs", seg_idx))
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if theirs_on { 0x7aa2f7 } else { 0x3e4756 }))
                                .bg(rgb(if theirs_on { 0x203050 } else { 0x1d222b }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(if theirs_on { 0xdbe8ff } else { TEXT }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x283c63)))
                                .child(if theirs_on { "☑ Incoming (B)" } else { "☐ Incoming (B)" })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(edit) = &mut app.merge {
                                            edit.toggle_hunk_side(hid, true);
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(("hunk-both-ab", seg_idx))
                                .px_1p5()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if choice == git::HunkChoice::BothOursFirst {
                                    TEAL
                                } else {
                                    0x3e4756
                                }))
                                .bg(rgb(if choice == git::HunkChoice::BothOursFirst {
                                    0x1a3a42
                                } else {
                                    0x1d222b
                                }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(TEXT))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x263442)))
                                .child("Both (A+B)")
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(edit) = &mut app.merge {
                                            edit.set_hunk_choice(
                                                hid,
                                                git::HunkChoice::BothOursFirst,
                                            );
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(("hunk-both-ba", seg_idx))
                                .px_1p5()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if choice == git::HunkChoice::BothTheirsFirst {
                                    TEAL
                                } else {
                                    0x3e4756
                                }))
                                .bg(rgb(if choice == git::HunkChoice::BothTheirsFirst {
                                    0x1a3a42
                                } else {
                                    0x1d222b
                                }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(TEXT))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x263442)))
                                .child("Both (B+A)")
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(edit) = &mut app.merge {
                                            edit.set_hunk_choice(
                                                hid,
                                                git::HunkChoice::BothTheirsFirst,
                                            );
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(("hunk-neither", seg_idx))
                                .px_1p5()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if choice == git::HunkChoice::Neither {
                                    0xe87b7b
                                } else {
                                    0x3e4756
                                }))
                                .bg(rgb(if choice == git::HunkChoice::Neither {
                                    0x3b2226
                                } else {
                                    0x1d222b
                                }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(if choice == git::HunkChoice::Neither {
                                    0xffd2d2
                                } else {
                                    MUTED
                                }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x3a2428)))
                                .child("Neither")
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(edit) = &mut app.merge {
                                            edit.set_hunk_choice(hid, git::HunkChoice::Neither);
                                        }
                                        cx.notify();
                                    }),
                                ),
                        );

                    let ours_rows: Vec<Div> = hunk
                        .ours
                        .iter()
                        .enumerate()
                        .map(|(i, line)| {
                            let ln = ours_line_no + i;
                            let code = render_highlighted_code_line(
                                line,
                                &path,
                                tab_size,
                                syntax_on,
                                &mut ours_hl,
                                if ours_on { 0xdcfce7 } else { TEXT },
                                wrap_lines,
                            );
                            row()
                                .w_full()
                                .items_start()
                                .gap_2()
                                .child(
                                    label(format!("{ln:>4}"), 0x5c7a6e)
                                        .flex_shrink_0()
                                        .whitespace_nowrap(),
                                )
                                .child(code)
                        })
                        .collect();

                    let theirs_rows: Vec<Div> = hunk
                        .theirs
                        .iter()
                        .enumerate()
                        .map(|(i, line)| {
                            let ln = theirs_line_no + i;
                            let code = render_highlighted_code_line(
                                line,
                                &path,
                                tab_size,
                                syntax_on,
                                &mut theirs_hl,
                                if theirs_on { 0xdbeafe } else { TEXT },
                                wrap_lines,
                            );
                            row()
                                .w_full()
                                .items_start()
                                .gap_2()
                                .child(
                                    label(format!("{ln:>4}"), 0x627499)
                                        .flex_shrink_0()
                                        .whitespace_nowrap(),
                                )
                                .child(code)
                        })
                        .collect();

                    let ours_col = column()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(if ours_on { 0x182b24 } else { 0x1b2028 }))
                        .border_l_2()
                        .border_color(rgb(if ours_on { GREEN } else { 0x3b4352 }))
                        .border_r_1()
                        .py_1()
                        .px_2()
                        .font_family(crate::code_font())
                        .text_size(code_font_size)
                        .when(hunk.ours.is_empty(), |col| {
                            col.child(label("(no lines in Current)", MUTED).text_size(crate::tpx(10.5)))
                        })
                        .children(ours_rows);

                    let theirs_col = column()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(if theirs_on { 0x1b253a } else { 0x1b2028 }))
                        .border_l_2()
                        .border_color(rgb(if theirs_on { 0x7aa2f7 } else { 0x3b4352 }))
                        .py_1()
                        .px_2()
                        .font_family(crate::code_font())
                        .text_size(code_font_size)
                        .when(hunk.theirs.is_empty(), |col| {
                            col.child(label("(no lines in Incoming)", MUTED).text_size(crate::tpx(10.5)))
                        })
                        .children(theirs_rows);

                    let base_section = if show_base {
                        hunk.base.as_ref().map(|base_lines| {
                            let base_rows: Vec<Div> = base_lines
                                .iter()
                                .enumerate()
                                .map(|(i, line)| {
                                    let code = render_highlighted_code_line(
                                        line,
                                        &path,
                                        tab_size,
                                        syntax_on,
                                        &mut base_hl,
                                        0x9aa3b2,
                                        wrap_lines,
                                    );
                                    row()
                                        .w_full()
                                        .items_start()
                                        .gap_2()
                                        .child(
                                            label(format!("{:>4}", i + 1), 0x6b7280)
                                                .flex_shrink_0()
                                                .whitespace_nowrap(),
                                        )
                                        .child(code)
                                })
                                .collect();
                            column()
                                .w_full()
                                .bg(rgb(0x1f222a))
                                .border_b_1()
                                .border_color(rgb(0x2f3542))
                                .px_2p5()
                                .py_1()
                                .font_family(crate::code_font())
                                .text_size(code_font_size)
                                .child(
                                    label("BASE (Common Ancestor)", 0xa78bfa)
                                        .text_size(crate::tpx(10.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD),
                                )
                                .when(base_lines.is_empty(), |c| {
                                    c.child(
                                        label("(empty in Base)", MUTED)
                                            .text_size(crate::tpx(10.5)),
                                    )
                                })
                                .children(base_rows)
                        })
                    } else {
                        None
                    };

                    let card_border = if is_active {
                        TEAL
                    } else if choice.is_resolved() {
                        0x2e4a40
                    } else {
                        0x6e5320
                    };

                    let hunk_card = column()
                        .w_full()
                        .my_1()
                        .rounded_md()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(card_border))
                        .child(hunk_header)
                        .when_some(base_section, |card, base_el| card.child(base_el))
                        .child(row().w_full().items_start().child(ours_col).child(theirs_col));

                    body = body.child(hunk_card);
                    ours_line_no += hunk.ours.len();
                    theirs_line_no += hunk.theirs.len();
                }
            }
        }

        let status_pill_text = if total == 0 && no_markers {
            "Manual edit · ready".to_string()
        } else if total == 0 {
            "Conflict markers remain".to_string()
        } else if all_resolved {
            format!("All {total} conflicts resolved")
        } else if resolved == total && !no_markers {
            "Conflict markers remain in Output".to_string()
        } else {
            format!("{resolved} / {total} resolved")
        };

        column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .bg(rgb(PANEL))
            .overflow_hidden()
            .child(
                row()
                    .h(px(42.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .items_center()
                    .bg(rgb(HEADER))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(outlined(
                        simple("merge-back-btn", "← Back", cx, |app| {
                            app.merge = None;
                            if app.editing == Some(Field::Merge) {
                                app.editing = None;
                            }
                        })
                        .text_size(crate::tpx(11.)),
                        false,
                    ))
                    .child(label("!", 0xf59e0b).font_weight(gpui::FontWeight::BOLD))
                    .child(
                        label(format!("3-Way Merge · {path}"), TEXT)
                            .text_size(crate::tpx(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(if all_resolved { 0x1a352a } else { 0x3b2f17 }))
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(if all_resolved { GREEN } else { 0xf59e0b }))
                            .child(status_pill_text),
                    )
                    .when(total > 0, |r| {
                        r.child(
                            row()
                                .flex_shrink_0()
                                .gap_1()
                                .items_center()
                                .child(outlined(
                                    simple("merge-prev-hunk", "◀", cx, |app| {
                                        if let Some(edit) = &mut app.merge {
                                            edit.prev_hunk();
                                        }
                                    })
                                    .text_size(crate::tpx(10.5)),
                                    false,
                                ))
                                .child(
                                    label(
                                        format!("{}/{total}", (active_hunk + 1).min(total)),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                )
                                .child(outlined(
                                    simple("merge-next-hunk", "▶", cx, |app| {
                                        if let Some(edit) = &mut app.merge {
                                            edit.next_hunk();
                                        }
                                    })
                                    .text_size(crate::tpx(10.5)),
                                    false,
                                )),
                        )
                    })
                    .child(spacer())
                    .child(outlined(
                        simple(
                            "merge-toggle-context",
                            if expand_ctx { "Collapse Context" } else { "Expand Context" },
                            cx,
                            |app| {
                                app.merge_expand_context = !app.merge_expand_context;
                            },
                        )
                        .text_size(crate::tpx(10.5)),
                        expand_ctx,
                    ))
                    .child(outlined(
                        simple("merge-toggle-wrap", "Wrap", cx, |app| {
                            app.merge_wrap_lines = !app.merge_wrap_lines;
                        })
                        .text_size(crate::tpx(10.5)),
                        wrap_lines,
                    ))
                    .when(has_base, |r| {
                        r.child(outlined(
                            simple("merge-toggle-base", "Base", cx, |app| {
                                app.merge_show_base = !app.merge_show_base;
                            })
                            .text_size(crate::tpx(10.5)),
                            show_base,
                        ))
                    })
                    .child(outlined(
                        simple("merge-all-ours", "All Current", cx, |app| {
                            if let Some(edit) = &mut app.merge {
                                if edit.total_hunks() > 0 {
                                    edit.accept_all(git::HunkChoice::Ours);
                                } else {
                                    let path = edit.path.clone();
                                    if let Ok(bytes) =
                                        git::show_file_bytes(&app.repo.root, ":2", &path)
                                    {
                                        if let Ok(val) = String::from_utf8(bytes) {
                                            if !val.contains('\0') {
                                                edit.text = if edit.eol == "\r\n" {
                                                    val.replace("\r\n", "\n")
                                                } else {
                                                    val
                                                };
                                            }
                                        }
                                    }
                                }
                            }
                        })
                        .text_size(crate::tpx(10.5)),
                        false,
                    ))
                    .child(outlined(
                        simple("merge-all-theirs", "All Incoming", cx, |app| {
                            if let Some(edit) = &mut app.merge {
                                if edit.total_hunks() > 0 {
                                    edit.accept_all(git::HunkChoice::Theirs);
                                } else {
                                    let path = edit.path.clone();
                                    if let Ok(bytes) =
                                        git::show_file_bytes(&app.repo.root, ":3", &path)
                                    {
                                        if let Ok(val) = String::from_utf8(bytes) {
                                            if !val.contains('\0') {
                                                edit.text = if edit.eol == "\r\n" {
                                                    val.replace("\r\n", "\n")
                                                } else {
                                                    val
                                                };
                                            }
                                        }
                                    }
                                }
                            }
                        })
                        .text_size(crate::tpx(10.5)),
                        false,
                    ))
                    .child(outlined(
                        simple("merge-all-both", "All Both", cx, |app| {
                            if let Some(edit) = &mut app.merge {
                                if edit.total_hunks() > 0 {
                                    edit.accept_all(git::HunkChoice::BothOursFirst);
                                }
                            }
                        })
                        .text_size(crate::tpx(10.5)),
                        false,
                    ))
                    .child(outlined(
                        simple("merge-reset", "Reset", cx, |app| {
                            if let Some(edit) = &mut app.merge {
                                edit.reset_choices();
                            }
                        })
                        .text_size(crate::tpx(10.5)),
                        false,
                    ))
                    .child(outlined(
                        simple("ext-mergetool", "External Tool", cx, |app| {
                            if let Some(path) = app.merge.as_ref().map(|edit| edit.path.clone()) {
                                app.external_merge(&path);
                                if app.task.is_some() {
                                    app.merge = None;
                                    if app.editing == Some(Field::Merge) {
                                        app.editing = None;
                                    }
                                }
                            }
                        })
                        .text_size(crate::tpx(10.5)),
                        false,
                    )),
            )
            .when(conflicted_files.len() > 1, |col| {
                col.child(
                    row()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_1p5()
                        .items_center()
                        .bg(rgb(0x20232b))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .overflow_hidden()
                        .child(
                            label(format!("Conflicted files ({}):", conflicted_files.len()), MUTED)
                                .text_size(crate::tpx(10.5))
                                .flex_shrink_0(),
                        )
                        .children(conflicted_files.iter().enumerate().map(|(idx, fpath)| {
                            let is_cur = *fpath == path;
                            let target = fpath.clone();
                            let short = fpath.rsplit('/').next().unwrap_or(fpath).to_string();
                            div()
                                .id(("merge-file-pill", idx))
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(if is_cur { TEAL } else { BORDER }))
                                .bg(rgb(if is_cur { SELECTED } else { 0x1b1e25 }))
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(if is_cur { 0xffffff } else { TEXT }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x293244)))
                                .child(label("!", 0xf59e0b).text_size(crate::tpx(10.)))
                                .child(short)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
                                        if app.merge.as_ref().is_none_or(|e| e.path != target) {
                                            app.resolve_file(target.clone());
                                            cx.notify();
                                        }
                                    }),
                                )
                        })),
                )
            })
            .child(
                row()
                    .h(px(28.))
                    .flex_shrink_0()
                    .bg(rgb(0x1b2029))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .text_size(crate::tpx(11.))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px_3()
                            .gap_2()
                            .items_center()
                            .border_r_1()
                            .border_color(rgb(BORDER))
                            .child(
                                label("CURRENT · OURS (A)", GREEN)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .flex_shrink_0(),
                            )
                            .child(label(ours_label, MUTED).truncate()),
                    )
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px_3()
                            .gap_2()
                            .items_center()
                            .child(
                                label("INCOMING · THEIRS (B)", 0x7aa2f7)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .flex_shrink_0(),
                            )
                            .child(label(theirs_label, MUTED).truncate()),
                    ),
            )
            .child(
                div()
                    .id("merge-hunks-scroll")
                    .flex_1()
                    .min_h(px(140.))
                    .p_2()
                    .bg(rgb(BACKGROUND))
                    .overflow_scroll()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(body),
            )
            .child(self.h_resize_handle(
                "resize-merge-output",
                ResizeTarget::MergeOutput,
                output_h,
                cx,
            ))
            .child(
                column()
                    .h(px(output_h))
                    .flex_shrink_0()
                    .bg(rgb(0x161920))
                    .child(
                        row()
                            .h(px(34.))
                            .flex_shrink_0()
                            .px_3()
                            .gap_2()
                            .items_center()
                            .bg(rgb(HEADER))
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(
                                label("OUTPUT (Merged Result)", TEAL)
                                    .text_size(crate::tpx(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                label(
                                    format!("{output_lines} lines · click below to edit directly"),
                                    MUTED,
                                )
                                .text_size(crate::tpx(10.5)),
                            )
                            .when(manually_edited, |r| {
                                r.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded_sm()
                                        .bg(rgb(0x282442))
                                        .text_size(crate::tpx(10.))
                                        .text_color(rgb(0xc4b5fd))
                                        .child("Edited manually"),
                                )
                            })
                            .when(!no_markers, |r| {
                                r.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded_sm()
                                        .bg(rgb(0x3b2226))
                                        .text_size(crate::tpx(10.))
                                        .text_color(rgb(0xfca5a5))
                                        .child("⚠ Conflict markers remain"),
                                )
                            })
                            .child(spacer())
                            .child(
                                label("Cmd+S to save", MUTED)
                                    .text_size(crate::tpx(10.5)),
                            )
                            .child(outlined(
                                simple("cancel-merge", "Cancel", cx, |app| {
                                    app.merge = None;
                                    if app.editing == Some(Field::Merge) {
                                        app.editing = None;
                                    }
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                            .child(
                                simple("save-merge", "Save & Mark Resolved", cx, |app| {
                                    app.save_merge_conflict();
                                })
                                .bg(rgb(if no_markers { 0x1f6f4a } else { 0x4a3b1f }))
                                .border_1()
                                .border_color(rgb(if no_markers { GREEN } else { 0xf59e0b }))
                                .text_color(rgb(if no_markers { 0xffffff } else { 0xfde68a }))
                                .text_size(crate::tpx(11.))
                                .px_3()
                                .py(px(3.))
                                .rounded_md(),
                            ),
                    )
                    .child(
                        div()
                            .id("merge-scroll")
                            .flex_1()
                            .min_h_0()
                            .p_2()
                            .overflow_scroll()
                            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .font_family(crate::code_font())
                            .text_size(code_font_size)
                            .child(self.code_editor_input(
                                Field::Merge,
                                &edit.path,
                                "Resolved content",
                                &edit.text,
                                None,
                                &[],
                                None,
                                None,
                                None,
                                self.reveal_cursor.clone(),
                                cx,
                            )),
                    ),
            )
    }
}
