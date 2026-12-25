//! Actions that wait for a server or that can't start yet: fetching beside other work,
//! cancelling, and retrying with uncommitted changes set aside.

use crate::*;

/// A fetch. It changes no files, so other Git actions can run beside it.
pub(crate) struct Fetch {
    rx: mpsc::Receiver<Result<String, String>>,
    context: RetryContext,
    pub(crate) toast: u64,
    pub(crate) cancel: git::Cancel,
}

/// An action that can be started again as it was.
#[derive(Clone, Debug)]
pub(crate) struct Request {
    label: String,
    path: String,
    args: Vec<String>,
    pull_upstream: Option<git::PullUpstream>,
    interactive_rebase: Option<InteractiveRebaseState>,
}

impl Request {
    /// `None` if uncommitted changes can't be what stops this action.
    pub(crate) fn new(
        label: &str,
        path: &str,
        args: &[String],
        pull_upstream: Option<&git::PullUpstream>,
        interactive_rebase: Option<&InteractiveRebaseState>,
    ) -> Option<Self> {
        let moves_files = matches!(
            args.first().map(String::as_str),
            Some("switch" | "merge" | "rebase" | "cherry-pick" | "revert" | "pull")
        );
        (moves_files || label == "Drop commit" || interactive_rebase.is_some()).then(|| Self {
            label: label.into(),
            path: path.into(),
            args: args.to_vec(),
            pull_upstream: pull_upstream.cloned(),
            interactive_rebase: interactive_rebase.cloned(),
        })
    }
}

/// How the next Git task treats uncommitted changes.
#[derive(Default)]
pub(crate) enum Changes {
    #[default]
    Leave,
    SetAside,
    /// Only puts back the stash with this ID.
    PutBack(String),
}

/// Whether the action may update the branches of a remote, which only one can do at a time.
fn updates_remote_branches(args: &[String]) -> bool {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    matches!(word(0), "fetch" | "pull" | "push")
        || (word(0) == "remote" && word(1) == "prune")
        || (word(0) == "lfs" && matches!(word(1), "fetch" | "pull" | "push"))
}

/// Whether an automatic fetch would get in the way of the action.
pub(crate) fn uses_remotes(args: &[String]) -> bool {
    updates_remote_branches(args) || args.first().is_some_and(|arg| arg == "remote")
}

impl App {
    /// True while a Git action runs that others have to wait for. Tells the user which one.
    pub(crate) fn busy(&mut self) -> bool {
        let Some(task) = &self.task else { return false };
        let ending = if task.cancel.is_some() { ", or cancel it" } else { "" };
        let text = format!("“{}” is still running. Try again when it finishes{ending}.", task.label);
        self.say_busy(text);
        true
    }

    /// True if the action has to wait for a fetch.
    pub(crate) fn blocked_by_fetch(&mut self, args: &[String]) -> bool {
        let blocked = self.fetch.is_some() && updates_remote_branches(args);
        if blocked {
            self.say_busy("A fetch is still running. Try again when it finishes, or cancel it.".into());
        }
        blocked
    }

    fn say_busy(&mut self, text: String) {
        const TITLE: &str = "Not started yet";
        self.toasts.retain(|toast| toast.title != TITLE);
        self.push_toast(ToastVariant::Info, TITLE, text, 5_000);
    }

    /// Whether a toast belongs to something that is still running.
    pub(crate) fn is_progress_toast(&self, id: u64) -> bool {
        self.ai_generation_toast == Some(id)
            || self.gitlab_refresh_progress.as_ref().is_some_and(|progress| progress.toast_id == id)
            || self.fetch.as_ref().is_some_and(|fetch| fetch.toast == id)
            || self.task.as_ref().is_some_and(|task| task.toast == Some(id))
    }

    /// The network action that a toast can cancel.
    pub(crate) fn cancel_of_toast(&self, id: u64) -> Option<&git::Cancel> {
        let fetch = self.fetch.as_ref().filter(|fetch| fetch.toast == id).map(|fetch| &fetch.cancel);
        fetch.or_else(|| self.task.as_ref().filter(|task| task.toast == Some(id))?.cancel.as_ref())
    }

    pub(crate) fn cancel_network_action(&mut self, toast: u64) {
        let Some(cancel) = self.cancel_of_toast(toast) else { return };
        cancel.request();
        if let Some(toast) = self.toasts.iter_mut().find(|shown| shown.id == toast) {
            toast.title = "Cancelling…".into();
        }
    }

