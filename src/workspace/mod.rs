mod diff;
mod graph;
mod input;
mod inspector;
mod toolbar;

use super::*;
use gpui::{
    div, prelude::*, rgb, rgba, ClipboardItem, CursorStyle, Div, ElementId, KeyDownEvent, Pixels,
    SharedString, Stateful, Window,
};

pub(crate) const BACKGROUND: u32 = 0x1c1e23;
pub(crate) const PANEL: u32 = 0x282a31;
pub(crate) const HEADER: u32 = 0x34373e;
pub(crate) const BORDER: u32 = 0x3a404c;
pub(crate) const TEXT: u32 = 0xd3d6de;
pub(crate) const MUTED: u32 = 0x9ca4b2;
pub(crate) const TEAL: u32 = 0x48b8b1;
pub(crate) const SELECTED: u32 = 0x2c3d57;
pub(crate) const GREEN: u32 = 0x78c382;

pub(crate) fn row() -> Div {
    div().flex().items_center()
}

pub(crate) fn column() -> Div {
    div().flex().flex_col()
}

pub(crate) fn label(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_color(rgb(color)).child(text.into())
}

pub(crate) fn spacer() -> Div {
    div().flex_1()
}

fn palette_shortcut_applies(
    key: &gpui::Keystroke,
    in_modal: bool,
    palette_open: bool,
    dialog_open: bool,
) -> bool {
    (key.modifiers.platform || key.modifiers.control)
        && key.key.eq_ignore_ascii_case("p")
        && if in_modal { palette_open } else { !dialog_open }
}

fn titlebar_drag_area(area: Div) -> Div {
    area.on_mouse_down(gpui::MouseButton::Left, |event, window, cx| {
        cx.stop_propagation();
        match event.click_count {
            1 if !window.is_fullscreen() => window.start_window_move(),
            2 if !window.is_fullscreen() => window.zoom_window(),
            _ => {}
        }
    })
}

pub(crate) fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &Context<App>,
    run: impl Fn(&mut App, &mut Window, &mut Context<App>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .gap_1()
        .px_2()
        .min_h(px(24.))
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x414a5c)))
        .child(text.into())
        .on_click(cx.listener(move |app, _, window, cx| {
            app.editing = None;
            app.hovered_tab = None;
            run(app, window, cx);
            cx.notify();
        }))
}

pub(crate) fn simple(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &Context<App>,
    run: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    button(id, text, cx, move |app, _, _| run(app))
}

pub(crate) fn checkbox(
    id: impl Into<ElementId>,
    checked: bool,
    text: impl Into<SharedString>,
    cx: &Context<App>,
    run: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let has_text = !text.is_empty();
    let box_el = div()
        .size(px(16.))
        .flex_none()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if checked { 0x4c9be8 } else { 0x606b7d }))
        .bg(rgb(if checked { 0x3b82d6 } else { 0x1b1f27 }))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |b| {
            b.text_color(rgb(0xffffff))
                .text_size(crate::tpx(12.))
                .child("✓")
        });
    row()
        .id(id)
        .min_h(px(24.))
        .gap_2()
        .px_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x2b3240)))
        .child(box_el)
        .when(has_text, |r| r.child(label(text, TEXT)))
        .on_click(cx.listener(move |app, _, _, cx| {
            app.editing = None;
            run(app);
            cx.notify();
        }))
}

pub(crate) fn outlined(button: Stateful<Div>, active: bool) -> Stateful<Div> {
    button
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(if active { SELECTED } else { PANEL }))
}

