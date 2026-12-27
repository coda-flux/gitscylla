use super::*;

/// AI actions look the same in every menu.
fn menu_text(text: &str) -> u32 {
    if text.starts_with('✦') { AI } else { TEXT }
}

fn destructive_ref_action(name: &str) -> bool {
    matches!(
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
    )
}

fn ref_context_display_label(command: &str, target: &str, current: &str) -> String {
    match command {
        "Checkout branch" | "Checkout remote branch" => format!("Checkout {target}"),
        "Create branch here" | "Create branch from tag" => format!("Create branch at {target}"),
        "Push" => format!("Push {target}"),
        "Force push (with lease)" => format!("Force push {target} (with lease)"),
        "Compare against current branch" => format!("Compare {target} against {current}"),
        "Fast-forward current branch" => format!("Fast-forward {current} to {target}"),
        "Merge branch" | "Merge remote branch" => format!("Merge {target} into {current}"),
        "Rebase onto branch" | "Rebase onto remote branch" => {
            format!("Rebase {current} onto {target}")
        }
        "Interactive rebase onto branch" | "Interactive rebase onto remote branch" => {
            format!("Interactive rebase {current} onto {target}")
        }
        "Rename branch" => format!("Rename {target}…"),
        "Delete branch" | "Delete remote branch" => format!("Delete {target}"),
        "Force delete branch" => format!("Force delete {target}"),
        "Checkout tag" => format!("Checkout {target} (detached HEAD)"),
        "Push tag" => format!("Push tag {target}"),
        "Delete tag" => format!("Delete local tag {target}"),
        "Delete tag from remote" => format!("Delete {target} from remote"),
        "Explain stash" => format!("✦ Explain {target}"),
        "Review staged changes" => "✦ Review staged changes".into(),
        "Compose commits" => "✦ Compose commits".into(),
        "Set Upstream" => "Set upstream".into(),
        "Apply stash" => format!("Apply {target} to working tree"),
        "Pop stash" => format!("Pop {target} to working tree"),
        "Drop stash" => format!("Drop {target}"),
        other => other.to_string(),
    }
}

