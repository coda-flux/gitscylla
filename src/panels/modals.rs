use super::*;

/// A palette command, and whether it can be used now.
type RepoAction = (&'static str, bool, fn(&mut App));

/// The height of a commit in the interactive rebase, and of the line for its new subject.
const REBASE_ROW_H: f32 = 36.;

/// Says what the AI did not see, where it cannot be overlooked.
pub(crate) fn ai_warning(id: &'static str, text: String) -> Div {
    column()
        .debug_selector(move || id.into())
        .flex_shrink_0()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x8a6a2c))
        .bg(rgb(0x3a2f1d))
        .child(label(format!("⚠ {text}"), 0xf2c97d).text_size(crate::tpx(12.)).whitespace_normal())
}

fn with_warning(text: &str, warning: Option<&str>) -> String {
    match warning {
        Some(warning) => format!("> ⚠ {}\n\n{text}", warning.replace('\n', "\n> ")),
        None => text.to_owned(),
    }
}

impl App {
    pub(crate) fn shortcuts_modal(&self, cx: &Context<Self>) -> Div {
        let bindings = [
            ("Cmd + P / Cmd + Shift + P", "Open Fuzzy Finder / Command Palette"),
            ("Cmd + J / Cmd + \\", "Toggle Left Sidebar"),
            ("Cmd + K", "Toggle Right Commit / Staging Panel"),
            ("Ctrl + `", "Toggle In-App Terminal"),
            ("Cmd + Shift + F", "Search in Repository Files (git grep)"),
            ("Cmd + Shift + A", "Ask the AI About This Codebase"),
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
            ("Cmd + Z / Cmd + Shift + Z", "Undo / Redo Typing, or the Last Git Action"),
            ("Cmd + R", "Refresh Repository"),
            ("Cmd + ,", "Open Preferences"),
            ("Escape", "Close Active Overlay / Dialog"),
        ];
        column()
            .w(crate::room(600.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                            .h(crate::room(26.))
                            .flex_shrink_0()
                            .px_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(desc, TEXT).flex_1().min_w_0().truncate())
                            .child(
                                label(k, TEAL)
                                    .flex_shrink_0()
                                    .font_family(crate::code_font())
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
        type PaletteAction = (&'static str, fn(&mut App));
        let actions: [PaletteAction; 38] = [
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
                app.push_branch(&app.repo.branch.clone(), true)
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
                app.dialog("Pop stash", "stash@{0}")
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
            ("Open AI Log (Prompts, Thinking and Replies)", Self::open_ai_log),
            ("Past AI Reviews, Explanations and Answers", Self::open_past_ai_answers),
            ("Toggle Activity Log", |app| {
                app.activity_open = !app.activity_open;
            }),
            ("Reopen Closed Tab", Self::reopen_closed_tab),
            ("Open Preferences", Self::open_preferences),
            ("GitLab: Open Integration Settings", |app| app.open_integration(GitHost::GitLab)),
            ("GitHub: Open Integration Settings", |app| app.open_integration(GitHost::GitHub)),
            ("Refresh Repository", Self::refresh_workspace),
            ("GitLab / GitHub: Refresh Project", |app| {
                app.error = false;
                if !app.any_host_enabled() {
                    app.notice = "Connect GitLab or GitHub in Preferences → Integrations first".into();
                    return;
                }
                app.detect_gitlab_project(true);
                if app.repo_host().is_none() {
                    app.notice = "This repository has no remote on a connected account".into();
                }
            }),
            ("Fonts & Sizes…", |app| {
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
        type AiAction = (&'static str, bool, fn(&mut App, &mut Context<App>));
        let commit = self.real() && self.selected.is_some();
        let staged = self.real() && self.repo.files.iter().any(git::File::is_staged);
        let ai_actions: [AiAction; 7] = [
            ("✦ Ask About This Codebase…", self.real(), |app, _| app.open_ai_question()),
            ("✦ Explain Selected Commit", commit, Self::explain_commit_ai),
            ("✦ Review Selected Commit", commit, Self::review_selected_commit_ai),
            ("✦ Recompose Selected Commit", commit, Self::recompose_commit_ai),
            ("✦ Explain Selected Stash", self.real() && self.selected_stash.is_some(), Self::explain_stash_ai),
            ("✦ Review Staged Changes", staged, |app, cx| app.review_staged_ai(None, cx)),
            ("✦ Compose Commits from Staged Changes", staged, Self::compose_commits_ai),
        ];
        for (name, usable, run) in ai_actions {
            if let Some(score) = fuzzy_match_score(&q, name).filter(|_| usable) {
                ranked.push((score, 0, PaletteEntry::Ai(name, run)));
            }
        }
        for (name, run) in actions {
            if let Some(score) = fuzzy_match_score(&q, name) {
                ranked.push((score, 0, PaletteEntry::Action(name, run)));
            }
        }
        for (name, usable, run) in self.palette_repo_actions() {
            if let Some(score) = fuzzy_match_score(&q, name).filter(|_| usable) {
                ranked.push((score, 0, PaletteEntry::Action(name, run)));
            }
        }
        // “merge” or “rebase” and part of a name lists the branches to do that with.
        let entry: Option<fn(String, bool) -> PaletteEntry> = match q.split_once(' ') {
            Some(("merge", _)) => Some(PaletteEntry::Merge),
            Some(("rebase", _)) => Some(PaletteEntry::Rebase),
            _ => None,
        };
        if let Some(entry) = entry.filter(|_| self.real()) {
            let wanted = q.split_once(' ').map_or("", |(_, name)| name.trim());
            let local = self.repo.branches.iter().filter(|branch| **branch != self.repo.branch).map(|branch| (branch, false));
            for (branch, remote) in local.chain(self.repo.remote_branches.iter().map(|branch| (branch, true))) {
                if let Some(score) = fuzzy_match_score(wanted, branch) {
                    ranked.push((score, usize::from(remote), entry(branch.clone(), remote)));
                }
            }
        }
        for tree in self.repo.worktrees.iter().filter(|tree| tree.path != self.repo.root && !tree.bare && !tree.missing) {
            let title = match &tree.branch {
                Some(branch) if branch != tree.name() => format!("Open worktree {} ({branch})", tree.name()),
                _ => format!("Open worktree {}", tree.name()),
            };
            if let Some(score) = fuzzy_match_score(&q, &title) {
                ranked.push((score, 2, PaletteEntry::Worktree(title, tree.path.clone())));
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
            for branch in &self.repo.remote_branches {
                if let Some(score) = fuzzy_match_score(&q, branch) {
                    ranked.push((score, 2, PaletteEntry::RemoteBranch(branch.clone())));
                }
            }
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

    /// Commands that only make sense in some states of the repository.
    fn palette_repo_actions(&self) -> Vec<RepoAction> {
        let real = self.real();
        let files = &self.repo.files;
        let staged = real && files.iter().any(git::File::is_staged);
        let unstaged = real && files.iter().any(git::File::is_unstaged);
        let paused = real && self.repo.pending_operation.is_some();
        let amending = self.draft_before_amend.is_some();
        let branches = real && !paused && self.repo.has_head;
        vec![
            ("Commit Staged Changes", staged && !paused, |app| {
                if app.can_commit() || app.busy() {
                    app.commit();
                } else {
                    app.write_commit_message();
                }
            }),
            ("Commit and Push", staged && !paused, |app| {
                if app.can_commit() || app.busy() {
                    app.commit_and_push();
                } else {
                    app.write_commit_message();
                }
            }),
            ("Amend Previous Commit", branches && !amending, |app| {
                app.toggle_amend();
                if app.draft_before_amend.is_some() {
                    app.write_commit_message();
                }
            }),
            ("Stop Amending", real && amending, Self::toggle_amend),
            ("Stage All Changes", unstaged, Self::stage_all_changes_with_empty_dirs),
            ("Unstage All Changes", staged, |app| app.action("Unstage all", &["reset", "--mixed", "HEAD"])),
            ("Discard All Changes…", staged || unstaged, |app| app.dialog("Discard all changes", "")),
            ("Merge Branch…", branches, |app| app.open_palette_with("merge ")),
            ("Rebase Current Branch…", branches && !self.is_detached_head(), |app| app.open_palette_with("rebase ")),
            ("Continue Operation (merge, rebase, cherry-pick…)", paused && !self.repo.has_conflicts(), Self::continue_operation),
            ("Abort Operation…", paused, |app| {
                app.dialog("Abort operation", "Abort this operation and discard any changes made while resolving conflicts?")
            }),
            ("Resolve Conflicts", real && self.repo.has_conflicts(), Self::resolve),
            ("Undo Last Git Action", real && !self.undo_stack.is_empty(), Self::perform_undo),
            ("Redo Last Git Action", real && !self.redo_stack.is_empty(), Self::perform_redo),
            ("Clean Up Branches…", real, Self::open_branch_cleanup),
            ("Create Worktree…", real, |app| app.dialog("Add worktree", "")),
            ("Add Remote…", real, |app| app.dialog("Add remote", "")),
            ("Clone Repository…", true, |app| app.dialog("Clone repository", "")),
            ("Open Repository…", true, Self::pick_open),
        ]
    }

    fn open_palette_with(&mut self, query: &str) {
        self.palette_open = true;
        self.palette_query = query.into();
        self.palette_selected = 0;
        self.editing = Some(Field::PaletteQuery);
        self.cursor = query.len();
        self.selection_anchor = self.cursor;
    }

    /// Shows the commit box with the cursor in it.
    pub(crate) fn write_commit_message(&mut self) {
        self.settings = false;
        self.inspector_collapsed = false;
        self.stash_tab_active = false;
        self.working_tree();
        self.editing = Some(Field::Summary);
        self.cursor = self.summary.len();
        self.selection_anchor = self.cursor;
    }

    pub(crate) fn run_palette_entry(&mut self, entry: PaletteEntry, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_selected = 0;
        if self.editing == Some(Field::PaletteQuery) {
            self.editing = None;
        }
        match entry {
            PaletteEntry::Action(_, run) => run(self),
            PaletteEntry::Ai(_, run) => run(self, cx),
            PaletteEntry::Branch(branch) => {
                if self.real() && self.repo.branch != branch {
                    self.action("Checkout branch", &["switch", "--", &branch]);
                }
            }
            PaletteEntry::RemoteBranch(branch) => self.checkout_remote_branch(&branch),
            PaletteEntry::Merge(branch, true) => self.confirm_remote_merge(&branch),
            PaletteEntry::Merge(branch, false) => self.dialog("Merge branch", &branch),
            PaletteEntry::Rebase(branch, remote) => self.rebase_onto(&Self::branch_ref(&branch, remote)),
            PaletteEntry::Worktree(_, path) => self.open_worktree(&path),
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
            .w(crate::room(560.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                    .child(label("⌘P", MUTED).font_family(crate::code_font()).text_size(crate::tpx(11.)))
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
                            PaletteEntry::Ai(name, _) => ("Command", (*name).to_string(), AI),
                            PaletteEntry::Branch(b) => ("Branch", format!("Switch to {b}"), TEAL),
                            PaletteEntry::RemoteBranch(b) => ("Remote", format!("Checkout {b}"), TEAL),
                            PaletteEntry::Merge(b, _) => ("Merge", format!("Merge {b} into {}", self.repo.branch), TEAL),
                            PaletteEntry::Rebase(b, _) => ("Rebase", format!("Rebase {} onto {b}", self.repo.branch), TEAL),
                            PaletteEntry::Worktree(title, _) => ("Worktree", title.clone(), GREEN),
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
                        button(("pal-item", idx), "", cx, move |app, _, cx| {
                            app.run_palette_entry(entry.clone(), cx);
                        })
                        .h(crate::room(30.))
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
            .w(crate::room(780.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                            .h(crate::room(30.))
                            .px_2()
                            .gap_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(
                                label(sha.chars().take(7).collect::<String>(), TEAL)
                                    .font_family(crate::code_font())
                                    .text_size(crate::tpx(12.))
                                    .w(crate::room(64.)),
                            )
                            .child(
                                label(selector.clone(), MUTED)
                                    .font_family(crate::code_font())
                                    .text_size(crate::tpx(11.))
                                    .w(crate::room(80.)),
                            )
                            .child(label(msg.clone(), TEXT).flex_1().min_w_0().truncate())
                            .child(outlined(
                                simple(("reflog-co", idx), "Checkout…", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Checkout commit", &sha_co);
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                            .child(outlined(
                                simple(("reflog-rst", idx), "Reset Here…", cx, move |app| {
                                    app.reflog_entries = None;
                                    app.dialog("Reset Mixed", &sha_reset);
                                })
                                .text_size(crate::tpx(11.)),
                                false,
                            ))
                    })),
            )
    }

    fn rebase_step_row(&self, idx: usize, cx: &Context<Self>) -> Div {
        let Some((step, count)) =
            self.interactive_rebase.as_ref().and_then(|state| Some((state.steps.get(idx)?, state.steps.len())))
        else {
            return gpui::div();
        };
        let action_color = match step.action {
            "pick" => GREEN,
            "reword" => TEAL,
            "squash" | "fixup" => 0xf0c674,
            "drop" => 0xfa9f99,
            _ => TEXT,
        };
        let is_reword = step.action == "reword";
        let row_h = crate::grow(REBASE_ROW_H) - 4.;
        let step_view = column()
            .bg(rgb(BACKGROUND))
            .rounded_sm()
            .child(
                row()
                    .h(px(row_h))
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
                        .w(crate::room(68.))
                        .justify_center()
                        .text_color(rgb(action_color)),
                        false,
                    ))
                    .child(
                        label(step.sha.chars().take(7).collect::<String>(), TEAL)
                            .font_family(crate::code_font())
                            .text_size(crate::tpx(12.))
                            .w(crate::room(64.)),
                    )
                    .child(label(step.subject.clone(), TEXT).flex_1().truncate())
                    .when(idx > 0, |r| {
                        r.child(simple(("ireb-up", idx), "↑", cx, move |app| {
                            if let Some(st) = &mut app.interactive_rebase {
                                if idx < st.steps.len() {
                                    st.steps.swap(idx, idx - 1);
                                    if app.editing == Some(Field::RebaseReword(idx)) {
                                        app.editing = Some(Field::RebaseReword(idx - 1));
                                    } else if app.editing == Some(Field::RebaseReword(idx - 1)) {
                                        app.editing = Some(Field::RebaseReword(idx));
                                    }
                                }
                            }
                        }))
                    })
                    .when(idx + 1 < count, |r| {
                        r.child(simple(("ireb-dn", idx), "↓", cx, move |app| {
                            if let Some(st) = &mut app.interactive_rebase {
                                if idx + 1 < st.steps.len() {
                                    st.steps.swap(idx, idx + 1);
                                    if app.editing == Some(Field::RebaseReword(idx)) {
                                        app.editing = Some(Field::RebaseReword(idx + 1));
                                    } else if app.editing == Some(Field::RebaseReword(idx + 1)) {
                                        app.editing = Some(Field::RebaseReword(idx));
                                    }
                                }
                            }
                        }))
                    }),
            )
            .when(is_reword, |col| {
                col.child(
                    row()
                        .h(crate::room(REBASE_ROW_H))
                        .px_2()
                        .pb_1()
                        .gap_2()
                        .child(
                            label("New subject:", MUTED)
                                .text_size(crate::tpx(11.))
                                .w(crate::room(84.)),
                        )
                        .child(
                            self.input_with_id(
                                ("ireb-reword-msg", idx),
                                Field::RebaseReword(idx),
                                "Replacement subject",
                                &step.new_message,
                                cx,
                            )
                            .flex_1(),
                        )
                        .child(
                            label("Any description is kept", MUTED)
                                .text_size(crate::tpx(11.)),
                        ),
                )
            });
        gpui::div().w_full().pb_1().child(step_view)
    }

    pub(crate) fn interactive_rebase_modal(&self, cx: &Context<Self>) -> Div {
        let Some(state) = &self.interactive_rebase else {
            return column();
        };
        let short_base: String = state.base.chars().take(7).collect();
        let count = state.steps.len();
        if self.rebase_list.item_count() != count {
            self.rebase_list.reset(count);
        }
        let rows = count + state.steps.iter().filter(|step| step.action == "reword").count();
        let entity = cx.entity();
        column()
            .w(crate::room(680.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                            format!("Interactive Rebase onto {short_base} ({})", crate::app::ai_merge_actions::count(count, "commit")),
                            TEXT,
                        )
                        .text_size(crate::tpx(17.))
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(simple("close-irebase", "×", cx, |app| {
                        app.interactive_rebase = None;
                        if matches!(app.editing, Some(Field::RebaseReword(_))) {
                            app.editing = None;
                        }
                    })),
            )
            .child(
                label(
                    "Click an action to cycle pick → reword → squash → fixup → drop, or reorder commits with ↑ / ↓.",
                    MUTED,
                )
                .text_size(crate::tpx(12.)),
            )
            .when(!state.merges.is_empty(), |modal| {
                modal.child(
                    label(git::merge_loss_warning(state.merges.lines().count()), 0xf2c97d)
                        .text_size(crate::tpx(12.))
                        .whitespace_normal(),
                )
            })
            .child(
                // Only the commits on screen are drawn: a branch can have thousands.
                gpui::list(self.rebase_list.clone(), move |index, _, cx| {
                    entity.update(cx, |app, cx| app.rebase_step_row(index, cx).into_any_element())
                })
                .w_full()
                // In a low window the list gets smaller, not the buttons below it.
                .flex_shrink()
                .h(px((rows as f32 * crate::grow(REBASE_ROW_H)).min(360.))),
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
                        if matches!(app.editing, Some(Field::RebaseReword(_))) {
                            app.editing = None;
                        }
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
            .w(crate::room(540.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                        .w(crate::room(156.))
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
                super::short_list("stats-contributors", contributors.len(), 30., 240., cx, |app, index, _| {
                        let (count, author) = &app.stats_contributors.as_ref().unwrap()[index];
                        row()
                            .h(crate::room(26.))
                            .px_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(author.clone(), TEXT).flex_1())
                            .child(label(crate::app::ai_merge_actions::count(*count, "commit"), GREEN).text_size(crate::tpx(12.)))
                    }),
            )
    }

    pub(crate) fn gitflow_modal(&self, cx: &Context<Self>) -> Div {
        let name = self.gitflow_name.trim().to_string();
        column()
            .w(crate::room(500.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                })
                .justify_center()
                .min_h(crate::room(30.)),
                false,
            ))
            .child(self.input(Field::GitFlowName, "Branch name (e.g. login-page or 1.2.0)", &self.gitflow_name, cx))
            .child(
                row().gap_2().children(
                    [
                        ("Start Feature", "feature", "feature/"),
                        ("Start Release", "release", "release/"),
                        ("Start Hotfix", "hotfix", "hotfix/"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (btn, kind_key, default_prefix))| {
                        let enabled = !name.is_empty();
                        let name_owned = name.to_string();
                        outlined(
                            simple(("gf-start", idx), btn, cx, move |app| {
                                if enabled && app.real() {
                                    if !app.repo.has_head {
                                        app.notice = "Create an initial commit before starting a Git Flow branch.".into();
                                        app.error = true;
                                        return;
                                    }
                                    app.gitflow_open = false;
                                    app.gitflow_name.clear();
                                    let cfg_prefix = git::run(
                                        &app.repo.root,
                                        &["config", "--local", "--get", &format!("gitflow.prefix.{kind_key}")],
                                    )
                                    .ok()
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| default_prefix.to_string());
                                    let full = format!("{cfg_prefix}{name_owned}");
                                    let cfg_base_key = if kind_key == "hotfix" {
                                        "gitflow.branch.master"
                                    } else {
                                        "gitflow.branch.develop"
                                    };
                                    let configured_base = git::run(
                                        &app.repo.root,
                                        &["config", "--local", "--get", cfg_base_key],
                                    )
                                    .ok()
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty() && app.repo.branches.iter().any(|b| b == s));
                                    let base = configured_base.or_else(|| {
                                        if kind_key == "hotfix" {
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
                                        }
                                    });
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
            .w(crate::room(440.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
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
                    })
                    .debug_selector(move || format!("lfs-cmd-{idx}"))
                    .justify_center()
                    .min_h(crate::room(30.)),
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
            ("Finish Bisect", &["bisect", "reset"]),
        ];
        // Only offer what Git accepts at this point.
        let items = items.into_iter().enumerate().filter(move |(idx, _)| (*idx > 0) == active);
        column()
            .w(crate::room(460.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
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
            .children(items.map(|(idx, (label_text, args))| {
                outlined(
                    simple(("bisect-cmd", idx), label_text, cx, move |app| {
                        app.bisect_open = false;
                        app.action(label_text, args);
                    })
                    .justify_center()
                    .min_h(crate::room(30.)),
                    false,
                )
            }))
    }

    pub(crate) fn git_config_modal(&self, cx: &Context<Self>) -> Div {
        let entries = self.git_config_entries.as_deref().unwrap_or_default();
        column()
            .w(crate::room(660.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
                            .w(crate::room(220.)),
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
                super::short_list("gitconfig-list", entries.len(), 30., 380., cx, |app, idx, cx| {
                        let (k, v) = &app.git_config_entries.as_ref().unwrap()[idx];
                        let key_unset = k.clone();
                        let val_unset = v.clone();
                        row()
                            .h(crate::room(26.))
                            .px_2()
                            .gap_2()
                            .border_b_1()
                            .border_color(rgb(0x2d323c))
                            .child(label(k.clone(), TEAL).w(crate::room(230.)).truncate())
                            .child(label(v.clone(), TEXT).flex_1().truncate())
                            .child(
                                simple(("unset-cfg", idx), "×", cx, move |app| {
                                    if !app.real() {
                                        return;
                                    }
                                    match git::unset_local_config_entry(
                                        &app.repo.root,
                                        &key_unset,
                                        &val_unset,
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
                    })
                    .font_family(crate::code_font())
                    .text_size(crate::tpx(12.)),
            )
    }


    pub(crate) fn grep_modal(&self, cx: &Context<Self>) -> Div {
        column()
            .w(crate::room(680.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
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
            .when_some(self.grep_rx.as_ref(), |modal, search| {
                modal.child(label(format!("Searching for “{}”…", search.query), MUTED).text_size(crate::tpx(11.)).truncate())
            })
            .when_some(self.grep_searched.as_ref().filter(|_| self.grep_rx.is_none()), |modal, query| {
                let found = match self.grep_results.len() {
                    0 => format!("No matches for “{query}”"),
                    1 => format!("1 match for “{query}”"),
                    crate::git::MAX_GREP_RESULTS => format!("Showing {} matches for “{query}”. There may be more.", self.grep_results.len()),
                    many => format!("{many} matches for “{query}”"),
                };
                modal.child(label(found, MUTED).text_size(crate::tpx(11.)).truncate())
            })
            .child(
                column()
                    .id("grep-results")
                    .max_h(px(370.))
                    .overflow_y_scroll()
                    .gap_1()
                    .font_family(crate::code_font())
                    .text_size(crate::tpx(12.))
                    .children(self.grep_results.iter().enumerate().map(|(idx, (path, line_no, snippet))| {
                        let (target, line_no) = (path.clone(), *line_no);
                        simple(("grep-hit", idx), "", cx, move |app| {
                            app.grep_open = false;
                            app.open_file_at(&target, line_no);
                        })
                        .h(crate::room(26.))
                        .px_2()
                        .gap_2()
                        .child(label(format!("{path}:{line_no}"), TEAL).w(crate::room(230.)).truncate())
                        .child(label(snippet.clone(), TEXT).flex_1().truncate())
                    })),
            )
    }

    pub(crate) fn doc_tab_view(&self, doc: crate::DocTab, win_w: f32, cx: &Context<Self>) -> Div {
        let page = match doc {
            crate::DocTab::GitLabMr => self.gitlab_mr_modal(cx),
            crate::DocTab::GitLabPipeline => self.gitlab_pipeline_modal(cx),
            crate::DocTab::GitLabIssue => self.gitlab_issue_modal(cx),
            crate::DocTab::AiResult => self.ai_result_view(win_w, cx),
        };
        row().flex_1().min_h_0().min_w_0().size_full().child(page)
    }

    fn ai_result_view(&self, win_w: f32, cx: &Context<Self>) -> Div {
        let Some(result) = self.ai_result_tab.as_ref() else {
            return column();
        };
        let title = result.title.clone();
        let text = result.text.clone();
        let copy_text = with_warning(&text, result.warning.as_deref());
        let window_title = title.clone();
        // The copy and the window need the warning too.
        let window_text = with_warning(&text, result.warning.as_deref());
        let width = super::ai_result_width(self.session.preferences.ai_result_width, win_w);
        let past = self.ai_past_answers.as_deref();
        let origin = result.origin(ai_answers::now());
        let edge = |id, left| self.v_resize_handle(id, ResizeTarget::AiResult(left), width, cx).h_auto();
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
                            )
                            .child(label(origin, MUTED).text_size(crate::tpx(12.)).flex_shrink_0()),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .child(outlined(
                                simple("ai-result-past", "Past Answers", cx, |app| {
                                    if app.ai_past_answers.take().is_none() {
                                        app.open_past_ai_answers();
                                    }
                                }),
                                past.is_some(),
                            ))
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
            .when_some(past, |page, answers| page.child(self.ai_past_answers_list(answers, width, cx)))
            .when(past.is_none(), |page| page
            .children(result.warning.clone().map(|warning| ai_warning("ai-result-warning", warning)))
            .child(
                column()
                    .id("ai-result-body")
                    .track_scroll(&self.ai_result_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        // Not `row()`: the edges stretch to the height of the text.
                        gpui::div()
                            .flex()
                            .w_full()
                            .min_h_full()
                            .flex_shrink_0()
                            .justify_center()
                            .child(edge("resize-ai-result-left", true))
                            .child(
                                column()
                                    .id("ai-result-column")
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .p_4()
                                    .bg(rgb(0x1c1e24))
                                    .child(review::render_answer(&text)),
                            )
                            .child(edge("resize-ai-result-right", false)),
                    ),
            )
            .when(result.talk, |page| page.child(self.ai_talk_bar(result, width, cx))))
    }

    fn ai_past_answers_list(&self, answers: &[ai_answers::AiAnswer], width: f32, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let open = self.ai_result_tab.as_ref().map(|answer| answer.id);
        let now = ai_answers::now();
        column()
            .id("ai-past-answers")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .child(
                column()
                    .w(px(width))
                    .flex_shrink_0()
                    .gap_2()
                    .child(label(
                        if answers.is_empty() {
                            "No answers are kept.".to_string()
                        } else {
                            format!("The last {} AI reviews, explanations and answers are kept on this computer.", ai_answers::MOST)
                        },
                        MUTED,
                    ))
                    .children(answers.iter().map(|answer| {
                        let (id, shown) = (answer.id, answer.clone());
                        row()
                            .w_full()
                            .gap_2()
                            .p_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if open == Some(id) { TEAL } else { BORDER }))
                            .child(
                                column()
                                    .id(("ai-past-answer", id as usize))
                                    .debug_selector(move || format!("ai-past-answer-{id}"))
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .child(label(answer.subject().to_owned(), TEXT).truncate())
                                    .child(
                                        label(format!("{} · {}", answer.title, answer.origin(now)), MUTED)
                                            .text_size(crate::tpx(12.))
                                            .truncate(),
                                    )
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.show_ai_answer(Some(shown.clone()));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button(("ai-past-delete", id as usize), "", cx, move |app, window, cx| {
                                    app.delete_ai_answer(id, window, cx);
                                    cx.notify();
                                })
                                    .debug_selector(move || format!("ai-past-delete-{id}"))
                                    .child(crate::icons::icon("icons/trash.svg", 13., MUTED)),
                            )
                    })),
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
                    .w(crate::room(640.))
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
                            .children(state.warning.clone().map(|warning| ai_warning("ai-compose-warning", warning)))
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
                                                    .flex_1()
                                                    .min_w_0(),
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
                                                    .h(crate::room(22.))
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
                                                    .font_family(crate::code_font())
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
                                .h(crate::room(28.)),
                                false,
                            ))
                            .when(state.can_apply, |r| {
                                r.child(
                                    simple("ai-compose-apply", apply_label, cx, |app| {
                                        app.apply_ai_compose();
                                    })
                                    .px_3()
                                    .h(crate::room(28.))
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

    pub(crate) fn actions_modal(&self, cx: &Context<Self>) -> Div {
        // Each entry is the name of the action and the text of its button.
        type Group = (&'static str, &'static [(&'static str, &'static str)]);
        let left: [Group; 2] = [
            ("REPOSITORY", &[
                ("Open repository", "Open…"),
                ("Clone repository", "Clone…"),
                ("Initialize repository", "Initialize…"),
                ("Refresh", "Refresh"),
                ("Repository statistics", "Statistics"),
                ("View reflog", "Reflog"),
                ("Git config", "Git config"),
            ]),
            ("ADD", &[
                ("Create tag", "Tag…"),
                ("Add remote", "Remote…"),
                ("Add worktree", "Worktree…"),
            ]),
        ];
        let right: [Group; 2] = [
            ("CHANGES", &[
                ("Fetch", "Fetch all"),
                ("Merge branch", "Merge a branch…"),
                ("Resolve conflicts", "Resolve conflicts"),
                ("Apply patch", "Apply a patch…"),
                ("Force push (with lease)", "Force push (with lease)…"),
            ]),
            ("GIT TOOLS", &[
                ("Git Flow", "Git Flow"),
                ("Git LFS", "Git LFS"),
                ("Git Bisect", "Git Bisect"),
            ]),
        ];
        let conflicted = self.repo.has_conflicts();
        let entry = |name: &'static str, text: &'static str| {
            simple(name, text, cx, move |app| {
                app.actions_open = false;
                match name {
                    "Open repository" => app.pick_open(),
                    "Initialize repository" => app.pick_init(),
                    "Resolve conflicts" => app.resolve(),
                    "Apply patch" => app.pick_apply_patch(),
                    "Git config" => app.open_git_config(),
                    "Git Flow" => {
                        app.gitflow_open = true;
                        app.gitflow_name.clear();
                    }
                    "Git LFS" => app.lfs_open = true,
                    "Git Bisect" => app.bisect_open = true,
                    "View reflog" => app.open_reflog(),
                    "Repository statistics" => app.open_repo_stats(),
                    "Fetch" => {
                        let args = PullMode::FetchAll.args(app.session.preferences.auto_prune);
                        app.action("Fetch", &args);
                    }
                    "Force push (with lease)" => app.push_branch(&app.repo.branch.clone(), true),
                    "Refresh" => app.refresh_workspace(),
                    _ => app.dialog(name, ""),
                }
            })
        };
        let side = |groups: [Group; 2]| {
            column().flex_1().min_w_0().gap_3().children(groups.into_iter().map(|(title, entries)| {
                column()
                    .gap_0p5()
                    .child(label(title, MUTED).px_2().text_size(crate::tpx(11.)))
                    .children(
                        entries
                            .iter()
                            .filter(|(name, _)| conflicted || *name != "Resolve conflicts")
                            .map(|&(name, text)| entry(name, text)),
                    )
            }))
        };
        column()
            .w(crate::room(460.))
            .max_w(gpui::relative(0.96))
            .max_h(gpui::relative(0.96))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label("Repository Actions", TEXT).text_size(crate::tpx(18.)))
                    .child(spacer())
                    .child(simple("close-actions", "×", cx, |app| app.actions_open = false)),
            )
            .child(row().items_start().gap_4().child(side(left)).child(side(right)))
    }
}