impl App {
    pub(super) fn run_updates(&self, window: &mut Window, cx: &mut Context<Self>) {
        window
            .spawn(cx, async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let done = cx.update(|window, cx| {
                    let Some(root) = window.root::<App>().flatten() else {
                        return true;
                    };
                    let path = root.update(cx, |app, cx| {
                        if app.poll_gitlab_timers() {
                            cx.notify();
                        }
                        if (app.task.is_some()
                            || !app.toasts.is_empty()
                            || app.has_pending_gitlab_work())
                            && app.poll()
                        {
                            cx.notify();
                        }
                        if app.poll_bg_sync() {
                            cx.notify();
                        }
                        if app.terminal_open && app.poll_terminal() {
                            cx.notify();
                        }
                        if app.task.is_some() {
                            return None;
                        }
                        if let Some((revision, path)) = app.shot_diff.take() {
                            let Some(index) = app
                                .repo
                                .commits
                                .iter()
                                .position(|commit| commit.id == revision)
                            else {
                                eprintln!("Screenshot commit was not found: {revision}");
                                std::process::exit(1);
                            };
                            app.select_commit(index);
                            app.select_file(path, false);
                            cx.notify();
                        }
                        app.shot.take()
                    });
                    if let Some(path) = path {
                        window.draw(cx).clear();
                        if let Err(error) = capture(window, &path) {
                            eprintln!("Screenshot failed: {error}");
                            std::process::exit(1);
                        }
                        cx.quit();
                        return true;
                    }
                    false
                });
                if done.unwrap_or(true) {
                    break;
                }
            })
            .detach();
    }

    pub(crate) fn zoom_scale(&self) -> f32 {
        self.session.preferences.zoom_percent.clamp(50, 200) as f32 / 100.0
    }

    pub(crate) fn set_zoom(&mut self, percent: u16) {
        let next = percent.clamp(50, 200);
        if self.session.preferences.zoom_percent == next {
            return;
        }
        self.session.preferences.zoom_percent = next;
        // Re-measure virtualized diff list rows for the updated font size / row height.
        let count = self.comparison_list.item_count();
        if count > 0 {
            let top = self.comparison_list.logical_scroll_top();
            self.comparison_list.reset(count);
            self.comparison_list.scroll_to(gpui::ListOffset {
                item_ix: top.item_ix.min(count.saturating_sub(1)),
                offset_in_item: px(0.),
            });
        }
        self.save();
    }

    pub(crate) fn adjust_zoom(&mut self, delta: i16) {
        let cur = self.session.preferences.zoom_percent.clamp(50, 200) as i16;
        let next = (cur + delta).clamp(50, 200) as u16;
        self.set_zoom(next);
    }

    fn resolve(&mut self) {
        if let Some(file) = self.repo.files.iter().find(|file| file.is_conflicted()) {
            self.resolve_file(file.path.clone());
        } else if self.repo.has_conflicts() {
            self.notice = "Resolve the conflicts with invalid UTF-8 paths in the terminal.".into();
            self.error = true;
        } else {
            self.notice = "No merge conflicts in this repository".into();
        }
    }

    pub(crate) fn resolve_file(&mut self, path: String) {
        if self.task.is_some() {
            return;
        }
        self.working_tree();
        match git::ConflictEdit::open(&self.repo.root, path) {
            Ok(edit) => self.merge = Some(edit),
            Err(error) => {
                self.notice = format!("{error} Try the external merge tool.");
                self.error = true;
            }
        }
    }

    fn resolve_conflict_side(&mut self, path: &str, use_theirs: bool) {
        if !self.real() || self.task.is_some() {
            return;
        }
        match git::resolve_conflict_side(&self.repo.root, path, use_theirs) {
            Ok(_) => {
                if self.merge.as_ref().is_some_and(|edit| edit.path == path) {
                    self.merge = None;
                }
                self.action("Resolve conflict", &[]);
            }
            Err(error) => {
                self.notice = error;
                self.error = true;
            }
        }
    }

    fn external_merge(&mut self, path: &str) {
        let mut args = vec!["--literal-pathspecs"];
        if self.session.preferences.delete_orig_files {
            args.extend(["-c", "mergetool.keepBackup=false"]);
        }
        args.extend(["mergetool", "--no-prompt"]);
        if let Some(tool) = crate::git_difftool_name(&self.session.preferences.external_merge_tool) {
            args.extend(["--tool", tool]);
        }
        args.extend(["--", path]);
        self.action("External merge", &args);
    }

    pub(crate) fn save_merge_conflict(&mut self) {
        if self.task.is_some() {
            return;
        }
        let Some(edit) = &self.merge else {
            return;
        };
        let path = edit.path.clone();
        match edit.save(&self.repo.root) {
            Ok(()) => {
                self.merge = None;
                self.show_toast(
                    ToastVariant::Success,
                    "Conflict Resolved",
                    format!("Saved and staged {path}"),
                    3000,
                );
                self.action("Resolve conflict", &["add", "--", &path]);
            }
            Err(error) => {
                self.notice = error.to_string();
                self.error = true;
                self.show_toast(ToastVariant::Error, "Cannot Save Resolution", error, 4500);
            }
        }
    }

    fn merge_conflict_modal(&self, edit: &git::ConflictEdit, cx: &Context<Self>) -> Div {
        let total = edit.total_hunks();
        let resolved = edit.resolved_hunks();
        let no_markers = !edit.has_conflict_markers();
        let all_resolved = (total > 0 && resolved == total) || no_markers;
        let path = edit.path.clone();
        let ours_label = edit.ours_label.clone();
        let theirs_label = edit.theirs_label.clone();
        let output_lines = edit.text.lines().count();

        let mut body = column().w_full().gap_1();
        let mut line_no: usize = 1;
        for (seg_idx, seg) in edit.segments.iter().enumerate() {
            match seg {
                git::ConflictSegment::Common(lines) => {
                    let n = lines.len();
                    let render_common_line = |ln: usize, text: &str| {
                        row()
                            .w_full()
                            .bg(rgb(0x181b21))
                            .border_b_1()
                            .border_color(rgb(0x1f232b))
                            .font_family(crate::code_font())
                            .text_size(crate::tpx(11.))
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .px_2()
                                    .py(px(1.))
                                    .gap_2()
                                    .border_r_1()
                                    .border_color(rgb(BORDER))
                                    .overflow_hidden()
                                    .child(
                                        label(format!("{ln:>4}"), 0x565f70)
                                            .flex_shrink_0()
                                            .whitespace_nowrap(),
                                    )
                                    .child(
                                        label(text.to_string(), 0x9aa3b2)
                                            .whitespace_nowrap()
                                            .overflow_hidden(),
                                    ),
                            )
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .px_2()
                                    .py(px(1.))
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(
                                        label(format!("{ln:>4}"), 0x565f70)
                                            .flex_shrink_0()
                                            .whitespace_nowrap(),
                                    )
                                    .child(
                                        label(text.to_string(), 0x9aa3b2)
                                            .whitespace_nowrap()
                                            .overflow_hidden(),
                                    ),
                            )
                    };
                    if n <= 10 {
                        for (idx, text) in lines.iter().enumerate() {
                            body = body.child(render_common_line(line_no + idx, text));
                        }
                    } else {
                        for (idx, text) in lines.iter().take(4).enumerate() {
                            body = body.child(render_common_line(line_no + idx, text));
                        }
                        let skipped = n - 8;
                        body = body.child(
                            row()
                                .w_full()
                                .h(px(22.))
                                .justify_center()
                                .items_center()
                                .bg(rgb(0x1d2129))
                                .border_y_1()
                                .border_color(rgb(0x2b313d))
                                .child(
                                    label(format!("⋯ {skipped} unchanged lines ⋯"), MUTED)
                                        .text_size(crate::tpx(10.5)),
                                ),
                        );
                        for (offset, text) in lines[n - 4..].iter().enumerate() {
                            body = body.child(render_common_line(line_no + (n - 4) + offset, text));
                        }
                    }
                    line_no += n;
                }
                git::ConflictSegment::Conflict(hunk) => {
                    let hid = hunk.id;
                    let choice = hunk.choice;
                    let ours_on = choice.includes_ours();
                    let theirs_on = choice.includes_theirs();
                    let (badge_txt, badge_fg, badge_bg) = match choice {
                        git::HunkChoice::Unresolved => ("Unresolved", 0xf59e0b, 0x3b2f17),
                        git::HunkChoice::Ours => ("Ours", GREEN, 0x1a352a),
                        git::HunkChoice::Theirs => ("Theirs", 0x7aa2f7, 0x1e2b45),
                        git::HunkChoice::BothOursFirst => ("Both (Ours + Theirs)", TEAL, 0x18343a),
                        git::HunkChoice::BothTheirsFirst => ("Both (Theirs + Ours)", TEAL, 0x18343a),
                        git::HunkChoice::Neither => ("Neither (Removed)", 0xe87b7b, 0x3b2226),
                    };

                    let hunk_header = row()
                        .w_full()
                        .h(px(30.))
                        .px_2p5()
                        .gap_1p5()
                        .items_center()
                        .bg(rgb(0x232833))
                        .border_b_1()
                        .border_color(rgb(0x343c4a))
                        .child(
                            label(format!("Conflict #{}", hid + 1), TEXT)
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
                                .child(if ours_on { "✓ Ours" } else { "Ours" })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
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
                                .child(if theirs_on { "✓ Theirs" } else { "Theirs" })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, _, _, cx| {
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
                                        if let Some(edit) = &mut app.merge {
                                            edit.set_hunk_choice(hid, git::HunkChoice::Neither);
                                        }
                                        cx.notify();
                                    }),
                                ),
                        );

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
                        .text_size(crate::tpx(self.session.preferences.ui_metrics.merge_code_font))
                        .when(hunk.ours.is_empty(), |col| {
                            col.child(label("(no lines in Ours)", MUTED).text_size(crate::tpx(10.5)))
                        })
                        .children(hunk.ours.iter().enumerate().map(|(i, line)| {
                            row()
                                .w_full()
                                .gap_2()
                                .overflow_hidden()
                                .child(
                                    label(format!("{:>3}", i + 1), 0x5c7a6e)
                                        .flex_shrink_0()
                                        .whitespace_nowrap(),
                                )
                                .child(
                                    label(line.clone(), if ours_on { 0xdcfce7 } else { TEXT })
                                        .whitespace_nowrap()
                                        .overflow_hidden(),
                                )
                        }));

                    let theirs_col = column()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(if theirs_on { 0x1b253a } else { 0x1b2028 }))
                        .border_l_2()
                        .border_color(rgb(if theirs_on { 0x7aa2f7 } else { 0x3b4352 }))
                        .py_1()
                        .px_2()
                        .font_family(crate::code_font())
                        .text_size(crate::tpx(self.session.preferences.ui_metrics.merge_code_font))
                        .when(hunk.theirs.is_empty(), |col| {
                            col.child(label("(no lines in Theirs)", MUTED).text_size(crate::tpx(10.5)))
                        })
                        .children(hunk.theirs.iter().enumerate().map(|(i, line)| {
                            row()
                                .w_full()
                                .gap_2()
                                .overflow_hidden()
                                .child(
                                    label(format!("{:>3}", i + 1), 0x627499)
                                        .flex_shrink_0()
                                        .whitespace_nowrap(),
                                )
                                .child(
                                    label(line.clone(), if theirs_on { 0xdbeafe } else { TEXT })
                                        .whitespace_nowrap()
                                        .overflow_hidden(),
                                )
                        }));

                    let hunk_card = column()
                        .w_full()
                        .my_1()
                        .rounded_md()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(if choice.is_resolved() {
                            0x2e4a40
                        } else {
                            0x6e5320
                        }))
                        .child(hunk_header)
                        .when_some(hunk.base.as_ref(), |card, base_lines| {
                            card.child(
                                column()
                                    .w_full()
                                    .bg(rgb(0x1f222a))
                                    .border_b_1()
                                    .border_color(rgb(0x2f3542))
                                    .px_2p5()
                                    .py_1()
                                    .font_family(crate::code_font())
                                    .text_size(crate::tpx(10.5))
                                    .child(label("Base (Common Ancestor):", MUTED).text_size(crate::tpx(10.)))
                                    .children(base_lines.iter().take(6).map(|l| {
                                        label(l.clone(), 0x8d96a6).whitespace_nowrap()
                                    })),
                            )
                        })
                        .child(row().w_full().items_start().child(ours_col).child(theirs_col));

                    body = body.child(hunk_card);
                    line_no += hunk.ours.len().max(hunk.theirs.len()).max(1);
                }
            }
        }

        column()
            .w(px(1080.))
            .max_w_full()
            .h(px(690.))
            .max_h_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(
                row()
                    .h(px(42.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_2()
                    .items_center()
                    .bg(rgb(HEADER))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(label("!", 0xf59e0b).font_weight(gpui::FontWeight::BOLD))
                    .child(
                        label(format!("3-Way Merge Editor · {path}"), TEXT)
                            .text_size(crate::tpx(13.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(if all_resolved { 0x1a352a } else { 0x3b2f17 }))
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(if all_resolved { GREEN } else { 0xf59e0b }))
                            .child(if total == 0 {
                                "Manual edit mode".to_string()
                            } else if all_resolved {
                                format!("All {total} conflicts resolved")
                            } else {
                                format!("{resolved} / {total} conflicts resolved")
                            }),
                    )
                    .child(spacer())
                    .child(outlined(
                        simple("merge-all-ours", "All Ours", cx, |app| {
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
                        .text_size(crate::tpx(11.)),
                        false,
                    ))
                    .child(outlined(
                        simple("merge-all-theirs", "All Theirs", cx, |app| {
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
                        .text_size(crate::tpx(11.)),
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
                        .text_size(crate::tpx(11.)),
                        false,
                    ))
                    .child(outlined(
                        simple("merge-reset", "Reset", cx, |app| {
                            if let Some(edit) = &mut app.merge {
                                edit.reset_choices();
                            }
                        })
                        .text_size(crate::tpx(11.)),
                        false,
                    ))
                    .child(outlined(
                        simple("ext-mergetool", "External Tool", cx, |app| {
                            if let Some(path) = app.merge.as_ref().map(|edit| edit.path.clone()) {
                                app.external_merge(&path);
                                if app.task.is_some() {
                                    app.merge = None;
                                }
                            }
                        })
                        .text_size(crate::tpx(11.)),
                        false,
                    ))
                    .child(simple("close-merge-x", "✕", cx, |app| app.merge = None)),
            )
            .child(
                row()
                    .h(px(26.))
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
                            .child(label("OURS (A)", GREEN).font_weight(gpui::FontWeight::SEMIBOLD))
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
                            .child(label("THEIRS (B)", 0x7aa2f7).font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(label(theirs_label, MUTED).truncate()),
                    ),
            )
            .child(
                div()
                    .id("merge-hunks-scroll")
                    .flex_1()
                    .min_h(px(180.))
                    .p_2()
                    .bg(rgb(BACKGROUND))
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                column()
                    .h(px(self.session.preferences.ui_metrics.merge_output_h))
                    .flex_shrink_0()
                    .border_t_2()
                    .border_color(rgb(0x364052))
                    .bg(rgb(0x161920))
                    .child(
                        row()
                            .h(px(28.))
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
                                label(format!("{output_lines} lines · click below to edit manually"), MUTED)
                                    .text_size(crate::tpx(10.5)),
                            ),
                    )
                    .child(
                        div()
                            .id("merge-scroll")
                            .flex_1()
                            .min_h_0()
                            .p_2()
                            .overflow_scroll()
                            .font_family(crate::code_font())
                            .text_size(crate::tpx(self.session.preferences.ui_metrics.merge_code_font))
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
            .child(
                row()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_2()
                    .items_center()
                    .bg(rgb(HEADER))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label(
                            "Select Ours/Theirs/Both per conflict or edit Output directly · Cmd+S to save",
                            MUTED,
                        )
                        .text_size(crate::tpx(11.)),
                    )
                    .child(spacer())
                    .child(outlined(
                        simple("cancel-merge", "Cancel", cx, |app| app.merge = None),
                        false,
                    ))
                    .child(
                        simple("save-merge", "Save & Mark Resolved", cx, |app| {
                            app.save_merge_conflict();
                        })
                        .bg(rgb(0x1f6f4a))
                        .text_color(rgb(0xffffff))
                        .px_3()
                        .py_1()
                        .rounded_md(),
                    ),
            )
    }

    pub(crate) fn has_modal_open(&self) -> bool {
        self.palette_open
            || self.shortcuts_open
            || self.reflog_entries.is_some()
            || self.interactive_rebase.is_some()
            || self.stats_contributors.is_some()
            || self.gitflow_open
            || self.lfs_open
            || self.bisect_open
            || self.git_config_entries.is_some()
            || self.grep_open
            || self.actions_open
            || self.dialog.is_some()
    }

    /// True when any focused modal, popover, or context menu is open (intentionally excluding
    /// the non-modal UI tuner so users can navigate the window while tuning metrics).
    pub(crate) fn has_focused_popup(&self) -> bool {
        self.has_modal_open()
            || self.ai_compose.is_some()
            || (self.repo_menu_open && !self.settings)
            || (self.branch_menu_open && !self.settings)
            || (self.pull_menu_open && !self.settings)
            || self.commit_menu.is_some()
            || self.file_menu.is_some()
            || self.ref_menu.is_some()
            || self.tab_menu.is_some()
            || self.diff_line_menu.is_some()
    }

    pub(crate) fn is_editing_active_popup(&self) -> bool {
        match self.editing {
            Some(Field::PaletteQuery) => self.palette_open,
            Some(Field::GitFlowName) => self.gitflow_open,
            Some(Field::ConfigKey | Field::ConfigVal) => self.git_config_entries.is_some(),
            Some(Field::GrepQuery) => self.grep_open,
            Some(Field::Value | Field::Extra | Field::CloneRepoSearch) => self.dialog.is_some(),
            Some(Field::BranchSearch) => self.branch_menu_open && !self.settings,
            _ => false,
        }
    }

    pub(crate) fn handle_popup_text_drag_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some((field, layout, masked)) = self.dragging_text.clone() {
            if event.pressed_button != Some(gpui::MouseButton::Left) {
                self.dragging_text = None;
                return;
            }
            if let Some(text) = self.field_text(field) {
                let idx = Self::text_index_from_position(&layout, text, masked, event.position);
                if self.cursor != idx {
                    self.cursor = idx;
                    cx.notify();
                }
            }
        }
    }

    fn popup_backdrop(
        &self,
        id: &'static str,
        track_focus: bool,
        on_dismiss: impl Fn(&mut Self) + Copy + 'static,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .when(track_focus, |d| d.track_focus(&self.modal_focus))
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    on_dismiss(app);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    on_dismiss(app);
                    cx.notify();
                }),
            )
            .on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, _, cx| {
                app.handle_popup_text_drag_move(event, cx);
                cx.stop_propagation();
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.dragging_text = None;
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(gpui::MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(gpui::MouseButton::Middle, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll_wheel(|_, _, cx| {
                cx.stop_propagation();
            })
    }

    fn modal(&self, cx: &Context<Self>) -> Option<Div> {
        let form = column()
            .w(px(440.))
            .max_h_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3();
        if self.palette_open {
            return Some(self.command_palette_modal(cx));
        }
        if self.shortcuts_open {
            return Some(self.shortcuts_modal(cx));
        }
        if self.reflog_entries.is_some() {
            return Some(self.reflog_modal(cx));
        }
        if self.interactive_rebase.is_some() {
            return Some(self.interactive_rebase_modal(cx));
        }
        if self.stats_contributors.is_some() {
            return Some(self.repo_stats_modal(cx));
        }
        if self.gitflow_open {
            return Some(self.gitflow_modal(cx));
        }
        if self.lfs_open {
            return Some(self.lfs_modal(cx));
        }
        if self.bisect_open {
            return Some(self.bisect_modal(cx));
        }
        if self.git_config_entries.is_some() {
            return Some(self.git_config_modal(cx));
        }
        if self.grep_open {
            return Some(self.grep_modal(cx));
        }
        if self.actions_open {
            return Some(
                form.child(label("Repository actions", TEXT).text_size(crate::tpx(18.)))
                    .children(
                        [
                            "Open repository",
                            "Clone repository",
                            "Initialize repository",
                            "Merge branch",
                            "Resolve conflicts",
                            "Fetch",
                            "Force push (with lease)",
                            "Apply patch…",
                            "Git Config…",
                            "Git Flow…",
                            "Git LFS…",
                            "Git Bisect…",
                            "View reflog",
                            "Repository statistics",
                            "Add worktree",
                            "Refresh",
                            "Create tag",
                            "Add remote",
                        ]
                        .into_iter()
                        .map(|name| {
                            simple(name, name, cx, move |app| {
                                app.actions_open = false;
                                match name {
                                    "Open repository" => app.pick_open(),
                                    "Initialize repository" => app.pick_init(),
                                    "Resolve conflicts" => app.resolve(),
                                    "Apply patch…" => app.pick_apply_patch(),
                                    "Git Config…" => app.open_git_config(),
                                    "Git Flow…" => {
                                        app.gitflow_open = true;
                                        app.gitflow_name.clear();
                                    }
                                    "Git LFS…" => app.lfs_open = true,
                                    "Git Bisect…" => app.bisect_open = true,
                                    "View reflog" => app.open_reflog(),
                                    "Repository statistics" => app.open_repo_stats(),
                                    "Fetch" => {
                                        let args = PullMode::FetchAll
                                            .args(app.session.preferences.auto_prune);
                                        app.action("Fetch", &args);
                                    }
                                    "Force push (with lease)" => app.dialog(
                                        "Force push (with lease)",
                                        "Force push current branch using --force-with-lease?",
                                    ),
                                    "Refresh" => app.refresh_workspace_and_gitlab(),
                                    _ => app.dialog(name, ""),
                                }
                            })
                        }),
                    ),
            );
        }
        let dialog = self.dialog.as_ref()?;
        let kind = dialog.kind.as_str();
        let input = matches!(
            kind,
            "Create branch"
                | "Create branch at commit"
                | "Create branch from stash"
                | "Rename branch"
                | "Create tag"
                | "Create tag at commit"
                | "Add remote"
                | "Edit remote URL"
                | "Add worktree"
                | "Add submodule"
                | "Add to .gitignore"
                | "Save stash"
                | "Edit stash message"
                | "Clone repository"
                | "Merge branch"
                | "Git Credentials"
        );
        let extra = matches!(
            kind,
            "Add remote"
                | "Edit remote URL"
                | "Clone repository"
                | "Add worktree"
                | "Add submodule"
                | "Create tag"
                | "Create tag at commit"
                | "Git Credentials"
        );
        let extra_required = matches!(
            kind,
            "Add remote"
                | "Edit remote URL"
                | "Clone repository"
                | "Add worktree"
                | "Add submodule"
                | "Git Credentials"
        );
        let branch_actions = kind == "Branch actions";
        let remote_branch_actions = kind == "Remote branch actions";
        let tag_actions = kind == "Tag actions";
        let worktree_actions = kind == "Worktree actions";
        let commit_actions = kind == "Commit actions";
        let stash_actions = kind == "Stash actions";
        let commit_failed = kind == "Commit Failed";
        let details = commit_failed
            || matches!(
                kind,
                "Details" | "Stash preview"
            );
        let output_rows = if commit_failed {
            terminal::command_output_rows(&dialog.value)
        } else {
            Vec::new()
        };
        let valid = (!input || !dialog.value.trim().is_empty() || kind == "Save stash")
            && (!extra_required || !dialog.extra.trim().is_empty());
        let form = form.child(label(dialog.kind.clone(), TEXT).text_size(crate::tpx(18.)));
        if branch_actions
            || remote_branch_actions
            || tag_actions
            || worktree_actions
            || commit_actions
            || stash_actions
        {
            let commands = if branch_actions {
                &[
                    "Checkout branch",
                    "Set upstream & push",
                    "Solo branch",
                    "Copy branch name",
                    "Rename branch",
                    "Merge branch",
                    "Rebase onto branch",
                    "Delete branch",
                    "Force delete branch",
                ][..]
            } else if remote_branch_actions {
                &[
                    "Checkout remote branch",
                    "Copy branch name",
                    "Merge branch",
                    "Rebase onto branch",
                    "Delete remote branch",
                    "Edit remote URL",
                    "Remove remote",
                ][..]
            } else if tag_actions {
                &["Checkout tag", "Push tag", "Delete tag"][..]
            } else if worktree_actions {
                &["Open worktree", "Remove worktree"][..]
            } else if stash_actions {
                &[
                    "Preview changes",
                    "Apply stash",
                    "Pop stash",
                    "Create branch from stash",
                    "Drop stash",
                ][..]
            } else {
                &[
                    "Checkout commit",
                    "Compare with HEAD",
                    "Create branch at commit",
                    "Interactive rebase from here",
                    "Cherry-pick commit",
                    "Revert commit",
                    "Create tag at commit",
                    "Reset Soft",
                    "Reset Mixed",
                    "Reset Hard",
                ][..]
            };
            let value = if commit_actions {
                self.selected
                    .and_then(|index| self.repo.commits.get(index))
                    .map(|commit| commit.id.clone())
                    .unwrap_or_default()
            } else {
                dialog.value.clone()
            };
            return Some(
                form.children(commands.iter().map(|&name| {
                    let value = value.clone();
                    button(name, name, cx, move |app, _, cx| match name {
                        "Preview changes" => app.preview_stash(&value),
                        "Open worktree" => {
                            app.dialog = None;
                            app.open(value.clone());
                        }
                        "Solo branch" => {
                            app.dialog = None;
                            app.solo_branch(&value, remote_branch_actions);
                        }
                        "Copy branch name" => {
                            app.dialog = None;
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                            app.notice = format!("Copied branch name: {value}");
                            app.error = false;
                        }
                        "Edit remote URL" | "Remove remote" => {
                            match git::remote_branch_target(&app.repo.root, &value) {
                                Ok((remote, _)) => {
                                    app.dialog(name, &remote);
                                    if name == "Edit remote URL" {
                                        let url = git::remote_url(&app.repo.root, &remote);
                                        if let Some(d) = &mut app.dialog {
                                            d.extra = url;
                                        }
                                    }
                                }
                                Err(error) => {
                                    app.dialog = None;
                                    app.notice = error;
                                    app.error = true;
                                }
                            }
                        }
                        "Merge branch" | "Rebase onto branch" if remote_branch_actions => {
                            app.dialog(name, &format!("refs/remotes/{value}"));
                        }
                        "Compare with HEAD" => {
                            app.dialog = None;
                            app.compare_commit_with_head(&value);
                        }
                        "Interactive rebase from here" => {
                            app.dialog = None;
                            app.open_interactive_rebase(&value);
                        }
                        "Create branch at commit" | "Create branch from stash" => {
                            app.dialog(name, "");
                            if let Some(dialog) = &mut app.dialog {
                                dialog.extra.clone_from(&value);
                            }
                        }
                        "Rename branch" => {
                            app.dialog(name, &value);
                            if let Some(dialog) = &mut app.dialog {
                                dialog.extra.clone_from(&value);
                            }
                        }
                        "Create tag at commit" => app.dialog(name, ""),
                        _ => app.dialog(name, &value),
                    })
                }))
                .when(commit_actions && self.real(), |form| {
                    form.child(button(
                        "save-commit-patch",
                        "Save as Patch…",
                        cx,
                        |app, _, cx| {
                            app.save_commit_patch(cx);
                        },
                    ))
                    .child(button(
                        "export-commit-zip",
                        "Export Snapshot as Zip…",
                        cx,
                        |app, _, cx| {
                            app.save_commit_archive(cx);
                        },
                    ))
                })
                .child(simple("cancel", "Cancel", cx, |app| app.dialog = None)),
            );
        }
        let is_destructive = matches!(
            kind,
            "Reset Hard"
                | "Discard all changes"
                | "Discard file changes"
                | "Delete branch"
                | "Force delete branch"
                | "Delete remote branch"
                | "Delete tag"
                | "Delete tag from remote"
                | "Remove worktree"
                | "Clear all stashes"
                | "Drop stash"
                | "Drop commit"
                | "Force push (with lease)"
        );
        let confirm_label = match kind {
            "Clone repository" => "Clone the repo!",
            "Git Credentials" => "Sign In & Retry",
            "Create branch" | "Create branch at commit" | "Create branch from stash" => "Create Branch",
            "Rename branch" => "Rename Branch",
            "Create tag" | "Create tag at commit" => "Create Tag",
            "Save stash" => "Save Stash",
            "Edit stash message" => "Save Message",
            "Merge branch" => "Merge Branch",
            "Add remote" => "Add Remote",
            "Edit remote URL" => "Save URL",
            "Add worktree" => "Add Worktree",
            "Add submodule" => "Add Submodule",
            "Add to .gitignore" => "Add Pattern",
            "Discard all changes" => "Discard All",
            "Discard file changes" => "Discard Changes",
            "Drop commit" => "Drop Commit",
            "Reset Hard" => "Reset Hard",
            _ => "Continue",
        };
        let modal_w = if commit_failed {
            px(700.)
        } else if kind == "Clone repository" {
            px(600.)
        } else if matches!(
            kind,
            "Git Credentials"
                | "Add remote"
                | "Edit remote URL"
                | "Add worktree"
                | "Add submodule"
        ) || details {
            px(540.)
        } else {
            px(460.)
        };
        let header = row()
            .px_5()
            .py_3()
            .bg(rgb(0x272d3a))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(label(dialog.kind.clone(), TEXT).text_size(crate::tpx(16.)))
            .child(spacer())
            .child(
                simple("dialog-close-x", "×", cx, |app| {
                    app.dialog = None;
                    app.editing = None;
                })
                .text_size(crate::tpx(16.))
                .text_color(rgb(MUTED)),
            );
        let card = column()
            .w(modal_w)
            .max_h_full()
            .bg(rgb(0x212631))
            .border_1()
            .border_color(rgb(0x3b4458))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(header);
        let value_field_label = match kind {
            "Clone repository" => "Repository URL".to_string(),
            "Add submodule" => "Submodule repository URL".to_string(),
            "Git Credentials" => "Username".to_string(),
            "Add worktree" => "Worktree folder path".to_string(),
            "Add to .gitignore" => "Ignore pattern".to_string(),
            "Save stash" => "Stash message (optional)".to_string(),
            "Edit stash message" => "Stash message".to_string(),
            "Merge branch" => {
                let target_branch = if self.repo.branch.is_empty() {
                    "HEAD"
                } else {
                    self.repo.branch.as_str()
                };
                format!("Branch to merge into {target_branch}")
            }
            "Add remote" | "Edit remote URL" => "Remote name".to_string(),
            "Create tag" | "Create tag at commit" => "Tag name".to_string(),
            "Create branch"
            | "Create branch at commit"
            | "Create branch from stash"
            | "Rename branch" => "Branch name".to_string(),
            _ => "Name".to_string(),
        };
        let extra_field_label = match kind {
            "Clone repository" => "Where to clone to",
            "Add submodule" => "Local path inside repository",
            "Git Credentials" => "Password or Personal Access Token",
            "Add worktree" => "Branch or commit",
            "Create tag" | "Create tag at commit" => "Annotation message (optional)",
            _ => "Remote URL",
        };
        let auth_url_hint = self
            .pending_auth_retry
            .as_ref()
            .map(|c| c.url_hint.clone())
            .filter(|u| !u.is_empty());
        let is_clone_gitlab_tab = kind == "Clone repository" && dialog.clone_source_tab == "GitLab";
        let body = column()
            .px_5()
            .py_4()
            .gap_3p5()
            .when(kind == "Clone repository", |col| {
                col.child(
                    row()
                        .gap_1p5()
                        .pb_2()
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(outlined(
                            simple("clone-tab-url", "Clone with URL", cx, |app| {
                                if let Some(d) = app.dialog.as_mut() {
                                    d.clone_source_tab = "URL";
                                }
                                app.editing = Some(Field::Value);
                            })
                            .text_size(crate::tpx(12.)),
                            !is_clone_gitlab_tab,
                        ))
                        .child(outlined(
                            simple("clone-tab-gitlab", "", cx, |app| {
                                if let Some(d) = app.dialog.as_mut() {
                                    d.clone_source_tab = "GitLab";
                                }
                                app.load_gitlab_keychain_status();
                                if app.gitlab_has_saved_token
                                    && !app.gitlab_browse_loaded
                                    && !app.gitlab_browse_loading
                                {
                                    app.fetch_gitlab_browse_projects();
                                }
                                app.editing = Some(Field::CloneRepoSearch);
                            })
                            .gap_1p5()
                            .text_size(crate::tpx(12.))
                            .child(icons::icon("icons/cloud.svg", 12., TEAL))
                            .child(label("GitLab", TEXT)),
                            is_clone_gitlab_tab,
                        )),
                )
            })
            .when(is_clone_gitlab_tab, |col| {
                let gl_connected = self.gitlab_has_saved_token;
                let gl_query = dialog.clone_repo_search.trim().to_lowercase();
                let filtered: Vec<gitlab::GitLabProject> = self
                    .gitlab_browse_projects
                    .iter()
                    .filter(|p| {
                        gl_query.is_empty()
                            || p.path_with_namespace.to_lowercase().contains(&gl_query)
                            || p.name.to_lowercase().contains(&gl_query)
                            || p.description
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&gl_query)
                    })
                    .cloned()
                    .collect();
                let selected_id = dialog.clone_selected_project.as_ref().map(|p| p.id);
                let search_focused = self.editing == Some(Field::CloneRepoSearch);
                col.child(
                    column()
                        .gap_2()
                        .child(
                            row()
                                .gap_2()
                                .items_center()
                                .child(
                                    label("Repository to clone", MUTED)
                                        .text_size(crate::tpx(12.))
                                        .flex_1(),
                                )
                                .when(gl_connected, |r| {
                                    r.child(
                                        simple(
                                            "clone-gitlab-refresh",
                                            if self.gitlab_browse_loading {
                                                "Loading…"
                                            } else {
                                                "Refresh"
                                            },
                                            cx,
                                            |app| {
                                                app.fetch_gitlab_browse_projects();
                                            },
                                        )
                                        .text_size(crate::tpx(11.))
                                        .text_color(rgb(TEAL)),
                                    )
                                }),
                        )
                        .when(!gl_connected, |c| {
                            c.child(
                                column()
                                    .p_3()
                                    .gap_2()
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        label(
                                            "Connect your GitLab account in Preferences → Integrations to browse and clone your known repositories.",
                                            MUTED,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                    .child(
                                        row().child(outlined(
                                            simple(
                                                "clone-gitlab-open-settings",
                                                "Open GitLab Settings…",
                                                cx,
                                                |app| {
                                                    app.dialog = None;
                                                    app.open_preferences();
                                                    app.prefs_section = "Integrations";
                                                    app.load_gitlab_keychain_status();
                                                },
                                            )
                                            .text_size(crate::tpx(11.5)),
                                            true,
                                        )),
                                    ),
                            )
                        })
                        .when(gl_connected, |c| {
                            c.child(
                                row()
                                    .h(px(30.))
                                    .px_2p5()
                                    .gap_1p5()
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(if search_focused {
                                        0x5b82c4
                                    } else {
                                        BORDER
                                    }))
                                    .child(
                                        self.borderless_input(
                                            Field::CloneRepoSearch,
                                            "Filter GitLab repositories…",
                                            &dialog.clone_repo_search,
                                            false,
                                            cx,
                                        )
                                        .flex_1()
                                        .h_full(),
                                    )
                                    .when(!dialog.clone_repo_search.is_empty(), |r| {
                                        r.child(
                                            simple("clone-gitlab-clear", "×", cx, |app| {
                                                if let Some(d) = app.dialog.as_mut() {
                                                    d.clone_repo_search.clear();
                                                }
                                            })
                                            .px_1()
                                            .text_color(rgb(MUTED)),
                                        )
                                    }),
                            )
                            .when_some(self.gitlab_browse_error.as_ref(), |c, err| {
                                c.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(11.5)))
                            })
                            .child(
                                column()
                                    .id("clone-gitlab-repos-scroll")
                                    .h(px(176.))
                                    .overflow_y_scroll()
                                    .p_1()
                                    .gap_1()
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .when(
                                        !self.gitlab_browse_loading
                                            && filtered.is_empty()
                                            && self.gitlab_browse_error.is_none(),
                                        |list| {
                                            list.child(
                                                label(
                                                    "No GitLab repositories match your filter.",
                                                    MUTED,
                                                )
                                                .p_2()
                                                .text_size(crate::tpx(11.5)),
                                            )
                                        },
                                    )
                                    .when(
                                        self.gitlab_browse_loading && filtered.is_empty(),
                                        |list| {
                                            list.child(
                                                label("Loading GitLab repositories…", MUTED)
                                                    .p_2()
                                                    .text_size(crate::tpx(11.5)),
                                            )
                                        },
                                    )
                                    .children(filtered.into_iter().enumerate().map(|(idx, proj)| {
                                        let is_sel = selected_id == Some(proj.id);
                                        let mut meta = Vec::new();
                                        if !proj.visibility.is_empty() {
                                            meta.push(proj.visibility.clone());
                                        }
                                        if let Some(ref b) = proj.default_branch {
                                            meta.push(b.clone());
                                        }
                                        let updated = proj.last_activity_date();
                                        if !updated.is_empty() {
                                            meta.push(updated.to_string());
                                        }
                                        let pick_proj = proj.clone();
                                        row()
                                            .id(("clone-gl-item", idx))
                                            .px_2p5()
                                            .py_1p5()
                                            .gap_2()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(rgb(if is_sel { SELECTED } else { BACKGROUND }))
                                            .when(!is_sel, |r| r.hover(|s| s.bg(rgb(0x232833))))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(d) = app.dialog.as_mut() {
                                                    let url =
                                                        pick_proj.preferred_clone_url().to_string();
                                                    let folder =
                                                        crate::clone_repo_folder_name(&url);
                                                    let trimmed_extra = d.extra.trim();
                                                    if !trimmed_extra.is_empty() {
                                                        let cur_path =
                                                            std::path::Path::new(trimmed_extra);
                                                        if let Some(parent) = cur_path.parent() {
                                                            if parent.is_absolute()
                                                                && parent.is_dir()
                                                            {
                                                                d.extra = parent
                                                                    .join(&folder)
                                                                    .to_string_lossy()
                                                                    .into();
                                                            }
                                                        }
                                                    }
                                                    d.value = url;
                                                    d.clone_selected_project =
                                                        Some(pick_proj.clone());
                                                }
                                                cx.notify();
                                            }))
                                            .child(
                                                label(
                                                    proj.path_with_namespace,
                                                    if is_sel { TEAL } else { TEXT },
                                                )
                                                .text_size(crate::tpx(12.))
                                                .flex_1()
                                                .truncate(),
                                            )
                                            .child(
                                                label(meta.join(" · "), MUTED)
                                                    .text_size(crate::tpx(10.5))
                                                    .flex_shrink_0(),
                                            )
                                    })),
                            )
                            .when_some(dialog.clone_selected_project.as_ref(), |c, proj| {
                                let ssh = proj.ssh_url_to_repo.clone();
                                let http = proj.http_url_to_repo.clone();
                                c.when(!ssh.is_empty() && !http.is_empty(), |c| {
                                    let is_ssh = dialog.value == ssh;
                                    c.child(
                                        row()
                                            .gap_1p5()
                                            .items_center()
                                            .child(
                                                label("Clone via:", MUTED)
                                                    .text_size(crate::tpx(11.)),
                                            )
                                            .child(outlined(
                                                simple("clone-gl-use-ssh", "SSH", cx, move |app| {
                                                    if let Some(d) = app.dialog.as_mut() {
                                                        d.value = ssh.clone();
                                                    }
                                                })
                                                .text_size(crate::tpx(11.)),
                                                is_ssh,
                                            ))
                                            .child(outlined(
                                                simple(
                                                    "clone-gl-use-https",
                                                    "HTTPS",
                                                    cx,
                                                    move |app| {
                                                        if let Some(d) = app.dialog.as_mut() {
                                                            d.value = http.clone();
                                                        }
                                                    },
                                                )
                                                .text_size(crate::tpx(11.)),
                                                !is_ssh,
                                            )),
                                    )
                                })
                            })
                        }),
                )
            })
            .when(kind == "Git Credentials", |col| {
                col.when_some(auth_url_hint, |col, url| {
                    col.child(label(format!("Sign in to {url}"), MUTED).text_size(crate::tpx(12.)))
                })
            })
            .when(kind == "Create branch at commit", |col| {
                let target_label = if let Some(b) = dialog.extra.strip_prefix("refs/heads/") {
                    format!("Starting from branch {b}")
                } else if let Some(r) = dialog.extra.strip_prefix("refs/remotes/") {
                    format!("Starting from remote branch {r}")
                } else if let Some(t) = dialog.extra.strip_prefix("refs/tags/") {
                    format!("Starting from tag {t}")
                } else {
                    let short: String = dialog.extra.chars().take(7).collect();
                    format!("Starting from commit {short}")
                };
                col.child(label(target_label, MUTED).text_size(crate::tpx(12.)))
            })
            .when(input && !is_clone_gitlab_tab, |col| {
                col.child(
                    column()
                        .gap_1p5()
                        .child(label(value_field_label, MUTED).text_size(crate::tpx(12.)))
                        .child(self.dialog_input(
                            Field::Value,
                            match kind {
                                "Clone repository" => "https://… or git@host:user/repo.git",
                                "Git Credentials" => "Enter username",
                                "Add worktree" => "/path/to/worktree",
                                "Add to .gitignore" => "e.g. *.log or dist/",
                                "Save stash" => "Describe your stashed work…",
                                "Merge branch" => "Branch name",
                                _ => "Enter name",
                            },
                            &dialog.value,
                            false,
                            cx,
                        )),
                )
            })
            .when(kind == "Save stash", |col| {
                col.child(row().gap_2().children(
                    [("All changes", false), ("Staged changes only", true)]
                        .into_iter()
                        .map(|(name, staged_only)| {
                            outlined(
                                simple(name, name, cx, move |app| {
                                    if let Some(dialog) = &mut app.dialog {
                                        dialog.stash_staged_only = staged_only;
                                    }
                                }),
                                dialog.stash_staged_only == staged_only,
                            )
                        }),
                ))
            })
            .when(matches!(kind, "Cherry-pick commit" | "Revert commit"), |col| {
                col.child(checkbox(
                    "op-no-commit",
                    dialog.no_commit,
                    "Apply changes without committing (--no-commit)",
                    cx,
                    |app| {
                        if let Some(dialog) = &mut app.dialog {
                            dialog.no_commit = !dialog.no_commit;
                        }
                    },
                ))
            })
            .when(kind == "Merge branch", |col| {
                col.child(
                    row().flex_wrap().gap_1p5().children(
                        [
                            (0u8, "Default"),
                            (1, "No Fast-Forward (--no-ff)"),
                            (2, "Fast-Forward Only (--ff-only)"),
                            (3, "Squash (--squash)"),
                        ]
                        .into_iter()
                        .map(|(mode, label_text)| {
                            outlined(
                                simple(("merge-mode", mode as usize), label_text, cx, move |app| {
                                    if let Some(d) = &mut app.dialog {
                                        d.merge_mode = mode;
                                    }
                                })
                                .text_size(crate::tpx(11.)),
                                dialog.merge_mode == mode,
                            )
                        }),
                    ),
                )
                .children(
                    self.repo
                        .branches
                        .iter()
                        .filter(|branch| **branch != self.repo.branch)
                        .enumerate()
                        .map(|(index, branch)| {
                            let value = branch.clone();
                            simple(("merge-branch", index), value.clone(), cx, move |app| {
                                if let Some(dialog) = &mut app.dialog {
                                    dialog.value = value.clone();
                                }
                            })
                        }),
                )
            })
            .when(extra, |col| {
                let is_password = kind == "Git Credentials";
                let masked = is_password && !dialog.show_password;
                let extra_placeholder = if kind == "Clone repository" {
                    "/path/to/destination"
                } else if is_password {
                    "Enter password or token"
                } else if kind == "Add worktree" {
                    "Branch or commit to check out"
                } else if matches!(kind, "Create tag" | "Create tag at commit") {
                    "Leave blank for lightweight tag"
                } else {
                    "https://… or git@…"
                };
                col.child(
                    column()
                        .gap_1p5()
                        .child(label(extra_field_label, MUTED).text_size(crate::tpx(12.)))
                        .child(
                            row()
                                .gap_2()
                                .child(
                                    self.dialog_input(
                                        Field::Extra,
                                        extra_placeholder,
                                        &dialog.extra,
                                        masked,
                                        cx,
                                    )
                                    .flex_1(),
                                )
                                .when(kind == "Clone repository", |r| {
                                    r.child(outlined(
                                        simple("browse-clone", "Browse…", cx, |app| {
                                            app.pending_pick = Some(crate::PendingPick::CloneDest);
                                        })
                                        .h(px(34.))
                                        .px_3(),
                                        false,
                                    ))
                                })
                                .when(is_password, |r| {
                                    r.child(outlined(
                                        simple(
                                            "toggle-show-pass",
                                            if dialog.show_password { "Hide" } else { "Show" },
                                            cx,
                                            |app| {
                                                if let Some(d) = &mut app.dialog {
                                                    d.show_password = !d.show_password;
                                                }
                                            },
                                        )
                                        .h(px(34.))
                                        .px_3(),
                                        false,
                                    ))
                                }),
                        ),
                )
            })
            .when(kind == "Git Credentials", |col| {
                col.child(checkbox(
                    "save-creds-keychain",
                    dialog.save_credentials,
                    "Save credentials to macOS Keychain",
                    cx,
                    |app| {
                        if let Some(d) = &mut app.dialog {
                            d.save_credentials = !d.save_credentials;
                        }
                    },
                ))
            })
            .when(kind == "Clone repository", |col| {
                let full_path_preview = (!dialog.value.trim().is_empty()
                    && !dialog.extra.trim().is_empty())
                .then(|| dialog.extra.trim().to_string());
                col.child(
                    column()
                        .gap_1p5()
                        .when_some(full_path_preview, |c, full_path| {
                            c.child(
                                row()
                                    .gap_2()
                                    .child(
                                        label("Full path:", MUTED).text_size(crate::tpx(11.5)),
                                    )
                                    .child(
                                        label(full_path, TEXT)
                                            .font_family(crate::code_font())
                                            .text_size(crate::tpx(11.))
                                            .flex_1()
                                            .truncate(),
                                    ),
                            )
                        })
                        .when_some(dialog.clone_branch.as_ref(), |c, branch| {
                            c.child(
                                row()
                                    .px_2p5()
                                    .py_1p5()
                                    .gap_2()
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        label("Checkout branch:", MUTED)
                                            .text_size(crate::tpx(11.5)),
                                    )
                                    .child(
                                        label(branch.clone(), TEAL)
                                            .text_size(crate::tpx(11.5))
                                            .flex_1()
                                            .truncate(),
                                    )
                                    .child(
                                        simple("clone-clear-branch", "×", cx, |app| {
                                            if let Some(d) = &mut app.dialog {
                                                d.clone_branch = None;
                                            }
                                        })
                                        .px_1()
                                        .text_color(rgb(MUTED)),
                                    ),
                            )
                        })
                        .child(checkbox(
                            "clone-shallow",
                            dialog.shallow_clone,
                            "Shallow Clone (--depth 1)",
                            cx,
                            |app| {
                                if let Some(d) = &mut app.dialog {
                                    d.shallow_clone = !d.shallow_clone;
                                }
                            },
                        ))
                        .child(checkbox(
                            "clone-sparse",
                            dialog.sparse_checkout,
                            "Sparse Checkout (--sparse)",
                            cx,
                            |app| {
                                if let Some(d) = &mut app.dialog {
                                    d.sparse_checkout = !d.sparse_checkout;
                                }
                            },
                        )),
                )
            })
            .when(!input, |col| {
                col.child(
                    div()
                        .id("dialog-message")
                        .w_full()
                        .min_w_0()
                        .max_h(px(300.))
                        .overflow_y_scroll()
                        .when(details, |d| {
                            d.bg(rgb(BACKGROUND))
                                .p_3()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(BORDER))
                                .font_family(crate::code_font())
                                .text_size(crate::tpx(12.))
                        })
                        .when(commit_failed, |d| {
                            d.overflow_scroll().children(output_rows.iter().map(|output_row| {
                                let columns: usize = output_row
                                    .spans
                                    .iter()
                                    .map(|span| span.text.chars().count())
                                    .sum();
                                row()
                                    .min_w(px(columns as f32 * 7.25))
                                    .h(px(16.))
                                    .whitespace_nowrap()
                                    .children(output_row.spans.iter().map(|span| {
                                        div()
                                            .flex_shrink_0()
                                            .text_color(rgb(span.fg))
                                            .when_some(span.bg, |el, bg| el.bg(rgb(bg)))
                                            .child(span.text.clone())
                                    }))
                            }))
                        })
                        .when(!commit_failed, |d| d.child(match kind {
                            "Checkout commit" => format!(
                                "Check out {} with a detached HEAD? New commits won’t belong to a branch until you create one.",
                                dialog.value
                            ),
                            "Apply stash" => {
                                format!("Apply {} and keep it in the stash list?", dialog.value)
                            }
                            "Pop stash" => format!(
                                "Apply {} and remove it from the stash list if successful?",
                                dialog.value
                            ),
                            "Drop stash" => format!(
                                "Remove {} from the stash list without applying it?",
                                dialog.value
                            ),
                            "Drop commit" => format!(
                                "Drop commit {} from the current branch history? This rewrites commits after it.",
                                dialog.value.chars().take(7).collect::<String>()
                            ),
                            "Reset Soft" => format!(
                                "Reset current branch to {} (soft)? All changes stay staged.",
                                dialog.value.chars().take(7).collect::<String>()
                            ),
                            "Reset Mixed" => format!(
                                "Reset current branch to {} (mixed)? Changes remain in your working directory.",
                                dialog.value.chars().take(7).collect::<String>()
                            ),
                            "Reset Hard" => format!(
                                "Hard reset current branch to {}? All uncommitted changes will be permanently discarded.",
                                dialog.value.chars().take(7).collect::<String>()
                            ),
                            "Discard file changes" if dialog.extra == "untracked" => format!(
                                "Permanently delete {}?",
                                dialog.value
                            ),
                            "Discard file changes" => format!(
                                "Discard unstaged changes in {}? Staged changes will be kept.",
                                dialog.value
                            ),
                            "Delete branch" => format!("Delete local branch {}?", dialog.value),
                            "Force delete branch" => format!(
                                "Delete local branch {} even if it contains unmerged commits?",
                                dialog.value
                            ),
                            "Delete remote branch" => format!("Delete remote branch {}?", dialog.value),
                            "Delete tag" => format!("Delete local tag {}?", dialog.value),
                            "Delete tag from remote" => format!(
                                "Delete tag {} from {}?", dialog.value, dialog.extra
                            ),
                            "Remove worktree" => format!("Remove worktree {}?", dialog.value),
                            "Clear all stashes" => "Permanently delete all stashes?".into(),
                            "Restore file version" => format!(
                                "Replace the staged and working copies of {} with the version from commit {}?",
                                dialog.value,
                                dialog.extra.chars().take(7).collect::<String>()
                            ),
                            _ => dialog.value.clone(),
                        })),
                )
            });
        let copy_text = if commit_failed {
            Some(output_rows.iter().map(|row| {
                row.spans.iter().map(|span| span.text.as_str()).collect::<String>()
            }).collect::<Vec<_>>().join("\n"))
        } else {
            (!input && !dialog.value.trim().is_empty()).then(|| dialog.value.clone())
        };
        let footer = row()
            .px_5()
            .py_3()
            .gap_2()
            .bg(rgb(0x1c2029))
            .border_t_1()
            .border_color(rgb(BORDER))
            .when_some(copy_text, |r, text_to_copy| {
                r.child(outlined(
                    button("dialog-copy-text", "Copy Text", cx, move |app, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text_to_copy.clone()));
                        if !commit_failed {
                            app.notice = "Copied to clipboard".into();
                            app.error = false;
                        }
                    })
                    .px_3()
                    .h(px(30.))
                    .text_color(rgb(TEAL)),
                    false,
                ))
            })
            .child(spacer())
            .child(outlined(
                simple(
                    "cancel",
                    if details { "Close" } else { "Cancel" },
                    cx,
                    |app| {
                        if app
                            .dialog
                            .as_ref()
                            .is_some_and(|d| d.kind == "Commit without Git hooks")
                        {
                            app.push_after_commit = false;
                        }
                        app.dialog = None;
                        app.editing = None;
                    },
                )
                .px_3()
                .h(px(30.)),
                false,
            ))
            .when(!details, |buttons| {
                let (bg_col, border_col, txt_col) = if !valid {
                    (0x282e3b, BORDER, MUTED)
                } else if is_destructive {
                    (0x6e2b35, 0xa84856, TEXT)
                } else {
                    (0x1f6b56, 0x2ea080, TEXT)
                };
                buttons.child(
                    simple("confirm", confirm_label, cx, move |app| {
                        if valid {
                            app.confirm_dialog();
                        }
                    })
                    .px_4()
                    .h(px(30.))
                    .rounded_md()
                    .bg(rgb(bg_col))
                    .border_1()
                    .border_color(rgb(border_col))
                    .text_color(rgb(txt_col)),
                )
            });
        Some(card.child(body).child(footer))
    }
}

