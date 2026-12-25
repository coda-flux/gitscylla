//! Keeps the commit message and undo history of each repository while another one is open.

use crate::*;

/// The commit message as it was last written to the repository's draft file.
#[derive(Default)]
pub(crate) struct SavedDraft {
    root: String,
    path: Option<std::path::PathBuf>,
    text: String,
    checked: Option<std::time::Instant>,
}

/// What only this window remembers about a repository that is not on screen.
#[derive(Default)]
pub(crate) struct ParkedRepo {
    /// An unfinished amend: the draft it replaced, then its summary and description.
    amend: Option<(AmendDraft, String, String)>,
    stash_message: String,
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
}

impl App {
    /// Writes the commit message to the draft file if it changed.
    pub(crate) fn save_draft(&mut self) {
        if !self.real() || self.draft.root != self.repo.root {
            return;
        }
        // While amending, the draft is the message that comes back afterwards.
        let (summary, description) = match &self.draft_before_amend {
            Some(draft) => (&draft.summary, &draft.description),
            None => (&self.summary, &self.description),
        };
        let text = if summary.trim().is_empty() && description.trim().is_empty() {
            String::new()
        } else {
            format!("{summary}\n{description}")
        };
        if text == self.draft.text {
            return;
        }
        if let Some(path) = &self.draft.path {
            let _ = if text.is_empty() { std::fs::remove_file(path) } else { std::fs::write(path, &text) };
        }
        self.draft.text = text;
    }

    /// Saves the draft about once a second, so that a crash loses little.
    pub(crate) fn save_draft_regularly(&mut self) {
        if self.draft.checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            self.draft.checked = Some(std::time::Instant::now());
            self.save_draft();
        }
    }

    /// Call before another repository replaces the open one.
    pub(crate) fn park_repo(&mut self) {
        self.branch_cleanup = None;
        self.save_draft();
        let summary = std::mem::take(&mut self.summary);
        let description = std::mem::take(&mut self.description);
        let parked = ParkedRepo {
            amend: self.draft_before_amend.take().map(|draft| (draft, summary, description)),
            stash_message: std::mem::take(&mut self.stash_message),
            undo: std::mem::take(&mut self.undo_stack),
            redo: std::mem::take(&mut self.redo_stack),
        };
        if self.real() {
            self.parked.insert(self.repo.root.clone(), parked);
        }
        self.draft = SavedDraft::default();
    }

    /// Call when the repository at `root` is opened, after `park_repo`.
    pub(crate) fn unpark_repo(&mut self, root: &str) {
        let path = git::draft_path(root);
        let text = path.as_ref().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
        let (summary, description) = text.split_once('\n').unwrap_or((&text, ""));
        self.summary = summary.to_owned();
        self.description = description.to_owned();
        let parked = self.parked.remove(root).unwrap_or_default();
        self.undo_stack = parked.undo;
        self.redo_stack = parked.redo;
        self.stash_message = parked.stash_message;
        if let Some((draft, summary, description)) = parked.amend {
            self.draft_before_amend = Some(draft);
            self.summary = summary;
            self.description = description;
        }
        self.draft = SavedDraft { root: root.to_owned(), path, text, checked: None };
    }
}
