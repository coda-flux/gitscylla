mod ai_ask;
mod ai_log;
mod ai_merge;
mod branch_cleanup;
mod context_menus;
mod gitlab_views;
mod launchpad;
mod modals;
mod preferences;
mod worktree;

use super::*;
use crate::workspace::{
    ai_button, button, checkbox, column, label, outlined, row, simple, spacer, AI, BACKGROUND, BORDER, DANGER, GREEN,
    HEADER, MUTED, PANEL, SELECTED, TEAL, TEXT,
};
use gpui::{prelude::*, px, rgb, ClipboardItem, Context, Div, Stateful};

/// How wide the AI result column is drawn: comfortable to read, and always inside the window.
pub(crate) fn ai_result_width(wanted: f32, win_w: f32) -> f32 {
    const MIN: f32 = 360.;
    // The page padding and both drag edges.
    wanted.clamp(MIN, (win_w - 40.).max(MIN))
}

#[derive(Clone)]
pub(crate) enum PaletteEntry {
    Action(&'static str, fn(&mut App)),
    Ai(&'static str, fn(&mut App, &mut Context<App>)),
    Branch(String),
    RemoteBranch(String),
    /// A branch and whether it is on a remote.
    Merge(String, bool),
    Rebase(String, bool),
    /// A name and a folder.
    Worktree(String, String),
    Tag(String),
    Stash(String, String),
    File(String, bool),
    Commit(usize, String, String),
    Repo(String, String),
}

pub(super) fn render_discussion_thread_card(
    disc: &gitlab::GitLabDiscussion,
    show_location: bool,
    inline_margins: bool,
) -> Div {
    let location = show_location.then(|| disc.location_label()).flatten();
    let resolvable = disc.is_resolvable();
    let resolved = disc.is_resolved();
    let notes = disc.user_notes();
    let border_col = if inline_margins {
        if resolvable && !resolved { 0x806636 } else { TEAL }
    } else if resolvable && !resolved {
        0x6e5a32
    } else {
        BORDER
    };
    let bg_col = if inline_margins { 0x212632 } else { 0x1c1e24 };
    column()
        .when(!inline_margins, |c| c.w_full().min_w_0())
        .when(inline_margins, |c| c.mx_3().my_1p5())
        .p_2p5()
        .gap_2()
        .rounded_md()
        .bg(rgb(bg_col))
        .border_1()
        .border_color(rgb(border_col))
        .when(location.is_some() || resolvable, |card| {
            card.child(
                row()
                    .gap_2()
                    .when_some(location.clone(), |r, loc| {
                        r.child(
                            label(loc, TEAL)
                                .font_family(crate::code_font())
                                .text_size(crate::tpx(10.5))
                                .flex_1()
                                .truncate(),
                        )
                    })
                    .when(location.is_none(), |r| r.child(spacer()))
                    .when(resolvable, |r| {
                        let badge_color = if resolved { GREEN } else { 0xf0b866 };
                        r.child(
                            gpui::div()
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(PANEL))
                                .border_1()
                                .border_color(rgb(badge_color))
                                .text_size(crate::tpx(10.))
                                .text_color(rgb(badge_color))
                                .child(if resolved { "Resolved" } else { "Unresolved" }),
                        )
                    }),
            )
        })
        .children(notes.into_iter().enumerate().map(|(idx, note)| {
            let date = note.created_at.split('T').next().unwrap_or("");
            column()
                .gap_1()
                .when(idx > 0, |reply| {
                    reply
                        .pl_2p5()
                        .pt_1p5()
                        .border_l_2()
                        .border_color(rgb(BORDER))
                })
                .child(
                    row()
                        .gap_2()
                        .child(
                            label(note.author.display_name(), TEXT)
                                .text_size(crate::tpx(11.5))
                                .flex_1()
                                .truncate(),
                        )
                        .when(!date.is_empty(), |r| {
                            r.child(label(date.to_string(), MUTED).text_size(crate::tpx(10.)))
                        }),
                )
                .child(review::render_markdown(&note.body))
        }))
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

/// A scrolling list that is only as tall as its rows need. Only the rows on screen are drawn.
fn short_list<R: IntoElement + 'static>(
    id: &'static str,
    count: usize,
    row_h: f32,
    max_h: f32,
    cx: &Context<App>,
    draw: impl Fn(&App, usize, &Context<App>) -> R + 'static,
) -> gpui::UniformList {
    gpui::uniform_list(
        id,
        count,
        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
            range
                .map(|index| gpui::div().h(px(row_h)).w_full().child(draw(app, index, cx)))
                .collect::<Vec<_>>()
        }),
    )
    .w_full()
    .flex_shrink_0()
    .h(px((count as f32 * row_h).min(max_h)))
}

