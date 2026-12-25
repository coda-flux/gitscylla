use super::*;

#[derive(Clone)]
struct TabDrag {
    tab: WorkspaceTab,
    title: String,
    source: gpui::AnyWindowHandle,
    native_preview: bool,
}

impl Render for TabDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(240.))
            .px_3()
            .py_1()
            .rounded_sm()
            .bg(rgb(HEADER))
            .text_size(crate::tpx(12.5))
            .text_color(rgb(TEXT))
            .truncate()
            .child(self.title.clone())
            .when(self.native_preview, |preview| preview.opacity(0.))
    }
}

#[derive(Default)]
struct TabDropLayout {
    area: Option<gpui::Bounds<gpui::Pixels>>,
    tabs: Vec<gpui::Bounds<gpui::Pixels>>,
    empty_marker: Option<gpui::Bounds<gpui::Pixels>>,
}

impl TabDropLayout {
    fn slot_at(&self, position: gpui::Point<gpui::Pixels>) -> Option<usize> {
        self.area.filter(|area| area.contains(&position))?;
        Some(self.tabs.partition_point(|tab| tab.center().x <= position.x))
    }

    fn marker_at(&self, slot: usize) -> Option<gpui::Bounds<gpui::Pixels>> {
        let previous = slot.checked_sub(1).and_then(|index| self.tabs.get(index));
        let next = self.tabs.get(slot);
        let Some(tab) = next.or(previous) else {
            return self.empty_marker;
        };
        let x = match (previous, next) {
            (Some(left), Some(right)) => (left.right() + right.left()) / 2.,
            (Some(left), None) => left.right() + px(1.),
            _ => tab.left() - px(1.),
        };
        Some(gpui::Bounds::new(
            gpui::point(x - px(1.5), tab.top() + px(3.)),
            gpui::size(px(3.), tab.size.height - px(6.)),
        ))
    }
}

/// The branch comes first, then anything unusual, then the folder unless it only repeats the branch.
pub(crate) fn worktree_row_text(tree: &git::Worktree) -> String {
    let commit: String = tree.head.chars().take(7).collect();
    let mut parts = vec![match &tree.branch {
        Some(branch) => branch.clone(),
        None if tree.bare => "bare repository".into(),
        None => format!("no branch, at {commit}"),
    }];
    let repeated = tree.branch.as_deref().is_some_and(|branch| {
        crate::app::worktree_actions::worktree_folder_name(branch) == tree.name()
    });
    for (shown, text) in [(tree.missing, "missing"), (tree.locked.is_some(), "locked"), (tree.main, "main worktree")] {
        if shown {
            parts.push(text.into());
        }
    }
    if !repeated && !tree.main {
        parts.push(tree.name().to_owned());
    }
    parts.join("  ·  ")
}

