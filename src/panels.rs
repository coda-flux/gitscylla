use super::*;
use crate::workspace::{
    button, checkbox, column, label, outlined, row, simple, spacer, BACKGROUND, BORDER, GREEN,
    HEADER, MUTED, PANEL, SELECTED, TEAL, TEXT,
};
use gpui::{prelude::*, px, rgb, ClipboardItem, Context, Div};

#[derive(Clone)]
pub(crate) enum PaletteEntry {
    Action(&'static str, fn(&mut App)),
    Branch(String),
    Tag(String),
    Stash(String, String),
    File(String, bool),
    Commit(usize, String, String),
    Repo(String, String),
}

pub(crate) fn fuzzy_match_score(query: &str, candidate: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    let hay = candidate.to_lowercase();
    if hay.starts_with(query) {
        return Some(0);
    }
    if hay.contains(query) {
        return Some(1);
    }
    let mut qi = query.chars().peekable();
    for ch in hay.chars() {
        if qi.peek() == Some(&ch) {
            qi.next();
            if qi.peek().is_none() {
                return Some(2);
            }
        }
    }
    None
}

impl App {
    pub(crate) fn branch_popover(&self, cx: &Context<Self>) -> Div {
        let query = self.branch_search.trim().to_lowercase();
        let mut ranked: Vec<(usize, String)> = self
            .repo
            .branches
            .iter()
            .filter_map(|b| fuzzy_match_score(&query, b).map(|score| (score, b.clone())))
            .collect();
        ranked.sort_by_key(|(score, _)| *score);
        let branches: Vec<String> = ranked.into_iter().map(|(_, b)| b).collect();
        let search_focused = self.editing == Some(Field::BranchSearch);
        column()
            .w(px(268.))
            .max_h(px(330.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x4b5568))
            .rounded_lg()
            .shadow_lg()
            .p_2()
            .gap_1p5()
            .child(
                row()
                    .h(px(28.))
                    .px_2()
                    .gap_1p5()
                    .rounded_sm()
                    .bg(rgb(BACKGROUND))
                    .border_1()
                    .border_color(rgb(if search_focused { 0x5b82c4 } else { BORDER }))
                    .child(
                        self.borderless_input(
                            Field::BranchSearch,
                            "Filter branches…",
                            &self.branch_search,
                            false,
                            cx,
                        )
                        .flex_1()
                        .h_full(),
                    )
                    .when(self.branch_search.is_empty(), |r| {
                        r.child(icons::icon("icons/search.svg", 13., MUTED))
                    })
                    .when(!self.branch_search.is_empty(), |r| {
                        r.child(
                            simple("clear-branch-search", "×", cx, |app| {
                                app.branch_search.clear();
                            })
                            .px_1()
                            .text_color(rgb(MUTED)),
                        )
                    }),
            )
            .child(
                column()
                    .id("branch-popover-list")
                    .max_h(px(250.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(branches.into_iter().enumerate().map(|(idx, branch)| {
                        let active = branch == self.repo.branch;
                        let target = branch.clone();
                        simple(
                            ("branch-switch", idx),
                            "",
                            cx,
                            move |app| {
                                app.branch_menu_open = false;
                                app.branch_search.clear();
                                if app.real() && app.repo.branch != target {
                                    app.action("Checkout branch", &["switch", "--", &target]);
                                }
                            },
                        )
                        .h(px(28.))
                        .gap_1p5()
                        .bg(rgb(if active { 0x3b4d3e } else { HEADER }))
                        .text_color(rgb(if active { 0xd8f5dc } else { TEXT }))
                        .child(label(if active { "✓" } else { " " }, GREEN).w(px(12.)).flex_none())
                        .child(icons::icon(
                            "icons/branch.svg",
                            12.,
                            if active { 0xd8f5dc } else { MUTED },
                        ))
                        .child(label(branch, if active { 0xd8f5dc } else { TEXT }).truncate())
                    }))
                    .when(self.repo.branches.is_empty(), |list| {
                        list.child(label("No local branches", MUTED).px_2().py_1())
                    }),
            )
    }

    pub(crate) fn pull_popover(&self, cx: &Context<Self>) -> Div {
        let detached = self.is_detached_head();
        column()
            .w(px(304.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x4b5568))
            .rounded_lg()
            .shadow_lg()
            .p_2()
            .gap_1()
            .child(
                label(
                    "Click an action to run it now, or click its circle to set the default button action",
                    MUTED,
                )
                .text_size(px(11.))
                .px_2()
                .py_1(),
            )
            .children(PullMode::ALL.into_iter().enumerate().map(|(idx, mode)| {
                let active = self.session.pull_mode == mode;
                let disabled = detached && mode != PullMode::FetchAll;
                row()
                    .h(px(30.))
                    .px_1p5()
                    .gap_2()
                    .rounded_sm()
                    .bg(rgb(if active { 0x2b3c34 } else { 0x22262e }))
                    .when(!disabled, |r| {
                        r.hover(|s| s.bg(rgb(if active { 0x33473d } else { 0x2d3340 })))
                    })
                    .child(
                        gpui::div()
                            .id(("pull-mode-default", idx))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(22.))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0x3a4354)))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.session.pull_mode = mode;
                                app.save();
                                app.notice =
                                    format!("Default pull action set to {}", mode.label());
                                app.error = false;
                                cx.notify();
                            }))
                            .child(
                                gpui::div()
                                    .size(px(14.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(if active { GREEN } else { 0x6b7485 }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(active, |dot| {
                                        dot.child(
                                            gpui::div()
                                                .size(px(7.))
                                                .rounded_full()
                                                .bg(rgb(GREEN)),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        gpui::div()
                            .id(("pull-mode-run", idx))
                            .flex_1()
                            .h_full()
                            .flex()
                            .items_center()
                            .when(!disabled, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |app, _, _, cx| {
                                    app.pull_menu_open = false;
                                    app.execute_specific_pull_mode(mode);
                                    cx.notify();
                                }))
                            })
                            .child(
                                label(
                                    mode.label(),
                                    if disabled {
                                        0x626a78
                                    } else if active {
                                        0xe5f7e8
                                    } else {
                                        TEXT
                                    },
                                )
                                .text_size(px(12.5))
                                .truncate(),
                            ),
                    )
            }))
            .when(detached, |col| {
                col.child(
                    label(
                        "Pull options are unavailable while HEAD is detached",
                        0xe0b25c,
                    )
                    .text_size(px(10.5))
                    .px_2()
                    .pt_1(),
                )
            })
    }

