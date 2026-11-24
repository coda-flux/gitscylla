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
            2 => window.toggle_fullscreen(),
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
                .text_size(px(12.))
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
                        if (app.task.is_some() || !app.toasts.is_empty()) && app.poll() {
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

    fn jump_diff_hunk(&mut self, forward: bool) {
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

    fn scroll_to_diff_hunk(&mut self, index: usize, row: usize) {
        self.comparison_hunk = Some(index);
        self.comparison_list.scroll_to_item_at_fraction(row, 2. / 3.);
    }

    fn jump_diff_search(&mut self, forward: bool) {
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

    fn jump_commit_search(&mut self, forward: bool) {
        let query = self.commit_search.trim().to_lowercase();
        let matches: Vec<usize> = self
            .repo
            .commits
            .iter()
            .enumerate()
            .filter(|(_, commit)| {
                query.is_empty()
                    || commit.subject.to_lowercase().contains(&query)
                    || commit.author.to_lowercase().contains(&query)
                    || commit.refs.to_lowercase().contains(&query)
                    || commit.id.to_lowercase().starts_with(&query)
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

    pub(super) fn working_tree(&mut self) {
        self.selected = None;
        self.selected_stash = None;
        self.file.clear();
        self.tab = "Graph".into();
    }

    pub(super) fn open_preferences(&mut self) {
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

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let name = if self.real() {
            git::name(&self.repo.root)
        } else {
            "No repository".into()
        };
        let open_tabs: Vec<(String, String, bool)> = self
            .session
            .open_tabs
            .iter()
            .filter(|p| !p.is_empty())
            .map(|p| {
                (
                    p.clone(),
                    git::name(p),
                    p == &self.repo.root || p == &self.session.active,
                )
            })
            .collect();
        let tab_bar_h = self.session.preferences.ui_metrics.tab_bar_h;
        let toolbar_h = self.session.preferences.ui_metrics.toolbar_h;
        let toolbar_font = self.session.preferences.ui_metrics.toolbar_font;
        let tab_bar_bg = 0x2b2d34;
        let launchpad_active = self.tab == "Launchpad" && !self.settings;
        let tabs = div()
            .flex()
            .items_end()
            .h(px(tab_bar_h))
            .flex_shrink_0()
            .pl(px(76.))
            .pr_3()
            .gap(px(2.))
            .bg(rgb(tab_bar_bg))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .pr_1()
                    .child(
                        div()
                            .id("open-folder")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0x2b303b)))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.editing = None;
                                app.pick_open();
                                cx.notify();
                            }))
                            .child(icons::icon("icons/folder.svg", 15., MUTED)),
                    ),
            )
            .child(
                div()
                    .id("launchpad")
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(px(32.))
                    .px_3()
                    .rounded_t(px(6.))
                    .cursor_pointer()
                    .bg(rgb(if launchpad_active { PANEL } else { tab_bar_bg }))
                    .when(!launchpad_active, |t| t.hover(|s| s.bg(rgb(0x262b35))))
                    .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                        if *hovered {
                            app.hovered_tab = Some((HoveredTab::Launchpad, 108.));
                        } else if matches!(
                            app.hovered_tab,
                            Some((HoveredTab::Launchpad, _))
                        ) {
                            app.hovered_tab = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.editing = None;
                        app.hovered_tab = None;
                        app.settings = false;
                        app.tab = "Launchpad".into();
                        app.refresh_repo_summaries();
                        cx.notify();
                    }))
                    .child(icons::icon(
                        "icons/launchpad.svg",
                        13.,
                        if launchpad_active { TEXT } else { MUTED },
                    ))
                    .child(
                        label("Launchpad", if launchpad_active { TEXT } else { MUTED })
                            .text_size(px(12.5)),
                    ),
            )
            .children(open_tabs.into_iter().enumerate().map(|(idx, (path, title, is_active))| {
                let open_path = path.clone();
                let close_path = path.clone();
                let ctx_path = path.clone();
                let hover_path = path.clone();
                let est_left = 214. + (idx as f32) * 116.;
                let selected = is_active && self.tab != "Launchpad" && !self.settings;
                let tab_bg = if selected { HEADER } else { tab_bar_bg };
                div()
                    .id(("repo-tab-wrap", idx))
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .pl_3()
                    .pr_2()
                    .gap_2()
                    .rounded_t(px(6.))
                    .bg(rgb(tab_bg))
                    .cursor_pointer()
                    .when(!selected, |t| t.hover(|s| s.bg(rgb(0x262b35))))
                    .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                        if *hovered {
                            if app.repo.root != hover_path
                                && !hover_path.is_empty()
                                && !app.repo_summaries.contains_key(&hover_path)
                            {
                                app.repo_summaries
                                    .insert(hover_path.clone(), git::repo_summary(&hover_path));
                            }
                            app.hovered_tab =
                                Some((HoveredTab::Repo(hover_path.clone()), est_left));
                        } else if matches!(
                            &app.hovered_tab,
                            Some((HoveredTab::Repo(p), _)) if p == &hover_path
                        ) {
                            app.hovered_tab = None;
                        }
                        cx.notify();
                    }))
                    .when(!path.is_empty(), |tab| {
                        tab.on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                app.commit_menu = None;
                                app.file_menu = None;
                                app.ref_menu = None;
                                app.hovered_tab = None;
                                app.tab_menu = Some(TabContextMenu {
                                    path: ctx_path.clone(),
                                    x: f32::from(ev.position.x),
                                    y: f32::from(ev.position.y),
                                });
                                cx.notify();
                            }),
                        )
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.editing = None;
                        app.hovered_tab = None;
                        app.settings = false;
                        if app.repo.root == open_path {
                            app.tab = "Graph".into();
                        } else if !open_path.is_empty() {
                            app.open(open_path.clone());
                        }
                        cx.notify();
                    }))
                    .child(icons::icon(
                        "icons/branch.svg",
                        13.,
                        if selected { TEXT } else { MUTED },
                    ))
                    .child(
                        label(title, if selected { TEXT } else { MUTED })
                            .text_size(px(12.5))
                            .whitespace_nowrap(),
                    )
                    .when(!path.is_empty(), |tab| {
                        tab.child(
                            div()
                                .id(("close-tab", idx))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(18.))
                                .rounded_sm()
                                .text_size(px(13.))
                                .text_color(rgb(MUTED))
                                .hover(|s| s.bg(rgb(0x414857)).text_color(rgb(TEXT)))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    cx.stop_propagation();
                                    app.close_repo_tab(&close_path);
                                    cx.notify();
                                }))
                                .child("×"),
                        )
                    })
            }))
            .child(
                div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .pl_1()
                    .child(
                        div()
                            .id("open-plus")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_size(px(15.))
                            .text_color(rgb(MUTED))
                            .hover(|s| s.bg(rgb(0x2b303b)).text_color(rgb(TEXT)))
                            .on_hover(cx.listener({
                                let plus_left = 214. + (self.session.open_tabs.len() as f32) * 116.;
                                move |app, hovered: &bool, _, cx| {
                                    if *hovered {
                                        app.hovered_tab = Some((HoveredTab::NewTab, plus_left));
                                    } else if matches!(
                                        app.hovered_tab,
                                        Some((HoveredTab::NewTab, _))
                                    ) {
                                        app.hovered_tab = None;
                                    }
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.editing = None;
                                app.hovered_tab = None;
                                app.settings = false;
                                app.tab = "Launchpad".into();
                                app.refresh_repo_summaries();
                                cx.notify();
                            }))
                            .child("+"),
                    ),
            )
            .child(titlebar_drag_area(spacer().h_full()))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        titlebar_drag_area(row().h_full())
                            .gap_1p5()
                            .child(
                                gpui::img("icons/gitscylla.png")
                                    .size(px(18.))
                                    .rounded(px(4.))
                                    .flex_shrink_0(),
                            )
                            .child(label("GitScylla", MUTED).text_size(px(12.))),
                    )
                    .child(
                        div()
                            .id("preferences")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_sm()
                            .cursor_pointer()
                            .when(self.settings, |d| d.bg(rgb(0x2b303b)))
                            .hover(|s| s.bg(rgb(0x2b303b)))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.editing = None;
                                if app.settings {
                                    app.settings = false;
                                } else {
                                    app.open_preferences();
                                }
                                cx.notify();
                            }))
                            .child(icons::icon(
                                "icons/settings.svg",
                                15.,
                                if self.settings { TEAL } else { TEXT },
                            )),
                    ),
            );

        let can_undo = !self.undo_stack.is_empty() && self.real();
        let can_redo = !self.redo_stack.is_empty() && self.real();
        let icon_btn = |id: &'static str,
                        title: &'static str,
                        icon_path: &'static str,
                        enabled: bool,
                        active: bool,
                        run: fn(&mut App)| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(3.))
                .px_2()
                .min_w(px(54.))
                .h_full()
                .rounded_sm()
                .cursor_pointer()
                .bg(rgb(if active { SELECTED } else { HEADER }))
                .hover(|style| style.bg(rgb(0x414a5c)))
                .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                    if *hovered {
                        if !matches!(app.hovered_tab, Some((HoveredTab::Toolbar(cur), _)) if cur == id)
                        {
                            let fallback_x = match id {
                                "Undo" => 440.,
                                "Redo" => 495.,
                                "Pull" => 550.,
                                "Push" => 630.,
                                "Branch" => 685.,
                                "Stash" => 740.,
                                "Pop" => 795.,
                                "Terminal" => 865.,
                                "actions" => 1160.,
                                "commit-search-btn" => 1220.,
                                _ => 600.,
                            };
                            app.hovered_tab = Some((HoveredTab::Toolbar(id), fallback_x));
                        }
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
                        let x = (f32::from(ev.position.x) - 110.).max(8.);
                        app.hovered_tab = Some((HoveredTab::Toolbar(id), x));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.editing = None;
                    app.hovered_tab = None;
                    if enabled {
                        run(app);
                    }
                    cx.notify();
                }))
                .child(
                    label(title, if enabled { TEXT } else { MUTED })
                        .text_size(px(toolbar_font))
                        .whitespace_nowrap(),
                )
                .child(icons::icon(
                    icon_path,
                    18.,
                    if active {
                        TEAL
                    } else if enabled {
                        TEXT
                    } else {
                        0x5d6472
                    },
                ))
        };

        let mut bar = column().flex_shrink_0().child(tabs);
        if !self.settings && self.tab != "Launchpad" {
            bar = bar.child(
                row()
                    .h(px(toolbar_h))
                    .bg(rgb(HEADER))
                    .px(px(self.session.preferences.ui_metrics.panel_pad))
                    .gap_1()
                    .child(
                        column()
                            .max_w(px(138.))
                            .child(label("repository", MUTED).text_size(px(11.)))
                            .child(
                                simple("repo-open", "", cx, |app| {
                                    app.branch_menu_open = false;
                                    app.pull_menu_open = false;
                                    app.repo_menu_open = !app.repo_menu_open;
                                })
                                .px_0()
                                .gap_1()
                                .child(
                                    label(name, TEXT)
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .truncate(),
                                )
                                .child(icons::icon("icons/caret-down.svg", 13., MUTED)),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(12.))
                            .px_1()
                            .child(icons::icon("icons/chevron-right.svg", 13., MUTED)),
                    )
                    .child(
                        column()
                            .max_w(px(132.))
                            .child(label("branch", MUTED).text_size(px(11.)))
                            .child(
                                simple("current-branch", "", cx, |app| {
                                    app.repo_menu_open = false;
                                    app.pull_menu_open = false;
                                    app.branch_menu_open = !app.branch_menu_open;
                                    if app.branch_menu_open {
                                        app.branch_search.clear();
                                        app.editing = Some(Field::BranchSearch);
                                        app.cursor = 0;
                                        app.selection_anchor = 0;
                                    } else if app.editing == Some(Field::BranchSearch) {
                                        app.editing = None;
                                    }
                                })
                                .px_0()
                                .gap_1()
                                .child(label(self.repo.branch.clone(), TEXT).truncate())
                                .child(icons::icon("icons/caret-down.svg", 13., MUTED)),
                            ),
                    )
                    .child(spacer())
                    .child(icon_btn("Undo", "Undo", "icons/undo.svg", can_undo, false, Self::perform_undo))
                    .child(icon_btn("Redo", "Redo", "icons/redo.svg", can_redo, false, Self::perform_redo))
                    .child({
                        let pull_enabled = self.real()
                            && (!self.is_detached_head()
                                || self.session.pull_mode == PullMode::FetchAll);
                        row()
                            .h_full()
                            .child(
                                icon_btn(
                                    "Pull",
                                    self.session.pull_mode.toolbar_label(),
                                    "icons/pull.svg",
                                    pull_enabled,
                                    false,
                                    Self::execute_pull_mode,
                                )
                                .min_w(px(46.)),
                            )
                            .child(
                                simple("pull-dropdown", "", cx, |app| {
                                    app.repo_menu_open = false;
                                    app.branch_menu_open = false;
                                    app.pull_menu_open = !app.pull_menu_open;
                                })
                                .px_1()
                                .h_full()
                                .child(icons::icon("icons/caret-down.svg", 13., MUTED)),
                            )
                    })
                    .child(icon_btn(
                        "Push",
                        "Push",
                        "icons/push.svg",
                        self.real() && !self.is_detached_head(),
                        false,
                        |app| app.push_current_branch(),
                    ))
                    .child(icon_btn("Branch", "Branch", "icons/branch.svg", true, false, |app| {
                        app.dialog("Create branch", "")
                    }))
                    .child(icon_btn(
                        "Stash",
                        "Stash",
                        "icons/stash.svg",
                        self.real() && self.repo.change_count() > 0,
                        false,
                        |app| {
                            app.action("Save stash", &["stash", "push", "--include-untracked"]);
                        },
                    ))
                    .child(icon_btn(
                        "Pop",
                        "Pop",
                        "icons/pop.svg",
                        !self.repo.stashes.is_empty(),
                        false,
                        |app| app.action("Pop stash", &["stash", "pop", "stash@{0}"]),
                    ))
                    .child(div().w(px(1.)).h(px(26.)).mx_1().bg(rgb(0x454d5e)))
                    .child(icon_btn(
                        "Terminal",
                        "Terminal",
                        "icons/terminal.svg",
                        true,
                        self.terminal_open,
                        Self::open_or_toggle_terminal,
                    ))
                    .child(spacer())
                    .child(icon_btn(
                        "actions",
                        "Actions",
                        "icons/actions.svg",
                        true,
                        self.actions_open,
                        |app| app.actions_open = !app.actions_open,
                    ))
                    .child(icon_btn(
                        "commit-search-btn",
                        "Search",
                        "icons/search.svg",
                        true,
                        if self.file.is_empty() {
                            self.commit_search_open
                        } else {
                            self.diff_search_open
                        },
                        |app| {
                            if !app.file.is_empty() {
                                app.diff_search_open = !app.diff_search_open;
                                if app.diff_search_open {
                                    app.editing = Some(Field::DiffSearch);
                                    app.cursor = app.diff_search.len();
                                    app.selection_anchor = app.cursor;
                                } else {
                                    app.diff_search.clear();
                                    app.diff_search_match = None;
                                }
                            } else {
                                app.commit_search_open = !app.commit_search_open;
                                if app.commit_search_open {
                                    app.editing = Some(Field::CommitSearch);
                                    app.cursor = app.commit_search.len();
                                    app.selection_anchor = app.cursor;
                                } else {
                                    app.commit_search.clear();
                                }
                            }
                        },
                    )),
            );
            if let Some(prompt) = self.toolbar_prompt.clone() {
                bar = bar.child(self.toolbar_prompt_banner(prompt, cx));
            }
        }
        bar
    }

    fn toolbar_prompt_banner(
        &self,
        prompt: crate::ToolbarPrompt,
        cx: &Context<Self>,
    ) -> Div {
        match prompt {
            crate::ToolbarPrompt::NoRemote { op } => {
                let msg = match op {
                    "pull" => "There are no remotes to pull from, would you like to add one?",
                    "fetch" => "There are no remotes to fetch from, would you like to add one?",
                    _ => "There are no remotes to push to, would you like to add one?",
                };
                column().w_full().child(
                    row()
                        .id("toolbar-prompt-no-remote")
                        .w_full()
                        .min_h(px(38.))
                        .px_4()
                        .py_1p5()
                        .gap_3()
                        .items_center()
                        .justify_center()
                        .bg(rgb(0x233149))
                        .border_b_1()
                        .border_color(rgb(0x3b537d))
                        .child(label(msg, TEXT).text_size(px(12.5)))
                        .child(
                            simple("prompt-add-remote-yes", "Yes", cx, |app| {
                                app.toolbar_prompt = None;
                                app.dialog("Add remote", "origin");
                            })
                            .h(px(26.))
                            .px_3()
                            .rounded(px(3.))
                            .bg(rgb(0x2d6cdf))
                            .hover(|s| s.bg(rgb(0x3b7bf0)))
                            .text_size(px(12.))
                            .text_color(rgb(0xffffff)),
                        )
                        .child(
                            simple("prompt-add-remote-cancel", "Cancel", cx, |app| {
                                app.toolbar_prompt = None;
                                app.pending_intent_after_add_remote = None;
                            })
                            .h(px(26.))
                            .px_3()
                            .rounded(px(3.))
                            .bg(rgb(0xd9413d))
                            .hover(|s| s.bg(rgb(0xe6534f)))
                            .text_size(px(12.))
                            .text_color(rgb(0xffffff)),
                        ),
                )
            }
            crate::ToolbarPrompt::SetUpstream {
                local_branch,
                remote,
                remote_dropdown_open,
                error,
                ..
            } => {
                let msg = format!(
                    "What remote/branch should \"{local_branch}\" push to and pull from?"
                );
                let remotes = self.remote_names();
                let placeholder_str: &'static str = "branch";
                let mut container = column()
                    .w_full()
                    .bg(rgb(0x233149))
                    .border_b_1()
                    .border_color(rgb(0x3b537d))
                    .child(
                        row()
                            .id("toolbar-prompt-set-upstream")
                            .w_full()
                            .min_h(px(40.))
                            .px_4()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_center()
                            .child(label(msg, TEXT).text_size(px(12.5)))
                            .child(
                                simple("upstream-remote-select", "", cx, |app| {
                                    if let Some(crate::ToolbarPrompt::SetUpstream {
                                        remote_dropdown_open,
                                        ..
                                    }) = &mut app.toolbar_prompt
                                    {
                                        *remote_dropdown_open = !*remote_dropdown_open;
                                    }
                                })
                                .h(px(28.))
                                .min_w(px(110.))
                                .px_2p5()
                                .rounded(px(3.))
                                .bg(rgb(0x181c24))
                                .border_1()
                                .border_color(rgb(0x3f4656))
                                .hover(|s| s.border_color(rgb(0x5b657a)))
                                .justify_between()
                                .gap_2()
                                .child(label(remote.clone(), TEXT).text_size(px(12.)))
                                .child(icons::icon("icons/caret-down.svg", 11., MUTED)),
                            )
                            .child(
                                label("/", TEXT)
                                    .text_size(px(14.))
                                    .px_1(),
                            )
                            .child(
                                div().w(px(180.)).child(self.input(
                                    Field::UpstreamBranch,
                                    placeholder_str,
                                    &self.upstream_branch_input,
                                    cx,
                                )),
                            )
                            .when_some(error, |r, err| {
                                r.child(
                                    label(err, 0xe87b7b)
                                        .text_size(px(11.5))
                                        .whitespace_nowrap(),
                                )
                            })
                            .child(
                                simple("upstream-prompt-submit", "Submit", cx, |app| {
                                    app.submit_toolbar_prompt();
                                })
                                .h(px(28.))
                                .px_3()
                                .rounded(px(3.))
                                .bg(rgb(0x09944a))
                                .hover(|s| s.bg(rgb(0x10b35a)))
                                .text_size(px(12.))
                                .text_color(rgb(0xffffff)),
                            )
                            .child(
                                simple("upstream-prompt-cancel", "Cancel", cx, |app| {
                                    app.toolbar_prompt = None;
                                    if app.editing == Some(Field::UpstreamBranch) {
                                        app.editing = None;
                                    }
                                })
                                .h(px(28.))
                                .px_3()
                                .rounded(px(3.))
                                .bg(rgb(0xd9413d))
                                .hover(|s| s.bg(rgb(0xe6534f)))
                                .text_size(px(12.))
                                .text_color(rgb(0xffffff)),
                            ),
                    );
                if remote_dropdown_open && remotes.len() > 1 {
                    container = container.child(
                        row()
                            .w_full()
                            .px_4()
                            .pb_1p5()
                            .gap_1p5()
                            .items_center()
                            .justify_center()
                            .child(label("Select remote:", MUTED).text_size(px(11.5)))
                            .children(remotes.into_iter().enumerate().map(|(i, r_name)| {
                                let is_sel = r_name == remote;
                                let picked = r_name.clone();
                                simple(("upstream-remote-opt", i), r_name, cx, move |app| {
                                    if let Some(crate::ToolbarPrompt::SetUpstream {
                                        remote: cur_r,
                                        remote_dropdown_open: open,
                                        ..
                                    }) = &mut app.toolbar_prompt
                                    {
                                        *cur_r = picked.clone();
                                        *open = false;
                                    }
                                })
                                .h(px(22.))
                                .px_2()
                                .rounded(px(3.))
                                .bg(rgb(if is_sel { SELECTED } else { 0x181c24 }))
                                .border_1()
                                .border_color(rgb(if is_sel { TEAL } else { 0x3f4656 }))
                                .text_size(px(11.5))
                            })),
                    );
                }
                container
            }
        }
    }

    pub(crate) fn v_resize_handle(
        &self,
        id: &'static str,
        target: ResizeTarget,
        initial: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.resizing.is_some_and(|(t, _, _)| t == target);
        div()
            .id(id)
            .w(px(3.))
            .h_full()
            .flex()
            .justify_center()
            .flex_shrink_0()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|s| s.bg(rgb(0x284e52)))
            .when(active, |s| s.bg(rgb(TEAL)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                    app.resizing = Some((target, f32::from(event.position.x), initial));
                    cx.notify();
                }),
            )
            .child(div().w(px(1.)).h_full().bg(rgb(if active { TEAL } else { BORDER })))
    }

    pub(crate) fn h_resize_handle(
        &self,
        id: &'static str,
        target: ResizeTarget,
        initial: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.resizing.is_some_and(|(t, _, _)| t == target);
        div()
            .id(id)
            .h(px(3.))
            .w_full()
            .flex()
            .flex_col()
            .justify_center()
            .flex_shrink_0()
            .cursor(CursorStyle::ResizeUpDown)
            .hover(|s| s.bg(rgb(0x284e52)))
            .when(active, |s| s.bg(rgb(TEAL)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                    app.resizing = Some((target, f32::from(event.position.y), initial));
                    cx.notify();
                }),
            )
            .child(div().h(px(1.)).w_full().bg(rgb(if active { TEAL } else { BORDER })))
    }

    fn sidebar_rail(&self, cx: &Context<Self>) -> Div {
        let remote_count = if !self.repo.remote_branches.is_empty() {
            self.repo.remote_branches.len()
        } else {
            self.repo.remotes.len()
        };
        let rail_items: [(&'static str, &'static str, &'static str, usize); 6] = [
            ("rail-local", "icons/laptop.svg", "LOCAL", self.repo.branches.len()),
            ("rail-remote", "icons/cloud.svg", "REMOTE", remote_count),
            ("rail-tags", "icons/tag.svg", "TAGS", self.repo.tags.len()),
            ("rail-stashes", "icons/stash.svg", "STASHES", self.repo.stashes.len()),
            ("rail-submodules", "icons/folder.svg", "SUBMODULES", self.repo.submodules.len()),
            ("rail-worktrees", "icons/worktree.svg", "WORKTREES", self.repo.worktrees.len()),
        ];
        column()
            .w(px(38.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .items_center()
            .pt_2()
            .gap_3()
            .child(
                div()
                    .id("expand-sidebar")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .rounded_full()
                    .bg(rgb(0x3a4150))
                    .hover(|s| s.bg(rgb(0x4c5568)))
                    .cursor_pointer()
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.sidebar_collapsed = false;
                        if !app.file.is_empty() {
                            app.file.clear();
                            app.file_history_state = None;
                            app.blame_lines = None;
                        }
                        cx.notify();
                    }))
                    .child(icons::icon("icons/chevron-right.svg", 12., TEXT)),
            )
            .children(rail_items.into_iter().map(|(id, icon_path, group, count)| {
                column()
                    .id(id)
                    .w_full()
                    .py_1()
                    .items_center()
                    .gap_0p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x2a3140)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.sidebar_collapsed = false;
                        app.sidebar_sections.insert(group);
                        if !app.file.is_empty() {
                            app.file.clear();
                            app.file_history_state = None;
                            app.blame_lines = None;
                        }
                        cx.notify();
                    }))
                    .child(icons::icon(icon_path, 15., MUTED))
                    .child(label(count.to_string(), MUTED).text_size(px(10.)))
            }))
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let remote_entries = if !self.repo.remote_branches.is_empty() {
            self.repo.remote_branches.clone()
        } else {
            self.repo.remotes.clone()
        };
        if self.sidebar_collapsed {
            return self.sidebar_rail(cx);
        }
        let filter = self.ref_filter.to_lowercase();
        column()
            .w(px(self.session.preferences.sidebar_width.clamp(140., 420.)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .child(
                row()
                    .h(px(46.))
                    .px_3()
                    .gap_2()
                    .child(
                        div()
                            .id("collapse-sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(20.))
                            .rounded_full()
                            .bg(rgb(0x3a4150))
                            .hover(|s| s.bg(rgb(0x4c5568)))
                            .cursor_pointer()
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.sidebar_collapsed = true;
                                cx.notify();
                            }))
                            .child(icons::icon("icons/chevron-left.svg", 12., TEXT)),
                    )
                    .child(label("Branches", TEXT)),
            )
            .child(
                column()
                    .px_3()
                    .pb_3()
                    .gap_2()
                    .child(label(
                        if self.solo_branch.is_some() {
                            "Soloing 1".to_string()
                        } else {
                            let total = self.repo.branches.len() + remote_entries.len();
                            let visible = total.saturating_sub(self.hidden_branches.len());
                            format!("Viewing {visible}")
                        },
                        MUTED,
                    ))
                    .child({
                        let filter_focused = self.editing == Some(Field::Filter);
                        row()
                            .h(px(28.))
                            .px_2()
                            .gap_1p5()
                            .rounded_sm()
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(if filter_focused { 0x5b82c4 } else { BORDER }))
                            .child(
                                self.borderless_input(
                                    Field::Filter,
                                    "Filter (⌘ + Option + F)",
                                    &self.ref_filter,
                                    false,
                                    cx,
                                )
                                .flex_1()
                                .h_full(),
                            )
                            .when(self.ref_filter.is_empty(), |r| {
                                r.child(icons::icon("icons/search.svg", 13., MUTED))
                            })
                            .when(!self.ref_filter.is_empty(), |r| {
                                r.child(
                                    simple("clear-ref-filter", "×", cx, |app| {
                                        app.ref_filter.clear();
                                    })
                                    .px_1()
                                    .text_color(rgb(MUTED)),
                                )
                            })
                    }),
            )
            .child({
                const SIDEBAR_HEADER_HEIGHT: f32 = 30.0;
                const SIDEBAR_SECTION_DEFAULT_HEIGHT: f32 = 162.0; // HEADER_HEIGHT (30) + SECTION_DEFAULT_HEIGHT (132)
                const SIDEBAR_SECTION_MIN_HEIGHT: f32 = 138.0; // HEADER_HEIGHT (30) + SECTION_MINIMUM_HEIGHT (108)
                let sections: [(&'static str, &'static str, Vec<String>); 6] = [
                    ("LOCAL", "icons/laptop.svg", self.repo.branches.clone()),
                    ("REMOTE", "icons/cloud.svg", remote_entries),
                    ("TAGS", "icons/tag.svg", self.repo.tags.clone()),
                    ("STASHES", "icons/stash.svg", self.repo.stashes.clone()),
                    ("SUBMODULES", "icons/folder.svg", self.repo.submodules.clone()),
                    ("WORKTREES", "icons/worktree.svg", self.repo.worktrees.iter().map(|worktree| worktree.path.clone()).collect()),
                ];
                let open_indices: Vec<usize> = sections
                    .iter()
                    .enumerate()
                    .filter(|(_, (group, _, _))| {
                        self.sidebar_sections.contains(group) || !filter.is_empty()
                    })
                    .map(|(i, _)| i)
                    .collect();
                let last_open_idx = open_indices.last().copied();
                let section_keys: [&'static str; 6] = [
                    "LOCAL",
                    "REMOTE",
                    "TAGS",
                    "STASHES",
                    "SUBMODULES",
                    "WORKTREES",
                ];
                column()
                    .id("refs")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(
                        sections
                            .into_iter()
                            .enumerate()
                            .map(|(sec_idx, (group, icon_path, entries))| {
                                let open = open_indices.contains(&sec_idx);
                                let is_last_open = last_open_idx == Some(sec_idx);
                                let next_open_idx = if open && !is_last_open {
                                    open_indices.iter().copied().find(|&i| i > sec_idx)
                                } else {
                                    None
                                };
                                let sec_h = self
                                    .sidebar_section_heights
                                    .get(group)
                                    .copied()
                                    .unwrap_or(SIDEBAR_SECTION_DEFAULT_HEIGHT)
                                    .max(SIDEBAR_SECTION_MIN_HEIGHT);
                                let count = entries.len();
                                let mut sec_col = column().min_w_0();
                                if !open {
                                    sec_col = sec_col.flex_shrink_0().h(px(SIDEBAR_HEADER_HEIGHT));
                                } else if is_last_open {
                                    sec_col = sec_col
                                        .flex_1()
                                        .min_h(px(SIDEBAR_SECTION_MIN_HEIGHT));
                                } else {
                                    sec_col = sec_col
                                        .flex_shrink_0()
                                        .h(px(sec_h))
                                        .min_h(px(SIDEBAR_SECTION_MIN_HEIGHT));
                                }
                                sec_col
                                    .child(
                                        row()
                                            .h(px(SIDEBAR_HEADER_HEIGHT))
                                            .flex_shrink_0()
                                            .border_t_1()
                                            .border_color(rgb(BORDER))
                                            .pr_1()
                                            .child(
                                                simple(
                                                    group,
                                                    "",
                                                    cx,
                                                    move |app| {
                                                        if !app.sidebar_sections.remove(group) {
                                                            app.sidebar_sections.insert(group);
                                                        }
                                                    },
                                                )
                                                .flex_1()
                                                .h_full()
                                                .gap_1p5()
                                                .text_color(rgb(MUTED))
                                                .on_mouse_down(
                                                    gpui::MouseButton::Right,
                                                    cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                        app.commit_menu = None;
                                                        app.file_menu = None;
                                                        app.tab_menu = None;
                                                        let kind = match group {
                                                            "LOCAL" => "Local section actions",
                                                            "REMOTE" => "Remote section actions",
                                                            "TAGS" => "Tags section actions",
                                                            "STASHES" => "Stashes section actions",
                                                            "SUBMODULES" => "Submodules section actions",
                                                            "WORKTREES" => "Worktrees section actions",
                                                            _ => return,
                                                        };
                                                        app.ref_menu = Some(RefContextMenu {
                                                            kind,
                                                            value: group.to_string(),
                                                            x: f32::from(ev.position.x),
                                                            y: f32::from(ev.position.y) + 6.,
                                                        });
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(icons::icon(
                                                    if open {
                                                        "icons/chevron-down.svg"
                                                    } else {
                                                        "icons/chevron-right.svg"
                                                    },
                                                    12.,
                                                    MUTED,
                                                ))
                                                .child(icons::icon(icon_path, 13., MUTED))
                                                .child(label(group, MUTED).text_size(px(11.5)))
                                                .child(spacer())
                                                .child(
                                                    label(count.to_string(), MUTED)
                                                        .text_size(px(11.)),
                                                ),
                                            )
                                            .child(
                                                simple(("add-ref", sec_idx), "+", cx, move |app| {
                                                    match group {
                                                        "LOCAL" => app.dialog("Create branch", ""),
                                                        "REMOTE" => app.dialog("Add remote", ""),
                                                        "TAGS" => app.dialog("Create tag", ""),
                                                        "STASHES" => app.dialog("Save stash", ""),
                                                        "SUBMODULES" => app.action(
                                                            "Update submodules",
                                                            &["submodule", "update", "--init", "--recursive"],
                                                        ),
                                                        "WORKTREES" => app.dialog("Add worktree", ""),
                                                        _ => {}
                                                    }
                                                })
                                                .text_color(rgb(MUTED))
                                                .px_1p5(),
                                            ),
                                    )
                                    .when(open, |section| {
                                        let mut items: Vec<gpui::AnyElement> = Vec::new();
                                        let filtered: Vec<String> = entries
                                            .into_iter()
                                            .filter(|entry| entry.to_lowercase().contains(&filter))
                                            .collect();
                                        let is_branch_group = group == "LOCAL" || group == "REMOTE";
                                        let build_ref_leaf = |index: usize,
                                                              entry: String,
                                                              leaf_name: String,
                                                              depth: usize| {
                                            let target = entry.clone();
                                            let is_current =
                                                group == "LOCAL" && entry == self.repo.branch;
                                            let track_badge = if group == "LOCAL" {
                                                self.repo.ahead_behind.get(&entry).map(|(a, b)| {
                                                    match (*a, *b) {
                                                        (a, 0) => format!("  ↑{a}"),
                                                        (0, b) => format!("  ↓{b}"),
                                                        (a, b) => format!("  ↑{a} ↓{b}"),
                                                    }
                                                })
                                            } else {
                                                None
                                            };
                                            let is_soloed = is_branch_group
                                                && self
                                                    .solo_branch
                                                    .as_ref()
                                                    .is_some_and(|(b, _)| b == &entry);
                                            let is_hidden = is_branch_group
                                                && self.hidden_branches.contains_key(&entry);
                                            let state_suffix = if is_soloed {
                                                "  ◎"
                                            } else if is_hidden {
                                                "  ⊘"
                                            } else {
                                                ""
                                            };
                                            let display_text = if is_branch_group {
                                                format!(
                                                    "{leaf_name}{}{state_suffix}",
                                                    track_badge.as_deref().unwrap_or("")
                                                )
                                            } else if group == "WORKTREES" {
                                                self.repo.worktrees.iter()
                                                    .find(|worktree| worktree.path == entry)
                                                    .and_then(|worktree| worktree.branch.as_deref())
                                                    .map_or(leaf_name.clone(), |branch| format!("{leaf_name}  [{branch}]"))
                                            } else {
                                                leaf_name
                                            };
                                            let target_dbl = target.clone();
                                            let target_rclick = target.clone();
                                            row()
                                                .h(px(self.session.preferences.ui_metrics.sidebar_row_h))
                                                .w_full()
                                                .flex_shrink_0()
                                                .pl_2()
                                                .when(is_current, |item| item.bg(rgb(0x364939)))
                                                .children(Self::tree_indent_guides(depth))
                                                .child(
                                                    simple((group, index), "", cx, move |app| {
                                                        match group {
                                                            "LOCAL" | "REMOTE" | "TAGS" => {
                                                                app.jump_to_ref(&target);
                                                            }
                                                            "STASHES" => {
                                                                let stash_ref = target
                                                                    .split(':')
                                                                    .next()
                                                                    .unwrap_or(&target);
                                                                app.select_stash(stash_ref);
                                                            }
                                                            "SUBMODULES" => app.dialog(
                                                                "Update submodule",
                                                                &target,
                                                            ),
                                                            "WORKTREES" => {
                                                                app.dialog("Worktree actions", &target);
                                                            }
                                                            _ => {}
                                                        }
                                                    })
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h_full()
                                                    .px_1p5()
                                                    .gap_1p5()
                                                    .when(is_current, |r| {
                                                        r.child(label("✓", GREEN).text_size(px(11.)))
                                                    })
                                                    .when(is_branch_group, |r| {
                                                        r.child(icons::icon(
                                                            "icons/branch.svg",
                                                            12.,
                                                            if is_current {
                                                                TEXT
                                                            } else if is_hidden {
                                                                0x6b7280
                                                            } else {
                                                                MUTED
                                                            },
                                                        ))
                                                    })
                                                    .child(
                                                        label(
                                                            display_text,
                                                            if is_current {
                                                                0xdff7e3
                                                            } else if is_hidden {
                                                                MUTED
                                                            } else {
                                                                TEXT
                                                            },
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Right,
                                                        cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                            let x = f32::from(event.position.x);
                                                            let y = f32::from(event.position.y) + 6.;
                                                            app.commit_menu = None;
                                                            app.file_menu = None;
                                                            app.tab_menu = None;
                                                            match group {
                                                                "LOCAL" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Branch actions",
                                                                        value: target_rclick.clone(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                "REMOTE" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Remote branch actions",
                                                                        value: target_rclick.clone(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                "TAGS" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Tag actions",
                                                                        value: target_rclick.clone(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                "STASHES" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Stash actions",
                                                                        value: target_rclick
                                                                            .split(':')
                                                                            .next()
                                                                            .unwrap_or(&target_rclick)
                                                                            .to_string(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                "SUBMODULES" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Submodule actions",
                                                                        value: target_rclick.clone(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                "WORKTREES" => {
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Worktree actions",
                                                                        value: target_rclick.clone(),
                                                                        x,
                                                                        y,
                                                                    });
                                                                }
                                                                _ => {}
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                                                            if group == "LOCAL"
                                                                && event.click_count >= 2
                                                                && app.real()
                                                                && app.repo.branch != target_dbl
                                                            {
                                                                app.dialog = None;
                                                                app.action("Checkout branch", &["switch", "--", &target_dbl]);
                                                                cx.notify();
                                                            } else if group == "REMOTE"
                                                                && event.click_count >= 2
                                                                && app.real()
                                                            {
                                                                app.dialog = None;
                                                                app.checkout_remote_branch(&target_dbl);
                                                                cx.notify();
                                                            } else if group == "TAGS"
                                                                && event.click_count >= 2
                                                                && app.real()
                                                            {
                                                                app.dialog = None;
                                                                let tag_ref = format!("refs/tags/{target_dbl}");
                                                                app.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
                                                                cx.notify();
                                                            }
                                                        }),
                                                    ),
                                                )
                                                .into_any_element()
                                        };
                                        if is_branch_group {
                                            let path_refs: Vec<&str> =
                                                filtered.iter().map(String::as_str).collect();
                                            let scope = if group == "LOCAL" {
                                                "sb-local"
                                            } else {
                                                "sb-remote"
                                            };
                                            let dir_id = if group == "LOCAL" {
                                                "sb-local-dir"
                                            } else {
                                                "sb-remote-dir"
                                            };
                                            let tree_rows = flatten_file_tree(
                                                &path_refs,
                                                scope,
                                                &self.collapsed_tree_folders,
                                                false,
                                            );
                                            for (row_idx, trow) in tree_rows.into_iter().enumerate() {
                                                match trow {
                                                    FileTreeRow::Folder {
                                                        key,
                                                        full_path,
                                                        label: folder_label,
                                                        depth,
                                                        file_count,
                                                        collapsed,
                                                    } => {
                                                        let toggle_key = key.clone();
                                                        let is_top_remote =
                                                            group == "REMOTE" && depth == 0;
                                                        let remote_name = full_path
                                                            .split('/')
                                                            .next()
                                                            .unwrap_or(&full_path)
                                                            .to_string();
                                                        items.push(
                                                            row()
                                                                .h(px(25.))
                                                                .w_full()
                                                                .flex_shrink_0()
                                                                .pl_2()
                                                                .pr_2()
                                                                .hover(|s| s.bg(rgb(0x2b313e)))
                                                                .children(Self::tree_indent_guides(depth))
                                                                .child(
                                                                    simple((dir_id, row_idx), "", cx, move |app| {
                                                                        if !app.collapsed_tree_folders.remove(&toggle_key) {
                                                                            app.collapsed_tree_folders.insert(toggle_key.clone());
                                                                        }
                                                                    })
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .h_full()
                                                                    .px_1()
                                                                    .gap_1p5()
                                                                    .when(is_top_remote, |btn| {
                                                                        btn.on_mouse_down(
                                                                            gpui::MouseButton::Right,
                                                                            cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                                                app.commit_menu = None;
                                                                                app.file_menu = None;
                                                                                app.tab_menu = None;
                                                                                app.ref_menu = Some(RefContextMenu {
                                                                                    kind: "Remote actions",
                                                                                    value: remote_name.clone(),
                                                                                    x: f32::from(ev.position.x),
                                                                                    y: f32::from(ev.position.y) + 6.,
                                                                                });
                                                                                cx.notify();
                                                                            }),
                                                                        )
                                                                    })
                                                                    .child(icons::icon(
                                                                        if collapsed {
                                                                            "icons/chevron-right.svg"
                                                                        } else {
                                                                            "icons/chevron-down.svg"
                                                                        },
                                                                        11.,
                                                                        MUTED,
                                                                    ))
                                                                    .child(icons::icon(
                                                                        if is_top_remote {
                                                                            "icons/cloud.svg"
                                                                        } else {
                                                                            "icons/folder.svg"
                                                                        },
                                                                        12.,
                                                                        0x8ea4c8,
                                                                    ))
                                                                    .child(
                                                                        label(folder_label, MUTED)
                                                                            .text_size(px(11.5))
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .truncate(),
                                                                    )
                                                                    .child(
                                                                        label(file_count.to_string(), MUTED)
                                                                            .text_size(px(10.5)),
                                                                    ),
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
                                                        items.push(build_ref_leaf(
                                                            orig_index,
                                                            path,
                                                            name,
                                                            depth,
                                                        ));
                                                    }
                                                }
                                            }
                                        } else {
                                            for (index, entry) in filtered.into_iter().enumerate() {
                                                let leaf = entry.clone();
                                                items.push(build_ref_leaf(index, entry, leaf, 0));
                                            }
                                        }
                                        let next_paired = next_open_idx.and_then(|ni| {
                                            if Some(ni) == last_open_idx {
                                                None
                                            } else {
                                                Some(section_keys[ni])
                                            }
                                        });
                                        let next_initial = next_paired
                                            .and_then(|nk| self.sidebar_section_heights.get(nk).copied())
                                            .unwrap_or(SIDEBAR_SECTION_DEFAULT_HEIGHT)
                                            .max(SIDEBAR_SECTION_MIN_HEIGHT);
                                        section
                                            .child(
                                                column()
                                                    .id(("sec-body", sec_idx))
                                                    .flex_1()
                                                    .min_h_0()
                                                    .overflow_y_scroll()
                                                    .children(items),
                                            )
                                            .when(!is_last_open, |s| {
                                                s.child(
                                                    gpui::div()
                                                        .id(("sec-resize", sec_idx))
                                                        .h(px(3.))
                                                        .w_full()
                                                        .flex_shrink_0()
                                                        .cursor_ns_resize()
                                                        .hover(|st| st.bg(rgb(0x4c9be8)))
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                                app.sidebar_resize_next_initial = next_initial;
                                                                app.resizing = Some((
                                                                    ResizeTarget::SidebarSection(group, next_paired),
                                                                    f32::from(ev.position.y),
                                                                    sec_h,
                                                                ));
                                                                cx.notify();
                                                            }),
                                                        ),
                                                )
                                            })
                                    })
                            }),
                    )
            })
    }

    fn history(&self, cx: &Context<Self>) -> Div {
        let wip = self.selected.is_none();
        let graph_cache = self
            .graph_cache
            .as_ref()
            .map(|(_, _, c)| c.clone())
            .unwrap_or_else(|| {
                let (rows, max_lanes) = compute_graph_lanes(&self.repo.commits);
                std::rc::Rc::new(GraphCache { rows, max_lanes })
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
        let row_h: f32 = m.graph_row_h;
        let node_sz: f32 = m.graph_node_size;
        let subject_font: f32 = m.commit_subject_font;
        let meta_font: f32 = m.commit_meta_font;
        let mid_y: f32 = row_h / 2.;
        let lane_x = move |lane: usize| 28. + lane.min(7) as f32 * lane_step;

        let show_ref = self.session.preferences.show_col_ref;
        let show_author = self.session.preferences.show_col_author;
        let show_date = self.session.preferences.show_col_date;
        let show_sha = self.session.preferences.show_col_sha;
        let visible_cols: Vec<crate::GraphColumn> =
            crate::normalized_graph_columns(&self.session.preferences.graph_col_order)
                .into_iter()
                .filter(|c| match c {
                    crate::GraphColumn::Ref => show_ref,
                    crate::GraphColumn::Graph | crate::GraphColumn::Message => true,
                    crate::GraphColumn::Author => show_author,
                    crate::GraphColumn::Date => show_date,
                    crate::GraphColumn::Sha => show_sha,
                })
                .collect();
        let msg_pos = visible_cols
            .iter()
            .position(|&c| c == crate::GraphColumn::Message)
            .unwrap_or(0);
        let col_width = move |col: crate::GraphColumn| -> f32 {
            match col {
                crate::GraphColumn::Ref => ref_w,
                crate::GraphColumn::Graph => graph_w,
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
            .text_size(px(11.))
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
                .child(col.header_label());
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
            .min_h(px(20.))
            .px_2()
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
                let x0 = lane_x(0);
                for slot_idx in range {
                    let Some(&item) = visible_items.get(slot_idx) else {
                        continue;
                    };
                    match item {
                        GraphListItem::Wip => {
                            let has_below_wip =
                                !app.repo.commits.is_empty() || !app.repo.stashes.is_empty();
                            let wip_graph = row()
                                .relative()
                                .w(px(graph_w + 3.))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .when(has_below_wip, |r| {
                                    r.child(
                                        div()
                                            .absolute()
                                            .left(px(x0 - 1.))
                                            .top(px(mid_y))
                                            .bottom_0()
                                            .w(px(2.))
                                            .bg(rgb(TEAL)),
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
                                .id("wip")
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .pl_3()
                                .border_l_1()
                                .border_color(rgb(0x282d36))
                                .cursor_pointer()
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
                                )
                                .child(
                                    label("// WIP", MUTED)
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_sm()
                                        .bg(rgb(0x202630))
                                        .border_1()
                                        .border_color(rgb(0x323a48))
                                        .font_family("Menlo")
                                        .text_size(px(11.)),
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
                                                .text_size(px(12.)),
                                        )
                                    })
                                    .when(added > 0, |r| {
                                        r.child(
                                            label(format!("+ {added}"), GREEN)
                                                .text_size(px(12.)),
                                        )
                                    })
                                    .when(modified > 0, |r| {
                                        r.child(
                                            label(format!("✎ {modified}"), 0xe0b25c)
                                                .text_size(px(12.)),
                                        )
                                    })
                                    .when(deleted > 0, |r| {
                                        r.child(
                                            label(format!("− {deleted}"), 0xe87b7b)
                                                .text_size(px(12.)),
                                        )
                                    })
                                    .when(renamed > 0, |r| {
                                        r.child(
                                            label(format!("→ {renamed}"), TEAL)
                                                .text_size(px(12.)),
                                        )
                                    })
                                    .when(app.repo.non_utf8_changes > 0, |r| {
                                        r.child(
                                            label(
                                                format!("⚠ {} hidden", app.repo.non_utf8_changes),
                                                0xf2c97d,
                                            )
                                            .text_size(px(12.)),
                                        )
                                    })
                                });
                            let mut wip_graph_opt = Some(wip_graph);
                            let mut wip_msg_opt = Some(wip_msg);
                            let mut wip_row = row()
                                .h(px(row_h))
                                .w_full()
                                .flex_shrink_0()
                                .bg(rgb(if wip { SELECTED } else { BACKGROUND }))
                                .hover(|s| s.bg(rgb(if wip { SELECTED } else { 0x242a35 })));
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
                                        .text_size(px(11.5))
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
                                        .h(px(22.))
                                        .px_2p5()
                                        .text_size(px(11.))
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
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(x0 - 1.))
                                            .top_0()
                                            .bottom_0()
                                            .w(px(2.))
                                            .bg(rgb(TEAL)),
                                    )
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

                            let (mut ref_pills, is_head_commit) = parse_ref_pills(&commit.refs);
                            if app.hide_tags_in_graph {
                                ref_pills.retain(|p| p.kind != RefPillKind::Tag);
                            }
                            let extra_refs = ref_pills.len().saturating_sub(2);
                            let has_refs = !ref_pills.is_empty();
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
                                let has_top =
                                    (!handled_by_incoming && before_occ) || (index == 0 && i == lane);
                                let has_bot = !starts_from_outgoing && after_occ;
                                if has_top || has_bot {
                                    straight_rails.push((
                                        lane_x(i),
                                        has_top,
                                        has_bot,
                                        if index == 0 && i == lane && !before_occ {
                                            TEAL
                                        } else {
                                            lane_color(i)
                                        },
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
                                        const KAPPA: f32 = 0.55228475;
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
                                                    rgb(node_color).into()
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
                            let avatar_seed = if !commit.author_email.is_empty() {
                                commit.author_email.as_str()
                            } else {
                                commit.author.as_str()
                            };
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
                                .child(identicon_avatar(avatar_seed, (node_sz - 4.).max(8.), true))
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
                        let mut ref_cell_opt = Some(
                            row()
                                .w(px(ref_w + 3.))
                                .flex_shrink_0()
                                .pl_2()
                                .gap_1()
                                .overflow_hidden()
                                .when(has_refs, |cell| {
                                    cell.children(ref_pills.into_iter().take(2).enumerate().map(
                                        |(pill_idx, pill)| {
                                            let kind = pill.kind;
                                            let name = pill.name;
                                            let (bg, fg, prefix) = match kind {
                                                RefPillKind::Head => (0x245f6c, 0xf4ffff, "✓ "),
                                                RefPillKind::Tag => (0x5c4820, 0xffe39e, ""),
                                                RefPillKind::Branch => (0x2b3b52, 0xd0e2ff, ""),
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
                                            let name_rclick = name.clone();
                                            let name_dbl = name.clone();
                                            row()
                                                .id(("ref-pill", index * 4 + pill_idx))
                                                .flex_shrink_0()
                                                .gap(px(3.))
                                                .bg(rgb(bg))
                                                .border_1()
                                                .border_color(rgb(if is_head_commit && kind == RefPillKind::Head {
                                                    TEAL
                                                } else {
                                                    bg
                                                }))
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .text_size(px(11.))
                                                .cursor_pointer()
                                                .when(kind == RefPillKind::Tag, |p| {
                                                    p.child(icons::icon("icons/tag.svg", 10., fg))
                                                })
                                                .child(
                                                    label(
                                                        format!(
                                                            "{prefix}{name}{}",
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
                                                .flex_shrink_0()
                                                .px_1()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .bg(rgb(0x2b3446))
                                                .border_1()
                                                .border_color(rgb(0x414d63))
                                                .text_size(px(10.5)),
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
                                            .text_size(px(11.))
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
                                        .whitespace_nowrap(),
                                )
                                .when(!body_preview.is_empty(), |r| {
                                    r.child(
                                        label(body_preview, MUTED)
                                            .text_size(px(meta_font * app.zoom_scale()))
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
                                            .font_family("Menlo")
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
            .when(self.commit_search_open, |col| {
                col.child(
                    row()
                        .h(px(34.))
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
                            .text_size(px(11.)),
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
            .when_some(self.solo_branch.as_ref().map(|(b, _)| b.clone()), |col, solo_name| {
                col.child(
                    row()
                        .h(px(30.))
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
                            .text_size(px(11.)),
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
                        .h(px(30.))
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
                            .text_size(px(11.)),
                            false,
                        )),
                )
            })
            .child(title)
            .when(self.graph_columns_open, |col| {
                col.child(
                    row()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_3()
                        .bg(rgb(HEADER))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(11.))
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
                        .child(spacer())
                        .child(label("Drag headers to reorder", MUTED).text_size(px(10.5)))
                        .child(outlined(
                            simple("reset-graph-cols", "Reset Layout", cx, |app| {
                                app.session.preferences.graph_col_order =
                                    crate::default_graph_col_order();
                                app.session.preferences.ref_col_width = 156.0;
                                app.session.preferences.graph_col_width = 0.0;
                                app.session.preferences.author_col_width = 120.0;
                                app.session.preferences.date_col_width = 136.0;
                                app.session.preferences.sha_col_width = 72.0;
                                app.save();
                            })
                            .text_size(px(10.5)),
                            false,
                        )),
                )
            })
            .child(history)
            .when(self.terminal_open, |col| col.child(self.terminal_panel(cx)))
    }

    fn path_controls(&self, cx: &Context<Self>) -> Div {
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

    fn tree_indent_guides(depth: usize) -> impl IntoIterator<Item = Div> {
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

    fn tree_folder_row(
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
        cx: &Context<Self>,
    ) -> Div {
        let toggle_key = key.clone();
        let action_path = full_path.clone();
        row()
            .h(px(26.))
            .w_full()
            .flex_shrink_0()
            .pr_1()
            .rounded_sm()
            .hover(|s| s.bg(rgb(0x2b313e)))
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
                        .text_size(px(12.))
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    label(file_count.to_string(), MUTED)
                        .text_size(px(10.5))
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

    fn inspector(&self, cx: &Context<Self>, width: Pixels) -> Div {
        let panel = column()
            .w(width)
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL));
        let inspected: Option<(Option<&str>, &git::Commit)> = if let Some(index) = self.selected {
            Some((None, &self.repo.commits[index]))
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
                            "{} file changes in working directory",
                            self.repo.change_count()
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
                                .child(label(format!("Comparing {other_short} ↔ {short}"), TEAL).text_size(px(12.)))
                                .child(spacer())
                                .child(outlined(
                                    simple("clear-compare", "Clear", cx, |app| {
                                        if let Some(sel) = app.selected {
                                            app.select_commit(sel);
                                        }
                                    })
                                    .text_size(px(11.)),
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
                        .when(!commit.sig_status.is_empty() && commit.sig_status != "N", |hdr| {
                            let (badge_text, bg, fg) = match commit.sig_status.as_str() {
                                "G" => ("✓ Verified", 0x264b39, 0x9ef0b5),
                                "U" => ("✓ Signed", 0x3b4834, 0xd8f0b5),
                                "B" | "R" => ("✗ Invalid Sig", 0x572b30, 0xfa9f99),
                                _ => ("Signed", 0x4b4228, 0xf0d68a),
                            };
                            let text = if commit.signer.trim().is_empty() {
                                badge_text.to_string()
                            } else {
                                format!("{badge_text} · {}", commit.signer.trim())
                            };
                            hdr.child(
                                label(text, fg)
                                    .bg(rgb(bg))
                                    .px_2()
                                    .ml_2()
                                    .rounded_sm()
                                    .text_size(px(10.5))
                                    .truncate(),
                            )
                        })
                        .child(spacer())
                        .when_some(stash_ref_owned.clone(), |hdr, sref| {
                            let s_apply = sref.clone();
                            let s_pop = sref.clone();
                            let s_drop = sref.clone();
                            hdr.child(simple("insp-stash-apply", "Apply", cx, move |app| {
                                app.action("Apply stash", &["stash", "apply", &s_apply]);
                            }))
                            .child(simple("insp-stash-pop", "Pop", cx, move |app| {
                                app.action("Pop stash", &["stash", "pop", &s_pop]);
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
                                .text_size(px(11.)),
                            )
                            .child(
                                button("copy-msg", "Copy Msg", cx, move |app, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(full_msg.clone()));
                                    app.notice = "Commit message copied".into();
                                    app.error = false;
                                })
                                .px_1()
                                .text_size(px(11.)),
                            )
                            .child(outlined(
                                button(
                                    "explain-commit-ai",
                                    if self.ai_busy { "✦ …" } else { "✦ Explain" },
                                    cx,
                                    |app, _, cx| app.explain_commit_ai(cx),
                                )
                                .px_1p5()
                                .text_size(px(11.))
                                .text_color(rgb(0xc4b5fd)),
                                false,
                            ))
                            .child(
                                row()
                                    .id("commit-actions")
                                    .px_1p5()
                                    .min_h(px(24.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x414a5c)))
                                    .text_size(px(11.))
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
                        .when(!commit.refs.is_empty(), |details| {
                            let (pills, _) = parse_ref_pills(&commit.refs);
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
                                            row()
                                                .gap_1()
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded_sm()
                                                .bg(rgb(bg))
                                                .child(icons::icon(
                                                    if pill.kind == RefPillKind::Tag {
                                                        "icons/tag.svg"
                                                    } else {
                                                        "icons/branch.svg"
                                                    },
                                                    10.,
                                                    fg,
                                                ))
                                                .child(
                                                    label(pill.name, fg)
                                                        .text_size(px(11.))
                                                        .whitespace_nowrap(),
                                                )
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
                                                .text_size(px(12.)),
                                        ),
                                )
                                .when(commit.parents.len() == 1, |r| {
                                    let pid = commit.parents[0].clone();
                                    let pshort: String = pid.chars().take(6).collect();
                                    r.child(
                                        row()
                                            .gap_1()
                                            .child(label("parent:", MUTED).text_size(px(11.5)))
                                            .child(
                                                simple("commit-parent-inline", pshort, cx, move |app| {
                                                    app.select_parent(&pid);
                                                })
                                                .px_1()
                                                .text_size(px(11.5))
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
                                                    .text_size(px(12.)),
                                                ),
                                        ),
                                )
                            },
                        )
                        .when(!git::parse_coauthors(&commit.body).is_empty(), |details| {
                            let coauthors = git::parse_coauthors(&commit.body).join(", ");
                            details.child(
                                label(format!("Co-authored by {coauthors}"), MUTED)
                                    .text_size(px(11.)),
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
                                    r.child(label(format!("+ {added} added"), GREEN).text_size(px(12.)))
                                })
                                .when(modified > 0, |r| {
                                    r.child(label(format!("✎ {modified} modified"), 0xe0b25c).text_size(px(12.)))
                                })
                                .when(deleted > 0, |r| {
                                    r.child(label(format!("− {deleted} deleted"), 0xe87b7b).text_size(px(12.)))
                                })
                                .when(renamed > 0, |r| {
                                    r.child(label(format!("→ {renamed} renamed"), TEAL).text_size(px(12.)))
                                })
                                .when(
                                    added == 0 && modified == 0 && deleted == 0 && renamed == 0,
                                    |r| r.child(label("0 changed files", MUTED).text_size(px(12.))),
                                )
                                .when(total_ins > 0 || total_del > 0, |r| {
                                    r.child(
                                        row()
                                            .gap_1p5()
                                            .font_family("Menlo")
                                            .text_size(px(11.))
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
                .child(
                    column()
                        .id("commit-files")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .pt_2()
                        .children({
                            let mut items: Vec<gpui::AnyElement> = Vec::new();
                            if self.tree_view {
                                let path_refs: Vec<&str> =
                                    visible_paths.iter().map(|p| p.as_str()).collect();
                                let tree_rows = flatten_file_tree(
                                    &path_refs,
                                    "commit",
                                    &self.collapsed_tree_folders,
                                    self.reverse_file_order,
                                );
                                for (row_idx, trow) in tree_rows.into_iter().enumerate() {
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
                                                self.tree_folder_row(
                                                    "commit-tree-dir",
                                                    row_idx,
                                                    key,
                                                    full_path,
                                                    folder_label,
                                                    depth,
                                                    file_count,
                                                    collapsed,
                                                    None,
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
                                            let selected = self.file == path;
                                            let target = path.clone();
                                            let ctx_target = path.clone();
                                            let ctx_sha = commit.id.clone();
                                            let status_opt = self
                                                .commit_file_statuses
                                                .get(&path)
                                                .copied()
                                                .or_else(|| {
                                                    self.commit_files
                                                        .binary_search(&path)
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
                                            items.push(
                                                row()
                                                    .h(px(28.))
                                                    .w_full()
                                                    .flex_shrink_0()
                                                    .children(Self::tree_indent_guides(depth))
                                                    .child(
                                                        simple(("commit-file", orig_index), "", cx, move |app| {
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
                                                        .child(
                                                            label(name, TEXT)
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate(),
                                                        )
                                                        .when_some(
                                                            self.commit_file_stats
                                                                .get(&path)
                                                                .copied()
                                                                .filter(|&(ins, del)| ins > 0 || del > 0),
                                                            |item, (ins, del)| {
                                                                item.child(
                                                                    row()
                                                                        .flex_none()
                                                                        .gap_1()
                                                                        .font_family("Menlo")
                                                                        .text_size(px(10.5))
                                                                        .when(ins > 0, |s| {
                                                                            s.child(label(format!("+{ins}"), GREEN))
                                                                        })
                                                                        .when(del > 0, |s| {
                                                                            s.child(label(format!("−{del}"), 0xe87b7b))
                                                                        }),
                                                                )
                                                            },
                                                        ),
                                                    )
                                                    .into_any_element(),
                                            );
                                        }
                                    }
                                }
                            } else {
                                for (index, path) in visible_paths.into_iter().enumerate() {
                                    let selected = self.file == *path;
                                    let target = path.clone();
                                    let ctx_target = path.clone();
                                    let ctx_sha = commit.id.clone();
                                    let status_opt = self.commit_file_statuses.get(path).copied().or_else(|| {
                                        self.commit_files.binary_search(path).ok().map(|_| 'M')
                                    });
                                    let (badge, badge_color) = match status_opt {
                                        Some('A') => ("+", GREEN),
                                        Some('D') => ("−", 0xe87b7b),
                                        Some('R') | Some('C') => ("→", TEAL),
                                        Some(_) => ("✎", 0xe0b25c),
                                        None => (" ", MUTED),
                                    };
                                    items.push(
                                        simple(("commit-file", index), "", cx, move |app| {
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
                                        .h(px(30.))
                                        .gap_2()
                                        .when(selected, |item| item.bg(rgb(SELECTED)))
                                        .child(label(badge, badge_color).w(px(14.)).flex_none())
                                        .child({
                                            if let Some((dir, name)) = path.rsplit_once('/') {
                                                row()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(label(format!("{dir}/"), MUTED))
                                                    .child(label(name.to_string(), TEXT))
                                            } else {
                                                row()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(label(path.clone(), TEXT))
                                            }
                                        })
                                        .when_some(
                                            self.commit_file_stats
                                                .get(path)
                                                .copied()
                                                .filter(|&(ins, del)| ins > 0 || del > 0),
                                            |item, (ins, del)| {
                                                item.child(
                                                    row()
                                                        .flex_none()
                                                        .gap_1()
                                                        .font_family("Menlo")
                                                        .text_size(px(10.5))
                                                        .when(ins > 0, |s| {
                                                            s.child(label(format!("+{ins}"), GREEN))
                                                        })
                                                        .when(del > 0, |s| {
                                                            s.child(label(format!("−{del}"), 0xe87b7b))
                                                        }),
                                                )
                                            },
                                        )
                                        .into_any_element(),
                                    );
                                }
                            }
                            items
                        }),
                );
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
                            outlined(
                                simple("discard-all", "", cx, |app| {
                                    app.dialog("Discard all changes", "");
                                })
                                .child(icons::icon("icons/trash.svg", 14., 0xe87b7b)),
                                false,
                            ),
                        )
                    })
                    .child(spacer())
                    .child(format!("{} file changes on", self.repo.change_count()))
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
                                "{} changed path(s) contain invalid UTF-8 and are hidden.",
                                self.repo.non_utf8_changes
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
                        .child(label("⚠ You are in a detached HEAD state", 0xf2c97d).text_size(px(11.5)))
                        .child(spacer())
                        .child(outlined(
                            simple("detached-create-branch", "Create branch", cx, |app| {
                                app.dialog("Create branch", "");
                            })
                            .text_size(px(11.))
                            .text_color(rgb(0xf2c97d)),
                            false,
                        )),
                )
            })
            .when_some(self.repo.pending_operation, |panel, operation| {
                let idle = self.task.is_none();
                let conflicted = self.repo.has_conflicts();
                let name = operation.name();
                panel.child(
                    column()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .child(label(format!("{name} in progress"), MUTED))
                        .when(conflicted, |notice| {
                            notice.child(label("Resolve and stage conflicts to continue", MUTED))
                        })
                        .when(idle, |notice| {
                            notice.child(
                                row()
                                    .gap_2()
                                    .when(!conflicted, |buttons| {
                                        buttons.child(simple("continue-operation", "Continue", cx, move |app| {
                                            app.action(
                                                &format!("Continue {name}"),
                                                &["-c", "core.editor=true", operation.command(), "--continue"],
                                            );
                                        }))
                                    })
                                    .when(operation.can_skip(), |buttons| {
                                        buttons.child(simple("skip-operation", "Skip commit", cx, |app| {
                                            app.dialog("Skip commit", "Skip the current commit and discard any changes made while resolving it?");
                                        }))
                                    })
                                    .child(simple("abort-operation", "Abort", cx, move |app| {
                                        app.dialog("Abort operation", &format!("Abort {name} and discard any changes made while resolving conflicts?"));
                                    })),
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
                    .min_h_0()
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
                        let conflicts: Vec<_> = self.repo.files.iter()
                            .filter(|file| file.is_conflicted())
                            .collect();
                        panel.child(
                            column()
                                .flex_shrink_0()
                                .child(
                                    row()
                                        .h(px(self.session.preferences.ui_metrics.section_header_h))
                                        .border_b_1()
                                        .border_color(rgb(BORDER))
                                        .child(label(
                                            format!("Conflicted Files ({})", conflicts.len() + self.repo.non_utf8_conflicts),
                                            0xf59e0b,
                                        )),
                                )
                                .child(
                                    column()
                                        .id("conflicted-files")
                                        .max_h(px(112.))
                                        .overflow_y_scroll()
                                        .children(conflicts.into_iter().enumerate().map(|(index, file)| {
                                            let path = file.path.clone();
                                            let ours_path = path.clone();
                                            let theirs_path = path.clone();
                                            let external_path = path.clone();
                                            row()
                                                .flex_shrink_0()
                                                .gap_1()
                                                .h(px(self.session.preferences.ui_metrics.file_row_h))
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
                                                .child(simple(("conflict-ours", index), "Ours", cx, move |app| {
                                                    app.resolve_conflict_side(&ours_path, false);
                                                }).flex_shrink_0().text_size(px(10.5)))
                                                .child(simple(("conflict-theirs", index), "Theirs", cx, move |app| {
                                                    app.resolve_conflict_side(&theirs_path, true);
                                                }).flex_shrink_0().text_size(px(10.5)))
                                                .child(simple(("external-conflict", index), "External", cx, move |app| {
                                                    app.external_merge(&external_path);
                                                }).flex_shrink_0().text_size(px(10.5)))
                                        }))
                                        .when(self.repo.non_utf8_conflicts > 0, |list| {
                                            list.child(label("Use the terminal for paths with invalid UTF-8.", MUTED))
                                        }),
                                ),
                        )
                    })
                    .children([false, true].into_iter().map(|staged| {
                        let file_q = self.file_filter.trim().to_lowercase();
                        let mut files: Vec<_> = self
                            .repo
                            .files
                            .iter()
                            .filter(|file| {
                                let in_group = if staged {
                                    file.is_staged()
                                } else {
                                    file.is_unstaged()
                                };
                                in_group
                                    && (file_q.is_empty()
                                        || file.path.to_lowercase().contains(&file_q))
                            })
                            .collect();
                        if self.reverse_file_order {
                            files.reverse();
                        }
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
                        let has_files = !files.is_empty();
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
                                            format!("{group} Files ({})", files.len()),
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
                                sec.child(
                                    column()
                                        .id(("file-group", staged as usize))
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .children({
                                            let render_wip_file = |index: usize,
                                                                   file: &git::File,
                                                                   display_name: String,
                                                                   depth: usize| {
                                                let target = file.path.clone();
                                                let stage_target = target.clone();
                                                let hover_target = target.clone();
                                                let ctx_target = target.clone();
                                                let is_untracked = file.index == '?';
                                                let is_hovered = matches!(
                                                    &self.hovered_wip_file,
                                                    Some((s, p)) if *s == staged && p == &target
                                                );
                                                let is_selected = self.file == target && self.staged_diff == staged;
                                                let change = if staged { file.index } else { file.work };
                                                let (glyph, glyph_color) = match change {
                                                    '?' | 'A' => ("+", GREEN),
                                                    'D' => ("−", 0xe87b7b),
                                                    'U' => ("!", 0xf59e0b),
                                                    _ => ("✎", 0xe0b25c),
                                                };
                                                row()
                                                    .id((
                                                        if staged { "wip-s-row" } else { "wip-u-row" },
                                                        index,
                                                    ))
                                                    .h(px(self.session.preferences.ui_metrics.file_row_h))
                                                    .w_full()
                                                    .flex_shrink_0()
                                                    .rounded_sm()
                                                    .when(is_selected, |r| r.bg(rgb(0x2e3b56)))
                                                    .when(!is_selected, |r| {
                                                        r.hover(|s| s.bg(rgb(0x2b3342)))
                                                    })
                                                    .children(Self::tree_indent_guides(depth))
                                                    .on_hover(cx.listener(
                                                        move |app, hovered: &bool, _, cx| {
                                                            if *hovered {
                                                                app.hovered_wip_file = Some((
                                                                    staged,
                                                                    hover_target.clone(),
                                                                ));
                                                                cx.notify();
                                                            } else if matches!(
                                                                &app.hovered_wip_file,
                                                                Some((s, p)) if *s == staged && p == &hover_target
                                                            ) {
                                                                app.hovered_wip_file = None;
                                                                cx.notify();
                                                            }
                                                        },
                                                    ))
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
                                                                                    .text_size(px(10.))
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
                                                                                    .text_size(px(10.))
                                                                                    .px_1()
                                                                                    .rounded_sm()
                                                                                    .bg(rgb(0x232934)),
                                                                            )
                                                                        })
                                                                }
                                                            }),
                                                    )
                                                    .when(is_hovered, |r| {
                                                        r.child(
                                                            row()
                                                                .id((
                                                                    if staged {
                                                                        "unstage"
                                                                    } else {
                                                                        "stage"
                                                                    },
                                                                    index,
                                                                ))
                                                                .h(px(20.))
                                                                .px_2()
                                                                .mr_1()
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
                                                                .text_size(px(10.5))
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
                                                                        app.hovered_wip_file = None;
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
                                                    })
                                                    .into_any_element()
                                            };
                                            let mut out: Vec<gpui::AnyElement> = Vec::new();
                                            if self.tree_view {
                                                let path_refs: Vec<&str> =
                                                    files.iter().map(|f| f.path.as_str()).collect();
                                                let scope = if staged { "wip-s" } else { "wip-u" };
                                                let dir_prefix = if staged {
                                                    "wip-s-tree-dir"
                                                } else {
                                                    "wip-u-tree-dir"
                                                };
                                                let tree_rows = flatten_file_tree(
                                                    &path_refs,
                                                    scope,
                                                    &self.collapsed_tree_folders,
                                                    self.reverse_file_order,
                                                );
                                                for (row_idx, trow) in tree_rows.into_iter().enumerate() {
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
                                                                self.tree_folder_row(
                                                                    dir_prefix,
                                                                    row_idx,
                                                                    key,
                                                                    full_path,
                                                                    folder_label,
                                                                    depth,
                                                                    file_count,
                                                                    collapsed,
                                                                    Some(staged),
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
                                                            if let Some(file) = files.get(orig_index) {
                                                                out.push(render_wip_file(
                                                                    orig_index,
                                                                    file,
                                                                    name,
                                                                    depth,
                                                                ));
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                for (index, file) in files.iter().enumerate() {
                                                    out.push(render_wip_file(
                                                        index,
                                                        file,
                                                        file.path.clone(),
                                                        0,
                                                    ));
                                                }
                                            }
                                            out
                                        }),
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
                                sec.child(
                                    column()
                                        .id("ignored-files-list")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .children({
                                            let render_ignored_row = |index: usize,
                                                                      full_path: &str,
                                                                      display_name: String,
                                                                      depth: usize| {
                                                let is_dir = full_path.ends_with('/');
                                                let target = full_path.to_string();
                                                let ctx_target = target.clone();
                                                row()
                                                    .h(px(self.session.preferences.ui_metrics.file_row_h))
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
                                            let mut out: Vec<gpui::AnyElement> = Vec::new();
                                            if self.tree_view {
                                                let cleaned: Vec<String> = ignored
                                                    .iter()
                                                    .map(|p| {
                                                        p.trim_end_matches('/').to_string()
                                                    })
                                                    .collect();
                                                let path_refs: Vec<&str> = cleaned
                                                    .iter()
                                                    .map(|s| s.as_str())
                                                    .collect();
                                                let tree_rows = flatten_file_tree(
                                                    &path_refs,
                                                    "wip-i",
                                                    &self.collapsed_tree_folders,
                                                    self.reverse_file_order,
                                                );
                                                for (row_idx, trow) in
                                                    tree_rows.into_iter().enumerate()
                                                {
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
                                                                self.tree_folder_row(
                                                                    "wip-i-tree-dir",
                                                                    row_idx,
                                                                    key,
                                                                    full_path,
                                                                    folder_label,
                                                                    depth,
                                                                    file_count,
                                                                    collapsed,
                                                                    None,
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
                                                            if let Some(orig) =
                                                                ignored.get(orig_index)
                                                            {
                                                                let display =
                                                                    if orig.ends_with('/') {
                                                                        format!("{name}/")
                                                                    } else {
                                                                        name
                                                                    };
                                                                out.push(render_ignored_row(
                                                                    orig_index, orig, display,
                                                                    depth,
                                                                ));
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                for (index, p) in ignored.iter().enumerate() {
                                                    out.push(render_ignored_row(
                                                        index,
                                                        p,
                                                        (*p).clone(),
                                                        0,
                                                    ));
                                                }
                                            }
                                            out
                                        }),
                                )
                            }),
                        )
                    }),
            )
            .child({
                let commit_box_h = self
                    .session
                    .preferences
                    .commit_box_height
                    .clamp(88.0, 360.0);
                column()
                    .px_3()
                    .pb_3()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("resize-commit-box")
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
                            .h(px(34.))
                            .gap_1()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(
                                simple("tab-commit-box", "", cx, |app| {
                                    app.stash_tab_active = false;
                                })
                                .h_full()
                                .px_2()
                                .gap_1p5()
                                .rounded_t_sm()
                                .bg(rgb(if !self.stash_tab_active { BACKGROUND } else { PANEL }))
                                .border_b_2()
                                .border_color(rgb(if !self.stash_tab_active { TEAL } else { PANEL }))
                                .child(icons::icon(
                                    "icons/commit.svg",
                                    14.,
                                    if !self.stash_tab_active { TEXT } else { MUTED },
                                ))
                                .child(label(
                                    "Commit",
                                    if !self.stash_tab_active { TEXT } else { MUTED },
                                )),
                            )
                            .child(
                                simple("tab-stash-box", "", cx, |app| {
                                    app.stash_tab_active = true;
                                })
                                .h_full()
                                .px_2()
                                .gap_1p5()
                                .rounded_t_sm()
                                .bg(rgb(if self.stash_tab_active { BACKGROUND } else { PANEL }))
                                .border_b_2()
                                .border_color(rgb(if self.stash_tab_active { TEAL } else { PANEL }))
                                .child(icons::icon(
                                    "icons/stash.svg",
                                    13.,
                                    if self.stash_tab_active { TEXT } else { MUTED },
                                ))
                                .child(label(
                                    "Stash",
                                    if self.stash_tab_active { TEXT } else { MUTED },
                                )),
                            ),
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
                                            .text_size(px(12.))
                                            .text_color(rgb(0xc4b5fd)),
                                            false,
                                        )),
                                )
                        })
                        .child(outlined(
                            simple(
                                "inline-stash-submit",
                                if has_changes {
                                    "Stash Changes"
                                } else {
                                    "No changes to stash"
                                },
                                cx,
                                |app| {
                                    if !app.real() || app.repo.change_count() == 0 {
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
                            .h(px(39.))
                            .text_color(rgb(if has_changes { TEAL } else { MUTED })),
                            has_changes,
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
                                            .text_size(px(11.5))
                                            .font_family("Menlo"),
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
                                        .text_size(px(12.))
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
                                simple(
                                    "toggle-commit-opts",
                                    "",
                                    cx,
                                    |app| app.commit_options_open = !app.commit_options_open,
                                )
                                .px_0()
                                .gap_1()
                                .text_size(px(12.))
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
                            .when(self.commit_options_open, |opts| {
                                opts.child(
                                    checkbox(
                                        "opt-no-verify",
                                        self.commit_no_verify,
                                        "Bypass Git hooks (--no-verify)",
                                        cx,
                                        |app| app.commit_no_verify = !app.commit_no_verify,
                                    )
                                    .text_size(px(12.)),
                                )
                                .child(
                                    checkbox(
                                        "opt-signoff",
                                        self.commit_signoff,
                                        "Add Signed-off-by (--signoff)",
                                        cx,
                                        |app| app.commit_signoff = !app.commit_signoff,
                                    )
                                    .text_size(px(12.)),
                                )
                                .child(
                                    checkbox(
                                        "opt-no-gpg",
                                        self.commit_no_gpg_sign,
                                        "Skip GPG signing (--no-gpg-sign)",
                                        cx,
                                        |app| app.commit_no_gpg_sign = !app.commit_no_gpg_sign,
                                    )
                                    .text_size(px(12.)),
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
                                            .text_size(px(11.)),
                                            false,
                                        ),
                                    )
                                })
                            }),
                    )
                    .child({
                        let has_unstaged =
                            self.real() && staged_count == 0 && !self.repo.has_conflicts()
                                && self.repo.files.iter().any(git::File::is_unstaged);
                        let submit_label = if self.draft_before_amend.is_some() {
                            "Amend previous commit".to_owned()
                        } else if staged_count > 0 {
                            format!(
                                "Commit {staged_count} staged file{}",
                                if staged_count == 1 { "" } else { "s" }
                            )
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
                                    } else if app.real() && !app.repo.has_conflicts() && app.repo.files.iter().any(git::File::is_unstaged) {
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
            })
    }

    pub(super) fn can_commit(&self) -> bool {
        self.real()
            && self.task.is_none()
            && self.repo.pending_operation.is_none()
            && !self.repo.has_conflicts()
            && !self.summary.trim().is_empty()
            && (self.draft_before_amend.is_some() || self.repo.files.iter().any(git::File::is_staged))
    }

    pub(crate) fn save_commit_archive(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected.filter(|_| self.real()) else {
            return;
        };
        let revision = self.repo.commits[index].id.clone();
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
                            git::run(
                                &root,
                                &[
                                    "archive",
                                    "--format=zip",
                                    "--output",
                                    &dest,
                                    "--end-of-options",
                                    &revision,
                                    "--",
                                ],
                            )?;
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
        let Some(index) = self.selected.filter(|_| self.real()) else {
            return;
        };
        let revision = self.repo.commits[index].id.clone();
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
                            std::fs::write(&path, patch).map_err(|error| error.to_string())?;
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
                            std::fs::write(&path, patch).map_err(|error| error.to_string())?;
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

    fn comparison(&self, cx: &Context<Self>) -> Div {
        let data = self.comparison_data.as_ref().expect("prepared comparison");
        let layout = self.session.diff_layout;
        let _revision = self
            .selected
            .map(|index| self.repo.commits[index].id.as_str())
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
                            #[cfg(target_os = "macos")]
                            {
                                let ed = app.session.preferences.external_editor.trim();
                                let mut cmd = std::process::Command::new("open");
                                if !ed.is_empty() && ed != "Default" {
                                    cmd.args(["-a", ed]);
                                }
                                if let Err(error) = cmd.arg(&edit_path).spawn() {
                                    app.notice = error.to_string();
                                    app.error = true;
                                }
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
                        let mut args = vec!["--literal-pathspecs", "difftool", "--no-prompt"];
                        if let Some(tool) = crate::git_difftool_name(chosen) {
                            args.extend(["--tool", tool]);
                        }
                        if app.staged_diff {
                            args.push("--cached");
                        }
                        let path = app.file.clone();
                        args.extend(["--", &path]);
                        app.action("External diff", &args);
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
                bar.child(label(text, MUTED).text_size(px(11.)).px_1())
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
                        .then(|| app.load_file_diff(true));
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
            .font_family("Menlo")
            .text_size(px(code_font));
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
                    gpui::uniform_list(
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
                    .font_family("Menlo")
                    .text_size(px(code_font))
                    .into_any_element()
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
                gpui::uniform_list(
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
                .font_family("Menlo")
                .text_size(px(code_font))
                .into_any_element()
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
                        .child(label(bin.kind, TEXT).text_size(px(15.)))
                        .child(label(bin.path.clone(), MUTED).text_size(px(12.)))
                        .child(
                            label(size_summary, TEAL)
                                .font_family("Menlo")
                                .text_size(px(12.)),
                        )
                        .when_some(
                            (!both_previews).then_some(bin.new_dims.or(bin.old_dims)).flatten(),
                            |card, (w, h)| {
                                card.child(
                                    label(format!("{w} × {h} px"), MUTED)
                                        .font_family("Menlo")
                                        .text_size(px(11.)),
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
                                            .child(label(old_label.clone(), 0xe87b7b).text_size(px(11.)))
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
                                            .child(label(new_label.clone(), GREEN).text_size(px(11.)))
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
                                        if let Err(err) = std::process::Command::new("open").arg(&full).spawn() {
                                            app.notice = format!("Could not open file: {err}");
                                            app.error = true;
                                        }
                                    }),
                                    false,
                                ))
                                .child(outlined(
                                    simple("bin-show-finder", "Show in Finder", cx, move |app| {
                                        let full = std::path::Path::new(&app.repo.root).join(&bin_path_finder);
                                        if let Err(err) = std::process::Command::new("open")
                                            .args(["-R"])
                                            .arg(&full)
                                            .spawn()
                                        {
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
                            .text_size(px(15.)),
                        )
                        .child(
                            label(dir_display, TEAL)
                                .font_family("Menlo")
                                .text_size(px(12.5)),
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
                            .text_size(px(12.)),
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
                                        "Show in Finder",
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
                        .font_family("Menlo")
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
            let list_for_ruler = self.comparison_list.clone();
            let overview_ruler = div()
                .id("diff-overview-ruler")
                .relative()
                .w(px(16.))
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
                        let count = app.comparison_list.item_count() as f32;
                        let effective_rows = count.max(visible_rows).max(1.0);
                        let scale = ruler_h / effective_rows;
                        let max_top = (count - visible_rows).max(0.0);
                        let lens_rows = visible_rows.min(count.max(1.0));
                        let cur_off = app.comparison_list.logical_scroll_top();
                        let cur_top_f = cur_off.item_ix as f32
                            + (f32::from(cur_off.offset_in_item) / row_h).clamp(0.0, 1.0);
                        let cur_lens_top = top_y + cur_top_f * scale;
                        let cur_lens_bot = top_y + (cur_top_f + lens_rows) * scale;
                        let click_row = ((mouse_y - top_y) / scale).clamp(0.0, effective_rows);
                        // Allow a small 4px grab margin around the lens for very long files.
                        let grab_offset_rows =
                            if mouse_y >= cur_lens_top - 4.0 && mouse_y <= cur_lens_bot + 4.0 {
                                click_row - cur_top_f
                            } else {
                                let desired_top =
                                    (click_row - visible_rows * 0.5).clamp(0.0, max_top);
                                let item_ix = (desired_top.floor() as usize)
                                    .min(app.comparison_list.item_count().saturating_sub(1));
                                let offset_in_item = px((desired_top - item_ix as f32) * row_h);
                                app.comparison_list.scroll_to(gpui::ListOffset {
                                    item_ix,
                                    offset_in_item,
                                });
                                click_row - desired_top
                            };
                        app.dragging_diff_ruler = Some((top_y, bottom_y, grab_offset_rows));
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

                            // 1. Paint exact per-span change markers (never merged across unchanged lines).
                            for &(start_row, end_row, has_del, has_add) in spans.iter() {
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

                            // 2. Paint high-contrast visible range lens at exact 1:1 row scale (top = cur_top_f, bottom = cur_top_f + lens_rows).
                            let scale = h / effective_rows;
                            let lens_rows = if total_rows > 0 {
                                visible_rows_f.min(total_rows as f32)
                            } else {
                                visible_rows_f
                            };
                            let lens_top = (top + cur_top_f * scale).clamp(top, top + h);
                            let lens_bot =
                                (top + (cur_top_f + lens_rows) * scale).clamp(lens_top, top + h);
                            let lens_h = (lens_bot - lens_top).max(2.0);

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
                                                .text_size(px(12.))
                                                .overflow_hidden()
                                                .whitespace_nowrap(),
                                        )
                                        .child(
                                            label(entry.short_sha.clone(), MUTED)
                                                .flex_none()
                                                .font_family("Menlo")
                                                .text_size(px(11.)),
                                        ),
                                )
                                .child(
                                    label(
                                        format!("{} by {}", entry.date, entry.author),
                                        MUTED,
                                    )
                                    .text_size(px(11.))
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
        row()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        row()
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
                            .child(spacer())
                            .when(self.real(), |header| {
                                let is_wip_file = self.selected.is_none()
                                    && self.selected_stash.is_none()
                                    && self.file_history_state.is_none();
                                let staged_now = self.staged_diff;
                                let file_for_stage = self.file.clone();
                                header
                                    .when(is_wip_file, |hdr| {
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
                                                            app.action(
                                                                "Stage file",
                                                                &["add", "--", &file_for_stage],
                                                            );
                                                        }
                                                    },
                                                )
                                                .text_color(rgb(if staged_now {
                                                    0xe0b25c
                                                } else {
                                                    GREEN
                                                }))
                                            },
                                            false,
                                        ))
                                    })
                                    .child(button(
                                        "copy-file-path",
                                        "Copy Path",
                                        cx,
                                        |app, _, cx| {
                                            let path = std::path::Path::new(&app.repo.root)
                                                .join(&app.file);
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
                                                "Show in Finder",
                                                cx,
                                                |app, _, cx| {
                                                    let path = std::path::Path::new(&app.repo.root)
                                                        .join(&app.file);
                                                    cx.reveal_path(&path);
                                                },
                                            ))
                                        },
                                    )
                                    .when_some(self.selected, |header, index| {
                                        let rev = self.repo.commits[index].id.clone();
                                        let file_path = self.file.clone();
                                        header.child(outlined(
                                            simple(
                                                "restore-file-ver",
                                                "Restore Version",
                                                cx,
                                                move |app| {
                                                    app.dialog("Restore file version", &file_path);
                                                    if let Some(d) = &mut app.dialog {
                                                        d.extra = rev.clone();
                                                    }
                                                },
                                            )
                                            .text_size(px(11.)),
                                            false,
                                        ))
                                    })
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
                                    app.blame_lines = None;
                                }
                            })),
                    )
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
                                                    .text_size(px(11.)),
                                                )
                                                .child(outlined(
                                                    simple("diff-find-prev", "↑", cx, |app| {
                                                        app.jump_diff_search(false);
                                                    })
                                                    .text_size(px(11.)),
                                                    false,
                                                ))
                                                .child(outlined(
                                                    simple("diff-find-next", "↓", cx, |app| {
                                                        app.jump_diff_search(true);
                                                    })
                                                    .text_size(px(11.)),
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
                                                                    // Capture runs before the modal receives the wheel event.
                                                                    if app.modal_focus.is_focused(window) {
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

    fn comparison_row(&self, data: &ComparisonData, index: usize, cx: &Context<Self>) -> Div {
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
            let hunk = data.hunks.partition_point(|start| *start <= index) - 1;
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
                .when(hunk_stageable, |row| {
                    row.when(!reverse, |row| {
                        row.child(
                            simple(("discard-hunk", hunk), "Discard Hunk", cx, move |app| {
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
                            })
                            .h(px(btn_h))
                            .px_1p5()
                            .rounded(px(3.))
                            .bg(rgb(0xd9413d))
                            .hover(|s| s.bg(rgb(0xe6534f)))
                            .text_size(px(11. * z))
                            .text_color(rgb(0xffffff)),
                        )
                    })
                    .child(
                        simple(("index-hunk", hunk), action, cx, move |app| {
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
                        })
                        .h(px(btn_h))
                        .px_1p5()
                        .rounded(px(3.))
                        .bg(rgb(if reverse { 0xd9413d } else { 0x09944a }))
                        .hover(move |s| s.bg(rgb(if reverse { 0xe6534f } else { 0x10b35a })))
                        .text_size(px(11. * z))
                        .text_color(rgb(0xffffff)),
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
            row()
                .id(("diff-cell", index * 2 + usize::from(addition)))
                .relative()
                .h_full()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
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
                                        if layout == DiffLayout::Split {
                                            let primary = if sel_side { n_cell } else { o_cell };
                                            if let Some((num, _, true)) = primary {
                                                if let Some(&t) =
                                                    comp.changes.get(&(sel_side, *num))
                                                {
                                                    if !targets.contains(&t) {
                                                        targets.push(t);
                                                    }
                                                }
                                            }
                                        } else {
                                            if let Some((num, _, true)) = o_cell {
                                                if let Some(&t) = comp.changes.get(&(false, *num)) {
                                                    if !targets.contains(&t) {
                                                        targets.push(t);
                                                    }
                                                }
                                            }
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
                                let step = 8.0_f32;
                                let mut offset = -h;
                                while offset < w + h {
                                    let mut pb = gpui::PathBuilder::stroke(px(1.0));
                                    pb.move_to(gpui::point(px(x0 + offset), px(y0 + h)));
                                    pb.line_to(gpui::point(px(x0 + offset + h), px(y0)));
                                    if let Ok(path) = pb.build() {
                                        window.paint_path(path, rgb(0x2c3240));
                                    }
                                    offset += step;
                                }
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
                                                app.action(tooltip_text, &[]);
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
        let line = row()
            .h(px(row_h))
            .flex_shrink_0()
            .overflow_hidden()
            .when(is_search_hit, |r| r.border_l_2().border_color(rgb(0xf5c542)));
        if layout == DiffLayout::Inline {
            line.child(cell(if addition { new } else { old }, addition))
        } else {
            line.child(cell(old, false))
                .child(div().w(px(1.)).h_full().bg(rgb(BORDER)))
                .child(cell(new, true))
        }
    }

    pub(crate) fn input(
        &self,
        field: Field,
        placeholder: &'static str,
        value: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field(field, placeholder, value, false, false, cx)
    }

    fn dialog_input(
        &self,
        field: Field,
        placeholder: &'static str,
        value: &str,
        masked: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field(field, placeholder, value, masked, true, cx)
    }

    fn scroll_diff_to_ruler_y(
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
        let effective_rows = count_f.max(visible_rows);
        let scale = ruler_h / effective_rows;
        let click_row = ((mouse_y - top_y) / scale).clamp(0.0, effective_rows);
        let desired_top = (click_row - grab_offset_rows).clamp(0.0, max_top);
        let item_ix = (desired_top.floor() as usize).min(count - 1);
        let offset_in_item = px((desired_top - item_ix as f32) * row_h);
        self.comparison_list.scroll_to(gpui::ListOffset {
            item_ix,
            offset_in_item,
        });
    }

    fn field_text(&self, field: Field) -> Option<&str> {
        match field {
            Field::Filter => Some(self.ref_filter.as_str()),
            Field::Summary => Some(self.summary.as_str()),
            Field::Description => Some(self.description.as_str()),
            Field::Name => Some(self.identity_name.as_str()),
            Field::Email => Some(self.identity_email.as_str()),
            Field::Value => self.dialog.as_ref().map(|d| d.value.as_str()),
            Field::Extra => self.dialog.as_ref().map(|d| d.extra.as_str()),
            Field::Merge => self.merge.as_ref().map(|edit| edit.text.as_str()),
            Field::BranchSearch => Some(self.branch_search.as_str()),
            Field::CommitSearch => Some(self.commit_search.as_str()),
            Field::DiffSearch => Some(self.diff_search.as_str()),
            Field::RepoSearch => Some(self.repo_search.as_str()),
            Field::Terminal => None,
            Field::DefaultBranch => Some(self.session.preferences.default_branch_name.as_str()),
            Field::InitialCommits => Some(self.prefs_initial_commits_text.as_str()),
            Field::TerminalShell => Some(self.session.preferences.terminal_shell.as_str()),
            Field::SshKeyName => Some(self.ssh_key_name.as_str()),
            Field::SigningKey => Some(self.gpg_signing_key.as_str()),
            Field::PaletteQuery => Some(self.palette_query.as_str()),
            Field::GitFlowName => Some(self.gitflow_name.as_str()),
            Field::ConfigKey => Some(self.config_key_input.as_str()),
            Field::ConfigVal => Some(self.config_val_input.as_str()),
            Field::GrepQuery => Some(self.grep_query.as_str()),
            Field::FileFilter => Some(self.file_filter.as_str()),
            Field::StashMessage => Some(self.stash_message.as_str()),
            Field::UpstreamBranch => Some(self.upstream_branch_input.as_str()),
            Field::AiEndpoint => Some(self.session.preferences.ai.endpoint.as_str()),
            Field::AiModel => Some(self.session.preferences.ai.model.as_str()),
            Field::AiApiKey => Some(self.session.preferences.ai.api_key.as_str()),
            Field::AiAgentCmd => Some(self.session.preferences.ai.agent_command.as_str()),
            Field::AiAgentArgs => Some(self.session.preferences.ai.agent_args.as_str()),
            Field::AiTimeout => Some(self.prefs_ai_timeout_text.as_str()),
            Field::AiGlobalInstructions => {
                Some(self.session.preferences.ai.global_instructions.as_str())
            }
            Field::AiCommitInstructions => {
                Some(self.session.preferences.ai.commit_instructions.as_str())
            }
            Field::AiExplainInstructions => {
                Some(self.session.preferences.ai.explain_instructions.as_str())
            }
        }
    }

    fn text_index_from_position(
        layout: &gpui::TextLayout,
        raw: &str,
        masked: bool,
        pos: gpui::Point<gpui::Pixels>,
    ) -> usize {
        if raw.is_empty() {
            return 0;
        }
        let disp_idx = match layout.index_for_position(pos) {
            Ok(i) | Err(i) => i,
        };
        if masked {
            let char_ix = disp_idx / "•".len();
            raw.char_indices()
                .nth(char_ix)
                .map_or(raw.len(), |(off, _)| off)
        } else {
            raw.floor_char_boundary(disp_idx.min(raw.len()))
        }
    }

    fn word_bounds_at(s: &str, idx: usize) -> (usize, usize) {
        if s.is_empty() {
            return (0, 0);
        }
        let idx = s.floor_char_boundary(idx.min(s.len()));
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let target_is_word = s[idx..]
            .chars()
            .next()
            .or_else(|| s[..idx].chars().next_back())
            .is_some_and(is_word);
        let mut start = idx;
        for (off, ch) in s[..idx].char_indices().rev() {
            if is_word(ch) != target_is_word {
                break;
            }
            start = off;
        }
        let mut end = idx;
        for (rel, ch) in s[idx..].char_indices() {
            if is_word(ch) != target_is_word {
                break;
            }
            end = idx + rel + ch.len_utf8();
        }
        (start, end)
    }

    fn line_bounds_at(s: &str, idx: usize) -> (usize, usize) {
        let idx = s.floor_char_boundary(idx.min(s.len()));
        let start = s[..idx].rfind('\n').map_or(0, |i| i + 1);
        let end = s[idx..].find('\n').map_or(s.len(), |i| idx + i);
        (start, end)
    }

    fn render_editable_text(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        masked: bool,
        multiline: bool,
        scroll_handle: Option<ScrollHandle>,
    ) -> (gpui::AnyElement, gpui::TextLayout) {
        let active = self.editing == Some(field);
        let raw_len = raw_value.len();
        let raw_cursor = raw_value.floor_char_boundary(self.cursor.min(raw_len));
        let raw_anchor = raw_value.floor_char_boundary(self.selection_anchor.min(raw_len));
        let selected = active && raw_cursor != raw_anchor;
        let sel_start = raw_cursor.min(raw_anchor);
        let sel_end = raw_cursor.max(raw_anchor);
        let is_placeholder = raw_value.is_empty() && !active;

        let display_text = if is_placeholder {
            placeholder.to_string()
        } else if masked {
            "•".repeat(raw_value.chars().count())
        } else {
            raw_value.to_string()
        };

        let bullet_len = "•".len();
        let disp_cursor = if masked {
            raw_value[..raw_cursor].chars().count() * bullet_len
        } else {
            raw_cursor
        };
        let disp_sel_start = if masked {
            raw_value[..sel_start].chars().count() * bullet_len
        } else {
            sel_start
        };
        let disp_sel_end = if masked {
            raw_value[..sel_end].chars().count() * bullet_len
        } else {
            sel_end
        };

        let mut styled = gpui::StyledText::new(display_text);
        if selected && disp_sel_start < disp_sel_end {
            styled = styled.with_highlights([(
                disp_sel_start..disp_sel_end,
                gpui::HighlightStyle {
                    color: Some(rgb(0xffffff).into()),
                    background_color: Some(rgb(0x3b6396).into()),
                    ..Default::default()
                },
            )]);
        }
        let text_layout = styled.layout().clone();
        if active && !masked {
            *self.active_text_layout.borrow_mut() = Some((field, text_layout.clone()));
        }

        let caret_layout = text_layout.clone();
        let reveal_flag = self.reveal_cursor.clone();
        let elem = div()
            .relative()
            .flex_shrink_0()
            .when(multiline, |d| d.w_full().pb_2())
            .when(!multiline, |d| d.min_w_full().pr_2().whitespace_nowrap())
            .text_color(rgb(if is_placeholder { MUTED } else { TEXT }))
            .child(styled)
            .when(active, |d| {
                d.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let caret = if raw_len == 0 {
                                let h = (bounds.size.height - px(2.)).clamp(px(12.), px(18.));
                                gpui::Bounds::new(
                                    gpui::point(bounds.origin.x, bounds.origin.y + px(1.)),
                                    gpui::size(px(1.5), h),
                                )
                            } else {
                                let line_h = caret_layout.line_height();
                                let pos = caret_layout
                                    .position_for_index(disp_cursor)
                                    .unwrap_or(bounds.origin);
                                gpui::Bounds::new(
                                    gpui::point(pos.x, pos.y + px(1.)),
                                    gpui::size(px(1.5), (line_h - px(2.)).max(px(12.))),
                                )
                            };
                            if reveal_flag.replace(false) {
                                if let Some(ref handle) = scroll_handle {
                                    let vp = handle.bounds();
                                    let old_off = handle.offset();
                                    let max = handle.max_offset();
                                    let mut off = old_off;
                                    if multiline {
                                        let pad = px(6.);
                                        if caret.bottom() > vp.bottom() - pad {
                                            off.y -= caret.bottom() - (vp.bottom() - pad);
                                        } else if caret.top() < vp.top() + pad {
                                            off.y += (vp.top() + pad) - caret.top();
                                        }
                                        off.y = off.y.clamp(-max.height, px(0.));
                                    } else {
                                        let pad = px(10.);
                                        if caret.right() > vp.right() - pad {
                                            off.x -= caret.right() - (vp.right() - pad);
                                        } else if caret.left() < vp.left() + pad {
                                            off.x += (vp.left() + pad) - caret.left();
                                        }
                                        off.x = off.x.clamp(-max.width, px(0.));
                                    }
                                    if off != old_off {
                                        handle.set_offset(off);
                                        window.refresh();
                                    }
                                }
                            }
                            if !selected {
                                window.paint_quad(gpui::fill(caret, rgb(0x88b4ff)));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element();

        (elem, text_layout)
    }

    pub(crate) fn borderless_input(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        multiline: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scroll_handle = match field {
            Field::Summary => Some(self.summary_scroll.clone()),
            Field::Description => Some(self.description_scroll.clone()),
            _ => None,
        };
        let mut container = div()
            .id(placeholder)
            .flex()
            .min_w_0()
            .cursor(CursorStyle::IBeam)
            .text_size(px(
                self.session.preferences.ui_metrics.commit_input_font * self.zoom_scale(),
            ));
        container = if multiline {
            container.flex_col().items_start().overflow_y_scroll()
        } else {
            container.items_center().overflow_x_scroll()
        };
        if let Some(ref handle) = scroll_handle {
            container = container.track_scroll(handle);
        }

        let (content, text_layout) = self.render_editable_text(
            field,
            placeholder,
            raw_value,
            false,
            multiline,
            scroll_handle,
        );
        let raw_snapshot = raw_value.to_string();

        container.child(content).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |app, ev: &gpui::MouseDownEvent, window, cx| {
                let idx = Self::text_index_from_position(
                    &text_layout,
                    &raw_snapshot,
                    false,
                    ev.position,
                );
                let was_active = app.editing == Some(field);
                app.editing = Some(field);
                if ev.click_count >= 3 {
                    let (s, e) = if multiline {
                        Self::line_bounds_at(&raw_snapshot, idx)
                    } else {
                        (0, raw_snapshot.len())
                    };
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.click_count == 2 {
                    let (s, e) = Self::word_bounds_at(&raw_snapshot, idx);
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.modifiers.shift && was_active {
                    app.cursor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), false));
                } else {
                    app.cursor = idx;
                    app.selection_anchor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), false));
                }
                if !app.modal_focus.is_focused(window) {
                    app.focus.focus(window);
                }
                cx.notify();
            }),
        )
    }

    pub(crate) fn input_field(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        masked: bool,
        spacious: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.editing == Some(field);
        let base = div()
            .id(placeholder)
            .flex()
            .items_center()
            .cursor(CursorStyle::IBeam)
            .border_1()
            .border_color(rgb(if active {
                if spacious { TEAL } else { 0x688aca }
            } else {
                BORDER
            }))
            .bg(rgb(BACKGROUND))
            .overflow_x_scroll();
        let styled_box = if spacious {
            base.min_h(px(34.)).px_3().py_1p5().rounded_md()
        } else {
            base.min_h(px(22.)).px_1().rounded_sm()
        };
        let (content, text_layout) =
            self.render_editable_text(field, placeholder, raw_value, masked, false, None);
        let raw_snapshot = raw_value.to_string();
        styled_box.child(content).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |app, ev: &gpui::MouseDownEvent, window, cx| {
                let idx = Self::text_index_from_position(
                    &text_layout,
                    &raw_snapshot,
                    masked,
                    ev.position,
                );
                let was_active = app.editing == Some(field);
                app.editing = Some(field);
                if ev.click_count >= 3 {
                    app.selection_anchor = 0;
                    app.cursor = raw_snapshot.len();
                    app.dragging_text = None;
                } else if ev.click_count == 2 && !masked {
                    let (s, e) = Self::word_bounds_at(&raw_snapshot, idx);
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.modifiers.shift && was_active {
                    app.cursor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), masked));
                } else {
                    app.cursor = idx;
                    app.selection_anchor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), masked));
                }
                if !app.modal_focus.is_focused(window) {
                    app.focus.focus(window);
                }
                cx.notify();
            }),
        )
    }

    fn dismiss_modal(&mut self) {
        if self.palette_open {
            self.palette_open = false;
            self.palette_query.clear();
        } else {
            // Match the rendering order when one modal opens another.
            let _ = std::mem::take(&mut self.shortcuts_open)
                || self.reflog_entries.take().is_some()
                || self.interactive_rebase.take().is_some()
                || self.stats_contributors.take().is_some()
                || std::mem::take(&mut self.gitflow_open)
                || std::mem::take(&mut self.lfs_open)
                || std::mem::take(&mut self.bisect_open)
                || self.git_config_entries.take().is_some()
                || std::mem::take(&mut self.grep_open)
                || std::mem::take(&mut self.actions_open)
                || self.merge.take().is_some()
                || self.dialog.take().is_some();
        }
        self.editing = None;
    }

    fn handle_escape(&mut self) -> bool {
        // 1. Floating context menus, popovers, and toolbar dropdowns.
        let had_menu = self.commit_menu.take().is_some()
            | self.file_menu.take().is_some()
            | self.ref_menu.take().is_some()
            | self.tab_menu.take().is_some()
            | self.diff_line_menu.take().is_some()
            | self.toolbar_prompt.take().is_some()
            | self.hovered_tab.take().is_some()
            | self.hovered_commit.take().is_some()
            | std::mem::take(&mut self.actions_open)
            | std::mem::take(&mut self.branch_menu_open)
            | std::mem::take(&mut self.repo_menu_open)
            | std::mem::take(&mut self.pull_menu_open)
            | std::mem::take(&mut self.graph_columns_open);
        if had_menu {
            self.pending_intent_after_add_remote = None;
            if self.editing == Some(Field::UpstreamBranch) {
                self.editing = None;
            }
            if self.editing == Some(Field::BranchSearch) {
                self.editing = None;
                self.branch_search.clear();
            }
            return true;
        }

        if self.ui_tuner_open {
            self.ui_tuner_open = false;
            return true;
        }

        // 3. In-app search bars (diff search / commit search).
        if self.diff_search_open {
            self.diff_search_open = false;
            self.diff_search.clear();
            self.diff_search_match = None;
            if self.editing == Some(Field::DiffSearch) {
                self.editing = None;
            }
            return true;
        }
        if self.commit_search_open {
            self.commit_search_open = false;
            self.commit_search.clear();
            if self.editing == Some(Field::CommitSearch) {
                self.editing = None;
            }
            return true;
        }

        // 4. Active text input (clear filter inputs & blur).
        if let Some(field) = self.editing.take() {
            match field {
                Field::Filter => self.ref_filter.clear(),
                Field::FileFilter => self.file_filter.clear(),
                Field::RepoSearch => self.repo_search.clear(),
                _ => {}
            }
            return true;
        }

        // 5. Preferences view.
        if self.settings {
            self.settings = false;
            return true;
        }

        // 6. Blame overlay, then File History / Diff View -> back to Commit Graph.
        if self.blame_lines.take().is_some() {
            return true;
        }
        if !self.file.is_empty() || self.file_history_state.is_some() {
            self.file.clear();
            self.file_history_state = None;
            self.file_view = false;
            self.binary_file = None;
            self.comparison_data = None;
            self.whitespace_diff = None;
            return true;
        }

        // 7. Commit comparison mode.
        if self.compare_commit.take().is_some() {
            if let Some(sel) = self.selected {
                self.select_commit(sel);
            }
            return true;
        }

        // 8. Active sidebar/file/repo filters or solo branch filter.
        if !self.ref_filter.is_empty() {
            self.ref_filter.clear();
            return true;
        }
        if !self.file_filter.is_empty() {
            self.file_filter.clear();
            return true;
        }
        if self.tab == "Launchpad" && !self.repo_search.is_empty() {
            self.repo_search.clear();
            return true;
        }
        if self.solo_branch.take().is_some() {
            return true;
        }

        // 9. Bottom drawers (activity log, then terminal when not typing inside it).
        if self.activity_open {
            self.activity_open = false;
            return true;
        }
        if self.terminal_open {
            self.terminal_open = false;
            return true;
        }

        // 10. Return from Launchpad to active repository tab.
        if self.tab == "Launchpad" && self.real() {
            self.tab = "Graph".into();
            return true;
        }

        false
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let in_modal = self.modal_focus.is_focused(window);
        let palette_shortcut =
            palette_shortcut_applies(key, in_modal, self.palette_open, self.dialog.is_some());
        if in_modal {
            cx.stop_propagation();
            if palette_shortcut || key.key == "escape" {
                self.dismiss_modal();
                cx.notify();
                return;
            }
            if (key.modifiers.platform || key.modifiers.control)
                && matches!(key.key.as_str(), "c" | "C")
                && self.editing.is_none()
            {
                if let Some(dialog) = &self.dialog {
                    if !dialog.value.trim().is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(dialog.value.clone()));
                        self.notice = "Copied dialog text to clipboard".into();
                        self.error = false;
                        cx.notify();
                    }
                }
                return;
            }
        }
        if !in_modal && key.modifiers.control && !key.modifiers.platform && key.key == "`" {
            self.open_or_toggle_terminal();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.editing == Some(Field::Terminal) && self.terminal_open {
            if let Some(pty) = self.terminals.get(self.active_terminal) {
                if key.modifiers.platform && key.key == "v" {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        pty.write_bytes(text.as_bytes());
                    }
                    cx.notify();
                    return;
                }
                if key.modifiers.control && !key.modifiers.platform {
                    if let Some(b) = key.key.bytes().next() {
                        if key.key.len() == 1 && b.is_ascii_alphabetic() {
                            let ctrl = (b.to_ascii_lowercase() - b'a') + 1;
                            pty.write_bytes(&[ctrl]);
                            cx.notify();
                            return;
                        }
                    }
                }
                if !key.modifiers.platform && !key.modifiers.control {
                    let seq: Option<&[u8]> = match key.key.as_str() {
                        "enter" => Some(b"\r"),
                        "backspace" => Some(b"\x7f"),
                        "tab" => Some(b"\t"),
                        "escape" => Some(b"\x1b"),
                        "up" => Some(b"\x1b[A"),
                        "down" => Some(b"\x1b[B"),
                        "right" => Some(b"\x1b[C"),
                        "left" => Some(b"\x1b[D"),
                        "home" => Some(b"\x1b[H"),
                        "end" => Some(b"\x1b[F"),
                        "delete" => Some(b"\x1b[3~"),
                        _ => None,
                    };
                    if let Some(bytes) = seq {
                        pty.write_bytes(bytes);
                        cx.notify();
                        return;
                    }
                    if let Some(text) = &key.key_char {
                        if !text.is_empty() {
                            pty.write_bytes(text.as_bytes());
                            cx.notify();
                            return;
                        }
                    }
                }
            }
        }
        if palette_shortcut {
            self.toggle_command_palette();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        'shortcut: {
            if in_modal || !(key.modifiers.platform || key.modifiers.control) {
                break 'shortcut;
            }
            match key.key.as_str() {
                "tab" if key.modifiers.control && !key.modifiers.platform => {
                    self.switch_repo_tab_by_offset(if key.modifiers.shift { -1 } else { 1 });
                }
                "," if key.modifiers.control && self.dialog.is_none() => {
                    self.open_preferences();
                }
                "r" | "R" if self.dialog.is_none() && self.real() => {
                    self.start("Refresh", self.repo.root.clone(), Vec::new(), true);
                }
                "n" | "N" if self.dialog.is_none() && self.editing.is_none() => {
                    self.dialog("Clone repository", "");
                }
                "i" | "I" if self.dialog.is_none() && self.editing.is_none() => {
                    self.pick_init();
                }
                "e" | "E" if key.modifiers.shift && self.dialog.is_none() && self.real() => {
                    let ed = self.session.preferences.external_editor.trim();
                    let mut cmd = std::process::Command::new("open");
                    if !ed.is_empty() && ed != "Default" {
                        cmd.args(["-a", ed]);
                    }
                    if let Err(err) = cmd.arg(&self.repo.root).spawn() {
                        self.notice = format!("Could not open editor: {err}");
                        self.error = true;
                    }
                }
                "j" | "J" if self.editing.is_none() && self.dialog.is_none() => {
                    self.sidebar_collapsed = !self.sidebar_collapsed;
                }
                "k" | "K" if self.editing.is_none() && self.dialog.is_none() => {
                    self.inspector_collapsed = !self.inspector_collapsed;
                }
                "w" | "W" if self.dialog.is_none() && !self.settings => {
                    if !self.file.is_empty() {
                        self.file.clear();
                        self.file_history_state = None;
                        self.blame_lines = None;
                    } else if self.tab != "Launchpad" && self.real() {
                        let current = self.repo.root.clone();
                        self.close_repo_tab(&current);
                    } else {
                        break 'shortcut;
                    }
                }
                "t" | "T" if self.dialog.is_none() && key.modifiers.shift => {
                    self.reopen_closed_tab();
                }
                "t" | "T" if self.dialog.is_none() => {
                    self.settings = false;
                    self.tab = "Launchpad".into();
                    self.refresh_repo_summaries();
                }
                "}" | "]" if key.key == "}" || key.modifiers.shift => {
                    self.switch_repo_tab_by_offset(1);
                }
                "{" | "[" if key.key == "{" || key.modifiers.shift => {
                    self.switch_repo_tab_by_offset(-1);
                }
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
                    if self.editing.is_none() && self.dialog.is_none() =>
                {
                    self.switch_repo_tab_index(usize::from(key.key.as_bytes()[0] - b'1'));
                }
                "enter"
                    if matches!(self.editing, Some(Field::Summary | Field::Description))
                        && self.can_commit() =>
                {
                    self.commit();
                }
                "enter"
                    if self.editing == Some(Field::StashMessage)
                        && self.real()
                        && !self.repo.files.is_empty() =>
                {
                    let msg = self.stash_message.trim().to_string();
                    let mut args: Vec<&str> = vec!["stash", "push"];
                    if self.stash_include_untracked {
                        args.push("-u");
                    }
                    if !msg.is_empty() {
                        args.push("-m");
                        args.push(&msg);
                    }
                    self.action("Stash", &args);
                    self.stash_message.clear();
                    self.stash_tab_active = false;
                    self.editing = None;
                }
                "=" | "+" => {
                    self.adjust_zoom(10);
                }
                "-" | "_" => {
                    self.adjust_zoom(-10);
                }
                "0" if self.editing.is_none() => {
                    self.set_zoom(100);
                }
                "o" | "O" if key.modifiers.alt => {
                    self.settings = false;
                    self.tab = "Launchpad".into();
                    self.refresh_repo_summaries();
                }
                "o" | "O" => self.pick_open(),
                "b" | "B" => self.dialog("Create branch", ""),
                "\\" if self.editing.is_none() => {
                    self.sidebar_collapsed = !self.sidebar_collapsed;
                }
                "f" | "F" if key.modifiers.alt => {
                    self.sidebar_collapsed = false;
                    self.editing = Some(Field::Filter);
                    self.cursor = self.ref_filter.len();
                    self.selection_anchor = self.cursor;
                }
                "f" | "F" if key.modifiers.shift => {
                    self.open_grep();
                }
                "f" | "F" => {
                    if !self.file.is_empty() {
                        self.diff_search_open = true;
                        self.editing = Some(Field::DiffSearch);
                        self.cursor = self.diff_search.len();
                        self.selection_anchor = self.cursor;
                    } else {
                        self.commit_search_open = true;
                        self.editing = Some(Field::CommitSearch);
                        self.cursor = self.commit_search.len();
                        self.selection_anchor = self.cursor;
                    }
                }
                "l" | "L" => {
                    let args = PullMode::FetchAll.args(self.session.preferences.auto_prune);
                    self.action("Fetch", &args);
                }
                "s" | "S" if key.modifiers.shift => self.stage_all_changes_with_empty_dirs(),
                "u" | "U" if key.modifiers.shift => {
                    self.action("Unstage all", &["reset", "--mixed", "HEAD"])
                }
                "z" | "Z" if self.editing.is_none() && key.modifiers.shift => self.perform_redo(),
                "z" | "Z" if self.editing.is_none() => self.perform_undo(),
                "enter" if self.can_commit() => self.commit(),
                _ => break 'shortcut,
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !in_modal
            && key.modifiers.alt
            && !key.modifiers.platform
            && !key.modifiers.control
            && self.editing.is_none()
            && self.dialog.is_none()
        {
            match key.key.as_str() {
                "down" if !self.file.is_empty() => {
                    self.jump_diff_hunk(true);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "up" if !self.file.is_empty() => {
                    self.jump_diff_hunk(false);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "t" | "T" if self.real() => {
                    let term = self.session.preferences.external_terminal.trim();
                    let app_name = if term.is_empty() || term == "Default" {
                        "Terminal"
                    } else {
                        term
                    };
                    if let Err(err) = std::process::Command::new("open")
                        .args(["-a", app_name, &self.repo.root])
                        .spawn()
                    {
                        self.notice = format!("Could not open terminal: {err}");
                        self.error = true;
                    }
                    cx.notify();
                    return;
                }
                "o" | "O" if self.real() => {
                    if let Err(err) = std::process::Command::new("open")
                        .arg(&self.repo.root)
                        .spawn()
                    {
                        self.notice = format!("Could not open Finder: {err}");
                        self.error = true;
                    }
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        if key.key == "escape" {
            if self.handle_escape() {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && !self.file.is_empty()
            && self.dialog.is_none()
            && !self.palette_open
            && !self.session.preferences.word_wrap
            && !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
        {
            match key.key.as_str() {
                "right" => {
                    self.diff_hscroll = (self.diff_hscroll + 64.0).min(8000.0);
                    cx.notify();
                    return;
                }
                "left" => {
                    self.diff_hscroll = (self.diff_hscroll - 64.0).max(0.0);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && self.tab != "Launchpad"
            && self.file.is_empty()
            && self.dialog.is_none()
            && !self.palette_open
            && !key.modifiers.platform
            && !key.modifiers.control
        {
            match key.key.as_str() {
                "down" if !self.repo.commits.is_empty() => {
                    let next = match self.selected {
                        None => 0,
                        Some(i) => (i + 1).min(self.repo.commits.len() - 1),
                    };
                    self.select_commit(next);
                    self.scroll_history_to_commit(next);
                    cx.notify();
                    return;
                }
                "up" => {
                    match self.selected {
                        Some(0) => {
                            self.working_tree();
                            self.history_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                        }
                        Some(i) => {
                            self.select_commit(i - 1);
                            self.scroll_history_to_commit(i - 1);
                        }
                        None => {}
                    }
                    cx.notify();
                    return;
                }
                "enter" if self.selected.is_some() => {
                    if let Some(first) = self.commit_files.first().cloned() {
                        self.select_file(first, false);
                        cx.notify();
                        return;
                    }
                }
                _ => {}
            }
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && self.tab != "Launchpad"
            && self.dialog.is_none()
            && !self.palette_open
            && !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
            && self.file_history_state.is_some()
        {
            if let Some(hist) = &self.file_history_state {
                let len = hist.entries.len();
                let cur = hist.selected_idx;
                match key.key.as_str() {
                    "down" if cur + 1 < len => {
                        self.select_file_history_commit(cur + 1);
                        cx.notify();
                        return;
                    }
                    "up" if cur > 0 => {
                        self.select_file_history_commit(cur - 1);
                        cx.notify();
                        return;
                    }
                    _ => {}
                }
            }
        }
        if let Some(field) = self.editing {
            if field == Field::PaletteQuery && !key.modifiers.platform && !key.modifiers.control {
                match key.key.as_str() {
                    "up" => {
                        self.palette_selected = self.palette_selected.saturating_sub(1);
                        cx.notify();
                        return;
                    }
                    "down" => {
                        let count = self.palette_items().len();
                        if count > 0 {
                            self.palette_selected = (self.palette_selected + 1).min(count - 1);
                        }
                        cx.notify();
                        return;
                    }
                    "enter" => {
                        let items = self.palette_items();
                        if let Some(entry) = items.get(self.palette_selected.min(items.len().saturating_sub(1))) {
                            self.run_palette_entry(entry.clone());
                        }
                        cx.notify();
                        return;
                    }
                    _ => {}
                }
            }
            if field == Field::DiffSearch
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.jump_diff_search(!key.modifiers.shift);
                cx.notify();
                return;
            }
            if field == Field::CommitSearch
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.jump_commit_search(!key.modifiers.shift);
                cx.notify();
                return;
            }
            if field == Field::GrepQuery
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.run_grep();
                cx.notify();
                return;
            }
            if matches!(field, Field::Value | Field::Extra)
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                if let Some(dialog) = &self.dialog {
                    let has_extra = matches!(
                        dialog.kind.as_str(),
                        "Add remote"
                            | "Edit remote URL"
                            | "Clone repository"
                            | "Add worktree"
                            | "Create tag"
                            | "Create tag at commit"
                            | "Git Credentials"
                    );
                    let extra_required = matches!(
                        dialog.kind.as_str(),
                        "Add remote"
                            | "Edit remote URL"
                            | "Clone repository"
                            | "Add worktree"
                            | "Git Credentials"
                    );
                    if key.key == "tab" && has_extra {
                        let next = if field == Field::Value {
                            Field::Extra
                        } else {
                            Field::Value
                        };
                        let next_len = if next == Field::Value {
                            dialog.value.len()
                        } else {
                            dialog.extra.len()
                        };
                        self.editing = Some(next);
                        self.cursor = next_len;
                        self.selection_anchor = next_len;
                        cx.notify();
                        return;
                    }
                    if key.key == "enter" {
                        if field == Field::Value && extra_required && dialog.extra.trim().is_empty() {
                            self.editing = Some(Field::Extra);
                            self.cursor = dialog.extra.len();
                            self.selection_anchor = dialog.extra.len();
                            cx.notify();
                            return;
                        }
                        let valid = (!dialog.value.trim().is_empty() || dialog.kind == "Save stash")
                            && (!extra_required || !dialog.extra.trim().is_empty());
                        if valid {
                            self.confirm_dialog();
                            cx.notify();
                            return;
                        }
                    }
                }
            }
            let multiline = matches!(field, Field::Description | Field::Merge);
            let value = match field {
                Field::Filter => Some(&mut self.ref_filter),
                Field::Summary => Some(&mut self.summary),
                Field::Description => Some(&mut self.description),
                Field::Name => Some(&mut self.identity_name),
                Field::Email => Some(&mut self.identity_email),
                Field::Value => self.dialog.as_mut().map(|dialog| &mut dialog.value),
                Field::Extra => self.dialog.as_mut().map(|dialog| &mut dialog.extra),
                Field::Merge => self.merge.as_mut().map(|edit| &mut edit.text),
                Field::BranchSearch => Some(&mut self.branch_search),
                Field::CommitSearch => Some(&mut self.commit_search),
                Field::DiffSearch => Some(&mut self.diff_search),
                Field::RepoSearch => Some(&mut self.repo_search),
                Field::Terminal => None,
                Field::DefaultBranch => Some(&mut self.session.preferences.default_branch_name),
                Field::InitialCommits => Some(&mut self.prefs_initial_commits_text),
                Field::TerminalShell => Some(&mut self.session.preferences.terminal_shell),
                Field::SshKeyName => Some(&mut self.ssh_key_name),
                Field::SigningKey => Some(&mut self.gpg_signing_key),
                Field::PaletteQuery => Some(&mut self.palette_query),
                Field::GitFlowName => Some(&mut self.gitflow_name),
                Field::ConfigKey => Some(&mut self.config_key_input),
                Field::ConfigVal => Some(&mut self.config_val_input),
                Field::GrepQuery => Some(&mut self.grep_query),
                Field::FileFilter => Some(&mut self.file_filter),
                Field::StashMessage => Some(&mut self.stash_message),
                Field::UpstreamBranch => Some(&mut self.upstream_branch_input),
                Field::AiEndpoint => Some(&mut self.session.preferences.ai.endpoint),
                Field::AiModel => Some(&mut self.session.preferences.ai.model),
                Field::AiApiKey => Some(&mut self.session.preferences.ai.api_key),
                Field::AiAgentCmd => Some(&mut self.session.preferences.ai.agent_command),
                Field::AiAgentArgs => Some(&mut self.session.preferences.ai.agent_args),
                Field::AiTimeout => Some(&mut self.prefs_ai_timeout_text),
                Field::AiGlobalInstructions => {
                    Some(&mut self.session.preferences.ai.global_instructions)
                }
                Field::AiCommitInstructions => {
                    Some(&mut self.session.preferences.ai.commit_instructions)
                }
                Field::AiExplainInstructions => {
                    Some(&mut self.session.preferences.ai.explain_instructions)
                }
            };
            if let Some(value) = value {
                let cursor = value.floor_char_boundary(self.cursor.min(value.len()));
                let anchor = value.floor_char_boundary(self.selection_anchor.min(value.len()));
                let mut selection = cursor.min(anchor)..cursor.max(anchor);
                let previous = value[..cursor]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(offset, _)| offset);
                let next = value[cursor..]
                    .chars()
                    .next()
                    .map_or(cursor, |ch| cursor + ch.len_utf8());
                let command = key.modifiers.platform || key.modifiers.control;
                let prev_word = |s: &str, pos: usize| -> usize {
                    let mut idx = pos;
                    let bytes = s[..pos].char_indices().rev().peekable();
                    let mut saw_word = false;
                    for (off, ch) in bytes {
                        let is_word = ch.is_alphanumeric() || ch == '_';
                        if saw_word && !is_word {
                            return idx;
                        }
                        if is_word {
                            saw_word = true;
                        }
                        idx = off;
                    }
                    0
                };
                let next_word = |s: &str, pos: usize| -> usize {
                    let mut saw_word = false;
                    for (rel, ch) in s[pos..].char_indices() {
                        let is_word = ch.is_alphanumeric() || ch == '_';
                        if saw_word && !is_word {
                            return pos + rel;
                        }
                        if is_word {
                            saw_word = true;
                        }
                    }
                    s.len()
                };
                if !command && key.key == "tab" {
                    if field == Field::Summary && !key.modifiers.shift {
                        self.editing = Some(Field::Description);
                        self.cursor = self.description.len();
                        self.selection_anchor = self.cursor;
                        self.reveal_cursor.set(true);
                        cx.notify();
                        return;
                    } else if field == Field::Description && key.modifiers.shift {
                        self.editing = Some(Field::Summary);
                        self.cursor = self.summary.len();
                        self.selection_anchor = self.cursor;
                        self.reveal_cursor.set(true);
                        cx.notify();
                        return;
                    }
                }
                if !command && key.key == "enter" && field == Field::AiTimeout {
                    let parsed = self
                        .prefs_ai_timeout_text
                        .trim()
                        .parse::<u64>()
                        .unwrap_or(60)
                        .clamp(1, 3600);
                    self.session.preferences.ai.timeout_secs = parsed;
                    self.prefs_ai_timeout_text = parsed.to_string();
                    self.editing = None;
                    self.save();
                    cx.notify();
                    return;
                }
                if !command && key.key == "enter" && field == Field::UpstreamBranch {
                    self.submit_toolbar_prompt();
                    cx.notify();
                    return;
                }
                if !command && key.key == "enter" && field == Field::Summary {
                    self.editing = Some(Field::Description);
                    self.cursor = self.description.len();
                    self.selection_anchor = self.cursor;
                    self.reveal_cursor.set(true);
                    cx.notify();
                    return;
                }
                self.reveal_cursor.set(true);
                let mut insertion = None;
                if command {
                    match key.key.as_str() {
                        "a" => {
                            self.selection_anchor = 0;
                            self.cursor = value.len();
                        }
                        "left" => {
                            self.cursor =
                                value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "right" => {
                            self.cursor = value[cursor..]
                                .find('\n')
                                .map_or(value.len(), |index| cursor + index);
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "up" => {
                            self.cursor = 0;
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "down" => {
                            self.cursor = value.len();
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "backspace" => {
                            if selection.is_empty() {
                                let line_start =
                                    value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                                selection = line_start..cursor;
                            }
                            insertion = Some(String::new());
                        }
                        "delete" => {
                            if selection.is_empty() {
                                let line_end = value[cursor..]
                                    .find('\n')
                                    .map_or(value.len(), |index| cursor + index);
                                selection = cursor..line_end;
                            }
                            insertion = Some(String::new());
                        }
                        "c" | "x" if !selection.is_empty() => {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                value[selection.clone()].to_owned(),
                            ));
                            if key.key == "x" {
                                insertion = Some(String::new());
                            }
                        }
                        "v" => {
                            insertion =
                                cx.read_from_clipboard()
                                    .and_then(|clip| clip.text())
                                    .map(|text| {
                                        if multiline {
                                            text
                                        } else {
                                            text.replace(['\r', '\n'], " ")
                                        }
                                    })
                        }
                        _ => {}
                    }
                } else {
                    match key.key.as_str() {
                        "left" | "right" | "home" | "end" => {
                            self.cursor = match key.key.as_str() {
                                "home" => value[..cursor].rfind('\n').map_or(0, |index| index + 1),
                                "end" => value[cursor..]
                                    .find('\n')
                                    .map_or(value.len(), |index| cursor + index),
                                "left" if key.modifiers.alt => prev_word(value, cursor),
                                "right" if key.modifiers.alt => next_word(value, cursor),
                                "left" if !selection.is_empty() && !key.modifiers.shift => {
                                    selection.start
                                }
                                "right" if !selection.is_empty() && !key.modifiers.shift => {
                                    selection.end
                                }
                                "left" => previous,
                                _ => next,
                            };
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "up" if multiline => {
                            let visual_next = self
                                .active_text_layout
                                .borrow()
                                .as_ref()
                                .filter(|(f, _)| *f == field)
                                .and_then(|(_, layout)| {
                                    let pos = layout.position_for_index(cursor)?;
                                    let line_h = layout.line_height();
                                    let target = gpui::point(pos.x, pos.y - line_h * 0.5);
                                    Some(Self::text_index_from_position(
                                        layout, value, false, target,
                                    ))
                                });
                            if let Some(next_idx) = visual_next {
                                self.cursor = next_idx;
                            } else {
                                let line_start =
                                    value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                                let col = value[line_start..cursor].chars().count();
                                if line_start > 0 {
                                    let prev_end = line_start - 1;
                                    let prev_start =
                                        value[..prev_end].rfind('\n').map_or(0, |index| index + 1);
                                    self.cursor = value[prev_start..prev_end]
                                        .char_indices()
                                        .nth(col)
                                        .map_or(prev_end, |(off, _)| prev_start + off);
                                } else {
                                    self.cursor = 0;
                                }
                            }
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "down" if multiline => {
                            let visual_next = self
                                .active_text_layout
                                .borrow()
                                .as_ref()
                                .filter(|(f, _)| *f == field)
                                .and_then(|(_, layout)| {
                                    let pos = layout.position_for_index(cursor)?;
                                    let line_h = layout.line_height();
                                    let target = gpui::point(pos.x, pos.y + line_h * 1.5);
                                    Some(Self::text_index_from_position(
                                        layout, value, false, target,
                                    ))
                                });
                            if let Some(next_idx) = visual_next {
                                self.cursor = next_idx;
                            } else {
                                let line_start =
                                    value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                                let col = value[line_start..cursor].chars().count();
                                if let Some(rel_nl) = value[cursor..].find('\n') {
                                    let next_start = cursor + rel_nl + 1;
                                    let next_end = value[next_start..]
                                        .find('\n')
                                        .map_or(value.len(), |rel| next_start + rel);
                                    self.cursor = value[next_start..next_end]
                                        .char_indices()
                                        .nth(col)
                                        .map_or(next_end, |(off, _)| next_start + off);
                                } else {
                                    self.cursor = value.len();
                                }
                            }
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "backspace" | "delete" => {
                            if selection.is_empty() {
                                selection = if key.key == "backspace" {
                                    if key.modifiers.alt {
                                        prev_word(value, cursor)..cursor
                                    } else {
                                        previous..cursor
                                    }
                                } else if key.modifiers.alt {
                                    cursor..next_word(value, cursor)
                                } else {
                                    cursor..next
                                };
                            }
                            insertion = Some(String::new());
                        }
                        "enter" if multiline => insertion = Some("\n".into()),
                        _ => {
                            insertion = key
                                .key_char
                                .as_ref()
                                .filter(|text| !text.chars().any(char::is_control))
                                .cloned()
                        }
                    }
                }
                if let Some(text) = insertion {
                    self.cursor = selection.start + text.len();
                    self.selection_anchor = self.cursor;
                    value.replace_range(selection, &text);
                    if field == Field::PaletteQuery {
                        self.palette_selected = 0;
                    }
                    if field == Field::AiTimeout {
                        if let Ok(parsed) = self.prefs_ai_timeout_text.trim().parse::<u64>() {
                            self.session.preferences.ai.timeout_secs = parsed.clamp(1, 3600);
                            self.save();
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn pick_init(&mut self) {
        self.pending_pick = Some(crate::PendingPick::InitRepo);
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
                form.child(label("Repository actions", TEXT).text_size(px(18.)))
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
                                    "Refresh" => app.action("Refresh", &[]),
                                    _ => app.dialog(name, ""),
                                }
                            })
                        }),
                    ),
            );
        }
        if let Some(edit) = &self.merge {
            let (path, text) = (&edit.path, &edit.text);
            let title = format!("Merge editor · {path}");
            return Some(
                form.w(px(840.))
                    .child(label(title, TEXT))
                    .child(
                        row()
                            .gap_2()
                            .children([("Use ours", 2), ("Use theirs", 3)].into_iter().map(
                                |(name, side)| {
                                    simple(name, name, cx, move |app| {
                                        if let Some(edit) = &mut app.merge {
                                            let path = &edit.path;
                                            match git::show_file_bytes(&app.repo.root, &format!(":{side}"), path)
                                                .and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string())) {
                                                Ok(value) if !value.contains('\0') => edit.text = value,
                                                Ok(_) => { app.notice = "Binary conflict data".into(); app.error = true; }
                                                Err(error) => {
                                                    app.notice = error;
                                                    app.error = true;
                                                }
                                            }
                                        }
                                    })
                                },
                            ))
                            .child(outlined(
                                simple("ext-mergetool", "Open in External Merge Tool", cx, |app| {
                                    if let Some(path) = app.merge.as_ref().map(|edit| edit.path.clone()) {
                                        app.external_merge(&path);
                                        if app.task.is_some() {
                                            app.merge = None;
                                        }
                                    }
                                }),
                                false,
                            )),
                    )
                    .child(
                        div()
                            .id("merge-scroll")
                            .max_h(px(420.))
                            .overflow_y_scroll()
                            .child(self.input(Field::Merge, "Resolved content", text, cx)),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(simple(
                                "save-merge",
                                "Save and stage resolved file",
                                cx,
                                |app| {
                                    if app.task.is_some() {
                                        return;
                                    }
                                    let Some(edit) = &app.merge else {
                                        return;
                                    };
                                    let path = edit.path.clone();
                                    match edit.save(&app.repo.root) {
                                        Ok(()) => {
                                            app.merge = None;
                                            app.action("Resolve conflict", &["add", "--", &path]);
                                        }
                                        Err(error) => {
                                            app.notice = error.to_string();
                                            app.error = true;
                                        }
                                    }
                                },
                            ))
                            .child(simple("cancel-merge", "Cancel", cx, |app| app.merge = None)),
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
        let form = form.child(label(dialog.kind.clone(), TEXT).text_size(px(18.)));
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
                    .map(|index| self.repo.commits[index].id.clone())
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
        } else if matches!(
            kind,
            "Clone repository"
                | "Git Credentials"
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
            .child(label(dialog.kind.clone(), TEXT).text_size(px(16.)))
            .child(spacer())
            .child(
                simple("dialog-close-x", "×", cx, |app| {
                    app.dialog = None;
                    app.editing = None;
                })
                .text_size(px(16.))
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
            "Clone repository" => "Repository URL",
            "Add submodule" => "Submodule repository URL",
            "Git Credentials" => "Username",
            "Add worktree" => "Worktree folder path",
            "Add to .gitignore" => "Ignore pattern",
            "Save stash" => "Stash message (optional)",
            "Merge branch" => "Branch to merge",
            "Add remote" | "Edit remote URL" => "Remote name",
            "Create tag" | "Create tag at commit" => "Tag name",
            "Create branch"
            | "Create branch at commit"
            | "Create branch from stash"
            | "Rename branch" => "Branch name",
            _ => "Name",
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
        let body = column()
            .px_5()
            .py_4()
            .gap_3p5()
            .when(kind == "Git Credentials", |col| {
                col.when_some(auth_url_hint, |col, url| {
                    col.child(label(format!("Sign in to {url}"), MUTED).text_size(px(12.)))
                })
            })
            .when(kind == "Create branch at commit", |col| {
                col.child(
                    label(
                        format!(
                            "Starting commit {}",
                            &dialog.extra[..dialog.extra.len().min(7)]
                        ),
                        MUTED,
                    )
                    .text_size(px(12.)),
                )
            })
            .when(input, |col| {
                col.child(
                    column()
                        .gap_1p5()
                        .child(label(value_field_label, MUTED).text_size(px(12.)))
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
                                .text_size(px(11.)),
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
                        .child(label(extra_field_label, MUTED).text_size(px(12.)))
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
                col.child(
                    column()
                        .gap_1p5()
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
                                .font_family("Menlo")
                                .text_size(px(12.))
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
                                &dialog.value[..dialog.value.len().min(7)]
                            ),
                            "Reset Soft" => format!(
                                "Reset current branch to {} (soft)? All changes stay staged.",
                                &dialog.value[..dialog.value.len().min(7)]
                            ),
                            "Reset Mixed" => format!(
                                "Reset current branch to {} (mixed)? Changes remain in your working directory.",
                                &dialog.value[..dialog.value.len().min(7)]
                            ),
                            "Reset Hard" => format!(
                                "Hard reset current branch to {}? All uncommitted changes will be permanently discarded.",
                                &dialog.value[..dialog.value.len().min(7)]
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
                                &dialog.extra[..dialog.extra.len().min(7)]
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
        if let Some(kind) = self.pending_pick.take() {
            self.launch_path_picker(kind, cx);
        }
        if self.session.ignore_whitespace && !self.file.is_empty() && self.whitespace_diff.is_none()
        {
            self.whitespace_diff = Some(self.load_file_diff(true));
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
            let (rows, max_lanes) = compute_graph_lanes(&self.repo.commits);
            self.graph_cache = Some((
                graph_key_id.to_string(),
                graph_key_len,
                std::rc::Rc::new(GraphCache { rows, max_lanes }),
            ));
        }
        if !self.file.is_empty() && self.comparison_data.is_none() {
            let comparison = self
                .whitespace_diff
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .unwrap_or(&self.diff);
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
            self.comparison_data = Some(std::rc::Rc::new(ComparisonData {
                rows,
                row_states,
                hunks,
                hunk_headers,
                changes: diff_change_indices(comparison),
                max_line_no,
                max_line_chars,
                ruler_spans,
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
        } else if self.tab == "Launchpad" || !self.real() {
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
        if modal.is_some() {
            if !self.modal_focus.is_focused(window) {
                self.dragging_text = None;
                self.modal_focus.focus(window);
            }
            let editing_modal = match self.editing {
                Some(Field::PaletteQuery) => self.palette_open,
                Some(Field::GitFlowName) => self.gitflow_open,
                Some(Field::ConfigKey | Field::ConfigVal) => self.git_config_entries.is_some(),
                Some(Field::GrepQuery) => self.grep_open,
                Some(Field::Merge) => self.merge.is_some(),
                Some(Field::Value | Field::Extra) => self.dialog.is_some(),
                _ => false,
            };
            if !editing_modal {
                self.editing = None;
            }
        } else if self.modal_focus.is_focused(window) {
            self.editing = None;
            self.focus.focus(window);
        }
        column()
            .relative()
            .size_full()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .text_size(px(base_font))
            .track_focus(&self.focus)
            .on_action(cx.listener(|app, _: &crate::menu::Preferences, window, cx| {
                if !app.modal_focus.is_focused(window) {
                    app.open_preferences();
                    cx.notify();
                }
            }))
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
            .child(self.toolbar(cx))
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
                        .text_size(px(11.))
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
                                .text_size(px(11.)),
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
                                    .text_size(px(11.)),
                                ),
                            )
                            .child(
                                simple("status-zoom-in", "+", cx, |app| {
                                    app.adjust_zoom(10);
                                })
                                .px_1()
                                .text_color(rgb(MUTED))
                                .text_size(px(11.)),
                            ),
                    )
                    .child(
                        label("LOCAL · NO TELEMETRY", 0xd8f5dc)
                            .bg(rgb(0x284b3a))
                            .px_2()
                            .rounded_sm()
                            .text_size(px(10.)),
                    )
                    .child(label("0.1.0", MUTED).text_size(px(11.))),
            )
            .when(self.repo_menu_open && !self.settings, |root| {
                root.child(
                    div()
                        .id("repo-popover-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.repo_menu_open = false;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(12.))
                                .top(px(92.))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(self.repo_popover(cx)),
                        ),
                )
            })
            .when(self.branch_menu_open && !self.settings, |root| {
                root.child(
                    div()
                        .id("branch-popover-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.branch_menu_open = false;
                                if app.editing == Some(Field::BranchSearch) {
                                    app.editing = None;
                                }
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(136.))
                                .top(px(92.))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(self.branch_popover(cx)),
                        ),
                )
            })
            .when(self.pull_menu_open && !self.settings, |root| {
                root.child(
                    div()
                        .id("pull-popover-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.pull_menu_open = false;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(460.))
                                .top(px(92.))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(self.pull_popover(cx)),
                        ),
                )
            })
            .when_some(self.commit_menu.clone(), |root, menu| {
                let win_w = f32::from(window.viewport_size().width);
                let win_h = f32::from(window.viewport_size().height);
                let left = menu.x.clamp(12., (win_w - 300.).max(12.));
                let top = menu.y.clamp(92., (win_h - 460.).max(92.));
                root.child(
                    div()
                        .id("commit-menu-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.commit_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(self.commit_context_menu(&menu, cx)),
                        ),
                )
            })
            .when_some(self.file_menu.clone(), |root, menu| {
                let left = menu.x.clamp(8., (win_w - 260.).max(8.));
                let top = menu.y.clamp(48., 460.);
                root.child(
                    div()
                        .id("file-ctx-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.file_menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|app, _, _, cx| {
                                app.file_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id("file-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(self.file_context_menu(&menu, cx)),
                        ),
                )
            })
            .when_some(self.ref_menu.clone(), |root, menu| {
                let win_h = f32::from(window.viewport_size().height);
                let left = menu.x.clamp(8., (win_w - 246.).max(8.));
                let top = menu.y.clamp(48., (win_h - 360.).max(48.));
                root.child(
                    div()
                        .id("ref-ctx-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.ref_menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|app, _, _, cx| {
                                app.ref_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id("ref-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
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
                                                    .text_size(px(12.))
                                                    .whitespace_nowrap(),
                                            )
                                            .when(!commit.author_email.is_empty(), |r| {
                                                r.child(
                                                    label(
                                                        format!("<{}>", commit.author_email),
                                                        0x8ab4f8,
                                                    )
                                                    .text_size(px(11.5))
                                                    .truncate(),
                                                )
                                            }),
                                    )
                                    .child(
                                        row()
                                            .gap_1p5()
                                            .child(label("Date:", MUTED).text_size(px(11.)))
                                            .child(
                                                label(date_line, TEXT)
                                                    .text_size(px(11.))
                                                    .truncate(),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .gap_1p5()
                                            .child(label("SHA:", MUTED).text_size(px(11.)))
                                            .child(
                                                label(commit.id.clone(), TEAL)
                                                    .font_family("Menlo")
                                                    .text_size(px(10.5))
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
                    div()
                        .id("tab-ctx-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.tab_menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|app, _, _, cx| {
                                app.tab_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id("tab-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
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
                    div()
                        .id("diff-line-ctx-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                app.diff_line_menu = None;
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|app, _, _, cx| {
                                app.diff_line_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id("diff-line-ctx-popup")
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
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
                                                            app.action(primary_label, &[]);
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
                                            .text_size(px(12.5))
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
                                                                app.action(discard_label, &[]);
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
                                                .text_size(px(12.5))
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
                                                .text_size(px(13.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .truncate(),
                                        )
                                        .when(!toast.content.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .text_size(px(11.5))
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
                                            .text_size(px(11.))
                                            .text_color(rgb(MUTED)),
                                        ),
                                )
                        })),
                )
            })
            .when_some(modal, |root, modal| {
                root.child(gpui::deferred(
                    div()
                        .id("modal-backdrop")
                        .track_focus(&self.modal_focus)
                        .occlude()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(0x00000075))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll_wheel(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(modal),
                ))
            })
    }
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

fn parse_ref_pills(refs: &str) -> (Vec<RefPill>, bool) {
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
        } else if raw.contains('/') && !raw.starts_with("refs/") {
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

fn compute_graph_lanes(commits: &[git::Commit]) -> (Vec<GraphRow>, usize) {
    let positions: std::collections::HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(index, commit)| (commit.id.as_str(), index))
        .collect();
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
        let matching: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| (*slot == Some(commit.id.as_str())).then_some(i))
            .collect();
        let lane = if let Some(&first) = matching.first() {
            first
        } else {
            lanes
                .iter()
                .position(Option::is_none)
                .unwrap_or(lanes.len())
        };
        if lane == lanes.len() {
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
            // Keep first-parent lineage straight on the current lane so the main trunk never drifts.
            let target = if parent_idx == 0 && lanes[lane].is_none() {
                lane
            } else if let Some(existing) = lanes.iter().position(|slot| *slot == Some(parent.as_str())) {
                existing
            } else if lanes[lane].is_none() {
                lane
            } else {
                lanes
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(lanes.len())
            };
            if target == lanes.len() {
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

pub(super) struct ComparisonData {
    rows: Vec<ComparisonRow>,
    row_states: Vec<(syntax::HighlightState, syntax::HighlightState)>,
    hunks: Vec<usize>,
    hunk_headers: Vec<String>,
    changes: std::collections::HashMap<(bool, usize), usize>,
    max_line_no: usize,
    max_line_chars: usize,
    ruler_spans: Vec<(usize, usize, bool, bool)>,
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
        let (rows, max_lanes) = compute_graph_lanes(&commits);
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
        file_entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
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