impl App {
    pub(super) fn toolbar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let name = if self.real() {
            git::name(&self.repo.root)
        } else {
            "No repository".into()
        };
        let tab_order = self.ordered_tabs();
        let window_handle = window.window_handle();
        let tab_bar_h = self.session.preferences.ui_metrics.tab_bar_h;
        let toolbar_h = self.session.preferences.ui_metrics.toolbar_h;
        let toolbar_font = self.session.preferences.ui_metrics.toolbar_font;
        let tab_bar_bg = 0x2b2d34;
        let tab_start = if crate::platform::has_macos_traffic_lights() { 110. } else { 46. };
        let folder_left = tab_start - 34.;
        let repository_management_active = self.tab == "Repository Management" && !self.settings;
        let launchpad_active = self.tab == "Launchpad" && !self.settings;
        let launchpad_left = folder_left + 32.;
        let tab_midpoints = self.tab_midpoints.clone();
        let measured_tabs = tab_order.clone();
        let finish_tab_drag = std::rc::Rc::new(cx.listener(
            move |app, event: &gpui::MouseUpEvent, window, cx| {
                if event.button != gpui::MouseButton::Left {
                    return;
                }
                let Some(drag) = cx.active_drag_value::<TabDrag>().cloned() else {
                    return;
                };
                cx.refresh_windows();
                let position = event.position;
                let near_tab_bar = position.x >= px(0.)
                    && position.x < window.viewport_size().width
                    && position.y >= px(0.)
                    && position.y <= px(tab_bar_h + 10.);
                let over_source = !cfg!(target_os = "macos") || window.pointer_over_window().is_some();
                if drag.source != window.window_handle() || (near_tab_bar && over_source) {
                    return;
                }
                let tab = drag.tab;
                cx.stop_propagation();
                cx.defer_in(window, move |app, window, cx| {
                    app.drop_tab_outside_bar(tab, !near_tab_bar, window, cx);
                });
                app.hovered_tab = None;
                cx.notify();
            },
        ));
        let finish_outside = finish_tab_drag.clone();
        let drop_layout = std::rc::Rc::new(std::cell::RefCell::new(TabDropLayout::default()));
        let measure_drop_layout = drop_layout.clone();
        let paint_drop_layout = drop_layout.clone();
        let tabs = div()
            .relative()
            .on_children_prepainted(move |bounds, _, _| {
                let mut layout = measure_drop_layout.borrow_mut();
                let after_tabs = 1 + measured_tabs.len();
                let leading = bounds[0];
                let plus = bounds[after_tabs];
                layout.empty_marker = Some(gpui::Bounds::new(
                    gpui::point(leading.right() - px(0.5), plus.top() + px(3.)),
                    gpui::size(px(3.), plus.size.height - px(6.)),
                ));
                layout.tabs.clear();
                layout.tabs.extend_from_slice(&bounds[1..after_tabs]);
                layout.area = layout.tabs.first().map(|first| {
                    let left = leading.right();
                    let right = plus.right();
                    gpui::Bounds::new(
                        gpui::point(left, px(0.)),
                        gpui::size(right - left, first.bottom()),
                    )
                });
                *tab_midpoints.borrow_mut() = measured_tabs
                    .iter()
                    .cloned()
                    .zip(layout.tabs.iter().map(|bounds| bounds.center().x))
                    .collect();
            })
            .on_drag_move::<TabDrag>(|_, _, cx| cx.refresh_windows())
            .on_drop(cx.listener(move |app, drag: &TabDrag, window, cx| {
                if drag.source != window_handle {
                    return;
                }
                if let Some(slot) = drop_layout.borrow().slot_at(window.mouse_position()) {
                    app.reorder_tabs(&drag.tab, slot);
                    cx.notify();
                }
            }))
            .flex()
            .items_end()
            .h(px(tab_bar_h))
            .flex_shrink_0()
            .pl(px(if crate::platform::has_macos_traffic_lights() { 76. } else { 12. }))
            .pr_3()
            .gap(px(2.))
            .bg(rgb(tab_bar_bg))
            .capture_any_mouse_up(move |event, window, cx| finish_tab_drag(event, window, cx))
            .on_mouse_up_out(gpui::MouseButton::Left, move |event, window, cx| {
                finish_outside(event, window, cx);
            })
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr_1()
                    .child(
                        div()
                            .id("repository-management")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgb(if repository_management_active { PANEL } else { tab_bar_bg }))
                            .when(!repository_management_active, |button| {
                                button.hover(|style| style.bg(rgb(0x2b303b)))
                            })
                            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                if *hovered {
                                    app.hovered_tab = Some((HoveredTab::RepositoryManagement, folder_left));
                                } else if matches!(app.hovered_tab, Some((HoveredTab::RepositoryManagement, _))) {
                                    app.hovered_tab = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.show_repository_management();
                                cx.notify();
                            }))
                            .child(icons::icon("icons/folder.svg", 15., if repository_management_active { TEXT } else { MUTED })),
                    )
                    .child(
                        div()
                            .id("launchpad-tab")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgb(if launchpad_active { PANEL } else { tab_bar_bg }))
                            .when(!launchpad_active, |button| {
                                button.hover(|style| style.bg(rgb(0x2b303b)))
                            })
                            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                if *hovered {
                                    app.hovered_tab = Some((HoveredTab::Launchpad, launchpad_left));
                                } else if matches!(app.hovered_tab, Some((HoveredTab::Launchpad, _))) {
                                    app.hovered_tab = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.show_launchpad();
                                cx.notify();
                            }))
                            .child(icons::icon(
                                "icons/cloud.svg",
                                15.,
                                if launchpad_active { TEAL } else { MUTED },
                            )),
                    ),
            )
            .children(tab_order.into_iter().enumerate().map(|(idx, tab)| {
                let (title, element) = match &tab {
                    WorkspaceTab::Repo(path) => {
                        let title = git::name(path);
                        let is_active = path == &self.repo.root || path == &self.session.active;
                        let open_path = path.clone();
                        let close_path = path.clone();
                        let ctx_path = path.clone();
                        let hover_path = path.clone();
                        let est_left = tab_start + (idx as f32) * 116.;
                        let selected = is_active && self.in_repo_view() && !self.settings;
                        let tab_bg = if selected { HEADER } else { tab_bar_bg };
                        let element = div()
                            .id(SharedString::from(format!("repo-tab:{path}")))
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
                                label(title.clone(), if selected { TEXT } else { MUTED })
                                    .text_size(crate::tpx(12.5))
                                    .whitespace_nowrap(),
                            )
                            .when(!path.is_empty(), |tab| {
                                tab.child(
                                    div()
                                        .id("close-tab")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(18.))
                                        .rounded_sm()
                                        .text_size(crate::tpx(13.))
                                        .text_color(rgb(MUTED))
                                        .hover(|s| s.bg(rgb(0x414857)).text_color(rgb(TEXT)))
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            cx.stop_propagation();
                                            app.close_repo_tab(&close_path, window, cx);
                                            cx.notify();
                                        }))
                                        .child("×"),
                                )
                            });
                        (title, element)
                    }
                    WorkspaceTab::Document(doc) => {
                        let doc = *doc;
                        let title = self.doc_tab_title(doc);
                        let selected = self.active_doc_tab() == Some(doc);
                        let icon = match doc {
                            DocTab::GitLabMr => "icons/code.svg",
                            DocTab::GitLabPipeline => "icons/actions.svg",
                            DocTab::GitLabIssue => "icons/list.svg",
                            DocTab::AiResult => "icons/toast-info.svg",
                        };
                        let tab_bg = if selected { HEADER } else { tab_bar_bg };
                        let element = div()
                            .id(("doc-tab", doc as usize))
                            .flex()
                            .items_center()
                            .h(px(32.))
                            .max_w(px(240.))
                            .pl_3()
                            .pr_2()
                            .gap_2()
                            .rounded_t(px(6.))
                            .bg(rgb(tab_bg))
                            .cursor_pointer()
                            .when(!selected, |t| t.hover(|s| s.bg(rgb(0x262b35))))
                            .on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |app, _, window, cx| {
                                app.close_doc_tab(doc, window, cx);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.activate_doc_tab(doc);
                                cx.notify();
                            }))
                            .child(icons::icon(icon, 13., if selected { TEXT } else { MUTED }))
                            .child(
                                label(title.clone(), if selected { TEXT } else { MUTED })
                                    .text_size(crate::tpx(12.5))
                                    .whitespace_nowrap()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                div()
                                    .id(("close-doc-tab", doc as usize))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .size(px(18.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(13.))
                                    .text_color(rgb(MUTED))
                                    .hover(|s| s.bg(rgb(0x414857)).text_color(rgb(TEXT)))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        cx.stop_propagation();
                                        app.close_doc_tab(doc, window, cx);
                                        cx.notify();
                                    }))
                                    .child("×"),
                            );
                        (title, element)
                    }
                };
                let source = cx.entity().downgrade();
                element
                    .on_drag(
                        TabDrag {
                            tab: tab.clone(),
                            title,
                            source: window_handle,
                            native_preview: false,
                        },
                        move |drag, offset, window, cx| {
                            let _ = source.update(cx, |app, cx| {
                                app.hovered_tab = None;
                                app.tab_menu = None;
                                cx.notify();
                            });
                            let mut preview = drag.clone();
                            preview.native_preview = window.begin_text_drag_preview(
                                &drag.title,
                                offset,
                                HEADER,
                                TEXT,
                                crate::tpx(12.5),
                            );
                            cx.refresh_windows();
                            cx.new(|_| preview)
                        },
                    )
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
                            .text_size(crate::tpx(15.))
                            .text_color(rgb(MUTED))
                            .hover(|s| s.bg(rgb(0x2b303b)).text_color(rgb(TEXT)))
                            .on_hover(cx.listener({
                                let plus_left = tab_start + (self.session.open_tabs.len() as f32) * 116.;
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
                                app.show_repository_management();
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
                            .child(label("GitScylla", MUTED).text_size(crate::tpx(12.))),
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
            )
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        let Some(drag) = cx.active_drag_value::<TabDrag>() else {
                            return;
                        };
                        let layout = paint_drop_layout.borrow();
                        let slot = if drag.source == window_handle {
                            if drag.native_preview && window.pointer_over_window().is_none() {
                                return;
                            }
                            layout.slot_at(window.mouse_position())
                        } else {
                            App::incoming_tab_position(window, tab_bar_h).map(|position| {
                                layout.tabs.partition_point(|tab| tab.center().x <= position.x)
                            })
                        };
                        if let Some(marker) = slot.and_then(|slot| layout.marker_at(slot)) {
                            window.paint_quad(gpui::fill(marker, rgb(TEAL)));
                        }
                    },
                )
                .absolute()
                .inset_0(),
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
                        .text_size(crate::tpx(toolbar_font))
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
        if !self.settings && self.in_repo_view() {
            bar = bar.child(
                row()
                    .h(px(toolbar_h))
                    .bg(rgb(HEADER))
                    .px(px(self.session.preferences.ui_metrics.panel_pad))
                    .gap_1()
                    .child(
                        column()
                            .max_w(px(138.))
                            .child(label("repository", MUTED).text_size(crate::tpx(11.)))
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
                            .child(label("branch", MUTED).text_size(crate::tpx(11.)))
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
                        let pb = self.pull_btn_bounds.clone();
                        row()
                            .relative()
                            .h_full()
                            .child(
                                gpui::canvas(
                                    move |bounds, _, _| {
                                        pb.set((
                                            f32::from(bounds.origin.x),
                                            f32::from(bounds.origin.y + bounds.size.height) + 4.,
                                        ));
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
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
                    .child(icon_btn("Branch", "Branch", "icons/branch.svg", self.real(), false, |app| {
                        app.dialog("Create branch", "")
                    }))
                    .child(icon_btn(
                        "Stash",
                        "Stash",
                        "icons/stash.svg",
                        self.real() && self.repo.change_count() > 0 && !self.repo.has_conflicts(),
                        false,
                        |app| {
                            if app.repo.has_conflicts() {
                                app.notice = "Resolve conflicted files before stashing changes.".into();
                                app.error = true;
                                return;
                            }
                            app.action("Save stash", &["stash", "push", "--include-untracked"]);
                        },
                    ))
                    .child(icon_btn(
                        "Pop",
                        "Pop",
                        "icons/pop.svg",
                        self.real() && !self.repo.stashes.is_empty() && !self.repo.has_conflicts(),
                        false,
                        |app| {
                            if app.repo.has_conflicts() {
                                app.notice = "Resolve conflicted files before popping a stash.".into();
                                app.error = true;
                                return;
                            }
                            app.dialog("Pop stash", "stash@{0}");
                        },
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

    pub(super) fn toolbar_prompt_banner(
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
                        .child(label(msg, TEXT).text_size(crate::tpx(12.5)))
                        .child(
                            row()
                                .id("prompt-add-remote-yes")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0x2d6cdf))
                                .hover(|s| s.bg(rgb(0x3b7bf0)))
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(0xffffff))
                                .child("Yes")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    app.dialog("Add remote", "origin");
                                    cx.notify();
                                })),
                        )
                        .child(
                            row()
                                .id("prompt-add-remote-cancel")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0xd9413d))
                                .hover(|s| s.bg(rgb(0xe6534f)))
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(0xffffff))
                                .child("Cancel")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    app.pending_intent_after_add_remote = None;
                                    cx.notify();
                                })),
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
                            .child(label(msg, TEXT).text_size(crate::tpx(12.5)))
                            .child(
                                row()
                                    .id("upstream-remote-select")
                                    .h(px(28.))
                                    .min_w(px(110.))
                                    .px_2p5()
                                    .rounded(px(3.))
                                    .cursor_pointer()
                                    .bg(rgb(0x181c24))
                                    .border_1()
                                    .border_color(rgb(0x3f4656))
                                    .hover(|s| s.border_color(rgb(0x5b657a)))
                                    .justify_between()
                                    .gap_2()
                                    .child(label(remote.clone(), TEXT).text_size(crate::tpx(12.)))
                                    .child(icons::icon("icons/caret-down.svg", 11., MUTED))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(crate::ToolbarPrompt::SetUpstream {
                                            remote_dropdown_open,
                                            ..
                                        }) = &mut app.toolbar_prompt
                                        {
                                            *remote_dropdown_open = !*remote_dropdown_open;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                label("/", TEXT)
                                    .text_size(crate::tpx(14.))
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
                                        .text_size(crate::tpx(11.5))
                                        .whitespace_nowrap(),
                                )
                            })
                            .child(
                                row()
                                    .id("upstream-prompt-submit")
                                    .h(px(28.))
                                    .px_3()
                                    .rounded(px(3.))
                                    .cursor_pointer()
                                    .bg(rgb(0x09944a))
                                    .hover(|s| s.bg(rgb(0x10b35a)))
                                    .text_size(crate::tpx(12.))
                                    .text_color(rgb(0xffffff))
                                    .child("Submit")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.submit_toolbar_prompt();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                row()
                                    .id("upstream-prompt-cancel")
                                    .h(px(28.))
                                    .px_3()
                                    .rounded(px(3.))
                                    .cursor_pointer()
                                    .bg(rgb(0xd9413d))
                                    .hover(|s| s.bg(rgb(0xe6534f)))
                                    .text_size(crate::tpx(12.))
                                    .text_color(rgb(0xffffff))
                                    .child("Cancel")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.toolbar_prompt = None;
                                        if app.editing == Some(Field::UpstreamBranch) {
                                            app.editing = None;
                                        }
                                        cx.notify();
                                    })),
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
                            .child(label("Select remote:", MUTED).text_size(crate::tpx(11.5)))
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
                                .text_size(crate::tpx(11.5))
                            })),
                    );
                }
                container
            }
            crate::ToolbarPrompt::PushRejected {
                branch,
                remote,
                remote_branch,
                stale_lease,
            } => {
                let is_current_branch = !self.is_detached_head() && self.repo.branch == branch;
                let destination = remote_branch.as_deref().unwrap_or(&branch);
                let msg = if stale_lease {
                    format!("Remote branch {destination} changed. Fetch and review its commits before pushing again.")
                } else {
                    format!("Push rejected. Review {destination} before replacing its history with {branch}.")
                };
                let branch_for_switch = branch.clone();
                let branch_for_force = branch.clone();
                let remote_for_force = remote.clone();
                let remote_branch_for_force = remote_branch.clone();
                column().w_full().child(
                    row()
                        .id("toolbar-prompt-push-rejected")
                        .w_full()
                        .min_h(px(38.))
                        .px_4()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .justify_center()
                        .bg(rgb(0x3a2629))
                        .border_b_1()
                        .border_color(rgb(0x7d3b42))
                        .child(label(msg, TEXT).text_size(crate::tpx(12.)))
                        .child(if is_current_branch {
                            row()
                                .id("push-rejected-pull")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0x2d6cdf))
                                .hover(|s| s.bg(rgb(0x3b7bf0)))
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(0xffffff))
                                .child("Pull")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    let mode = match app.session.pull_mode {
                                        crate::PullMode::FetchAll => crate::PullMode::PullMerge,
                                        other => other,
                                    };
                                    app.execute_specific_pull_mode(mode);
                                    cx.notify();
                                }))
                        } else {
                            let switch_lbl = format!("Switch to {branch}");
                            row()
                                .id("push-rejected-switch")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0x2d6cdf))
                                .hover(|s| s.bg(rgb(0x3b7bf0)))
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(0xffffff))
                                .child(switch_lbl)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    app.action("Checkout branch", &["switch", "--", &branch_for_switch]);
                                    cx.notify();
                                }))
                        })
                        .child(
                            row()
                                .id("push-rejected-force")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(if stale_lease { 0x2d6cdf } else { 0xb4690e }))
                                .hover(move |s| {
                                    s.bg(rgb(if stale_lease { 0x3b7bf0 } else { 0xcf7c17 }))
                                })
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(0xffffff))
                                .child(if stale_lease {
                                    "Fetch"
                                } else {
                                    "Force Push (with lease)"
                                })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    if stale_lease {
                                        if let Some(remote) = remote_for_force.as_deref() {
                                            app.action("Fetch", &["fetch", "--no-prune", "--", remote]);
                                        } else {
                                            app.action("Fetch", &["fetch", "--all", "--no-prune"]);
                                        }
                                    } else if let (Some(r), Some(rb)) = (
                                        remote_for_force.as_deref(),
                                        remote_branch_for_force.as_deref(),
                                    ) {
                                        app.push_branch_to_target(&branch_for_force, r, rb, true);
                                    } else {
                                        app.push_branch(&branch_for_force, true);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            row()
                                .id("push-rejected-cancel")
                                .h(px(26.))
                                .px_3()
                                .rounded(px(3.))
                                .cursor_pointer()
                                .bg(rgb(0x3c414d))
                                .hover(|s| s.bg(rgb(0x4b5160)))
                                .text_size(crate::tpx(12.))
                                .text_color(rgb(TEXT))
                                .child("Cancel")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.toolbar_prompt = None;
                                    cx.notify();
                                })),
                        ),
                )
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

    pub(super) fn sidebar_rail(&self, cx: &Context<Self>) -> Div {
        let remote_count = if !self.repo.remote_branches.is_empty() {
            self.repo.remote_branches.len()
        } else {
            self.remote_names().len()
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
                    .child(label(count.to_string(), MUTED).text_size(crate::tpx(10.)))
            }))
    }

    pub(super) fn sidebar(&self, cx: &Context<Self>) -> Div {
        let has_remote_branches = !self.repo.remote_branches.is_empty();
        let remote_entries = if has_remote_branches {
            self.repo.remote_branches.clone()
        } else {
            self.remote_names()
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
                                                .child(label(group, MUTED).text_size(crate::tpx(11.5)))
                                                .child(spacer())
                                                .child(
                                                    label(count.to_string(), MUTED)
                                                        .text_size(crate::tpx(11.)),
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
                                            .filter(|entry| {
                                                entry.to_lowercase().contains(&filter)
                                                    || group == "WORKTREES"
                                                        && self.repo.worktrees.iter().any(|tree| {
                                                            tree.path == *entry
                                                                && tree.branch.as_ref().is_some_and(|branch| {
                                                                    branch.to_lowercase().contains(&filter)
                                                                })
                                                        })
                                            })
                                            .collect();
                                        let is_branch_group = group == "LOCAL" || group == "REMOTE";
                                        let build_ref_leaf = |index: usize,
                                                              entry: String,
                                                              leaf_name: String,
                                                              depth: usize| {
                                            let target = entry.clone();
                                            let is_current =
                                                (group == "LOCAL" && entry == self.repo.branch)
                                                    || (group == "WORKTREES" && entry == self.repo.root);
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
                                                    .map_or(leaf_name, worktree_row_text)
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
                                                                let folder = match group {
                                                                    "LOCAL" => "heads",
                                                                    "REMOTE" => "remotes",
                                                                    _ => "tags",
                                                                };
                                                                app.jump_to_ref(&format!("refs/{folder}/{target}"));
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
                                                                app.open_worktree(&target);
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
                                                        r.child(label("✓", GREEN).text_size(crate::tpx(11.)))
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
                                        if group == "REMOTE" && !has_remote_branches {
                                            for (r_idx, remote_name) in filtered.iter().enumerate() {
                                                let r_ctx = remote_name.clone();
                                                let r_fetch = remote_name.clone();
                                                items.push(
                                                    row()
                                                        .h(px(25.))
                                                        .w_full()
                                                        .flex_shrink_0()
                                                        .pl_3()
                                                        .pr_2()
                                                        .hover(|s| s.bg(rgb(0x2b313e)))
                                                        .child(
                                                            simple(("sb-remote-only", r_idx), "", cx, move |app| {
                                                                app.action("Fetch remote", &["fetch", "--", &r_fetch]);
                                                            })
                                                            .flex_1()
                                                            .min_w_0()
                                                            .h_full()
                                                            .gap_1p5()
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Right,
                                                                cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                                                    app.commit_menu = None;
                                                                    app.file_menu = None;
                                                                    app.tab_menu = None;
                                                                    app.ref_menu = Some(RefContextMenu {
                                                                        kind: "Remote actions",
                                                                        value: r_ctx.clone(),
                                                                        x: f32::from(ev.position.x),
                                                                        y: f32::from(ev.position.y) + 6.,
                                                                    });
                                                                    cx.notify();
                                                                }),
                                                            )
                                                            .child(icons::icon("icons/cloud.svg", 13., MUTED))
                                                            .child(
                                                                label(remote_name.clone(), TEXT)
                                                                    .text_size(crate::tpx(12.))
                                                                    .truncate()
                                                                    .flex_1(),
                                                            ),
                                                        )
                                                        .into_any_element(),
                                                );
                                            }
                                        } else if is_branch_group {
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
                                                                            .text_size(crate::tpx(11.5))
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .truncate(),
                                                                    )
                                                                    .child(
                                                                        label(file_count.to_string(), MUTED)
                                                                            .text_size(crate::tpx(10.5)),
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
                    .when(
                        matches!(
                            self.gitlab_repo_state,
                            gitlab::GitLabRepoState::Connected { .. }
                        ),
                        |sb| {
                            let filter_q = self.ref_filter.trim().to_lowercase();
                            let connected_user = self
                                .session
                                .preferences
                                .gitlab
                                .connected_username
                                .as_deref()
                                .unwrap_or("");
                            let filtered_mrs: Vec<gitlab::GitLabMergeRequest> = self
                                .gitlab_mrs
                                .iter()
                                .filter(|mr| match self.gitlab_mrs_filter {
                                    "Draft" => mr.is_draft(),
                                    "Assigned" => mr.is_assigned_to(connected_user),
                                    _ => true,
                                })
                                .filter(|mr| {
                                    filter_q.is_empty()
                                        || mr.title.to_lowercase().contains(&filter_q)
                                        || mr.source_branch.to_lowercase().contains(&filter_q)
                                        || format!("!{}", mr.iid).contains(&filter_q)
                                })
                                .cloned()
                                .collect();
                            let mr_count = self.gitlab_mrs.len();
                            sb.child(
                                column()
                                    .w_full()
                                    .flex_shrink_0()
                                    .border_t_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        row()
                                            .id("sec-hdr-gitlab-mrs")
                                            .h(px(28.))
                                            .px_2()
                                            .gap_1p5()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(rgb(0x282d38)))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|app, _, _, cx| {
                                                    app.gitlab_mrs_open = !app.gitlab_mrs_open;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icons::icon(
                                                if self.gitlab_mrs_open {
                                                    "icons/chevron-down.svg"
                                                } else {
                                                    "icons/chevron-right.svg"
                                                },
                                                11.,
                                                MUTED,
                                            ))
                                            .child(icons::icon("icons/cloud.svg", 12., TEAL))
                                            .child(
                                                label("MERGE REQUESTS", MUTED)
                                                    .text_size(crate::tpx(11.))
                                                    .flex_1()
                                                    .truncate(),
                                            )
                                            .child(
                                                label(
                                                    if self.gitlab_mrs_loading {
                                                        "…".to_string()
                                                    } else {
                                                        mr_count.to_string()
                                                    },
                                                    MUTED,
                                                )
                                                .text_size(crate::tpx(10.5)),
                                            )
                                            .child(
                                                div()
                                                    .id("gitlab-mrs-refresh")
                                                    .px_1()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .hover(|st| st.bg(rgb(0x343c4b)).text_color(rgb(TEXT)))
                                                    .text_size(crate::tpx(11.))
                                                    .text_color(rgb(MUTED))
                                                    .child("↻")
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(|app, _, _, cx| {
                                                            cx.stop_propagation();
                                                            app.fetch_gitlab_merge_requests();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            ),
                                    )
                                    .when(self.gitlab_mrs_open, |sec| {
                                        sec.child(
                                            row().px_2().pb_1().gap_1().children(
                                                ["All", "Draft", "Assigned"]
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(fi, mode)| {
                                                        let active =
                                                            self.gitlab_mrs_filter == mode;
                                                        simple(
                                                            ("gitlab-mr-filter", fi),
                                                            mode,
                                                            cx,
                                                            move |app| {
                                                                app.gitlab_mrs_filter = mode;
                                                            },
                                                        )
                                                        .px_1p5()
                                                        .py(px(1.))
                                                        .rounded_sm()
                                                        .text_size(crate::tpx(10.))
                                                        .bg(rgb(if active {
                                                            SELECTED
                                                        } else {
                                                            PANEL
                                                        }))
                                                        .text_color(rgb(if active {
                                                            TEAL
                                                        } else {
                                                            MUTED
                                                        }))
                                                    }),
                                            ),
                                        )
                                        .child(
                                            column()
                                                .id("gitlab-mrs-list")
                                                .max_h(px(self.session.preferences.ui_metrics.gitlab_list_max_h))
                                                .overflow_y_scroll()
                                                .pb_1()
                                                .when_some(
                                                    self.gitlab_mrs_error.as_ref(),
                                                    |list, err| {
                                                        list.child(
                                                            label(err.clone(), 0xe88b8b)
                                                                .px_2p5()
                                                                .py_1()
                                                                .text_size(crate::tpx(11.)),
                                                        )
                                                    },
                                                )
                                                .when(
                                                    filtered_mrs.is_empty()
                                                        && self.gitlab_mrs_error.is_none(),
                                                    |list| {
                                                        list.child(
                                                            label(
                                                                if self.gitlab_mrs_loading {
                                                                    "Loading merge requests…"
                                                                } else {
                                                                    "No matching merge requests"
                                                                },
                                                                MUTED,
                                                            )
                                                            .px_2p5()
                                                            .py_1()
                                                            .text_size(crate::tpx(11.)),
                                                        )
                                                    },
                                                )
                                                .children(filtered_mrs.into_iter().enumerate().map(
                                                    |(mr_idx, mr)| {
                                                        let mr_click = mr.clone();
                                                        let is_draft = mr.is_draft();
                                                        let mr_pipe_badge = mr.sha.as_ref().and_then(|sha| {
                                                            self.gitlab_pipelines_by_sha
                                                                .get(sha)
                                                                .and_then(|list| list.first())
                                                                .map(|p| p.status_display())
                                                        });
                                                        let branch_summary = format!(
                                                            "{} → {}",
                                                            mr.source_branch, mr.target_branch
                                                        );
                                                        column()
                                                            .id(("gitlab-mr-row", mr_idx))
                                                            .px_2p5()
                                                            .py_1()
                                                            .gap(px(1.))
                                                            .cursor_pointer()
                                                            .hover(|st| st.bg(rgb(0x282d38)))
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(move |app, _, _, cx| {
                                                                    app.open_gitlab_mr(
                                                                        mr_click.clone(),
                                                                    );
                                                                    cx.notify();
                                                                }),
                                                            )
                                                            .child(
                                                                row()
                                                                    .gap_1()
                                                                    .items_center()
                                                                    .child(
                                                                        label(
                                                                            format!("!{}", mr.iid),
                                                                            TEAL,
                                                                        )
                                                                        .text_size(crate::tpx(11.))
                                                                        .flex_shrink_0(),
                                                                    )
                                                                    .when_some(mr_pipe_badge, |r, (sym, _, fg, bg)| {
                                                                        r.child(
                                                                            label(sym, fg)
                                                                                .text_size(crate::tpx(9.5))
                                                                                .px_1()
                                                                                .rounded_sm()
                                                                                .bg(rgb(bg))
                                                                                .flex_shrink_0(),
                                                                        )
                                                                    })
                                                                    .when(is_draft, |r| {
                                                                        r.child(
                                                                            label(
                                                                                "Draft",
                                                                                0xe0b25c,
                                                                            )
                                                                            .text_size(crate::tpx(9.5))
                                                                            .px_1()
                                                                            .rounded_sm()
                                                                            .bg(rgb(0x3a3220))
                                                                            .flex_shrink_0(),
                                                                        )
                                                                    })
                                                                    .child(
                                                                        label(mr.title, TEXT)
                                                                            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_list_font))
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .truncate(),
                                                                    ),
                                                            )
                                                            .child(
                                                                label(branch_summary, MUTED)
                                                                    .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_list_meta_font))
                                                                    .truncate(),
                                                            )
                                                    },
                                                )),
                                        )
                                    }),
                            )
                            .child({
                                let filtered_issues: Vec<gitlab::GitLabIssue> = self
                                    .gitlab_issues
                                    .iter()
                                    .filter(|iss| match self.gitlab_issues_filter {
                                        "Assigned" => iss.is_assigned_to(connected_user),
                                        _ => true,
                                    })
                                    .filter(|iss| {
                                        filter_q.is_empty()
                                            || iss.title.to_lowercase().contains(&filter_q)
                                            || format!("#{}", iss.iid).contains(&filter_q)
                                            || iss
                                                .labels
                                                .iter()
                                                .any(|l| l.to_lowercase().contains(&filter_q))
                                    })
                                    .cloned()
                                    .collect();
                                let issue_count = self.gitlab_issues.len();
                                column()
                                    .w_full()
                                    .flex_shrink_0()
                                    .border_t_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        row()
                                            .id("sec-hdr-gitlab-issues")
                                            .h(px(28.))
                                            .px_2()
                                            .gap_1p5()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(rgb(0x282d38)))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|app, _, _, cx| {
                                                    app.gitlab_issues_open =
                                                        !app.gitlab_issues_open;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icons::icon(
                                                if self.gitlab_issues_open {
                                                    "icons/chevron-down.svg"
                                                } else {
                                                    "icons/chevron-right.svg"
                                                },
                                                11.,
                                                MUTED,
                                            ))
                                            .child(icons::icon("icons/list.svg", 12., TEAL))
                                            .child(
                                                label("ISSUES", MUTED)
                                                    .text_size(crate::tpx(11.))
                                                    .flex_1()
                                                    .truncate(),
                                            )
                                            .child(
                                                label(
                                                    if self.gitlab_issues_loading {
                                                        "…".to_string()
                                                    } else {
                                                        issue_count.to_string()
                                                    },
                                                    MUTED,
                                                )
                                                .text_size(crate::tpx(10.5)),
                                            )
                                            .child(
                                                div()
                                                    .id("gitlab-issues-refresh")
                                                    .px_1()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .hover(|st| st.bg(rgb(0x343c4b)).text_color(rgb(TEXT)))
                                                    .text_size(crate::tpx(11.))
                                                    .text_color(rgb(MUTED))
                                                    .child("↻")
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(|app, _, _, cx| {
                                                            cx.stop_propagation();
                                                            app.fetch_gitlab_issues();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            ),
                                    )
                                    .when(self.gitlab_issues_open, |sec| {
                                        sec.child(
                                            row().px_2().pb_1().gap_1().children(
                                                ["Open", "Assigned", "Closed"]
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(fi, mode)| {
                                                        let active =
                                                            self.gitlab_issues_filter == mode;
                                                        simple(
                                                            ("gitlab-issue-filter", fi),
                                                            mode,
                                                            cx,
                                                            move |app| {
                                                                let prev_closed =
                                                                    app.gitlab_issues_filter
                                                                        == "Closed";
                                                                app.gitlab_issues_filter = mode;
                                                                if prev_closed != (mode == "Closed")
                                                                {
                                                                    app.fetch_gitlab_issues();
                                                                }
                                                            },
                                                        )
                                                        .px_1p5()
                                                        .py(px(1.))
                                                        .rounded_sm()
                                                        .text_size(crate::tpx(10.))
                                                        .bg(rgb(if active {
                                                            SELECTED
                                                        } else {
                                                            PANEL
                                                        }))
                                                        .text_color(rgb(if active {
                                                            TEAL
                                                        } else {
                                                            MUTED
                                                        }))
                                                    }),
                                            ),
                                        )
                                        .child(
                                            column()
                                                .id("gitlab-issues-list")
                                                .max_h(px(self.session.preferences.ui_metrics.gitlab_list_max_h))
                                                .overflow_y_scroll()
                                                .pb_1()
                                                .when_some(
                                                    self.gitlab_issues_error.as_ref(),
                                                    |list, err| {
                                                        list.child(
                                                            label(err.clone(), 0xe88b8b)
                                                                .px_2p5()
                                                                .py_1()
                                                                .text_size(crate::tpx(11.)),
                                                        )
                                                    },
                                                )
                                                .when(
                                                    filtered_issues.is_empty()
                                                        && self.gitlab_issues_error.is_none(),
                                                    |list| {
                                                        list.child(
                                                            label(
                                                                if self.gitlab_issues_loading {
                                                                    "Loading issues…"
                                                                } else {
                                                                    "No matching issues"
                                                                },
                                                                MUTED,
                                                            )
                                                            .px_2p5()
                                                            .py_1()
                                                            .text_size(crate::tpx(11.)),
                                                        )
                                                    },
                                                )
                                                .children(
                                                    filtered_issues.into_iter().enumerate().map(
                                                        |(iss_idx, issue)| {
                                                            let iss_click = issue.clone();
                                                            let meta_text = if !issue.labels.is_empty() {
                                                                issue.labels.join(", ")
                                                            } else if let Some(ms) = &issue.milestone {
                                                                ms.title.clone()
                                                            } else {
                                                                issue.author.display_name()
                                                            };
                                                            column()
                                                                .id(("gitlab-issue-row", iss_idx))
                                                                .px_2p5()
                                                                .py_1()
                                                                .gap(px(1.))
                                                                .cursor_pointer()
                                                                .hover(|st| st.bg(rgb(0x282d38)))
                                                                .on_mouse_down(
                                                                    gpui::MouseButton::Left,
                                                                    cx.listener(
                                                                        move |app, _, _, cx| {
                                                                            app.open_gitlab_issue(
                                                                                iss_click.clone(),
                                                                            );
                                                                            cx.notify();
                                                                        },
                                                                    ),
                                                                )
                                                                .child(
                                                                    row()
                                                                        .gap_1()
                                                                        .items_center()
                                                                        .child(
                                                                            label(
                                                                                format!(
                                                                                    "#{}",
                                                                                    issue.iid
                                                                                ),
                                                                                if issue.is_open() {
                                                                                    GREEN
                                                                                } else {
                                                                                    MUTED
                                                                                },
                                                                            )
                                                                            .text_size(crate::tpx(11.))
                                                                            .flex_shrink_0(),
                                                                        )
                                                                        .child(
                                                                            label(issue.title, TEXT)
                                                                                .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_list_font))
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .truncate(),
                                                                        ),
                                                                )
                                                                .child(
                                                                    label(meta_text, MUTED)
                                                                        .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_list_meta_font))
                                                                        .truncate(),
                                                                )
                                                        },
                                                    ),
                                                ),
                                        )
                                    })
                            })
                        },
                    )
            })
    }

}