impl Render for App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::set_render_zoom(self.zoom_scale());
        crate::set_render_review_font(self.session.preferences.ui_metrics.review_font);
        crate::set_render_fonts(&self.session.preferences.ui_metrics);
        if self.ui_tuner_open && self.available_fonts.is_empty() {
            self.available_fonts = crate::collect_user_fonts(cx.text_system().all_font_names());
        }
        if let Some(kind) = self.pending_pick.take() {
            self.launch_path_picker(kind, cx);
        }
        if self.session.ignore_whitespace && !self.file.is_empty() && self.whitespace_diff.is_none()
        {
            self.whitespace_diff = Some(self.load_whitespace_diff());
        }
        let graph_key_id = self
            .repo
            .commits
            .first()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        let graph_key_len = self.repo.commits.len();
        if self
            .graph_cache
            .as_ref()
            .is_none_or(|(id, len, _)| id != graph_key_id || *len != graph_key_len)
        {
            let pinned_sha = self.pinned_branch.as_ref().map(|(_, sha)| sha.as_str());
            let (rows, max_lanes) = compute_graph_lanes(&self.repo.commits, pinned_sha);
            self.graph_cache = Some((
                graph_key_id.to_string(),
                graph_key_len,
                std::rc::Rc::new(GraphCache { rows, max_lanes }),
            ));
        }
        if !self.file.is_empty() && self.comparison_data.is_none() {
            let comparison = if self.session.ignore_whitespace {
                self.whitespace_diff
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .unwrap_or(&self.diff)
            } else {
                &self.diff
            };
            let (rows, hunks) = comparison_rows(comparison, self.session.diff_layout);
            let hunk_headers: Vec<String> = comparison
                .lines()
                .filter(|l| l.starts_with("@@ -"))
                .map(|l| {
                    if let Some(end) = l[3..].find("@@") {
                        l[..3 + end + 2].to_string()
                    } else {
                        l.to_string()
                    }
                })
                .collect();
            let row_states = compute_comparison_states(&rows, &self.file);
            let max_line_no = rows
                .iter()
                .flat_map(|(a, b)| [a.as_ref().map(|c| c.0), b.as_ref().map(|c| c.0)])
                .flatten()
                .max()
                .unwrap_or(rows.len());
            let max_line_chars = rows
                .iter()
                .flat_map(|(a, b)| [a.as_ref().map(|c| c.1.as_ref()), b.as_ref().map(|c| c.1.as_ref())])
                .flatten()
                .map(|s| syntax::expand_tabs(s, self.session.preferences.tab_size).chars().count())
                .max()
                .unwrap_or(0);
            let mut ruler_spans: Vec<(usize, usize, bool, bool)> = Vec::new();
            for (idx, (l, r)) in rows.iter().enumerate() {
                let has_del = l.as_ref().is_some_and(|c| c.2);
                let has_add = r.as_ref().is_some_and(|c| c.2);
                if !has_del && !has_add {
                    continue;
                }
                if let Some(last) = ruler_spans.last_mut() {
                    if last.1 == idx && last.2 == has_del && last.3 == has_add {
                        last.1 = idx + 1;
                        continue;
                    }
                }
                ruler_spans.push((idx, idx + 1, has_del, has_add));
            }
            self.comparison_list.reset(rows.len());
            self.hovered_diff_line = None;
            self.hovered_diff_line_btn = None;
            self.diff_line_selection = None;
            self.dragging_diff_selection = false;
            self.diff_line_menu = None;
            if let Some(saved) = self.pending_diff_scroll.take() {
                if !rows.is_empty() {
                    self.comparison_list.scroll_to(gpui::ListOffset {
                        item_ix: saved.item_ix.min(rows.len() - 1),
                        offset_in_item: saved.offset_in_item,
                    });
                }
            }
            let minimap_lines = build_diff_minimap_lines(
                &rows,
                &row_states,
                &self.file,
                self.session.preferences.tab_size,
                self.session.preferences.syntax_highlighting,
            );
            self.comparison_data = Some(std::rc::Rc::new(ComparisonData {
                rows,
                row_states,
                hunks,
                hunk_headers,
                changes: diff_change_indices(comparison),
                max_line_no,
                max_line_chars,
                ruler_spans,
                minimap_lines,
            }));
        }
        let win_w = f32::from(window.viewport_size().width);
        let width = self
            .session
            .preferences
            .inspector_width
            .clamp(260., (win_w * 0.55).max(320.));
        let body = if self.settings {
            self.preferences_view(cx)
        } else if self.merge.is_some() {
            self.merge_conflict_view(window, cx)
        } else if let Some(doc) = self.active_doc_tab() {
            self.doc_tab_view(doc, cx)
        } else if self.tab == "Launchpad" {
            self.launchpad_view(cx)
        } else if self.tab == "Repository Management" || !self.real() {
            self.repo_management(cx)
        } else {
            let main = if self.file.is_empty() {
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.sidebar(cx))
                    .when(!self.sidebar_collapsed, |r| {
                        r.child(self.v_resize_handle(
                            "resize-sidebar",
                            ResizeTarget::Sidebar,
                            self.session.preferences.sidebar_width,
                            cx,
                        ))
                    })
                    .child(self.history(cx))
            } else {
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(self.file_history_state.is_none(), |r| {
                        r.child(self.sidebar_rail(cx))
                    })
                    .child(self.comparison(cx))
            };
            row()
                .flex_1()
                .min_h_0()
                .child(main)
                .when(!self.inspector_collapsed, |r| {
                    r.child(self.v_resize_handle(
                        "resize-inspector",
                        ResizeTarget::Inspector,
                        width,
                        cx,
                    ))
                    .child(self.inspector(cx, px(width)))
                })
        };
        let base_font = self.session.preferences.ui_metrics.ui_font * self.zoom_scale();
        let modal = self.modal(cx);
        let focused_floating_id: Option<&'static str> = if modal.is_some() {
            None
        } else if self.diff_line_menu.is_some() {
            Some("diff-line-ctx-backdrop")
        } else if self.tab_menu.is_some() {
            Some("tab-ctx-backdrop")
        } else if self.ref_menu.is_some() {
            Some("ref-ctx-backdrop")
        } else if self.file_menu.is_some() {
            Some("file-ctx-backdrop")
        } else if self.commit_menu.is_some() {
            Some("commit-menu-backdrop")
        } else if self.ai_compose.is_some() {
            Some("ai-compose-backdrop")
        } else if self.pull_menu_open && !self.settings {
            Some("pull-popover-backdrop")
        } else if self.branch_menu_open && !self.settings {
            Some("branch-popover-backdrop")
        } else if self.repo_menu_open && !self.settings {
            Some("repo-popover-backdrop")
        } else {
            None
        };
        if modal.is_some() || focused_floating_id.is_some() {
            if !self.modal_focus.is_focused(window) {
                self.dragging_text = None;
                self.modal_focus.focus(window);
            }
            if !self.is_editing_active_popup() {
                self.editing = None;
            }
        } else if self.modal_focus.is_focused(window) {
            self.editing = None;
            self.focus.focus(window);
        }
        crate::menu::attach_workspace_actions(
            column()
                .relative()
                .size_full()
                .bg(rgb(BACKGROUND))
                .text_color(rgb(TEXT))
                .text_size(px(base_font))
                .when_some(crate::ui_font(), |el, f| el.font_family(f))
                .track_focus(&self.focus),
            cx,
        )
            .on_key_down(cx.listener(Self::keys))
            .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, window, cx| {
                if app.handle_tuner_mouse_move(event, window, cx) {
                    return;
                }
                if let Some((start_x, initial_h, max_h)) = app.dragging_diff_hscroll {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        app.dragging_diff_hscroll = None;
                        return;
                    }
                    let delta_x = f32::from(event.position.x) - start_x;
                    let scale = (max_h / 420.0).max(1.0);
                    app.diff_hscroll = (initial_h + delta_x * scale).clamp(0.0, max_h);
                    cx.notify();
                    return;
                }
                if let Some((top_y, bottom_y, grab_offset)) = app.dragging_diff_ruler {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        app.dragging_diff_ruler = None;
                        return;
                    }
                    app.scroll_diff_to_ruler_y(
                        f32::from(event.position.y),
                        top_y,
                        bottom_y,
                        grab_offset,
                    );
                    cx.notify();
                    return;
                }
                if let Some((field, layout, masked)) = app.dragging_text.clone() {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        app.dragging_text = None;
                        return;
                    }
                    if let Some(text) = app.field_text(field) {
                        let idx = Self::text_index_from_position(
                            &layout,
                            text,
                            masked,
                            event.position,
                        );
                        if app.cursor != idx {
                            app.cursor = idx;
                            cx.notify();
                        }
                    }
                    return;
                }
                let Some((target, start, initial)) = app.resizing else {
                    return;
                };
                match target {
                    ResizeTarget::Sidebar => {
                        let delta = f32::from(event.position.x) - start;
                        app.session.preferences.sidebar_width = (initial + delta).clamp(140., 420.);
                    }
                    ResizeTarget::Inspector => {
                        let delta = start - f32::from(event.position.x);
                        app.session.preferences.inspector_width = (initial + delta).clamp(260., 640.);
                    }
                    ResizeTarget::Terminal => {
                        let delta = start - f32::from(event.position.y);
                        let new_h = (initial + delta).clamp(120., 520.);
                        app.session.preferences.terminal_height = new_h;
                        let rows = (((new_h - 46.) / 15.5).floor() as u16).max(4);
                        if let Some(pty) = app.terminals.get(app.active_terminal) {
                            pty.resize(rows, 110);
                        }
                    }
                    ResizeTarget::Activity => {
                        let delta = start - f32::from(event.position.y);
                        app.session.preferences.activity_height = (initial + delta).clamp(90., 420.);
                    }
                    ResizeTarget::GraphCol(col, invert) => {
                        let raw = f32::from(event.position.x) - start;
                        let delta = if invert { -raw } else { raw };
                        match col {
                            crate::GraphColumn::Ref => {
                                app.session.preferences.ref_col_width =
                                    (initial + delta).clamp(80., 360.);
                            }
                            crate::GraphColumn::Graph => {
                                app.session.preferences.graph_col_width =
                                    (initial + delta).clamp(72., 320.);
                            }
                            crate::GraphColumn::Author => {
                                app.session.preferences.author_col_width =
                                    (initial + delta).clamp(70., 280.);
                            }
                            crate::GraphColumn::Date => {
                                app.session.preferences.date_col_width =
                                    (initial + delta).clamp(70., 260.);
                            }
                            crate::GraphColumn::Sha => {
                                app.session.preferences.sha_col_width =
                                    (initial + delta).clamp(56., 160.);
                            }
                            crate::GraphColumn::Pipeline => {
                                app.session.preferences.pipeline_col_width =
                                    (initial + delta).clamp(64., 240.);
                            }
                            crate::GraphColumn::Message => {}
                        }
                    }
                    ResizeTarget::PrefsSidebar => {
                        let delta = f32::from(event.position.x) - start;
                        app.session.preferences.prefs_sidebar_width = (initial + delta).clamp(170., 360.);
                    }
                    ResizeTarget::CommitBox => {
                        const MIN_PANE_H: f32 = 64.0;
                        const COLLAPSED_H: f32 = 34.0;
                        let delta = start - f32::from(event.position.y);
                        let ignored_shown = app.session.preferences.show_ignored_files;
                        let ignored_open = ignored_shown && app.ignored_open;
                        let unstaged_h = app
                            .session
                            .preferences
                            .unstaged_height
                            .clamp(MIN_PANE_H, 520.0);
                        let staged_h = app
                            .session
                            .preferences
                            .staged_height
                            .clamp(MIN_PANE_H, 520.0);
                        let mut min_wf_h = 0.0;
                        if !app.unstaged_open {
                            min_wf_h += COLLAPSED_H;
                        } else if app.staged_open || ignored_open {
                            min_wf_h += unstaged_h;
                        } else {
                            min_wf_h += MIN_PANE_H;
                        }
                        if !app.staged_open {
                            min_wf_h += COLLAPSED_H;
                        } else if ignored_open {
                            min_wf_h += staged_h;
                        } else {
                            min_wf_h += MIN_PANE_H;
                        }
                        if ignored_shown {
                            min_wf_h += if ignored_open { MIN_PANE_H } else { COLLAPSED_H };
                        }
                        let wf_init = app.commit_resize_wf_initial;
                        let max_h = if wf_init > 0.0 {
                            (initial + (wf_init - min_wf_h).max(0.0)).clamp(88.0, 360.0)
                        } else {
                            360.0
                        };
                        app.session.preferences.commit_box_height =
                            (initial + delta).clamp(88.0, max_h);
                    }
                    ResizeTarget::UnstagedFiles => {
                        const MIN_PANE_H: f32 = 64.0;
                        const COLLAPSED_H: f32 = 34.0;
                        let raw_delta = f32::from(event.position.y) - start;
                        if let Some(staged_init) = app.staging_resize_next_initial {
                            let min_delta = MIN_PANE_H - initial;
                            let max_delta = staged_init - MIN_PANE_H;
                            let delta = if min_delta <= max_delta {
                                raw_delta.clamp(min_delta, max_delta)
                            } else {
                                0.0
                            };
                            app.session.preferences.unstaged_height =
                                (initial + delta).clamp(MIN_PANE_H, 520.);
                            app.session.preferences.staged_height =
                                (staged_init - delta).clamp(MIN_PANE_H, 520.);
                        } else {
                            let wf_h = app.working_files_height.get();
                            let ignored_shown = app.session.preferences.show_ignored_files;
                            let ignored_open = ignored_shown && app.ignored_open;
                            let below_reserved = MIN_PANE_H
                                + if !app.staged_open { COLLAPSED_H } else { 0.0 }
                                + if ignored_shown && !ignored_open {
                                    COLLAPSED_H
                                } else {
                                    0.0
                                };
                            let max_h = if wf_h > 0.0 {
                                (wf_h - below_reserved).clamp(MIN_PANE_H, 520.0)
                            } else {
                                520.0
                            };
                            app.session.preferences.unstaged_height =
                                (initial + raw_delta).clamp(MIN_PANE_H, max_h);
                        }
                    }
                    ResizeTarget::StagedFiles => {
                        const MIN_PANE_H: f32 = 64.0;
                        const COLLAPSED_H: f32 = 34.0;
                        let delta = f32::from(event.position.y) - start;
                        let wf_h = app.working_files_height.get();
                        let above_used = if app.unstaged_open {
                            app.session
                                .preferences
                                .unstaged_height
                                .clamp(MIN_PANE_H, 520.0)
                        } else {
                            COLLAPSED_H
                        };
                        let max_h = if wf_h > 0.0 {
                            (wf_h - above_used - MIN_PANE_H).clamp(MIN_PANE_H, 520.0)
                        } else {
                            520.0
                        };
                        app.session.preferences.staged_height =
                            (initial + delta).clamp(MIN_PANE_H, max_h);
                    }
                    ResizeTarget::MergeOutput => {
                        let delta = start - f32::from(event.position.y);
                        let win_h = f32::from(window.viewport_size().height);
                        let max_h = (win_h - 260.0).max(180.0);
                        app.session.preferences.ui_metrics.merge_output_h =
                            (initial + delta).clamp(120.0, max_h);
                    }
                    ResizeTarget::SidebarSection(sec_key, next_key) => {
                        const MIN_H: f32 = 138.0;
                        let raw_delta = f32::from(event.position.y) - start;
                        if let Some(nk) = next_key {
                            let min_delta = MIN_H - initial;
                            let max_delta = app.sidebar_resize_next_initial - MIN_H;
                            let delta = if min_delta <= max_delta {
                                raw_delta.clamp(min_delta, max_delta)
                            } else {
                                0.0
                            };
                            app.sidebar_section_heights
                                .insert(sec_key, (initial + delta).max(MIN_H));
                            app.sidebar_section_heights
                                .insert(nk, (app.sidebar_resize_next_initial - delta).max(MIN_H));
                        } else {
                            app.sidebar_section_heights
                                .insert(sec_key, (initial + raw_delta).clamp(MIN_H, 680.0));
                        }
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if let Some(src) = app.dragging_graph_col.take() {
                        let target = app.hover_graph_col.take();
                        if let Some(dst) = target {
                            if src != dst {
                                let mut order = crate::normalized_graph_columns(
                                    &app.session.preferences.graph_col_order,
                                );
                                if let (Some(from_i), Some(to_i)) = (
                                    order.iter().position(|&c| c == src),
                                    order.iter().position(|&c| c == dst),
                                ) {
                                    let item = order.remove(from_i);
                                    order.insert(to_i, item);
                                    app.session.preferences.graph_col_order = order;
                                    app.save();
                                }
                            }
                        }
                        cx.notify();
                    }
                    app.handle_tuner_mouse_up(cx);
                    if app.dragging_text.take().is_some() {
                        cx.notify();
                    }
                    if std::mem::take(&mut app.dragging_diff_selection) {
                        cx.notify();
                    }
                    if app.dragging_diff_hscroll.take().is_some() {
                        cx.notify();
                    }
                    if app.dragging_diff_ruler.take().is_some() {
                        cx.notify();
                    }
                    if app.resizing.take().is_some() {
                        app.save();
                        cx.notify();
                    }
                }),
            )
            .child(self.toolbar(window, cx))
            .child(body)
            .when(self.activity_open, |root| {
                root.child(self.activity_log_panel(cx))
            })
            .child(
                row()
                    .h(px(self.session.preferences.ui_metrics.status_bar_h))
                    .flex_shrink_0()
                    .px(px(self.session.preferences.ui_metrics.panel_pad))
                    .gap_2()
                    .bg(rgb(PANEL))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label(
                            self.notice.lines().next().unwrap_or("Ready").to_owned(),
                            if self.error { 0xfa9f99 } else { MUTED },
                        )
                        .truncate(),
                    )
                    .when(self.error, |bar| {
                        bar.child(simple("error-details", "Details", cx, |app| {
                            if app.notice == "Commit failed" {
                                app.dialog("Commit Failed", &app.commit_failure_output.clone());
                                app.editing = None;
                            } else {
                                app.dialog("Details", &app.notice.clone());
                            }
                        }))
                    })
                    .child(spacer())
                    .child(
                        simple("status-git-console", "", cx, |app| {
                            if app.terminal_open && app.git_console_active {
                                app.terminal_open = false;
                            } else {
                                app.open_git_console();
                            }
                        })
                        .child(icons::icon(
                            "icons/terminal.svg",
                            13.,
                            if self.terminal_open && self.git_console_active {
                                TEAL
                            } else {
                                MUTED
                            },
                        )),
                    )
                    .child(
                        simple("status-activity", "", cx, |app| {
                            app.activity_open = !app.activity_open;
                        })
                        .child(icons::icon(
                            "icons/list.svg",
                            13.,
                            if self.activity_open { TEAL } else { MUTED },
                        )),
                    )
                    .child(
                        simple("status-ui-tuner", "UI", cx, |app| {
                            app.ui_tuner_open = !app.ui_tuner_open;
                        })
                        .px_1p5()
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(if self.ui_tuner_open { TEAL } else { MUTED })),
                    )
                    .child(
                        simple("status-shortcuts", "", cx, |app| {
                            app.shortcuts_open = !app.shortcuts_open;
                        })
                        .child(icons::icon(
                            "icons/keyboard.svg",
                            14.,
                            if self.shortcuts_open { TEAL } else { MUTED },
                        )),
                    )
                    .child(
                        row()
                            .gap_0p5()
                            .child(
                                simple("status-zoom-out", "−", cx, |app| {
                                    app.adjust_zoom(-10);
                                })
                                .px_1()
                                .text_color(rgb(MUTED))
                                .text_size(crate::tpx(11.)),
                            )
                            .child(
                                simple("status-zoom", "", cx, |app| {
                                    app.set_zoom(100);
                                })
                                .px_1()
                                .child(
                                    label(
                                        format!("{}%", self.session.preferences.zoom_percent),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                ),
                            )
                            .child(
                                simple("status-zoom-in", "+", cx, |app| {
                                    app.adjust_zoom(10);
                                })
                                .px_1()
                                .text_color(rgb(MUTED))
                                .text_size(crate::tpx(11.)),
                            ),
                    )
                    .when(
                        !matches!(
                            self.gitlab_repo_state,
                            gitlab::GitLabRepoState::NotConfigured
                                | gitlab::GitLabRepoState::NoMatchingRemote
                        ),
                        |bar| {
                            let (gl_text, gl_color) = match &self.gitlab_repo_state {
                                gitlab::GitLabRepoState::Connected { project, .. } => (
                                    format!("GitLab · {} (RO)", project.path_with_namespace),
                                    GREEN,
                                ),
                                gitlab::GitLabRepoState::Detecting(remote) => {
                                    (format!("GitLab · {}…", remote.project_path), TEAL)
                                }
                                gitlab::GitLabRepoState::Error { .. } => {
                                    ("GitLab · Connection issue".to_string(), 0xe0b25c)
                                }
                                _ => (String::new(), MUTED),
                            };
                            bar.child(
                                simple("status-gitlab", gl_text, cx, |app| {
                                    app.settings = true;
                                    app.prefs_section = "Integrations";
                                    app.load_gitlab_keychain_status();
                                })
                                .px_1p5()
                                .text_size(crate::tpx(11.))
                                .text_color(rgb(gl_color)),
                            )
                        },
                    )
                    .child(
                        label("LOCAL · NO TELEMETRY", 0xd8f5dc)
                            .bg(rgb(0x284b3a))
                            .px_2()
                            .rounded_sm()
                            .text_size(crate::tpx(10.)),
                    )
                    .child(
                        div()
                            .id("status-build-id")
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0x282e3a)).text_color(rgb(TEXT)))
                            .font_family(crate::code_font())
                            .text_size(crate::tpx(10.5))
                            .text_color(rgb(MUTED))
                            .child(format!(
                                "{}.{}",
                                env!("CARGO_PKG_VERSION"),
                                env!("GITSCYLLA_BUILD_NUMBER")
                            ))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|app, _, _, cx| {
                                    let full = format!(
                                        "GitScylla {}.{}",
                                        env!("CARGO_PKG_VERSION"),
                                        env!("GITSCYLLA_BUILD_NUMBER")
                                    );
                                    cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                                    app.show_toast(
                                        ToastVariant::Info,
                                        "Copied Version",
                                        full,
                                        2200,
                                    );
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .when(self.repo_menu_open && !self.settings, |root| {
                root.child(
                    self.popup_backdrop(
                        "repo-popover-backdrop",
                        focused_floating_id == Some("repo-popover-backdrop"),
                        |app| {
                            app.repo_menu_open = false;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div().absolute().left(px(12.)).top(px(92.)),
                        )
                        .child(self.repo_popover(cx)),
                    ),
                )
            })
            .when(self.branch_menu_open && !self.settings, |root| {
                root.child(
                    self.popup_backdrop(
                        "branch-popover-backdrop",
                        focused_floating_id == Some("branch-popover-backdrop"),
                        |app| {
                            app.branch_menu_open = false;
                            if app.editing == Some(Field::BranchSearch) {
                                app.editing = None;
                            }
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div().absolute().left(px(136.)).top(px(92.)),
                        )
                        .child(self.branch_popover(cx)),
                    ),
                )
            })
            .when(self.pull_menu_open && !self.settings, |root| {
                let win_w = f32::from(window.viewport_size().width);
                let win_h = f32::from(window.viewport_size().height);
                let (btn_x, btn_bottom) = self.pull_btn_bounds.get();
                let left = btn_x.clamp(12., (win_w - 316.).max(12.));
                let top = btn_bottom.clamp(48., (win_h - 240.).max(48.));
                root.child(
                    self.popup_backdrop(
                        "pull-popover-backdrop",
                        focused_floating_id == Some("pull-popover-backdrop"),
                        |app| {
                            app.pull_menu_open = false;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div().absolute().left(px(left)).top(px(top)),
                        )
                        .child(self.pull_popover(cx)),
                    ),
                )
            })
            .when_some(self.ai_compose.clone(), |root, state| {
                root.child(self.ai_compose_modal(
                    &state,
                    focused_floating_id == Some("ai-compose-backdrop"),
                    cx,
                ))
            })
            .when_some(self.commit_menu.clone(), |root, menu| {
                let win_w = f32::from(window.viewport_size().width);
                let win_h = f32::from(window.viewport_size().height);
                let left = menu.x.clamp(12., (win_w - 300.).max(12.));
                let top = menu.y.clamp(48., (win_h - 560.).max(48.));
                root.child(
                    self.popup_backdrop(
                        "commit-menu-backdrop",
                        focused_floating_id == Some("commit-menu-backdrop"),
                        |app| {
                            app.commit_menu = None;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div().absolute().left(px(left)).top(px(top)),
                        )
                        .child(self.commit_context_menu(&menu, cx)),
                    ),
                )
            })
            .when_some(self.file_menu.clone(), |root, menu| {
                let left = menu.x.clamp(8., (win_w - 260.).max(8.));
                let top = menu.y.clamp(48., 460.);
                root.child(
                    self.popup_backdrop(
                        "file-ctx-backdrop",
                        focused_floating_id == Some("file-ctx-backdrop"),
                        |app| {
                            app.file_menu = None;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div()
                                .id("file-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top)),
                        )
                        .child(self.file_context_menu(&menu, cx)),
                    ),
                )
            })
            .when_some(
                if self.dialog.is_none()
                    && self.commit_menu.is_none()
                    && self.file_menu.is_none()
                    && self.tab_menu.is_none()
                    && !self.actions_open
                    && !self.branch_menu_open
                    && !self.pull_menu_open
                    && !self.palette_open
                    && !self.settings
                    && self.file.is_empty()
                {
                    self.hovered_ref_commit
                        .and_then(|(idx, hx, hy)| {
                            self.repo.commits.get(idx).map(|c| {
                                let (mut pills, _) = parse_ref_pills_with_remotes(&c.refs, &self.repo.remotes);
                                if self.hide_tags_in_graph {
                                    pills.retain(|p| p.kind != RefPillKind::Tag);
                                }
                                (idx, pills, hx, hy)
                            })
                        })
                        .filter(|(_, pills, _, _)| pills.len() > 1)
                } else {
                    None
                },
                |root, (commit_idx, pills, hx, hy)| {
                    let win_h = f32::from(window.viewport_size().height);
                    let extra_pills: Vec<RefPill> = pills.into_iter().skip(1).collect();
                    let est_h = (extra_pills.len() as f32 * 22. + 4.).min(320.);
                    let left = hx.clamp(8., (win_w - 220.).max(8.));
                    let top = hy.clamp(60., (win_h - est_h - 8.).max(60.));
                    root.child(
                        column()
                            .id("ref-hover-stack")
                            .occlude()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .gap(px(2.))
                            .items_start()
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                                app.hovered_ref_popover = *hovered;
                                if !*hovered && app.ref_menu.is_none() {
                                    app.hovered_ref_commit = None;
                                }
                                cx.notify();
                            }))
                            .children(extra_pills.into_iter().enumerate().map(|(pi, pill)| {
                                let kind = pill.kind;
                                let display_name = pill.display_name().to_string();
                                let name = pill.name;
                                let (bg, hover_bg, hover_border, fg, prefix) = match kind {
                                    RefPillKind::Head => (0x245f6c, 0x2e7585, TEAL, 0xf4ffff, "✓ "),
                                    RefPillKind::Tag => (0x5c4820, 0x765c29, 0xffe39e, 0xffe39e, ""),
                                    RefPillKind::Branch => (0x2b3b52, 0x394f6e, 0x7fb4ff, 0xd0e2ff, ""),
                                };
                                let track = if matches!(kind, RefPillKind::Head | RefPillKind::Branch) {
                                    self.repo.ahead_behind.get(&name).map(|(a, b)| match (*a, *b) {
                                        (a, 0) => format!(" ↑{a}"),
                                        (0, b) => format!(" ↓{b}"),
                                        (a, b) => format!(" ↑{a} ↓{b}"),
                                    })
                                } else {
                                    None
                                };
                                let is_remote = kind == RefPillKind::Branch
                                    && !pill.has_local
                                    && (pill.has_remote
                                        || self.repo.remote_branches.contains(&name));
                                let mr_match = if matches!(
                                    kind,
                                    RefPillKind::Head | RefPillKind::Branch
                                ) && !self.gitlab_mrs.is_empty()
                                {
                                    let bare = name
                                        .split_once('/')
                                        .filter(|(r, _)| {
                                            self.repo
                                                .remotes
                                                .iter()
                                                .any(|rem| rem.split_whitespace().next() == Some(*r))
                                        })
                                        .map(|(_, b)| b)
                                        .unwrap_or(name.as_str());
                                    self.gitlab_mrs
                                        .iter()
                                        .find(|m| m.source_branch == bare)
                                        .cloned()
                                } else {
                                    None
                                };
                                let name_rclick = name.clone();
                                let name_dbl = name.clone();
                                row()
                                    .id(("ref-pop-pill", commit_idx * 32 + pi))
                                    .flex_shrink_0()
                                    .gap(px(3.))
                                    .items_center()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(bg))
                                    .border_1()
                                    .border_color(rgb(0x3a4559))
                                    .hover(move |s| s.bg(rgb(hover_bg)).border_color(rgb(hover_border)))
                                    .shadow_md()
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
                                        .whitespace_nowrap(),
                                    )
                                    .when(pill.has_local, |p| {
                                        p.child(icons::icon("icons/laptop.svg", 10., fg))
                                    })
                                    .when(pill.has_remote, |p| {
                                        p.child(icons::icon("icons/cloud.svg", 10., fg))
                                    })
                                    .when_some(mr_match, |p, mr| {
                                        let iid = mr.iid;
                                        p.child(
                                            div()
                                                .id(("ref-pop-mr", commit_idx * 32 + pi))
                                                .px_1()
                                                .rounded_sm()
                                                .bg(rgb(0x284b3a))
                                                .text_size(crate::tpx(9.5))
                                                .text_color(rgb(0xd8f5dc))
                                                .child(format!("!{iid}"))
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |app, _, _, cx| {
                                                        cx.stop_propagation();
                                                        app.hovered_ref_commit = None;
                                                        app.hovered_ref_popover = false;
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
                                                app.hovered_ref_commit = None;
                                                app.hovered_ref_popover = false;
                                                match kind {
                                                    RefPillKind::Tag => {
                                                        let tag_ref = format!("refs/tags/{name_dbl}");
                                                        app.action(
                                                            "Checkout tag",
                                                            &["switch", "--detach", "--", &tag_ref],
                                                        );
                                                    }
                                                    RefPillKind::Branch if is_remote => {
                                                        app.checkout_remote_branch(&name_dbl);
                                                    }
                                                    RefPillKind::Branch => {
                                                        app.action(
                                                            "Checkout",
                                                            &["switch", "--", &name_dbl],
                                                        );
                                                    }
                                                    RefPillKind::Head => {}
                                                }
                                                cx.notify();
                                            }
                                        }),
                                    )
                            })),
                    )
                },
            )
            .when_some(self.ref_menu.clone(), |root, menu| {
                let win_h = f32::from(window.viewport_size().height);
                let left = menu.x.clamp(8., (win_w - 246.).max(8.));
                let top = menu.y.clamp(48., (win_h - 360.).max(48.));
                root.child(
                    self.popup_backdrop(
                        "ref-ctx-backdrop",
                        focused_floating_id == Some("ref-ctx-backdrop"),
                        |app| {
                            app.ref_menu = None;
                            app.hovered_ref_commit = None;
                            app.hovered_ref_popover = false;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div()
                                .id("ref-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top)),
                        )
                        .child(self.ref_context_menu(&menu, cx)),
                    ),
                )
            })
            .when_some(
                if self.tab_menu.is_none()
                    && self.dialog.is_none()
                    && !self.repo_menu_open
                    && !self.branch_menu_open
                    && !self.pull_menu_open
                    && !self.palette_open
                {
                    self.hovered_tab.clone()
                } else {
                    None
                },
                |root, (target, left_x)| {
                    let top = match target {
                        HoveredTab::Toolbar(
                            "previous-hunk" | "next-hunk" | "whitespace" | "word-wrap",
                        ) => 170.,
                        HoveredTab::Toolbar(_) => 88.,
                        _ => 40.,
                    };
                    let left = left_x.clamp(8., (win_w - 308.).max(8.));
                    root.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .child(self.tab_hover_tooltip(&target)),
                    )
                },
            )
            .when_some(
                if self.dialog.is_none()
                    && self.commit_menu.is_none()
                    && self.file_menu.is_none()
                    && self.ref_menu.is_none()
                    && self.tab_menu.is_none()
                    && !self.actions_open
                    && !self.branch_menu_open
                    && !self.pull_menu_open
                    && !self.palette_open
                    && !self.settings
                    && self.file.is_empty()
                {
                    self.hovered_commit
                        .and_then(|(idx, mx, my)| self.repo.commits.get(idx).map(|c| (c, mx, my)))
                } else {
                    None
                },
                |root, (commit, mx, my)| {
                    let win_h = f32::from(window.viewport_size().height);
                    let left = (mx + 18.).clamp(8., (win_w - 340.).max(8.));
                    let top = (my - 14.).clamp(40., (win_h - 120.).max(40.));
                    let date_line = if !commit.date_time.is_empty() && !commit.date.is_empty() {
                        format!("{} ({})", commit.date_time, commit.date)
                    } else if !commit.date_time.is_empty() {
                        commit.date_time.clone()
                    } else {
                        commit.date.clone()
                    };
                    root.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(330.))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(rgb(0x181c24))
                            .border_1()
                            .border_color(rgb(0x3a4354))
                            .shadow_lg()
                            .child(
                                column()
                                    .gap(px(4.))
                                    .child(
                                        row()
                                            .gap_1p5()
                                            .child({
                                                let avatar_seed = if !commit.author_email.is_empty()
                                                {
                                                    commit.author_email.as_str()
                                                } else {
                                                    commit.author.as_str()
                                                };
                                                div()
                                                    .size(px(18.))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .overflow_hidden()
                                                    .bg(rgb(0xf0f2f5))
                                                    .child(identicon_avatar(avatar_seed, 18., true))
                                            })
                                            .child(
                                                label(commit.author.clone(), TEXT)
                                                    .text_size(crate::tpx(12.))
                                                    .whitespace_nowrap(),
                                            )
                                            .when(!commit.author_email.is_empty(), |r| {
                                                r.child(
                                                    label(
                                                        format!("<{}>", commit.author_email),
                                                        0x8ab4f8,
                                                    )
                                                    .text_size(crate::tpx(11.5))
                                                    .truncate(),
                                                )
                                            }),
                                    )
                                    .child(
                                        row()
                                            .gap_1p5()
                                            .child(label("Date:", MUTED).text_size(crate::tpx(11.)))
                                            .child(
                                                label(date_line, TEXT)
                                                    .text_size(crate::tpx(11.))
                                                    .truncate(),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .gap_1p5()
                                            .child(label("SHA:", MUTED).text_size(crate::tpx(11.)))
                                            .child(
                                                label(commit.id.clone(), TEAL)
                                                    .font_family(crate::code_font())
                                                    .text_size(crate::tpx(10.5))
                                                    .truncate(),
                                            ),
                                    ),
                            ),
                    )
                },
            )
            .when_some(self.tab_menu.clone(), |root, menu| {
                let left = menu.x.clamp(8., (win_w - 246.).max(8.));
                let top = menu.y.clamp(36., 240.);
                root.child(
                    self.popup_backdrop(
                        "tab-ctx-backdrop",
                        focused_floating_id == Some("tab-ctx-backdrop"),
                        |app| {
                            app.tab_menu = None;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div()
                                .id("tab-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top)),
                        )
                        .child(self.tab_context_menu(&menu, cx)),
                    ),
                )
            })
            .when_some(self.diff_line_menu.clone(), |root, menu| {
                let win_h = f32::from(window.viewport_size().height);
                let left = menu.x.clamp(8., (win_w - 220.).max(8.));
                let top = menu.y.clamp(48., (win_h - 140.).max(48.));
                let targets_primary = menu.targets.clone();
                let targets_discard = menu.targets.clone();
                let is_multi = menu.is_multi;
                let reverse = menu.reverse;
                let primary_label = if reverse {
                    if is_multi {
                        "Unstage Selection"
                    } else {
                        "Unstage this line"
                    }
                } else if is_multi {
                    "Stage selected lines"
                } else {
                    "Stage this line"
                };
                let discard_label = if is_multi {
                    "Discard Selection"
                } else {
                    "Discard this line"
                };
                root.child(
                    self.popup_backdrop(
                        "diff-line-ctx-backdrop",
                        focused_floating_id == Some("diff-line-ctx-backdrop"),
                        |app| {
                            app.diff_line_menu = None;
                        },
                        cx,
                    )
                    .child(
                        consume_popup_card_clicks(
                            div()
                                .id("diff-line-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top)),
                        )
                        .child(
                                    column()
                                        .w(px(200.))
                                        .bg(rgb(0x22262e))
                                        .border_1()
                                        .border_color(rgb(0x3f4656))
                                        .rounded_lg()
                                        .shadow_lg()
                                        .py_1p5()
                                        .child(
                                            button(
                                                "diff-ctx-stage",
                                                primary_label,
                                                cx,
                                                move |app, _, cx| {
                                                    app.diff_line_menu = None;
                                                    if app.task.is_some() {
                                                        return;
                                                    }
                                                    let res = app.current_action_diff().and_then(|current| {
                                                        if reverse {
                                                            git::unstage_lines(&app.repo.root, &current, &targets_primary)
                                                        } else {
                                                            git::stage_lines(&app.repo.root, &current, &targets_primary)
                                                        }
                                                    });
                                                    match res {
                                                        Ok(()) => {
                                                            app.diff_line_selection = None;
                                                            app.start(
                                                                primary_label,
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
                                                    cx.notify();
                                                },
                                            )
                                            .h(px(26.))
                                            .px_3()
                                            .text_size(crate::tpx(12.5))
                                            .text_color(rgb(TEXT)),
                                        )
                                        .when(!reverse, |col| {
                                            col.child(
                                                button(
                                                    "diff-ctx-discard",
                                                    discard_label,
                                                    cx,
                                                    move |app, _, cx| {
                                                        app.diff_line_menu = None;
                                                        if app.task.is_some() {
                                                            return;
                                                        }
                                                        let res = app.current_action_diff().and_then(|current| {
                                                            if let [single] = targets_discard.as_slice() {
                                                                git::discard_line(&app.repo.root, &current, *single)
                                                            } else {
                                                                git::discard_lines(&app.repo.root, &current, &targets_discard)
                                                            }
                                                        });
                                                        match res {
                                                            Ok(()) => {
                                                                app.diff_line_selection = None;
                                                                app.start(
                                                                    discard_label,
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
                                                        cx.notify();
                                                    },
                                                )
                                                .h(px(26.))
                                                .px_3()
                                                .text_size(crate::tpx(12.5))
                                                .text_color(rgb(0xe87b7b)),
                                            )
                                        }),
                                ),
                        ),
                )
            })
            .when(self.ui_tuner_open, |root| {
                root.child(self.ui_tuner_popup(cx))
            })
            .when(!self.toasts.is_empty(), |root| {
                let toasts = self.toasts.clone();
                root.child(
                    column()
                        .id("notice-toast-container")
                        .absolute()
                        .left(px(16.))
                        .bottom(px(36.))
                        .gap_2()
                        .children(toasts.into_iter().map(|toast| {
                            let tid = toast.id;
                            let is_error = toast.variant == crate::ToastVariant::Error;
                            let spinner_frame =
                                ((toast.created_at.elapsed().as_millis() / 75) % 12) as usize;
                            let (accent, icon_el) = match toast.variant {
                                crate::ToastVariant::Success => (
                                    0x09944a,
                                    icons::icon("icons/toast-success.svg", 20., 0xffffff),
                                ),
                                crate::ToastVariant::Error => (
                                    0xd9413d,
                                    icons::icon("icons/toast-error.svg", 20., 0xffffff),
                                ),
                                crate::ToastVariant::Loading => (
                                    0x2d6cdf,
                                    icons::toast_spinner_icon(spinner_frame, 20., 0xffffff),
                                ),
                                crate::ToastVariant::Info => (
                                    0x2d6cdf,
                                    icons::icon("icons/toast-info.svg", 20., 0xffffff),
                                ),
                            };
                            let is_loading = toast.variant == crate::ToastVariant::Loading;
                            let remaining_frac = if is_loading || toast.duration_ms == 0 {
                                None
                            } else {
                                let elapsed_ms = toast.created_at.elapsed().as_secs_f32() * 1000.0;
                                let total_ms = (toast.duration_ms as f32).max(1.0);
                                Some((1.0 - (elapsed_ms / total_ms)).clamp(0.0, 1.0))
                            };
                            div()
                                .id(("notice-toast", tid as usize))
                                .relative()
                                .flex()
                                .w(px(352.))
                                .min_h(px(72.))
                                .pl(px(38.))
                                .rounded(px(4.))
                                .overflow_hidden()
                                .bg(rgb(0x22262e))
                                .border_1()
                                .border_color(rgb(0x3a4252))
                                .shadow_lg()
                                .when(!is_error, |card| {
                                    card.cursor_pointer().on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            app.toasts.retain(|t| t.id != tid);
                                            cx.notify();
                                        },
                                    ))
                                })
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top_0()
                                        .bottom_0()
                                        .w(px(38.))
                                        .bg(rgb(accent))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icon_el),
                                )
                                .when_some(remaining_frac, |card, frac| {
                                    card.child(
                                        div()
                                            .absolute()
                                            .left(px(38.))
                                            .right_0()
                                            .bottom_0()
                                            .h(px(3.))
                                            .bg(rgb(0x171a21))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(frac))
                                                    .bg(rgb(accent)),
                                            ),
                                    )
                                })
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h(px(70.))
                                        .px_3()
                                        .py_2()
                                        .gap_1()
                                        .justify_center()
                                        .child(
                                            label(toast.title, 0xffffff)
                                                .text_size(crate::tpx(13.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .truncate(),
                                        )
                                        .when(!toast.content.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .text_size(crate::tpx(11.5))
                                                    .text_color(rgb(0xb4bece))
                                                    .child(toast.content),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .pt_1p5()
                                        .pr_2()
                                        .flex_shrink_0()
                                        .child(
                                            simple(
                                                ("close-toast-btn", tid as usize),
                                                "✕",
                                                cx,
                                                move |app| {
                                                    app.toasts.retain(|t| t.id != tid);
                                                },
                                            )
                                            .w(px(20.))
                                            .h(px(20.))
                                            .px_0()
                                            .text_size(crate::tpx(11.))
                                            .text_color(rgb(MUTED)),
                                        ),
                                )
                        })),
                )
            })
            .when_some(modal, |root, modal| {
                let mut backdrop = div()
                    .id("modal-backdrop")
                    .track_focus(&self.modal_focus)
                    .occlude()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000075))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, window, cx| {
                        if !app.handle_tuner_mouse_move(event, window, cx) {
                            app.handle_popup_text_drag_move(event, cx);
                        }
                        cx.stop_propagation();
                    }))
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(|app, _, _, cx| {
                            app.dragging_text = None;
                            app.handle_tuner_mouse_up(cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_up(gpui::MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_up(gpui::MouseButton::Middle, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_scroll_wheel(|_, _, cx| {
                        cx.stop_propagation();
                    });
                backdrop = backdrop.flex().items_center().justify_center().child(modal);
                root.child(gpui::deferred(backdrop))
            })
    }
}

fn consume_popup_card_clicks<E: InteractiveElement>(el: E) -> E {
    el.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
        cx.stop_propagation();
    })
    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
        cx.stop_propagation();
    })
    .on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| {
        cx.stop_propagation();
    })
}