    pub(crate) fn terminal_panel(&self, cx: &Context<Self>) -> Div {
        let focused = self.editing == Some(Field::Terminal) && !self.git_console_active;
        let console_entries = if self.git_console_active {
            git::console_entries()
        } else {
            Vec::new()
        };
        let console_count = git::console_entries().len();
        let rows = if self.git_console_active {
            Vec::new()
        } else {
            self.terminals
                .get(self.active_terminal)
                .map(|pty| pty.snapshot(focused))
                .unwrap_or_default()
        };
        column()
            .h(px(self.session.preferences.terminal_height.clamp(120., 520.)))
            .flex_shrink_0()
            .bg(rgb(0x14171c))
            .child(self.h_resize_handle("resize-terminal", ResizeTarget::Terminal, self.session.preferences.terminal_height, cx))
            .child(
                row()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .bg(rgb(PANEL))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .children(self.terminals.iter().enumerate().map(|(idx, pty)| {
                        let active = !self.git_console_active && idx == self.active_terminal;
                        row()
                            .h(px(24.))
                            .px_2()
                            .gap_1()
                            .rounded_sm()
                            .bg(rgb(if active { HEADER } else { PANEL }))
                            .child(
                                simple(("term-tab", idx), format!(">_ {}", pty.title), cx, move |app| {
                                    app.git_console_active = false;
                                    app.active_terminal = idx;
                                    app.editing = Some(Field::Terminal);
                                })
                                .px_1()
                                .text_size(px(12.)),
                            )
                            .child(
                                simple(("term-tab-close", idx), "×", cx, move |app| {
                                    app.close_terminal_tab(idx);
                                })
                                .px_1()
                                .text_color(rgb(MUTED)),
                            )
                    }))
                    .child(
                        simple("term-new-tab", "+", cx, Self::spawn_terminal_tab)
                            .text_color(rgb(MUTED)),
                    )
                    .child(
                        row()
                            .h(px(24.))
                            .px_2()
                            .rounded_sm()
                            .bg(rgb(if self.git_console_active { HEADER } else { PANEL }))
                            .border_b_2()
                            .border_color(rgb(if self.git_console_active { TEAL } else { PANEL }))
                            .child(
                                simple(
                                    "term-git-console-tab",
                                    format!("Git Console ({console_count})"),
                                    cx,
                                    |app| {
                                        app.git_console_active = true;
                                        app.last_console_version = git::console_version();
                                        if app.editing == Some(Field::Terminal) {
                                            app.editing = None;
                                        }
                                    },
                                )
                                .px_1()
                                .text_size(px(12.))
                                .text_color(rgb(if self.git_console_active { TEAL } else { MUTED })),
                            ),
                    )
                    .child(spacer())
                    .when(self.git_console_active, |bar| {
                        bar.child(
                            label("Live Git commands · Newest first", MUTED)
                                .text_size(px(11.))
                                .pr_2(),
                        )
                    })
                    .when(self.real() && !self.git_console_active, |bar| {
                        bar.child(
                            simple("term-external", "External", cx, |app| {
                                #[cfg(target_os = "macos")]
                                {
                                    let term = app.session.preferences.external_terminal.trim();
                                    let term_app = if term.is_empty() { "Terminal" } else { term };
                                    let _ = std::process::Command::new("open")
                                        .args(["-a", term_app, &app.repo.root])
                                        .spawn();
                                }
                            })
                            .text_size(px(11.))
                            .text_color(rgb(MUTED)),
                        )
                    })
                    .child(
                        simple("term-clear", "", cx, |app| {
                            if app.git_console_active {
                                git::clear_console();
                                app.last_console_version = git::console_version();
                            } else {
                                if let Some(pty) = app.terminals.get(app.active_terminal) {
                                    pty.clear();
                                }
                                app.editing = Some(Field::Terminal);
                            }
                        })
                        .child(icons::icon("icons/trash.svg", 13., MUTED)),
                    )
                    .child(
                        simple("term-close", "×", cx, |app| {
                            app.terminal_open = false;
                            if app.editing == Some(Field::Terminal) {
                                app.editing = None;
                            }
                        })
                        .text_color(rgb(MUTED)),
                    ),
            )
            .when(self.git_console_active, |panel| {
                let z = self.zoom_scale();
                panel.child(
                    column()
                        .id("git-console-screen")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .font_family("Menlo")
                        .text_size(px(11.5 * z))
                        .when(console_entries.is_empty(), |c| {
                            c.child(label("No Git commands recorded yet.", MUTED))
                        })
                        .children(console_entries.into_iter().rev().map(|entry| {
                            let ok = entry.exit_code == 0;
                            let status_color = if ok { GREEN } else { 0xf28b82 };
                            let status_text = if ok {
                                format!("✓ 0 · {}ms", entry.duration_ms)
                            } else {
                                format!("✗ {} · {}ms", entry.exit_code, entry.duration_ms)
                            };
                            column()
                                .pb_1p5()
                                .border_b_1()
                                .border_color(rgb(0x212630))
                                .gap(px(2.))
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            label(format!("[{}]", entry.timestamp), MUTED)
                                                .flex_none(),
                                        )
                                        .child(
                                            label(format!("$ {}", entry.command), TEAL)
                                                .flex_1()
                                                .truncate(),
                                        )
                                        .child(
                                            label(entry.repo_name, MUTED)
                                                .flex_none()
                                                .text_size(px(10.5 * z)),
                                        )
                                        .child(
                                            label(status_text, status_color)
                                                .flex_none()
                                                .text_size(px(10.5 * z)),
                                        ),
                                )
                                .when(!entry.stdout.is_empty(), |c| {
                                    c.child(
                                        gpui::div()
                                            .pl_3()
                                            .text_color(rgb(0xcfd6e6))
                                            .child(entry.stdout),
                                    )
                                })
                                .when(!entry.stderr.is_empty(), |c| {
                                    c.child(
                                        gpui::div()
                                            .pl_3()
                                            .text_color(rgb(0xf2a19b))
                                            .child(entry.stderr),
                                    )
                                })
                        })),
                )
            })
            .when(!self.git_console_active, |panel| {
                panel.child(
                    column()
                        .id("terminal-screen")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .font_family("Menlo")
                        .text_size(px(12.0 * self.zoom_scale()))
                        .cursor(gpui::CursorStyle::IBeam)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|app, _, window, cx| {
                                app.editing = Some(Field::Terminal);
                                app.focus.focus(window);
                                cx.notify();
                            }),
                        )
                        .children({
                            let term_row_h = (15.5 * self.zoom_scale()).round().max(11.0);
                            rows.into_iter().map(move |r| {
                                row()
                                    .h(px(term_row_h))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .children(r.spans.into_iter().map(|span| {
                                        let el = gpui::div()
                                            .text_color(rgb(span.fg))
                                            .whitespace_nowrap()
                                            .child(span.text);
                                        if let Some(bg) = span.bg {
                                            el.bg(rgb(bg))
                                        } else {
                                            el
                                        }
                                    }))
                            })
                        }),
                )
            })
    }

    pub(crate) fn repo_management(&self, cx: &Context<Self>) -> Div {
        let query = self.repo_search.to_lowercase();
        let matches_query = |path: &String| {
            query.is_empty()
                || path.to_lowercase().contains(&query)
                || git::name(path).to_lowercase().contains(&query)
        };
        let open_repos: Vec<String> = self
            .session
            .open_tabs
            .iter()
            .filter(|p| matches_query(p))
            .cloned()
            .collect();
        let favorites: Vec<String> = self
            .session
            .favorites
            .iter()
            .filter(|p| matches_query(p))
            .cloned()
            .collect();
        let recent: Vec<String> = self
            .session
            .paths
            .iter()
            .rev()
            .filter(|p| matches_query(p))
            .cloned()
            .collect();
        let all_repos: Vec<String> = self
            .session
            .paths
            .iter()
            .filter(|p| matches_query(p))
            .cloned()
            .collect();

        let sections: [(&'static str, Vec<String>, bool); 4] = [
            ("Open repositories", open_repos, true),
            ("Favorites", favorites, false),
            ("Recent repositories", recent, false),
            ("All repositories", all_repos, false),
        ];

        column()
            .flex_1()
            .min_h_0()
            .bg(rgb(BACKGROUND))
            .px_6()
            .py_5()
            .gap_3()
            .child(label("Repository Management", TEXT).text_size(px(18.)))
            .child(
                row()
                    .gap_2()
                    .child(outlined(
                        simple("rm-browse", "", cx, Self::pick_open)
                            .gap_1p5()
                            .child(icons::icon("icons/folder.svg", 13., TEXT))
                            .child(label("Browse", TEXT)),
                        true,
                    ))
                    .child(outlined(
                        simple("rm-clone", "", cx, |app| {
                            app.dialog("Clone repository", "")
                        })
                        .gap_1p5()
                        .child(icons::icon("icons/cloud.svg", 13., TEXT))
                        .child(label("Clone", TEXT)),
                        false,
                    ))
                    .child(outlined(
                        simple("rm-init", "+ Init", cx, Self::pick_init),
                        false,
                    ))
                    .child(spacer())
                    .child(label("Local workspaces · Zero telemetry", MUTED).text_size(px(12.))),
            )
            .child(
                row()
                    .gap_3()
                    .child(
                        simple("rm-collapse", "⤒ Collapse", cx, |app| {
                            app.repo_mgmt_sections.clear();
                        })
                        .text_color(rgb(MUTED)),
                    )
                    .child(
                        simple("rm-expand", "⤓ Expand", cx, |app| {
                            app.repo_mgmt_sections = HashSet::from([
                                "Open repositories",
                                "Favorites",
                                "Recent repositories",
                                "All repositories",
                            ]);
                        })
                        .text_color(rgb(MUTED)),
                    )
                    .child({
                        let repo_search_focused = self.editing == Some(Field::RepoSearch);
                        row()
                            .flex_1()
                            .h(px(30.))
                            .px_2p5()
                            .gap_1p5()
                            .rounded_sm()
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(if repo_search_focused {
                                0x5b82c4
                            } else {
                                BORDER
                            }))
                            .child(
                                self.borderless_input(
                                    Field::RepoSearch,
                                    "Search repositories…",
                                    &self.repo_search,
                                    false,
                                    cx,
                                )
                                .flex_1()
                                .h_full(),
                            )
                            .when(self.repo_search.is_empty(), |r| {
                                r.child(icons::icon("icons/search.svg", 13., MUTED))
                            })
                            .when(!self.repo_search.is_empty(), |r| {
                                r.child(
                                    simple("clear-repo-search", "×", cx, |app| {
                                        app.repo_search.clear();
                                    })
                                    .px_1()
                                    .text_color(rgb(MUTED)),
                                )
                            })
                    })
                    .child(checkbox(
                        "rm-wip-toggle",
                        self.session.preferences.show_wip_summary,
                        "WIP summary",
                        cx,
                        |app| {
                            app.session.preferences.show_wip_summary =
                                !app.session.preferences.show_wip_summary;
                            app.save();
                            if app.session.preferences.show_wip_summary {
                                app.refresh_repo_summaries();
                            }
                        },
                    )),
            )
            .child(
                column()
                    .id("repo-mgmt-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .children(sections.into_iter().enumerate().map(|(sec_idx, (title, items, is_open_sec))| {
                        let expanded = self.repo_mgmt_sections.contains(title);
                        let count = items.len();
                        column()
                            .child(
                                row()
                                    .h(px(34.))
                                    .px_3()
                                    .bg(rgb(PANEL))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        simple(
                                            ("rm-sec", sec_idx),
                                            "",
                                            cx,
                                            move |app| {
                                                if !app.repo_mgmt_sections.remove(title) {
                                                    app.repo_mgmt_sections.insert(title);
                                                }
                                            },
                                        )
                                        .px_0()
                                        .gap_1p5()
                                        .child(icons::icon(
                                            if expanded {
                                                "icons/chevron-down.svg"
                                            } else {
                                                "icons/chevron-right.svg"
                                            },
                                            12.,
                                            MUTED,
                                        ))
                                        .child(label(format!("{title}   ({count})"), TEXT)),
                                    ),
                            )
                            .when(expanded, |sec| {
                                sec.when(items.is_empty(), |sec| {
                                    sec.child(
                                        label("No matches", MUTED)
                                            .px_5()
                                            .py_3()
                                            .text_size(px(12.)),
                                    )
                                })
                                .children(items.into_iter().enumerate().map(|(idx, path)| {
                                    let row_id = sec_idx * 10000 + idx;
                                    let repo_name = git::name(&path);
                                    let parent = std::path::Path::new(&path)
                                        .parent()
                                        .and_then(|p| p.file_name())
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| path.clone());
                                    let is_fav = self.session.favorites.contains(&path);
                                    let summary = self.repo_summaries.get(&path);
                                    let open_path = path.clone();
                                    let fav_path = path.clone();
                                    let remove_path = path.clone();
                                    row()
                                        .h(px(36.))
                                        .px_4()
                                        .gap_3()
                                        .border_b_1()
                                        .border_color(rgb(0x232730))
                                        .hover(|s| s.bg(rgb(0x232833)))
                                        .child(
                                            simple(
                                                ("rm-fav", row_id),
                                                if is_fav { "★" } else { "☆" },
                                                cx,
                                                move |app| app.toggle_favorite(&fav_path),
                                            )
                                            .text_color(rgb(if is_fav { 0xf0c674 } else { MUTED })),
                                        )
                                        .child(
                                            simple(
                                                ("rm-open", row_id),
                                                repo_name,
                                                cx,
                                                move |app| app.open(open_path.clone()),
                                            )
                                            .w(px(200.)),
                                        )
                                        .child(label(parent, MUTED).w(px(180.)).truncate())
                                        .when_some(
                                            summary.filter(|_| self.session.preferences.show_wip_summary),
                                            |r, sum| {
                                                r.child(
                                                    row()
                                                        .gap_2()
                                                        .px_2()
                                                        .py(px(2.))
                                                        .rounded_sm()
                                                        .bg(rgb(HEADER))
                                                        .child(icons::icon("icons/branch.svg", 12., MUTED))
                                                        .child(
                                                            label(sum.branch.clone(), TEXT)
                                                                .text_size(px(12.)),
                                                        )
                                                        .when(sum.wip_count > 0, |badge| {
                                                            badge.child(
                                                                label(
                                                                    format!("+ {}", sum.wip_count),
                                                                    GREEN,
                                                                )
                                                                .text_size(px(12.)),
                                                            )
                                                        }),
                                                )
                                            },
                                        )
                                        .child(spacer())
                                        .child({
                                            let term_path = path.clone();
                                            simple(("rm-term", row_id), "", cx, move |app| {
                                                #[cfg(target_os = "macos")]
                                                {
                                                    let term = app.session.preferences.external_terminal.trim();
                                                    let term_app = if term.is_empty() { "Terminal" } else { term };
                                                    let _ = std::process::Command::new("open")
                                                        .args(["-a", term_app, &term_path])
                                                        .spawn();
                                                }
                                            })
                                            .child(icons::icon("icons/terminal.svg", 13., MUTED))
                                        })
                                        .child({
                                            let finder_path = path.clone();
                                            button(("rm-finder", row_id), "", cx, move |_, _, cx| {
                                                cx.reveal_path(std::path::Path::new(&finder_path));
                                            })
                                            .child(icons::icon("icons/folder.svg", 13., MUTED))
                                        })
                                        .child(
                                            simple(
                                                ("rm-del", row_id),
                                                "×",
                                                cx,
                                                move |app| {
                                                    if is_open_sec {
                                                        app.close_repo_tab(&remove_path);
                                                    } else {
                                                        app.session
                                                            .paths
                                                            .retain(|p| p != &remove_path);
                                                        app.session
                                                            .favorites
                                                            .retain(|p| p != &remove_path);
                                                        app.save();
                                                    }
                                                },
                                            )
                                            .text_color(rgb(MUTED)),
                                        )
                                }))
                            })
                    })),
            )
    }

    pub(crate) fn preferences_view(&self, cx: &Context<Self>) -> Div {
        let categories = [
            ("General", "icons/settings.svg"),
            ("Profiles", "icons/user.svg"),
            ("SSH", "icons/key.svg"),
            ("AI", "icons/launchpad.svg"),
            ("External Tools", "icons/wrench.svg"),
            ("UI Customization", "icons/palette.svg"),
            ("Commit Signing", "icons/shield.svg"),
            ("Editor", "icons/code.svg"),
            ("In-App Terminal", "icons/terminal.svg"),
        ];
        let prefs = &self.session.preferences;
        let left = column()
            .w(px(self.session.preferences.prefs_sidebar_width.clamp(170., 360.)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .p_3()
            .gap_2()
            .child(
                simple("exit-prefs", "", cx, |app| {
                    app.settings = false;
                    app.editing = None;
                    app.save();
                })
                .gap_1p5()
                .text_size(px(14.))
                .h(px(32.))
                .child(icons::icon("icons/chevron-left.svg", 14., TEXT))
                .child(label("Exit Preferences", TEXT)),
            )
            .child(
                column()
                    .pt_2()
                    .gap_1()
                    .child(label("Preferences", MUTED).text_size(px(11.)).px_2())
                    .children(categories.into_iter().enumerate().map(|(idx, (cat, icon_path))| {
                        let active = self.prefs_section == cat;
                        simple(("pref-cat", idx), "", cx, move |app| {
                            app.prefs_section = cat;
                        })
                        .h(px(32.))
                        .gap_2()
                        .bg(rgb(if active { SELECTED } else { PANEL }))
                        .child(icons::icon(
                            icon_path,
                            14.,
                            if active { TEAL } else { MUTED },
                        ))
                        .child(label(cat, if active { TEXT } else { MUTED }))
                    })),
            );

        let content = match self.prefs_section {
            "Profiles" => column()
                .gap_4()
                .child(label("Profiles & Git Identity", TEXT).text_size(px(20.)))
                .child(
                    column()
                        .p_3()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(0x2e5e4e))
                        .gap_1()
                        .child(label("Privacy Guarantee", GREEN).text_size(px(13.)))
                        .child(
                            label(
                                "GitScylla collects zero telemetry, zero crash reports, and makes zero automatic background network requests. All settings stay locally on this device.",
                                MUTED,
                            )
                            .text_size(px(12.)),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Author Name", TEXT).w(px(200.)))
                        .child(
                            self.input(Field::Name, "Name", &self.identity_name, cx)
                                .w(px(280.)),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Author Email", TEXT).w(px(200.)))
                        .child(
                            self.input(Field::Email, "Email", &self.identity_email, cx)
                                .w(px(280.)),
                        ),
                )
                .child(
                    row().pl(px(216.)).child(outlined(
                        simple("save-author-prefs", "Save for this repository", cx, |app| {
                            if !app.real() {
                                app.notice = "Open a repository to save its author".into();
                                app.error = true;
                                return;
                            }
                            match git::edit_local_config_atomically(&app.repo.root, || {
                                Ok(vec![
                                    ["", "user.name", &app.identity_name],
                                    ["", "user.email", &app.identity_email],
                                ])
                            }) {
                                Ok(_) => {
                                    app.notice = "Author saved for this repository".into();
                                    app.error = false;
                                }
                                Err(error) => {
                                    app.notice = error;
                                    app.error = true;
                                }
                            }
                        }),
                        true,
                    )),
                ),
            "UI Customization" => column()
                .gap_4()
                .child(label("UI Customization", TEXT).text_size(px(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Pull Action", TEXT).w(px(220.)))
                        .child(row().gap_2().flex_wrap().children(
                            PullMode::ALL.into_iter().enumerate().map(|(i, mode)| {
                                outlined(
                                    simple(("pref-pull", i), mode.label(), cx, move |app| {
                                        app.session.pull_mode = mode;
                                        app.save();
                                    }),
                                    self.session.pull_mode == mode,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Diff Layout", TEXT).w(px(220.)))
                        .child(row().gap_2().children(
                            [
                                (DiffLayout::Split, "Split"),
                                (DiffLayout::Inline, "Inline"),
                                (DiffLayout::Hunks, "Hunks"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (layout, name))| {
                                outlined(
                                    simple(("pref-diff", idx), name, cx, move |app| {
                                        app.session.diff_layout = layout;
                                        app.reload_current_diff();
                                        app.save();
                                    }),
                                    self.session.diff_layout == layout,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Ignore Whitespace in Diffs", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-ignore-ws",
                            self.session.ignore_whitespace,
                            "Ignore whitespace changes",
                            cx,
                            |app| {
                                app.session.ignore_whitespace = !app.session.ignore_whitespace;
                                app.reload_current_diff();
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Management", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-wip-sum",
                            prefs.show_wip_summary,
                            "Show WIP summary badges",
                            cx,
                            |app| {
                                app.session.preferences.show_wip_summary =
                                    !app.session.preferences.show_wip_summary;
                                app.save();
                            },
                        )),
                ),
            "AI" => {
                let is_agent = prefs.ai.provider.is_agent();
                let env_hint = {
                    let vars = prefs.ai.provider.env_key_names();
                    if vars.is_empty() {
                        "API Key (optional for local endpoints)".to_string()
                    } else {
                        format!(
                            "API Key (optional if {} is set in environment)",
                            vars.join(" or ")
                        )
                    }
                };
                let cli_cmd_display = prefs.ai.resolved_agent_command();
                let cli_found = is_agent && ai::find_cli_in_path(&cli_cmd_display).is_some();
                column()
                .w_full()
                .max_w(px(760.))
                .min_w_0()
                .gap_4()
                .child(label("AI", TEXT).text_size(px(20.)))
                .child(
                    label(
                        "Connect OpenAI, Anthropic, Google Gemini, OpenRouter, local Ollama/LM Studio, or your installed CLI coding agents (Claude Code, Codex CLI, Antigravity). Requests only run when you explicitly click an AI button.",
                        MUTED,
                    )
                    .text_size(px(12.)),
                )
                .child(checkbox(
                    "pref-ai-enabled",
                    prefs.ai.enabled,
                    "Enable AI features",
                    cx,
                    |app| {
                        app.session.preferences.ai.enabled = !app.session.preferences.ai.enabled;
                        app.save();
                    },
                ))
                .when(is_agent, |content| {
                    content.child(
                        column()
                            .gap_1()
                            .child(checkbox(
                                "pref-ai-allow-agent-reviews",
                                prefs.ai.allow_agent_reviews,
                                "Allow coding agents for AI reviews",
                                cx,
                                |app| {
                                    let ai = &mut app.session.preferences.ai;
                                    ai.allow_agent_reviews = !ai.allow_agent_reviews;
                                    app.save();
                                },
                            ))
                            .child(
                                label("Coding agents can use tools with the permissions you give them.", MUTED)
                                    .text_size(px(11.)),
                            ),
                    )
                })
                .child(
                    column()
                        .gap_1p5()
                        .child(label("API Providers", MUTED).text_size(px(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            ai::AiProvider::API_PROVIDERS.into_iter().enumerate().map(|(i, p)| {
                                outlined(
                                    simple(("ai-prov-api", i), p.label(), cx, move |app| {
                                        app.session.preferences.ai.select_provider(p);
                                        app.ai_fetched_models.clear();
                                        app.save();
                                    })
                                    .text_size(px(12.)),
                                    prefs.ai.provider == p,
                                )
                            }),
                        ))
                        .child(label("Local Coding Agents (CLI)", MUTED).text_size(px(12.)).pt_1())
                        .child(row().gap_1p5().flex_wrap().children(
                            ai::AiProvider::AGENT_PROVIDERS.into_iter().enumerate().map(|(i, p)| {
                                let installed = p == ai::AiProvider::CustomAgent
                                    || ai::find_cli_in_path(p.default_agent_command()).is_some();
                                let selected = prefs.ai.provider == p;
                                if installed {
                                    let btn_label = if p == ai::AiProvider::CustomAgent {
                                        p.label().to_string()
                                    } else {
                                        format!("✓ {}", p.label())
                                    };
                                    outlined(
                                        button(("ai-prov-agent", i), btn_label, cx, move |app, _, cx| {
                                            app.session.preferences.ai.select_provider(p);
                                            app.ai_fetched_models.clear();
                                            app.save();
                                            if p != ai::AiProvider::CustomAgent {
                                                app.fetch_ai_models(cx);
                                            }
                                        })
                                        .text_size(px(12.)),
                                        selected,
                                    )
                                    .into_any_element()
                                } else {
                                    gpui::div()
                                        .id(("ai-prov-agent-disabled", i))
                                        .px_2p5()
                                        .min_h(px(28.))
                                        .flex()
                                        .items_center()
                                        .rounded_sm()
                                        .bg(rgb(0x1f232b))
                                        .border_1()
                                        .border_color(rgb(0x2a2f3a))
                                        .text_size(px(12.))
                                        .text_color(rgb(0x555d6e))
                                        .child(format!("{} (not installed)", p.label()))
                                        .into_any_element()
                                }
                            }),
                        )),
                )
                .when(!is_agent, |col| {
                    col.child(
                        column()
                            .gap_1()
                            .child(label("Endpoint URL", MUTED).text_size(px(12.)))
                            .child(
                                self.input(
                                    Field::AiEndpoint,
                                    prefs.ai.provider.default_endpoint(),
                                    &prefs.ai.endpoint,
                                    cx,
                                )
                                .w(px(460.)),
                            ),
                    )
                    .child({
                        let live = !self.ai_fetched_models.is_empty();
                        let model_q = prefs.ai.model.trim().to_lowercase();
                        let all_models: Vec<String> = if live {
                            self.ai_fetched_models.clone()
                        } else {
                            prefs
                                .ai
                                .provider
                                .suggested_models()
                                .iter()
                                .map(|s| (*s).to_string())
                                .collect()
                        };
                        let exact_match = all_models
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(prefs.ai.model.trim()));
                        let visible_models: Vec<String> = if model_q.is_empty() || exact_match {
                            all_models.into_iter().take(24).collect()
                        } else {
                            let filtered: Vec<String> = all_models
                                .iter()
                                .filter(|m| m.to_lowercase().contains(&model_q))
                                .take(24)
                                .cloned()
                                .collect();
                            if filtered.is_empty() {
                                all_models.into_iter().take(24).collect()
                            } else {
                                filtered
                            }
                        };
                        column()
                            .gap_1p5()
                            .child(label("Model", MUTED).text_size(px(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input(
                                            Field::AiModel,
                                            prefs.ai.provider.default_model(),
                                            &prefs.ai.model,
                                            cx,
                                        )
                                        .w(px(340.)),
                                    )
                                    .child(outlined(
                                        button(
                                            "pref-ai-fetch-models",
                                            if self.ai_fetching_models {
                                                "Fetching…"
                                            } else {
                                                "Fetch Models"
                                            },
                                            cx,
                                            |app, _, cx| app.fetch_ai_models(cx),
                                        )
                                        .text_size(px(11.5))
                                        .text_color(rgb(TEAL)),
                                        false,
                                    )),
                            )
                            .when(!visible_models.is_empty(), |col| {
                                col.child(
                                    label(
                                        if live {
                                            format!(
                                                "Available models ({} fetched — click to select)",
                                                self.ai_fetched_models.len()
                                            )
                                        } else {
                                            "Suggested models (click to fill, or click Fetch Models for live list)"
                                                .into()
                                        },
                                        MUTED,
                                    )
                                    .text_size(px(11.)),
                                )
                                .child(
                                    gpui::div()
                                        .id("ai-api-models-box")
                                        .w(px(560.))
                                        .max_h(px(160.))
                                        .overflow_y_scroll()
                                        .p_2()
                                        .rounded_md()
                                        .bg(rgb(PANEL))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .child(
                                            row().w_full().gap_1p5().flex_wrap().children(
                                                visible_models.into_iter().enumerate().map(|(i, m)| {
                                                    let selected = prefs.ai.model.trim() == m;
                                                    let m_click = m.clone();
                                                    outlined(
                                                        simple(("ai-model-chip", i), m, cx, move |app| {
                                                            app.session.preferences.ai.model =
                                                                m_click.clone();
                                                            app.save();
                                                        })
                                                        .text_size(px(11.))
                                                        .text_color(rgb(if selected { TEXT } else { MUTED })),
                                                        selected,
                                                    )
                                                }),
                                            ),
                                        ),
                                )
                            })
                    })
                    .child(
                        column()
                            .gap_1()
                            .child(label(env_hint, MUTED).text_size(px(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input_field(
                                            Field::AiApiKey,
                                            "sk-…",
                                            &prefs.ai.api_key,
                                            !self.ai_show_key,
                                            false,
                                            cx,
                                        )
                                        .w(px(380.)),
                                    )
                                    .child(outlined(
                                        simple(
                                            "pref-ai-show-key",
                                            if self.ai_show_key { "Hide" } else { "Show" },
                                            cx,
                                            |app| app.ai_show_key = !app.ai_show_key,
                                        )
                                        .text_size(px(11.)),
                                        false,
                                    )),
                            ),
                    )
                })
                .when(is_agent, |col| {
                    col.child(
                        column()
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .child(label("CLI Command or Full Path", MUTED).text_size(px(12.)))
                                    .child(label(
                                        if cli_found {
                                            "✓ Installed"
                                        } else {
                                            "Not found in PATH"
                                        },
                                        if cli_found { GREEN } else { 0xe0b25c },
                                    ).text_size(px(11.))),
                            )
                            .child(
                                self.input(
                                    Field::AiAgentCmd,
                                    prefs.ai.provider.default_agent_command(),
                                    &prefs.ai.agent_command,
                                    cx,
                                )
                                .w(px(340.)),
                            )
                            .child(
                                label(
                                    "Uses your existing local login/subscription for the selected coding agent CLI. Prompts are passed via stdin in the active repository folder.",
                                    MUTED,
                                )
                                .text_size(px(11.)),
                            ),
                    )
                    .child({
                        let fetched = self.ai_fetched_models.clone();
                        let model_q = prefs.ai.model.trim().to_lowercase();
                        let exact_match = fetched
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(prefs.ai.model.trim()));
                        let visible_models: Vec<String> = if model_q.is_empty() || exact_match {
                            fetched.iter().take(24).cloned().collect()
                        } else {
                            let filtered: Vec<String> = fetched
                                .iter()
                                .filter(|m| m.to_lowercase().contains(&model_q))
                                .take(24)
                                .cloned()
                                .collect();
                            if filtered.is_empty() {
                                fetched.iter().take(24).cloned().collect()
                            } else {
                                filtered
                            }
                        };
                        column()
                            .gap_1p5()
                            .child(label("Model Override (optional)", MUTED).text_size(px(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input(
                                            Field::AiModel,
                                            "Leave blank to use the CLI default model",
                                            &prefs.ai.model,
                                            cx,
                                        )
                                        .w(px(340.)),
                                    )
                                    .when(cli_found, |r| {
                                        r.child(outlined(
                                            button(
                                                "pref-ai-query-cli-models",
                                                if self.ai_fetching_models {
                                                    "Querying…"
                                                } else {
                                                    "Query CLI Models"
                                                },
                                                cx,
                                                |app, _, cx| app.fetch_ai_models(cx),
                                            )
                                            .text_size(px(11.5))
                                            .text_color(rgb(TEAL)),
                                            false,
                                        ))
                                    }),
                            )
                            .when(!visible_models.is_empty(), |col| {
                                col.child(
                                    label(
                                        format!(
                                            "Models reported by {} ({} found — click to select)",
                                            cli_cmd_display,
                                            self.ai_fetched_models.len()
                                        ),
                                        MUTED,
                                    )
                                    .text_size(px(11.)),
                                )
                                .child(
                                    gpui::div()
                                        .id("ai-cli-models-box")
                                        .w(px(560.))
                                        .max_h(px(160.))
                                        .overflow_y_scroll()
                                        .p_2()
                                        .rounded_md()
                                        .bg(rgb(PANEL))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .child(
                                            row().w_full().gap_1p5().flex_wrap().children(
                                                visible_models.into_iter().enumerate().map(|(i, m)| {
                                                    let selected = prefs.ai.model.trim() == m;
                                                    let m_click = m.clone();
                                                    outlined(
                                                        simple(("ai-agent-model-chip", i), m, cx, move |app| {
                                                            app.session.preferences.ai.model =
                                                                m_click.clone();
                                                            app.save();
                                                        })
                                                        .text_size(px(11.))
                                                        .text_color(rgb(if selected { TEXT } else { MUTED })),
                                                        selected,
                                                    )
                                                }),
                                            ),
                                        ),
                                )
                            })
                    })
                    .when(prefs.ai.provider == ai::AiProvider::CustomAgent, |col| {
                        col.child(
                            column()
                                .gap_1()
                                .child(label("Extra CLI Arguments (optional)", MUTED).text_size(px(12.)))
                                .child(
                                    self.input(
                                        Field::AiAgentArgs,
                                        "Add read-only flags if your CLI supports them",
                                        &prefs.ai.agent_args,
                                        cx,
                                    )
                                    .w(px(420.)),
                                ),
                        )
                    })
                })
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Response Timeout (seconds)", MUTED).text_size(px(12.)))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    self.input(
                                        Field::AiTimeout,
                                        "60",
                                        &self.prefs_ai_timeout_text,
                                        cx,
                                    )
                                    .w(px(96.)),
                                )
                                .children([15u64, 30, 60, 120, 180, 300].into_iter().map(
                                    |preset| {
                                        let active =
                                            prefs.ai.effective_timeout_secs() == preset;
                                        outlined(
                                            simple(
                                                ("ai-timeout-preset", preset as usize),
                                                format!("{preset}s"),
                                                cx,
                                                move |app| {
                                                    app.session.preferences.ai.timeout_secs =
                                                        preset;
                                                    app.prefs_ai_timeout_text =
                                                        preset.to_string();
                                                    app.save();
                                                },
                                            )
                                            .text_size(px(11.5))
                                            .text_color(rgb(if active { TEXT } else { MUTED })),
                                            active,
                                        )
                                    },
                                )),
                        )
                        .child(
                            label(
                                "Maximum time to wait for an AI API response or CLI coding agent before cancelling (1–3600 seconds).",
                                MUTED,
                            )
                            .text_size(px(11.)),
                        ),
                )
                .child(
                    row()
                        .gap_2()
                        .child(outlined(
                            button(
                                "pref-ai-test",
                                if self.ai_busy {
                                    "Testing…"
                                } else {
                                    "Test Connection"
                                },
                                cx,
                                |app, _, cx| app.test_ai_connection(cx),
                            )
                            .text_size(px(12.))
                            .text_color(rgb(TEAL)),
                            false,
                        )),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Global Instructions", MUTED).text_size(px(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Keep responses concise",
                                "Use imperative mood",
                                "Technical tone",
                                "Casual tone",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-global-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.global_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiGlobalInstructions,
                                "Optional instructions applied to all AI actions…",
                                &prefs.ai.global_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Commit Message Generation Instructions", MUTED).text_size(px(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Conventional commits format",
                                "50 character limit",
                                "Include issue numbers",
                                "No body descriptions",
                                "Focus on 'what' and 'why'",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-commit-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.commit_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiCommitInstructions,
                                "e.g. Use conventional commits format, keep under 50 chars…",
                                &prefs.ai.commit_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Explain Changes Instructions", MUTED).text_size(px(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Explain business impact",
                                "Use bullet points",
                                "Include affected components",
                                "Beginner-friendly language",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-explain-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.explain_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiExplainInstructions,
                                "e.g. Focus on behavioral impact and edge cases…",
                                &prefs.ai.explain_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
            }
            "External Tools" => column()
                .gap_4()
                .child(label("External Tools", TEXT).text_size(px(20.)))
                .child(label("Merge Tool", MUTED).text_size(px(13.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("External Merge Tool", TEXT).w(px(200.)))
                        .child(row().gap_2().flex_wrap().children(
                            [
                                "Git Config Default",
                                "Visual Studio Code",
                                "KDiff3",
                                "Beyond Compare",
                                "Meld",
                                "Kaleidoscope",
                                "P4Merge",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, tool)| {
                                outlined(
                                    simple(("ext-merge", idx), tool, cx, move |app| {
                                        app.session.preferences.external_merge_tool = tool.into();
                                        app.save();
                                    }),
                                    prefs.external_merge_tool == tool,
                                )
                            }),
                        )),
                )
                .child(label("Diff Tool", MUTED).text_size(px(13.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("External Diff Tool", TEXT).w(px(200.)))
                        .child(row().gap_2().flex_wrap().children(
                            [
                                "<Use Merge Tool>",
                                "Git Config Default",
                                "Visual Studio Code",
                                "Kaleidoscope",
                                "Beyond Compare",
                                "Meld",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, tool)| {
                                outlined(
                                    simple(("ext-diff", idx), tool, cx, move |app| {
                                        app.session.preferences.external_diff_tool = tool.into();
                                        app.save();
                                    }),
                                    prefs.external_diff_tool == tool,
                                )
                            }),
                        )),
                )
                .child(label("Editor", MUTED).text_size(px(13.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("External Editor", TEXT).w(px(200.)))
                        .child(row().gap_2().flex_wrap().children(
                            [
                                "Default",
                                "Visual Studio Code",
                                "Cursor",
                                "Zed",
                                "Sublime Text",
                                "IntelliJ IDEA",
                                "Neovim",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, ed)| {
                                outlined(
                                    simple(("ext-ed", idx), ed, cx, move |app| {
                                        app.session.preferences.external_editor = ed.into();
                                        app.save();
                                    }),
                                    prefs.external_editor == ed,
                                )
                            }),
                        )),
                )
                .child(label("Terminal", MUTED).text_size(px(13.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("External Terminal", TEXT).w(px(200.)))
                        .child(row().gap_2().flex_wrap().children(
                            ["Terminal", "iTerm", "Warp", "Ghostty", "Alacritty", "Kitty"]
                                .into_iter()
                                .enumerate()
                                .map(|(idx, term)| {
                                    outlined(
                                        simple(("ext-term", idx), term, cx, move |app| {
                                            app.session.preferences.external_terminal = term.into();
                                            app.save();
                                        }),
                                        prefs.external_terminal == term,
                                    )
                                }),
                        )),
                ),
            "SSH" => column()
                .gap_4()
                .child(label("SSH Keys (Local ~/.ssh)", TEXT).text_size(px(20.)))
                .child(
                    label(
                        "Manage local SSH public keys without uploading credentials to any external service.",
                        MUTED,
                    )
                    .text_size(px(12.)),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            self.input(Field::SshKeyName, "id_ed25519_gitscylla", &self.ssh_key_name, cx)
                                .w(px(240.)),
                        )
                        .child(outlined(
                            simple("gen-ssh-key", "Generate Ed25519 Key", cx, |app| {
                                match git::generate_ssh_key(&app.ssh_key_name) {
                                    Ok(msg) => {
                                        app.ssh_keys = git::list_ssh_public_keys();
                                        app.notice = msg;
                                        app.error = false;
                                    }
                                    Err(err) => {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                }
                            }),
                            true,
                        ))
                        .child(outlined(
                            simple("refresh-ssh-keys", "Refresh", cx, |app| {
                                app.ssh_keys = git::list_ssh_public_keys();
                            }),
                            false,
                        )),
                )
                .child(
                    row()
                        .gap_2()
                        .child(outlined(
                            simple("use-ssh-agent", "Use local SSH agent / ~/.ssh/config", cx, |app| {
                                app.session.preferences.ssh_key_path.clear();
                                git::set_selected_ssh_key("");
                                app.save();
                                app.notice = "Using local SSH agent for Git SSH operations".into();
                                app.error = false;
                            }),
                            prefs.ssh_key_path.is_empty(),
                        )),
                )
                .when(self.ssh_keys.is_empty(), |col| {
                    col.child(label("No .pub keys found in ~/.ssh", MUTED))
                })
                .children(self.ssh_keys.iter().enumerate().map(|(idx, (name, pubkey))| {
                    let key_copy = pubkey.clone();
                    let preview: String = pubkey.chars().take(54).collect();
                    let priv_path = std::env::var("HOME")
                        .map(|h| format!("{h}/.ssh/{}", name.trim_end_matches(".pub")))
                        .unwrap_or_default();
                    let is_active = !priv_path.is_empty() && prefs.ssh_key_path == priv_path;
                    let priv_for_btn = priv_path.clone();
                    let name_for_btn = name.clone();
                    row()
                        .p_3()
                        .gap_3()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(if is_active { TEAL } else { BORDER }))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(label(name.clone(), TEXT))
                                .child(label(format!("{preview}…"), MUTED).text_size(px(11.))),
                        )
                        .child(outlined(
                            simple(
                                ("use-ssh-key", idx),
                                if is_active { "Active" } else { "Use for Git" },
                                cx,
                                move |app| {
                                    app.session.preferences.ssh_key_path = priv_for_btn.clone();
                                    git::set_selected_ssh_key(&priv_for_btn);
                                    app.save();
                                    app.notice = format!("Selected SSH key {}", name_for_btn);
                                    app.error = false;
                                },
                            ),
                            is_active,
                        ))
                        .child(outlined(
                            button(("copy-ssh", idx), "Copy Public Key", cx, move |app, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(key_copy.clone()));
                                app.notice = "Public SSH key copied to clipboard".into();
                                app.error = false;
                            }),
                            false,
                        ))
                })),
            "Commit Signing" => column()
                .gap_4()
                .child(label("Commit Signing", TEXT).text_size(px(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Sign commits by default", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-gpg-sign",
                            self.gpg_sign,
                            if self.gpg_sign {
                                "commit.gpgsign = true"
                            } else {
                                "commit.gpgsign = false"
                            },
                            cx,
                            |app| app.gpg_sign = !app.gpg_sign,
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Signing Format (gpg.format)", TEXT).w(px(220.)))
                        .child(row().gap_2().children(
                            ["openpgp", "ssh"].into_iter().enumerate().map(|(idx, fmt)| {
                                outlined(
                                    simple(("gpg-fmt", idx), fmt, cx, move |app| {
                                        app.gpg_format = fmt.to_string();
                                    }),
                                    self.gpg_format == fmt,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Signing Key (user.signingkey)", TEXT).w(px(220.)))
                        .child(
                            self.input(Field::SigningKey, "Key ID or SSH public key path", &self.gpg_signing_key, cx)
                                .w(px(300.)),
                        ),
                )
                .child(
                    row().pl(px(236.)).child(outlined(
                        simple("save-gpg-config", "Save for this repository", cx, |app| {
                            if !app.real() {
                                app.notice = "Open a repository to configure commit signing".into();
                                app.error = true;
                                return;
                            }
                            let res = git::edit_local_config_atomically(&app.repo.root, || {
                                let enabled = if app.gpg_sign { "true" } else { "false" };
                                let mut edits = vec![
                                    ["", "commit.gpgsign", enabled],
                                    ["", "gpg.format", app.gpg_format.as_str()],
                                ];
                                let key = app.gpg_signing_key.trim();
                                if !key.is_empty() {
                                    edits.push(["", "user.signingkey", key]);
                                }
                                Ok(edits)
                            });
                            match res {
                                Ok(_) => {
                                    app.notice = "Commit signing settings saved".into();
                                    app.error = false;
                                }
                                Err(err) => {
                                    app.notice = err;
                                    app.error = true;
                                }
                            }
                        }),
                        true,
                    )),
                ),
            "Editor" => column()
                .gap_4()
                .child(label("Editor & Diff View", TEXT).text_size(px(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Show Line Numbers", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-line-nums",
                            prefs.show_line_numbers,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.show_line_numbers =
                                    !app.session.preferences.show_line_numbers;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Syntax Highlighting", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-syntax-hl",
                            prefs.syntax_highlighting,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.syntax_highlighting =
                                    !app.session.preferences.syntax_highlighting;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Word Wrap", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-word-wrap",
                            prefs.word_wrap,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.word_wrap =
                                    !app.session.preferences.word_wrap;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Tab Size", TEXT).w(px(220.)))
                        .child(row().gap_2().children(
                            [2usize, 4, 8].into_iter().enumerate().map(|(idx, sz)| {
                                outlined(
                                    simple(("pref-tab-sz", idx), format!("{sz} spaces"), cx, move |app| {
                                        app.session.preferences.tab_size = sz;
                                        app.save();
                                    }),
                                    prefs.tab_size == sz,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Diff Context Lines", TEXT).w(px(220.)))
                        .child(row().gap_2().children(
                            [3usize, 5, 10, 20].into_iter().enumerate().map(|(idx, lines)| {
                                outlined(
                                    simple(("pref-ctx-lines", idx), format!("{lines} lines"), cx, move |app| {
                                        app.session.preferences.diff_context_lines = lines;
                                        app.reload_current_diff();
                                        app.save();
                                    }),
                                    prefs.diff_context_lines == lines,
                                )
                            }),
                        )),
                ),
            "In-App Terminal" => column()
                .gap_4()
                .child(label("In-App Terminal", TEXT).text_size(px(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Shell", TEXT).w(px(220.)))
                        .child(
                            self.input(
                                Field::TerminalShell,
                                "/bin/zsh",
                                &self.session.preferences.terminal_shell,
                                cx,
                            )
                            .w(px(280.)),
                        ),
                )
                .child(
                    row().pl(px(236.)).child(outlined(
                        simple("save-shell", "Save Shell", cx, |app| {
                            if app.session.preferences.terminal_shell.trim().is_empty() {
                                app.session.preferences.terminal_shell = "/bin/zsh".into();
                            }
                            app.save();
                            app.notice = "Terminal shell saved".into();
                            app.error = false;
                        }),
                        true,
                    )),
                ),
            _ => column()
                .gap_4()
                .child(label("General", TEXT).text_size(px(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Auto-Fetch Interval", TEXT).w(px(220.)))
                        .child(
                            column().gap_1().child(label("0 (Disabled for privacy)", MUTED)).child(
                                label(
                                    "Automatic background fetching is disabled so no network requests happen without your action.",
                                    MUTED,
                                )
                                .text_size(px(11.)),
                            ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Auto-Prune", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-auto-prune",
                            prefs.auto_prune,
                            "Prune deleted remote branches on fetch",
                            cx,
                            |app| {
                                app.session.preferences.auto_prune =
                                    !app.session.preferences.auto_prune;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Keep submodules up to date", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-auto-submodules",
                            prefs.auto_update_submodules,
                            "Automatically update all submodules after performing a Git action",
                            cx,
                            |app| {
                                app.session.preferences.auto_update_submodules =
                                    !app.session.preferences.auto_update_submodules;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Branch Name", TEXT).w(px(220.)))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            self.input(
                                                Field::DefaultBranch,
                                                "main",
                                                &self.session.preferences.default_branch_name,
                                                cx,
                                            )
                                            .w(px(240.)),
                                        )
                                        .child(outlined(
                                            simple("save-default-branch", "Save", cx, |app| {
                                                if app.session.preferences.default_branch_name.trim().is_empty() {
                                                    app.session.preferences.default_branch_name = "main".into();
                                                }
                                                app.save();
                                                app.notice = format!(
                                                    "Default branch name set to {}",
                                                    app.session.preferences.default_branch_name
                                                );
                                                app.error = false;
                                            }),
                                            false,
                                        )),
                                )
                                .child(
                                    label(
                                        "Sets the default branch name when initializing new repositories.",
                                        MUTED,
                                    )
                                    .text_size(px(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Delete \".orig\" files after merging", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-delete-orig",
                            prefs.delete_orig_files,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.delete_orig_files =
                                    !app.session.preferences.delete_orig_files;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Commit List", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-commit-descriptions",
                            prefs.show_commit_descriptions,
                            "Show commit descriptions",
                            cx,
                            |app| {
                                app.session.preferences.show_commit_descriptions =
                                    !app.session.preferences.show_commit_descriptions;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Show All Commits in Graph", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-show-all",
                            prefs.show_all_commits,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.show_all_commits =
                                    !app.session.preferences.show_all_commits;
                                app.save();
                                if app.real() {
                                    let root = app.repo.root.clone();
                                    app.start("Reload graph", root, vec![], true);
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Initial Commits in Graph", TEXT).w(px(220.)))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            self.input(
                                                Field::InitialCommits,
                                                "2000",
                                                &self.prefs_initial_commits_text,
                                                cx,
                                            )
                                            .w(px(120.)),
                                        )
                                        .child(outlined(
                                            simple("apply-initial-commits", "Apply", cx, |app| {
                                                let parsed = app
                                                    .prefs_initial_commits_text
                                                    .trim()
                                                    .parse::<usize>()
                                                    .unwrap_or(2000)
                                                    .max(500);
                                                app.session.preferences.initial_commits = parsed;
                                                app.prefs_initial_commits_text = parsed.to_string();
                                                app.save();
                                                app.notice = format!(
                                                    "Initial commits in graph set to {parsed}"
                                                );
                                                app.error = false;
                                                if app.real() {
                                                    let root = app.repo.root.clone();
                                                    app.start("Reload graph", root, vec![], true);
                                                }
                                            }),
                                            false,
                                        )),
                                )
                                .child(
                                    label(
                                        "Minimum 500. Additional commits load when you scroll or click Load older commits.",
                                        MUTED,
                                    )
                                    .text_size(px(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Lazy Load Commits in Graph", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-lazy-load",
                            prefs.lazy_load_commits,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.lazy_load_commits =
                                    !app.session.preferences.lazy_load_commits;
                                app.save();
                                if app.real() {
                                    let root = app.repo.root.clone();
                                    app.start("Reload graph", root, vec![], true);
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Remember tabs", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-remember-tabs",
                            prefs.remember_tabs,
                            "",
                            cx,
                            |app| {
                                app.session.preferences.remember_tabs =
                                    !app.session.preferences.remember_tabs;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Git Executable", TEXT).w(px(220.)))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .px_3()
                                        .h(px(30.))
                                        .rounded_sm()
                                        .bg(rgb(PANEL))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .child(label(self.git_version.clone(), TEXT)),
                                )
                                .child(
                                    label("The Git executable GitScylla uses to execute Git commands", MUTED)
                                        .text_size(px(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Use extended logging in activity log", TEXT).w(px(220.)))
                        .child(checkbox(
                            "pref-ext-log",
                            prefs.extended_logging,
                            "Show full Git command arguments in Activity Log",
                            cx,
                            |app| {
                                app.session.preferences.extended_logging =
                                    !app.session.preferences.extended_logging;
                                app.save();
                            },
                        )),
                ),
        };

        row()
            .flex_1()
            .min_h_0()
            .bg(rgb(BACKGROUND))
            .child(left)
            .child(self.v_resize_handle(
                "resize-prefs-sidebar",
                ResizeTarget::PrefsSidebar,
                self.session.preferences.prefs_sidebar_width,
                cx,
            ))
            .child(
                column()
                    .id(if self.prefs_section == "AI" { "prefs-ai-content" } else { "prefs-content" })
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .child(content.flex_shrink_0()),
            )
    }

    pub(crate) fn activity_log_panel(&self, cx: &Context<Self>) -> Div {
        let extended = self.session.preferences.extended_logging;
        column()
            .h(px(self.session.preferences.activity_height.clamp(90., 420.)))
            .flex_shrink_0()
            .bg(rgb(0x181c22))
            .child(self.h_resize_handle(
                "resize-activity",
                ResizeTarget::Activity,
                self.session.preferences.activity_height,
                cx,
            ))
            .child(
                row()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .bg(rgb(PANEL))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(label(
                        format!("Activity Log ({})", self.activity_log.len()),
                        TEXT,
                    ))
                    .child(spacer())
                    .child(
                        simple("activity-clear", "Clear", cx, |app| {
                            app.activity_log.clear();
                        })
                        .text_size(px(11.))
                        .text_color(rgb(MUTED)),
                    )
                    .child(
                        simple("activity-close", "×", cx, |app| {
                            app.activity_open = false;
                        })
                        .text_color(rgb(MUTED)),
                    ),
            )
            .child(
                column()
                    .id("activity-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .font_family("Menlo")
                    .text_size(px(12.))
                    .when(self.activity_log.is_empty(), |col| {
                        col.child(label("No Git operations recorded in this session yet.", MUTED))
                    })
                    .children(self.activity_log.iter().rev().map(|entry| {
                        let status_color = if entry.is_error { 0xfa9f99 } else { GREEN };
                        let status_icon = if entry.is_error { "✗" } else { "✓" };
                        row()
                            .gap_2()
                            .child(label(status_icon, status_color))
                            .child(label(entry.label.clone(), TEXT))
                            .when(extended, |r| {
                                r.child(label(format!("[{}]", entry.command), TEAL))
                            })
                            .child(label(entry.detail.clone(), MUTED).truncate())
                    })),
            )
    }

    pub(crate) fn shortcuts_modal(&self, cx: &Context<Self>) -> Div {
        let bindings = [
            ("Cmd + P / Cmd + Shift + P", "Open Fuzzy Finder / Command Palette"),
            ("Cmd + J / Cmd + \\", "Toggle Left Sidebar"),
            ("Cmd + K", "Toggle Right Commit / Staging Panel"),
            ("Ctrl + `", "Toggle In-App Terminal"),
            ("Cmd + Shift + F", "Search in Repository Files (git grep)"),
            ("Cmd + Option + F", "Filter References in Left Panel"),
            ("Cmd + + / − / 0", "Zoom In / Out / Reset (50%–200%)"),
            ("Cmd + T / Cmd + Option + O", "Open Launchpad / Repository Management"),
            ("Cmd + Shift + T", "Reopen Last Closed Tab"),
            ("Cmd + W", "Close Diff View or Active Tab"),
            ("Ctrl + Tab / Cmd + Shift + [ or ]", "Switch Between Repository Tabs"),
            ("Alt + ↑ / ↓", "Previous / Next Hunk in Diff View"),
            ("Cmd + Click (Graph)", "Compare Two Commits in Diff View"),
            ("Cmd + Enter", "Commit Staged Changes"),
            ("Cmd + O / N / I", "Open / Clone / Init Repository"),
            ("Cmd + Shift + E / Option + T / O", "Open in Editor / Terminal / Finder"),
            ("Cmd + B", "Create Branch"),
            ("Cmd + F", "Search Commits / In-File Search"),
            ("Cmd + L", "Fetch All"),
            ("Cmd + Shift + S / U", "Stage / Unstage All Changes"),
            ("Cmd + Z / Cmd + Shift + Z", "Undo / Redo Last Git Action"),
            ("Cmd + R", "Refresh Repository"),
            ("Cmd + ,", "Open Preferences"),
            ("Escape", "Close Active Overlay / Dialog"),
        ];
        column()
            .w(px(480.))
            .max_h_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .flex_shrink_0()
                    .child(label("Keyboard Shortcuts", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-shortcuts", "×", cx, |app| {
                        app.shortcuts_open = false;
                    })),
            )
            .child(
                column()
                    .id("keyboard-shortcut-list")
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(bindings.into_iter().map(|(k, desc)| {
                        row()
                            .h(px(26.))
                            .flex_shrink_0()
                            .px_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(desc, TEXT).flex_1())
                            .child(
                                label(k, TEAL)
                                    .font_family("Menlo")
                                    .text_size(px(12.))
                                    .px_2()
                                    .bg(rgb(BACKGROUND))
                                    .rounded_sm(),
                            )
                    })),
            )
    }

    pub(crate) fn palette_items(&self) -> Vec<PaletteEntry> {
        let q = self.palette_query.trim().to_lowercase();
        let actions: [(&'static str, fn(&mut App)); 31] = [
            ("Fetch All", |app| {
                let args = PullMode::FetchAll.args(app.session.preferences.auto_prune);
                app.action("Fetch", &args);
            }),
            ("Pull (Default Mode)", Self::execute_pull_mode),
            ("Push", Self::push_current_branch),
            ("Push All Tags", |app| {
                app.dialog("Push all tags", "Push all local tags to the remote repository?")
            }),
            ("Force Push (with lease)", |app| {
                app.dialog(
                    "Force push (with lease)",
                    "Force push current branch using --force-with-lease?",
                )
            }),
            ("Jump to HEAD Commit", |app| {
                if !app.repo.commits.is_empty() {
                    app.tab = "Graph".into();
                    app.settings = false;
                    app.select_commit(0);
                    app.scroll_history_to_commit(0);
                }
            }),
            ("Search in Repository Files (git grep)…", Self::open_grep),
            ("Create Branch…", |app| app.dialog("Create branch", "")),
            ("Create Tag…", |app| app.dialog("Create tag", "")),
            ("Save Stash…", |app| app.dialog("Save stash", "")),
            ("Pop Latest Stash", |app| {
                app.action("Pop stash", &["stash", "pop"])
            }),
            ("Clear All Stashes…", |app| {
                app.dialog(
                    "Clear all stashes",
                    "Permanently remove every stash in this repository?",
                )
            }),
            ("Apply Patch…", Self::pick_apply_patch),
            ("Git Config Editor…", Self::open_git_config),
            ("Git Flow…", |app| {
                app.gitflow_open = true;
                app.gitflow_name.clear();
            }),
            ("Git LFS…", |app| {
                app.lfs_open = true;
            }),
            ("Git Bisect…", |app| {
                app.bisect_open = true;
            }),
            ("Run Repository Maintenance (git maintenance)", |app| {
                app.action("Maintenance", &["maintenance", "run", "--auto"]);
            }),
            ("View Reflog", Self::open_reflog),
            ("Repository Statistics", Self::open_repo_stats),
            ("Toggle Left Panel", |app| {
                app.sidebar_collapsed = !app.sidebar_collapsed;
            }),
            ("Toggle Right Panel", |app| {
                app.inspector_collapsed = !app.inspector_collapsed;
            }),
            ("Toggle In-App Terminal", Self::open_or_toggle_terminal),
            ("Open Git Console (Live Commands)", Self::open_git_console),
            ("Toggle Activity Log", |app| {
                app.activity_open = !app.activity_open;
            }),
            ("Reopen Closed Tab", Self::reopen_closed_tab),
            ("Open Preferences", Self::open_preferences),
            ("Customize UI Sizes (Live Sliders)", |app| {
                app.ui_tuner_open = !app.ui_tuner_open;
            }),
            ("Open Repository Management", |app| {
                app.settings = false;
                app.tab = "Launchpad".into();
                app.refresh_repo_summaries();
            }),
            ("Initialize Repository from Existing Folder…", Self::pick_init),
            ("Keyboard Shortcuts", |app| {
                app.shortcuts_open = true;
            }),
        ];
        let mut ranked: Vec<(usize, usize, PaletteEntry)> = Vec::new();
        for (name, run) in actions {
            if let Some(score) = fuzzy_match_score(&q, name) {
                ranked.push((score, 0, PaletteEntry::Action(name, run)));
            }
        }
        for branch in &self.repo.branches {
            if let Some(score) = fuzzy_match_score(&q, branch) {
                ranked.push((score, 1, PaletteEntry::Branch(branch.clone())));
            }
        }
        for tag in &self.repo.tags {
            if let Some(score) = fuzzy_match_score(&q, tag) {
                ranked.push((score, 2, PaletteEntry::Tag(tag.clone())));
            }
        }
        for stash in &self.repo.stashes {
            let stash_ref = stash.split(':').next().unwrap_or("stash@{0}").to_string();
            if let Some(score) = fuzzy_match_score(&q, stash) {
                ranked.push((score, 3, PaletteEntry::Stash(stash_ref, stash.clone())));
            }
        }
        if !q.is_empty() {
            for f in &self.repo.files {
                if let Some(score) = fuzzy_match_score(&q, &f.path) {
                    ranked.push((score, 4, PaletteEntry::File(f.path.clone(), f.is_staged())));
                }
            }
            for (idx, commit) in self.repo.commits.iter().take(200).enumerate() {
                let short = &commit.id[..commit.id.len().min(7)];
                let score = fuzzy_match_score(&q, &commit.subject)
                    .or_else(|| fuzzy_match_score(&q, short));
                if let Some(score) = score {
                    ranked.push((
                        score,
                        5,
                        PaletteEntry::Commit(idx, short.to_string(), commit.subject.clone()),
                    ));
                }
            }
        }
        for path in &self.session.paths {
            let repo_name = git::name(path);
            let score = fuzzy_match_score(&q, &repo_name).or_else(|| fuzzy_match_score(&q, path));
            if let Some(score) = score {
                ranked.push((score, 6, PaletteEntry::Repo(repo_name, path.clone())));
            }
        }
        ranked.sort_by_key(|(score, kind_order, _)| (*score, *kind_order));
        ranked.into_iter().take(60).map(|(_, _, entry)| entry).collect()
    }

    pub(crate) fn run_palette_entry(&mut self, entry: PaletteEntry) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_selected = 0;
        if self.editing == Some(Field::PaletteQuery) {
            self.editing = None;
        }
        match entry {
            PaletteEntry::Action(_, run) => run(self),
            PaletteEntry::Branch(branch) => {
                if self.real() && self.repo.branch != branch {
                    self.action("Checkout branch", &["switch", "--", &branch]);
                }
            }
            PaletteEntry::Tag(tag) => {
                let tag_label = format!("tag: {tag}");
                if let Some(idx) = self.repo.commits.iter().position(|c| {
                    c.refs
                        .split(',')
                        .any(|r| r.trim() == tag_label || r.trim() == tag)
                }) {
                    self.tab = "Graph".into();
                    self.settings = false;
                    self.select_commit(idx);
                    self.scroll_history_to_commit(idx);
                } else if self.real() {
                    let tag_ref = format!("refs/tags/{tag}");
                    self.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
                }
            }
            PaletteEntry::Stash(stash_ref, _) => {
                self.tab = "Graph".into();
                self.settings = false;
                self.select_stash(&stash_ref);
            }
            PaletteEntry::File(path, staged) => {
                self.tab = "Graph".into();
                self.settings = false;
                if self.repo.files.iter().any(|f| f.path == path && f.is_conflicted()) {
                    self.resolve_file(path);
                } else {
                    self.working_tree();
                    self.select_file(path, staged);
                }
            }
            PaletteEntry::Commit(idx, _, _) => {
                self.tab = "Graph".into();
                self.settings = false;
                self.select_commit(idx);
                self.scroll_history_to_commit(idx);
            }
            PaletteEntry::Repo(_, path) => self.open(path),
        }
    }

    pub(crate) fn command_palette_modal(&self, cx: &Context<Self>) -> Div {
        let items = self.palette_items();
        let selected = if items.is_empty() {
            0
        } else {
            self.palette_selected.min(items.len() - 1)
        };
        column()
            .w(px(560.))
            .max_h(px(480.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x4e5970))
            .rounded_lg()
            .p_3()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(icons::icon("icons/search.svg", 15., TEAL))
                    .child(
                        self.input(
                            Field::PaletteQuery,
                            "Fuzzy find commands, branches, tags, commits, files, or repos…",
                            &self.palette_query,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(label("⌘P", MUTED).font_family("Menlo").text_size(px(11.)))
                    .child(simple("close-palette", "×", cx, |app| {
                        app.palette_open = false;
                        app.palette_query.clear();
                        app.palette_selected = 0;
                    })),
            )
            .child(
                column()
                    .id("palette-list")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .gap_1()
                    .when(items.is_empty(), |list| {
                        list.child(
                            label("No matching commands, refs, commits, files, or repositories", MUTED)
                                .p_2(),
                        )
                    })
                    .children(items.into_iter().enumerate().map(|(idx, entry)| {
                        let is_sel = idx == selected;
                        let (badge, title, color) = match &entry {
                            PaletteEntry::Action(name, _) => ("Command", (*name).to_string(), TEXT),
                            PaletteEntry::Branch(b) => ("Branch", format!("Switch to {b}"), TEAL),
                            PaletteEntry::Tag(t) => ("Tag", format!("Jump to tag {t}"), 0xe0b25c),
                            PaletteEntry::Stash(_, label_str) => {
                                ("Stash", format!("Inspect {label_str}"), 0xb48ead)
                            }
                            PaletteEntry::File(p, staged) => (
                                if *staged { "Staged" } else { "File" },
                                format!("Open diff: {p}"),
                                TEXT,
                            ),
                            PaletteEntry::Commit(_, sha, subj) => {
                                ("Commit", format!("{sha}  {subj}"), TEXT)
                            }
                            PaletteEntry::Repo(name, _) => ("Repo", format!("Open {name}"), GREEN),
                        };
                        simple(("pal-item", idx), "", cx, move |app| {
                            app.run_palette_entry(entry.clone());
                        })
                        .h(px(30.))
                        .px_2()
                        .bg(rgb(if is_sel { SELECTED } else { 0x22262e }))
                        .child(label(title, color).flex_1().truncate())
                        .child(
                            label(badge, MUTED)
                                .text_size(px(10.5))
                                .px_2()
                                .bg(rgb(BACKGROUND))
                                .rounded_sm(),
                        )
                    })),
            )
            .child(
                row()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label("↑↓ Navigate   ·   Enter Run   ·   Esc Close", MUTED)
                            .text_size(px(11.)),
                    ),
            )
    }

    pub(crate) fn reflog_modal(&self, cx: &Context<Self>) -> Div {
        let entries = self.reflog_entries.as_deref().unwrap_or_default();
        column()
            .w(px(680.))
            .max_h(px(520.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Repository Reflog (Local History)", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-reflog", "×", cx, |app| {
                        app.reflog_entries = None;
                    })),
            )
            .child(
                column()
                    .id("reflog-list")
                    .max_h(px(430.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(entries.iter().enumerate().map(|(idx, (sha, selector, msg))| {
                        let sha_reset = sha.clone();
                        let sha_co = sha.clone();
                        row()
                            .h(px(30.))
                            .px_2()
                            .gap_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(
                                label(sha.chars().take(7).collect::<String>(), TEAL)
                                    .font_family("Menlo")
                                    .text_size(px(12.))
                                    .w(px(64.)),
                            )
                            .child(
                                label(selector.clone(), MUTED)
                                    .font_family("Menlo")
                                    .text_size(px(11.))
                                    .w(px(80.)),
                            )
                            .child(label(msg.clone(), TEXT).flex_1().truncate())
                            .child(outlined(
                                simple(("reflog-co", idx), "Checkout", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Checkout commit", &sha_co);
                                })
                                .text_size(px(11.)),
                                false,
                            ))
                            .child(outlined(
                                simple(("reflog-rst", idx), "Reset Mixed", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Reset Mixed", &sha_reset);
                                })
                                .text_size(px(11.)),
                                false,
                            ))
                    })),
            )
    }

    pub(crate) fn interactive_rebase_modal(&self, cx: &Context<Self>) -> Div {
        let Some(state) = &self.interactive_rebase else {
            return column();
        };
        let short_base: String = state.base.chars().take(7).collect();
        let count = state.steps.len();
        column()
            .w(px(680.))
            .max_h(px(540.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(
                        label(
                            format!("Interactive Rebase onto {short_base} ({count} commits)"),
                            TEXT,
                        )
                        .text_size(px(17.)),
                    )
                    .child(spacer())
                    .child(simple("close-irebase", "×", cx, |app| {
                        app.interactive_rebase = None;
                    })),
            )
            .child(
                label(
                    "Click an action to cycle pick → squash → fixup → drop, or reorder commits with ↑ / ↓.",
                    MUTED,
                )
                .text_size(px(12.)),
            )
            .child(
                column()
                    .id("irebase-list")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(state.steps.iter().enumerate().map(|(idx, step)| {
                        let action_color = match step.action {
                            "pick" => GREEN,
                            "squash" | "fixup" => 0xf0c674,
                            "drop" => 0xfa9f99,
                            _ => TEXT,
                        };
                        row()
                            .h(px(32.))
                            .px_2()
                            .gap_2()
                            .bg(rgb(BACKGROUND))
                            .rounded_sm()
                            .child(outlined(
                                simple(("ireb-act", idx), step.action, cx, move |app| {
                                    if let Some(st) = &mut app.interactive_rebase {
                                        if let Some(s) = st.steps.get_mut(idx) {
                                            s.action = match s.action {
                                                "pick" => "squash",
                                                "squash" => "fixup",
                                                "fixup" => "drop",
                                                _ => "pick",
                                            };
                                        }
                                    }
                                })
                                .w(px(68.))
                                .justify_center()
                                .text_color(rgb(action_color)),
                                false,
                            ))
                            .child(
                                label(step.sha.chars().take(7).collect::<String>(), TEAL)
                                    .font_family("Menlo")
                                    .text_size(px(12.))
                                    .w(px(64.)),
                            )
                            .child(label(step.subject.clone(), TEXT).flex_1().truncate())
                            .when(idx > 0, |r| {
                                r.child(simple(("ireb-up", idx), "↑", cx, move |app| {
                                    if let Some(st) = &mut app.interactive_rebase {
                                        st.steps.swap(idx, idx - 1);
                                    }
                                }))
                            })
                            .when(idx + 1 < count, |r| {
                                r.child(simple(("ireb-dn", idx), "↓", cx, move |app| {
                                    if let Some(st) = &mut app.interactive_rebase {
                                        st.steps.swap(idx, idx + 1);
                                    }
                                }))
                            })
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .child(outlined(
                        simple(
                            "run-irebase",
                            "Start Rebase",
                            cx,
                            Self::execute_interactive_rebase,
                        ),
                        true,
                    ))
                    .child(simple("cancel-irebase", "Cancel", cx, |app| {
                        app.interactive_rebase = None;
                    })),
            )
    }

    pub(crate) fn repo_stats_modal(&self, cx: &Context<Self>) -> Div {
        let contributors = self.stats_contributors.as_deref().unwrap_or_default();
        let total_commits: usize = contributors.iter().map(|(c, _)| *c).sum();
        let stats = [
            ("Total Commits", total_commits.to_string()),
            ("Local Branches", self.repo.branches.len().to_string()),
            ("Remote Branches", self.repo.remote_branches.len().to_string()),
            ("Tags", self.repo.tags.len().to_string()),
            ("Stashes", self.repo.stashes.len().to_string()),
            ("Worktrees", self.repo.worktrees.len().to_string()),
        ];
        column()
            .w(px(540.))
            .max_h(px(520.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Repository Statistics", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-stats", "×", cx, |app| {
                        app.stats_contributors = None;
                    })),
            )
            .child(
                row().flex_wrap().gap_2().children(stats.into_iter().map(|(k, v)| {
                    column()
                        .w(px(156.))
                        .p_2()
                        .rounded_md()
                        .bg(rgb(BACKGROUND))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(label(v, TEAL).text_size(px(18.)))
                        .child(label(k, MUTED).text_size(px(11.)))
                })),
            )
            .child(label("Contributors (All Branches)", MUTED).text_size(px(12.)))
            .child(
                column()
                    .id("stats-contributors")
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(contributors.iter().map(|(count, author)| {
                        row()
                            .h(px(26.))
                            .px_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(author.clone(), TEXT).flex_1())
                            .child(label(format!("{count} commits"), GREEN).text_size(px(12.)))
                    })),
            )
    }

    pub(crate) fn gitflow_modal(&self, cx: &Context<Self>) -> Div {
        let name = self.gitflow_name.trim().to_string();
        column()
            .w(px(500.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Git Flow", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-gitflow", "×", cx, |app| {
                        app.gitflow_open = false;
                    })),
            )
            .child(
                label(
                    "Defaults: main, develop, feature/, release/, hotfix/ (saved in local Git config).",
                    MUTED,
                )
                .text_size(px(12.)),
            )
            .child(outlined(
                simple("gf-init", "Initialize Git Flow (write config & create develop)", cx, |app| {
                    if !app.real() {
                        return;
                    }
                    let prod_branch = if app.repo.branches.iter().any(|b| b == "main") {
                        "main"
                    } else if app.repo.branches.iter().any(|b| b == "master") {
                        "master"
                    } else if !app.repo.branch.is_empty() && app.repo.branch != "HEAD" {
                        app.repo.branch.as_str()
                    } else {
                        "main"
                    };
                    if let Err(error) = git::edit_local_config_atomically(&app.repo.root, || Ok(vec![
                        ["", "gitflow.branch.master", prod_branch],
                        ["", "gitflow.branch.develop", "develop"],
                        ["", "gitflow.prefix.feature", "feature/"],
                        ["", "gitflow.prefix.release", "release/"],
                        ["", "gitflow.prefix.hotfix", "hotfix/"],
                        ["", "gitflow.prefix.versiontag", ""],
                    ])) {
                        app.notice = error;
                        app.error = true;
                        return;
                    }
                    app.gitflow_open = false;
                    if !app.repo.branches.iter().any(|b| b == "develop") {
                        app.action("Init Git Flow", &["branch", "develop"]);
                    } else {
                        app.notice = "Git Flow configuration saved".into();
                        app.error = false;
                    }
                }),
                false,
            ))
            .child(self.input(Field::GitFlowName, "Branch name (e.g. login-page or 1.2.0)", &self.gitflow_name, cx))
            .child(
                row().gap_2().children(
                    [
                        ("Start Feature", "feature/"),
                        ("Start Release", "release/"),
                        ("Start Hotfix", "hotfix/"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (btn, prefix))| {
                        let full = format!("{prefix}{name}");
                        let enabled = !name.is_empty();
                        outlined(
                            simple(("gf-start", idx), btn, cx, move |app| {
                                if enabled && app.real() {
                                    app.gitflow_open = false;
                                    app.gitflow_name.clear();
                                    let base = if prefix == "hotfix/" {
                                        app.repo
                                            .branches
                                            .iter()
                                            .find(|b| b.as_str() == "main" || b.as_str() == "master")
                                            .cloned()
                                    } else {
                                        app.repo
                                            .branches
                                            .iter()
                                            .find(|b| b.as_str() == "develop")
                                            .cloned()
                                    };
                                    if let Some(base_branch) = base {
                                        let base_ref = format!("refs/heads/{base_branch}");
                                        app.action(
                                            "Git Flow Start",
                                            &["switch", "-c", &full, "--", &base_ref],
                                        );
                                    } else {
                                        app.action("Git Flow Start", &["switch", "-c", &full]);
                                    }
                                }
                            }),
                            enabled,
                        )
                    }),
                ),
            )
    }

    pub(crate) fn lfs_modal(&self, cx: &Context<Self>) -> Div {
        let items: [(&str, &[&str]); 6] = [
            ("LFS Status", &["lfs", "status"]),
            ("LFS Fetch", &["lfs", "fetch"]),
            ("LFS Checkout", &["lfs", "checkout"]),
            ("LFS Pull", &["lfs", "pull"]),
            ("LFS Push", &["lfs", "push", "--all"]),
            ("LFS Prune", &["lfs", "prune"]),
        ];
        column()
            .w(px(440.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_2()
            .child(
                row()
                    .child(label("Git LFS", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-lfs", "×", cx, |app| {
                        app.lfs_open = false;
                    })),
            )
            .children(items.into_iter().enumerate().map(|(idx, (label_text, args))| {
                outlined(
                    simple(("lfs-cmd", idx), label_text, cx, move |app| {
                        app.lfs_open = false;
                        if label_text == "LFS Push" {
                            let remote = app.primary_remote();
                            if !remote.is_empty() && !remote.starts_with('-') {
                                app.action(label_text, &["lfs", "push", "--all", "--", &remote]);
                            }
                        } else {
                            app.action(label_text, args);
                        }
                    }),
                    false,
                )
            }))
    }

    pub(crate) fn bisect_modal(&self, cx: &Context<Self>) -> Div {
        let active = self.repo.is_bisecting;
        let items: [(&str, &[&str]); 5] = [
            ("Start Bisect (HEAD)", &["bisect", "start"]),
            ("Mark Current Commit Bad", &["bisect", "bad"]),
            ("Mark Current Commit Good", &["bisect", "good"]),
            ("Skip Current Commit", &["bisect", "skip"]),
            ("Reset / Finish Bisect", &["bisect", "reset"]),
        ];
        column()
            .w(px(460.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_2()
            .child(
                row()
                    .child(label("Git Bisect", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-bisect", "×", cx, |app| {
                        app.bisect_open = false;
                    })),
            )
            .child(
                label(
                    if active {
                        "Bisect session is currently active on this repository."
                    } else {
                        "Binary-search commit history to find the commit that introduced a bug."
                    },
                    if active { TEAL } else { MUTED },
                )
                .text_size(px(12.)),
            )
            .children(items.into_iter().enumerate().map(|(idx, (label_text, args))| {
                outlined(
                    simple(("bisect-cmd", idx), label_text, cx, move |app| {
                        app.bisect_open = false;
                        app.action(label_text, args);
                    }),
                    false,
                )
            }))
    }

    pub(crate) fn git_config_modal(&self, cx: &Context<Self>) -> Div {
        let entries = self.git_config_entries.as_deref().unwrap_or_default();
        column()
            .w(px(660.))
            .max_h(px(540.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Repository Git Config (.git/config)", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-gitconfig", "×", cx, |app| {
                        app.git_config_entries = None;
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        self.input(Field::ConfigKey, "key (e.g. core.autocrlf)", &self.config_key_input, cx)
                            .w(px(220.)),
                    )
                    .child(
                        self.input(Field::ConfigVal, "value", &self.config_val_input, cx)
                            .flex_1(),
                    )
                    .child(outlined(
                        simple("set-gitconfig", "Set", cx, |app| {
                            let k = app.config_key_input.trim().to_string();
                            let v = app.config_val_input.trim().to_string();
                            if k.is_empty() || !app.real() {
                                return;
                            }
                            match git::run(&app.repo.root, &["config", "--local", "--", &k, &v]) {
                                Ok(_) => {
                                    app.config_key_input.clear();
                                    app.config_val_input.clear();
                                    app.open_git_config();
                                    app.notice = format!("Set {k} = {v}");
                                    app.error = false;
                                }
                                Err(err) => {
                                    app.notice = err;
                                    app.error = true;
                                }
                            }
                        }),
                        true,
                    )),
            )
            .child(
                column()
                    .id("gitconfig-list")
                    .max_h(px(380.))
                    .overflow_y_scroll()
                    .gap_1()
                    .font_family("Menlo")
                    .text_size(px(12.))
                    .children(entries.iter().enumerate().map(|(idx, (k, v))| {
                        let key_unset = k.clone();
                        row()
                            .h(px(26.))
                            .px_2()
                            .gap_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(k.clone(), TEAL).w(px(230.)).truncate())
                            .child(label(v.clone(), TEXT).flex_1().truncate())
                            .child(
                                simple(("unset-cfg", idx), "×", cx, move |app| {
                                    if !app.real() {
                                        return;
                                    }
                                    match git::run(
                                        &app.repo.root,
                                        &["config", "--local", "--unset", "--", &key_unset],
                                    ) {
                                        Ok(_) => {
                                            app.open_git_config();
                                            app.notice = format!("Unset {key_unset}");
                                            app.error = false;
                                        }
                                        Err(err) => {
                                            app.notice = err;
                                            app.error = true;
                                        }
                                    }
                                })
                                .text_color(rgb(0xe87b7b)),
                            )
                    })),
            )
    }

    pub(crate) fn ref_context_menu(
        &self,
        menu: &RefContextMenu,
        cx: &Context<Self>,
    ) -> Div {
        let kind = menu.kind;
        let value = menu.value.clone();
        let is_soloed = self.solo_branch.as_ref().is_some_and(|(b, _)| b == &value);
        let is_hidden = self.hidden_branches.contains_key(&value);
        let solo_label = if is_soloed { "Stop soloing" } else { "Solo branch" };
        let hide_label = if is_hidden { "Unhide branch" } else { "Hide branch" };
        let already_maximized =
            self.sidebar_sections.len() == 1 && self.sidebar_sections.contains(value.as_str());
        let mut commands: Vec<&str> = match kind {
            "Branch actions" => vec![
                "Checkout branch",
                "Push",
                "Set Upstream",
                "Set upstream & push",
                "Unset upstream",
                "Compare against current branch",
                "Fast-forward current branch",
                solo_label,
                hide_label,
                "Copy branch name",
                "Rename branch",
                "Merge branch",
                "Rebase onto branch",
                "Interactive rebase onto branch",
                "Create worktree from branch",
                "Delete branch",
                "Force delete branch",
            ],
            "Remote branch actions" => vec![
                "Checkout remote branch",
                "Compare against current branch",
                "Merge remote branch",
                "Rebase onto remote branch",
                "Interactive rebase onto remote branch",
                "Fetch remote",
                "View remote in browser",
                "Copy link to branch on remote",
                solo_label,
                hide_label,
                "Copy branch name",
                "Edit remote URL",
                "Delete remote branch",
                "Remove remote",
            ],
            "Remote actions" => vec![
                "Fetch remote",
                "Prune remote",
                "View remote in browser",
                "Edit remote URL",
                "Remove remote",
            ],
            "Tag actions" => vec![
                "Checkout tag",
                "Create branch from tag",
                "Compare against current branch",
                "Copy tag name",
                "Push tag",
                "Delete tag",
                "Delete tag from remote",
            ],
            "Stash actions" => vec![
                "Inspect stash",
                "Apply stash",
                "Pop stash",
                "Create branch from stash",
                "Drop stash",
            ],
            "Worktree actions" => vec!["Open worktree", "Remove worktree"],
            "Submodule actions" => vec![
                "Open submodule",
                "Update submodule",
                "Sync submodule",
            ],
            "WIP actions" => vec![
                "Stage all changes",
                "Unstage all changes",
                "Create patch from uncommitted changes",
                "Stash all changes",
                "Discard all changes",
            ],
            "Local section actions" => vec![
                "Create branch",
                "Hide all local branches",
                "Show all local branches",
                "Maximize this section",
            ],
            "Remote section actions" => vec![
                "Fetch all remotes",
                "Add remote",
                "Hide all remote branches",
                "Show all remote branches",
                "Maximize this section",
            ],
            "Tags section actions" => vec![
                "Create tag",
                "Push all tags",
                if self.hide_tags_in_graph {
                    "Show all tags in graph"
                } else {
                    "Hide all tags in graph"
                },
                "Maximize this section",
            ],
            "Stashes section actions" => vec![
                "Save stash",
                "Pop latest stash",
                if self.hide_stashes_in_graph {
                    "Show all stashes in graph"
                } else {
                    "Hide all stashes in graph"
                },
                "Clear all stashes",
                "Maximize this section",
            ],
            "Submodules section actions" => vec![
                "Add submodule",
                "Update submodules",
                "Maximize this section",
            ],
            "Worktrees section actions" => vec![
                "Add worktree",
                "Maximize this section",
            ],
            _ => vec![],
        };
        if already_maximized {
            commands.retain(|&c| c != "Maximize this section");
        }
        let mut col = column()
            .w(px(236.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_1p5()
            .child(
                label(value.clone(), MUTED)
                    .px_3()
                    .py_1()
                    .text_size(px(11.))
                    .truncate(),
            )
            .child(gpui::div().h(px(1.)).my_1().mx_2().bg(rgb(0x343a46)));
        for (idx, &name) in commands.iter().enumerate() {
            let val = value.clone();
            let destructive = matches!(
                name,
                "Delete branch"
                    | "Force delete branch"
                    | "Delete remote branch"
                    | "Remove remote"
                    | "Delete tag"
                    | "Delete tag from remote"
                    | "Drop stash"
                    | "Clear all stashes"
                    | "Discard all changes"
                    | "Remove worktree"
            );
            col = col.child(
                button(("rctx-item", idx), name, cx, move |app, _, cx| {
                    app.ref_menu = None;
                    match name {
                        "Checkout branch" => app.action("Checkout", &["switch", "--", &val]),
                        "Compare against current branch" => {
                            let reference = match kind {
                                "Tag actions" => format!("refs/tags/{val}"),
                                _ => Self::branch_ref(&val, kind == "Remote branch actions"),
                            };
                            app.compare_ref_with_head(&reference);
                        }
                        "Fast-forward current branch" => {
                            app.action("Fast-forward", &["merge", "--ff-only", "--", &format!("refs/heads/{val}")])
                        }
                        "Push" => {
                            app.push_branch(&val, false);
                        }
                        "Set Upstream" => {
                            app.open_set_upstream_prompt(
                                &val,
                                crate::UpstreamPromptIntent::SetUpstreamOnly,
                            );
                        }
                        "Set upstream & push" => {
                            app.open_set_upstream_prompt(&val, crate::UpstreamPromptIntent::Push);
                        }
                        "Unset upstream" => {
                            app.action("Unset upstream", &["branch", "--unset-upstream", "--", &val]);
                        }
                        "Solo branch" | "Stop soloing" => app.solo_branch(&val, kind == "Remote branch actions"),
                        "Hide branch" | "Unhide branch" => app.toggle_hide_branch(&val, kind == "Remote branch actions"),
                        "Copy branch name" => {
                            cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                            app.notice = format!("Copied branch name: {val}");
                            app.error = false;
                        }
                        "Rename branch" => {
                            app.dialog("Rename branch", &val);
                            if let Some(d) = &mut app.dialog {
                                d.extra = val.clone();
                            }
                        }
                        "Merge branch" => app.dialog("Merge branch", &val),
                        "Rebase onto branch" => {
                            app.action("Rebase", &["rebase", "--no-update-refs", "--no-autostash", "--", &format!("refs/heads/{val}")])
                        }
                        "Interactive rebase onto branch" => app.open_interactive_rebase(&format!("refs/heads/{val}")),
                        "Create worktree from branch" => {
                            app.dialog("Add worktree", "");
                            if let Some(d) = &mut app.dialog {
                                d.extra = val.clone();
                            }
                        }
                        "Delete branch" => app.dialog("Delete branch", &val),
                        "Force delete branch" => {
                            app.dialog("Force delete branch", &val)
                        }
                        "Checkout remote branch" => {
                            app.checkout_remote_branch(&val);
                        }
                        "Merge remote branch" => {
                            app.action("Merge", &["merge", "--no-edit", "--", &format!("refs/remotes/{val}")])
                        }
                        "Rebase onto remote branch" => {
                            app.action("Rebase", &["rebase", "--no-update-refs", "--no-autostash", "--", &format!("refs/remotes/{val}")])
                        }
                        "Interactive rebase onto remote branch" => {
                            app.open_interactive_rebase(&format!("refs/remotes/{val}"));
                        }
                        "Fetch remote" | "Prune remote" | "View remote in browser" | "Edit remote URL" | "Remove remote" => {
                            let remote = if kind == "Remote branch actions" {
                                match git::remote_branch_target(&app.repo.root, &val) {
                                    Ok((remote, _)) => remote,
                                    Err(error) => {
                                        app.notice = error;
                                        app.error = true;
                                        cx.notify();
                                        return;
                                    }
                                }
                            } else {
                                val.clone()
                            };
                            if name == "Fetch remote" {
                                app.action(name, &["fetch", "--", &remote]);
                            } else if name == "Prune remote" {
                                app.action(name, &["remote", "prune", "--", &remote]);
                            } else if name == "View remote in browser" {
                                let raw = git::remote_url(&app.repo.root, &remote);
                                match git::remote_web_url(&raw) {
                                    Some(url) => {
                                        if let Err(err) = std::process::Command::new("open").arg(&url).spawn() {
                                            app.notice = format!("Could not open browser: {err}");
                                            app.error = true;
                                        } else {
                                            app.notice = format!("Opened {url}");
                                            app.error = false;
                                        }
                                    }
                                    None => {
                                        app.notice = format!("Could not build a web URL for remote {remote}");
                                        app.error = true;
                                    }
                                }
                            } else {
                                app.dialog(name, &remote);
                                if name == "Edit remote URL" {
                                    let url = git::remote_url(&app.repo.root, &remote);
                                    if let Some(d) = &mut app.dialog {
                                        d.extra = url;
                                    }
                                }
                            }
                        }
                        "Delete remote branch" => app.dialog("Delete remote branch", &val),
                        "Copy link to branch on remote" => {
                            match git::remote_branch_target(&app.repo.root, &val) {
                                Ok((remote, source)) => {
                                    let raw = git::remote_url(&app.repo.root, &remote);
                                    match git::branch_remote_url(&raw, &source) {
                                        Some(link) => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(link));
                                            app.notice = format!("Copied branch link for {val}");
                                            app.error = false;
                                        }
                                        None => {
                                            app.notice = format!("Could not build web link for remote {remote}");
                                            app.error = true;
                                        }
                                    }
                                }
                                Err(error) => {
                                    app.notice = error;
                                    app.error = true;
                                }
                            }
                        }
                        "Checkout tag" => {
                            let tag_ref = format!("refs/tags/{val}");
                            app.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
                        }
                        "Create branch from tag" => {
                            app.dialog("Create branch at commit", "");
                            if let Some(d) = &mut app.dialog {
                                d.extra = format!("refs/tags/{val}");
                            }
                        }
                        "Copy tag name" => {
                            cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                            app.notice = format!("Copied tag name: {val}");
                            app.error = false;
                        }
                        "Push tag" => {
                            let remote = app.primary_remote();
                            let tag_ref = format!("refs/tags/{val}");
                            app.action("Push tag", &["push", "--", &remote, &tag_ref]);
                        }
                        "Delete tag" => app.dialog("Delete tag", &val),
                        "Delete tag from remote" => {
                            let remote = app.primary_remote();
                            app.dialog("Delete tag from remote", &val);
                            if let Some(dialog) = &mut app.dialog {
                                dialog.extra = remote;
                            }
                        }
                        "Inspect stash" => app.select_stash(&val),
                        "Apply stash" => app.action("Apply stash", &["stash", "apply", &val]),
                        "Pop stash" => app.action("Pop stash", &["stash", "pop", &val]),
                        "Create branch from stash" => {
                            app.dialog("Create branch from stash", "");
                            if let Some(d) = &mut app.dialog {
                                d.extra = val.clone();
                            }
                        }
                        "Open worktree" => app.open(val.clone()),
                        "Remove worktree" => {
                            app.dialog("Remove worktree", &val)
                        }
                        "Open submodule" => {
                            let full = std::path::Path::new(&app.repo.root).join(&val);
                            app.open(full.to_string_lossy().into_owned());
                        }
                        "Update submodule" => app.dialog("Update submodule", &val),
                        "Sync submodule" => app.action(
                            "Sync submodule",
                            &["submodule", "sync", "--recursive", "--", &val],
                        ),
                        "Stage all changes" => app.stage_all_changes_with_empty_dirs(),
                        "Unstage all changes" => {
                            app.action("Unstage all", &["reset", "--mixed", "HEAD"])
                        }
                        "Create patch from uncommitted changes" => app.save_wip_patch(cx),
                        "Stash all changes" => app.dialog("Save stash", ""),
                        "Discard all changes" => app.dialog("Discard all changes", ""),
                        "Create branch" => app.dialog("Create branch", ""),
                        "Hide all local branches" => app.hide_all_branches(false),
                        "Show all local branches" => app.show_all_branches(false),
                        "Fetch all remotes" => {
                            let args = PullMode::FetchAll
                                .args(app.session.preferences.auto_prune);
                            app.action("Fetch", &args);
                        }
                        "Add remote" => app.dialog("Add remote", ""),
                        "Hide all remote branches" => app.hide_all_branches(true),
                        "Show all remote branches" => app.show_all_branches(true),
                        "Create tag" => app.dialog("Create tag", ""),
                        "Push all tags" => app.dialog(
                            "Push all tags",
                            "Push all local tags to the remote repository?",
                        ),
                        "Hide all tags in graph" => {
                            app.hide_tags_in_graph = true;
                            app.notice = "Hid tags in commit graph".into();
                            app.error = false;
                        }
                        "Show all tags in graph" => {
                            app.hide_tags_in_graph = false;
                            app.notice = "Showing tags in commit graph".into();
                            app.error = false;
                        }
                        "Save stash" => app.dialog("Save stash", ""),
                        "Pop latest stash" => app.action("Pop stash", &["stash", "pop"]),
                        "Hide all stashes in graph" => {
                            app.hide_stashes_in_graph = true;
                            app.notice = "Hid stashes in commit graph".into();
                            app.error = false;
                        }
                        "Show all stashes in graph" => {
                            app.hide_stashes_in_graph = false;
                            app.notice = "Showing stashes in commit graph".into();
                            app.error = false;
                        }
                        "Clear all stashes" => app.dialog(
                            "Clear all stashes",
                            "Permanently remove every stash in this repository?",
                        ),
                        "Add submodule" => app.dialog("Add submodule", ""),
                        "Update submodules" => app.action(
                            "Update submodules",
                            &["submodule", "update", "--init", "--recursive"],
                        ),
                        "Add worktree" => app.dialog("Add worktree", ""),
                        "Maximize this section" => app.maximize_sidebar_section(&val),
                        _ => app.dialog(name, &val),
                    }
                })
                .h(px(26.))
                .px_3()
                .text_size(px(12.5))
                .text_color(rgb(if destructive { 0xe87b7b } else { TEXT })),
            );
        }
        col
    }

    pub(crate) fn handle_tuner_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((key, left, width)) = self.dragging_slider {
            if event.pressed_button != Some(gpui::MouseButton::Left) {
                self.dragging_slider = None;
                self.save();
                return true;
            }
            let (min, max) = key.range();
            let f = ((f32::from(event.position.x) - left) / width.max(1.0)).clamp(0.0, 1.0);
            key.set(&mut self.session.preferences.ui_metrics, min + f * (max - min));
            cx.notify();
            return true;
        }
        if let Some((smx, smy, ix, iy)) = self.dragging_tuner_move {
            if event.pressed_button != Some(gpui::MouseButton::Left) {
                self.dragging_tuner_move = None;
                return true;
            }
            let win_w = f32::from(window.viewport_size().width);
            let win_h = f32::from(window.viewport_size().height);
            self.ui_tuner_pos = (
                (ix + f32::from(event.position.x) - smx).clamp(8., (win_w - 120.).max(8.)),
                (iy + f32::from(event.position.y) - smy).clamp(36., (win_h - 60.).max(36.)),
            );
            cx.notify();
            return true;
        }
        if let Some((smx, smy, iw, ih)) = self.dragging_tuner_resize {
            if event.pressed_button != Some(gpui::MouseButton::Left) {
                self.dragging_tuner_resize = None;
                return true;
            }
            self.ui_tuner_size = (
                (iw + f32::from(event.position.x) - smx).clamp(280., 680.),
                (ih + f32::from(event.position.y) - smy).clamp(220., 800.),
            );
            cx.notify();
            return true;
        }
        false
    }

    pub(crate) fn handle_tuner_mouse_up(&mut self, cx: &mut Context<Self>) -> bool {
        let mut handled = false;
        if self.dragging_slider.take().is_some() {
            self.save();
            handled = true;
        }
        if self.dragging_tuner_move.take().is_some()
            || self.dragging_tuner_resize.take().is_some()
        {
            handled = true;
        }
        if handled {
            cx.notify();
        }
        handled
    }

    pub(crate) fn ui_tuner_popup(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let (x, y) = self.ui_tuner_pos;
        let (w, h) = self.ui_tuner_size;
        let metrics = &self.session.preferences.ui_metrics;
        let groups: &[(&str, &[crate::UiMetricKey])] = &[
            (
                "Typography",
                &[
                    crate::UiMetricKey::UiFont,
                    crate::UiMetricKey::CommitSubjectFont,
                    crate::UiMetricKey::CommitMetaFont,
                    crate::UiMetricKey::DiffFont,
                    crate::UiMetricKey::ToolbarFont,
                    crate::UiMetricKey::CommitInputFont,
                ],
            ),
            (
                "Commit Graph",
                &[
                    crate::UiMetricKey::GraphRowH,
                    crate::UiMetricKey::GraphNodeSize,
                    crate::UiMetricKey::GraphLaneStep,
                    crate::UiMetricKey::GraphHeaderH,
                ],
            ),
            (
                "Layout & Chrome",
                &[
                    crate::UiMetricKey::TabBarH,
                    crate::UiMetricKey::ToolbarH,
                    crate::UiMetricKey::StatusBarH,
                    crate::UiMetricKey::SidebarRowH,
                    crate::UiMetricKey::FileRowH,
                ],
            ),
            (
                "Spacing & Padding",
                &[
                    crate::UiMetricKey::SectionHeaderH,
                    crate::UiMetricKey::PanelPad,
                    crate::UiMetricKey::DiffLineH,
                ],
            ),
        ];

        let mut list = column().flex_1().min_h_0().id("ui-tuner-scroll").overflow_y_scroll().px_3().py_2().gap_3();
        let mut slider_idx = 0usize;
        for (group_title, keys) in groups {
            let mut sec = column().gap_2().child(
                label((*group_title).to_uppercase(), TEAL)
                    .text_size(px(10.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD),
            );
            for &key in *keys {
                let idx = slider_idx;
                slider_idx += 1;
                let val = key.get(metrics);
                let def = key.default_val();
                let (min, max) = key.range();
                let frac = ((val - min) / (max - min).max(0.001)).clamp(0.0, 1.0);
                let is_custom = (val - def).abs() > 0.05;
                let track_bounds = std::rc::Rc::new(std::cell::Cell::new((0.0_f32, 240.0_f32)));
                let tb_measure = track_bounds.clone();
                let tb_click = track_bounds.clone();
                let val_text = if (val.fract()).abs() < 0.05 {
                    format!("{}px", val.round() as i32)
                } else {
                    format!("{val:.1}px")
                };
                sec = sec.child(
                    column()
                        .gap(px(4.))
                        .child(
                            row()
                                .justify_between()
                                .child(label(key.label(), TEXT).text_size(px(11.5)))
                                .child(
                                    row()
                                        .gap_1p5()
                                        .child(
                                            label(val_text, if is_custom { TEAL } else { MUTED })
                                                .font_family("Menlo")
                                                .text_size(px(11.)),
                                        )
                                        .when(is_custom, |r| {
                                            r.child(
                                                simple(("tuner-reset", idx), "↺", cx, move |app| {
                                                    key.set(
                                                        &mut app.session.preferences.ui_metrics,
                                                        def,
                                                    );
                                                    app.save();
                                                })
                                                .min_h(px(16.))
                                                .h(px(16.))
                                                .px_1()
                                                .text_size(px(10.5))
                                                .text_color(rgb(MUTED)),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            gpui::div()
                                .id(("tuner-slider", idx))
                                .relative()
                                .h(px(16.))
                                .w_full()
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        let (left, width) = tb_click.get();
                                        let w_safe = width.max(1.0);
                                        let f = ((f32::from(ev.position.x) - left) / w_safe)
                                            .clamp(0.0, 1.0);
                                        key.set(
                                            &mut app.session.preferences.ui_metrics,
                                            min + f * (max - min),
                                        );
                                        app.dragging_slider = Some((key, left, w_safe));
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    gpui::canvas(
                                        move |bounds, _, _| {
                                            tb_measure.set((
                                                f32::from(bounds.origin.x),
                                                f32::from(bounds.size.width),
                                            ));
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .child(
                                    gpui::div()
                                        .relative()
                                        .w_full()
                                        .h(px(4.))
                                        .rounded_full()
                                        .bg(rgb(0x2c3342))
                                        .child(
                                            gpui::div()
                                                .h_full()
                                                .w(gpui::relative(frac))
                                                .rounded_full()
                                                .bg(rgb(TEAL)),
                                        ),
                                )
                                .child(
                                    gpui::div()
                                        .absolute()
                                        .left(gpui::relative(frac))
                                        .ml(px(-6.))
                                        .size(px(12.))
                                        .rounded_full()
                                        .bg(rgb(0xe8eef8))
                                        .border_2()
                                        .border_color(rgb(TEAL)),
                                ),
                        ),
                );
            }
            list = list.child(sec);
        }

        gpui::div()
            .id("ui-tuner-popup")
            .occlude()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .flex()
            .flex_col()
            .bg(rgb(0x1b2029))
            .border_1()
            .border_color(rgb(0x414b5e))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, window, cx| {
                app.handle_tuner_mouse_move(event, window, cx);
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.handle_tuner_mouse_up(cx);
                }),
            )
            .on_scroll_wheel(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                row()
                    .id("ui-tuner-header")
                    .h(px(34.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .bg(rgb(0x232936))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .cursor(gpui::CursorStyle::OpenHand)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            app.dragging_tuner_move = Some((
                                f32::from(ev.position.x),
                                f32::from(ev.position.y),
                                x,
                                y,
                            ));
                            cx.notify();
                        }),
                    )
                    .child(label("UI Size Tuner", TEXT).text_size(px(12.5)))
                    .child(spacer())
                    .child(outlined(
                        simple("ui-tuner-reset-all", "Reset All", cx, |app| {
                            app.session.preferences.ui_metrics = crate::UiMetrics::default();
                            app.save();
                        })
                        .min_h(px(20.))
                        .h(px(20.))
                        .px_2()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED)),
                        false,
                    ))
                    .child(
                        simple("ui-tuner-close", "×", cx, |app| {
                            app.ui_tuner_open = false;
                        })
                        .min_h(px(20.))
                        .h(px(20.))
                        .px_1p5()
                        .text_size(px(14.))
                        .text_color(rgb(MUTED)),
                    ),
            )
            .child(list)
            .child(
                row()
                    .h(px(18.))
                    .flex_shrink_0()
                    .px_2()
                    .bg(rgb(0x181c24))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label("Drag title to move · Drag corner to resize", MUTED)
                            .text_size(px(10.)),
                    )
                    .child(spacer())
                    .child(
                        gpui::div()
                            .id("ui-tuner-resize-grip")
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child("◢")
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    app.dragging_tuner_resize = Some((
                                        f32::from(ev.position.x),
                                        f32::from(ev.position.y),
                                        w,
                                        h,
                                    ));
                                    cx.notify();
                                }),
                            ),
                    ),
            )
    }

    pub(crate) fn file_context_menu(
        &self,
        menu: &FileContextMenu,
        cx: &Context<Self>,
    ) -> Div {
        let path = menu.path.clone();
        let staged = menu.staged;
        let untracked = menu.untracked;
        let commit_sha = menu.commit_sha.clone();
        let is_wip = commit_sha.is_none();
        let is_dir = path.ends_with('/')
            || (self.real()
                && std::path::Path::new(&self.repo.root)
                    .join(path.trim_end_matches('/'))
                    .is_dir());
        let ext = (!is_dir)
            .then(|| {
                path.rsplit_once('.')
                    .map(|(_, e)| e.to_string())
                    .filter(|e| !e.is_empty() && !e.contains('/'))
            })
            .flatten();
        // Folder actions that create or delete files are only safe for genuinely empty folders
        // (e.g. an ignored "target/" folder must never be offered "Delete" or ".gitkeep").
        let is_empty_dir = is_dir && self.real() && git::is_empty_dir_path(&self.repo.root, &path);
        let is_conflicted = self.repo.files.iter().any(|f| f.path == path && f.is_conflicted());
        let allow_wip_file_actions = (!is_dir || is_empty_dir) && !is_conflicted;
        let sep = || gpui::div().h(px(1.)).my_1().mx_2().bg(rgb(0x343a46));
        fn f_item(
            btn_id: &'static str,
            text: String,
            cx: &Context<App>,
            run: impl Fn(&mut App, &mut gpui::Window, &mut Context<App>) + 'static,
        ) -> gpui::Stateful<Div> {
            button(btn_id, text, cx, move |app, window, cx| {
                app.file_menu = None;
                run(app, window, cx);
            })
            .h(px(26.))
            .px_3()
            .text_size(px(12.5))
            .text_color(rgb(TEXT))
        }
        let p_diff = path.clone();
        let p_view = path.clone();
        let p_hist = path.clone();
        let p_blame = path.clone();
        let p_stage = path.clone();
        let p_keep = path.clone();
        let p_discard = path.clone();
        let p_restore = path.clone();
        let p_copy = path.clone();
        let p_reveal = path.clone();
        let p_ign = git::literal_ignore_pattern(&path);

        column()
            .w(px(250.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_2()
            .child(f_item(
                "fctx-diff",
                if is_dir {
                    "Inspect Directory".into()
                } else {
                    "Open Diff".into()
                },
                cx,
                move |app, _, _| {
                    app.select_file(p_diff.clone(), staged);
                },
            ))
            .when(!is_dir, |col| {
                col.child(f_item("fctx-view", "Open File View".into(), cx, move |app, _, _| {
                    app.select_file(p_view.clone(), staged);
                    app.show_selected_file();
                }))
                .child(f_item("fctx-hist", "File History".into(), cx, move |app, _, _| {
                    app.select_file(p_hist.clone(), staged);
                    app.open_file_history();
                }))
                .child(f_item("fctx-blame", "Blame".into(), cx, move |app, _, _| {
                    app.select_file(p_blame.clone(), staged);
                    app.toggle_blame();
                }))
            })
            .when(is_wip && staged && self.real(), |col| {
                let path = path.clone();
                col.child(f_item(
                    "fctx-review-staged",
                    if self.ai_busy {
                        "✦ AI request in progress…".into()
                    } else {
                        "✦ Review staged changes".into()
                    },
                    cx,
                    move |app, _, cx| app.review_staged_ai(Some(path.clone()), cx),
                ))
            })
            .when_some(commit_sha, |col, sha| {
                col.child(sep()).child(f_item(
                    "fctx-restore",
                    "Restore file from commit".into(),
                    cx,
                    move |app, _, _| {
                        app.dialog("Restore file version", &p_restore);
                        if let Some(d) = &mut app.dialog {
                            d.extra = sha.clone();
                        }
                    },
                ))
            })
            .when(is_wip && allow_wip_file_actions, |col| {
                col.child(sep())
                    .child(f_item(
                        "fctx-stage",
                        if staged {
                            "Unstage File".into()
                        } else if is_dir {
                            "Add .gitkeep & Stage Folder".into()
                        } else {
                            "Stage File".into()
                        },
                        cx,
                        move |app, _, _| {
                            if staged {
                                app.action("Unstage file", &["reset", "HEAD", "--", &p_stage]);
                            } else {
                                app.stage_file_or_empty_dir(&p_stage);
                            }
                        },
                    ))
                    .when(is_dir && !staged, |col| {
                        col.child(f_item(
                            "fctx-create-gitkeep",
                            "Create .gitkeep in Folder".into(),
                            cx,
                            move |app, _, _| {
                                app.create_gitkeep_in_dir(&p_keep, false);
                            },
                        ))
                    })
                    .when(!staged, |col| {
                        col.child(
                            f_item(
                                "fctx-discard",
                                if is_dir {
                                    "Delete Empty Directory".into()
                                } else {
                                    "Discard Changes".into()
                                },
                                cx,
                                move |app, _, _| {
                                    app.dialog("Discard file changes", &p_discard);
                                    if let Some(d) = &mut app.dialog {
                                        d.extra =
                                            if untracked || is_dir { "untracked" } else { "tracked" }.into();
                                    }
                                },
                            )
                            .text_color(rgb(0xe87b7b)),
                        )
                    })
            })
            .child(sep())
            .child(f_item(
                "fctx-copy",
                if is_dir {
                    "Copy Folder Path".into()
                } else {
                    "Copy File Path".into()
                },
                cx,
                move |app, _, cx| {
                    let full =
                        std::path::Path::new(&app.repo.root).join(p_copy.trim_end_matches('/'));
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        full.to_string_lossy().into_owned(),
                    ));
                    app.notice = "Path copied".into();
                    app.error = false;
                },
            ))
            .child(f_item("fctx-reveal", "Show in Finder".into(), cx, move |app, _, cx| {
                let full =
                    std::path::Path::new(&app.repo.root).join(p_reveal.trim_end_matches('/'));
                cx.reveal_path(&full);
            }))
            .when(!is_dir, |col| {
                let p_ed = path.clone();
                col.child(f_item("fctx-editor", "Open in External Editor".into(), cx, move |app, _, _| {
                    let full = std::path::Path::new(&app.repo.root).join(&p_ed);
                    let ed = app.session.preferences.external_editor.trim();
                    let mut cmd = std::process::Command::new("open");
                    if !ed.is_empty() && ed != "Default" {
                        cmd.args(["-a", ed]);
                    }
                    if let Err(err) = cmd.arg(&full).spawn() {
                        app.notice = format!("Could not open editor: {err}");
                        app.error = true;
                    }
                }))
            })
            .when(is_wip && !staged, |col| {
                col.child(sep())
                    .child(f_item(
                        "fctx-ign-file",
                        if is_dir {
                            "Ignore Folder (.gitignore)".into()
                        } else {
                            "Ignore File (.gitignore)".into()
                        },
                        cx,
                        move |app, _, _| {
                            match git::append_gitignore(&app.repo.root, &p_ign) {
                                Ok(_) => app.action("Ignore file", &[]),
                                Err(err) => {
                                    app.notice = err;
                                    app.error = true;
                                }
                            }
                        },
                    ))
                    .when_some(ext, |col, e| {
                        let pattern = format!("*.{e}");
                        col.child(f_item(
                            "fctx-ign-ext",
                            format!("Ignore Extension ({pattern})"),
                            cx,
                            move |app, _, _| {
                                match git::append_gitignore(&app.repo.root, &pattern) {
                                    Ok(_) => app.action("Ignore extension", &[]),
                                    Err(err) => {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                }
                            },
                        ))
                    })
            })
    }

    pub(crate) fn commit_context_menu(
        &self,
        menu: &CommitContextMenu,
        cx: &Context<Self>,
    ) -> Div {
        let Some(commit) = self.repo.commits.get(menu.commit_index) else {
            return column();
        };
        let id = commit.id.clone();
        let branch = self.repo.branch.clone();
        let sep = || {
            gpui::div()
                .h(px(1.))
                .my_1()
                .mx_2()
                .bg(rgb(0x343a46))
        };
        fn ctx_item(
            btn_id: &'static str,
            text: String,
            cx: &Context<App>,
            run: impl Fn(&mut App, &mut gpui::Window, &mut Context<App>) + 'static,
        ) -> gpui::Stateful<Div> {
            button(btn_id, "", cx, move |app, window, cx| {
                app.commit_menu = None;
                run(app, window, cx);
            })
            .h(px(26.))
            .px_3()
            .overflow_hidden()
            .text_size(px(12.5))
            .text_color(rgb(TEXT))
            .child(label(text, TEXT).flex_1().min_w_0().truncate())
        }

        let id_co = id.clone();
        let id_wt = id.clone();
        let id_br = id.clone();
        let id_cp = id.clone();
        let id_rb = id.clone();
        let id_ir = id.clone();
        let id_rs = id.clone();
        let id_rm = id.clone();
        let id_rh = id.clone();
        let id_rv = id.clone();
        let id_drop = id.clone();
        let id_sha = id.clone();
        let id_wd = id.clone();
        let first_parent = commit.parents.first().cloned();

        column()
            .w(px(296.))
            .overflow_hidden()
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_2()
            .when(self.real(), |col| {
                let index = menu.commit_index;
                col.child(ctx_item(
                    "ctx-review-commit",
                    if self.ai_busy {
                        "✦ AI request in progress…".into()
                    } else {
                        "✦ Review this commit".into()
                    },
                    cx,
                    move |app, _, cx| app.review_commit_ai(index, cx),
                ))
                .child(sep())
            })
            .when(menu.commit_index == 0 && self.real(), |col| {
                col.child(ctx_item(
                    "ctx-edit-msg",
                    "Edit commit message".into(),
                    cx,
                    |app, _, _| {
                        app.working_tree();
                        if app.draft_before_amend.is_none() {
                            app.toggle_amend();
                        }
                        app.editing = Some(Field::Summary);
                        app.cursor = app.summary.len();
                        app.selection_anchor = app.cursor;
                    },
                ))
                .child(sep())
            })
            .child(ctx_item("ctx-checkout", "Checkout this commit".into(), cx, move |app, _, _| {
                app.dialog("Checkout commit", &id_co);
            }))
            .child(sep())
            .child(ctx_item(
                "ctx-worktree",
                "Create worktree from this commit".into(),
                cx,
                move |app, _, _| {
                    app.dialog("Add worktree", "");
                    if let Some(d) = &mut app.dialog {
                        d.extra = id_wt.clone();
                    }
                },
            ))
            .child(sep())
            .child(ctx_item("ctx-branch", "Create branch here".into(), cx, move |app, _, _| {
                app.dialog("Create branch at commit", "");
                if let Some(d) = &mut app.dialog {
                    d.extra = id_br.clone();
                }
            }))
            .child(ctx_item("ctx-cherry", "Cherry pick commit".into(), cx, move |app, _, _| {
                app.dialog("Cherry-pick commit", &id_cp);
            }))
            .child(ctx_item(
                "ctx-rebase",
                format!("Rebase {branch} onto this commit"),
                cx,
                move |app, _, _| {
                    app.dialog("Rebase onto branch", &id_rb);
                },
            ))
            .child(ctx_item(
                "ctx-irebase",
                "Interactive rebase from here".into(),
                cx,
                move |app, _, _| {
                    app.open_interactive_rebase(&id_ir);
                },
            ))
            .child(
                simple("ctx-reset-toggle", "", cx, |app| {
                    if let Some(m) = &mut app.commit_menu {
                        m.reset_submenu = !m.reset_submenu;
                    }
                })
                .h(px(26.))
                .px_3()
                .overflow_hidden()
                .text_size(px(12.5))
                .child(
                    label(format!("Reset {branch} to this commit"), TEXT)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(icons::icon(
                    if menu.reset_submenu {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/chevron-right.svg"
                    },
                    12.,
                    MUTED,
                )),
            )
            .when(menu.reset_submenu, |col| {
                col.child(
                    column()
                        .pl_4()
                        .bg(rgb(0x1b1f26))
                        .child(ctx_item("ctx-reset-soft", "Soft — keep changes staged".into(), cx, move |app, _, _| {
                            app.dialog("Reset Soft", &id_rs);
                        }))
                        .child(ctx_item("ctx-reset-mixed", "Mixed — keep working copy".into(), cx, move |app, _, _| {
                            app.dialog("Reset Mixed", &id_rm);
                        }))
                        .child(ctx_item("ctx-reset-hard", "Hard — discard all changes".into(), cx, move |app, _, _| {
                            app.dialog("Reset Hard", &id_rh);
                        })),
                )
            })
            .child(ctx_item("ctx-revert", "Revert commit".into(), cx, move |app, _, _| {
                app.dialog("Revert commit", &id_rv);
            }))
            .when(first_parent.is_some(), |col| {
                col.child(
                    button("ctx-drop", "", cx, move |app, _, _| {
                        app.commit_menu = None;
                        app.dialog("Drop commit", &id_drop);
                    })
                    .h(px(26.))
                    .px_3()
                    .overflow_hidden()
                    .text_size(px(12.5))
                    .child(label("Drop commit", 0xe87b7b).flex_1().min_w_0().truncate()),
                )
            })
            .when_some(first_parent, |col, parent_sha| {
                col.child(ctx_item(
                    "ctx-go-parent",
                    format!("Go to parent commit ({})", &parent_sha[..parent_sha.len().min(7)]),
                    cx,
                    move |app, _, _| {
                        app.go_to_commit_sha(&parent_sha);
                    },
                ))
            })
            .child(sep())
            .child(ctx_item("ctx-copy-sha", "Copy commit sha".into(), cx, move |app, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(id_sha.clone()));
                app.notice = "Commit SHA copied".into();
                app.error = false;
            }))
            .child({
                let msg = if commit.body.trim().is_empty() {
                    commit.subject.clone()
                } else {
                    format!("{}\n\n{}", commit.subject, commit.body.trim())
                };
                ctx_item("ctx-copy-msg", "Copy commit message".into(), cx, move |app, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(msg.clone()));
                    app.notice = "Commit message copied".into();
                    app.error = false;
                })
            })
            .when(self.real() && !self.repo.remotes.is_empty(), |col| {
                let remote_name = self
                    .repo
                    .remotes
                    .iter()
                    .filter_map(|r| r.split_whitespace().next())
                    .find(|&r| r == "origin")
                    .or_else(|| {
                        self.repo
                            .remotes
                            .first()
                            .and_then(|r| r.split_whitespace().next())
                    })
                    .unwrap_or("origin")
                    .to_string();
                let sha_link = id.clone();
                let r_name = remote_name.clone();
                col.child(ctx_item(
                    "ctx-copy-link",
                    format!("Copy link to commit on {remote_name}"),
                    cx,
                    move |app, _, cx| {
                        match git::run(&app.repo.root, &["remote", "get-url", "--", &r_name])
                            .ok()
                            .and_then(|url| git::commit_remote_url(&url, &sha_link))
                        {
                            Some(link) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(link));
                                app.notice = format!("Copied commit link for {r_name}");
                                app.error = false;
                            }
                            None => {
                                app.notice = format!("Could not build web link for remote {r_name}");
                                app.error = true;
                            }
                        }
                    },
                ))
            })
            .child(ctx_item("ctx-patch", "Create patch from commit".into(), cx, move |app, _, cx| {
                app.save_commit_patch(cx);
            }))
            .child(ctx_item("ctx-zip", "Export snapshot as zip".into(), cx, move |app, _, cx| {
                app.save_commit_archive(cx);
            }))
            .child(sep())
            .child(ctx_item(
                "ctx-cmp-wd",
                "Compare commit against working directory".into(),
                cx,
                move |app, _, _| {
                    app.compare_commit_with_working_dir(&id_wd);
                },
            ))
            .child(sep())
            .child({
                let tag_idx = menu.commit_index;
                ctx_item("ctx-tag", "Create tag here".into(), cx, move |app, _, _| {
                    app.select_commit(tag_idx);
                    app.dialog("Create tag at commit", "");
                })
            })
            .child({
                let tag_idx = menu.commit_index;
                ctx_item(
                    "ctx-ann-tag",
                    "Create annotated tag here".into(),
                    cx,
                    move |app, _, _| {
                        app.select_commit(tag_idx);
                        app.dialog("Create tag at commit", "");
                        if let Some(d) = &mut app.dialog {
                            d.extra = "Release tag".into();
                        }
                    },
                )
            })
    }

    pub(crate) fn tab_hover_tooltip(&self, target: &crate::HoveredTab) -> Div {
        let card = column()
            .w(px(292.))
            .bg(rgb(0x1f242d))
            .border_1()
            .border_color(rgb(0x414a5c))
            .rounded_md()
            .shadow_lg()
            .px_3()
            .py_2p5()
            .gap_1p5();
        match target {
            crate::HoveredTab::Launchpad => card
                .child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/launchpad.svg", 13., TEAL))
                        .child(label("Launchpad", TEXT).text_size(px(13.))),
                )
                .child(
                    label(
                        "Browse open, favorite, and recent repositories",
                        MUTED,
                    )
                    .text_size(px(11.5)),
                ),
            crate::HoveredTab::NewTab => card
                .child(label("New Tab", TEXT).text_size(px(13.)))
                .child(
                    label("Open a repository or Launchpad (⌘T)", MUTED).text_size(px(11.5)),
                ),
            crate::HoveredTab::Toolbar(id) => {
                let (title, detail): (String, String) = match *id {
                    "Undo" => match self.undo_stack.last() {
                        Some(entry) => (
                            format!("Undo: {}", entry.label),
                            "Revert the last repository action (⌘Z)".into(),
                        ),
                        None => ("Undo".into(), "Nothing to undo".into()),
                    },
                    "Redo" => match self.redo_stack.last() {
                        Some(entry) => (
                            format!("Redo: {}", entry.label),
                            "Reapply the undone repository action (⌘⇧Z)".into(),
                        ),
                        None => ("Redo".into(), "Nothing to redo".into()),
                    },
                    "Pull" => {
                        let mode = self.session.pull_mode;
                        let title = mode.label().to_string();
                        let detail = if self.is_detached_head() && mode != PullMode::FetchAll {
                            "Unavailable while HEAD is detached — use Fetch All".into()
                        } else if mode == PullMode::FetchAll {
                            "Fetch updates from all remotes (⌘L)".into()
                        } else {
                            format!("Run {} on {}", mode.label(), self.repo.branch)
                        };
                        (title, detail)
                    }
                    "Push" => {
                        if self.is_detached_head() {
                            (
                                "Push".into(),
                                "Unavailable while HEAD is detached".into(),
                            )
                        } else {
                            (
                                format!("Push {}", self.repo.branch),
                                "Push local commits to remote".into(),
                            )
                        }
                    }
                    "Branch" => (
                        "Create Branch".into(),
                        format!("Create a new branch at {} (⌘B)", self.repo.branch),
                    ),
                    "Stash" => {
                        let count = self.repo.change_count();
                        if count == 0 {
                            ("Stash".into(), "No working directory changes to stash".into())
                        } else {
                            (
                                "Stash Changes".into(),
                                format!(
                                    "Save {count} uncommitted file{} to a new stash",
                                    if count == 1 { "" } else { "s" }
                                ),
                            )
                        }
                    }
                    "Pop" => match self.repo.stashes.first() {
                        Some(top) => ("Pop Latest Stash".into(), top.clone()),
                        None => ("Pop Stash".into(), "No stashes available to pop".into()),
                    },
                    "Terminal" => (
                        "Terminal & Git Console".into(),
                        "Toggle the integrated shell and live Git command log".into(),
                    ),
                    "actions" => (
                        "Actions".into(),
                        "Open repository actions menu (⌘P for Fuzzy Finder)".into(),
                    ),
                    "commit-search-btn" => {
                        if self.file.is_empty() {
                            (
                                "Search Commits".into(),
                                "Filter commits by message, author, branch, or SHA (⌘F)".into(),
                            )
                        } else {
                            (
                                "Search in File".into(),
                                "Find text inside the open Diff, File, or Blame view (⌘F)".into(),
                            )
                        }
                    }
                    "previous-hunk" => (
                        "Previous Hunk".into(),
                        "Jump to the previous change block (⌥↑)".into(),
                    ),
                    "next-hunk" => (
                        "Next Hunk".into(),
                        "Jump to the next change block (⌥↓)".into(),
                    ),
                    "whitespace" => (
                        if self.session.ignore_whitespace {
                            "Showing Diff Without Whitespace".into()
                        } else {
                            "Ignore Whitespace Changes".into()
                        },
                        "Toggle ignoring leading/trailing whitespace differences".into(),
                    ),
                    "word-wrap" => (
                        if self.session.preferences.word_wrap {
                            "Word Wrap: On".into()
                        } else {
                            "Word Wrap: Off".into()
                        },
                        "Wrap long lines in Diff, File, and Blame views".into(),
                    ),
                    _ => ((*id).to_string(), String::new()),
                };
                column()
                    .max_w(px(300.))
                    .bg(rgb(0x1f242d))
                    .border_1()
                    .border_color(rgb(0x414a5c))
                    .rounded_md()
                    .shadow_lg()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .child(label(title, TEXT).text_size(px(12.5)).truncate())
                    .when(!detail.is_empty(), |c| {
                        c.child(label(detail, MUTED).text_size(px(11.)).truncate())
                    })
            }
            crate::HoveredTab::Repo(path) => {
                let repo_name = git::name(path);
                let is_fav = self.session.favorites.iter().any(|p| p == path);
                let display_path = std::env::var("HOME")
                    .ok()
                    .and_then(|home| {
                        path.strip_prefix(&home)
                            .map(|rest| format!("~{rest}"))
                    })
                    .unwrap_or_else(|| path.clone());
                let (branch, wip_count) = if self.repo.root == *path && self.real() {
                    (self.repo.branch.clone(), self.repo.change_count())
                } else if let Some(sum) = self.repo_summaries.get(path) {
                    (sum.branch.clone(), sum.wip_count)
                } else {
                    ("HEAD".into(), 0)
                };
                let status_text = match wip_count {
                    0 => "Working tree clean".to_string(),
                    1 => "1 uncommitted change".to_string(),
                    n => format!("{n} uncommitted changes"),
                };
                card.child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/branch.svg", 13., TEAL))
                        .child(
                            label(repo_name, TEXT)
                                .text_size(px(13.))
                                .flex_1()
                                .truncate(),
                        )
                        .when(is_fav, |r| {
                            r.child(label("★", 0xe0b25c).text_size(px(12.)))
                        }),
                )
                .child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/folder.svg", 12., MUTED))
                        .child(
                            label(display_path, MUTED)
                                .text_size(px(11.5))
                                .flex_1()
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .pt(px(2.))
                        .gap_2()
                        .child(
                            row()
                                .gap_1()
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(0x233845))
                                .border_1()
                                .border_color(rgb(0x325666))
                                .child(icons::icon("icons/branch.svg", 11., TEAL))
                                .child(
                                    label(branch, TEAL)
                                        .text_size(px(11.))
                                        .whitespace_nowrap(),
                                ),
                        )
                        .child(
                            label(
                                status_text,
                                if wip_count > 0 { GREEN } else { MUTED },
                            )
                            .text_size(px(11.))
                            .whitespace_nowrap(),
                        ),
                )
            }
        }
    }

    pub(crate) fn tab_context_menu(
        &self,
        menu: &crate::TabContextMenu,
        cx: &Context<Self>,
    ) -> Div {
        let path = menu.path.clone();
        let tab_pos = self.session.open_tabs.iter().position(|p| p == &path);
        let has_others = self.session.open_tabs.len() > 1;
        let has_right = tab_pos.is_some_and(|idx| idx + 1 < self.session.open_tabs.len());
        let has_closed = !self.closed_tabs.is_empty();
        let is_fav = self.session.favorites.iter().any(|p| p == &path);
        let sep = || gpui::div().h(px(1.)).my_1().mx_2().bg(rgb(0x343a46));
        fn t_item(
            btn_id: &'static str,
            text: String,
            cx: &Context<App>,
            run: impl Fn(&mut App, &mut gpui::Window, &mut Context<App>) + 'static,
        ) -> gpui::Stateful<Div> {
            button(btn_id, text, cx, move |app, window, cx| {
                app.tab_menu = None;
                run(app, window, cx);
            })
            .h(px(26.))
            .px_3()
            .text_size(px(12.5))
            .text_color(rgb(TEXT))
        }
        let p_close = path.clone();
        let p_others = path.clone();
        let p_right = path.clone();
        let p_fav = path.clone();
        let p_reveal = path.clone();
        let p_copy = path.clone();
        column()
            .w(px(236.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_1p5()
            .child(
                label(git::name(&path), MUTED)
                    .px_3()
                    .py_1()
                    .text_size(px(11.))
                    .truncate(),
            )
            .child(sep())
            .child(t_item("tctx-close", "Close Tab".into(), cx, move |app, _, _| {
                app.close_repo_tab(&p_close);
            }))
            .when(has_others, |col| {
                col.child(t_item(
                    "tctx-close-others",
                    "Close Other Tabs".into(),
                    cx,
                    move |app, _, _| {
                        app.close_other_repo_tabs(&p_others);
                    },
                ))
            })
            .when(has_right, |col| {
                col.child(t_item(
                    "tctx-close-right",
                    "Close Tabs to the Right".into(),
                    cx,
                    move |app, _, _| {
                        app.close_repo_tabs_to_right(&p_right);
                    },
                ))
            })
            .when(has_closed, |col| {
                col.child(t_item(
                    "tctx-reopen",
                    "Reopen Closed Tab   ⌘⇧T".into(),
                    cx,
                    |app, _, _| {
                        app.reopen_closed_tab();
                    },
                ))
            })
            .child(sep())
            .child(t_item(
                "tctx-fav",
                if is_fav {
                    "Unfavorite Repository"
                } else {
                    "Favorite Repository"
                }
                .into(),
                cx,
                move |app, _, _| {
                    app.toggle_favorite(&p_fav);
                },
            ))
            .child(t_item(
                "tctx-reveal",
                "Show in Finder".into(),
                cx,
                move |_, _, cx| {
                    cx.reveal_path(std::path::Path::new(&p_reveal));
                },
            ))
            .child(t_item(
                "tctx-copy",
                "Copy Repository Path".into(),
                cx,
                move |app, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(p_copy.clone()));
                    app.notice = "Repository path copied".into();
                    app.error = false;
                },
            ))
    }

    pub(crate) fn repo_popover(&self, cx: &Context<Self>) -> Div {
        let mut repos: Vec<String> = Vec::new();
        for path in self
            .session
            .open_tabs
            .iter()
            .chain(self.session.paths.iter())
        {
            if !repos.contains(path) {
                repos.push(path.clone());
            }
        }
        let active_root = self.repo.root.clone();
        column()
            .w(px(270.))
            .max_h(px(360.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_1p5()
            .child(
                column()
                    .id("repo-popover-list")
                    .max_h(px(230.))
                    .overflow_y_scroll()
                    .children(repos.into_iter().enumerate().map(|(idx, path)| {
                        let is_active = path == active_root;
                        let name = git::name(&path);
                        let target = path.clone();
                        button(
                            ("repo-pop-item", idx),
                            if is_active {
                                format!("✓  {name}")
                            } else {
                                format!("    {name}")
                            },
                            cx,
                            move |app, _, _| {
                                app.repo_menu_open = false;
                                app.open(target.clone());
                            },
                        )
                        .h(px(28.))
                        .px_3()
                        .text_size(px(12.5))
                        .when(is_active, |b| b.bg(rgb(0x2d4a3a)))
                    })),
            )
            .child(gpui::div().h(px(1.)).my_1().mx_2().bg(rgb(0x343a46)))
            .child(
                button("repo-pop-open", "Open Repository…", cx, |app, _, _| {
                    app.repo_menu_open = false;
                    app.pick_open();
                })
                .h(px(26.))
                .px_3()
                .text_size(px(12.5)),
            )
            .child(
                button("repo-pop-clone", "Clone Repository…", cx, |app, _, _| {
                    app.repo_menu_open = false;
                    app.dialog("Clone repository", "");
                })
                .h(px(26.))
                .px_3()
                .text_size(px(12.5)),
            )
            .child(
                button("repo-pop-init", "Initialize Repository…", cx, |app, _, _| {
                    app.repo_menu_open = false;
                    app.pick_init();
                })
                .h(px(26.))
                .px_3()
                .text_size(px(12.5)),
            )
    }

    pub(crate) fn grep_modal(&self, cx: &Context<Self>) -> Div {
        column()
            .w(px(680.))
            .max_h(px(540.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Search in Repository Files (git grep)", TEXT).text_size(px(18.)))
                    .child(spacer())
                    .child(simple("close-grep", "×", cx, |app| {
                        app.grep_open = false;
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        self.input(
                            Field::GrepQuery,
                            "Search text in tracked files and press Enter…",
                            &self.grep_query,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(outlined(
                        simple("run-grep-btn", "Search", cx, Self::run_grep),
                        true,
                    )),
            )
            .child(
                label(
                    format!("{} matches", self.grep_results.len()),
                    MUTED,
                )
                .text_size(px(11.)),
            )
            .child(
                column()
                    .id("grep-results")
                    .max_h(px(370.))
                    .overflow_y_scroll()
                    .gap_1()
                    .font_family("Menlo")
                    .text_size(px(12.))
                    .children(self.grep_results.iter().enumerate().map(|(idx, (path, line_no, snippet))| {
                        let target = path.clone();
                        simple(("grep-hit", idx), "", cx, move |app| {
                            app.grep_open = false;
                            app.working_tree();
                            app.select_file(target.clone(), false);
                            app.show_selected_file();
                        })
                        .h(px(26.))
                        .px_2()
                        .gap_2()
                        .child(label(format!("{path}:{line_no}"), TEAL).w(px(230.)).truncate())
                        .child(label(snippet.clone(), TEXT).flex_1().truncate())
                    })),
            )
    }
}

#[cfg(test)]
mod panels_tests {
    use super::fuzzy_match_score;

    #[test]
    fn fuzzy_finder_matches_and_ranks_candidates() {
        assert_eq!(fuzzy_match_score("", "Anything"), Some(0));
        assert_eq!(fuzzy_match_score("git", "Git Console"), Some(0));
        assert_eq!(fuzzy_match_score("con", "Git Console"), Some(1));
        assert_eq!(fuzzy_match_score("gc", "Git Console"), Some(2));
        assert_eq!(fuzzy_match_score("xyz", "Git Console"), None);
    }
}
