//! Resolving the conflicts of a whole merge or rebase with AI: starting, reviewing and applying a plan.

use crate::ai_merge::{resolve, Change, Plan, Request};
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct AiMergeState {
    pub(crate) plan: Option<Plan>,
    /// The review is on screen. A closed review keeps its plan.
    pub(crate) open: bool,
    pub(crate) guidance: String,
    pub(crate) job: Option<Job>,
    /// The repository whose rebase is being followed: the next stop is resolved without asking again.
    follow: Option<String>,
    /// What was decided earlier in the operation that started at this commit.
    decisions: (Option<String>, Vec<String>),
}

pub(crate) struct Job {
    root: String,
    status: mpsc::Receiver<String>,
    result: mpsc::Receiver<Result<Plan, String>>,
    pub(crate) cancelled: Arc<AtomicBool>,
}

const TITLE: &str = "Resolving conflicts with AI";

impl App {
    /// The plan for the repository on screen.
    pub(crate) fn ai_merge_plan(&self) -> Option<&Plan> {
        self.ai_merge.plan.as_ref().filter(|plan| self.real() && plan.root == self.repo.root)
    }

    pub(crate) fn ai_merge_running(&self) -> bool {
        self.ai_merge.job.is_some()
    }

    pub(crate) fn ai_merge_open(&self) -> bool {
        self.ai_merge.open && self.ai_merge_plan().is_some()
    }

    /// The button's one action: start, cancel, or show the finished plan.
    pub(crate) fn toggle_ai_merge(&mut self) {
        if self.ai_merge_running() {
            self.cancel_ai_merge();
        } else if self.ai_merge_plan().is_some_and(|plan| git::head_sha(&plan.root) == plan.head) {
            self.ai_merge.open = true;
        } else {
            self.start_ai_merge(false);
        }
    }

    /// Asks for a plan. `again` sends the last plan along with the user's wishes.
    pub(crate) fn start_ai_merge(&mut self, again: bool) {
        if !self.real() || self.task.is_some() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and choose a service in Preferences → AI to resolve conflicts with it".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            self.notice = "Wait for the current AI request to finish first.".into();
            self.error = true;
            return;
        }
        if !self.repo.has_conflicts() {
            self.notice = "No merge conflicts in this repository".into();
            self.error = false;
            return;
        }
        let root = self.repo.root.clone();
        let start = self.repo.pending_operation.and_then(|operation| git::operation_start(&root, operation)).map(|(head, _)| head);
        if start.is_none() || self.ai_merge.decisions.0 != start {
            self.ai_merge.decisions = (start, Vec::new());
        }
        let previous = self.ai_merge_plan().filter(|_| again).map(|plan| plan.answer.clone()).unwrap_or_default();
        let request = Request {
            root: root.clone(),
            config: self.session.preferences.ai.clone(),
            guidance: if again { self.ai_merge.guidance.clone() } else { String::new() },
            previous,
            decisions: self.ai_merge.decisions.1.clone(),
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let (status_tx, status) = mpsc::channel();
        let (tx, result) = mpsc::channel();
        let stop = cancelled.clone();
        let reporter: ai::StatusReporter = {
            let status_tx = std::sync::Mutex::new(status_tx);
            Arc::new(move |text| {
                if let Ok(status_tx) = status_tx.lock() {
                    let _ = status_tx.send(text);
                }
            })
        };
        std::thread::spawn(move || {
            let _ = tx.send(resolve(&request, reporter, stop));
        });
        self.ai_merge.open = false;
        self.ai_merge.job = Some(Job { root, status, result, cancelled });
        self.start_ai_generation(TITLE);
    }

    pub(crate) fn cancel_ai_merge(&mut self) {
        if let Some(job) = self.ai_merge.job.take() {
            // The request itself cannot be stopped, but its answer is dropped and nothing more is sent.
            job.cancelled.store(true, Ordering::Relaxed);
            self.ai_busy = false;
            if let Some(id) = self.ai_generation_toast.take() {
                self.toasts.retain(|toast| toast.id != id);
            }
            self.notice = "Cancelled. Nothing was changed.".into();
            self.error = false;
        }
    }

