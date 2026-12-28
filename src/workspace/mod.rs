pub(crate) mod code_text;
pub(crate) mod diff;
pub(crate) use diff::ShownText;
pub(crate) use merge::MergeRows;
mod graph;
mod input;
mod inspector;
mod merge;
pub(crate) mod text_input;
mod toolbar;
#[cfg(test)]
pub(crate) use toolbar::worktree_row_text;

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

/// Actions that remove or undo work.
pub(crate) const DANGER: u32 = 0xe87b7b;
/// Actions that send something to the AI service.
pub(crate) const AI: u32 = 0xc4b5fd;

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
        .min_h(crate::room(24.))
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
        .size(crate::room(16.))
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
        .min_h(crate::room(24.))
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

/// The button that carries out the main action of a panel.
pub(crate) fn primary(button: Stateful<Div>, enabled: bool) -> Stateful<Div> {
    button
        .border_1()
        .border_color(rgb(if enabled { GREEN } else { BORDER }))
        .bg(rgb(if enabled { 0x245238 } else { BACKGROUND }))
        .text_color(rgb(if enabled { 0xe6f8ea } else { MUTED }))
}

/// A button that asks the AI service for something. It looks the same everywhere.
pub(crate) fn ai_button(
    id: &'static str,
    text: &'static str,
    waiting: bool,
    cx: &Context<App>,
    run: fn(&mut App, &mut Context<App>),
) -> Stateful<Div> {
    outlined(button(id, text, cx, move |app, _, cx| run(app, cx)), false)
        .flex_shrink_0()
        .px_1p5()
        .text_size(crate::tpx(11.))
        .text_color(rgb(if waiting { MUTED } else { AI }))
}

/// Places a menu at the pointer, moved as far as needed to keep all of it inside the window.
fn context_popup(id: &'static str, x: f32, y: f32, win_h: f32, card: Div) -> gpui::Anchored {
    gpui::anchored()
        .position(gpui::point(px(x), px(y)))
        .snap_to_window_with_margin(gpui::Edges { top: px(48.), right: px(8.), bottom: px(8.), left: px(8.) })
        .child(consume_popup_card_clicks(
            card.id(id).max_h(px(win_h - 56.)).overflow_x_hidden().overflow_y_scroll(),
        ))
}

/// Names a button that shows only an icon while the pointer is over it.
pub(crate) fn hinted(button: Stateful<Div>, id: &'static str, cx: &Context<App>) -> Stateful<Div> {
    let is_shown = move |app: &App| matches!(app.hovered_tab, Some((HoveredTab::Toolbar(shown), _)) if shown == id);
    button
        .on_hover(cx.listener(move |app, hovered: &bool, window, cx| {
            if *hovered {
                let x = f32::from(window.mouse_position().x) - 100.;
                app.hovered_tab = Some((HoveredTab::Toolbar(id), x.max(8.)));
            } else if is_shown(app) {
                app.hovered_tab = None;
            }
            cx.notify();
        }))
}

