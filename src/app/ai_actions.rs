//! AI model discovery, generation, review, compose, and MR explanation actions on `App`.

use crate::git_host::Account;
use crate::*;

/// Sends a prompt with as much of `diff` as fits. Returns the reply, and a warning if that was not all.
fn ask_about_diff(
    cfg: &ai::AiConfig,
    diff: &str,
    root: &str,
    status: ai::StatusReporter,
    build: impl Fn(&str) -> String,
) -> Result<(String, Option<String>), String> {
    let (prompt, warning) = ai_limits::fit(cfg, diff, Some(&status), build);
    Ok((ai::call_ai_with_status(cfg, &prompt, Some(root), Some(status))?, warning))
}

fn capitalised(text: &str) -> String {
    let mut rest = text.chars();
    rest.next().map_or_else(String::new, |first| first.to_uppercase().chain(rest).collect())
}

/// Joins what is missing for several reasons.
fn join_warnings<const N: usize>(warnings: [Option<String>; N]) -> Option<String> {
    let all: Vec<String> = warnings.into_iter().flatten().collect();
    (!all.is_empty()).then(|| all.join("\n"))
}

type CommittedDeltas = HashMap<String, Vec<(isize, isize)>>;

/// Composed commits that are being made.
pub(crate) struct Split {
    rx: mpsc::Receiver<(Result<String, String>, CommittedDeltas)>,
    before: Option<((String, String), git::Saved)>,
    /// The only commit to make, or all of them.
    single: Option<ai::ComposedCommit>,
}

impl App {
    /// Switches the provider and loads its models with its own key.
    pub(crate) fn choose_ai_provider(&mut self, provider: ai::AiProvider, cx: &mut Context<Self>) {
        let ai = &mut self.session.preferences.ai;
        if ai.provider != provider {
            ai.select_provider(provider);
            self.ai_fetched_models.clear();
            self.ai_model_filter.clear();
            self.editing = None;
            self.save();
        }
        let ai = &self.session.preferences.ai;
        let name = provider.label();
        self.error = false;
        if provider == ai::AiProvider::CustomAgent {
            return;
        }
        if provider.needs_key_for_models() && ai.resolved_api_key().is_empty() {
            self.notice = format!("Enter your {name} API key to load its models");
        } else {
            self.fetch_ai_models(cx);
        }
    }

    /// The endpoint or key was entered, so the old list no longer applies.
    /// A key that was typed for another endpoint is not sent to the new one by itself.
    pub(crate) fn reload_ai_models(&mut self, new_key: bool, cx: &mut Context<Self>) {
        self.ai_fetched_models.clear();
        let ai = &self.session.preferences.ai;
        if !new_key && !ai.api_key.trim().is_empty() {
            self.notice = "Click Fetch Models to load the models of this endpoint".into();
            self.error = false;
        } else if !ai.provider.needs_key_for_models() || !ai.resolved_api_key().is_empty() {
            self.fetch_ai_models(cx);
        }
    }

    /// The loaded models whose names contain every word of the filter, in any order.
    pub(crate) fn filtered_ai_models(&self) -> Vec<&String> {
        let filter = self.ai_model_filter.to_lowercase();
        let words: Vec<&str> = filter.split_whitespace().collect();
        let matches = |model: &&String| {
            let model = model.to_lowercase();
            words.iter().all(|word| model.contains(word))
        };
        self.ai_fetched_models.iter().filter(matches).collect()
    }