    pub(crate) fn poll_ai_merge(&mut self) -> bool {
        let mut changed = self.follow_ai_merge();
        // Files resolved in another way no longer need the plan.
        if self.task.is_none() && self.ai_merge_plan().is_some() {
            let conflicted: HashSet<String> = self.repo.files.iter().filter(|file| file.is_conflicted()).map(|file| file.path.clone()).collect();
            let operation = self.repo.pending_operation;
            if let Some(plan) = &mut self.ai_merge.plan {
                let before = plan.files.len() + plan.left.len();
                plan.files.retain(|file| file.is_follow_up() || conflicted.contains(&file.path));
                changed |= plan.files.len() + plan.left.len() != before;
                let done = !self.ai_merge.open && plan.files.iter().all(|file| file.is_follow_up());
                if done || plan.operation != operation || (conflicted.is_empty() && plan.files.is_empty()) {
                    self.ai_merge.plan = None;
                    self.ai_merge.open = false;
                    changed = true;
                }
            }
        }
        let Some(job) = &self.ai_merge.job else { return changed };
        if let Some(status) = job.status.try_iter().last() {
            self.update_ai_generation_status(&status);
            changed = true;
        }
        let Some(job) = &self.ai_merge.job else { return changed };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => Err("The AI task ended unexpectedly.".into()),
        };
        let root = job.root.clone();
        self.ai_merge.job = None;
        match result {
            Ok(plan) => {
                let title = if root == self.repo.root {
                    format!("AI resolved {} for you to review", count(plan.files.len(), "file"))
                } else {
                    format!("AI resolutions are ready in {}", root.rsplit('/').next().unwrap_or(&root))
                };
                self.finish_ai_generation(&title, None);
                self.ai_merge.guidance.clear();
                self.ai_merge.plan = Some(plan);
                // Never cover unsaved work or another window that is open.
                self.ai_merge.open = root == self.repo.root && !self.has_modal_open() && !self.settings;
            }
            Err(error) => self.finish_ai_generation("Could not resolve the conflicts", Some(error)),
        }
        true
    }

    /// After "Apply & Continue", the next stop of the same rebase is sent to the AI at once.
    fn follow_ai_merge(&mut self) -> bool {
        if self.task.is_some() || self.ai_merge.follow.is_none() {
            return false;
        }
        let root = self.ai_merge.follow.take();
        if root.as_deref() == Some(self.repo.root.as_str()) && self.repo.pending_operation.is_some() && self.repo.has_conflicts() {
            self.start_ai_merge(false);
            return true;
        }
        false
    }

    /// Every conflict has an accepted answer, so the operation could go on.
    pub(crate) fn ai_merge_covers_all(&self) -> bool {
        self.ai_merge_plan().is_some_and(|plan| {
            self.repo.non_utf8_conflicts == 0
                && self.repo.files.iter().filter(|file| file.is_conflicted()).all(|file| {
                    plan.files.iter().any(|planned| planned.selected && !planned.is_follow_up() && planned.path == file.path)
                })
        })
    }

    pub(crate) fn apply_ai_merge(&mut self, go_on: bool) {
        if self.task.is_some() || self.ai_busy || (go_on && !self.ai_merge_covers_all()) || self.guard_merge_draft() {
            return;
        }
        let Some(mut plan) = self.ai_merge_plan().cloned() else { return };
        let (chosen, rest): (Vec<_>, Vec<_>) = plan.files.into_iter().partition(|file| file.selected);
        if chosen.is_empty() {
            self.notice = "Select at least one file to apply.".into();
            self.error = true;
            return;
        }
        let root = plan.root.clone();
        // Check everything first, so that a stale plan changes nothing at all.
        let checked = if git::head_sha(&root) == plan.head {
            chosen.iter().try_for_each(|file| file.check(&root))
        } else {
            Err("The repository moved to another commit since the AI looked at it. Ask again.".into())
        };
        if let Err(error) = checked {
            self.fail_ai_merge(error);
            return;
        }
        self.merge = None;
        let mut notes = Vec::new();
        let mut waiting = chosen.into_iter();
        let mut failure = None;
        for file in waiting.by_ref() {
            match file.apply(&root) {
                Ok(note) => {
                    if let Some(note) = note {
                        let message = format!("{} is resolved, but its folder still has another version. {note}", file.path);
                        self.show_toast(ToastVariant::Info, "Submodule folder not updated", message, 10_000);
                    }
                    notes.push(format!("- {}: {}", file.path, file.why));
                }
                Err(error) => {
                    failure = Some((file, error));
                    break;
                }
            }
        }
        if !notes.is_empty() {
            self.ai_merge.decisions.1.push(format!("{}\n{}\n{}", plan.step, plan.summary, notes.join("\n")));
        }
        let done = notes.len();
        plan.files = Vec::new();
        let error = failure.map(|(file, error)| {
            plan.files.push(file);
            error
        });
        plan.files.extend(waiting);
        plan.files.extend(rest);
        self.ai_merge.open = error.is_some();
        self.ai_merge.plan = (!plan.files.is_empty()).then_some(plan);
        if let Some(error) = error {
            self.action("Resolve conflict", &[]);
            self.fail_ai_merge(format!("Applied {}, then stopped. {error}", count(done, "file")));
            return;
        }
        self.show_toast(ToastVariant::Success, "AI Resolutions Applied", format!("Saved and staged {}", count(done, "file")), 4000);
        if go_on && self.repo.pending_operation.is_some() {
            self.ai_merge.plan = None;
            self.ai_merge.follow = Some(root);
            self.continue_operation();
        } else {
            self.action("Resolve conflict", &[]);
        }
    }

    fn fail_ai_merge(&mut self, error: String) {
        self.show_toast(ToastVariant::Error, "Cannot Apply AI Resolutions", error.clone(), 8000);
        self.notice = error;
        self.error = true;
    }

    /// Opens the AI's version in the conflict editor, to be changed and saved by hand.
    pub(crate) fn edit_ai_resolution(&mut self, path: &str) {
        let edit = self.ai_merge_plan().and_then(|plan| {
            plan.files.iter().find(|file| file.path == path).and_then(|file| match &file.change {
                Change::Conflicts { edit, .. } => Some(edit.clone()),
                _ => None,
            })
        });
        let Some(edit) = edit else { return };
        if self.task.is_some() || self.guard_draft() {
            return;
        }
        if let Err(error) = edit.check(&self.repo.root) {
            self.fail_ai_merge(format!("{path}: {error}"));
            return;
        }
        self.working_tree();
        self.merge = Some(*edit);
        self.ai_merge.open = false;
    }

    pub(crate) fn continue_operation(&mut self) {
        if let Some(operation) = self.repo.pending_operation {
            self.action(
                &format!("Continue {}", operation.name()),
                &["-c", "core.editor=true", operation.command(), "--continue"],
            );
        }
    }
}

pub(crate) fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}