impl App {
    pub(crate) fn ref_context_menu(
        &self,
        menu: &RefContextMenu,
        cx: &Context<Self>,
    ) -> Div {
        let kind = menu.kind;
        let value = menu.value.clone();
        let is_soloed = self.solo_branch.as_ref().is_some_and(|(b, _)| b == &value);
        let is_pinned = self.pinned_branch.as_ref().is_some_and(|(b, _)| b == &value);
        let is_hidden = self.hidden_branches.contains_key(&value);
        let solo_label = if is_soloed { "Stop soloing" } else { "Solo branch" };
        let pin_label = if is_pinned {
            "Unpin branch from left"
        } else {
            "Pin branch to left"
        };
        let hide_label = if is_hidden { "Unhide branch" } else { "Hide branch" };
        let already_maximized =
            self.sidebar_sections.len() == 1 && self.sidebar_sections.contains(value.as_str());
        let tree = self.repo.worktrees.iter().find(|tree| kind == "Worktree actions" && tree.path == value).cloned();
        let mut commands: Vec<&str> = match kind {
            "Branch actions" => vec![
                "Checkout branch",
                "-",
                "Merge branch",
                "Fast-forward current branch",
                "Rebase onto branch",
                "Interactive rebase onto branch",
                "Compare against current branch",
                "-",
                "Push",
                "Force push (with lease)",
                "Set Upstream",
                "Set upstream & push",
                "Unset upstream",
                "-",
                "Create branch here",
                "Create worktree from branch",
                "Rename branch",
                "Copy branch name",
                "-",
                pin_label,
                solo_label,
                hide_label,
                "-",
                "Delete branch",
                "Force delete branch",
            ],
            "Remote branch actions" => vec![
                "Checkout remote branch",
                "-",
                "Merge remote branch",
                "Rebase onto remote branch",
                "Interactive rebase onto remote branch",
                "Compare against current branch",
                "-",
                "Create branch here",
                "Create worktree from branch",
                "Copy branch name",
                "Copy link to branch on remote",
                "-",
                pin_label,
                solo_label,
                hide_label,
                "-",
                "Fetch remote",
                "View remote in browser",
                "Edit remote URL",
                "-",
                "Delete remote branch",
                "Remove remote",
            ],
            "Remote actions" => vec![
                "Fetch remote",
                "Prune remote",
                "-",
                "View remote in browser",
                "Edit remote URL",
                "-",
                "Remove remote",
            ],
            "Tag actions" => vec![
                "Checkout tag",
                "Compare against current branch",
                "Create branch from tag",
                "Create worktree from tag",
                "-",
                "Push tag",
                "Copy tag name",
                "Copy link to tag on remote",
                "-",
                "Delete tag",
                "Delete tag from remote",
            ],
            "Stash actions" => vec![
                "Explain stash",
                "-",
                "Inspect stash",
                "Apply stash",
                "Pop stash",
                "Create branch from stash",
                "Edit stash message",
                "-",
                "Drop stash",
            ],
            "Worktree actions" => vec![
                "Open worktree",
                "-",
                crate::platform::REVEAL_LABEL,
                "Copy worktree path",
                "-",
                if tree.as_ref().is_some_and(|tree| tree.locked.is_some()) { "Unlock worktree" } else { "Lock worktree" },
                "Remove worktree",
            ],
            "Submodule actions" => vec![
                "Open submodule",
                "Update submodule",
                "Sync submodule",
            ],
            "WIP actions" => vec![
                "Review staged changes",
                "Compose commits",
                "-",
                "Stage all changes",
                "Unstage all changes",
                "-",
                "Stash all changes",
                "Create patch from uncommitted changes",
                "-",
                "Discard all changes",
            ],
            "Local section actions" => vec![
                "Create branch",
                "Clean up branches",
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
                "Clean up missing worktrees",
                "Maximize this section",
            ],
            _ => vec![],
        };
        let current = if self.repo.branch.is_empty() {
            "HEAD"
        } else {
            self.repo.branch.as_str()
        };
        if let Some(tree) = &tree {
            let here = tree.path == self.repo.root;
            commands.retain(|&command| match command {
                "Open worktree" => !here && !tree.bare && !tree.missing,
                command if command == crate::platform::REVEAL_LABEL => !tree.missing,
                "Remove worktree" | "Lock worktree" => !tree.main,
                _ => true,
            });
        }
        if kind == "Branch actions" && self.worktree_using(&value).is_some_and(|tree| !tree.missing) {
            if let Some(item) = commands.iter_mut().find(|command| **command == "Create worktree from branch") {
                *item = "Open worktree with this branch";
            }
        }
        if !self.repo.worktrees.iter().any(|tree| tree.missing && tree.locked.is_none()) {
            commands.retain(|&command| command != "Clean up missing worktrees");
        }
        let is_current_local = kind == "Branch actions" && value == current;
        if already_maximized {
            commands.retain(|&c| c != "Maximize this section");
        }
        if kind == "WIP actions" && !self.repo.files.iter().any(git::File::is_staged) {
            commands.retain(|&c| !matches!(c, "Review staged changes" | "Compose commits"));
        }
        if is_current_local {
            commands.retain(|&c| {
                !matches!(
                    c,
                    "Checkout branch"
                        | "Compare against current branch"
                        | "Fast-forward current branch"
                        | "Merge branch"
                        | "Rebase onto branch"
                        | "Interactive rebase onto branch"
                        | "Delete branch"
                        | "Force delete branch"
                )
            });
        }
        let mut col = column()
            .w(crate::room(276.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_1p5()
            .child(
                label(
                    if is_current_local {
                        format!("{value} (current)")
                    } else {
                        value.clone()
                    },
                    MUTED,
                )
                .px_3()
                .py_1()
                .text_size(crate::tpx(11.))
                .truncate(),
            )
            .child(gpui::div().h(px(1.)).my_1().mx_2().bg(rgb(0x343a46)));
        // Leaving items out must not leave a line at the top or two in a row.
        let mut after_item = false;
        for (idx, &name) in commands.iter().enumerate() {
            if name == "-" {
                if std::mem::take(&mut after_item) {
                    col = col.child(gpui::div().h(px(1.)).flex_shrink_0().my_1().mx_2().bg(rgb(0x343a46)));
                }
                continue;
            }
            after_item = true;
            let val = value.clone();
            let display_label = ref_context_display_label(name, &value, current);
            let color = if destructive_ref_action(name) { DANGER } else { menu_text(&display_label) };
            col = col.child(
                button(("rctx-item", idx), display_label, cx, move |app, _, cx| {
                    app.ref_menu = None;
                    match name {
                        "Checkout branch" => app.action("Checkout", &["switch", "--", &val]),
                        "Create branch here" => {
                            app.dialog("Create branch at commit", "");
                            if let Some(d) = &mut app.dialog {
                                d.extra = Self::branch_ref(&val, kind == "Remote branch actions");
                            }
                        }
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
                        "Force push (with lease)" => {
                            app.push_branch(&val, true);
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
                        "Pin branch to left" | "Unpin branch from left" => {
                            app.toggle_pin_branch(&val, kind == "Remote branch actions");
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
                            app.rebase_onto(&format!("refs/heads/{val}"))
                        }
                        "Interactive rebase onto branch" => app.open_interactive_rebase(&format!("refs/heads/{val}")),
                        "Create worktree from branch" => {
                            app.open_worktree_form(&Self::branch_ref(&val, kind == "Remote branch actions"))
                        }
                        "Delete branch" => app.dialog("Delete branch", &val),
                        "Force delete branch" => {
                            app.dialog("Force delete branch", &val)
                        }
                        "Checkout remote branch" => {
                            app.checkout_remote_branch(&val);
                        }
                        "Merge remote branch" => app.confirm_remote_merge(&val),
                        "Rebase onto remote branch" => {
                            app.rebase_onto(&format!("refs/remotes/{val}"))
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
                                        if let Err(err) = crate::platform::open_url(&url) {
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
                        "Copy link to tag on remote" => {
                            if app.remote_names().is_empty() {
                                app.notice = "Add a remote before copying a tag link.".into();
                                app.error = true;
                                return;
                            }
                            let remote = app.primary_remote();
                            let raw = git::remote_url(&app.repo.root, &remote);
                            match git::tag_remote_url(&raw, &val) {
                                Some(link) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(link));
                                    app.notice = format!("Copied tag link for {val}");
                                    app.error = false;
                                }
                                None => {
                                    app.notice = format!("Could not build web link for remote {remote}");
                                    app.error = true;
                                }
                            }
                        }
                        "Push tag" => {
                            if app.remote_names().is_empty() {
                                app.notice = "Add a remote before pushing tags.".into();
                                app.error = true;
                                return;
                            }
                            let remote = app.primary_remote();
                            let tag_ref = format!("refs/tags/{val}");
                            app.action("Push tag", &["push", "--", &remote, &tag_ref]);
                        }
                        "Delete tag" => app.dialog("Delete tag", &val),
                        "Delete tag from remote" => {
                            if app.remote_names().is_empty() {
                                app.notice = "Add a remote before deleting remote tags.".into();
                                app.error = true;
                                return;
                            }
                            let remote = app.primary_remote();
                            app.dialog("Delete tag from remote", &val);
                            if let Some(dialog) = &mut app.dialog {
                                dialog.extra = remote;
                            }
                        }
                        "Explain stash" => {
                            app.select_stash(&val);
                            app.explain_stash_ai(cx);
                        }
                        "Review staged changes" => app.review_staged_ai(None, cx),
                        "Compose commits" => app.compose_commits_ai(cx),
                        "Inspect stash" => app.select_stash(&val),
                        "Apply stash" => app.action("Apply stash", &["stash", "apply", &val]),
                        "Pop stash" => app.dialog("Pop stash", &val),
                        "Create branch from stash" => {
                            app.dialog("Create branch from stash", "");
                            if let Some(d) = &mut app.dialog {
                                d.extra = val.clone();
                            }
                        }
                        "Edit stash message" => {
                            let current = app
                                .repo
                                .stashes
                                .iter()
                                .find(|s| s.starts_with(&val))
                                .and_then(|s| s.split_once(": "))
                                .map(|(_, msg)| msg.trim().to_string())
                                .unwrap_or_default();
                            app.dialog("Edit stash message", &current);
                            if let Some(d) = &mut app.dialog {
                                d.extra = val.clone();
                            }
                        }
                        "Create worktree from tag" => app.open_worktree_form(&format!("refs/tags/{val}")),
                        "Open worktree with this branch" => {
                            if let Some(path) = app.worktree_using(&val).map(|tree| tree.path.clone()) {
                                app.open_worktree(&path);
                            }
                        }
                        "Open worktree" => app.open_worktree(&val),
                        "Lock worktree" => app.action(name, &["worktree", "lock", "--", &val]),
                        "Unlock worktree" => app.action(name, &["worktree", "unlock", "--", &val]),
                        "Copy worktree path" => {
                            cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                            app.notice = "Path copied".into();
                            app.error = false;
                        }
                        crate::platform::REVEAL_LABEL => {
                            #[cfg(target_os = "macos")]
                            cx.reveal_path(std::path::Path::new(&val));
                            #[cfg(not(target_os = "macos"))]
                            if let Err(err) = crate::platform::reveal_in_file_manager(std::path::Path::new(&val)) {
                                app.notice = format!("Could not show the folder: {err}");
                                app.error = true;
                            }
                        }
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
                        "Clean up branches" => app.open_branch_cleanup(),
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
                        "Pop latest stash" => app.dialog("Pop stash", "stash@{0}"),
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
                .debug_selector(|| format!("menu:{name}")) // Only used by tests.
                .h(crate::room(26.))
                .px_3()
                .text_size(crate::tpx(12.5))
                .flex_shrink_0()
                .text_color(rgb(color)),
            );
        }
        col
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
        let parent_dir = (!is_dir)
            .then(|| {
                path.rsplit_once('/')
                    .map(|(d, _)| d.to_string())
                    .filter(|d| !d.is_empty())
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
            let color = menu_text(&text);
            button(btn_id, text, cx, move |app, window, cx| {
                app.file_menu = None;
                run(app, window, cx);
            })
            .h(crate::room(26.))
            .px_3()
            .text_size(crate::tpx(12.5))
            .flex_shrink_0()
            .text_color(rgb(color))
        }
        let p_diff = path.clone();
        let p_edit = path.clone();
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
            .w(crate::room(270.))
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_2()
            .when(is_wip && staged && self.real(), |col| {
                let path = path.clone();
                col.child(f_item(
                    "fctx-review-staged",
                    "✦ Review staged changes to this file".into(),
                    cx,
                    move |app, _, cx| app.review_staged_ai(Some(path.clone()), cx),
                ))
                .child(sep())
            })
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
                let editable = self.real() && git::is_editable_file(&self.repo.root, &path);
                col.when(allow_wip_file_actions && editable, |col| {
                    col.child(f_item("fctx-edit", "Edit File".into(), cx, move |app, _, _| {
                        app.open_file_editor(p_edit.clone());
                    }))
                })
                .child(f_item("fctx-view", "Open File View".into(), cx, move |app, _, _| {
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
            .when_some(commit_sha, |col, sha| {
                col.child(sep()).child(f_item(
                    "fctx-restore",
                    "Restore file from commit".into(),
                    cx,
                    move |app, _, _| {
                        app.restore_dialog(&p_restore, sha.clone(), None);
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
                                    if !untracked && !is_dir {
                                        app.apply_confirmation_preference("tracked");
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
            .child(f_item("fctx-reveal", crate::platform::REVEAL_LABEL.into(), cx, move |app, _, cx| {
                let full =
                    std::path::Path::new(&app.repo.root).join(p_reveal.trim_end_matches('/'));
                #[cfg(target_os = "macos")]
                cx.reveal_path(&full);
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = cx;
                    if let Err(err) = crate::platform::reveal_in_file_manager(&full) {
                        app.notice = format!("Could not reveal file: {err}");
                        app.error = true;
                    }
                }
            }))
            .when(!is_dir, |col| {
                let p_ed = path.clone();
                col.child(f_item("fctx-editor", "Open in External Editor".into(), cx, move |app, _, _| {
                    let full = std::path::Path::new(&app.repo.root).join(&p_ed);
                    if let Err(err) = crate::platform::open_in_editor(
                        &full,
                        &app.session.preferences.external_editor,
                    ) {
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
                            "Ignore Directory (.gitignore)".into()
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
                    .when_some(parent_dir, |col, dir| {
                        let dir_with_slash = format!("{dir}/");
                        let pattern = git::literal_ignore_pattern(&dir_with_slash);
                        let short_dir = if dir.len() > 24 {
                            let start = dir.floor_char_boundary(dir.len() - 23);
                            format!("…{}", &dir[start..])
                        } else {
                            dir.clone()
                        };
                        col.child(f_item(
                            "fctx-ign-dir",
                            format!("Ignore Directory ({short_dir}/)"),
                            cx,
                            move |app, _, _| {
                                match git::append_gitignore(&app.repo.root, &pattern) {
                                    Ok(_) => app.action("Ignore directory", &[]),
                                    Err(err) => {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                }
                            },
                        ))
                    })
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
                .flex_shrink_0()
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
            .h(crate::room(26.))
            .px_3()
            .overflow_hidden()
            .text_size(crate::tpx(12.5))
            .text_color(rgb(TEXT))
            .flex_shrink_0()
            .child(label(text.clone(), menu_text(&text)).flex_1().min_w_0().truncate())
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
        let has_parent = first_parent.is_some();

        column()
            .w(crate::room(296.))
            .overflow_hidden()
            .bg(rgb(0x22262e))
            .border_1()
            .border_color(rgb(0x3f4656))
            .rounded_lg()
            .shadow_lg()
            .py_2()
            // The same AI actions, in the same order, as the buttons in the commit details.
            .when(self.real(), |col| {
                let index = menu.commit_index;
                col.child(ctx_item("ctx-explain-commit", "✦ Explain commit".into(), cx, move |app, _, cx| {
                    app.select_commit(index);
                    app.explain_commit_ai(cx);
                }))
                .child(ctx_item("ctx-review-commit", "✦ Review commit".into(), cx, move |app, _, cx| {
                    app.review_commit_ai(index, cx);
                }))
                .child(ctx_item("ctx-recompose-commit", "✦ Recompose commit".into(), cx, move |app, _, cx| {
                    app.select_commit(index);
                    app.recompose_commit_ai(cx);
                }))
                .child(sep())
            })
            .child(ctx_item(
                "ctx-checkout",
                "Checkout this commit (detached HEAD)".into(),
                cx,
                move |app, _, _| {
                    app.dialog("Checkout commit", &id_co);
                },
            ))
            .child(ctx_item("ctx-branch", "Create branch from this commit".into(), cx, move |app, _, _| {
                app.dialog("Create branch at commit", "");
                if let Some(d) = &mut app.dialog {
                    d.extra = id_br.clone();
                }
            }))
            .child(ctx_item(
                "ctx-worktree",
                "Create worktree from this commit".into(),
                cx,
                move |app, _, _| {
                    app.open_worktree_form(&id_wt);
                },
            ))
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
            .child(sep())
            .when(
                self.real()
                    && commit.refs.split(',').any(|r| {
                        let t = r.trim();
                        t == "HEAD" || t.starts_with("HEAD -> ")
                    }),
                |col| {
                    col.child(ctx_item(
                        "ctx-edit-msg",
                        "Edit commit message".into(),
                        cx,
                        |app, _, _| {
                            app.working_tree();
                            if app.draft_before_amend.is_none() {
                                app.toggle_amend();
                            }
                            if app.draft_before_amend.is_some() {
                                app.editing = Some(Field::Summary);
                                app.cursor = app.summary.len();
                                app.selection_anchor = app.cursor;
                            }
                        },
                    ))
                },
            )
            .child(ctx_item(
                "ctx-cherry",
                format!("Cherry-pick commit onto {branch}"),
                cx,
                move |app, _, _| {
                    app.dialog("Cherry-pick commit", &id_cp);
                },
            ))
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
                format!("Interactive rebase {branch} from here"),
                cx,
                move |app, _, _| {
                    app.open_interactive_rebase(&id_ir);
                },
            ))
            .child(ctx_item(
                "ctx-revert",
                format!("Revert commit on {branch}"),
                cx,
                move |app, _, _| {
                    app.dialog("Revert commit", &id_rv);
                },
            ))
            .child(
                simple("ctx-reset-toggle", "", cx, |app| {
                    if let Some(m) = &mut app.commit_menu {
                        m.reset_submenu = !m.reset_submenu;
                    }
                })
                .h(crate::room(26.))
                .px_3()
                .overflow_hidden()
                .text_size(crate::tpx(12.5))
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
            .child(sep())
            .child(ctx_item(
                "ctx-cmp-wd",
                "Compare commit against working directory".into(),
                cx,
                move |app, _, _| {
                    app.compare_commit_with_working_dir(&id_wd);
                },
            ))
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
            .child(ctx_item("ctx-copy-sha", "Copy commit SHA".into(), cx, move |app, _, cx| {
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
            .child({
                let patch_idx = menu.commit_index;
                ctx_item("ctx-patch", "Create patch from commit".into(), cx, move |app, _, cx| {
                    app.select_commit(patch_idx);
                    app.save_commit_patch(cx);
                })
            })
            .child({
                let zip_idx = menu.commit_index;
                ctx_item("ctx-zip", "Export snapshot as zip".into(), cx, move |app, _, cx| {
                    app.select_commit(zip_idx);
                    app.save_commit_archive(cx);
                })
            })
            .when(has_parent, |col| {
                col.child(sep()).child(
                    button("ctx-drop", "", cx, move |app, _, _| {
                        app.commit_menu = None;
                        app.dialog("Drop commit", &id_drop);
                    })
                    .h(crate::room(26.))
                    .px_3()
                    .overflow_hidden()
                    .text_size(crate::tpx(12.5))
                    .child(label("Drop commit", 0xe87b7b).flex_1().min_w_0().truncate()),
                )
            })
    }

    pub(crate) fn tab_hover_tooltip(&self, target: &crate::HoveredTab) -> Div {
        let card = column()
            .w(crate::room(292.))
            .bg(rgb(0x1f242d))
            .border_1()
            .border_color(rgb(0x414a5c))
            .rounded_md()
            .shadow_lg()
            .px_3()
            .py_2p5()
            .gap_1p5();
        match target {
            crate::HoveredTab::RepositoryManagement => card
                .child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/folder.svg", 13., TEAL))
                        .child(label("Repository Management", TEXT).text_size(crate::tpx(13.))),
                )
                .child(
                    label(
                        "Browse open, favorite, and recent repositories",
                        MUTED,
                    )
                    .text_size(crate::tpx(11.5)),
                ),
            crate::HoveredTab::Launchpad => {
                let count = self.launchpad_open_count();
                card.child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/cloud.svg", 13., TEAL))
                        .child(label("Launchpad", TEXT).text_size(crate::tpx(13.))),
                )
                .child(
                    label(
                        if count > 0 {
                            format!("{count} open {} and issues", self.requests_label().to_lowercase())
                        } else {
                            format!("View open {} and issues", self.requests_label().to_lowercase())
                        },
                        MUTED,
                    )
                    .text_size(crate::tpx(11.5)),
                )
            }
            crate::HoveredTab::NewTab => card
                .child(label("New Tab", TEXT).text_size(crate::tpx(13.)))
                .child(
                    label("Open Repository Management (⌘T)", MUTED).text_size(crate::tpx(11.5)),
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
                    "ask-ai" => (
                        "Ask About This Codebase".into(),
                        "The AI searches and reads the files to answer your question (⌘⇧A)".into(),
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
                    "minimap" => (
                        if self.session.preferences.show_minimap {
                            "Minimap: On".into()
                        } else {
                            "Minimap: Off".into()
                        },
                        "Show code overview minimap in Diff, File, and Blame views".into(),
                    ),
                    "discard-all" => ("Discard All Changes…".into(), "Shows what will be lost before anything is removed".into()),
                    "status-git-console" => ("Git Console".into(), "See the Git commands GitScylla runs".into()),
                    "status-ai-log" => ("AI Log".into(), "See what was sent to the AI, its thinking and its replies".into()),
                    "status-activity" => ("Activity Log".into(), "See what was done in this session".into()),
                    "status-ui-tuner" => ("Fonts & Sizes".into(), "Change fonts, text sizes and row heights".into()),
                    "status-shortcuts" => ("Keyboard Shortcuts".into(), "Show every shortcut".into()),
                    "status-zoom" => ("Reset Zoom".into(), "Return to 100% (⌘0)".into()),
                    _ => ((*id).to_string(), String::new()),
                };
                column()
                    .max_w(crate::room(300.))
                    .bg(rgb(0x1f242d))
                    .border_1()
                    .border_color(rgb(0x414a5c))
                    .rounded_md()
                    .shadow_lg()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .child(label(title, TEXT).text_size(crate::tpx(12.5)).truncate())
                    .when(!detail.is_empty(), |c| {
                        c.child(label(detail, MUTED).text_size(crate::tpx(11.)).truncate())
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
                    (self.repo.branch.clone(), Some(self.repo.change_count()))
                } else if let Some(sum) = self.repo_summaries.get(path) {
                    (sum.branch.clone(), Some(sum.wip_count))
                } else {
                    ("…".into(), None)
                };
                let status_text = match wip_count {
                    None if self.is_checking_summary(path) => "Checking…".to_string(),
                    None => "Folder not found".to_string(),
                    Some(0) => "Working tree clean".to_string(),
                    Some(1) => "1 uncommitted change".to_string(),
                    Some(n) => format!("{n} uncommitted changes"),
                };
                card.child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/branch.svg", 13., TEAL))
                        .child(
                            label(repo_name, TEXT)
                                .text_size(crate::tpx(13.))
                                .flex_1()
                                .truncate(),
                        )
                        .when(is_fav, |r| {
                            r.child(label("★", 0xe0b25c).text_size(crate::tpx(12.)))
                        }),
                )
                .child(
                    row()
                        .gap_1p5()
                        .child(icons::icon("icons/folder.svg", 12., MUTED))
                        .child(
                            label(display_path, MUTED)
                                .text_size(crate::tpx(11.5))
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
                                        .text_size(crate::tpx(11.))
                                        .whitespace_nowrap(),
                                ),
                        )
                        .child(
                            label(
                                status_text,
                                if wip_count > Some(0) { GREEN } else { MUTED },
                            )
                            .text_size(crate::tpx(11.))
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
            .h(crate::room(26.))
            .px_3()
            .text_size(crate::tpx(12.5))
            .text_color(rgb(TEXT))
        }
        let p_close = path.clone();
        let p_others = path.clone();
        let p_right = path.clone();
        let p_fav = path.clone();
        let p_reveal = path.clone();
        let p_copy = path.clone();
        column()
            .w(crate::room(236.))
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
                    .text_size(crate::tpx(11.))
                    .truncate(),
            )
            .child(sep())
            .child(t_item("tctx-close", "Close Tab".into(), cx, move |app, window, cx| {
                app.close_repo_tab(&p_close, window, cx);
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
                crate::platform::REVEAL_LABEL.into(),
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

}

#[cfg(test)]
mod tests {
    use super::ref_context_display_label;

    #[test]
    fn ref_context_labels_state_merge_and_rebase_direction_explicitly() {
        assert_eq!(
            ref_context_display_label("Merge branch", "feature/ui", "main"),
            "Merge feature/ui into main"
        );
        assert_eq!(
            ref_context_display_label("Merge remote branch", "origin/dev", "main"),
            "Merge origin/dev into main"
        );
        assert_eq!(
            ref_context_display_label("Fast-forward current branch", "feature/ui", "main"),
            "Fast-forward main to feature/ui"
        );
        assert_eq!(
            ref_context_display_label("Rebase onto branch", "develop", "feature/ui"),
            "Rebase feature/ui onto develop"
        );
        assert_eq!(
            ref_context_display_label("Interactive rebase onto remote branch", "origin/main", "feature/ui"),
            "Interactive rebase feature/ui onto origin/main"
        );
    }
}
