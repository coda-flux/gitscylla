//! Commit, amend, dialog confirmation, and stash preview actions on `App`.

use crate::*;

impl App {
    pub(crate) fn toggle_amend(&mut self) {
        if !self.real() || !self.repo.has_head || self.busy() {
            return;
        }
        if self.draft_before_amend.is_some() {
            self.cancel_amend();
            return;
        }
        if self.repo.pending_operation.is_some() {
            self.notice = "Finish or abort the Git operation in progress first.".into();
            self.error = true;
            return;
        }
        let branch = git::current_branch(&self.repo.root);
        match git::run(
            &self.repo.root,
            &[
                "show",
                "-s",
                "--no-notes",
                "--no-show-signature",
                "--format=%H%x00%s%x00%b",
                "HEAD",
                "--",
            ],
        ) {
            Ok(message) => {
                let mut parts = message.splitn(3, '\0');
                if let (Some(head), Some(summary), Some(description)) =
                    (parts.next(), parts.next(), parts.next())
                {
                    self.draft_before_amend = Some(AmendDraft {
                        summary: std::mem::replace(&mut self.summary, summary.into()),
                        description: std::mem::replace(
                            &mut self.description,
                            description.trim_end_matches('\n').into(),
                        ),
                        target: (branch, Some(head.to_owned())),
                    });
                }
            }
            Err(error) => {
                self.notice = error;
                self.error = true;
            }
        }
    }

    pub(crate) fn cancel_amend(&mut self) {
        if let Some(draft) = self.draft_before_amend.take() {
            self.summary = draft.summary;
            self.description = draft.description;
        }
    }

    pub(crate) fn commit_and_push(&mut self) {
        if !self.can_commit() {
            return;
        }
        self.push_after_commit = true;
        self.commit();
    }

    pub(crate) fn active_missing_hooks_warning(&self) -> Option<&git::MissingHooksWarning> {
        if !self.real()
            || self.commit_no_verify
            || self.hooks_warning_dismissed.contains(&self.repo.root)
        {
            return None;
        }
        self.repo.missing_hooks_warning.as_ref()
    }

    pub(crate) fn commit(&mut self) {
        if !self.can_commit() {
            return;
        }
        if let Some(warn) = self.active_missing_hooks_warning().cloned() {
            let prompt = format!(
                "{}\n\nRecommended: run `{}` in the terminal before committing.\n\nDo you want to commit anyway?",
                warn.detail, warn.install_hint
            );
            self.dialog("Commit without Git hooks", &prompt);
            return;
        }
        self.execute_commit();
    }