fn identicon_avatar(seed: &str, size_px: f32, circular: bool) -> Div {
    const IDENTICON_PALETTE: [u32; 8] = [
        0x6ed4b2, // mint
        0x6ea8f5, // sky blue
        0xa882f2, // lavender
        0xeb9863, // coral orange
        0xe879a8, // rose pink
        0x76cc7e, // leaf green
        0x5cc5db, // cyan
        0xe0b956, // warm gold
    ];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.trim().to_ascii_lowercase().bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let fg = IDENTICON_PALETTE[(hash as usize) % IDENTICON_PALETTE.len()];
    let mut bits = ((hash >> 8) & 0x7fff) as u16;
    if bits.count_ones() < 5 {
        bits |= 0b010_111_010_101_010;
    }
    div().size(px(size_px)).child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                // Keep the 5x5 grid strictly inside the inscribed square of a circle (1 - 1/sqrt(2))/2 ≈ 0.146 -> 0.19 with margin.
                let pad_frac = if circular { 0.19 } else { 0.14 };
                let pad_x = w * pad_frac;
                let pad_y = h * pad_frac;
                let cell_w = (w - pad_x * 2.0) / 5.0;
                let cell_h = (h - pad_y * 2.0) / 5.0;
                let ox = f32::from(bounds.origin.x) + pad_x;
                let oy = f32::from(bounds.origin.y) + pad_y;
                for row_i in 0..5usize {
                    for col_i in 0..5usize {
                        let mirror_col = if col_i < 3 { col_i } else { 4 - col_i };
                        let bit_idx = row_i * 3 + mirror_col;
                        if (bits >> bit_idx) & 1 == 1 {
                            let x0 = ox + col_i as f32 * cell_w;
                            let y0 = oy + row_i as f32 * cell_h;
                            window.paint_quad(gpui::fill(
                                gpui::Bounds::new(
                                    gpui::point(px(x0), px(y0)),
                                    gpui::size(px(cell_w + 0.35), px(cell_h + 0.35)),
                                ),
                                rgb(fg),
                            ));
                        }
                    }
                }
            },
        )
        .size_full(),
    )
}