    pub(crate) fn fetch_ai_models(&mut self, cx: &mut Context<Self>) {
        if self.ai_fetching_models {
            self.ai_refetch_models = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let provider_label = cfg.provider.label();
        self.ai_fetching_models = true;
        self.ai_refetch_models = false;
        self.notice = format!("Fetching available models from {provider_label}…");
        self.error = false;
        cx.spawn(async move |app, cx| {
            let request = cfg.clone();
            let res = cx
                .background_executor()
                .spawn(async move { ai::fetch_available_models(&request) })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.ai_fetching_models = false;
                let ai = &mut app.session.preferences.ai;
                if (ai.provider, &ai.endpoint, &ai.api_key) != (cfg.provider, &cfg.endpoint, &cfg.api_key) {
                    // This list belongs to settings that changed meanwhile.
                    if app.ai_refetch_models {
                        app.fetch_ai_models(cx);
                    }
                    cx.notify();
                    return;
                }
                app.error = res.is_err();
                match res {
                    Ok(models) => {
                        let count = models.len();
                        let chosen = ai.model.trim().to_owned();
                        // A coding agent has its own default. Otherwise the choice, and its price, is the user's.
                        let next = match models.as_slice() {
                            [only] if chosen.is_empty() && !cfg.provider.is_agent() => {
                                ai.model = only.clone();
                                app.save();
                                String::new()
                            }
                            _ if chosen.is_empty() && cfg.provider.is_agent() => String::new(),
                            _ if chosen.is_empty() => ". Choose one to use".into(),
                            // A name without its version or tag also works.
                            all if all.iter().any(|model| model.starts_with(&chosen)) => String::new(),
                            _ => format!(". {chosen} is not one of them"),
                        };
                        app.ai_fetched_models = models;
                        app.notice = format!("Loaded {count} available models from {provider_label}{next}");
                    }
                    Err(err) => app.notice = err,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn test_ai_connection(&mut self, cx: &mut Context<Self>) {
        if self.ai_is_busy() {
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.real().then(|| self.repo.root.clone());
        let name = cfg.provider.label();
        self.spawn_ai_with_status(
            &format!("Testing {name}…"),
            move |status| ai::call_ai_with_status(&cfg, "Reply with OK.", root.as_deref(), Some(status)),
            move |app, res, _cx| match res {
                Ok(reply) => {
                    let snippet: String = reply.trim().chars().take(60).collect();
                    app.finish_ai_generation(&format!("{name} connected ({snippet})"), None);
                }
                Err(err) => app.finish_ai_generation(&format!("Could not connect to {name}"), Some(err)),
            },
            cx,
        );
    }

    /// Whether an AI request is running. If so, its progress and Cancel button are shown again.
    pub(crate) fn ai_is_busy(&mut self) -> bool {
        let shown = self.ai_generation_toast.is_some_and(|id| self.toasts.iter().any(|toast| toast.id == id));
        if self.ai_busy && !shown {
            let title = self.ai_title.clone();
            self.ai_generation_toast = Some(self.push_toast(ToastVariant::Loading, title, ai::PROCESSING_STATUS, 0));
        }
        self.ai_busy
    }

    /// Ends the running AI request, whatever it is for.
    pub(crate) fn cancel_ai(&mut self) {
        if self.ai_merge_running() {
            self.cancel_ai_merge();
        } else if let Some(flag) = self.ai_cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            self.drop_ai_progress();
            self.notice = "Cancelled. Nothing was changed.".into();
            self.error = false;
        }
    }

    pub(crate) fn drop_ai_progress(&mut self) {
        self.ai_busy = false;
        self.ai_cancel = None;
        if let Some(id) = self.ai_generation_toast.take() {
            self.toasts.retain(|toast| toast.id != id);
        }
    }

    /// Changes when something is committed or stashed, so a message for it comes too late.
    fn saved_work(&self) -> (Option<String>, Option<String>) {
        let root = &self.repo.root;
        (git::head_sha(root), git::run(root, &["rev-parse", "--verify", "--quiet", "refs/stash"]).ok())
    }

    /// Offers a message that would replace what the user wrote in the meantime.
    fn offer_ai_message(&mut self, title: &str, summary: &str, message: AiMessage) {
        self.drop_ai_progress();
        self.notice = format!("{title}. Your own text was kept.");
        self.error = false;
        self.drop_ai_suggestion();
        let toast_id = self.push_toast(ToastVariant::Info, "AI message ready. Yours was kept.", summary, 300_000);
        self.ai_suggestion = Some(AiSuggestion { toast_id, root: self.repo.root.clone(), message });
    }

    fn drop_ai_suggestion(&mut self) {
        if let Some(suggestion) = self.ai_suggestion.take() {
            self.toasts.retain(|toast| toast.id != suggestion.toast_id);
        }
    }

    pub(crate) fn use_ai_suggestion(&mut self) {
        let Some(suggestion) = self.ai_suggestion.clone() else { return };
        if suggestion.root != self.repo.root {
            self.notice = "This message is for another repository. Go back to it to use the message.".into();
            self.error = true;
            return;
        }
        self.drop_ai_suggestion();
        match suggestion.message {
            AiMessage::Commit(summary, description) => (self.summary, self.description) = (summary, description),
            AiMessage::Stash(message) => self.stash_message = message,
        }
        self.notice = "Using the AI's message".into();
        self.error = false;
    }

    pub(crate) fn start_ai_generation(&mut self, title: &str) {
        self.ai_busy = true;
        self.ai_title = title.into();
        self.notice = format!("{title} · {}", ai::PROCESSING_STATUS);
        self.error = false;
        self.ai_generation_toast = Some(self.push_toast(
            ToastVariant::Loading,
            title,
            ai::PROCESSING_STATUS,
            0,
        ));
    }

    pub(crate) fn update_ai_generation_status(&mut self, status: &str) {
        let Some(id) = self.ai_generation_toast else {
            return;
        };
        if let Some(toast) = self.toasts.iter_mut().find(|t| t.id == id) {
            if toast.content != status {
                toast.content = status.into();
                self.notice = format!("{} · {status}", toast.title);
            }
        }
    }

    pub(crate) fn finish_ai_generation(&mut self, title: &str, error: Option<String>) {
        self.drop_ai_progress();
        self.error = error.is_some();
        self.notice = error.unwrap_or_else(|| title.into());
        if self.error {
            let detail = self
                .notice
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("");
            self.push_toast(ToastVariant::Error, title, detail.to_string(), 8_000);
        } else {
            self.push_toast(ToastVariant::Success, title, "Done", 4_000);
        }
    }

    /// The result is dropped when another repository was opened in the meantime.
    pub(crate) fn spawn_ai_with_status<T: Send + 'static>(
        &mut self,
        title: &str,
        work: impl FnOnce(ai::StatusReporter) -> Result<T, String> + Send + 'static,
        on_done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let origin_root = self.repo.root.clone();
        let on_done = move |app: &mut Self, result, cx: &mut Context<Self>| {
            if !origin_root.is_empty() && app.repo.root != origin_root {
                app.drop_ai_progress();
            } else {
                on_done(app, result, cx);
            }
        };
        self.spawn_ai_anywhere(title, work, on_done, cx);
    }

    /// As above, but `on_done` runs whatever repository is open then.
    pub(crate) fn spawn_ai_anywhere<T: Send + 'static>(
        &mut self,
        title: &str,
        work: impl FnOnce(ai::StatusReporter) -> Result<T, String> + Send + 'static,
        on_done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.start_ai_generation(title);
        cx.notify();
        let (status_tx, status_rx) = mpsc::channel::<String>();
        let (result_tx, result_rx) = mpsc::channel::<Result<T, String>>();
        let reporter: ai::StatusReporter = std::sync::Arc::new(move |phase| {
            let _ = status_tx.send(phase);
        });
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.ai_cancel = Some(cancelled.clone());
        let stop = cancelled.clone();
        let name = title.to_owned();
        std::thread::spawn(move || {
            ai::stop_when(stop);
            ai_log::set_title(&name);
            let res = work(reporter);
            let _ = result_tx.send(res);
        });
        cx.spawn(async move |app, cx| {
            while !cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                let mut latest_status: Option<String> = None;
                while let Ok(phase) = status_rx.try_recv() {
                    latest_status = Some(phase);
                }
                if let Some(phase) = latest_status {
                    let _ = app.update(cx, |app, cx| {
                        app.update_ai_generation_status(&phase);
                        cx.notify();
                    });
                }
                match result_rx.try_recv() {
                    Ok(res) => {
                        let _ = app.update(cx, |app, cx| {
                            on_done(app, res, cx);
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = app.update(cx, |app, cx| {
                            on_done(app, Err("AI task ended unexpectedly.".into()), cx);
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(50))
                            .await;
                    }
                }
            }
        })
        .detach();
    }

    /// For results that are not shown in a view of their own, where the warning would stand.
    fn warn_about_diff(&mut self, warning: &Option<String>) {
        if let Some(warning) = warning {
            self.push_toast(ToastVariant::Warning, "The AI did not see the whole diff", warning, 300_000);
        }
    }

    pub(crate) fn generate_stash_message_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        let diff = git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "HEAD", "--"])
            .or_else(|_| git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--"]))
            .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "No working-tree diff found to generate a stash message".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions = ai::combine_instructions(&cfg.global_instructions, "");
        let build = move |diff: &str| ai::build_stash_message_prompt(diff, &instructions);
        let (saved_work, typed) = (self.saved_work(), self.stash_message.clone());
        self.spawn_ai_with_status(
            "Generating stash message…",
            move |status| ask_about_diff(&cfg, &diff, &root, status, build),
            move |app, res, _cx| match res {
                Ok((raw, warning)) => {
                    app.warn_about_diff(&warning);
                    let (summary, _) = ai::parse_tagged_response(&raw);
                    let title = "Generated stash message";
                    if (app.saved_work(), &app.stash_message) == (saved_work, &typed) {
                        app.stash_message = summary;
                        app.finish_ai_generation(title, None);
                    } else {
                        app.offer_ai_message(title, &summary, AiMessage::Stash(summary.clone()));
                    }
                }
                Err(err) => {
                    app.finish_ai_generation("Could not generate stash message", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn generate_commit_message_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        let staged = git::run(&self.repo.root, &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap_or_default();
        let diff = if !staged.trim().is_empty() {
            staged
        } else {
            git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap_or_default()
        };
        if diff.trim().is_empty() {
            self.notice = "No staged or unstaged diff found to generate a commit message".into();
            self.error = true;
            return;
        }
        let branch = self.repo.branch.clone();
        let prior_repo_messages = self
            .repo
            .commits
            .iter()
            .take(10)
            .map(|c| c.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let author_name = git::run(&self.repo.root, &["config", "--get", "user.name"])
            .unwrap_or_default()
            .trim()
            .to_string();
        let prior_author_messages = if author_name.is_empty() {
            String::new()
        } else {
            git::run(
                &self.repo.root,
                &["log", "--author", &author_name, "-n", "10", "--format=%s"],
            )
            .unwrap_or_default()
        };
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let build = move |diff: &str| {
            ai::build_commit_message_prompt(
                diff,
                &branch,
                &prior_repo_messages,
                &prior_author_messages,
                &instructions,
            )
        };
        let (saved_work, typed) = (self.saved_work(), (self.summary.clone(), self.description.clone()));
        self.spawn_ai_with_status(
            "Generating commit message…",
            move |status| ask_about_diff(&cfg, &diff, &root, status, build),
            move |app, res, _cx| match res {
                Ok((raw, warning)) => {
                    app.warn_about_diff(&warning);
                    let (summary, body) = ai::parse_commit_message_response(&raw);
                    let title = "Generated commit message";
                    if (app.saved_work(), &app.summary, &app.description) == (saved_work, &typed.0, &typed.1) {
                        (app.summary, app.description) = (summary, body);
                        app.finish_ai_generation(title, None);
                    } else {
                        app.offer_ai_message(title, &summary, AiMessage::Commit(summary.clone(), body));
                    }
                }
                Err(err) => {
                    app.finish_ai_generation("Could not generate commit message", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn explain_commit_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        if self.selected.is_none() && self.selected_stash.is_some() {
            self.explain_stash_ai(cx);
            return;
        }
        let Some(commit) = self.selected.and_then(|i| self.repo.commits.get(i)) else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let message = if commit.body.trim().is_empty() {
            commit.subject.clone()
        } else {
            format!("{}\n\n{}", commit.subject, commit.body.trim())
        };
        let diff = git::run(
            &self.repo.root,
            &[
                "show",
                "--format=",
                "--diff-merges=first-parent",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--end-of-options",
                &sha,
                "--",
            ],
        )
        .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "This commit has no diff to explain".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
        let build = move |diff: &str| {
            ai::build_explain_commit_prompt(
                diff,
                &message,
                &instructions,
            )
        };
        self.spawn_ai_with_status(
            &format!("Explaining commit {short}…"),
            move |status| ask_about_diff(&cfg, &diff, &root, status, build),
            move |app, res, _cx| match res {
                Ok((raw, warning)) => {
                    let formatted = ai::explanation_text(&raw);
                    app.finish_ai_generation(&format!("Explained commit {short}"), None);
                    let title = format!("Commit explanation · {short}");
                    app.open_ai_result_tab(&title, &formatted, warning);
                }
                Err(err) => {
                    app.finish_ai_generation(&format!("Could not explain commit {short}"), Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn explain_stash_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to explain stashes".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        let Some((stash_ref, commit)) = self.selected_stash.clone() else {
            return;
        };
        let label_name = if commit.subject.trim().is_empty() {
            stash_ref.clone()
        } else {
            commit.subject.clone()
        };
        let diff = git::run(
            &self.repo.root,
            &[
                "stash",
                "show",
                "-p",
                "--include-untracked",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--end-of-options",
                &commit.id,
            ],
        )
        .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "This stash has no diff to explain".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
        let build = move |diff: &str| {
            ai::build_explain_stash_prompt(
                diff,
                &label_name,
                &instructions,
            )
        };
        let sref_title = stash_ref.clone();
        self.spawn_ai_with_status(
            &format!("Explaining stash {stash_ref}…"),
            move |status| ask_about_diff(&cfg, &diff, &root, status, build),
            move |app, res, _cx| match res {
                Ok((raw, warning)) => {
                    let formatted = ai::explanation_text(&raw);
                    app.finish_ai_generation(&format!("Explained stash {sref_title}"), None);
                    let title = format!("Stash explanation · {sref_title}");
                    app.open_ai_result_tab(&title, &formatted, warning);
                }
                Err(err) => {
                    app.finish_ai_generation(
                        &format!("Could not explain stash {sref_title}"),
                        Some(err),
                    );
                }
            },
            cx,
        );
    }

    pub(crate) fn compose_commits_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to compose commits".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        if self.repo.has_conflicts() {
            self.notice = "Resolve merge conflicts before composing commits with AI".into();
            self.error = true;
            return;
        }
        if let Some(op) = self.repo.pending_operation {
            self.notice = format!(
                "Finish or abort the in-progress {} before composing commits with AI",
                op.name().to_lowercase()
            );
            self.error = true;
            return;
        }
        let files: Vec<String> = self
            .repo
            .files
            .iter()
            .filter(|f| f.is_staged() && !f.path.ends_with('/'))
            .map(|f| f.path.clone())
            .collect();
        if files.is_empty() {
            self.notice = "Stage changes first to compose commits with AI".into();
            self.error = true;
            return;
        }
        let expected_head = git::head_sha(&self.repo.root);
        let expected_index_tree = git::run(&self.repo.root, &["write-tree"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if expected_index_tree.is_none() {
            self.notice = "Cannot snapshot staged changes. Resolve conflicts before composing.".into();
            self.error = true;
            return;
        }
        let diff = git::staged_compose_diff(&self.repo.root).unwrap_or_default();
        let extracted_hunks = git::extract_diff_hunks(&diff, &files);
        if extracted_hunks.is_empty() {
            self.notice = "No staged diff hunks to compose".into();
            self.error = true;
            return;
        }
        let hunk_summaries: Vec<(String, String, String)> = extracted_hunks
            .iter()
            .map(|h| (h.id.clone(), h.path.clone(), h.hunk_header.clone()))
            .collect();
        let annotated_diff = git::format_annotated_hunks_diff(&extracted_hunks);
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let branch = self.repo.branch.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let listed_hunks = hunk_summaries.clone();
        let build = move |diff: &str| {
            ai::build_compose_commits_prompt(
                &listed_hunks,
                diff,
                &branch,
                &instructions,
            )
        };
        let compose_root = self.repo.root.clone();
        self.spawn_ai_with_status(
            "Composing commits with AI…",
            move |status| ask_about_diff(&cfg, &annotated_diff, &root, status, build),
            move |app, res, _| match res {
                Ok((raw, warning)) => match ai::parse_composed_commits_response(&raw, &hunk_summaries) {
                    Ok(plan) => {
                        let used: std::collections::HashSet<&str> = plan
                            .iter()
                            .flat_map(|c| c.hunks.iter().map(String::as_str))
                            .collect();
                        let ungrouped_files: Vec<String> = hunk_summaries
                            .iter()
                            .filter(|(id, _, _)| !used.contains(id.as_str()))
                            .map(|(id, path, _)| format!("{id} ({path})"))
                            .collect();
                        let count = plan.len();
                        let total_hunks = extracted_hunks.len();
                        app.finish_ai_generation(
                            &format!("Proposed {count} commit(s) from {total_hunks} hunk(s) — review before applying"),
                            None,
                        );
                        app.ai_compose = Some(AiComposeState {
                            repo_root: compose_root,
                            expected_head,
                            expected_index_tree,
                            committed_deltas: std::collections::HashMap::new(),
                            title: "Compose Commits with AI".into(),
                            subtitle: format!(
                                "AI grouped {total_hunks} staged diff hunk(s) into {count} logical commit(s). Unstaged changes stay untouched."
                            ),
                            commits: plan,
                            hunks: extracted_hunks,
                            can_apply: true,
                            recompose_head: false,
                            ungrouped_files,
                            warning,
                        });
                    }
                    Err(err) => {
                        app.finish_ai_generation("Could not parse AI commit plan", Some(err));
                    }
                },
                Err(err) => {
                    app.finish_ai_generation("Could not compose commits with AI", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn recompose_commit_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to recompose commits".into();
            self.error = false;
            return;
        }
        if self.ai_is_busy() {
            return;
        }
        if let Some(op) = self.repo.pending_operation {
            self.notice = format!(
                "Finish or abort the in-progress {} before recomposing commits with AI",
                op.name().to_lowercase()
            );
            self.error = true;
            return;
        }
        let Some(index) = self.selected else {
            return;
        };
        let Some(commit) = self.repo.commits.get(index) else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let single_parent = commit.parents.len() == 1;
        let is_merge = commit.parents.len() > 1;
        let expected_head = git::head_sha(&self.repo.root);
        let is_head = expected_head.as_deref() == Some(sha.as_str());
        let working_tree_clean = self.repo.files.is_empty();
        let can_apply = is_head && single_parent && working_tree_clean;
        let compose_root = self.repo.root.clone();
        let original_message = if commit.body.trim().is_empty() {
            commit.subject.clone()
        } else {
            format!("{}\n\n{}", commit.subject, commit.body.trim())
        };
        let files = git::commit_paths(&self.repo.root, &sha, false).unwrap_or_default();
        if files.is_empty() {
            self.notice = "This commit has no changed files to recompose".into();
            self.error = true;
            return;
        }
        let diff = git::commit_compose_diff(&self.repo.root, &sha).unwrap_or_default();
        let extracted_hunks = git::extract_diff_hunks(&diff, &files);
        if extracted_hunks.is_empty() {
            self.notice = "This commit has no diff hunks to recompose".into();
            self.error = true;
            return;
        }
        let hunk_summaries: Vec<(String, String, String)> = extracted_hunks
            .iter()
            .map(|h| (h.id.clone(), h.path.clone(), h.hunk_header.clone()))
            .collect();
        let annotated_diff = git::format_annotated_hunks_diff(&extracted_hunks);
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let listed_hunks = hunk_summaries.clone();
        let short_id = short.clone();
        let build = move |diff: &str| {
            ai::build_recompose_commit_prompt(
                &short_id,
                &original_message,
                &listed_hunks,
                diff,
                &instructions,
            )
        };
        self.spawn_ai_with_status(
            &format!("Recomposing commit {short}…"),
            move |status| ask_about_diff(&cfg, &annotated_diff, &root, status, build),
            move |app, res, _| match res {
                Ok((raw, warning)) => match ai::parse_composed_commits_response(&raw, &hunk_summaries) {
                    Ok(plan) => {
                        let used: std::collections::HashSet<&str> = plan
                            .iter()
                            .flat_map(|c| c.hunks.iter().map(String::as_str))
                            .collect();
                        let ungrouped_files: Vec<String> = hunk_summaries
                            .iter()
                            .filter(|(id, _, _)| !used.contains(id.as_str()))
                            .map(|(id, path, _)| format!("{id} ({path})"))
                            .collect();
                        let count = plan.len();
                        let total_hunks = extracted_hunks.len();
                        let subtitle = if can_apply {
                            format!(
                                "AI proposed splitting HEAD ({short}, {total_hunks} hunks) into {count} commit(s). Applying resets HEAD~1 and commits each hunk group."
                            )
                        } else if !is_head {
                            format!(
                                "AI proposed splitting commit {short} ({total_hunks} hunks) into {count} commit(s). Automatic apply is only available for HEAD."
                            )
                        } else if !working_tree_clean {
                            format!(
                                "AI proposed splitting HEAD ({short}, {total_hunks} hunks) into {count} commit(s). Commit or stash working-tree changes to apply automatically."
                            )
                        } else if is_merge {
                            format!(
                                "AI proposed splitting merge commit {short} into {count} commit(s). Merge commits cannot be recomposed automatically."
                            )
                        } else {
                            format!(
                                "AI proposed splitting root commit {short} into {count} commit(s)."
                            )
                        };
                        app.finish_ai_generation(
                            &format!("Proposed {count} recomposed commit(s) for {short}"),
                            None,
                        );
                        app.ai_compose = Some(AiComposeState {
                            repo_root: compose_root,
                            expected_head,
                            expected_index_tree: None,
                            committed_deltas: std::collections::HashMap::new(),
                            title: format!("Recompose Commit · {short}"),
                            subtitle,
                            commits: plan,
                            hunks: extracted_hunks,
                            can_apply,
                            recompose_head: can_apply,
                            ungrouped_files,
                            warning,
                        });
                    }
                    Err(err) => {
                        app.finish_ai_generation(
                            &format!("Could not parse recomposition plan for {short}"),
                            Some(err),
                        );
                    }
                },
                Err(err) => {
                    app.finish_ai_generation(
                        &format!("Could not recompose commit {short}"),
                        Some(err),
                    );
                }
            },
            cx,
        );
    }

    /// Where undo returns to: the commit, branch and staged files before a split.
    fn before_split(&self) -> Option<((String, String), git::Saved)> {
        Some((undo_point(&self.repo.root)?, git::save_index(&self.repo.root).ok()?))
    }

    /// Lets the refresh that follows a split add it to the undo list.
    fn record_split(&mut self, before: Option<((String, String), git::Saved)>) {
        let (Some((point, staged)), Some(task)) = (before, self.task.as_mut()) else {
            return;
        };
        if let Ok(after) = git::save_index(&self.repo.root) {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send((staged, after));
            task.undo_before = Some(point);
            task.saved = Some(rx);
        }
    }

    pub(crate) fn apply_ai_compose(&mut self) {
        if !self.real() || self.task.is_some() {
            return;
        }
        let Some(state) = self.ai_compose.take() else {
            return;
        };
        if !state.can_apply {
            return;
        }
        if state.repo_root != self.repo.root {
            let msg = "Repository changed since this AI commit plan was generated.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if git::head_sha(&self.repo.root) != state.expected_head {
            let msg = "HEAD changed since this AI commit plan was generated. Re-run Compose/Recompose.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if !state.recompose_head && state.expected_index_tree.is_some() {
            let current_index_tree = git::run(&self.repo.root, &["write-tree"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if current_index_tree != state.expected_index_tree {
                let msg = "Staged changes were modified since this AI commit plan was generated. Re-run Compose.";
                self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
                self.notice = msg.into();
                self.error = true;
                return;
            }
        }
        let before = self.before_split();
        let mut committed_deltas = state.committed_deltas;
        let groups: Vec<(String, String, Vec<String>)> = state
            .commits
            .into_iter()
            .map(|c| (c.summary, c.body, c.hunks))
            .collect();
        let (root, hunks, recompose, no_verify) =
            (self.repo.root.clone(), state.hunks, state.recompose_head, self.commit_no_verify);
        self.start_split(before, None, move || {
            let result = git::apply_composed_hunk_commits_with_state(
                &root, &hunks, &groups, recompose, no_verify, false, &mut committed_deltas,
            );
            let message = result.map(|n| {
                if recompose {
                    format!("Recomposed HEAD into {n} commit(s)")
                } else {
                    format!("Created {n} composed commit(s)")
                }
            });
            (message, committed_deltas)
        });
    }

    /// Makes the commits of a split in the background, because commit hooks can take long.
    fn start_split(
        &mut self,
        before: Option<((String, String), git::Saved)>,
        single: Option<ai::ComposedCommit>,
        act: impl FnOnce() -> (Result<String, String>, CommittedDeltas) + Send + 'static,
    ) {
        let toast = self.push_toast(ToastVariant::Loading, "Creating commits…", "", 0);
        let (tx, rx) = mpsc::channel();
        let (split_tx, split_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _task = tx; // The task is over when this is dropped.
            let _ = split_tx.send(act());
        });
        self.notice = "Creating commits".into();
        self.error = false;
        self.task = Some(Task {
            rx,
            label: "Create composed commits".into(),
            command: "git commit".into(),
            history_only: false,
            undo_before: None,
            undo_direction: 0,
            saved: None,
            retry_ctx: None,
            toast: Some(toast),
            cancel: None,
            request: None,
            aside: None,
            split: Some(Split { rx: split_rx, before, single }),
        });
    }

    /// Picks up the result of a split. The refresh that follows is an ordinary task.
    pub(crate) fn poll_split(&mut self) -> bool {
        let Some(split) = self.task.as_ref().and_then(|task| task.split.as_ref()) else { return false };
        let (result, deltas) = match split.rx.try_recv() {
            Ok((result, deltas)) => (result, Some(deltas)),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => (Err("Git operation stopped unexpectedly".into()), None),
        };
        let Some(task) = self.task.take() else { return false };
        self.toasts.retain(|shown| Some(shown.id) != task.toast);
        let Some(Split { before, single, .. }) = task.split else { return false };
        match single {
            None => self.split_finished(result, before),
            Some(commit) => self.single_split_finished(result, deltas, before, commit),
        }
        true
    }

    fn split_finished(&mut self, result: Result<String, String>, before: Option<((String, String), git::Saved)>) {
        match result {
            Ok(msg) => {
                self.show_toast(ToastVariant::Success, "AI Commit Compose", msg.clone(), 4500);
                self.start(&msg, self.repo.root.clone(), Vec::new(), true);
                self.record_split(before);
            }
            Err(err) => {
                self.show_toast(
                    ToastVariant::Error,
                    "AI Commit Compose failed",
                    err.clone(),
                    7000,
                );
                self.start("Reload", self.repo.root.clone(), Vec::new(), true);
                // Some of the commits may exist.
                self.record_split(before);
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn single_split_finished(
        &mut self,
        result: Result<String, String>,
        deltas: Option<CommittedDeltas>,
        before: Option<((String, String), git::Saved)>,
        commit: ai::ComposedCommit,
    ) {
        match result {
            Ok(msg) => {
                self.show_toast(ToastVariant::Success, "Commit created", msg.clone(), 4000);
                // The plan may have been closed in the meantime.
                if let Some(state) = &mut self.ai_compose {
                    state.commits.retain(|planned| planned.hunks != commit.hunks);
                    state.expected_head = git::head_sha(&self.repo.root);
                    state.committed_deltas = deltas.unwrap_or_default();
                    let remaining = state.commits.len();
                    state.subtitle = format!(
                        "{remaining} composed commit(s) remaining. Commit individually or apply all remaining below."
                    );
                    if remaining == 0 {
                        self.ai_compose = None;
                    }
                }
                self.start(&msg, self.repo.root.clone(), Vec::new(), true);
                self.record_split(before);
            }
            Err(err) => {
                self.show_toast(ToastVariant::Error, "Commit failed", err.clone(), 7000);
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn apply_ai_compose_single(&mut self, index: usize) {
        if !self.real() || self.task.is_some() {
            return;
        }
        let Some(state) = self.ai_compose.take() else {
            return;
        };
        if !state.can_apply || state.recompose_head || index >= state.commits.len() {
            self.ai_compose = Some(state);
            return;
        }
        if state.repo_root != self.repo.root {
            let msg = "Repository changed since this AI commit plan was generated.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if git::head_sha(&self.repo.root) != state.expected_head {
            let msg = "HEAD changed since this AI commit plan was generated. Re-run Compose.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if state.expected_index_tree.is_some() {
            let current_index_tree = git::run(&self.repo.root, &["write-tree"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if current_index_tree != state.expected_index_tree {
                let msg = "Staged changes were modified since this AI commit plan was generated. Re-run Compose.";
                self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
                self.notice = msg.into();
                self.error = true;
                return;
            }
        }
        let target = state.commits[index].clone();
        let groups = vec![(target.summary.clone(), target.body.clone(), target.hunks.clone())];
        let before = self.before_split();
        let keep_remaining_staged = state.commits.len() > 1;
        let (root, hunks, no_verify) = (self.repo.root.clone(), state.hunks.clone(), self.commit_no_verify);
        let mut committed_deltas = state.committed_deltas.clone();
        self.ai_compose = Some(state);
        self.start_split(before, Some(target.clone()), move || {
            let result = git::apply_composed_hunk_commits_with_state(
                &root, &hunks, &groups, false, no_verify, keep_remaining_staged, &mut committed_deltas,
            );
            (result.map(|_| format!("Committed \"{}\"", target.summary)), committed_deltas)
        });
    }

    pub(crate) fn review_selected_commit_ai(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.selected {
            self.review_commit_ai(index, cx);
        }
    }

    pub(crate) fn review_commit_ai(&mut self, commit_index: usize, cx: &mut Context<Self>) {
        let Some(commit) = self.repo.commits.get(commit_index) else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let context = format!(
            "Commit: {sha}\nCommit message:\n{}\n\n{}",
            commit.subject,
            commit.body.trim()
        );
        self.review_changes_ai(
            "Commit review",
            format!("commit {short} ({})", commit.subject),
            "this Git commit",
            context,
            move |root| {
                git::run(
                    root,
                    &[
                        "show",
                        "--format=",
                        "--diff-merges=first-parent",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-color",
                        &sha,
                        "--",
                    ],
                )
                .map(|patch| git::ReviewDiff {
                    patch,
                    warning: None,
                })
            },
            cx,
        );
    }

    pub(crate) fn review_staged_ai(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let context = path.as_ref().map_or_else(
            || "All staged changes".to_string(),
            |path| format!("Staged file: {path}"),
        );
        self.review_changes_ai(
            "Staged changes review",
            path.as_ref().map_or_else(
                || "staged changes".to_string(),
                |path| format!("staged changes to {path}"),
            ),
            "these staged Git changes",
            context,
            move |root| git::staged_review_diff(root, path.as_deref()),
            cx,
        );
    }

    pub(crate) fn explain_gitlab_mr_ai(&mut self, cx: &mut Context<Self>) {
        if self.ai_is_busy() {
            return;
        }
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return;
        };
        let (host, project) = (viewer.mr.host, viewer.project.clone());
        if !project.is_known(host) {
            return;
        }
        let cached_project = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project: open, .. }
                if open.host == host && open.id == project.id =>
            {
                Some((**open).clone())
            }
            _ => None,
        };
        let cfg = self.session.preferences.ai.clone();
        if !cfg.enabled || cfg.provider.is_agent() {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice =
                "Choose a local or hosted AI service in Preferences → AI to explain merge and pull requests."
                    .into();
            self.error = false;
            cx.notify();
            return;
        }

        let iid = viewer.mr.iid;
        let server_url = self.session.preferences.host(host).server_url.clone();
        let target = format!("{} {}", host.request(), viewer.mr.number());
        let result_title = format!("{} explanation · {}", if host == GitHost::GitHub { "Pull request" } else { "Merge request" }, viewer.mr.number());
        self.spawn_ai_with_status(
            &format!("Explaining {target}…"),
            move |status| {
                let account = Account::saved(host, &server_url)?;
                let details = match cached_project {
                    Some(p) => p,
                    None => account.project(&project)?,
                };
                let detail = account.merge_request(&project, iid)?;
                let changes = account.changes(&project, iid)?;
                let commits = account.commit_messages(&project, iid).ok();
                let (context, patch) =
                    gitlab::format_mr_explanation_input(&details, &detail, &changes, commits.as_ref());
                let instructions =
                    ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
                let (prompt, warning) = ai_limits::fit(&cfg, &patch, Some(&status), |diff| {
                    ai::build_explain_mr_prompt(host.request(), &context, diff, &instructions)
                });
                let warning = join_warnings([
                    gitlab::missing_patches(host, &changes),
                    commits.filter(|commits| commits.cut).map(|commits| {
                        format!("{} sent only the first {} commits, so the AI did not see the messages of the rest.", host.name(), commits.len())
                    }),
                    warning,
                ]);
                let response = ai::call_ai_with_status(&cfg, &prompt, None, Some(status))?;
                if response.trim().is_empty() {
                    return Err("The AI service returned an empty explanation.".into());
                }
                Ok((format!("# {}\n\n{}", detail.mr.title, response.trim()), warning))
            },
            move |app, result, _cx| match result {
                Ok((text, warning)) => {
                    app.finish_ai_generation(&format!("Explained {target}"), None);
                    app.open_ai_result_tab(&result_title, &text, warning);
                }
                Err(err) => {
                    app.finish_ai_generation(&format!("Could not explain {target}"), Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn review_gitlab_mr_ai(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return;
        };
        let mr = viewer.mr.clone();
        let loaded_changes = viewer.changes.as_deref();
        let (host, project) = (mr.host, viewer.project.clone());
        if !project.is_known(host) {
            return;
        }
        let server_url = self.session.preferences.host(host).server_url.clone();
        let target = format!("{} {} ({})", host.request_title(), mr.number(), mr.title);
        let (context, preloaded_patch) = if let Some(changes) = loaded_changes {
            let (ctx, patch) = gitlab::format_mr_review_input(&mr, changes);
            (ctx, Some(git::ReviewDiff { patch, warning: gitlab::missing_patches(host, changes) }))
        } else {
            let (ctx, _) = gitlab::format_mr_review_input(&mr, &[]);
            (ctx, None)
        };
        let mr_iid = mr.iid;
        let (title, subject) = match host {
            GitHost::GitLab => (
                "Merge Request Review (Local)",
                "this GitLab Merge Request (strictly local review; nothing is posted to GitLab)",
            ),
            GitHost::GitHub => (
                "Pull Request Review (Local)",
                "this GitHub Pull Request (strictly local review; nothing is posted to GitHub)",
            ),
        };
        self.review_changes_ai_impl(
            title,
            target,
            subject,
            context,
            false,
            move |_root| {
                if let Some(diff) = preloaded_patch {
                    return Ok(diff);
                }
                let changes = Account::saved(host, &server_url)?.changes(&project, mr_iid)?;
                let (_, patch) = gitlab::format_mr_review_input(&mr, &changes);
                Ok(git::ReviewDiff { patch, warning: gitlab::missing_patches(host, &changes) })
            },
            cx,
        );
    }

    pub(crate) fn review_changes_ai(
        &mut self,
        title: &'static str,
        target: String,
        subject: &'static str,
        context: String,
        load_diff: impl FnOnce(&str) -> Result<git::ReviewDiff, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.review_changes_ai_impl(title, target, subject, context, true, load_diff, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn review_changes_ai_impl(
        &mut self,
        title: &'static str,
        target: String,
        subject: &'static str,
        context: String,
        require_repo: bool,
        load_diff: impl FnOnce(&str) -> Result<git::ReviewDiff, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if (require_repo && !self.real()) || self.ai_is_busy() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = format!("Enable and configure AI in Preferences → AI to review {target}");
            self.error = false;
            cx.notify();
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let review_title = format!("Reviewing {target}…");
        self.spawn_ai_with_status(
            &review_title,
            move |status| {
                let diff = load_diff(&root)?;
                if diff.patch.trim().is_empty() {
                    return Err(diff.warning.unwrap_or_else(|| "There are no changes to review.".into()));
                }
                let context = match &diff.warning {
                    Some(warning) => format!("{context}\n\nThe patch below is incomplete. {warning}"),
                    None => context,
                };
                let instructions = ai::combine_instructions(&cfg.global_instructions, "");
                let (prompt, cut) = ai_limits::fit(&cfg, &diff.patch, Some(&status), |diff| {
                    ai::build_review_prompt(subject, &context, diff, &instructions)
                });
                let warning = join_warnings([diff.warning, cut]);
                let review = ai::call_review_ai_with_status(&cfg, &prompt, &root, Some(status))?;
                if review.trim().is_empty() {
                    return Err("The AI returned an empty review.".into());
                }
                Ok((review, warning))
            },
            move |app, result, _cx| match result {
                Ok((review, warning)) => {
                    app.finish_ai_generation(&format!("Reviewed {target}"), None);
                    let text = format!("# {}\n\n{}", capitalised(&target), review.trim());
                    app.open_ai_result_tab(title, &text, warning);
                }
                Err(err) => app.finish_ai_generation(&format!("Could not review {target}"), Some(err)),
            },
            cx,
        );
    }

}