    pub(crate) fn start_fetch(&mut self, label: &str, path: String, args: Vec<String>) {
        if !self.real() || self.blocked_by_fetch(&args) {
            return;
        }
        let args_of_task = self.task.as_ref().and_then(|task| task.retry_ctx.as_ref()).map(|context| &context.args);
        if args_of_task.is_some_and(|args| updates_remote_branches(args)) && self.busy() {
            return;
        }
        self.stop_auto_fetch();
        let context = RetryContext {
            label: label.into(),
            path: path.clone(),
            args: args.clone(),
            reload: true,
            load_path: path.clone(),
            url_hint: String::new(),
            pull_target: None,
            pull_upstream: None,
        };
        let cancel = git::Cancel::default();
        let watched = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            watched.watch_this_thread();
            let result = if git::is_own_git_repo_root(&path) {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                git::run_network_action(&path, &args)
            } else {
                Err("The repository moved or is unavailable. Reopen it before continuing.".into())
            };
            let _ = tx.send(result);
        });
        self.notice = label.into();
        self.error = false;
        let toast = self.push_toast(
            ToastVariant::Loading,
            "Fetching…",
            "You can keep working. Fetching changes no files.",
            0,
        );
        self.fetch = Some(Fetch { rx, context, toast, cancel });
    }

    pub(crate) fn poll_fetch(&mut self) -> bool {
        let Some(fetch) = &self.fetch else { return false };
        let result = match fetch.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("The fetch stopped unexpectedly".into()),
        };
        let Fetch { mut context, toast, .. } = self.fetch.take().unwrap();
        self.toasts.retain(|shown| shown.id != toast);
        let here = self.repo.root == context.path;
        let command = format!("git {}", context.args.join(" "));
        let (Ok(text) | Err(text)) = &result;
        self.activity_log.push(ActivityEntry {
            label: context.label.clone(),
            command: command.clone(),
            detail: text.trim().lines().next().unwrap_or("Done").to_string(),
            is_error: result.is_err(),
        });
        if self.activity_log.len() > 200 {
            self.activity_log.remove(0);
        }
        if here {
            // Even a failed fetch may have updated some branches.
            self.bg_sync_rx = None;
            self.sync_retry_at = Some(std::time::Instant::now());
        }
        if here && self.branch_cleanup.is_some() {
            self.open_branch_cleanup();
        }
        let push_next = self.push_after_fetch.take().filter(|(root, _)| *root == self.repo.root);
        match result {
            Ok(_) if !here => {
                let name = git::name(&context.path);
                self.push_toast(ToastVariant::Success, "Fetched Successfully", name, 4_000);
            }
            Ok(out) => {
                self.record_action_toast(&context.label, &command, &out);
                if !self.error {
                    self.notice = format!("{} · Done", context.label);
                }
            }
            Err(error) if error == git::CANCELLED => self.say_cancelled(&context.label, &context.args),
            Err(error) => {
                let name = if here { String::new() } else { format!("{}: ", git::name(&context.path)) };
                let summary: Vec<&str> =
                    error.lines().map(str::trim).filter(|line| !line.is_empty()).take(2).collect();
                self.push_toast(ToastVariant::Error, "Fetch Failed", name + &summary.join(" "), 8_000);
                // Never replace something that the user opened in the meantime.
                if here && git::needs_http_auth(&error) && self.task.is_none() && !self.has_modal_open() {
                    context.url_hint = git::extract_auth_url(&error).unwrap_or_default();
                    self.ask_for_credentials(context);
                }
                self.notice = error;
                self.error = true;
            }
        }
        if let Some((_, branch)) = push_next {
            self.push_branch(&branch, false);
        }
        true
    }

    pub(crate) fn ask_for_credentials(&mut self, context: RetryContext) {
        self.pending_auth_retry = Some(context);
        self.dialog = Some(Dialog {
            kind: "Git Credentials".into(),
            save_credentials: true,
            ..Dialog::default()
        });
        self.editing = Some(Field::Value);
        self.cursor = 0;
        self.selection_anchor = 0;
    }

    pub(crate) fn say_cancelled(&mut self, label: &str, args: &[String]) {
        let text = match args.first().map(String::as_str) {
            Some("push") => "The server may already have received it. Fetch to check.",
            Some("pull") => "None of your files were changed.",
            _ => "",
        };
        self.push_toast(ToastVariant::Info, format!("{label} cancelled"), text, 6_000);
        self.notice = format!("{label} cancelled");
        self.error = false;
    }

    /// Offers to set the changes aside if they are the only thing in the way.
    pub(crate) fn offer_to_set_changes_aside(&mut self, request: Option<Request>, error: &str) -> bool {
        let Some(request) = request.filter(|request| {
            request.path == self.repo.root && git::blocked_by_changes(error) && !self.has_modal_open()
        }) else {
            return false;
        };
        let value = request.label.clone();
        self.dialog("Uncommitted changes in the way", &value);
        if let Some(dialog) = &mut self.dialog {
            dialog.request = Some(request);
        }
        true
    }

    pub(crate) fn retry_with_changes_aside(&mut self, request: Request) {
        self.changes = Changes::SetAside;
        self.start_git_task(
            &request.label,
            request.path,
            request.args,
            true,
            0,
            request.pull_upstream,
            request.interactive_rebase,
        );
    }

    /// Reports what became of the changes that the finished action set aside.
    pub(crate) fn changes_were_set_aside(&mut self, aside: git::Aside) {
        match aside {
            git::Aside::PutBack => {
                self.push_toast(ToastVariant::Info, "Your changes are back", "They were set aside and restored.", 5_000);
            }
            git::Aside::Waiting => {
                self.push_toast(
                    ToastVariant::Info,
                    "Your changes are in a stash",
                    "They come back when you finish or abort this operation.",
                    12_000,
                );
            }
            git::Aside::Kept(problem) => {
                self.push_toast(ToastVariant::Error, "Your changes were not fully restored", problem.clone(), 20_000);
                self.notice = problem;
                self.error = true;
                self.working_tree();
            }
        }
    }

    /// Puts changes back once the operation they were set aside for is over.
    pub(crate) fn put_back_changes_when_finished(&mut self) {
        if self.repo.set_aside.is_none()
            || self.task.is_some()
            || self.repo.pending_operation.is_some()
            || self.repo.has_conflicts()
        {
            return;
        }
        if let Some(aside) = self.repo.set_aside.take() {
            if !aside.branches.contains(&self.repo.branch) {
                // The operation ended elsewhere, and the user has moved on.
                git::forget_changes_set_aside(&self.repo.root);
                self.push_toast(
                    ToastVariant::Info,
                    "You still have changes in a stash",
                    format!("They were set aside on {}. Apply the stash there to get them back.", aside.branches.join(" or ")),
                    20_000,
                );
                return;
            }
            self.changes = Changes::PutBack(aside.stash);
            self.start("Restore your changes", self.repo.root.clone(), Vec::new(), true);
        }
    }
}