fn lane_color(lane: usize) -> u32 {
    const LANE_COLORS: [u32; 8] = [
        TEAL,     // 0: teal
        0x4d8bf5, // 1: blue
        0xa673f0, // 2: purple
        0xe5954b, // 3: orange
        0xe06c9f, // 4: pink
        0x6ec278, // 5: green
        0x4bc4d8, // 6: cyan
        0xe5c05b, // 7: yellow
    ];
    LANE_COLORS[lane % LANE_COLORS.len()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefPillKind {
    Head,
    Tag,
    Branch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RefPill {
    kind: RefPillKind,
    name: String,
    has_local: bool,
    has_remote: bool,
}

impl RefPill {
    fn display_name(&self) -> &str {
        if self.kind == RefPillKind::Branch && !self.has_local && self.has_remote {
            self.name
                .split_once('/')
                .map(|(_, rest)| rest)
                .unwrap_or(&self.name)
        } else {
            &self.name
        }
    }
}

fn parse_ref_pills(refs: &str) -> (Vec<RefPill>, bool) {
    parse_ref_pills_with_remotes(refs, &[])
}

fn parse_ref_pills_with_remotes(refs: &str, remotes: &[String]) -> (Vec<RefPill>, bool) {
    let remote_names: Vec<&str> = remotes
        .iter()
        .filter_map(|r| r.split_whitespace().next())
        .filter(|r| !r.is_empty())
        .collect();
    let is_remote_ref = |raw: &str| -> bool {
        if raw.starts_with("refs/") {
            return false;
        }
        let Some((prefix, _)) = raw.split_once('/') else {
            return false;
        };
        if remote_names.is_empty() {
            true
        } else {
            remote_names.contains(&prefix)
        }
    };

    let mut pills: Vec<RefPill> = Vec::new();
    let mut has_head = false;
    let mut remote_raws: Vec<String> = Vec::new();
    for raw in refs.split(',').map(str::trim).filter(|r| !r.is_empty()) {
        if raw.ends_with("/HEAD") || raw == "HEAD" {
            continue;
        }
        if let Some(branch) = raw.strip_prefix("HEAD -> ") {
            has_head = true;
            pills.push(RefPill {
                kind: RefPillKind::Head,
                name: branch.to_string(),
                has_local: true,
                has_remote: false,
            });
        } else if let Some(tag) = raw.strip_prefix("tag: ") {
            pills.push(RefPill {
                kind: RefPillKind::Tag,
                name: tag.to_string(),
                has_local: false,
                has_remote: false,
            });
        } else if is_remote_ref(raw) {
            remote_raws.push(raw.to_string());
        } else {
            pills.push(RefPill {
                kind: RefPillKind::Branch,
                name: raw.to_string(),
                has_local: true,
                has_remote: false,
            });
        }
    }
    for remote in remote_raws {
        let short = remote.split_once('/').map(|(_, rest)| rest).unwrap_or(&remote);
        if let Some(existing) = pills.iter_mut().find(|p| {
            matches!(p.kind, RefPillKind::Head | RefPillKind::Branch) && p.name == short
        }) {
            existing.has_remote = true;
        } else {
            pills.push(RefPill {
                kind: RefPillKind::Branch,
                name: remote,
                has_local: false,
                has_remote: true,
            });
        }
    }
    (pills, has_head)
}

#[derive(Clone, Copy)]
enum GraphListItem {
    Wip,
    EmptyRepo,
    Stash(usize),
    Commit(usize),
    LoadMore,
}

pub(super) struct GraphCache {
    rows: Vec<GraphRow>,
    max_lanes: usize,
}

struct GraphRow {
    lane: usize,
    before: Vec<bool>,
    after: Vec<bool>,
    incoming: Vec<usize>,
    edges: Vec<usize>,
    branch_name: Option<String>,
}

fn compute_graph_lanes(commits: &[git::Commit], pinned_sha: Option<&str>) -> (Vec<GraphRow>, usize) {
    let positions: std::collections::HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(index, commit)| (commit.id.as_str(), index))
        .collect();
    // Build the first-parent chain for any branch pinned to the leftmost lane.
    let mut pinned_chain: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut last_pinned_idx: Option<usize> = None;
    if let Some(mut cur) = pinned_sha {
        while let Some(&idx) = positions.get(cur) {
            if !pinned_chain.insert(commits[idx].id.as_str()) {
                break;
            }
            last_pinned_idx = Some(last_pinned_idx.map_or(idx, |m| m.max(idx)));
            if let Some(p0) = commits[idx].parents.first() {
                cur = p0.as_str();
            } else {
                break;
            }
        }
    }
    let mut branch_names: Vec<Option<String>> = vec![None; commits.len()];
    for (index, commit) in commits.iter().enumerate() {
        let (pills, _) = parse_ref_pills(&commit.refs);
        let direct_branch = pills
            .iter()
            .find(|p| p.kind == RefPillKind::Head)
            .or_else(|| pills.iter().find(|p| p.kind == RefPillKind::Branch && p.has_local))
            .or_else(|| pills.iter().find(|p| p.kind == RefPillKind::Branch))
            .map(|p| p.name.clone());
        let resolved = direct_branch.or_else(|| branch_names[index].clone());
        if let Some(ref bname) = resolved {
            branch_names[index] = Some(bname.clone());
            for parent in &commit.parents {
                if let Some(&p_idx) = positions.get(parent.as_str()) {
                    if p_idx > index && branch_names[p_idx].is_none() {
                        branch_names[p_idx] = Some(bname.clone());
                    }
                }
            }
        }
    }
    let mut lanes = Vec::<Option<&str>>::new();
    let mut rows = Vec::with_capacity(commits.len());
    let mut max_lanes = 1usize;

    for (index, commit) in commits.iter().enumerate() {
        let before: Vec<bool> = lanes.iter().map(Option::is_some).collect();
        let is_pinned = pinned_chain.contains(commit.id.as_str());
        let reserve_lane0 = last_pinned_idx.is_some_and(|end| index <= end);
        let matching: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| (*slot == Some(commit.id.as_str())).then_some(i))
            .collect();
        let lane = if is_pinned {
            0
        } else if let Some(&first) = matching.first() {
            first
        } else {
            let start_lane = if reserve_lane0 { 1 } else { 0 };
            while lanes.len() < start_lane {
                lanes.push(None);
            }
            lanes[start_lane..]
                .iter()
                .position(Option::is_none)
                .map(|off| start_lane + off)
                .unwrap_or(lanes.len())
        };
        while lanes.len() <= lane {
            lanes.push(None);
        }
        let mut incoming = Vec::new();
        for &slot_idx in &matching {
            lanes[slot_idx] = None;
            if slot_idx != lane {
                incoming.push(slot_idx);
            }
        }

        let mut edges = Vec::new();
        for (parent_idx, parent) in commit.parents.iter().enumerate() {
            if !positions
                .get(parent.as_str())
                .is_some_and(|position| *position > index)
            {
                continue;
            }
            let parent_pinned = pinned_chain.contains(parent.as_str());
            // Keep first-parent lineage straight on the current lane so the main trunk never drifts.
            let target = if parent_pinned {
                0
            } else if parent_idx == 0 && lanes[lane].is_none() && !(reserve_lane0 && lane == 0) {
                lane
            } else if let Some(existing) = lanes.iter().position(|slot| *slot == Some(parent.as_str())) {
                existing
            } else if lanes[lane].is_none() && !(reserve_lane0 && lane == 0) {
                lane
            } else {
                let start_lane = if reserve_lane0 { 1 } else { 0 };
                while lanes.len() < start_lane {
                    lanes.push(None);
                }
                lanes[start_lane..]
                    .iter()
                    .position(Option::is_none)
                    .map(|off| start_lane + off)
                    .unwrap_or(lanes.len())
            };
            while lanes.len() <= target {
                lanes.push(None);
            }
            lanes[target] = Some(parent.as_str());
            edges.push(target);
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        max_lanes = max_lanes.max(lanes.len().max(lane + 1));
        rows.push(GraphRow {
            lane,
            before,
            after: lanes.iter().map(Option::is_some).collect(),
            incoming,
            edges,
            branch_name: branch_names[index].clone(),
        });
    }
    (rows, max_lanes)
}

fn capture(window: &Window, path: &str) -> Result<(), String> {
    let path = std::path::Path::new(path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    window.save_frame(path).map_err(|error| error.to_string())
}

fn diff_change_indices(diff: &str) -> std::collections::HashMap<(bool, usize), usize> {
    let mut changes = std::collections::HashMap::new();
    let mut starts = None;
    for (index, line) in diff.lines().enumerate() {
        if line.starts_with("diff --git") {
            starts = None;
        } else if line.starts_with("@@ ") {
            let mut fields = line.split_whitespace().skip(1);
            let mut number = || {
                fields
                    .next()?
                    .get(1..)?
                    .split(',')
                    .next()?
                    .parse::<usize>()
                    .ok()
            };
            starts = number().zip(number());
        } else if let Some((old, new)) = &mut starts {
            match line.as_bytes().first() {
                Some(b'-') => {
                    changes.insert((false, *old), index);
                    *old += 1;
                }
                Some(b'+') => {
                    changes.insert((true, *new), index);
                    *new += 1;
                }
                Some(b' ') => {
                    *old += 1;
                    *new += 1;
                }
                _ => {}
            }
        }
    }
    changes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MinimapSpan {
    pub(super) start: u8,
    pub(super) len: u8,
    pub(super) color: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MinimapLine {
    pub(super) spans: Vec<MinimapSpan>,
    /// 0 = context/normal, 1 = added, 2 = deleted, 3 = modified (both), 4 = hunk header
    pub(super) kind: u8,
}

pub(super) fn minimap_syntax_spans(
    text: &str,
    path: &str,
    tab_size: usize,
    syntax_on: bool,
    state: &mut syntax::HighlightState,
) -> Vec<MinimapSpan> {
    const MAX_COLS: usize = 120;
    const DEFAULT_TOKEN_COLOR: u32 = 0x9aa5b8;

    let expanded = syntax::expand_tabs(text, tab_size.clamp(1, 8));
    if expanded.trim().is_empty() {
        if syntax_on {
            let _ = syntax::highlight_line_with_state(&expanded, path, state);
        }
        return Vec::new();
    }
    let hl = if syntax_on {
        syntax::highlight_line_with_state(&expanded, path, state)
    } else {
        Vec::new()
    };

    let mut out: Vec<MinimapSpan> = Vec::new();
    let mut hl_idx = 0usize;
    let mut col = 0usize;
    for (byte_idx, ch) in expanded.char_indices() {
        if col >= MAX_COLS {
            break;
        }
        while hl_idx < hl.len() && hl[hl_idx].0.end <= byte_idx {
            hl_idx += 1;
        }
        if !ch.is_whitespace() {
            let color = if hl_idx < hl.len()
                && byte_idx >= hl[hl_idx].0.start
                && byte_idx < hl[hl_idx].0.end
            {
                hl[hl_idx].1
            } else {
                DEFAULT_TOKEN_COLOR
            };
            let col_u8 = col as u8;
            if let Some(last) = out.last_mut() {
                let last_end = last.start.saturating_add(last.len);
                // Only merge strictly contiguous non-whitespace characters of the same color
                // so spaces and token boundaries stay clearly visible in the minimap.
                if last.color == color && col_u8 == last_end {
                    last.len = last.len.saturating_add(1);
                    col += 1;
                    continue;
                }
            }
            out.push(MinimapSpan {
                start: col_u8,
                len: 1,
                color,
            });
        }
        col += 1;
    }
    out
}

pub(super) fn build_diff_minimap_lines(
    rows: &[ComparisonRow],
    row_states: &[(syntax::HighlightState, syntax::HighlightState)],
    path: &str,
    tab_size: usize,
    syntax_on: bool,
) -> Vec<MinimapLine> {
    rows.iter()
        .enumerate()
        .map(|(idx, (old, new))| {
            let (mut old_st, mut new_st) = row_states
                .get(idx)
                .copied()
                .unwrap_or((syntax::HighlightState::Normal, syntax::HighlightState::Normal));
            match (old, new) {
                (None, None) => MinimapLine {
                    spans: Vec::new(),
                    kind: 4,
                },
                (Some((_, o_text, o_ch)), Some((_, n_text, n_ch))) => {
                    let kind = match (*o_ch, *n_ch) {
                        (true, true) => 3,
                        (true, false) => 2,
                        (false, true) => 1,
                        (false, false) => 0,
                    };
                    let mut spans =
                        minimap_syntax_spans(n_text.as_ref(), path, tab_size, syntax_on, &mut new_st);
                    if spans.is_empty() && *o_ch {
                        spans = minimap_syntax_spans(
                            o_text.as_ref(),
                            path,
                            tab_size,
                            syntax_on,
                            &mut old_st,
                        );
                    }
                    MinimapLine { spans, kind }
                }
                (Some((_, o_text, o_ch)), None) => {
                    let spans =
                        minimap_syntax_spans(o_text.as_ref(), path, tab_size, syntax_on, &mut old_st);
                    MinimapLine {
                        spans,
                        kind: if *o_ch { 2 } else { 0 },
                    }
                }
                (None, Some((_, n_text, n_ch))) => {
                    let spans =
                        minimap_syntax_spans(n_text.as_ref(), path, tab_size, syntax_on, &mut new_st);
                    MinimapLine {
                        spans,
                        kind: if *n_ch { 1 } else { 0 },
                    }
                }
            }
        })
        .collect()
}

pub(super) const MINIMAP_LINE_H: f32 = 1.0;
pub(super) const MINIMAP_ROW_PITCH: f32 = 2.0; // 1px line + 1px gap

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MinimapLayout {
    pub(super) total_rows: usize,
    pub(super) visible_rows: f32,
    pub(super) content_h: f32,
    pub(super) scroll_y: f32,
    pub(super) lens_top: f32,
    pub(super) lens_h: f32,
    pub(super) lens_travel: f32,
    pub(super) max_editor_top: f32,
}

impl MinimapLayout {
    pub(super) fn compute(
        total_rows: usize,
        visible_rows: f32,
        cur_top_row: f32,
        viewport_h: f32,
    ) -> Self {
        let viewport_h = viewport_h.max(1.0);
        let visible_rows = visible_rows.max(1.0);
        let total_f = total_rows as f32;
        let content_h = total_f * MINIMAP_ROW_PITCH;
        let max_editor_top = (total_f - visible_rows).max(0.0);
        let max_mm_scroll = (content_h - viewport_h).max(0.0);
        let clamped_top = cur_top_row.clamp(0.0, max_editor_top);
        let progress = if max_editor_top > 0.0 {
            (clamped_top / max_editor_top).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let scroll_y = progress * max_mm_scroll;
        let lens_h = (visible_rows.min(total_f.max(1.0)) * MINIMAP_ROW_PITCH).clamp(4.0, viewport_h);
        let lens_top = (clamped_top * MINIMAP_ROW_PITCH - scroll_y)
            .clamp(0.0, (viewport_h - lens_h).max(0.0));
        let lens_travel = if max_mm_scroll > 0.0 {
            (viewport_h - lens_h).max(0.0)
        } else {
            (max_editor_top * MINIMAP_ROW_PITCH).max(0.0)
        };
        Self {
            total_rows,
            visible_rows,
            content_h,
            scroll_y,
            lens_top,
            lens_h,
            lens_travel,
            max_editor_top,
        }
    }

    /// Map a click Y offset (relative to minimap top) to the underlying file row index.
    pub(super) fn row_for_rel_y(&self, rel_y: f32) -> f32 {
        let max_y = self.content_h.max(0.0);
        ((rel_y + self.scroll_y).clamp(0.0, max_y)) / MINIMAP_ROW_PITCH
    }

    /// Map a dragged lens top (relative to minimap top) to the desired editor top row.
    pub(super) fn editor_top_for_lens_y(&self, desired_lens_top: f32) -> f32 {
        if self.max_editor_top <= 0.0 || self.lens_travel <= 0.0 {
            return 0.0;
        }
        let frac = (desired_lens_top / self.lens_travel).clamp(0.0, 1.0);
        frac * self.max_editor_top
    }
}

pub(super) fn paint_minimap_bars(
    window: &mut gpui::Window,
    x0: f32,
    top: f32,
    w: f32,
    h: f32,
    lines: &[MinimapLine],
    layout: &MinimapLayout,
) {
    if lines.is_empty() || h <= 1.0 || w <= 4.0 {
        return;
    }
    let pad_l = 6.0;
    let pad_r = 4.0;
    let inner_x = x0 + pad_l;
    let inner_w = (w - pad_l - pad_r).max(4.0);
    let cols_scale = 110.0_f32;

    let first_idx = (layout.scroll_y / MINIMAP_ROW_PITCH).floor().max(0.0) as usize;
    let last_idx = (((layout.scroll_y + h) / MINIMAP_ROW_PITCH).ceil().max(0.0) as usize)
        .min(lines.len());

    for (offset, line) in lines[first_idx..last_idx].iter().enumerate() {
        let idx = first_idx + offset;
        let y = top + (idx as f32) * MINIMAP_ROW_PITCH - layout.scroll_y;
        if y + MINIMAP_LINE_H < top || y >= top + h {
            continue;
        }
        if line.kind == 4 {
            window.paint_quad(gpui::fill(
                gpui::Bounds::new(
                    gpui::point(px(inner_x), px(y)),
                    gpui::size(px(inner_w), px(MINIMAP_LINE_H)),
                ),
                gpui::rgba(0x4b556866),
            ));
            continue;
        }
        for span in &line.spans {
            let bx = inner_x + ((span.start as f32 / cols_scale) * inner_w);
            if bx >= inner_x + inner_w {
                continue;
            }
            let raw_w = (span.len as f32 / cols_scale) * inner_w;
            let bw = raw_w
                .max(0.85)
                .min((inner_x + inner_w - bx).max(0.5));
            let rgba_val = (span.color << 8) | 0xcc;
            window.paint_quad(gpui::fill(
                gpui::Bounds::new(
                    gpui::point(px(bx), px(y)),
                    gpui::size(px(bw), px(MINIMAP_LINE_H)),
                ),
                gpui::rgba(rgba_val),
            ));
        }
    }
}

pub(super) struct ComparisonData {
    rows: Vec<ComparisonRow>,
    row_states: Vec<(syntax::HighlightState, syntax::HighlightState)>,
    hunks: Vec<usize>,
    hunk_headers: Vec<String>,
    changes: std::collections::HashMap<(bool, usize), usize>,
    max_line_no: usize,
    max_line_chars: usize,
    ruler_spans: Vec<(usize, usize, bool, bool)>,
    minimap_lines: Vec<MinimapLine>,
}

fn line_num_col_width(max_line: usize, zoom: f32) -> f32 {
    let digits = max_line.max(100).to_string().len().max(3);
    ((digits as f32 * 8.6 + 16.0) * zoom).round().max(34.0)
}

fn compute_comparison_states(
    rows: &[ComparisonRow],
    path: &str,
) -> Vec<(syntax::HighlightState, syntax::HighlightState)> {
    let mut states = Vec::with_capacity(rows.len());
    let mut old_state = syntax::HighlightState::Normal;
    let mut new_state = syntax::HighlightState::Normal;
    let mut last_old_line: Option<usize> = None;
    let mut last_new_line: Option<usize> = None;
    for (old, new) in rows {
        if old.is_none() && new.is_none() {
            old_state = syntax::HighlightState::Normal;
            new_state = syntax::HighlightState::Normal;
            last_old_line = None;
            last_new_line = None;
            states.push((old_state, new_state));
            continue;
        }
        if let Some((num, _, _)) = old {
            if last_old_line.is_some_and(|prev| *num != prev + 1) {
                old_state = syntax::HighlightState::Normal;
            }
            last_old_line = Some(*num);
        }
        if let Some((num, _, _)) = new {
            if last_new_line.is_some_and(|prev| *num != prev + 1) {
                new_state = syntax::HighlightState::Normal;
            }
            last_new_line = Some(*num);
        }
        states.push((old_state, new_state));
        if let Some((_, text, _)) = old {
            let _ = syntax::highlight_line_with_state(text.as_ref(), path, &mut old_state);
        }
        if let Some((_, text, _)) = new {
            let _ = syntax::highlight_line_with_state(text.as_ref(), path, &mut new_state);
        }
    }
    states
}

type ComparisonCell = Option<(usize, SharedString, bool)>;
type ComparisonRow = (ComparisonCell, ComparisonCell);
fn comparison_rows(diff: &str, layout: DiffLayout) -> (Vec<ComparisonRow>, Vec<usize>) {
    let inline = layout == DiffLayout::Inline;
    let mut rows = Vec::new();
    let mut hunks = Vec::new();
    let (mut old, mut new) = (1, 1);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    fn flush(
        rows: &mut Vec<ComparisonRow>,
        removed: &mut Vec<ComparisonCell>,
        added: &mut Vec<ComparisonCell>,
        inline: bool,
    ) {
        if inline {
            rows.extend(removed.drain(..).map(|cell| (cell, None)));
            rows.extend(added.drain(..).map(|cell| (None, cell)));
            return;
        }
        let count = removed.len().max(added.len());
        removed.resize(count, None);
        added.resize(count, None);
        rows.extend(removed.drain(..).zip(added.drain(..)));
    }
    for line in diff.lines() {
        if line.starts_with("@@ -") {
            flush(&mut rows, &mut removed, &mut added, inline);
            hunks.push(rows.len());
            if layout == DiffLayout::Hunks {
                rows.push((None, None));
            }
            let mut fields = line.split_whitespace().skip(1);
            old = fields
                .next()
                .and_then(|s| s.trim_start_matches('-').split(',').next()?.parse().ok())
                .unwrap_or(1);
            new = fields
                .next()
                .and_then(|s| s.trim_start_matches('+').split(',').next()?.parse().ok())
                .unwrap_or(1);
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || (hunks.is_empty()
                && (line.starts_with("--- ")
                    || line.starts_with("+++ ")
                    || line.starts_with("new file mode ")
                    || line.starts_with("deleted file mode ")
                    || line.starts_with("old mode ")
                    || line.starts_with("new mode ")
                    || line.starts_with("similarity index ")
                    || line.starts_with("rename from ")
                    || line.starts_with("rename to ")))
            || line.starts_with("\\ No newline")
        {
            continue;
        } else if let Some(content) = line.strip_prefix('-') {
            removed.push(Some((old, content.to_owned().into(), true)));
            old += 1;
        } else if let Some(content) = line.strip_prefix('+') {
            added.push(Some((new, content.to_owned().into(), true)));
            new += 1;
        } else {
            flush(&mut rows, &mut removed, &mut added, inline);
            let content = SharedString::from(line.strip_prefix(' ').unwrap_or(line).to_owned());
            rows.push((
                Some((old, content.clone(), false)),
                Some((new, content, false)),
            ));
            old += 1;
            new += 1;
        }
    }
    flush(&mut rows, &mut removed, &mut added, inline);
    if layout != DiffLayout::Hunks && hunks.len() == 1 {
        let mut change_blocks = Vec::new();
        let mut in_change = false;
        for (idx, (l, r)) in rows.iter().enumerate() {
            let changed = l.as_ref().is_some_and(|c| c.2) || r.as_ref().is_some_and(|c| c.2);
            if changed && !in_change {
                change_blocks.push(idx);
            }
            in_change = changed;
        }
        if !change_blocks.is_empty() {
            hunks = change_blocks;
        }
    }
    (rows, hunks)
}

#[cfg(test)]
mod comparison_tests {
    use super::*;
    #[test]
    fn control_and_command_p_can_open_and_dismiss_the_palette() {
        for chord in ["ctrl-p", "cmd-p"] {
            let key = gpui::Keystroke::parse(chord).unwrap();
            assert!(palette_shortcut_applies(&key, false, false, false), "{chord}");
            assert!(palette_shortcut_applies(&key, true, true, false), "{chord}");
            assert!(!palette_shortcut_applies(&key, true, false, true), "{chord}");
        }
        let bare_p = gpui::Keystroke::parse("p").unwrap();
        assert!(!palette_shortcut_applies(&bare_p, false, false, false));
        assert!(!palette_shortcut_applies(&bare_p, true, true, false));
    }

    #[test]
    fn aligns_insertions_and_preserves_hunk_numbers() {
        let (rows, hunks) = comparison_rows(
            "@@ -10,2 +20,4 @@\n same\n+one\n+two\n end\n@@ -50 +60 @@\n-old\n+new",
            DiffLayout::Split,
        );
        assert_eq!(hunks, [0, 4]);
        assert!(rows[1].0.is_none());
        assert!(rows[2].0.is_none());
        assert_eq!(rows[3].0.as_ref().unwrap().0, 11);
        assert_eq!(rows[3].1.as_ref().unwrap().0, 23);
        assert_eq!(rows[4].0.as_ref().unwrap().0, 50);
        assert_eq!(rows[4].1.as_ref().unwrap().0, 60);
    }

    #[test]
    fn hunks_reserve_a_header_row_for_each_change_block() {
        let (rows, hunks) = comparison_rows(
            "@@ -10 +20 @@\n-old\n+new\n@@ -50 +60 @@\n-before\n+after",
            DiffLayout::Hunks,
        );
        assert_eq!(hunks, [0, 2]);
        assert_eq!(rows[0], (None, None));
        assert_eq!(rows[2], (None, None));
        assert_eq!(rows[3].0.as_ref().unwrap().0, 50);
        assert_eq!(rows[3].1.as_ref().unwrap().0, 60);
    }

    #[test]
    fn inline_keeps_replacements_in_order_and_updates_hunk_offsets() {
        let (rows, hunks) = comparison_rows(
            "@@ -10,2 +20,2 @@\n--- old\n-second\n+++ new\n+second\n@@ -50 +60 @@\n-old\n+new",
            DiffLayout::Inline,
        );
        assert_eq!(hunks, [0, 4]);
        assert_eq!(rows[0], (Some((10, "-- old".into(), true)), None));
        assert_eq!(rows[1], (Some((11, "second".into(), true)), None));
        assert_eq!(rows[2], (None, Some((20, "++ new".into(), true))));
        assert_eq!(rows[3], (None, Some((21, "second".into(), true))));
    }

    #[test]
    fn split_whole_file_tracks_each_change_block_for_navigation() {
        let diff = "diff --git a/a.py b/a.py\nindex 111..222 100644\n--- a/a.py\n+++ b/a.py\n@@ -1,5 +1,6 @@\n line1\n-old2\n+new2\n line3\n line4\n+added5\n line5";
        let (rows, hunks) = comparison_rows(diff, DiffLayout::Split);
        assert_eq!(rows.len(), 6);
        assert_eq!(hunks, vec![1, 4]);
        assert_eq!(rows[0].0.as_ref().unwrap().1.as_ref(), "line1");
        assert_eq!(rows[0].1.as_ref().unwrap().1.as_ref(), "line1");
        assert_eq!(rows[1].0.as_ref().unwrap().1.as_ref(), "old2");
        assert_eq!(rows[1].1.as_ref().unwrap().1.as_ref(), "new2");
        assert!(rows[4].0.is_none());
        assert_eq!(rows[4].1.as_ref().unwrap().1.as_ref(), "added5");
    }

    #[test]
    fn graph_lanes_keep_main_trunk_on_lane_zero() {
        let mk = |id: &str, parents: &[&str]| git::Commit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        // Merge commit M -> parents [A, B], both A and B -> common ancestor C -> root R.
        let commits = vec![
            mk("M", &["A", "B"]),
            mk("B", &["C"]),
            mk("A", &["C"]),
            mk("C", &["R"]),
            mk("R", &[]),
        ];
        let (rows, max_lanes) = compute_graph_lanes(&commits, None);
        assert_eq!(max_lanes, 2);
        assert_eq!(rows[0].lane, 0); // M on trunk
        assert_eq!(rows[1].lane, 1); // B on side lane
        assert_eq!(rows[2].lane, 0); // A stays on trunk
        assert_eq!(rows[3].lane, 0); // C converges back onto trunk lane 0!
        assert_eq!(rows[3].incoming, vec![1]);
        assert_eq!(rows[4].lane, 0); // R stays on trunk lane 0!
    }

    #[test]
    fn ref_pills_combine_matching_local_and_remote_branches() {
        let (pills, has_head) = parse_ref_pills("HEAD -> main, origin/main, origin/HEAD, tag: v1.0");
        assert!(has_head);
        assert_eq!(pills.len(), 2);
        assert_eq!(pills[0].kind, RefPillKind::Head);
        assert_eq!(pills[0].name, "main");
        assert!(pills[0].has_local);
        assert!(pills[0].has_remote);
        assert_eq!(pills[1].kind, RefPillKind::Tag);
        assert_eq!(pills[1].name, "v1.0");
    }

    #[test]
    fn file_tree_nests_compacts_sorts_and_collapses_folders() {
        let paths = [
            "README.md",
            "src/ui/panels/a.rs",
            "src/ui/panels/b.rs",
            "src/ui/mod.rs",
            "pkg/sub/only.txt",
        ];
        let mut collapsed = std::collections::HashSet::new();
        let rows = flatten_file_tree(&paths, "wip-u", &collapsed, false);
        // Folders come before root files; pkg/sub compacts into "pkg/sub"; src/ui compacts into "src/ui".
        assert!(matches!(
            &rows[0],
            FileTreeRow::Folder { label, depth: 0, file_count: 1, .. } if label == "pkg/sub"
        ));
        assert!(matches!(
            &rows[1],
            FileTreeRow::File { name, depth: 1, .. } if name == "only.txt"
        ));
        assert!(matches!(
            &rows[2],
            FileTreeRow::Folder { label, depth: 0, file_count: 3, .. } if label == "src/ui"
        ));
        assert!(matches!(
            &rows[3],
            FileTreeRow::Folder { label, depth: 1, file_count: 2, .. } if label == "panels"
        ));
        assert!(matches!(
            &rows[6],
            FileTreeRow::File { name, depth: 1, .. } if name == "mod.rs"
        ));
        assert!(matches!(
            &rows[7],
            FileTreeRow::File { name, depth: 0, .. } if name == "README.md"
        ));

        collapsed.insert("wip-u:src/ui".into());
        let rows_collapsed = flatten_file_tree(&paths, "wip-u", &collapsed, false);
        assert!(!rows_collapsed
            .iter()
            .any(|r| matches!(r, FileTreeRow::File { name, .. } if name == "a.rs" || name == "mod.rs")));

        // Trailing-slash empty directory entries render cleanly under their parent folder
        let with_empty = ["src/empty_dir/", "root_empty/"];
        let empty_rows = flatten_file_tree(&with_empty, "wip-u", &std::collections::HashSet::new(), false);
        assert!(matches!(
            &empty_rows[0],
            FileTreeRow::Folder { label, depth: 0, file_count: 1, .. } if label == "src"
        ));
        assert!(matches!(
            &empty_rows[1],
            FileTreeRow::File { name, path, depth: 1, .. } if name == "empty_dir/" && path == "src/empty_dir/"
        ));
        assert!(matches!(
            &empty_rows[2],
            FileTreeRow::File { name, path, depth: 0, .. } if name == "root_empty/" && path == "root_empty/"
        ));
    }

    #[test]
    fn file_tree_reverse_sort_and_empty_paths() {
        let paths = ["", "/", "a.rs", "z.rs", "alpha/one.rs", "zeta/two.rs"];
        let rows = flatten_file_tree(&paths, "wip-s", &std::collections::HashSet::new(), true);
        // Reversed: zeta folder before alpha folder, then z.rs before a.rs
        assert!(matches!(&rows[0], FileTreeRow::Folder { label, .. } if label == "zeta"));
        assert!(matches!(&rows[2], FileTreeRow::Folder { label, .. } if label == "alpha"));
        assert!(matches!(&rows[4], FileTreeRow::File { name, .. } if name == "z.rs"));
        assert!(matches!(&rows[5], FileTreeRow::File { name, .. } if name == "a.rs"));
    }

    #[test]
    fn ref_pills_handles_detached_head_multiple_tags_and_remotes() {
        let (empty, has_head) = parse_ref_pills("");
        assert!(empty.is_empty());
        assert!(!has_head);

        let (pills, has_head) = parse_ref_pills("HEAD, origin/release, tag: v1.0, tag: v1.1");
        assert!(!has_head);
        assert!(pills.iter().any(|p| p.kind == RefPillKind::Branch
            && p.name == "origin/release"
            && p.display_name() == "release"
            && p.has_remote
            && !p.has_local));

        // Slashed local branch + matching remote combine into a single pill with both icons
        let remotes = vec!["origin https://example.com/repo.git".to_string()];
        let (slashed, _) = parse_ref_pills_with_remotes(
            "feature/auth, origin/feature/auth, origin/bugfix/login",
            &remotes,
        );
        assert_eq!(slashed.len(), 2);
        assert_eq!(slashed[0].name, "feature/auth");
        assert_eq!(slashed[0].display_name(), "feature/auth");
        assert!(slashed[0].has_local && slashed[0].has_remote);
        assert_eq!(slashed[1].name, "origin/bugfix/login");
        assert_eq!(slashed[1].display_name(), "bugfix/login");
        assert!(!slashed[1].has_local && slashed[1].has_remote);
        let tags: Vec<&str> = pills
            .iter()
            .filter(|p| p.kind == RefPillKind::Tag)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(tags, vec!["v1.0", "v1.1"]);
    }

    #[test]
    fn diff_change_indices_and_line_num_col_width() {
        let diff = "\
diff --git a/f.txt b/f.txt
--- a/f.txt
+++ b/f.txt
@@ -1,3 +1,3 @@
 keep
-old
+new
 tail
";
        let map = diff_change_indices(diff);
        assert_eq!(map.get(&(false, 2)), Some(&5));
        assert_eq!(map.get(&(true, 2)), Some(&6));
        assert_eq!(map.get(&(false, 1)), None);

        let w_small = line_num_col_width(9, 1.0);
        let w_large = line_num_col_width(10_000, 1.0);
        let w_zoomed = line_num_col_width(10_000, 1.5);
        assert!(w_large > w_small);
        assert!(w_zoomed > w_large);
    }

    #[test]
    fn compute_graph_lanes_handles_empty_and_octopus_merge() {
        let (empty_rows, empty_lanes) = compute_graph_lanes(&[], None);
        assert!(empty_rows.is_empty());
        assert_eq!(empty_lanes, 1);

        let mk = |id: &str, parents: &[&str]| git::Commit {
            id: id.into(),
            parents: parents.iter().map(|s| (*s).into()).collect(),
            ..Default::default()
        };
        let commits = vec![
            mk("M", &["P1", "P2", "P3"]),
            mk("P1", &["ROOT"]),
            mk("P2", &["ROOT"]),
            mk("P3", &["ROOT"]),
            mk("ROOT", &[]),
        ];
        let (rows, max_lanes) = compute_graph_lanes(&commits, None);
        assert_eq!(rows.len(), 5);
        assert!(max_lanes >= 3);
        assert_eq!(rows[0].lane, 0);
        assert_eq!(rows[4].lane, 0);
    }

    #[test]
    fn untracked_added_file_diff_shows_additions_only_on_new_side() {
        let diff = git::format_untracked_file_diff("src/new.rs", "fn hi() {}\nlet x = 1;\n");
        assert!(diff.contains("--- /dev/null"));
        assert!(diff.contains("+++ b/src/new.rs"));
        assert!(diff.contains("@@ -0,0 +1,2 @@"));

        // Split view: left (original) must be empty, right (new) must show added lines
        let (split_rows, split_hunks) = comparison_rows(&diff, DiffLayout::Split);
        assert_eq!(split_rows.len(), 2);
        assert_eq!(split_hunks, vec![0]);
        assert!(split_rows[0].0.is_none());
        assert_eq!(split_rows[0].1, Some((1, "fn hi() {}".into(), true)));
        assert!(split_rows[1].0.is_none());
        assert_eq!(split_rows[1].1, Some((2, "let x = 1;".into(), true)));

        // Inline view: every line is an addition with no old-side line
        let (inline_rows, _) = comparison_rows(&diff, DiffLayout::Inline);
        assert_eq!(inline_rows.len(), 2);
        assert!(inline_rows.iter().all(|(old, new)| old.is_none() && new.as_ref().is_some_and(|c| c.2)));

        // Hunks view: hunk header + 2 added lines
        let (hunk_rows, hunk_starts) = comparison_rows(&diff, DiffLayout::Hunks);
        assert_eq!(hunk_starts, vec![0]);
        assert_eq!(hunk_rows.len(), 3);
        assert_eq!(hunk_rows[0], (None, None));
        assert_eq!(hunk_rows[1], (None, Some((1, "fn hi() {}".into(), true))));
        assert_eq!(hunk_rows[2], (None, Some((2, "let x = 1;".into(), true))));
    }

    #[test]
    fn minimap_syntax_spans_and_diff_minimap_classify_rows() {
        let mut st = syntax::HighlightState::Normal;
        assert!(minimap_syntax_spans("", "a.rs", 4, true, &mut st).is_empty());
        assert!(minimap_syntax_spans("   \t  ", "a.rs", 4, true, &mut st).is_empty());

        let spans = minimap_syntax_spans(
            "\tfn greet() { let s = \"hi\"; 42 } // ok",
            "a.rs",
            4,
            true,
            &mut st,
        );
        assert!(spans.len() >= 4, "should emit multiple syntax-colored spans");
        assert_eq!(spans[0].start, 4); // tab expanded to 4 cols
        let distinct_colors: std::collections::HashSet<u32> =
            spans.iter().map(|s| s.color).collect();
        assert!(
            distinct_colors.len() >= 3,
            "minimap should preserve distinct syntax highlight colors"
        );

        // Single spaces between same-color words must stay separate (visible whitespace)
        let spaced = minimap_syntax_spans("foo bar baz", "notes.txt", 4, false, &mut st);
        assert_eq!(spaced.len(), 3);
        assert_eq!((spaced[0].start, spaced[0].len), (0, 3));
        assert_eq!((spaced[1].start, spaced[1].len), (4, 3));
        assert_eq!((spaced[2].start, spaced[2].len), (8, 3));

        let diff = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,3 +1,3 @@
 fn keep() {}
-let old_val = 1;
+let new_val = 2;
+// added comment
";
        let (rows, _) = comparison_rows(diff, DiffLayout::Split);
        let row_states = compute_comparison_states(&rows, "a.rs");
        let mm = build_diff_minimap_lines(&rows, &row_states, "a.rs", 4, true);
        assert_eq!(mm.len(), 3);
        assert_eq!(mm[0].kind, 0); // context
        assert_eq!(mm[1].kind, 3); // modified (both old & new changed)
        assert_eq!(mm[2].kind, 1); // added
        assert!(!mm[2].spans.is_empty());

        // Short file: fixed 2px pitch (1px line + 1px gap), no minimap scroll
        let short = MinimapLayout::compute(25, 40.0, 0.0, 600.0);
        assert_eq!(short.content_h, 50.0);
        assert_eq!(short.scroll_y, 0.0);
        assert_eq!(short.lens_top, 0.0);

        // Large file: gradual proportional minimap scroll from 0 to (content_h - viewport_h)
        let top_l = MinimapLayout::compute(1000, 40.0, 0.0, 600.0);
        assert_eq!(top_l.content_h, 2000.0);
        assert_eq!(top_l.scroll_y, 0.0);
        assert_eq!(top_l.lens_top, 0.0);
        assert_eq!(top_l.lens_h, 80.0);

        let mid_l = MinimapLayout::compute(1000, 40.0, 480.0, 600.0);
        assert!((mid_l.scroll_y - 700.0).abs() < 0.01);
        assert!((mid_l.lens_top - 260.0).abs() < 0.01);

        let bot_l = MinimapLayout::compute(1000, 40.0, 960.0, 600.0);
        assert!((bot_l.scroll_y - 1400.0).abs() < 0.01);
        assert!((bot_l.lens_top - 520.0).abs() < 0.01);
        assert!((bot_l.editor_top_for_lens_y(bot_l.lens_top) - 960.0).abs() < 0.01);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FileTreeRow {
    Folder {
        key: String,
        full_path: String,
        label: String,
        depth: usize,
        file_count: usize,
        collapsed: bool,
    },
    File {
        path: String,
        name: String,
        depth: usize,
        orig_index: usize,
    },
}

#[derive(Default)]
struct FileTreeNode {
    dirs: std::collections::BTreeMap<String, FileTreeNode>,
    files: Vec<(String, String, usize)>, // (name, full_path, orig_index)
}

impl FileTreeNode {
    fn total_files(&self) -> usize {
        self.files.len() + self.dirs.values().map(Self::total_files).sum::<usize>()
    }

    fn emit(
        &self,
        scope: &str,
        prefix: &str,
        depth: usize,
        collapsed: &std::collections::HashSet<String>,
        reverse: bool,
        out: &mut Vec<FileTreeRow>,
    ) {
        let mut dir_entries: Vec<(&String, &FileTreeNode)> = self.dirs.iter().collect();
        if reverse {
            dir_entries.reverse();
        }
        for (seg, mut child) in dir_entries {
            let mut label = seg.clone();
            let mut full_path = if prefix.is_empty() {
                seg.clone()
            } else {
                format!("{prefix}/{seg}")
            };
            // Compact single-child folder chains.
            while child.files.is_empty() && child.dirs.len() == 1 {
                let (next_seg, next_child) = child.dirs.iter().next().unwrap();
                label.push('/');
                label.push_str(next_seg);
                full_path.push('/');
                full_path.push_str(next_seg);
                child = next_child;
            }
            let key = format!("{scope}:{full_path}");
            let is_collapsed = collapsed.contains(&key);
            let file_count = child.total_files();
            out.push(FileTreeRow::Folder {
                key,
                full_path: full_path.clone(),
                label,
                depth,
                file_count,
                collapsed: is_collapsed,
            });
            if !is_collapsed {
                child.emit(scope, &full_path, depth + 1, collapsed, reverse, out);
            }
        }
        let mut file_entries: Vec<&(String, String, usize)> = self.files.iter().collect();
        file_entries.sort_by_key(|a| a.0.to_lowercase());
        if reverse {
            file_entries.reverse();
        }
        for (name, path, orig_index) in file_entries {
            out.push(FileTreeRow::File {
                path: path.clone(),
                name: name.clone(),
                depth,
                orig_index: *orig_index,
            });
        }
    }
}

fn flatten_file_tree(
    paths: &[&str],
    scope: &str,
    collapsed: &std::collections::HashSet<String>,
    reverse: bool,
) -> Vec<FileTreeRow> {
    let mut root = FileTreeNode::default();
    for (orig_index, &path) in paths.iter().enumerate() {
        let trimmed = path.trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let is_dir_entry = path.ends_with('/');
        let mut parts = trimmed.split('/').peekable();
        let mut cur = &mut root;
        while let Some(seg) = parts.next() {
            if parts.peek().is_none() {
                let leaf_name = if is_dir_entry {
                    format!("{seg}/")
                } else {
                    seg.to_owned()
                };
                cur.files.push((leaf_name, path.to_owned(), orig_index));
            } else {
                cur = cur.dirs.entry(seg.to_owned()).or_default();
            }
        }
    }
    let mut out = Vec::new();
    root.emit(scope, "", 0, collapsed, reverse, &mut out);
    out
}