impl App {
    pub(super) fn run_updates(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut frames_left = if self.shot.is_some() { 120 } else { 0 };
        window
            .spawn(cx, async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(if frames_left > 0 { 16 } else { 40 }))
                    .await;
                let done = cx.update(|window, cx| {
                    let Some(root) = window.root::<App>().flatten() else {
                        return true;
                    };
                    let path = root.update(cx, |app, cx| {
                        if frames_left > 0 {
                            frames_left -= 1;
                            cx.notify();
                            return None;
                        }
                        if app.shot.is_none() && app.poll_gitlab_timers() {
                            cx.notify();
                        }
                        if (app.task.is_some()
                            || app.fetch.is_some()
                            || !app.toasts.is_empty()
                            || app.has_pending_gitlab_work())
                            && app.poll()
                        {
                            cx.notify();
                        }
                        if app.quit == crate::app::file_editor::Quit::Agreed {
                            app.quit = crate::app::file_editor::Quit::Started;
                            cx.dispatch_action(&crate::menu::Quit);
                        } else if app.task.is_none() {
                            app.quit = Default::default();
                        }
                        if app.save_regularly() {
                            cx.notify();
                        }
                        app.poll_auto_fetch();
                        if app.poll_branch_cleanup() {
                            cx.notify();
                        }
                        if app.poll_repo_summaries() | app.poll_blame() | app.poll_changed_lines() | app.poll_grep() | app.poll_file_history() {
                            cx.notify();
                        }
                        app.put_back_changes_when_finished();
                        if app.poll_ai_merge() {
                            cx.notify();
                        }
                        if app.poll_commit_signature() | app.poll_branch_filters() {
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

    /// A branch by its name, or a commit by its short number and what it does.
    pub(crate) fn commit_words(&self, reference: &str) -> String {
        if !(reference.len() >= 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit())) {
            return ["refs/heads/", "refs/remotes/", "refs/tags/"]
                .iter()
                .find_map(|prefix| reference.strip_prefix(prefix))
                .unwrap_or(reference)
                .into();
        }
        match self.repo.commits.iter().find(|commit| commit.id == reference) {
            Some(commit) => format!("commit {} “{}”", &reference[..7], commit.subject),
            None => format!("commit {}", &reference[..7]),
        }
    }

    /// The tabs and the toolbar.
    fn bars_height(&self) -> f32 {
        self.tab_bar_height() + crate::grow(self.session.preferences.ui_metrics.toolbar_h)
    }

    pub(crate) fn tab_bar_height(&self) -> f32 {
        self.session.preferences.ui_metrics.tab_bar_h * self.zoom_scale().max(1.0)
    }

    fn clone_choice(&self, proj: &gitlab::GitLabProject, idx: usize, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let selected_id = self.dialog.as_ref().and_then(|dialog| dialog.clone_selected_project.as_ref()).map(|p| (p.host, p.id));
        let is_sel = selected_id == Some((proj.host, proj.id));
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
            .debug_selector(move || format!("clone-gl-item-{idx}"))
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
                    proj.path_with_namespace.clone(),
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

    pub(crate) fn resolve(&mut self) {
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
        if self.busy() || self.guard_draft() {
            return;
        }
        self.working_tree();
        match git::ConflictEdit::open(&self.repo.root, path) {
            Ok(edit) => {
                self.merge = Some(edit);
                self.merge_output_scroll.set_offset(Default::default());
            }
            Err(error) => {
                // That message already says what to do, and the tool can't help there.
                self.notice = if error.contains("Checkout Ours/Theirs") { error } else { format!("{error} Try the external merge tool.") };
                self.error = true;
            }
        }
    }

    pub(crate) fn resolve_conflict_side(&mut self, path: &str, use_theirs: bool) {
        if !self.real() || self.busy() {
            return;
        }
        match git::resolve_conflict_side(&self.repo.root, path, use_theirs) {
            Ok(note) => {
                if let Some(note) = note {
                    let message = format!("{path} is resolved, but its folder still has another version. {note}");
                    self.show_toast(ToastVariant::Info, "Submodule folder not updated", message, 10_000);
                }
                if self.merge.as_ref().is_some_and(|edit| edit.path == path) {
                    self.merge = None;
                    if self.editing == Some(Field::Merge) {
                        self.editing = None;
                    }
                }
                self.action("Resolve conflict", &[]);
            }
            Err(error) => {
                self.notice = error;
                self.error = true;
            }
        }
    }

    /// Opens the shown change in the chosen diff tool. The app stays usable while the tool is open.
    pub(crate) fn open_external_diff(&mut self) {
        if !self.real() || self.file.is_empty() {
            return;
        }
        let prefs = &self.session.preferences;
        let chosen = if prefs.external_diff_tool == "<Use Merge Tool>" {
            &prefs.external_merge_tool
        } else {
            &prefs.external_diff_tool
        };
        let mut args: Vec<String> = ["--literal-pathspecs", "difftool", "--no-prompt"].map(String::from).to_vec();
        if let Some(tool) = crate::git_difftool_name(chosen) {
            args.extend(["--tool".into(), tool.into()]);
        }
        let versions = if let Some((older, newer)) = self.compared_commits() {
            Some((older.to_string(), newer.to_string()))
        } else {
            self.active_file_revision().map(str::to_string).map(|revision| {
                let parent = format!("{revision}^");
                let known = git::run(&self.repo.root, &["rev-parse", "--verify", "--end-of-options", &parent]).is_ok();
                // The first commit is compared with an empty tree.
                (if known { parent } else { "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into() }, revision)
            })
        };
        if let Some((older, newer)) = versions {
            args.extend(["--end-of-options".into(), older, newer]);
        } else if self.staged_diff {
            args.push("--cached".into());
        } else if self.repo.files.iter().any(|file| file.path == self.file && file.index == '?') {
            self.notice = "Git isn't tracking this file yet, so there is no earlier version to compare.".into();
            self.error = true;
            return;
        }
        args.extend(["--".into(), self.active_file_path().to_string()]);
        let root = self.repo.root.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = tx.send(git::run(&root, &args));
        });
        self.external_diffs.push(rx);
        self.notice = "Opening the external diff tool…".into();
        self.error = false;
    }

    /// Reports diff tools that could not start. Returns true when one has ended.
    pub(crate) fn poll_external_diffs(&mut self) -> bool {
        let before = self.external_diffs.len();
        let mut failure = None;
        self.external_diffs.retain(|rx| match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => true,
            Ok(Err(error)) => {
                failure = Some(error);
                false
            }
            _ => false,
        });
        if let Some(error) = failure {
            self.notice = format!("External diff failed: {error}");
            self.error = true;
        }
        self.external_diffs.len() != before
    }

    pub(crate) fn external_merge(&mut self, path: &str) {
        if let Err(error) = git::guard_external_merge(&self.repo.root, path) {
            self.notice = error;
            self.error = true;
            return;
        }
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

    /// Closes the conflict editor, asking first if that loses work.
    pub(crate) fn close_merge_editor(&mut self) -> bool {
        if self.merge.is_none() || self.guard_merge_draft() {
            return false;
        }
        self.merge = None;
        if self.editing == Some(Field::Merge) {
            self.editing = None;
        }
        true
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
                if self.editing == Some(Field::Merge) {
                    self.editing = None;
                }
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
            || self.ai_ask_open
            || self.branch_cleanup.is_some()
            || self.actions_open
            || self.dialog.is_some()
    }

    /// True when any focused modal, popover, or context menu is open (intentionally excluding
    /// the non-modal UI tuner so users can navigate the window while tuning metrics).
    pub(crate) fn has_focused_popup(&self) -> bool {
        self.has_modal_open()
            || self.ai_compose.is_some()
            || self.ai_merge_open()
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
            Some(Field::AiQuestion) => self.ai_ask_open,
            Some(Field::AiMergeGuidance) => self.ai_merge_open(),
            Some(Field::RebaseReword(_)) => self.interactive_rebase.is_some(),
            Some(Field::Value | Field::Extra | Field::CloneRepoSearch | Field::WorktreeSearch) => self.dialog.is_some(),
            Some(Field::BranchSearch) => self.branch_menu_open && !self.settings,
            _ => false,
        }
    }

    pub(crate) fn drag_text(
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
                // The text can have been scrolled since the drag began.
                let current = self.active_text_layout.borrow();
                let layout = current.as_ref().filter(|(shown, _)| *shown == field && !masked).map_or(&layout, |(_, l)| l);
                let idx = Self::text_index_from_position(layout, text, masked, event.position);
                drop(current);
                if self.cursor != idx {
                    self.cursor = idx;
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn popup_backdrop(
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
                app.drag_text(event, cx);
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
        if self.ai_ask_open {
            return Some(self.ai_question_modal(cx));
        }
        if let Some(cleanup) = &self.branch_cleanup {
            return Some(self.branch_cleanup_modal(cleanup, cx));
        }
        if self.actions_open {
            return Some(self.actions_modal(cx));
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
                | "Add submodule"
                | "Git Credentials"
        );
        let branch_actions = kind == "Branch actions";
        let remote_branch_actions = kind == "Remote branch actions";
        let tag_actions = kind == "Tag actions";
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
        let valid = !matches!(&dialog.preview, Some(Err(_))) && (!input || !dialog.value.trim().is_empty() || kind == "Save stash")
            && (!extra_required || !dialog.extra.trim().is_empty())
            && dialog.worktree.as_ref().is_none_or(|form| form.problem.is_none())
            && (!dialog.needs_force || dialog.force);
        let form = form.child(label(dialog.kind.clone(), TEXT).text_size(crate::tpx(18.)));
        if branch_actions
            || remote_branch_actions
            || tag_actions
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
                        "Merge branch" if remote_branch_actions => app.confirm_remote_merge(&value),
                        "Rebase onto branch" if remote_branch_actions => {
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
        let is_destructive = dialog.preview.is_some() || matches!(
            kind,
            "Reset Hard"
                | "Discard unsaved edits"
                | "Quit while Git is working"
                | "Discard all changes"
                | "Discard file changes"
                | "Abort conflicted changes"
                | "Delete branch"
                | "Force delete branch"
                | "Delete remote branch"
                | "Delete tag"
                | "Delete tag from remote"
                | "Remove worktree"
                | "Clear all stashes"
                | "Drop stash"
                | "Drop commit"
                | "Skip commit"
                | "Abort operation"
                | "Force push (with lease)"
        );
        let confirm_label = match kind {
            "Clone repository" => "Clone Repository",
            "Git Credentials" => "Sign In & Retry",
            "Create branch" | "Create branch at commit" | "Create branch from stash" => "Create Branch",
            "Rename branch" => "Rename Branch",
            "Create tag" | "Create tag at commit" => "Create Tag",
            "Save stash" => "Save Stash",
            "Edit stash message" => "Save Message",
            "Merge branch" => "Merge Branch",
            "Add remote" => "Add Remote",
            "Edit remote URL" => "Save URL",
            "Add worktree" => "Create Worktree",
            "Open worktree" => "Open Worktree",
            "Uncommitted changes in the way" => "Stash, Continue & Restore",
            "Remove worktree" => "Remove Worktree",
            "Clean up missing worktrees" => "Clean Up",
            "Add submodule" => "Add Submodule",
            "Add to .gitignore" => "Add Pattern",
            "Discard unsaved edits" => "Discard Draft",
            "Quit while Git is working" => "Quit Anyway",
            "Discard all changes" => "Discard All",
            "Discard file changes" | "Abort conflicted changes" => "Discard Changes",
            "Rebase onto branch" | "Pull (rebase)" if dialog.preview.is_some() => "Rebase Anyway",
            "Drop commit" => "Drop Commit",
            "Reset Hard" => "Reset Hard",
            "Reset Mixed" => "Reset Mixed",
            "Reset Soft" => "Reset Soft",
            "Delete branch" | "Delete remote branch" => "Delete Branch",
            "Force delete branch" => "Force Delete",
            "Delete tag" | "Delete tag from remote" => "Delete Tag",
            "Clear all stashes" => "Clear All Stashes",
            "Apply stash" => "Apply Stash",
            "Pop stash" => "Pop Stash",
            "Drop stash" => "Drop Stash",
            "Force push (with lease)" => "Force Push",
            "Push all tags" => "Push All Tags",
            "Cherry-pick commit" => "Cherry-Pick",
            "Revert commit" => "Revert Commit",
            "Skip commit" => "Skip Commit",
            "Checkout commit" => "Checkout Commit",
            "Restore file version" => "Restore File",
            "Update submodule" => "Update Submodule",
            "Rebase onto branch" | "Pull (rebase)" => "Rebase",
            "Review force push" => "Force Push",
            "Abort operation" => "Abort",
            "Commit without Git hooks" => "Commit Without Hooks",
            "Initialize existing folder" => "Initialize",
            _ => "Continue",
        };
        let here = match self.repo.branch.as_str() {
            "" => "the current commit",
            _ if self.is_detached_head() => "the current commit",
            branch => branch,
        };
        let modal_w = if dialog.preview.is_some() || dialog.worktree.is_some() { px(580.) } else if commit_failed {
            px(700.)
        } else if kind == "Clone repository" {
            px(600.)
        } else if matches!(
            kind,
            "Git Credentials"
                | "Add remote"
                | "Edit remote URL"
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
            .w(px(crate::grow(f32::from(modal_w))))
            .max_w(gpui::relative(0.96))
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
            "Create tag" | "Create tag at commit" => "Annotation message (optional)",
            _ => "Remote URL",
        };
        let auth_url_hint = self
            .pending_auth_retry
            .as_ref()
            .map(|c| c.url_hint.clone())
            .filter(|u| !u.is_empty());
        let clone_host = GitHost::from_name(dialog.clone_source_tab).filter(|_| kind == "Clone repository");
        // The buttons stay in view when the window is too low for the whole dialog.
        let body = column()
            .id("dialog-body")
            .overflow_y_scroll()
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
                            clone_host.is_none(),
                        ))
                        .children(GitHost::ALL.into_iter().map(|host| {
                            outlined(
                                simple(SharedString::from(format!("clone-tab:{}", host.name())), "", cx, move |app| {
                                    if let Some(d) = app.dialog.as_mut() {
                                        d.clone_source_tab = host.name();
                                    }
                                    let search = app.dialog.as_ref().map(|dialog| dialog.clone_repo_search.clone());
                                    app.browse_host_if_needed(host, &search.unwrap_or_default());
                                    app.editing = Some(Field::CloneRepoSearch);
                                })
                                .gap_1p5()
                                .text_size(crate::tpx(12.))
                                .child(icons::icon("icons/cloud.svg", 12., TEAL))
                                .child(label(host.name(), TEXT)),
                                clone_host == Some(host),
                            )
                        })),
                )
            })
            .when_some(clone_host, |col, host| {
                let account = self.account(host);
                let name = host.name();
                let gl_connected = account.has_saved_token;
                let gl_query = dialog.clone_repo_search.trim().to_lowercase();
                let filtered: Vec<usize> = account
                    .browse_projects
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        gl_query.is_empty()
                            || p.path_with_namespace.to_lowercase().contains(&gl_query)
                            || p.name.to_lowercase().contains(&gl_query)
                            || p.description
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&gl_query)
                    })
                    .map(|(at, _)| at)
                    .collect();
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
                                            if account.browse_loading {
                                                "Loading…"
                                            } else {
                                                "Refresh"
                                            },
                                            cx,
                                            move |app| app.search_projects_to_clone(host),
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
                                            format!("Connect your {name} account in Preferences → Integrations to browse and clone your repositories."),
                                            MUTED,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                    .child(
                                        row().child(outlined(
                                            simple(
                                                "clone-gitlab-open-settings",
                                                format!("Open {name} Settings…"),
                                                cx,
                                                move |app| {
                                                    app.dialog = None;
                                                    app.open_integration(host);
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
                                    .h(crate::room(30.))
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
                                            if host == GitHost::GitHub { "Filter GitHub repositories…" } else { "Filter GitLab repositories…" },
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
                            .when_some(host.browse_note(&account.browse_projects), |c, note| {
                                c.child(label(note, MUTED).text_size(crate::tpx(11.)))
                            })
                            .when_some(account.browse_error.as_ref(), |c, err| {
                                c.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(11.5)))
                            })
                            .child(
                                column()
                                    .h(px(176.))
                                    .p_1()
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .when(
                                        !account.browse_loading
                                            && filtered.is_empty()
                                            && account.browse_error.is_none(),
                                        |list| {
                                            list.child(
                                                label(
                                                    format!("No {name} repositories match your filter."),
                                                    MUTED,
                                                )
                                                .p_2()
                                                .text_size(crate::tpx(11.5)),
                                            )
                                        },
                                    )
                                    .when(
                                        account.browse_loading && filtered.is_empty(),
                                        |list| {
                                            list.child(
                                                label(format!("Loading {name} repositories…"), MUTED)
                                                    .p_2()
                                                    .text_size(crate::tpx(11.5)),
                                            )
                                        },
                                    )
                                    .child(crate::panels::long_list(&self.clone_list, filtered.len(), cx, move |app, index, cx| {
                                        let project = filtered.get(index).and_then(|at| app.account(host).browse_projects.get(*at));
                                        column()
                                            .w_full()
                                            .pb_1()
                                            .when_some(project, |col, project| col.child(app.clone_choice(project, index, cx)))
                                            .into_any_element()
                                    })),
                            )
                            .when_some(dialog.clone_selected_project.as_ref().filter(|p| p.host == host), |c, proj| {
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
            .when_some(dialog.worktree.as_ref(), |col, form| col.child(self.worktree_form(dialog, form, cx)))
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
            .when(input && clone_host.is_none(), |col| {
                col.child(
                    column()
                        .gap_1p5()
                        .child(label(value_field_label, MUTED).text_size(crate::tpx(12.)))
                        .child(self.dialog_input(
                            Field::Value,
                            match kind {
                                "Clone repository" => "https://… or git@host:user/repo.git",
                                "Git Credentials" => "Enter username",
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
                            .when(*branch == dialog.value, |item| item.bg(rgb(SELECTED)))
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
                                        .h(crate::room(34.))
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
                                        .h(crate::room(34.))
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
            .when(!input && dialog.worktree.is_none(), |col| {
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
                            "Review force push" => "Replace the remote branch history? This preview uses the last fetched state.".into(),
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
                                "Hard reset current branch to {}? Tracked edits will be lost. Unrelated untracked files stay in place.",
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
                            "Remove worktree" => "Remove this worktree?".into(),
                            "Uncommitted changes in the way" => format!(
                                "“{}” didn’t run, because it would affect files you have changed.\n\nGitScylla can stash your changes, run it again, and then restore them. If it stops at conflicts, your changes come back when you finish or abort it.",
                                dialog.value
                            ),
                            "Clean up missing worktrees" => "Clear Git's records of worktrees whose folders are gone?".into(),
                            "Open worktree" => {
                                let branch = self.repo.worktrees.iter().find(|tree| tree.path == dialog.value).and_then(|tree| tree.branch.as_deref());
                                format!(
                                    "{} is checked out in another worktree, and Git allows a branch in only one at a time.\n\n{}",
                                    branch.unwrap_or("This branch"),
                                    dialog.value
                                )
                            }
                            "Clear all stashes" => "Permanently delete all stashes?".into(),
                            "Restore file version" => format!(
                                "Replace the staged and working copies of {} with the version from commit {}{}?",
                                dialog.value,
                                dialog.extra.chars().take(7).collect::<String>(),
                                dialog.restore_from.as_ref().map(|old| format!(", when it was named {old}")).unwrap_or_default()
                            ),
                            "Pull (rebase)" => format!("Fetch the upstream branch and move your own commits in {here} on top of it?"),
                            "Rebase onto branch" => {
                                let onto = self.commit_words(&dialog.value);
                                format!("Move the commits of {here} that aren’t in {onto} on top of it? They become new commits.")
                            }
                            "Cherry-pick commit" => format!("Copy {} onto {here}?", self.commit_words(&dialog.value)),
                            "Revert commit" => format!(
                                "Add a commit to {here} that undoes {}?", self.commit_words(&dialog.value)
                            ),
                            "Update submodule" => format!(
                                "Check out the commit that this repository records for {}?", dialog.value
                            ),
                            _ => dialog.value.clone(),
                        })),
                )
            });
        let body = body.when_some(dialog.preview.as_ref(), |body, result| {
            let (title, message) = match result {
                Ok(s) => ("What will change", s.clone()),
                Err(e) => ("Preview unavailable · action blocked", e.clone()),
            };
            body.child(column().mx_5().mb_3().p_3().gap_1().bg(rgb(0x191d24)).rounded_md()
                .child(label(title, if result.is_ok() { TEAL } else { 0xff8888 }).text_size(crate::tpx(12.)))
                .child(column().id("impact-scroll").max_h(px(200.)).overflow_y_scroll()
                    .child(div().text_size(crate::tpx(12.)).text_color(rgb(TEXT)).whitespace_normal().child(message))))
        });
        let body = body.when(dialog.needs_force, |body| {
            body.child(
                checkbox("worktree-force", dialog.force, "Delete it with everything listed above", cx, |app| {
                    if let Some(dialog) = &mut app.dialog {
                        dialog.force = !dialog.force;
                    }
                })
                .mx_5()
                .mb_3()
                .debug_selector(|| "worktree-force".into()), // Only used by tests.
            )
        });
        let copy_text = if let Some(Ok(preview)) = &dialog.preview {
            Some(preview.clone())
        } else if commit_failed {
            Some(output_rows.iter().map(|row| {
                row.spans.iter().map(|span| span.text.as_str()).collect::<String>()
            }).collect::<Vec<_>>().join("\n"))
        } else {
            (!input && dialog.worktree.is_none() && !dialog.value.trim().is_empty()).then(|| dialog.value.clone())
        };
        let footer = row()
            .debug_selector(|| "dialog-buttons".into()) // Only used by tests.
            .flex_none()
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
                    .h(crate::room(30.))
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
                .h(crate::room(30.)),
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
                    .h(crate::room(30.))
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
        self.drop_stale_composition();
        self.sync_worktree_form();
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
            let cache = GraphCache::new(&self.repo.commits, pinned_sha);
            self.graph_cache = Some((
                graph_key_id.to_string(),
                graph_key_len,
                std::rc::Rc::new(cache),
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
            let shown = rows
                .iter()
                .flat_map(|(a, b)| [a.as_ref().map(|c| c.1.as_ref()), b.as_ref().map(|c| c.1.as_ref())])
                .flatten();
            let max_line_chars = syntax::widest_line(shown, self.session.preferences.tab_size);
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
                ruler_spans: std::rc::Rc::new(ruler_spans),
                minimap_lines: std::rc::Rc::new(minimap_lines),
            }));
        }
        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        let width = self
            .session
            .preferences
            .inspector_width
            .clamp(260., (win_w * 0.55).max(320.));
        let mut on_graph = false;
        let body = if self.settings {
            self.preferences_view(cx)
        } else if self.merge.is_some() {
            self.merge_conflict_view(window, cx)
        } else if let Some(doc) = self.active_doc_tab() {
            self.doc_tab_view(doc, win_w, cx)
        } else if self.tab == "Launchpad" {
            self.launchpad_view(cx)
        } else if self.tab == "Repository Management" || !self.real() {
            self.repo_management(cx)
        } else {
            on_graph = self.file.is_empty();
            let main = if on_graph {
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
        } else if self.ai_merge_open() {
            Some("ai-merge-backdrop")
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
            // What closed the popup may have moved the cursor to a field on the page.
            if !matches!(self.editing, Some(Field::Summary)) {
                self.editing = None;
            }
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
            .child(self.text_input_target(cx))
            .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, window, cx| {
                if app.handle_tuner_mouse_move(event, window, cx) {
                    return;
                }
                if let Some((start_x, initial_h, max_h, travel)) = app.dragging_diff_hscroll {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        app.dragging_diff_hscroll = None;
                        return;
                    }
                    let delta_x = f32::from(event.position.x) - start_x;
                    app.diff_hscroll = (initial_h + delta_x * max_h / travel).clamp(0.0, max_h);
                    cx.notify();
                    return;
                }
                if let Some((top_y, bottom_y, grab_offset, start_y)) = app.dragging_diff_ruler {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        app.dragging_diff_ruler = None;
                        return;
                    }
                    app.scroll_diff_to_ruler_y(
                        f32::from(event.position.y),
                        top_y,
                        bottom_y,
                        grab_offset,
                        start_y,
                    );
                    cx.notify();
                    return;
                }
                if app.dragging_text.is_some() {
                    app.drag_text(event, cx);
                    return;
                }
                // The button can be released outside the window, where nothing reports it.
                if event.pressed_button != Some(gpui::MouseButton::Left) {
                    app.hover_graph_col = None;
                    let dropped = app.dragging_graph_col.take().is_some();
                    let resized = app.resizing.take().is_some();
                    if resized {
                        app.save();
                    }
                    if dropped || resized {
                        cx.notify();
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
                        let rows = app.terminal_rows();
                        for pty in &app.terminals {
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
                    ResizeTarget::AiResult(left) => {
                        let moved = f32::from(event.position.x) - start;
                        // The column is centred, so both edges move and the width changes twice as much.
                        let delta = if left { -moved } else { moved } * 2.;
                        let win_w = f32::from(window.viewport_size().width);
                        app.session.preferences.ai_result_width =
                            crate::panels::ai_result_width(initial + delta, win_w);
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
            .when(self.ai_log_open() && !on_graph, |root| root.child(self.terminal_panel(false, cx)))
            .when(self.activity_open, |root| {
                root.child(self.activity_log_panel(cx))
            })
            .child(
                row()
                    .h(crate::room(self.session.preferences.ui_metrics.status_bar_h))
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
                        hinted(simple("status-git-console", "", cx, |app| {
                            if app.terminal_open && app.bottom_tab == BottomTab::GitConsole {
                                app.terminal_open = false;
                            } else {
                                app.open_git_console();
                            }
                        })
                        .child(icons::icon(
                            "icons/terminal.svg",
                            13.,
                            if self.terminal_open && self.bottom_tab == BottomTab::GitConsole {
                                TEAL
                            } else {
                                MUTED
                            },
                        )), "status-git-console", cx))
                    .when(self.session.preferences.ai.enabled, |bar| {
                        bar.child(
                            hinted(simple("status-ai-log", "", cx, |app| {
                                if app.ai_log_open() {
                                    app.terminal_open = false;
                                } else {
                                    app.open_ai_log();
                                }
                            })
                            .child(icons::icon(
                                "icons/sparkle.svg",
                                13.,
                                if self.ai_log_open() { AI } else { MUTED },
                            )), "status-ai-log", cx))
                    })
                    .child(
                        hinted(simple("status-activity", "", cx, |app| {
                            app.activity_open = !app.activity_open;
                        })
                        .child(icons::icon(
                            "icons/list.svg",
                            13.,
                            if self.activity_open { TEAL } else { MUTED },
                        )), "status-activity", cx))
                    .child(
                        hinted(simple("status-ui-tuner", "Aa", cx, |app| {
                            app.ui_tuner_open = !app.ui_tuner_open;
                        })
                        .px_1p5()
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(if self.ui_tuner_open { TEAL } else { MUTED })), "status-ui-tuner", cx))
                    .child(
                        hinted(simple("status-shortcuts", "", cx, |app| {
                            app.shortcuts_open = !app.shortcuts_open;
                        })
                        .child(icons::icon(
                            "icons/keyboard.svg",
                            14.,
                            if self.shortcuts_open { TEAL } else { MUTED },
                        )), "status-shortcuts", cx))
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
                                hinted(simple("status-zoom", "", cx, |app| {
                                    app.set_zoom(100);
                                })
                                .px_1()
                                .child(
                                    label(
                                        format!("{}%", self.session.preferences.zoom_percent),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                ), "status-zoom", cx))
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
                            let host = self.repo_host().unwrap_or_default();
                            let name = host.name();
                            let (gl_text, gl_color) = match &self.gitlab_repo_state {
                                gitlab::GitLabRepoState::Connected { project, .. } => (
                                    format!("{name} · {} (RO)", project.path_with_namespace),
                                    GREEN,
                                ),
                                gitlab::GitLabRepoState::Detecting(remote) => {
                                    (format!("{name} · {}…", remote.project_path), TEAL)
                                }
                                gitlab::GitLabRepoState::Error { .. } => {
                                    (format!("{name} · Connection issue"), 0xe0b25c)
                                }
                                _ => (String::new(), MUTED),
                            };
                            bar.child(
                                simple("status-gitlab", gl_text, cx, move |app| {
                                    app.settings = true;
                                    app.prefs_section = "Integrations";
                                    app.integration_host = host;
                                    app.load_account_status(host);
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
                            div().absolute().left(px(12.)).top(px(self.bars_height() + 6.)),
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
                            div().absolute().left(px(136.)).top(px(self.bars_height() + 6.)).debug_selector(|| "branch-popover".into()),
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
            .children(self.ai_merge_modal(focused_floating_id == Some("ai-merge-backdrop"), window, cx))
            .when_some(self.commit_menu.clone(), |root, menu| {
                root.child(
                    self.popup_backdrop(
                        "commit-menu-backdrop",
                        focused_floating_id == Some("commit-menu-backdrop"),
                        |app| {
                            app.commit_menu = None;
                        },
                        cx,
                    )
                    .child(context_popup("commit-ctx-popup", menu.x, menu.y, win_h, self.commit_context_menu(&menu, cx))),
                )
            })
            .when_some(self.file_menu.clone(), |root, menu| {
                root.child(
                    self.popup_backdrop(
                        "file-ctx-backdrop",
                        focused_floating_id == Some("file-ctx-backdrop"),
                        |app| {
                            app.file_menu = None;
                        },
                        cx,
                    )
                    .child(context_popup("file-ctx-popup", menu.x, menu.y, win_h, self.file_context_menu(&menu, cx))),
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
                                // The graph shows the first one itself, or HEAD when no branch is checked out.
                                if pills.iter().any(|p| p.kind == RefPillKind::Head) || !is_current_commit(&c.refs) {
                                    pills.drain(..pills.len().min(1));
                                }
                                (idx, pills, hx, hy)
                            })
                        })
                        .filter(|(_, pills, _, _)| !pills.is_empty())
                } else {
                    None
                },
                |root, (commit_idx, extra_pills, hx, hy)| {
                    let win_h = f32::from(window.viewport_size().height);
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
                                        .find(|m| m.source_branch == bare && !m.from_fork)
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
                                        let number = mr.number();
                                        p.child(
                                            div()
                                                .id(("ref-pop-mr", commit_idx * 32 + pi))
                                                .px_1()
                                                .rounded_sm()
                                                .bg(rgb(0x284b3a))
                                                .text_size(crate::tpx(9.5))
                                                .text_color(rgb(0xd8f5dc))
                                                .child(number)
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
                    .child(context_popup("ref-ctx-popup", menu.x, menu.y, win_h, self.ref_context_menu(&menu, cx))),
                )
            })
            .when_some(
                if self.tab_menu.is_none()
                    && self.dialog.is_none()
                    && !self.repo_menu_open
                    && !self.branch_menu_open
                    && !self.pull_menu_open
                    && !self.palette_open
                    && !self.actions_open
                {
                    // Opening the preferences removes the toolbar under the pointer.
                    self.hovered_tab.clone().filter(|(target, _)| {
                        !self.settings || !matches!(target, HoveredTab::Toolbar(id) if !id.starts_with("status-"))
                    })
                } else {
                    None
                },
                |root, (target, left_x)| {
                    if let HoveredTab::Toolbar(
                        "status-git-console" | "status-ai-log" | "status-activity" | "status-ui-tuner" | "status-shortcuts" | "status-zoom",
                    ) = target {
                        let left = left_x.clamp(8., (win_w - 308.).max(8.));
                        return root.child(
                            div().absolute().left(px(left)).bottom(crate::room(self.session.preferences.ui_metrics.status_bar_h) + px(8.)).child(self.tab_hover_tooltip(&target)),
                        );
                    }
                    let top = match target {
                        HoveredTab::Toolbar("discard-all") => self.bars_height() + crate::grow(40.),
                        HoveredTab::Toolbar(
                            "previous-hunk" | "next-hunk" | "whitespace" | "word-wrap",
                        ) => self.bars_height() + crate::grow(84.),
                        HoveredTab::Toolbar(_) => self.bars_height() + 2.,
                        _ => self.tab_bar_height() + 2.,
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
                                                let seed = avatar_seed(&commit.author, &commit.author_email);
                                                div()
                                                    .size(px(18.))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .overflow_hidden()
                                                    .bg(rgb(0xf0f2f5))
                                                    .child(identicon_avatar(seed, 18., true))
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
                                            .h(crate::room(26.))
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
                                                        app.review_patch(discard_label, None, targets_discard.clone());
                                                        cx.notify();
                                                    },
                                                )
                                                .h(crate::room(26.))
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
                let mut toasts = self.toasts.clone();
                // Anything running stays in the corner, so its Cancel button never moves.
                toasts.sort_by_key(|toast| self.is_progress_toast(toast.id));
                root.child(
                    column()
                        .id("notice-toast-container")
                        .absolute()
                        .left(px(16.))
                        .bottom(crate::room(self.session.preferences.ui_metrics.status_bar_h) + px(10.))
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
                                crate::ToastVariant::Warning => (
                                    0xb7791f,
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
                            let action: Option<(_, fn(&mut App))> = if Some(tid) == self.ai_generation_toast {
                                Some(("Cancel", App::cancel_ai))
                            } else if self.ai_suggestion.as_ref().is_some_and(|suggestion| suggestion.toast_id == tid) {
                                Some(("Use This Message", App::use_ai_suggestion))
                            } else {
                                None
                            };
                            let cancellable = self.cancel_of_toast(tid).is_some_and(|cancel| !cancel.requested());
                            let remaining_frac = if is_loading || toast.duration_ms == 0 {
                                None
                            } else {
                                let elapsed_ms = toast.created_at.elapsed().as_secs_f32() * 1000.0;
                                let total_ms = (toast.duration_ms as f32).max(1.0);
                                Some((1.0 - (elapsed_ms / total_ms)).clamp(0.0, 1.0))
                            };
                            div()
                                .id(("notice-toast", tid as usize))
                                .occlude() // A click must not reach the sidebar below.
                                .relative()
                                .flex()
                                .w(crate::room(352.))
                                .min_h(px(72.))
                                .pl(crate::room(38.))
                                .rounded(px(4.))
                                .overflow_hidden()
                                .bg(rgb(0x22262e))
                                .border_1()
                                .border_color(rgb(0x3a4252))
                                .shadow_lg()
                                .when(!is_error && !self.is_progress_toast(tid) && action.is_none(), |card| {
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
                                        .w(crate::room(38.))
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
                                            .left(crate::room(38.))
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
                                        })
                                        .when(cancellable, |col| {
                                            col.child(
                                                row().child(
                                                    outlined(
                                                        simple(("toast-cancel", tid as usize), "Cancel", cx, move |app| {
                                                            app.cancel_network_action(tid);
                                                        }),
                                                        false,
                                                    )
                                                    .text_size(crate::tpx(11.5)),
                                                ),
                                            )
                                        })
                                        .when_some(action, |col, (name, run)| {
                                            col.child(
                                                row().child(
                                                    outlined(simple(("toast-action", tid as usize), name, cx, run), false)
                                                        .text_size(crate::tpx(11.5)),
                                                ),
                                            )
                                        }),
                                )
                                .children(self.cancel_of_toast(tid).is_none().then(||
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
                                            .h(crate::room(20.))
                                            .px_0()
                                            .text_size(crate::tpx(11.))
                                            .text_color(rgb(MUTED)),
                                        ),
                                ))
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
                            app.drag_text(event, cx);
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
                // A dialog keeps its buttons in view itself. The others scroll in a low window.
                let card = modal.id("modal-card").debug_selector(|| "modal-card".into());
                let card = if self.dialog.is_none() { card.overflow_y_scroll() } else { card };
                backdrop = backdrop.flex().items_center().justify_center().child(card);
                root.child(gpui::deferred(backdrop))
            })
    }
}

pub(crate) fn consume_popup_card_clicks<E: InteractiveElement>(el: E) -> E {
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

/// The same person has the same picture everywhere, also when their name is written differently.
fn avatar_seed<'a>(name: &'a str, email: &'a str) -> &'a str {
    if email.is_empty() { name } else { email }
}

/// A file's name after its folder. When there is no space for both, the folder is cut off first.
pub(super) fn path_text(folder: String, name: String, color: u32) -> Div {
    let mut folder = label(folder, MUTED).min_w_0().truncate();
    folder.style().flex_shrink = Some(1000.);
    row().min_w_0().overflow_hidden().child(folder).child(label(name, color).min_w_0().truncate())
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
    /// Where the line from the uncommitted work to the current commit is drawn, if that commit is listed.
    work_lane: Option<usize>,
}

impl GraphCache {
    fn new(commits: &[git::Commit], pinned_sha: Option<&str>) -> Self {
        let head = commits.iter().find(|commit| is_current_commit(&commit.refs)).map(|commit| commit.id.as_str());
        let (rows, max_lanes, work_lane) = compute_graph_lanes(commits, pinned_sha, head);
        Self { rows, max_lanes, work_lane }
    }
}

/// Also when no branch is checked out.
fn is_current_commit(refs: &str) -> bool {
    refs.split(',').map(str::trim).any(|name| name == "HEAD" || name.starts_with("HEAD -> "))
}

struct GraphRow {
    lane: usize,
    before: Vec<bool>,
    after: Vec<bool>,
    incoming: Vec<usize>,
    edges: Vec<usize>,
    branch_name: Option<String>,
}

fn compute_graph_lanes<'a>(
    commits: &'a [git::Commit],
    pinned_sha: Option<&str>,
    head: Option<&'a str>,
) -> (Vec<GraphRow>, usize, Option<usize>) {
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
    // The current commit follows the uncommitted work, so its line starts above every other commit.
    // The leftmost lane is for a pinned branch, unless that is what is checked out.
    let work_lane = head.map(|head| usize::from(!pinned_chain.is_empty() && pinned_sha != Some(head)));
    if let Some(lane) = work_lane {
        lanes.resize(lane, None);
        lanes.push(head);
    }
    let mut max_lanes = lanes.len().max(1);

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
    (rows, max_lanes, work_lane)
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
    pub(super) start: u16,
    pub(super) len: u16,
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
    // Wrapped lines show all of a long row.
    const MAX_COLS: usize = u16::MAX as usize;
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
            let at = col as u16;
            if let Some(last) = out.last_mut() {
                let last_end = last.start.saturating_add(last.len);
                // Only merge strictly contiguous non-whitespace characters of the same color
                // so spaces and token boundaries stay clearly visible in the minimap.
                if last.color == color && at == last_end {
                    last.len = last.len.saturating_add(1);
                    col += 1;
                    continue;
                }
            }
            out.push(MinimapSpan {
                start: at,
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

/// Where a line of monospaced text continues on the next one, as gpui wraps it.
fn wrap_columns(text: &str, columns: usize) -> Vec<u16> {
    let columns = columns.max(1);
    let (mut breaks, mut candidate, mut start) = (Vec::new(), None, 0);
    let (mut before, mut indented) = ('\0', true);
    for (at, ch) in text.chars().enumerate() {
        let word = gpui::LineWrapper::is_word_char(ch);
        if !indented && ch != ' ' && (!word || before == ' ') {
            candidate = Some(at);
        }
        indented &= ch == ' ';
        if at + 1 - start > columns && at > start {
            start = candidate.take().unwrap_or(at);
            breaks.push(start.min(usize::from(u16::MAX)) as u16);
        }
        before = ch;
    }
    breaks
}

/// How many lines each row of a diff takes with word wrap. The map and the ruler count these,
/// so they show the same part of the diff that is on screen.
pub(crate) struct WrappedRows {
    /// What this was made for: the diff and the columns that fit.
    made_for: (std::rc::Weak<ComparisonData>, usize),
    /// The first line of every row, and then the number of all lines.
    starts: Vec<u32>,
    /// Where the text in the map continues on the next line, for rows with several.
    breaks: HashMap<usize, Vec<u16>>,
}

impl WrappedRows {
    pub(super) fn new(data: &std::rc::Rc<ComparisonData>, columns: usize, tab_size: usize) -> Self {
        let (mut starts, mut breaks) = (vec![0], HashMap::new());
        let mut total = 0;
        for (row, (old, new)) in data.rows.iter().enumerate() {
            let wrapped = |cell: &ComparisonCell| {
                let text = cell.as_ref().map_or("", |cell| cell.1.as_ref());
                // Most rows are short.
                if text.len() <= columns && !text.contains('\t') { Vec::new() } else { wrap_columns(&syntax::expand_tabs(text, tab_size), columns) }
            };
            let (old_breaks, new_breaks) = (wrapped(old), wrapped(new));
            let lines = old_breaks.len().max(new_breaks.len()) + 1;
            total += lines as u32;
            starts.push(total);
            if lines > 1 {
                // The map shows the new text, or the old one if there is no new one.
                let shows_old = new.as_ref().is_none_or(|new| new.1.trim().is_empty());
                breaks.insert(row, if shows_old { old_breaks } else { new_breaks });
            }
        }
        Self { made_for: (std::rc::Rc::downgrade(data), columns), starts, breaks }
    }

    pub(super) fn fits(&self, data: &std::rc::Rc<ComparisonData>, columns: usize) -> bool {
        std::ptr::eq(self.made_for.0.as_ptr(), std::rc::Rc::as_ptr(data)) && self.made_for.1 == columns
    }

    pub(super) fn total(&self) -> usize {
        self.starts.last().map_or(0, |total| *total as usize)
    }

    /// The line at a place in the list, both with fractions.
    pub(super) fn line_at(&self, row: f32) -> f32 {
        let index = (row.max(0.) as usize).min(self.starts.len() - 1);
        let start = self.starts[index] as f32;
        let end = self.starts.get(index + 1).map_or(start, |end| *end as f32);
        start + (end - start) * (row - index as f32).clamp(0., 1.)
    }

    /// The other way round.
    pub(super) fn row_at(&self, line: f32) -> f32 {
        let line = line.clamp(0., self.total() as f32);
        let index = self.starts.partition_point(|start| *start as f32 <= line).saturating_sub(1);
        let start = self.starts[index] as f32;
        index as f32 + self.starts.get(index + 1).map_or(0., |end| (line - start) / (*end as f32 - start))
    }

    /// The row of a line, and the columns of its text that are on that line.
    fn part(&self, line: usize) -> (usize, std::ops::Range<usize>) {
        let row = self.starts.partition_point(|start| *start as usize <= line).saturating_sub(1);
        let nth = line - self.starts[row] as usize;
        let breaks = self.breaks.get(&row).map_or(&[][..], Vec::as_slice);
        if nth > breaks.len() {
            return (row, 0..0);
        }
        let start = if nth == 0 { 0 } else { usize::from(breaks[nth - 1]) };
        (row, start..breaks.get(nth).map_or(usize::MAX, |end| usize::from(*end)))
    }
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
        let lens_h = (visible_rows.min(total_f.max(1.0)) * MINIMAP_ROW_PITCH).max(4.0).min(viewport_h);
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

    /// Where the lens belongs while the mouse is at `rel_y`, for a drag that began at `start`.
    /// In a long file the lens can land away from a click. The rest of the ruler then
    /// covers the rest of the file, so both ends stay within reach.
    pub(super) fn dragged_lens_top(&self, rel_y: f32, grab: f32, start: f32, ruler_h: f32) -> f32 {
        if (-4.0..=self.lens_h + 4.0).contains(&grab) {
            return rel_y - grab;
        }
        let from = start - grab;
        if rel_y < start {
            from * rel_y / start.max(1.0)
        } else {
            from + (rel_y - start) * (self.lens_travel - from) / (ruler_h - start).max(1.0)
        }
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
    bounds: gpui::Bounds<gpui::Pixels>,
    lines: &[MinimapLine],
    wrapped: Option<&WrappedRows>,
    layout: &MinimapLayout,
) {
    let [x0, top, w, h] = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from);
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
        .min(wrapped.map_or(lines.len(), |rows| rows.total()));

    for idx in first_idx..last_idx {
        // The part of the row that this line shows.
        let (row, shown) = wrapped.map_or((idx, 0..usize::MAX), |rows| rows.part(idx));
        let Some(line) = lines.get(row) else { break };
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
        let first = line.spans.partition_point(|span| usize::from(span.start) + usize::from(span.len) <= shown.start);
        for span in &line.spans[first..] {
            let start = usize::from(span.start).max(shown.start);
            let end = (usize::from(span.start) + usize::from(span.len)).min(shown.end);
            let bx = inner_x + (((start - shown.start) as f32 / cols_scale) * inner_w);
            if start >= end || bx >= inner_x + inner_w {
                break;
            }
            let raw_w = ((end - start) as f32 / cols_scale) * inner_w;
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
    ruler_spans: std::rc::Rc<Vec<(usize, usize, bool, bool)>>,
    minimap_lines: std::rc::Rc<Vec<MinimapLine>>,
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
        let (rows, max_lanes, _) = compute_graph_lanes(&commits, None, None);
        assert_eq!(max_lanes, 2);
        assert_eq!(rows[0].lane, 0); // M on trunk
        assert_eq!(rows[1].lane, 1); // B on side lane
        assert_eq!(rows[2].lane, 0); // A stays on trunk
        assert_eq!(rows[3].lane, 0); // C converges back onto trunk lane 0!
        assert_eq!(rows[3].incoming, vec![1]);
        assert_eq!(rows[4].lane, 0); // R stays on trunk lane 0!
    }

    #[test]
    fn the_line_from_uncommitted_work_leads_to_the_current_commit() {
        let mk = |id: &str, parents: &[&str]| git::Commit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let commits = [mk("new", &["mid"]), mk("other", &["old"]), mk("mid", &["old"]), mk("old", &[])];
        let lanes = |pinned, head| {
            let (rows, _, work) = compute_graph_lanes(&commits, pinned, head);
            (work, rows.iter().map(|row| row.lane).collect::<Vec<_>>(), rows)
        };
        // The newest commit is checked out.
        let (work, found, _) = lanes(None, Some("new"));
        assert_eq!((work, found), (Some(0), vec![0, 1, 0, 0]));
        // An older one is, so the line goes past the newer commits.
        let (work, found, rows) = lanes(None, Some("mid"));
        assert_eq!((work, found), (Some(0), vec![1, 2, 0, 0]));
        assert!(rows[0].before[0] && !rows[0].before.get(1).copied().unwrap_or(false));
        // A pinned branch keeps the leftmost lane, also when it contains the current commit.
        let (work, found, rows) = lanes(Some("new"), Some("mid"));
        assert_eq!((work, found[0], found[2]), (Some(1), 0, 0));
        assert!(!rows[0].before[0] && rows[0].before[1] && rows[2].incoming.contains(&1));
        assert_eq!(lanes(Some("new"), Some("other")).0, Some(1));
        assert_eq!(lanes(Some("new"), Some("new")).0, Some(0));
        // Nothing is known about a commit that isn't loaded.
        assert_eq!(lanes(None, None).0, None);
        assert!(is_current_commit("HEAD, tag: v1") && is_current_commit("HEAD -> main") && !is_current_commit("origin/HEAD, HEADER"));
    }

    #[test]
    fn a_closing_quote_never_starts_a_line() {
        assert_eq!(wrap_columns("undo “Tidy up 12”?", 16), vec![14]);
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
        let (empty_rows, empty_lanes, _) = compute_graph_lanes(&[], None, None);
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
        let (rows, max_lanes, _) = compute_graph_lanes(&commits, None, None);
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
    fn long_lines_continue_at_words_and_long_words_anywhere() {
        assert!(wrap_columns("short", 10).is_empty() && wrap_columns("", 0).is_empty());
        assert_eq!(wrap_columns("one two three four", 9), [8, 14]);
        assert_eq!(wrap_columns(&"x".repeat(25), 10), [10, 20]);
        assert_eq!(wrap_columns("    indented words", 12), [12]);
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
        // Hardly any height is left in a low window.
        assert_eq!(MinimapLayout::compute(1000, 1.0, 0.0, 1.0).lens_h, 1.0);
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