    pub(crate) fn execute_commit(&mut self) {
        if !self.can_commit() {
            return;
        }
        let message = if self.description.trim().is_empty() {
            self.summary.clone()
        } else {
            format!("{}\n\n{}", self.summary, self.description)
        };
        let mut args = vec!["commit"];
        if self.draft_before_amend.is_some() {
            args.push("--amend");
        }
        if self.commit_no_verify {
            args.push("--no-verify");
        }
        if self.commit_signoff {
            args.push("--signoff");
        }
        if self.commit_no_gpg_sign {
            args.push("--no-gpg-sign");
        }
        args.extend(["-m", &message]);
        self.committing = Some((self.summary.clone(), self.description.clone()));
        self.action("Commit", &args);
    }
    pub(crate) fn confirm_dialog(&mut self) {
        if self.dialog.as_ref().is_some_and(|dialog| dialog.kind == "Quit while Git is working") {
            self.dialog = None;
            self.quit = app::file_editor::Quit::Agreed;
            return;
        }
        if self.busy() {
            return;
        }
        self.sync_worktree_form();
        let Some(d) = self.dialog.take() else { return };
        if d.repository.as_deref().is_some_and(|root| root != self.repo.root) {
            self.notice = "The active repository changed. Reopen the action and try again.".into();
            self.error = true;
            return;
        }
        if d.worktree.is_some() {
            return self.add_worktree(d);
        }
        if let Some(request) = d.request {
            return self.retry_with_changes_aside(request);
        }
        if let Some(patch) = d.patch {
            self.confirm_patch(&d.kind, patch);
            return;
        }
        if let Some(before) = &d.preview {
            if before.is_err() || git::impact(&self.repo.root, &d.kind, &d.value).as_ref() != Some(before) {
                self.notice = "The preview changed or could not be verified. Reopen this action.".into();
                self.error = true;
                return;
            }
        }
        if d.kind == "Review force push" {
            let args: Vec<_> = d.push_args.iter().map(String::as_str).collect();
            self.run_reviewed_action("Force push (with lease)", &args);
            return;
        }
        if let Some((branch, head)) = &d.history_target {
            if (head.is_none() && !matches!(d.kind.as_str(), "Discard all changes" | "Merge branch")) || git::head_sha(&self.repo.root) != *head ||
                git::current_branch(&self.repo.root).as_deref().unwrap_or("Detached HEAD") != branch {
                self.notice = "The current branch or commit changed. Reopen the action to review it.".into();
                self.error = true;
                return;
            }
        }
        if d.stash_snapshot.as_ref().is_some_and(|expected| expected != &self.repo.stash_ids) {
            self.notice = "The stash list changed. Review it and try the action again.".into();
            self.error = true;
            return;
        }
        if let Some((reference, tip)) = &d.ref_snapshot {
            if tip.is_none() || git::head_of_ref(&self.repo.root, reference) != *tip {
                self.notice = "The branch or tag changed. Reopen the confirmation.".into();
                self.error = true;
                return;
            }
        }
        let v = match d.kind.as_str() {
            "Discard file changes" | "Restore file version" | "Remove worktree" | "Open worktree" => d.value.as_str(),
            _ => d.value.trim(),
        };
        match d.kind.as_str() {
            "Discard unsaved edits" if self.file_editor.as_ref().is_none_or(|editor| !editor.dirty) => {
                self.merge = None;
                if self.editing == Some(Field::Merge) {
                    self.editing = None;
                }
            }
            "Discard unsaved edits" => {
                self.revert_file_editor();
                self.close_file_editor();
            }
            "Commit without Git hooks" => {
                self.hooks_warning_dismissed.insert(self.repo.root.clone());
                self.execute_commit();
            }
            "Create branch" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Create branch", &["switch", "-c", v]);
                }
            }
            "Create branch at commit" if !d.extra.is_empty() => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Create branch", &["switch", "-c", v, "--", &d.extra]);
                }
            }
            "Checkout commit" if !v.is_empty() => {
                self.action("Checkout commit", &["switch", "--detach", "--", v])
            }
            "Checkout branch" => self.action("Checkout branch", &["switch", "--", v]),
            "Merge branch" => {
                let mut args = vec!["merge", "--no-edit"];
                match d.merge_mode {
                    1 => args.push("--no-ff"),
                    2 => args.push("--ff-only"),
                    3 => args.extend(["--ff", "--squash"]),
                    _ => {}
                }
                let local_ref = git::merge_name(&self.repo.root, &format!("refs/heads/{v}"));
                let target = if self.repo.branches.iter().any(|name| name == v) { &local_ref } else { v };
                args.extend(["--", target]);
                self.action("Merge branch", &args);
            }
            "Run maintenance" => self.action("Maintenance", &["maintenance", "run", "--auto"]),
            "Restore file version" if !v.is_empty() && !d.extra.is_empty() => {
                let source = match &d.restore_from {
                    Some(old) => git::renamed_version(&self.repo.root, &d.extra, old, v),
                    None => Ok(d.extra.clone()),
                };
                let source = source.and_then(|source| {
                    git::guard_restore(&self.repo.root, &source, v).map(|()| source)
                });
                let source = match source {
                    Ok(source) => source,
                    Err(error) => {
                        self.notice = error;
                        self.error = true;
                        return;
                    }
                };
                self.action("Restore file", &["restore", "--staged", "--worktree", "--overlay", "--no-recurse-submodules", &format!("--source={source}"), "--", v])
            }
            "Rebase onto branch" => {
                let reference = Self::branch_ref(v, false);
                let target = if self.repo.branches.iter().any(|branch| branch == v) { &reference } else { v };
                self.action("Rebase branch", &["rebase", "--no-update-refs", "--no-autostash", "--", target])
            }
            "Delete branch" => self.action("Delete branch", &["branch", "-d", "--", v]),
            "Force delete branch" => self.action("Force delete branch", &["branch", "-D", "--", v]),
            "Delete remote branch" if !v.is_empty() => {
                match d.remote_branch_target {
                    Some(Ok((remote, source, tip))) => {
                        if git::remote_branch_target(&self.repo.root, v).as_ref()
                            != Ok(&(remote.clone(), source.clone()))
                        {
                            self.notice = "The remote branch mapping changed. Reopen the confirmation.".into();
                            self.error = true;
                            return;
                        }
                        let lease = format!("--force-with-lease={source}:{tip}");
                        self.action("Delete remote branch", &["push", &lease, "--delete", "--", &remote, &source]);
                    }
                    Some(Err(error)) => {
                        self.notice = error;
                        self.error = true;
                    }
                    None => {}
                }
            }
            "Push all tags" => {
                if self.remote_names().is_empty() {
                    self.notice = "Add a remote before pushing tags.".into();
                    self.error = true;
                    return;
                }
                let remote = self.primary_remote();
                self.action("Push all tags", &["push", "--tags", "--", &remote]);
            }
            "Rename branch" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Rename branch", &["branch", "-m", "--", &d.extra, v])
            }
            "Checkout remote branch" if !v.is_empty() => {
                self.checkout_remote_branch(v);
            }
            "Checkout tag" if !v.is_empty() => {
                let tag_ref = format!("refs/tags/{v}");
                self.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
            }
            "Delete tag" if !v.is_empty() => self.action("Delete tag", &["tag", "-d", "--", v]),
            "Delete tag from remote" if !v.is_empty() && !d.extra.is_empty() => {
                if let Some((reference, Some(tip))) = &d.ref_snapshot {
                    let lease = format!("--force-with-lease={reference}:{tip}");
                    self.action("Delete remote tag", &["push", &lease, "--delete", "--", &d.extra, reference]);
                }
            }
            "Push tag" if !v.is_empty() => {
                if self.remote_names().is_empty() {
                    self.notice = "Add a remote before pushing tags.".into();
                    self.error = true;
                    return;
                }
                let remote = self.primary_remote();
                let tag_ref = format!("refs/tags/{v}");
                self.action("Push tag", &["push", "--", &remote, &tag_ref]);
            }
            "Force push (with lease)" => {
                let branch = self.repo.branch.trim().to_string();
                self.push_branch(&branch, true);
            }
            "Add to .gitignore" if !v.is_empty() => {
                if self.real() {
                    match git::append_gitignore(&self.repo.root, v) {
                        Ok(msg) => {
                            self.notice = msg;
                            self.error = false;
                            self.action("Update .gitignore", &[]);
                        }
                        Err(err) => {
                            self.notice = err;
                            self.error = true;
                        }
                    }
                }
            }
            "Open worktree" => self.open_worktree(v),
            "Remove worktree" if d.needs_force && !d.force => {
                self.notice = "Tick the box to delete the unsaved work in this worktree as well.".into();
                self.error = true;
                self.dialog = Some(d);
            }
            "Remove worktree" if !v.is_empty() => self.remove_worktree(v, d.force),
            "Clean up missing worktrees" => {
                self.action("Clean up missing worktrees", &["worktree", "prune", "--verbose"])
            }
            "Update submodule" if !v.is_empty() => self.action(
                "Update submodule",
                &["submodule", "update", "--init", "--recursive", "--", v],
            ),
            "Add submodule" if !v.is_empty() && !d.extra.trim().is_empty() => {
                let local_path = d.extra.trim();
                if v.starts_with('-') || local_path.starts_with('-') {
                    self.notice = "Submodule URL and path cannot start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Add submodule", &["submodule", "add", "--", v, local_path]);
                }
            }
            "Create tag" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid tag name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    let msg = d.extra.trim();
                    if msg.is_empty() {
                        self.action("Create tag", &["tag", "--", v]);
                    } else {
                        self.action("Create annotated tag", &["tag", "-a", "-m", msg, "--", v]);
                    }
                }
            }
            "Create tag at commit" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid tag name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    let id = d.tag_target.unwrap_or_else(|| "HEAD".into());
                    let msg = d.extra.trim();
                    if msg.is_empty() {
                        self.action("Create tag", &["tag", "--", v, &id]);
                    } else {
                        self.action("Create annotated tag", &["tag", "-a", "-m", msg, "--", v, &id]);
                    }
                }
            }
            "Remove remote" if !v.is_empty() => {
                self.action("Remove remote", &["remote", "remove", "--", v])
            }
            "Edit remote URL" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Edit remote URL", &["remote", "set-url", "--", v, &d.extra])
            }
            "Set upstream & push" if !v.is_empty() => {
                self.open_set_upstream_prompt(v, UpstreamPromptIntent::Push);
            }
            "Save stash" => {
                let scope = if d.stash_staged_only {
                    "--staged"
                } else {
                    "--include-untracked"
                };
                let message = if v.is_empty() {
                    "Saved from GitScylla"
                } else {
                    v
                };
                self.action("Save stash", &["stash", "push", scope, "-m", message]);
            }
            "Apply stash" | "Pop stash" => {
                if !v.is_empty() && v.starts_with('-') {
                    self.notice = "Invalid stash reference.".into();
                    self.error = true;
                    return;
                }
                let command = if d.kind == "Apply stash" {
                    "apply"
                } else {
                    "pop"
                };
                let mut args = vec!["stash", command];
                if d.restore_stash_index {
                    args.push("--index");
                }
                if !v.is_empty() {
                    args.push(v);
                }
                self.action(&d.kind, &args);
            }
            "Drop stash" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Invalid stash reference.".into();
                    self.error = true;
                } else {
                    self.action("Drop stash", &["stash", "drop", v]);
                }
            }
            "Clear all stashes" => self.action("Clear stashes", &["stash", "clear"]),
            "Create branch from stash" if !v.is_empty() && !d.extra.is_empty() => {
                if v.starts_with('-') || d.extra.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Stash branch", &["stash", "branch", v, &d.extra]);
                }
            }
            "Edit stash message" if !v.is_empty() && !d.extra.is_empty() => {
                match git::amend_stash_message(&self.repo.root, &d.extra, v) {
                    Ok(msg) => {
                        self.notice = msg;
                        self.error = false;
                        self.action("Refresh", &[]);
                    }
                    Err(err) => {
                        self.notice = err;
                        self.error = true;
                    }
                }
            }
            "Cherry-pick commit" if !v.is_empty() && !v.starts_with('-') => {
                let is_merge = self
                    .repo
                    .commits
                    .iter()
                    .find(|c| c.id == v)
                    .is_some_and(|c| c.parents.len() > 1);
                let mut args = vec!["cherry-pick"];
                if is_merge {
                    args.extend(["-m", "1"]);
                }
                if d.no_commit {
                    args.push("--no-commit");
                    args.extend(["--end-of-options", v]);
                    self.action("Cherry-pick (no commit)", &args);
                } else {
                    args.extend(["--end-of-options", v]);
                    self.action("Cherry-pick", &args);
                }
            }
            "Abort conflicted changes" => self.action(&d.kind, &["reset", "--merge"]),
            "Pull (rebase)" => {
                let mode = PullMode::PullRebase;
                self.action(mode.action_name(), &mode.args(self.session.preferences.auto_prune));
            }
            "Skip commit" | "Abort operation" => {
                if d.pending_operation != self.repo.pending_operation {
                    self.notice = "The Git operation changed. Review the repository and try again.".into();
                    self.error = true;
                    return;
                }
                if let Some(operation) = d.pending_operation {
                    let flag = if d.kind == "Skip commit" {
                        if !operation.can_skip() {
                            return;
                        }
                        "--skip"
                    } else {
                        "--abort"
                    };
                    self.action(
                        &d.kind,
                        &["-c", "core.editor=true", operation.command(), flag],
                    );
                }
            }
            "Revert commit" if !v.is_empty() && !v.starts_with('-') => {
                let is_merge = self
                    .repo
                    .commits
                    .iter()
                    .find(|c| c.id == v)
                    .is_some_and(|c| c.parents.len() > 1);
                let mut args = vec!["revert"];
                if is_merge {
                    args.extend(["-m", "1"]);
                }
                if d.no_commit {
                    args.push("--no-commit");
                    args.extend(["--end-of-options", v]);
                    self.action("Revert (no commit)", &args);
                } else {
                    args.push("--no-edit");
                    args.extend(["--end-of-options", v]);
                    self.action("Revert", &args);
                }
            }
            "Drop commit" if !v.is_empty() && !v.starts_with('-') => {
                let parent = format!("{v}^");
                self.action(
                    "Drop commit",
                    &["-c", "core.editor=true", "-c", "submodule.recurse=false", "rebase", "--no-update-refs", "--no-autostash", "--no-rebase-merges", "--reapply-cherry-picks", "--empty=keep", "--onto", &parent, "--", v],
                );
            }
            "Reset Soft" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Soft", &["reset", "--soft", "--end-of-options", v])
            }
            "Reset Mixed" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Mixed", &["reset", "--mixed", "--end-of-options", v])
            }
            "Reset Hard" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Hard", &["reset", "--hard", "--no-recurse-submodules", "--end-of-options", v])
            }
            "Initialize existing folder" => {
                let target_dir = d.extra.clone();
                if !target_dir.is_empty() {
                    let branch = self.session.preferences.default_branch_name.trim();
                    let args = if branch.is_empty() || branch.starts_with('-') {
                        vec!["init".into()]
                    } else {
                        vec!["init".into(), "-b".into(), branch.to_string()]
                    };
                    self.start("Initialize repository", target_dir, args, true);
                }
            }
            "Discard all changes" => {
                self.action("Discard all changes", &[]);
            }
            "Discard file changes" if !v.is_empty() => {
                if self.real() {
                    let untracked = d.extra == "untracked";
                    let result = d.discard_file_snapshot
                        .unwrap_or_else(|| Err("Reopen the discard confirmation.".into()))
                        .and_then(|snapshot| snapshot.discard(&self.repo.root, v, untracked));
                    match result {
                        Ok(_) => self.action("Discard file", &[]),
                        Err(error) => {
                            self.notice = error;
                            self.error = true;
                        }
                    }
                }
            }
            "Add remote" => self.action("Add remote", &["remote", "add", "--", v, &d.extra]),
            "Git Credentials" => {
                if let Some(ctx) = self.pending_auth_retry.take() {
                    let username = v.to_string();
                    let password = d.extra.clone();
                    let save = d.save_credentials;
                    let pull_target = ctx.pull_target.clone();
                    let url = ctx.url_hint.clone();
                    let label = ctx.label.clone();
                    let path = ctx.path.clone();
                    let args_owned = ctx.args.clone();
                    let reload = ctx.reload;
                    let pull_upstream = ctx.pull_upstream.clone();
                    let load_path = ctx.load_path.clone();
                    let cmd_desc = format!("git {}", args_owned.join(" "));
                    let is_open = self.real() && self.repo.root == path;
                    let limit = self.history_limit(is_open);
                    let undo_before = (is_open && self.repo.pending_operation.is_none())
                        .then(|| undo_point(&path))
                        .flatten();
                    if self.blocked_by_fetch(&args_owned) {
                        return;
                    }
                    self.stop_auto_fetch();
                    let request = app::network::Request::new(&label, &path, &args_owned, pull_upstream.as_ref(), None);
                    let toast = self.push_toast(ToastVariant::Loading, format!("{label}…"), "Signing in", 0);
                    let cancel = git::Cancel::default();
                    let watched = cancel.clone();
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        watched.watch_this_thread();
                        let result = (|| {
                            if args_owned.first().is_some_and(|arg| arg != "clone") && !git::is_own_git_repo_root(&path) {
                                return Err("Reopen the repository before retrying.".into());
                            }
                            if let Some(expected) = &pull_target {
                                git::guard_history_target(&path, expected)?;
                            }
                            let run = |args: &[&str]| {
                                git::run_with_credentials(
                                    &path, args, &username, &password, save, &url,
                                )
                            };
                            if let Some(upstream) = pull_upstream {
                                upstream.prepare_pull(&path, &args_owned, run)?;
                            }
                            if let Some(expected) = &pull_target {
                                git::guard_history_target(&path, expected)?;
                            }
                            let arg_refs: Vec<&str> = args_owned.iter().map(String::as_str).collect();
                            let output = run(&arg_refs)?;
                            let repo = if reload {
                                git::load_with_fingerprint(&load_path, limit).map(Some)
                            } else {
                                Ok(None)
                            };
                            Ok((output, repo))
                        })();
                        let _ = tx.send(result);
                    });
                    self.notice = format!("Authenticating · {label}");
                    self.error = false;
                    self.task = Some(Task {
                        rx,
                        label,
                        command: cmd_desc,
                        history_only: false,
                        undo_before,
                        undo_direction: 0,
                        saved: None,
                        retry_ctx: Some(ctx),
                        toast: Some(toast),
                        cancel: Some(cancel),
                        request,
                        aside: None,
                        split: None,
                    });
                }
            }
            "Clone repository" => {
                let source = v.to_string();
                if source.is_empty() {
                    self.notice = "Enter a repository URL to clone.".into();
                    self.error = true;
                    return;
                }
                let raw_dest = d.extra.trim();
                let dest = platform::expand_tilde(raw_dest);
                let Some(parent) = std::path::Path::new(&dest).parent()
                    .filter(|parent| parent.is_absolute() && parent.is_dir())
                    .and_then(std::path::Path::to_str)
                    .map(str::to_owned)
                else {
                    self.notice = "Choose an existing folder for the clone destination.".into();
                    self.error = true;
                    return;
                };
                let shallow = d.shallow_clone;
                let sparse = d.sparse_checkout;
                let clone_branch = d
                    .clone_branch
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty() && !b.starts_with('-'))
                    .map(str::to_string);
                let mut cmd_desc = String::from("git clone");
                let mut args_owned: Vec<String> = vec!["clone".into()];
                if let Some(branch) = &clone_branch {
                    cmd_desc.push_str(&format!(" --branch={branch}"));
                    args_owned.push(format!("--branch={branch}"));
                }
                if shallow {
                    cmd_desc.push_str(" --depth 1");
                    args_owned.push("--depth".into());
                    args_owned.push("1".into());
                }
                if sparse {
                    cmd_desc.push_str(" --sparse");
                    args_owned.push("--sparse".into());
                }
                args_owned.push("--".into());
                args_owned.push(source.clone());
                args_owned.push(dest.clone());
                let retry_ctx = Some(RetryContext {
                    label: "Clone repository".into(),
                    path: parent.clone(),
                    args: args_owned.clone(),
                    reload: true,
                    load_path: dest.clone(),
                    url_hint: source.clone(),
                    pull_target: None,
                    pull_upstream: None,
                });
                let name = git::name(&dest);
                let toast = self.push_toast(ToastVariant::Loading, "Cloning…", name, 0);
                let cancel = git::Cancel::default();
                let watched = cancel.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    watched.watch_this_thread();
                    let result = (|| {
                        let arg_refs: Vec<&str> = args_owned.iter().map(String::as_str).collect();
                        let output = git::run_network_action(&parent, &arg_refs)?;
                        Ok((output, git::load(&dest).map(Some)))
                    })();
                    let _ = tx.send(result);
                });
                self.task = Some(Task {
                    rx,
                    label: "Clone repository".into(),
                    command: cmd_desc,
                    history_only: false,
                    undo_before: None,
                    undo_direction: 0,
                    saved: None,
                    retry_ctx,
                    toast: Some(toast),
                    cancel: Some(cancel),
                    request: None,
                    aside: None,
                    split: None,
                });
            }
            _ => {}
        }
    }

    pub(crate) fn preview_stash(&mut self, stash: &str) {
        self.select_stash(stash);
    }
}
