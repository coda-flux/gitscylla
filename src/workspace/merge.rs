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

/// One row in the list of conflicts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MergeRowKind {
    /// A line that both sides share.
    Common(usize),
    /// Shared lines that are not shown.
    Hidden(usize),
    Header,
    BaseTitle,
    Base(usize),
    /// The nth line of both sides of a conflict.
    Side(usize),
}

struct MergeRow {
    segment: usize,
    kind: MergeRowKind,
    /// The line numbers on both sides.
    ours: usize,
    theirs: usize,
    /// How each side is highlighted from here on.
    states: [syntax::HighlightState; 2],
    /// Whether a conflict ends here.
    last: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct MergeOptions {
    expand: bool,
    base: bool,
    colors: bool,
    tab_size: usize,
}

pub(crate) struct MergeRows {
    path: String,
    original: String,
    options: MergeOptions,
    rows: Vec<MergeRow>,
}

fn list_merge_rows(edit: &git::ConflictEdit, options: MergeOptions) -> Vec<MergeRow> {
    let skim = |line: &str, state: &mut syntax::HighlightState| {
        if options.colors {
            let _ = syntax::highlight_line_with_state(&syntax::expand_tabs(line, options.tab_size), &edit.path, state);
        }
    };
    let mut states = [syntax::HighlightState::default(); 2];
    let mut base_state = syntax::HighlightState::default();
    let (mut ours, mut theirs) = (1, 1);
    let mut rows = Vec::new();
    for (segment, content) in edit.segments.iter().enumerate() {
        match content {
            git::ConflictSegment::Common(lines) => {
                let count = lines.len();
                let hidden = if options.expand || count <= 10 { 0..0 } else { 4..count - 4 };
                for (at, line) in lines.iter().enumerate() {
                    let kind = if at == hidden.start && !hidden.is_empty() {
                        MergeRowKind::Hidden(hidden.len())
                    } else {
                        MergeRowKind::Common(at)
                    };
                    if !hidden.contains(&at) || at == hidden.start {
                        rows.push(MergeRow { segment, kind, ours: ours + at, theirs: theirs + at, states, last: false });
                    }
                    states.iter_mut().for_each(|state| skim(line, state));
                }
                ours += count;
                theirs += count;
            }
            git::ConflictSegment::Conflict(hunk) => {
                let mut add = |kind, ours, theirs, states| {
                    rows.push(MergeRow { segment, kind, ours, theirs, states, last: false });
                };
                add(MergeRowKind::Header, ours, theirs, states);
                if let Some(base) = hunk.base.as_ref().filter(|_| options.base) {
                    add(MergeRowKind::BaseTitle, ours, theirs, states);
                    for (at, line) in base.iter().enumerate() {
                        add(MergeRowKind::Base(at), ours, theirs, [base_state; 2]);
                        skim(line, &mut base_state);
                    }
                }
                for at in 0..hunk.ours.len().max(hunk.theirs.len()).max(1) {
                    add(MergeRowKind::Side(at), ours + at, theirs + at, states);
                    for (lines, state) in [&hunk.ours, &hunk.theirs].into_iter().zip(&mut states) {
                        if let Some(line) = lines.get(at) {
                            skim(line, state);
                        }
                    }
                }
                rows.last_mut().unwrap().last = true;
                ours += hunk.ours.len();
                theirs += hunk.theirs.len();
            }
        }
    }
    rows
}

impl App {
    /// Works out the rows of the open conflicts, unless they are still the same.
    fn merge_rows(&self, edit: &git::ConflictEdit) -> std::rc::Rc<MergeRows> {
        let preferences = &self.session.preferences;
        let options = MergeOptions {
            expand: self.merge_expand_context,
            base: self.merge_show_base,
            colors: preferences.syntax_highlighting,
            tab_size: preferences.tab_size.clamp(1, 8),
        };
        let mut saved = self.merge_rows.borrow_mut();
        let old = saved.as_ref().filter(|old| old.path == edit.path && old.original == edit.original());
        if let Some(rows) = old.filter(|old| old.options == options) {
            return rows.clone();
        }
        let rows = list_merge_rows(edit, options);
        // The same file stays at the same conflict when only the options change.
        let top = self.merge_list.logical_scroll_top().item_ix;
        let segment = old.and_then(|old| old.rows.get(top)).map(|row| row.segment);
        self.merge_list.reset(rows.len());
        if let Some(item_ix) = segment.and_then(|segment| rows.iter().position(|row| row.segment == segment)) {
            self.merge_list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: px(0.) });
        }
        let rows = MergeRows { path: edit.path.clone(), original: edit.original().to_owned(), options, rows };
        saved.insert(std::rc::Rc::new(rows)).clone()
    }

    /// Selects the next or previous conflict and scrolls to it.
    pub(crate) fn jump_merge_conflict(&mut self, forward: bool) {
        let Some(edit) = &mut self.merge else { return };
        if forward { edit.next_hunk() } else { edit.prev_hunk() }
        let edit = self.merge.as_ref().unwrap();
        let active = |row: &MergeRow| {
            matches!(row.kind, MergeRowKind::Header)
                && matches!(&edit.segments[row.segment], git::ConflictSegment::Conflict(hunk) if hunk.id == edit.active_hunk)
        };
        if let Some(row) = self.merge_rows(edit).rows.iter().position(active) {
            // A little of what comes before it stays visible.
            self.merge_list.scroll_to(gpui::ListOffset { item_ix: row.saturating_sub(2), offset_in_item: px(0.) });
        }
    }

    fn merge_row(&self, rows: &MergeRows, index: usize, cx: &Context<Self>) -> Div {
        // The rows can outlive the file they were made for by one frame.
        let Some((edit, item)) = self.merge.as_ref().filter(|edit| edit.path == rows.path).zip(rows.rows.get(index)) else {
            return div();
        };
        let Some(segment) = edit.segments.get(item.segment) else {
            return div();
        };
        let wrap = self.merge_wrap_lines;
        let font_size = crate::tpx(self.session.preferences.ui_metrics.merge_code_font);
        let options = rows.options;
        let code = |text: &str, mut state: syntax::HighlightState, color: u32| {
            render_highlighted_code_line(text, &edit.path, options.tab_size, options.colors, &mut state, color, wrap)
        };
        let number = |number: usize, color: u32| label(format!("{number:>4}"), color).flex_shrink_0().whitespace_nowrap();
        let line = |number: Div, code: Div| {
            row().flex_1().min_w_0().items_start().px_2().gap_2().child(number).child(code)
        };
        let line_row = || div().flex().w_full().font_family(crate::code_font()).text_size(font_size);
        match (segment, item.kind) {
            (git::ConflictSegment::Common(lines), MergeRowKind::Common(at)) => line_row()
                .bg(rgb(0x181b21))
                .border_b_1()
                .border_color(rgb(0x1f232b))
                .child(
                    line(number(item.ours, 0x565f70), code(lines.get(at).map_or("", String::as_str), item.states[0], 0x9aa3b2))
                        .py(px(1.))
                        .border_r_1()
                        .border_color(rgb(BORDER)),
                )
                .child(line(number(item.theirs, 0x565f70), code(lines.get(at).map_or("", String::as_str), item.states[1], 0x9aa3b2)).py(px(1.))),
            (_, MergeRowKind::Hidden(count)) => div().w_full().child(
                div()
                    .id(("merge-expand-ctx", item.segment))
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
                        label(format!("⋯ {count} unchanged lines (click to expand) ⋯"), MUTED).text_size(crate::tpx(10.5)),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|app, _, _, cx| {
                            app.merge_expand_context = true;
                            cx.notify();
                        }),
                    ),
            ),
            (git::ConflictSegment::Conflict(hunk), kind) => {
                let active = hunk.id == edit.active_hunk;
                let (ours_on, theirs_on) = (hunk.choice.includes_ours(), hunk.choice.includes_theirs());
                let content = match kind {
                    MergeRowKind::Header => self.merge_hunk_header(hunk, item.segment, active, cx),
                    MergeRowKind::BaseTitle => {
                        let empty = hunk.base.as_ref().is_none_or(Vec::is_empty);
                        column()
                            .w_full()
                            .bg(rgb(0x1f222a))
                            .px_2p5()
                            .pt_1()
                            .child(
                                label("BASE (Common Ancestor)", 0xa78bfa)
                                    .text_size(crate::tpx(10.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .when(empty, |title| {
                                title.child(label("(empty in Base)", MUTED).text_size(crate::tpx(10.5)))
                            })
                    }
                    MergeRowKind::Base(at) => {
                        let text = hunk.base.as_ref().and_then(|base| base.get(at)).map_or("", String::as_str);
                        line_row().bg(rgb(0x1f222a)).child(line(number(at + 1, 0x6b7280), code(text, item.states[0], 0x9aa3b2)))
                    }
                    MergeRowKind::Side(at) => {
                        let side = |lines: &[String], missing, number_at, number_color, state, color| match lines.get(at) {
                            Some(text) => line(number(number_at, number_color), code(text, state, color)),
                            None if at == 0 => div().flex_1().min_w_0().px_2().child(label(missing, MUTED).text_size(crate::tpx(10.5))),
                            None => div().flex_1().min_w_0(),
                        };
                        let ours_text = if ours_on { 0xdcfce7 } else { TEXT };
                        let theirs_text = if theirs_on { 0xdbeafe } else { TEXT };
                        let edges = |side: Div| side.when(at == 0, |side| side.pt_1()).when(item.last, |side| side.pb_1());
                        line_row()
                            .child(
                                edges(side(&hunk.ours, "(no lines in Current)", item.ours, 0x5c7a6e, item.states[0], ours_text))
                                    .bg(rgb(if ours_on { 0x182b24 } else { 0x1b2028 }))
                                    .border_l_2()
                                    .border_color(rgb(if ours_on { GREEN } else { 0x3b4352 })),
                            )
                            .child(
                                edges(side(
                                    &hunk.theirs,
                                    "(no lines in Incoming)",
                                    item.theirs,
                                    0x627499,
                                    item.states[1],
                                    theirs_text,
                                ))
                                .bg(rgb(if theirs_on { 0x1b253a } else { 0x1b2028 }))
                                .border_l_2()
                                .border_color(rgb(if theirs_on { 0x7aa2f7 } else { 0x3b4352 })),
                            )
                    }
                    _ => div(),
                };
                let border = if active {
                    TEAL
                } else if hunk.choice.is_resolved() {
                    0x2e4a40
                } else {
                    0x6e5320
                };
                // The rows of a conflict form one card.
                let first = matches!(kind, MergeRowKind::Header);
                div().w_full().when(first, |card| card.pt_1p5()).when(item.last, |card| card.pb_1p5()).child(
                    div()
                        .w_full()
                        .overflow_hidden()
                        .border_x_1()
                        .border_color(rgb(border))
                        .when(first, |card| card.border_t_1().rounded_t_md())
                        .when(item.last, |card| card.border_b_1().rounded_b_md())
                        .child(content),
                )
            }
            _ => div(),
        }
    }

    fn merge_hunk_header(&self, hunk: &git::ConflictHunk, seg_idx: usize, is_active: bool, cx: &Context<Self>) -> Div {
        let (hid, choice) = (hunk.id, hunk.choice);
        let (ours_on, theirs_on) = (choice.includes_ours(), choice.includes_theirs());
        let (badge_txt, badge_fg, badge_bg) = match choice {
            git::HunkChoice::Unresolved => ("Unresolved", 0xf59e0b, 0x3b2f17),
            git::HunkChoice::Ours => ("Current (A)", GREEN, 0x1a352a),
            git::HunkChoice::Theirs => ("Incoming (B)", 0x7aa2f7, 0x1e2b45),
            git::HunkChoice::BothOursFirst => ("Both (A + B)", TEAL, 0x18343a),
            git::HunkChoice::BothTheirsFirst => ("Both (B + A)", TEAL, 0x18343a),
            git::HunkChoice::Neither => ("Neither (Removed)", 0xe87b7b, 0x3b2226),
        };

        let header = div()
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
        div().w_full().child(header)
    }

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

        let rows = self.merge_rows(edit);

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
                            app.close_merge_editor();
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
                                    simple("merge-prev-hunk", "◀", cx, |app| app.jump_merge_conflict(false))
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
                                    simple("merge-next-hunk", "▶", cx, |app| app.jump_merge_conflict(true))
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
                    .when(self.real(), |r| r.child(self.ai_merge_button("merge-ai", cx)))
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
                            if app.guard_merge_draft() {
                                return;
                            }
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
                    .overflow_hidden()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    // Only the rows on screen are drawn, however long the file is.
                    .child({
                        let entity = cx.entity();
                        gpui::list(self.merge_list.clone(), move |index, _, cx| {
                            entity.update(cx, |app, cx| app.merge_row(&rows, index, cx).into_any_element())
                        })
                        .size_full()
                    }),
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
                            app.close_merge_editor();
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
                            .flex()
                            .items_start()
                            .overflow_scroll()
                            .track_scroll(&self.merge_output_scroll)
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
                                Some(self.merge_output_scroll.clone()),
                                Some(self.merge_output_scroll.clone()),
                                self.reveal_cursor.clone(),
                                cx,
                            )),
                    ),
            )
    }
}