fn panel_tab(
    id: &'static str,
    text: String,
    active: bool,
    color: u32,
    cx: &Context<App>,
    open: fn(&mut App),
) -> Div {
    row()
        .h(px(24.))
        .px_2()
        .rounded_sm()
        .bg(rgb(if active { HEADER } else { PANEL }))
        .border_b_2()
        .border_color(rgb(if active { color } else { PANEL }))
        .child(
            simple(id, text, cx, open)
                .px_1()
                .text_size(crate::tpx(12.))
                .text_color(rgb(if active { color } else { MUTED })),
        )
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
                short_list("branch-popover-list", branches.len(), 29., 250., cx, move |app, idx, cx| {
                        let branch = &branches[idx];
                        let active = *branch == app.repo.branch;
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
                        .child(label(branch.clone(), if active { 0xd8f5dc } else { TEXT }).truncate())
                    }),
            )
            .when(self.repo.branches.is_empty(), |list| {
                list.child(label("No local branches", MUTED).px_2().py_1())
            })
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
                .text_size(crate::tpx(11.))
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
                                .text_size(crate::tpx(12.5))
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
                    .text_size(crate::tpx(10.5))
                    .px_2()
                    .pt_1(),
                )
            })
    }

    fn panel_search(
        &self,
        field: Field,
        hint: &'static str,
        value: &str,
        clear_id: &'static str,
        clear: fn(&mut App),
        cx: &Context<Self>,
    ) -> Div {
        let focused = self.editing == Some(field);
        row()
            .w(px(220.))
            .h(px(22.))
            .px_2()
            .gap_1()
            .rounded_sm()
            .bg(rgb(BACKGROUND))
            .border_1()
            .border_color(rgb(if focused { 0x5b82c4 } else { BORDER }))
            .text_size(crate::tpx(11.))
            .child(self.borderless_input(field, hint, value, false, cx).flex_1().h_full())
            .child(if value.is_empty() {
                icons::icon("icons/search.svg", 11., MUTED).into_any_element()
            } else {
                simple(clear_id, "×", cx, clear).px_1().text_color(rgb(MUTED)).into_any_element()
            })
    }

    /// One setting for every live list in this panel.
    fn panel_autoscroll(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        checkbox(id, self.session.preferences.git_console_autoscroll, "Auto-scroll", cx, |app| {
            let on = !app.session.preferences.git_console_autoscroll;
            app.session.preferences.git_console_autoscroll = on;
            app.save();
            if on {
                app.git_console_scroll.scroll_to_bottom();
                app.ai_log_scroll.scroll_to_bottom();
            }
        })
        .text_size(crate::tpx(11.))
        .mr_1()
    }

    /// The panel at the bottom. Away from the commit graph it has only the AI Log, since AI work happens everywhere.
    pub(crate) fn terminal_panel(&self, on_graph: bool, cx: &Context<Self>) -> Div {
        let on_terminal = self.bottom_tab == BottomTab::Terminal;
        let on_console = self.bottom_tab == BottomTab::GitConsole;
        let on_log = self.bottom_tab == BottomTab::AiLog;
        let focused = self.editing == Some(Field::Terminal) && on_terminal;
        let log_count = crate::ai_log::count();
        let log_query = self.ai_log_search.trim().to_lowercase();
        let mut log_entries = if on_log { crate::ai_log::entries() } else { Vec::new() };
        log_entries.retain(|entry| entry.matches(&log_query));
        let all_console_entries = git::console_entries();
        let console_count = all_console_entries.len();
        let console_query = self.console_search.trim().to_lowercase();
        let console_filtering = !console_query.is_empty() || self.console_errors_only;
        let console_entries: Vec<_> = if on_console {
            all_console_entries
                .into_iter()
                .filter(|entry| git::console_entry_matches(entry, &console_query, self.console_errors_only))
                .collect()
        } else {
            Vec::new()
        };
        let console_shown = console_entries.len();
        let rows = if !on_terminal {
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
                    .children(self.terminals.iter().enumerate().filter(|_| on_graph).map(|(idx, pty)| {
                        let active = on_terminal && idx == self.active_terminal;
                        row()
                            .h(px(24.))
                            .px_2()
                            .gap_1()
                            .rounded_sm()
                            .bg(rgb(if active { HEADER } else { PANEL }))
                            .child(
                                simple(("term-tab", idx), format!(">_ {}", pty.title), cx, move |app| {
                                    app.bottom_tab = BottomTab::Terminal;
                                    app.active_terminal = idx;
                                    app.editing = Some(Field::Terminal);
                                })
                                .px_1()
                                .text_size(crate::tpx(12.)),
                            )
                            .child(
                                simple(("term-tab-close", idx), "×", cx, move |app| {
                                    app.close_terminal_tab(idx);
                                })
                                .px_1()
                                .text_color(rgb(MUTED)),
                            )
                    }))
                    .when(on_graph, |bar| {
                        bar.child(
                            simple("term-new-tab", "+", cx, Self::spawn_terminal_tab)
                                .text_color(rgb(MUTED)),
                        )
                        .child(panel_tab(
                            "term-git-console-tab",
                            format!("Git Console ({console_count})"),
                            on_console,
                            TEAL,
                            cx,
                            Self::open_git_console,
                        ))
                    })
                    .when(self.session.preferences.ai.enabled || on_log, |bar| {
                        bar.child(panel_tab(
                            "term-ai-log-tab",
                            format!("AI Log ({log_count})"),
                            on_log,
                            AI,
                            cx,
                            Self::open_ai_log,
                        ))
                    })
                    .child(spacer())
                    .when(on_console, |bar| {
                        bar.child(
                            label(
                                if console_filtering {
                                    format!("{console_shown} of {console_count} · Newest at bottom")
                                } else {
                                    "Live Git commands · Newest at bottom".to_string()
                                },
                                MUTED,
                            )
                            .text_size(crate::tpx(11.))
                            .pr_2(),
                        )
                        .child(self.panel_search(
                            Field::ConsoleSearch,
                            "Search commands and output…",
                            &self.console_search,
                            "clear-console-search",
                            |app| app.console_search.clear(),
                            cx,
                        ))
                        .child(
                            checkbox(
                                "git-console-errors-only",
                                self.console_errors_only,
                                "Errors only",
                                cx,
                                |app| {
                                    app.console_errors_only = !app.console_errors_only;
                                    if app.session.preferences.git_console_autoscroll {
                                        app.git_console_scroll.scroll_to_bottom();
                                    }
                                },
                            )
                            .text_size(crate::tpx(11.)),
                        )
                        .child(self.panel_autoscroll("git-console-autoscroll", cx))
                    })
                    .when(on_log, |bar| {
                        bar.child(
                            label(
                                if log_query.is_empty() {
                                    "Kept until you quit · Newest at bottom".to_string()
                                } else {
                                    format!("{} of {log_count} · Newest at bottom", log_entries.len())
                                },
                                MUTED,
                            )
                            .text_size(crate::tpx(11.))
                            .pr_2(),
                        )
                        .child(self.panel_search(
                            Field::AiLogSearch,
                            "Search the AI log…",
                            &self.ai_log_search,
                            "clear-ai-log-search",
                            |app| app.ai_log_search.clear(),
                            cx,
                        ))
                        .child(
                            simple("ai-log-past-answers", "Past Answers", cx, Self::open_past_ai_answers)
                                .text_size(crate::tpx(11.))
                                .text_color(rgb(MUTED)),
                        )
                        .child(self.panel_autoscroll("ai-log-autoscroll", cx))
                    })
                    .when(self.real() && on_terminal, |bar| {
                        bar.child(
                            simple("term-external", "External", cx, |app| {
                                if let Err(err) = crate::platform::open_in_terminal(
                                    std::path::Path::new(&app.repo.root),
                                    &app.session.preferences.external_terminal,
                                ) {
                                    app.notice = format!("Could not open terminal: {err}");
                                    app.error = true;
                                }
                            })
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(MUTED)),
                        )
                    })
                    .child(
                        simple("term-clear", "", cx, |app| {
                            match app.bottom_tab {
                                BottomTab::GitConsole => {
                                    git::clear_console();
                                    app.last_console_version = git::console_version();
                                }
                                BottomTab::AiLog => {
                                    crate::ai_log::clear();
                                    app.ai_log_toggled.clear();
                                }
                                BottomTab::Terminal => {
                                    if let Some(pty) = app.terminals.get(app.active_terminal) {
                                        pty.clear();
                                    }
                                    app.editing = Some(Field::Terminal);
                                }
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
            .when(on_console, |panel| {
                let z = self.zoom_scale();
                panel.child(
                    column()
                        .id("git-console-screen")
                        .track_scroll(&self.git_console_scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .font_family(crate::terminal_font())
                        .text_size(px(11.5 * z))
                        .when(console_entries.is_empty(), |c| {
                            c.child(label(
                                if console_count > 0 && console_filtering {
                                    "No Git commands match this search or filter."
                                } else {
                                    "No Git commands recorded yet."
                                },
                                MUTED,
                            ))
                        })
                        // Chronological: oldest at the top, latest at the bottom.
                        .children(console_entries.into_iter().map(|entry| {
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
            .when(on_log, |panel| panel.child(self.ai_log_screen(log_entries, log_count, cx)))
            .when(on_terminal, |panel| {
                panel.child(
                    column()
                        .id("terminal-screen")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .font_family(crate::terminal_font())
                        .text_size(crate::tpx(self.session.preferences.ui_metrics.terminal_font))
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
                            let term_row_h = ((self.session.preferences.ui_metrics.terminal_font * 1.3)
                                * self.zoom_scale())
                                .round()
                                .max(11.0);
                            let composed = self.terminal_composition();
                            let spot = self.input_spot.clone();
                            rows.into_iter().map(move |r| {
                                row()
                                    .h(px(term_row_h))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .children(r.spans.into_iter().flat_map(|span| {
                                        let at_cursor = focused && span.bg == Some(terminal::CURSOR_BG);
                                        let el = gpui::div()
                                            .text_color(rgb(span.fg))
                                            .whitespace_nowrap()
                                            .when_some(span.bg, |el, bg| el.bg(rgb(bg)))
                                            .when(at_cursor, |el| el.relative().child(crate::workspace::text_input::mark_terminal_cursor(spot.clone())))
                                            .child(span.text);
                                        let composed = composed.clone().filter(|_| at_cursor).map(|text| {
                                            gpui::div().text_color(rgb(TEXT)).whitespace_nowrap().underline().child(text)
                                        });
                                        composed.into_iter().chain([el])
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

        let browse_host = GitHost::from_name(self.repo_mgmt_tab);

        column()
            .flex_1()
            .min_h_0()
            .bg(rgb(BACKGROUND))
            .px_6()
            .py_5()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(label("Repository Management", TEXT).text_size(crate::tpx(18.)))
                    .child(
                        row()
                            .gap_1p5()
                            .child(outlined(
                                simple("rm-tab-local", "Local", cx, |app| {
                                    app.repo_mgmt_tab = "Local";
                                })
                                .text_size(crate::tpx(12.)),
                                browse_host.is_none(),
                            ))
                            .children(GitHost::ALL.into_iter().map(|host| {
                                outlined(
                                    simple(gpui::SharedString::from(format!("rm-tab:{}", host.name())), "", cx, move |app| {
                                        app.repo_mgmt_tab = host.name();
                                        app.browse_host_if_needed(host, &app.repo_search.clone());
                                    })
                                    .gap_1p5()
                                    .text_size(crate::tpx(12.))
                                    .child(icons::icon("icons/cloud.svg", 12., TEAL))
                                    .child(label(host.name(), TEXT)),
                                    browse_host == Some(host),
                                )
                            })),
                    ),
            )
            .when_some(browse_host, |col, host| {
                let account = self.account(host);
                let name = host.name();
                let gl_connected = account.has_saved_token;
                let filtered_projects: Vec<gitlab::GitLabProject> = account
                    .browse_projects
                    .iter()
                    .filter(|p| {
                        query.is_empty()
                            || p.path_with_namespace.to_lowercase().contains(&query)
                            || p.name.to_lowercase().contains(&query)
                            || p.description
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&query)
                    })
                    .cloned()
                    .collect();
                let repo_search_focused = self.editing == Some(Field::RepoSearch);
                col.child(
                    row()
                        .gap_2()
                        .items_center()
                        .child(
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
                                        if host == GitHost::GitHub { "Search GitHub repositories…" } else { "Search GitLab groups & projects…" },
                                        &self.repo_search,
                                        false,
                                        cx,
                                    )
                                    .flex_1()
                                    .h_full(),
                                )
                                .when(!self.repo_search.is_empty(), |r| {
                                    r.child(
                                        simple("clear-gitlab-search", "×", cx, |app| {
                                            app.repo_search.clear();
                                        })
                                        .px_1()
                                        .text_color(rgb(MUTED)),
                                    )
                                }),
                        )
                        .child(outlined(
                            simple(
                                "rm-gitlab-search-btn",
                                if account.browse_loading {
                                    "Loading…"
                                } else {
                                    "Search / Refresh"
                                },
                                cx,
                                move |app| app.fetch_browse_projects(host, &app.repo_search.clone()),
                            )
                            .text_size(crate::tpx(12.)),
                            true,
                        ))
                        .child(
                            label("READ-ONLY", 0xd8f5dc)
                                .bg(rgb(0x284b3a))
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .text_size(crate::tpx(10.)),
                        ),
                )
                .when(!gl_connected, |c| {
                    c.child(
                        column()
                            .p_4()
                            .rounded_md()
                            .bg(rgb(PANEL))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .gap_2()
                            .child(label(format!("Connect {name} to browse your repositories"), TEXT).text_size(crate::tpx(14.)))
                            .child(
                                label(
                                    format!("Add a read-only {name} Personal Access Token in Preferences → Integrations to browse your repositories, copy clone URLs, or clone locally."),
                                    MUTED,
                                )
                                .text_size(crate::tpx(12.)),
                            )
                            .child(
                                row().child(outlined(
                                    simple(
                                        "rm-gitlab-open-settings",
                                        format!("Open {name} Integration Settings"),
                                        cx,
                                        move |app| app.open_integration(host),
                                    ),
                                    true,
                                )),
                            ),
                    )
                })
                .when_some(host.browse_note(account.browse_projects.len()), |c, note| {
                    c.child(label(note, MUTED).text_size(crate::tpx(11.)))
                })
                .when_some(account.browse_error.as_ref(), |c, err| {
                    c.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
                })
                .when(gl_connected, |c| {
                    c.child(
                        column()
                            .id("rm-gitlab-projects-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_2()
                            .when(
                                !account.browse_loading
                                    && filtered_projects.is_empty()
                                    && account.browse_error.is_none(),
                                |list| {
                                    list.child(
                                        label(format!("No {name} repositories match your search."), MUTED)
                                            .text_size(crate::tpx(12.)),
                                    )
                                },
                            )
                            .children(filtered_projects.into_iter().enumerate().map(|(pi, proj)| {
                                let clone_url = proj.preferred_clone_url().to_string();
                                let ssh_url = proj.ssh_url_to_repo.clone();
                                let http_url = proj.http_url_to_repo.clone();
                                let web_url = proj.web_url.clone();
                                let mut meta = vec![proj.visibility.clone()];
                                if let Some(b) = &proj.default_branch {
                                    meta.push(format!("default: {b}"));
                                }
                                let activity = proj.last_activity_date();
                                if !activity.is_empty() {
                                    meta.push(format!("updated: {activity}"));
                                }
                                let desc = proj
                                    .description
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string);
                                column()
                                    .p_3()
                                    .rounded_md()
                                    .bg(rgb(PANEL))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .gap_1p5()
                                    .child(
                                        row()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                row()
                                                    .gap_2()
                                                    .items_center()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        label(proj.path_with_namespace, TEXT)
                                                            .text_size(crate::tpx(13.))
                                                            .truncate(),
                                                    )
                                                    .child(
                                                        label(meta.join(" · "), MUTED)
                                                            .text_size(crate::tpx(11.))
                                                            .flex_shrink_0(),
                                                    ),
                                            )
                                            .child(
                                                row()
                                                    .gap_1p5()
                                                    .flex_shrink_0()
                                                    .when(!clone_url.is_empty(), |r| {
                                                        r.child(outlined(
                                                            simple(
                                                                ("rm-gl-clone", pi),
                                                                "Clone…",
                                                                cx,
                                                                move |app| {
                                                                    app.dialog(
                                                                        "Clone repository",
                                                                        &clone_url,
                                                                    );
                                                                },
                                                            )
                                                            .text_size(crate::tpx(11.)),
                                                            true,
                                                        ))
                                                    })
                                                    .when(!ssh_url.is_empty(), |r| {
                                                        r.child(outlined(
                                                            button(
                                                                ("rm-gl-ssh", pi),
                                                                "Copy SSH",
                                                                cx,
                                                                move |app, _, cx| {
                                                                    cx.write_to_clipboard(
                                                                        gpui::ClipboardItem::new_string(
                                                                            ssh_url.clone(),
                                                                        ),
                                                                    );
                                                                    app.notice = "Copied SSH clone URL".into();
                                                                    app.error = false;
                                                                },
                                                            )
                                                            .text_size(crate::tpx(11.)),
                                                            false,
                                                        ))
                                                    })
                                                    .when(!http_url.is_empty(), |r| {
                                                        r.child(outlined(
                                                            button(
                                                                ("rm-gl-https", pi),
                                                                "Copy HTTPS",
                                                                cx,
                                                                move |app, _, cx| {
                                                                    cx.write_to_clipboard(
                                                                        gpui::ClipboardItem::new_string(
                                                                            http_url.clone(),
                                                                        ),
                                                                    );
                                                                    app.notice = "Copied HTTPS clone URL".into();
                                                                    app.error = false;
                                                                },
                                                            )
                                                            .text_size(crate::tpx(11.)),
                                                            false,
                                                        ))
                                                    })
                                                    .when(!web_url.is_empty(), |r| {
                                                        r.child(outlined(
                                                            simple(
                                                                ("rm-gl-web", pi),
                                                                "Open in Browser",
                                                                cx,
                                                                move |app| {
                                                                    match gitlab::open_web_url(&web_url) {
                                                                        Ok(()) => {
                                                                            app.notice =
                                                                                format!("Opened {} in browser", host.project());
                                                                            app.error = false;
                                                                        }
                                                                        Err(err) => {
                                                                            app.notice = err;
                                                                            app.error = true;
                                                                        }
                                                                    }
                                                                },
                                                            )
                                                            .text_size(crate::tpx(11.)),
                                                            false,
                                                        ))
                                                    }),
                                            ),
                                    )
                                    .when_some(desc, |card, d| {
                                        card.child(label(d, MUTED).text_size(crate::tpx(11.5)).truncate())
                                    })
                            })),
                    )
                })
            })
            .when(browse_host.is_none(), |col| {
                col.child(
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
                    .child(label("Local workspaces · Zero telemetry", MUTED).text_size(crate::tpx(12.))),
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
                                        label(
                                            if !self.repo_search.trim().is_empty() {
                                                "No matches"
                                            } else if title == "Favorites" {
                                                "Click the star next to a repository to keep it here."
                                            } else {
                                                "No repositories yet"
                                            },
                                            MUTED,
                                        )
                                            .px_5()
                                            .py_3()
                                            .text_size(crate::tpx(12.)),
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
                                                                .text_size(crate::tpx(12.)),
                                                        )
                                                        .when(sum.wip_count > 0, |badge| {
                                                            badge.child(
                                                                label(
                                                                    format!("+ {}", sum.wip_count),
                                                                    GREEN,
                                                                )
                                                                .text_size(crate::tpx(12.)),
                                                            )
                                                        }),
                                                )
                                            },
                                        )
                                        .child(spacer())
                                        .child({
                                            let term_path = path.clone();
                                            simple(("rm-term", row_id), "", cx, move |app| {
                                                if let Err(err) = crate::platform::open_in_terminal(
                                                    std::path::Path::new(&term_path),
                                                    &app.session.preferences.external_terminal,
                                                ) {
                                                    app.notice = format!("Could not open terminal: {err}");
                                                    app.error = true;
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
                                            button(
                                                ("rm-del", row_id),
                                                "×",
                                                cx,
                                                move |app, window, cx| {
                                                    if is_open_sec {
                                                        app.close_repo_tab(&remove_path, window, cx);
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
            })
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
                        .text_size(crate::tpx(11.))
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
                    .font_family(crate::platform::MONO_FONT)
                    .text_size(crate::tpx(12.))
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

    pub(crate) fn ui_tuner_contains(&self, pos: gpui::Point<gpui::Pixels>) -> bool {
        if !self.ui_tuner_open {
            return false;
        }
        let (x, y) = self.ui_tuner_pos;
        let (w, h) = self.ui_tuner_size;
        let px_x = f32::from(pos.x);
        let px_y = f32::from(pos.y);
        px_x >= x && px_x <= x + w && px_y >= y && px_y <= y + h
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
                    crate::UiMetricKey::PipelineBadgeFont,
                ],
            ),
            (
                "GitLab & GitHub Panes",
                &[
                    crate::UiMetricKey::GitLabListFont,
                    crate::UiMetricKey::GitLabListMetaFont,
                    crate::UiMetricKey::GitLabListMaxH,
                    crate::UiMetricKey::GitLabModalFont,
                    crate::UiMetricKey::GitLabLogFont,
                ],
            ),
            (
                "In-App & Merge Editors",
                &[
                    crate::UiMetricKey::EditorFont,
                    crate::UiMetricKey::EditorGutterPad,
                    crate::UiMetricKey::MergeCodeFont,
                    crate::UiMetricKey::MergeOutputH,
                ],
            ),
            (
                "Review & Terminal",
                &[
                    crate::UiMetricKey::ReviewFont,
                    crate::UiMetricKey::TerminalFont,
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

        // Font selectors for each major part of the UI.
        let mut fonts_sec = column().gap_2().child(
            label("FONTS", TEAL)
                .text_size(crate::tpx(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD),
        );
        for (role_idx, role) in crate::UiFontRole::ALL.into_iter().enumerate() {
            let current = role.get(metrics);
            let is_custom = !current.trim().is_empty();
            let display_name = if is_custom {
                current.to_string()
            } else {
                role.default_label().to_string()
            };
            let is_open = self.font_picker_open == Some(role);
            let mut role_col = column()
                .gap(px(4.))
                .child(
                    row()
                        .justify_between()
                        .child(label(role.label(), TEXT).text_size(crate::tpx(11.5)))
                        .when(is_custom, |r| {
                            r.child(
                                simple(("tuner-font-reset", role_idx), "↺", cx, move |app| {
                                    role.set(&mut app.session.preferences.ui_metrics, String::new());
                                    app.save();
                                })
                                .min_h(px(16.))
                                .h(px(16.))
                                .px_1()
                                .text_size(crate::tpx(10.5))
                                .text_color(rgb(MUTED)),
                            )
                        }),
                )
                .child(
                    row()
                        .id(("tuner-font-trigger", role_idx))
                        .h(px(26.))
                        .px_2()
                        .gap_2()
                        .rounded_sm()
                        .bg(rgb(BACKGROUND))
                        .border_1()
                        .border_color(rgb(if is_open { TEAL } else { BORDER }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x232833)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.font_picker_open == Some(role) {
                                app.font_picker_open = None;
                                if app.editing == Some(Field::FontSearch) {
                                    app.editing = None;
                                }
                            } else {
                                app.font_picker_open = Some(role);
                                app.font_search.clear();
                                app.font_list_scroll.set_offset(gpui::point(px(0.), px(0.)));
                                app.editing = Some(Field::FontSearch);
                                app.cursor = 0;
                                app.selection_anchor = 0;
                            }
                            cx.notify();
                        }))
                        .child(
                            label(display_name, if is_custom { TEAL } else { TEXT })
                                .when(is_custom, |el| el.font_family(current.to_string()))
                                .text_size(crate::tpx(11.5))
                                .flex_1()
                                .truncate(),
                        )
                        .child(
                            label(if is_open { "▴" } else { "▾" }, MUTED)
                                .text_size(crate::tpx(11.)),
                        ),
                );

            if is_open {
                let q = self.font_search.trim().to_lowercase();
                let search_focused = self.editing == Some(Field::FontSearch);
                let matching: Vec<String> = self
                    .available_fonts
                    .iter()
                    .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
                    .cloned()
                    .collect();
                role_col = role_col.child(
                    column()
                        .p_1p5()
                        .gap_1()
                        .rounded_sm()
                        .bg(rgb(0x161920))
                        .border_1()
                        .border_color(rgb(BORDER))
                        // Stop scroll wheel bubbling after the inner font list handles it
                        // so scrolling the font list does not also scroll the popup body.
                        .on_scroll_wheel(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            row()
                                .h(px(24.))
                                .px_2()
                                .gap_1()
                                .rounded_sm()
                                .bg(rgb(BACKGROUND))
                                .border_1()
                                .border_color(rgb(if search_focused { 0x5b82c4 } else { BORDER }))
                                .text_size(crate::tpx(11.))
                                .child(
                                    self.borderless_input(
                                        Field::FontSearch,
                                        "Filter fonts…",
                                        &self.font_search,
                                        false,
                                        cx,
                                    )
                                    .flex_1()
                                    .h_full(),
                                )
                                .when(!self.font_search.is_empty(), |r| {
                                    r.child(
                                        simple("tuner-font-clear", "×", cx, |app| {
                                            app.font_search.clear();
                                            app.font_list_scroll
                                                .set_offset(gpui::point(px(0.), px(0.)));
                                        })
                                        .px_1()
                                        .text_color(rgb(MUTED)),
                                    )
                                }),
                        )
                        .child(
                            column()
                                .id(("tuner-font-list", role_idx))
                                .track_scroll(&self.font_list_scroll)
                                .h(px(180.))
                                .flex_shrink_0()
                                .overflow_y_scroll()
                                .gap(px(1.))
                                .child(
                                    simple(
                                        ("tuner-font-default", role_idx),
                                        role.default_label(),
                                        cx,
                                        move |app| {
                                            role.set(
                                                &mut app.session.preferences.ui_metrics,
                                                String::new(),
                                            );
                                            app.font_picker_open = None;
                                            app.save();
                                        },
                                    )
                                    .w_full()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .text_size(crate::tpx(11.5))
                                    .bg(rgb(if !is_custom { SELECTED } else { 0x161920 }))
                                    .text_color(rgb(if !is_custom { TEAL } else { MUTED })),
                                )
                                .children(matching.into_iter().enumerate().map(|(fi, font_name)| {
                                    let selected = current == font_name;
                                    let pick = font_name.clone();
                                    let preview_family = font_name.clone();
                                    simple(
                                        ("tuner-font-opt", role_idx * 1000 + fi),
                                        font_name,
                                        cx,
                                        move |app| {
                                            role.set(
                                                &mut app.session.preferences.ui_metrics,
                                                pick.clone(),
                                            );
                                            app.font_picker_open = None;
                                            app.save();
                                        },
                                    )
                                    .w_full()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .font_family(preview_family)
                                    .text_size(crate::tpx(11.5))
                                    .bg(rgb(if selected { SELECTED } else { 0x161920 }))
                                    .text_color(rgb(if selected { TEAL } else { TEXT }))
                                })),
                        ),
                );
            }
            fonts_sec = fonts_sec.child(role_col);
        }
        list = list.child(fonts_sec);
        let mut slider_idx = 0usize;
        for (group_title, keys) in groups {
            let mut sec = column().gap_2().child(
                label((*group_title).to_uppercase(), TEAL)
                    .text_size(crate::tpx(10.5))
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
                                .child(label(key.label(), TEXT).text_size(crate::tpx(11.5)))
                                .child(
                                    row()
                                        .gap_1p5()
                                        .child(
                                            label(val_text, if is_custom { TEAL } else { MUTED })
                                                .font_family(crate::platform::MONO_FONT)
                                                .text_size(crate::tpx(11.)),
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
                                                .text_size(crate::tpx(10.5))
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
                    .child(label("Fonts & Sizes", TEXT).text_size(crate::tpx(12.5)))
                    .child(spacer())
                    .child(outlined(
                        simple("ui-tuner-reset-all", "Reset All", cx, |app| {
                            app.session.preferences.ui_metrics = crate::UiMetrics::default();
                            app.font_picker_open = None;
                            app.font_search.clear();
                            if app.editing == Some(Field::FontSearch) {
                                app.editing = None;
                            }
                            app.save();
                        })
                        .min_h(px(20.))
                        .h(px(20.))
                        .px_2()
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                        false,
                    ))
                    .child(
                        simple("ui-tuner-close", "×", cx, |app| {
                            app.ui_tuner_open = false;
                            app.font_picker_open = None;
                            app.font_search.clear();
                            if app.editing == Some(Field::FontSearch) {
                                app.editing = None;
                            }
                        })
                        .min_h(px(20.))
                        .h(px(20.))
                        .px_1p5()
                        .text_size(crate::tpx(14.))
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
                            .text_size(crate::tpx(10.)),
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
                            .text_size(crate::tpx(11.))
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
                        .text_size(crate::tpx(12.5))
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
                .text_size(crate::tpx(12.5)),
            )
            .child(
                button("repo-pop-clone", "Clone Repository…", cx, |app, _, _| {
                    app.repo_menu_open = false;
                    app.dialog("Clone repository", "");
                })
                .h(px(26.))
                .px_3()
                .text_size(crate::tpx(12.5)),
            )
            .child(
                button("repo-pop-init", "Initialize Repository…", cx, |app, _, _| {
                    app.repo_menu_open = false;
                    app.pick_init();
                })
                .h(px(26.))
                .px_3()
                .text_size(crate::tpx(12.5)),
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

    #[test]
    fn fuzzy_match_score_handles_case_subsequence_and_unicode() {
        let prefix = fuzzy_match_score("git", "GIT Status").unwrap();
        let substr = fuzzy_match_score("stat", "GIT Status").unwrap();
        let subseq = fuzzy_match_score("gsts", "GIT Status").unwrap();
        assert!(prefix < substr);
        assert!(substr < subseq);
        assert_eq!(fuzzy_match_score("café", "Café Menu"), Some(0));
        assert_eq!(fuzzy_match_score("zzzz", "short"), None);
    }
}
