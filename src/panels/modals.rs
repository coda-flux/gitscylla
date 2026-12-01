use super::*;

impl App {
    pub(crate) fn shortcuts_modal(&self, cx: &Context<Self>) -> Div {
        let bindings = [
            ("Cmd + P / Cmd + Shift + P", "Open Fuzzy Finder / Command Palette"),
            ("Cmd + J / Cmd + \\", "Toggle Left Sidebar"),
            ("Cmd + K", "Toggle Right Commit / Staging Panel"),
            ("Ctrl + `", "Toggle In-App Terminal"),
            ("Cmd + Shift + F", "Search in Repository Files (git grep)"),
            ("Cmd + Option + F", "Filter References in Left Panel"),
            ("Cmd + + / − / 0", "Zoom In / Out / Reset (50%–200%)"),
            ("Cmd + T / Cmd + Option + O", "Open Repository Management"),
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
                    .child(label("Keyboard Shortcuts", TEXT).text_size(crate::tpx(18.)))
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
                                    .font_family(crate::platform::MONO_FONT)
                                    .text_size(crate::tpx(12.))
                                    .px_2()
                                    .bg(rgb(BACKGROUND))
                                    .rounded_sm(),
                            )
                    })),
            )
    }

    pub(crate) fn palette_items(&self) -> Vec<PaletteEntry> {
        let q = self.palette_query.trim().to_lowercase();
        let actions: [(&'static str, fn(&mut App)); 35] = [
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
                if let Some(idx) = app.repo.commits.iter().position(|c| {
                    c.refs.split(',').any(|r| {
                        let t = r.trim();
                        t == "HEAD" || t.starts_with("HEAD -> ")
                    })
                }) {
                    app.tab = "Graph".into();
                    app.settings = false;
                    app.select_commit(idx);
                    app.scroll_history_to_commit(idx);
                } else {
                    app.notice = "HEAD commit is not in the loaded commit graph".into();
                    app.error = false;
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
            ("GitLab: Open Integration Settings", |app| {
                app.open_preferences();
                app.prefs_section = "Integrations";
                app.load_gitlab_keychain_status();
            }),
            ("Refresh Repository", Self::refresh_workspace_and_gitlab),
            ("GitLab: Refresh Project", |app| {
                if !app.session.preferences.gitlab.enabled {
                    app.notice = "Enable GitLab in Preferences → Integrations first".into();
                    app.error = false;
                    return;
                }
                app.detect_gitlab_project(true);
                app.notice = "Refreshing GitLab project…".into();
                app.error = false;
            }),
            ("Customize UI Sizes (Live Sliders)", |app| {
                app.ui_tuner_open = !app.ui_tuner_open;
            }),
            ("Open Launchpad", Self::show_launchpad),
            ("Open Repository Management", Self::show_repository_management),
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
                    c.refs.split(',').any(|r| r.trim() == tag_label)
                }) {
                    self.tab = "Graph".into();
                    self.settings = false;
                    self.select_commit(idx);
                    self.scroll_history_to_commit(idx);
                } else {
                    self.notice = format!("Tag '{tag}' is outside the currently loaded commits");
                    self.error = false;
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
                    .child(label("⌘P", MUTED).font_family(crate::platform::MONO_FONT).text_size(crate::tpx(11.)))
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
                                .text_size(crate::tpx(10.5))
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
                            .text_size(crate::tpx(11.)),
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
                    .child(label("Repository Reflog (Local History)", TEXT).text_size(crate::tpx(18.)))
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
                                    .font_family(crate::platform::MONO_FONT)
                                    .text_size(crate::tpx(12.))
                                    .w(px(64.)),
                            )
                            .child(
                                label(selector.clone(), MUTED)
                                    .font_family(crate::platform::MONO_FONT)
                                    .text_size(crate::tpx(11.))
                                    .w(px(80.)),
                            )
                            .child(label(msg.clone(), TEXT).flex_1().truncate())
                            .child(outlined(
                                simple(("reflog-co", idx), "Checkout", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Checkout commit", &sha_co);
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                            .child(outlined(
                                simple(("reflog-rst", idx), "Reset Mixed", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Reset Mixed", &sha_reset);
                                })
                                .text_size(crate::tpx(11.)),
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
                        .text_size(crate::tpx(17.)),
                    )
                    .child(spacer())
                    .child(simple("close-irebase", "×", cx, |app| {
                        app.interactive_rebase = None;
                    })),
            )
            .child(
                label(
                    "Click an action to cycle pick → reword → squash → fixup → drop, or reorder commits with ↑ / ↓.",
                    MUTED,
                )
                .text_size(crate::tpx(12.)),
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
                            "reword" => TEAL,
                            "squash" | "fixup" => 0xf0c674,
                            "drop" => 0xfa9f99,
                            _ => TEXT,
                        };
                        let is_reword = step.action == "reword";
                        column()
                            .bg(rgb(BACKGROUND))
                            .rounded_sm()
                            .child(
                                row()
                                    .h(px(32.))
                                    .px_2()
                                    .gap_2()
                                    .child(outlined(
                                        simple(("ireb-act", idx), step.action, cx, move |app| {
                                            if let Some(st) = &mut app.interactive_rebase {
                                                if let Some(s) = st.steps.get_mut(idx) {
                                                    s.action = match s.action {
                                                        "pick" => "reword",
                                                        "reword" => "squash",
                                                        "squash" => "fixup",
                                                        "fixup" => "drop",
                                                        _ => "pick",
                                                    };
                                                    if s.action == "reword" {
                                                        app.editing = Some(Field::RebaseReword(idx));
                                                        app.cursor = s.new_message.len();
                                                        app.selection_anchor = app.cursor;
                                                    } else if app.editing == Some(Field::RebaseReword(idx)) {
                                                        app.editing = None;
                                                    }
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
                                            .font_family(crate::platform::MONO_FONT)
                                            .text_size(crate::tpx(12.))
                                            .w(px(64.)),
                                    )
                                    .child(label(step.subject.clone(), TEXT).flex_1().truncate())
                                    .when(idx > 0, |r| {
                                        r.child(simple(("ireb-up", idx), "↑", cx, move |app| {
                                            if let Some(st) = &mut app.interactive_rebase {
                                                if idx < st.steps.len() {
                                                    st.steps.swap(idx, idx - 1);
                                                }
                                            }
                                        }))
                                    })
                                    .when(idx + 1 < count, |r| {
                                        r.child(simple(("ireb-dn", idx), "↓", cx, move |app| {
                                            if let Some(st) = &mut app.interactive_rebase {
                                                if idx + 1 < st.steps.len() {
                                                    st.steps.swap(idx, idx + 1);
                                                }
                                            }
                                        }))
                                    }),
                            )
                            .when(is_reword, |col| {
                                col.child(
                                    row()
                                        .px_2()
                                        .pb_2()
                                        .gap_2()
                                        .child(
                                            label("New message:", MUTED)
                                                .text_size(crate::tpx(11.))
                                                .w(px(84.)),
                                        )
                                        .child(
                                            self.input_with_id(
                                                ("ireb-reword-msg", idx),
                                                Field::RebaseReword(idx),
                                                "Replacement commit message",
                                                &step.new_message,
                                                cx,
                                            )
                                            .flex_1(),
                                        ),
                                )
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
                    .child(label("Repository Statistics", TEXT).text_size(crate::tpx(18.)))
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
                        .child(label(v, TEAL).text_size(crate::tpx(18.)))
                        .child(label(k, MUTED).text_size(crate::tpx(11.)))
                })),
            )
            .child(label("Contributors (All Branches)", MUTED).text_size(crate::tpx(12.)))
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
                            .child(label(format!("{count} commits"), GREEN).text_size(crate::tpx(12.)))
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
                    .child(label("Git Flow", TEXT).text_size(crate::tpx(18.)))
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
                .text_size(crate::tpx(12.)),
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
                    } else if !app.repo.branch.is_empty()
                        && app.repo.branch != "HEAD"
                        && app.repo.branch != "Detached HEAD"
                    {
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
                    if !app.repo.has_head {
                        app.notice = "Git Flow configuration saved. Make an initial commit before creating develop.".into();
                        app.error = false;
                    } else if !app.repo.branches.iter().any(|b| b == "develop") {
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
                    .child(label("Git LFS", TEXT).text_size(crate::tpx(18.)))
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
                            if app.remote_names().is_empty() {
                                app.notice = "Add a remote before pushing Git LFS objects.".into();
                                app.error = true;
                                return;
                            }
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
                    .child(label("Git Bisect", TEXT).text_size(crate::tpx(18.)))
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
                .text_size(crate::tpx(12.)),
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
                    .child(label("Repository Git Config (.git/config)", TEXT).text_size(crate::tpx(18.)))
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
                    .font_family(crate::platform::MONO_FONT)
                    .text_size(crate::tpx(12.))
                    .children(entries.iter().enumerate().map(|(idx, (k, v))| {
                        let key_unset = k.clone();
                        let val_unset = v.clone();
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
                                        &[
                                            "config",
                                            "--local",
                                            "--unset",
                                            "--fixed-value",
                                            "--",
                                            &key_unset,
                                            &val_unset,
                                        ],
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
                    .child(label("Search in Repository Files (git grep)", TEXT).text_size(crate::tpx(18.)))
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
                .text_size(crate::tpx(11.)),
            )
            .child(
                column()
                    .id("grep-results")
                    .max_h(px(370.))
                    .overflow_y_scroll()
                    .gap_1()
                    .font_family(crate::platform::MONO_FONT)
                    .text_size(crate::tpx(12.))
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

    pub(crate) fn gitlab_mr_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return column();
        };
        let mr = &viewer.mr;
        let web_url = mr.web_url.clone();
        let active_tab = viewer.active_tab;
        let all_discussions: Vec<gitlab::GitLabDiscussion> = viewer
            .detail
            .as_ref()
            .map(|d| d.discussions.clone())
            .filter(|list| !list.is_empty())
            .or_else(|| {
                self.launchpad_mr_discussions
                    .get(&mr.launchpad_key())
                    .cloned()
            })
            .unwrap_or_default();
        let general_discussions: Vec<gitlab::GitLabDiscussion> = all_discussions
            .iter()
            .filter(|d| d.position().is_none())
            .cloned()
            .collect();
        let inline_discussion_count = all_discussions
            .iter()
            .filter(|d| d.position().is_some())
            .count();
        // Fall back to flat `/notes` only when `/discussions` returned nothing (e.g. older GitLab).
        let fallback_notes: Vec<gitlab::GitLabMrNote> = if all_discussions.is_empty() {
            viewer
                .detail
                .as_ref()
                .map(|d| d.notes.iter().filter(|n| !n.system).cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let overview_comment_count = if !all_discussions.is_empty() {
            general_discussions.len()
        } else {
            fallback_notes.len()
        };
        let changes_tab_label = match (viewer.changes.as_ref(), inline_discussion_count) {
            (Some(changes), 0) => format!("Changes ({})", changes.len()),
            (Some(changes), n) => format!("Changes ({} · {n} inline)", changes.len()),
            (None, 0) => "Changes".to_string(),
            (None, n) => format!("Changes ({n} inline)"),
        };
        let status_text = mr.status_label();
        let mr_pipeline = mr
            .sha
            .as_ref()
            .and_then(|sha| self.gitlab_pipelines_by_sha.get(sha))
            .and_then(|list| list.first())
            .cloned();
        let status_color = match status_text {
            "Ready to merge" => GREEN,
            "Draft" | "Checking…" | "Pipeline running" => 0xe0b25c,
            "Has conflicts" | "Cannot be merged" | "Blocked" => 0xe88b8b,
            _ => TEAL,
        };

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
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
                            .child(label(format!("!{}", mr.iid), TEAL).text_size(crate::tpx(16.)))
                            .child(
                                label(mr.title.clone(), TEXT)
                                    .text_size(crate::tpx(16.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .child(outlined(
                                simple("mr-clone-repo", "Clone this repo", cx, move |app| {
                                    if let Some(v) = app.gitlab_mr_viewer.as_ref() {
                                        let mut target = v.mr.clone();
                                        if target.project_id == 0 {
                                            target.project_id = v.project_id;
                                        }
                                        app.clone_launchpad_mr_repo(&target);
                                    }
                                }),
                                false,
                            ))
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple("mr-open-browser", "Open in Browser", cx, move |app| {
                                        match gitlab::open_web_url(&web_url) {
                                            Ok(()) => {
                                                app.notice = "Opened Merge Request in browser".into();
                                                app.error = false;
                                            }
                                            Err(err) => {
                                                app.notice = err;
                                                app.error = true;
                                            }
                                        }
                                    }),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("mr-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabMr, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        label(status_text, status_color)
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(0x232934))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_size(crate::tpx(11.)),
                    )
                    .when_some(mr_pipeline, |r, pipe| {
                        let (sym, plabel, fg, bg) = pipe.status_display();
                        r.child(
                            simple(
                                "mr-open-pipeline",
                                format!("{sym} Pipeline: {plabel}"),
                                cx,
                                move |app| {
                                    app.open_gitlab_pipeline(pipe.clone());
                                },
                            )
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(bg))
                            .text_color(rgb(fg))
                            .text_size(crate::tpx(11.)),
                        )
                    })
                    .child(
                        label(
                            format!("{} → {}", mr.source_branch, mr.target_branch),
                            TEXT,
                        )
                        .font_family(crate::platform::MONO_FONT)
                        .text_size(crate::tpx(11.5)),
                    )
                    .child(
                        label(format!("by {}", mr.author.display_name()), MUTED)
                            .text_size(crate::tpx(11.5)),
                    )
                    .children(mr.labels.iter().take(6).map(|lbl| {
                        label(lbl.clone(), 0xd0e2ff)
                            .px_1p5()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(rgb(0x2b3b52))
                            .text_size(crate::tpx(10.5))
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .pb_2()
                    .child(outlined(
                        simple(
                            "mr-tab-overview",
                            format!("Overview ({overview_comment_count})"),
                            cx,
                            |app| {
                                if let Some(v) = app.gitlab_mr_viewer.as_mut() {
                                    v.active_tab = "Overview";
                                }
                            },
                        )
                        .text_size(crate::tpx(12.)),
                        active_tab == "Overview",
                    ))
                    .child(outlined(
                        simple(
                            "mr-tab-changes",
                            changes_tab_label,
                            cx,
                            |app| app.show_gitlab_mr_changes(),
                        )
                        .text_size(crate::tpx(12.)),
                        active_tab == "Changes",
                    ))
                    .child(spacer())
                    .child(outlined(
                        button(
                            "mr-explain-ai",
                            if self.ai_busy {
                                "Working…"
                            } else {
                                "Explain with AI"
                            },
                            cx,
                            |app, _, cx| {
                                app.explain_gitlab_mr_ai(cx);
                            },
                        ),
                        !self.ai_busy,
                    ))
                    .child(outlined(
                        button(
                            "mr-review-ai",
                            if self.ai_busy {
                                "Reviewing…"
                            } else {
                                "Review with AI"
                            },
                            cx,
                            |app, _, cx| {
                                app.review_gitlab_mr_ai(cx);
                            },
                        ),
                        !self.ai_busy,
                    )),
            )
            .when(
                self.session.preferences.ai.enabled
                    && !self.session.preferences.ai.provider.is_agent(),
                |col| {
                    col.child(
                        label(
                            "AI tools send project and merge request details, comments, commit messages, and file changes to your configured AI service.",
                            MUTED,
                        )
                        .text_size(crate::tpx(10.5)),
                    )
                },
            )
            .when_some(viewer.error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .child(
                column()
                    .id("mr-modal-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .pr_1()
                    .when(active_tab == "Overview", |body| {
                        let desc = mr
                            .description
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        body.child(
                            column()
                                .w_full()
                                .min_w_0()
                                .p_3()
                                .rounded_md()
                                .bg(rgb(0x1c1e24))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .gap_2()
                                .child(label("Description", MUTED).text_size(crate::tpx(11.)))
                                .child(match desc {
                                    Some(md) => review::render_markdown(md).into_any_element(),
                                    None => label("No description provided.", MUTED)
                                        .text_size(crate::tpx(12.))
                                        .into_any_element(),
                                }),
                        )
                        .child(
                            column()
                                .gap_2()
                                .child(
                                    label(
                                        if viewer.loading {
                                            "General Comments (loading…)".to_string()
                                        } else {
                                            format!("General Comments ({overview_comment_count})")
                                        },
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.5)),
                                )
                                .when(!viewer.loading && overview_comment_count == 0, |col| {
                                    col.child(
                                        label(
                                            if inline_discussion_count > 0 {
                                                format!(
                                                    "No general comments ({inline_discussion_count} inline discussion{} shown in Changes).",
                                                    if inline_discussion_count == 1 { "" } else { "s" }
                                                )
                                            } else {
                                                "No general comments yet.".into()
                                            },
                                            MUTED,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                })
                                .children(general_discussions.into_iter().map(|disc| {
                                    render_overview_discussion_card(&disc)
                                }))
                                .children(fallback_notes.into_iter().map(|note| {
                                    let resolved_tag = match (note.resolvable, note.resolved) {
                                        (true, Some(true)) => Some(("Resolved", GREEN)),
                                        (true, Some(false)) => Some(("Unresolved", 0xe0b25c)),
                                        _ => None,
                                    };
                                    column()
                                        .w_full()
                                        .min_w_0()
                                        .p_2p5()
                                        .rounded_md()
                                        .bg(rgb(0x1c1e24))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .gap_1p5()
                                        .child(
                                            row()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    label(note.author.display_name(), TEXT)
                                                        .text_size(crate::tpx(11.5)),
                                                )
                                                .when_some(resolved_tag, |r, (tag, col)| {
                                                    r.child(
                                                        label(tag, col).text_size(crate::tpx(10.5)),
                                                    )
                                                }),
                                        )
                                        .child(review::render_markdown(&note.body))
                                })),
                        )
                    })
                    .when(active_tab == "Changes", |body| {
                        let changes = viewer.changes.clone().unwrap_or_default();
                        body.when(viewer.changes_rx.is_some(), |b| {
                            b.child(label("Loading changed files…", MUTED).text_size(crate::tpx(12.)))
                        })
                        .when_some(viewer.changes_error.as_ref(), |b, error| {
                            b.child(label(error.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
                        })
                        .when(viewer.changes.is_some() && changes.is_empty(), |b| {
                            b.child(
                                label("No file diffs returned for this Merge Request.", MUTED)
                                    .text_size(crate::tpx(12.)),
                            )
                        })
                        .children(changes.into_iter().map(|ch| {
                            render_mr_side_by_side_file_card(&ch, &all_discussions)
                        }))
                    }),
            )
    }

    pub(crate) fn gitlab_pipeline_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_pipeline_viewer.as_ref() else {
            return column();
        };
        let pipeline = &viewer.pipeline;
        let (sym, status_lbl, status_fg, status_bg) = pipeline.status_display();
        let web_url = pipeline.web_url.clone();
        let short_sha: String = pipeline.sha.chars().take(8).collect();

        // Group jobs by stage while preserving stage order.
        let mut stages: Vec<(String, Vec<gitlab::GitLabJob>)> = Vec::new();
        for job in &viewer.jobs {
            if let Some((_, list)) = stages.iter_mut().find(|(s, _)| s == &job.stage) {
                list.push(job.clone());
            } else {
                stages.push((job.stage.clone(), vec![job.clone()]));
            }
        }
        let selected_job_id = viewer.selected_job.as_ref().map(|j| j.id);
        let selected_job_url = viewer
            .selected_job
            .as_ref()
            .map(|j| j.web_url.clone())
            .unwrap_or_default();

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                label(format!("Pipeline #{}", pipeline.id), TEXT)
                                    .text_size(crate::tpx(16.)),
                            )
                            .child(
                                label(format!("{sym} {status_lbl}"), status_fg)
                                    .bg(rgb(status_bg))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(11.)),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.)),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple(
                                        "pipe-open-browser",
                                        "Open in Browser",
                                        cx,
                                        move |app| {
                                            match gitlab::open_web_url(&web_url) {
                                                Ok(()) => {
                                                    app.notice = "Opened pipeline in browser".into();
                                                    app.error = false;
                                                }
                                                Err(err) => {
                                                    app.notice = err;
                                                    app.error = true;
                                                }
                                            }
                                        },
                                    ),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("pipe-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabPipeline, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .items_center()
                    .child(
                        label(format!("Ref: {}", pipeline.ref_name), TEAL)
                            .font_family(crate::platform::MONO_FONT)
                            .text_size(crate::tpx(11.5)),
                    )
                    .when(!short_sha.is_empty(), |r| {
                        r.child(
                            label(format!("Commit: {short_sha}"), MUTED)
                                .font_family(crate::platform::MONO_FONT)
                                .text_size(crate::tpx(11.5)),
                        )
                    })
                    .child(
                        label(format!("{} jobs", viewer.jobs.len()), MUTED).text_size(crate::tpx(11.5)),
                    ),
            )
            .when_some(viewer.jobs_error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        column()
                            .id("pipe-stages-pane")
                            .w(px(290.))
                            .h_full()
                            .flex_shrink_0()
                            .overflow_y_scroll()
                            .p_2()
                            .gap_2()
                            .rounded_md()
                            .bg(rgb(0x1c1e24))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .when(viewer.loading_jobs, |col| {
                                col.child(label("Loading pipeline jobs…", MUTED).text_size(crate::tpx(12.)))
                            })
                            .when(!viewer.loading_jobs && stages.is_empty(), |col| {
                                col.child(
                                    label("No jobs found for this pipeline.", MUTED)
                                        .text_size(crate::tpx(12.)),
                                )
                            })
                            .children(stages.into_iter().enumerate().map(|(si, (stage, jobs))| {
                                column()
                                    .gap_1()
                                    .child(
                                        label(stage.to_uppercase(), MUTED)
                                            .text_size(crate::tpx(10.5))
                                            .px_1(),
                                    )
                                    .children(jobs.into_iter().enumerate().map(|(ji, job)| {
                                        let (jsym, _, jfg, jbg) = job.status_display();
                                        let dur = job.formatted_duration();
                                        let is_sel = selected_job_id == Some(job.id);
                                        let job_click = job.clone();
                                        simple(
                                            ("pipe-job", si * 100 + ji),
                                            "",
                                            cx,
                                            move |app| {
                                                app.select_gitlab_job(job_click.clone());
                                            },
                                        )
                                        .w_full()
                                        .px_2()
                                        .py_1()
                                        .gap_1p5()
                                        .rounded_sm()
                                        .bg(rgb(if is_sel { SELECTED } else { 0x232731 }))
                                        .child(
                                            label(jsym, jfg)
                                                .px_1()
                                                .rounded_sm()
                                                .bg(rgb(jbg))
                                                .text_size(crate::tpx(10.))
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            label(job.name, TEXT)
                                                .text_size(crate::tpx(11.5))
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                        )
                                        .child(
                                            label(dur, MUTED)
                                                .text_size(crate::tpx(10.5))
                                                .flex_shrink_0(),
                                        )
                                    }))
                            })),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded_md()
                            .bg(rgb(0x181a20))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .child(
                                row()
                                    .px_3()
                                    .py_2()
                                    .justify_between()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        label(
                                            viewer
                                                .selected_job
                                                .as_ref()
                                                .map(|j| format!("Job Log · {}", j.name))
                                                .unwrap_or_else(|| "Job Log".into()),
                                            TEXT,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                    .when(!selected_job_url.is_empty(), |r| {
                                        r.child(outlined(
                                            simple(
                                                "pipe-open-job-web",
                                                "Open Job in Browser",
                                                cx,
                                                move |app| {
                                                    match gitlab::open_web_url(&selected_job_url) {
                                                        Ok(()) => {
                                                            app.notice = "Opened job in browser".into();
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
                            )
                            .child(
                                column()
                                    .id("pipe-job-log")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p_2p5()
                                    .font_family(crate::platform::MONO_FONT)
                                    .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_log_font))
                                    .child(if viewer.selected_job.is_none() {
                                        label(
                                            "Select a job on the left to inspect its read-only output log.",
                                            MUTED,
                                        )
                                        .into_any_element()
                                    } else if viewer.loading_log {
                                        label("Loading job log…", TEAL).into_any_element()
                                    } else if let Some(err) = viewer.log_error.as_ref() {
                                        label(err.clone(), 0xe88b8b).into_any_element()
                                    } else {
                                        let text = viewer.log_text.as_deref().unwrap_or("");
                                        let total_log_lines = text.lines().count();
                                        let lines: Vec<String> = text
                                            .lines()
                                            .rev()
                                            .take(400)
                                            .collect::<Vec<_>>()
                                            .into_iter()
                                            .rev()
                                            .map(str::to_string)
                                            .collect();
                                        if lines.is_empty() {
                                            label("(Log is empty)", MUTED).into_any_element()
                                        } else {
                                            column()
                                                .gap(px(1.))
                                                .when(total_log_lines > 400, |col| {
                                                    col.child(
                                                        label(
                                                            format!(
                                                                "Showing last 400 of {total_log_lines} lines (open job in browser for full log)"
                                                            ),
                                                            MUTED,
                                                        )
                                                        .pb_1()
                                                        .text_size(crate::tpx(10.5)),
                                                    )
                                                })
                                                .children(lines.into_iter().map(|line| {
                                                    gpui::div()
                                                        .text_color(rgb(TEXT))
                                                        .child(line)
                                                }))
                                                .into_any_element()
                                        }
                                    }),
                            ),
                    ),
            )
    }

    pub(crate) fn gitlab_issue_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_issue_viewer.as_ref() else {
            return column();
        };
        let issue = &viewer.issue;
        let web_url = issue.web_url.clone();
        let user_notes: Vec<gitlab::GitLabMrNote> = viewer
            .detail
            .as_ref()
            .map(|d| d.notes.iter().filter(|n| !n.system).cloned().collect())
            .unwrap_or_default();
        let assignees_str = if issue.assignees.is_empty() {
            None
        } else {
            Some(
                issue
                    .assignees
                    .iter()
                    .map(|a| a.display_name())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        };
        let milestone_title = issue
            .milestone
            .as_ref()
            .map(|m| m.title.clone())
            .filter(|t| !t.trim().is_empty());

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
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
                                label(
                                    format!("#{}", issue.iid),
                                    if issue.is_open() { GREEN } else { MUTED },
                                )
                                .text_size(crate::tpx(16.)),
                            )
                            .child(
                                label(issue.title.clone(), TEXT)
                                    .text_size(crate::tpx(16.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple(
                                        "issue-open-browser",
                                        "Open in Browser",
                                        cx,
                                        move |app| {
                                            match gitlab::open_web_url(&web_url) {
                                                Ok(()) => {
                                                    app.notice = "Opened GitLab issue in browser".into();
                                                    app.error = false;
                                                }
                                                Err(err) => {
                                                    app.notice = err;
                                                    app.error = true;
                                                }
                                            }
                                        },
                                    ),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("issue-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabIssue, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        label(
                            if issue.is_open() { "Open" } else { "Closed" },
                            if issue.is_open() { GREEN } else { MUTED },
                        )
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .bg(rgb(if issue.is_open() { 0x224634 } else { 0x2e333d }))
                        .text_size(crate::tpx(11.)),
                    )
                    .child(
                        label(format!("by {}", issue.author.display_name()), MUTED)
                            .text_size(crate::tpx(11.5)),
                    )
                    .when_some(assignees_str, |r, a| {
                        r.child(label(format!("Assigned: {a}"), TEXT).text_size(crate::tpx(11.5)))
                    })
                    .when_some(milestone_title, |r, ms| {
                        r.child(
                            label(format!("Milestone: {ms}"), TEAL)
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(0x232934))
                                .text_size(crate::tpx(10.5)),
                        )
                    })
                    .children(issue.labels.iter().take(6).map(|lbl| {
                        label(lbl.clone(), 0xd0e2ff)
                            .px_1p5()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(rgb(0x2b3b52))
                            .text_size(crate::tpx(10.5))
                    })),
            )
            .when_some(viewer.error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .child(
                column()
                    .id("issue-modal-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .pr_1()
                    .child(
                        column()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x1c1e24))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .gap_2()
                            .child(label("Description", MUTED).text_size(crate::tpx(11.)))
                            .child(
                                match issue
                                    .description
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    Some(md) => review::render_markdown(md).into_any_element(),
                                    None => label("No description provided.", MUTED)
                                        .text_size(crate::tpx(12.))
                                        .into_any_element(),
                                },
                            ),
                    )
                    .child(
                        column()
                            .gap_2()
                            .child(
                                label(
                                    if viewer.loading {
                                        "Comments (loading…)".to_string()
                                    } else {
                                        format!("Comments ({})", user_notes.len())
                                    },
                                    MUTED,
                                )
                                .text_size(crate::tpx(11.5)),
                            )
                            .when(!viewer.loading && user_notes.is_empty(), |col| {
                                col.child(label("No comments yet.", MUTED).text_size(crate::tpx(12.)))
                            })
                            .children(user_notes.into_iter().map(|note| {
                                column()
                                    .p_2p5()
                                    .rounded_md()
                                    .bg(rgb(0x1c1e24))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .gap_1p5()
                                    .child(
                                        label(note.author.display_name(), TEXT).text_size(crate::tpx(11.5)),
                                    )
                                    .child(review::render_markdown(&note.body))
                            })),
                    ),
            )
    }

    /// Main-area page for a document tab (merge request, pipeline, issue or AI result).
    pub(crate) fn doc_tab_view(&self, doc: crate::DocTab, cx: &Context<Self>) -> Div {
        let page = match doc {
            crate::DocTab::GitLabMr => self.gitlab_mr_modal(cx),
            crate::DocTab::GitLabPipeline => self.gitlab_pipeline_modal(cx),
            crate::DocTab::GitLabIssue => self.gitlab_issue_modal(cx),
            crate::DocTab::AiResult => self.ai_result_view(cx),
        };
        row().flex_1().min_h_0().min_w_0().size_full().child(page)
    }

    pub(crate) fn ai_result_view(&self, cx: &Context<Self>) -> Div {
        let Some(result) = self.ai_result_tab.as_ref() else {
            return column();
        };
        let title = result.title.clone();
        let text = result.text.clone();
        let copy_text = text.clone();
        let window_title = title.clone();
        let window_text = text.clone();
        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .pb_2()
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .child(label("AI", TEAL).text_size(crate::tpx(16.)))
                            .child(
                                label(title, TEXT)
                                    .text_size(crate::tpx(16.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .child(outlined(
                                button("ai-result-copy", "Copy", cx, move |app, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        copy_text.clone(),
                                    ));
                                    app.notice = "Copied AI result".into();
                                    app.error = false;
                                    cx.notify();
                                }),
                                false,
                            ))
                            .child(outlined(
                                button("ai-result-window", "Open in Window", cx, move |app, _, cx| {
                                    review::with_workspace_fallback(
                                        review::show(&window_title, &window_text, cx),
                                        &window_text,
                                        |text| app.dialog(&window_title, text),
                                    );
                                    cx.notify();
                                }),
                                false,
                            ))
                            .child(outlined(
                                button("ai-result-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::AiResult, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                column()
                    .id("ai-result-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pr_1()
                    .child(
                        column()
                            .w_full()
                            .min_w_0()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x1c1e24))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .child(review::render_markdown(&text)),
                    ),
            )
    }

    pub(crate) fn ai_compose_modal(
        &self,
        state: &crate::AiComposeState,
        track_focus: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let count = state.commits.len();
        let busy = self.task.is_some();
        let plural = if count == 1 { "Commit" } else { "Commits" };
        let apply_label = if busy {
            "Syncing…".to_string()
        } else if state.recompose_head {
            format!("Apply Recomposition ({count} {})", plural.to_lowercase())
        } else {
            format!("Apply {count} {plural}")
        };
        gpui::div()
            .id("ai-compose-backdrop")
            .when(track_focus, |d| d.track_focus(&self.modal_focus))
            .occlude()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x090b10aa))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.ai_compose = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.ai_compose = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_move(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(gpui::MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(gpui::MouseButton::Middle, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll_wheel(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                column()
                    .w(px(640.))
                    .max_h(px(620.))
                    .bg(rgb(0x1f242d))
                    .border_1()
                    .border_color(rgb(0x414a5c))
                    .rounded_lg()
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        row()
                            .px_5()
                            .py_3()
                            .bg(rgb(0x252b36))
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .items_center()
                            .child(
                                label(format!("✦ {}", state.title), 0xd6bcfa)
                                    .text_size(crate::tpx(14.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(spacer())
                            .child(
                                simple("ai-compose-close", "✕", cx, |app| {
                                    app.ai_compose = None;
                                })
                                .text_color(rgb(MUTED)),
                            ),
                    )
                    .child(
                        column()
                            .id("ai-compose-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_5()
                            .py_4()
                            .gap_3()
                            .child(label(state.subtitle.clone(), MUTED).text_size(crate::tpx(12.)))
                            .children(state.commits.iter().enumerate().map(|(idx, c)| {
                                column()
                                    .p_3()
                                    .gap_1p5()
                                    .rounded_md()
                                    .bg(rgb(0x181c24))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        row()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                label(format!("#{}", idx + 1), TEAL)
                                                    .px_1p5()
                                                    .rounded_sm()
                                                    .bg(rgb(0x1d3538))
                                                    .text_size(crate::tpx(11.)),
                                            )
                                            .child(
                                                label(c.summary.clone(), TEXT)
                                                    .text_size(crate::tpx(13.))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .flex_1(),
                                            )
                                            .when(state.can_apply && !state.recompose_head, |r| {
                                                r.child(
                                                    simple(
                                                        ("ai-compose-commit-one", idx),
                                                        "Commit",
                                                        cx,
                                                        move |app| app.apply_ai_compose_single(idx),
                                                    )
                                                    .px_2p5()
                                                    .h(px(22.))
                                                    .rounded_sm()
                                                    .bg(rgb(if busy { 0x26313d } else { 0x245238 }))
                                                    .border_1()
                                                    .border_color(rgb(if busy { BORDER } else { GREEN }))
                                                    .text_size(crate::tpx(11.))
                                                    .text_color(rgb(if busy { MUTED } else { 0xffffff })),
                                                )
                                            }),
                                    )
                                    .when(!c.body.trim().is_empty(), |col| {
                                        col.child(
                                            label(c.body.clone(), MUTED)
                                                .text_size(crate::tpx(11.5)),
                                        )
                                    })
                                    .child(
                                        column().gap_0p5().pt_1().children(c.files.iter().map(
                                            |f| {
                                                label(format!("• {f}"), 0x9cd6ff)
                                                    .font_family(crate::platform::MONO_FONT)
                                                    .text_size(crate::tpx(11.))
                                            },
                                        )),
                                    )
                            }))
                            .when(!state.ungrouped_files.is_empty(), |col| {
                                col.child(
                                    label(
                                        format!(
                                            "Left unstaged ({}): {}",
                                            state.ungrouped_files.len(),
                                            state.ungrouped_files.join(", ")
                                        ),
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                )
                            }),
                    )
                    .child(
                        row()
                            .px_5()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .justify_end()
                            .gap_2()
                            .child(outlined(
                                simple("ai-compose-cancel", "Close", cx, |app| {
                                    app.ai_compose = None;
                                })
                                .px_3()
                                .h(px(28.)),
                                false,
                            ))
                            .when(state.can_apply, |r| {
                                r.child(
                                    simple("ai-compose-apply", apply_label, cx, |app| {
                                        app.apply_ai_compose();
                                    })
                                    .px_3()
                                    .h(px(28.))
                                    .rounded_sm()
                                    .bg(rgb(if busy { 0x26313d } else { 0x245238 }))
                                    .border_1()
                                    .border_color(rgb(if busy { BORDER } else { GREEN }))
                                    .text_color(rgb(if busy { MUTED } else { 0xffffff })),
                                )
                            }),
                    ),
            )
    }
}

#[derive(Clone, Debug)]
enum MrSideBySideRow {
    Hunk(String),
    Pair {
        left_no: Option<u64>,
        left_text: String,
        left_removed: bool,
        right_no: Option<u64>,
        right_text: String,
        right_added: bool,
    },
}

fn parse_mr_side_by_side_rows(diff: &str) -> Vec<MrSideBySideRow> {
    let mut rows = Vec::new();
    let (mut old_no, mut new_no) = (1u64, 1u64);
    let mut removed: Vec<(u64, String)> = Vec::new();
    let mut added: Vec<(u64, String)> = Vec::new();
    let flush = |rows: &mut Vec<MrSideBySideRow>,
                 removed: &mut Vec<(u64, String)>,
                 added: &mut Vec<(u64, String)>| {
        let count = removed.len().max(added.len());
        for idx in 0..count {
            let l = removed.get(idx);
            let r = added.get(idx);
            rows.push(MrSideBySideRow::Pair {
                left_no: l.map(|(n, _)| *n),
                left_text: l.map(|(_, s)| s.clone()).unwrap_or_default(),
                left_removed: l.is_some(),
                right_no: r.map(|(n, _)| *n),
                right_text: r.map(|(_, s)| s.clone()).unwrap_or_default(),
                right_added: r.is_some(),
            });
        }
        removed.clear();
        added.clear();
    };

    for raw in diff.replace("\r\n", "\n").replace('\r', "\n").lines() {
        if raw.starts_with("@@ -") {
            flush(&mut rows, &mut removed, &mut added);
            let mut fields = raw.split_whitespace().skip(1);
            old_no = fields
                .next()
                .and_then(|s| s.trim_start_matches('-').split(',').next()?.parse().ok())
                .unwrap_or(1);
            new_no = fields
                .next()
                .and_then(|s| s.trim_start_matches('+').split(',').next()?.parse().ok())
                .unwrap_or(1);
            rows.push(MrSideBySideRow::Hunk(raw.to_string()));
        } else if raw.starts_with("+++") || raw.starts_with("---") || raw.starts_with("\\ ") {
            continue;
        } else if let Some(text) = raw.strip_prefix('-') {
            removed.push((old_no, text.to_string()));
            old_no += 1;
        } else if let Some(text) = raw.strip_prefix('+') {
            added.push((new_no, text.to_string()));
            new_no += 1;
        } else {
            flush(&mut rows, &mut removed, &mut added);
            let text = raw.strip_prefix(' ').unwrap_or(raw).to_string();
            rows.push(MrSideBySideRow::Pair {
                left_no: Some(old_no),
                left_text: text.clone(),
                left_removed: false,
                right_no: Some(new_no),
                right_text: text,
                right_added: false,
            });
            old_no += 1;
            new_no += 1;
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

fn discussion_matches_file(disc: &gitlab::GitLabDiscussion, ch: &gitlab::GitLabMrChange) -> bool {
    let Some(pos) = disc.position() else {
        return false;
    };
    let matches_path = |p: Option<&str>| {
        p.is_some_and(|path| {
            !path.is_empty() && (path == ch.new_path || path == ch.old_path)
        })
    };
    matches_path(pos.new_path.as_deref()) || matches_path(pos.old_path.as_deref())
}

fn render_overview_discussion_card(disc: &gitlab::GitLabDiscussion) -> Div {
    let resolvable = disc.is_resolvable();
    let resolved = disc.is_resolved();
    let notes = disc.user_notes();
    column()
        .w_full()
        .min_w_0()
        .p_2p5()
        .gap_2()
        .rounded_md()
        .bg(rgb(0x1c1e24))
        .border_1()
        .border_color(rgb(BORDER))
        .when(resolvable, |card| {
            let badge_color = if resolved { GREEN } else { 0xf0b866 };
            card.child(
                row().justify_end().child(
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
                ),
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

fn render_inline_discussion_card(disc: &gitlab::GitLabDiscussion) -> Div {
    let location = disc.location_label();
    let resolvable = disc.is_resolvable();
    let resolved = disc.is_resolved();
    let notes = disc.user_notes();
    column()
        .mx_3()
        .my_1p5()
        .p_2p5()
        .gap_2()
        .rounded_sm()
        .bg(rgb(0x212632))
        .border_1()
        .border_color(rgb(if resolvable && !resolved { 0x806636 } else { TEAL }))
        .when(location.is_some() || resolvable, |card| {
            card.child(
                row()
                    .gap_2()
                    .when_some(location.clone(), |r, loc| {
                        r.child(
                            label(loc, TEAL)
                                .font_family(crate::platform::MONO_FONT)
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
                                .text_size(crate::tpx(11.))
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

fn render_mr_side_by_side_file_card(
    ch: &gitlab::GitLabMrChange,
    all_discussions: &[gitlab::GitLabDiscussion],
) -> Div {
    let badge = if ch.new_file {
        ("Added", GREEN)
    } else if ch.deleted_file {
        ("Deleted", 0xe88b8b)
    } else if ch.renamed_file {
        ("Renamed", 0xe0b25c)
    } else {
        ("Modified", TEAL)
    };
    let path_label = if ch.renamed_file && ch.old_path != ch.new_path {
        format!("{} → {}", ch.old_path, ch.new_path)
    } else if !ch.new_path.is_empty() {
        ch.new_path.clone()
    } else {
        ch.old_path.clone()
    };

    let file_discussions: Vec<&gitlab::GitLabDiscussion> = all_discussions
        .iter()
        .filter(|d| discussion_matches_file(d, ch))
        .collect();
    let all_rows = parse_mr_side_by_side_rows(&ch.diff);
    let total_rows = all_rows.len();
    let visible_rows: Vec<MrSideBySideRow> = all_rows.into_iter().take(250).collect();
    let diff_truncated = total_rows > 250;

    // Track which discussions were anchored to a rendered line so unmatched ones still show at the top.
    let mut placed_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut rendered_elements: Vec<gpui::AnyElement> = Vec::new();
    for diff_row in &visible_rows {
        match diff_row {
            MrSideBySideRow::Hunk(header) => {
                rendered_elements.push(
                    gpui::div()
                        .w_full()
                        .px_2()
                        .py_0p5()
                        .bg(rgb(0x1f2b3a))
                        .text_color(rgb(TEAL))
                        .font_family(crate::platform::MONO_FONT)
                        .text_size(crate::tpx(10.5))
                        .child(header.clone())
                        .into_any_element(),
                );
            }
            MrSideBySideRow::Pair {
                left_no,
                left_text,
                left_removed,
                right_no,
                right_text,
                right_added,
            } => {
                let left_bg = if *left_removed {
                    0x3a2226
                } else if left_no.is_none() {
                    0x17191f
                } else {
                    0x1c1e24
                };
                let right_bg = if *right_added {
                    0x1f3628
                } else if right_no.is_none() {
                    0x17191f
                } else {
                    0x1c1e24
                };
                let left_fg = if *left_removed { 0xffd2d2 } else { TEXT };
                let right_fg = if *right_added { 0xd8f5dc } else { TEXT };
                let left_num = left_no.map(|n| n.to_string()).unwrap_or_default();
                let right_num = right_no.map(|n| n.to_string()).unwrap_or_default();
                rendered_elements.push(
                    row()
                        .w_full()
                        .min_w_0()
                        .font_family(crate::platform::MONO_FONT)
                        .text_size(crate::tpx(11.))
                        .child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .bg(rgb(left_bg))
                                .border_r_1()
                                .border_color(rgb(BORDER))
                                .child(
                                    gpui::div()
                                        .w(px(42.))
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .text_color(rgb(MUTED))
                                        .child(left_num),
                                )
                                .child(
                                    gpui::div()
                                        .flex_1()
                                        .min_w_0()
                                        .px_1()
                                        .text_color(rgb(left_fg))
                                        .truncate()
                                        .child(left_text.clone()),
                                ),
                        )
                        .child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .bg(rgb(right_bg))
                                .child(
                                    gpui::div()
                                        .w(px(42.))
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .text_color(rgb(MUTED))
                                        .child(right_num),
                                )
                                .child(
                                    gpui::div()
                                        .flex_1()
                                        .min_w_0()
                                        .px_1()
                                        .text_color(rgb(right_fg))
                                        .truncate()
                                        .child(right_text.clone()),
                                ),
                        )
                        .into_any_element(),
                );

                // Place any inline discussion anchored to this old or new line right below the row.
                for disc in &file_discussions {
                    if placed_ids.contains(disc.id.as_str()) {
                        continue;
                    }
                    let Some(pos) = disc.position() else {
                        continue;
                    };
                    let hit_right = pos.new_line.is_some() && pos.new_line == *right_no;
                    let hit_left = pos.new_line.is_none()
                        && pos.old_line.is_some()
                        && pos.old_line == *left_no;
                    if hit_right || hit_left {
                        placed_ids.insert(disc.id.as_str());
                        rendered_elements
                            .push(render_inline_discussion_card(disc).into_any_element());
                    }
                }
            }
        }
    }

    let unplaced: Vec<&gitlab::GitLabDiscussion> = file_discussions
        .iter()
        .copied()
        .filter(|d| !placed_ids.contains(d.id.as_str()))
        .collect();

    column()
        .rounded_md()
        .bg(rgb(0x1c1e24))
        .border_1()
        .border_color(rgb(BORDER))
        .child(
            row()
                .px_2p5()
                .py_1p5()
                .gap_2()
                .items_center()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(label(badge.0, badge.1).text_size(crate::tpx(10.5)))
                .child(
                    label(path_label, TEXT)
                        .font_family(crate::platform::MONO_FONT)
                        .text_size(crate::tpx(11.5))
                        .flex_1()
                        .truncate(),
                )
                .when(!file_discussions.is_empty(), |r| {
                    r.child(
                        label(
                            format!(
                                "{} discussion{}",
                                file_discussions.len(),
                                if file_discussions.len() == 1 { "" } else { "s" }
                            ),
                            TEAL,
                        )
                        .text_size(crate::tpx(10.5)),
                    )
                }),
        )
        .children(unplaced.into_iter().map(render_inline_discussion_card))
        .child(
            column()
                .py_1()
                .children(rendered_elements)
                .when(diff_truncated, |col| {
                    col.child(
                        label(
                            format!(
                                "… diff truncated (showing first 250 of {total_rows} rows — open in browser for full diff)"
                            ),
                            MUTED,
                        )
                        .px_2()
                        .pt_1()
                        .text_size(crate::tpx(10.5)),
                    )
                }),
        )
}
