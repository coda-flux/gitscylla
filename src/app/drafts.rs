//! Keeps the commit message and undo history of each repository while another one is open.

use crate::*;

/// The commit message as it was last written to the repository's draft file.
#[derive(Default)]
pub(crate) struct SavedDraft {
    root: String,
    path: Option<std::path::PathBuf>,
    text: String,
    pub(super) checked: Option<std::time::Instant>,
    pub(super) problem: SaveProblem,
}

/// Why something could not be saved. The user is told once, however often it is tried again.
#[derive(Default)]
pub(crate) struct SaveProblem {
    error: Option<String>,
    told: bool,
}

impl SaveProblem {
    pub(crate) fn update(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => *self = Self::default(),
            Err(error) => self.error = Some(error),
        }
    }

    /// The error, if the user does not know about it yet.
    fn news(&mut self) -> Option<String> {
        let error = self.error.clone().filter(|_| !self.told)?;
        self.told = true;
        Some(error)
    }
}

/// Writes a whole file or leaves the old one as it was.
pub(crate) fn replace_file(path: &std::path::Path, contents: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    // The watcher knows by its name that a half-written draft is no change to the repository.
    let name = path.file_name().unwrap_or_default();
    let write = || {
        let mut file = tempfile::Builder::new().prefix(name).suffix(".tmp").tempfile_in(folder)?;
        file.write_all(contents)?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|error: std::io::Error| format!("{}: {error}", path.display()))
}

/// What only this window remembers about a repository that is not on screen.
#[derive(Default)]
pub(crate) struct ParkedRepo {
    /// An unfinished amend: the draft it replaced, then its summary and description.
    amend: Option<(AmendDraft, String, String)>,
    /// The commit message, if it could not be written to the draft file.
    unsaved: Option<(String, String)>,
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
            self.draft.problem = SaveProblem::default();
            return;
        }
        let Some(path) = &self.draft.path else { return };
        let result = if !text.is_empty() {
            replace_file(path, text.as_bytes())
        } else {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {error}", path.display())),
                _ => Ok(()),
            }
        };
        if result.is_ok() {
            self.draft.text = text;
        }
        self.draft.problem.update(result);
    }

    /// Saves the draft about once a second, so that a crash loses little. Also tries again to save
    /// settings that could not be saved. Returns whether there is something new to show.
    pub(crate) fn save_regularly(&mut self) -> bool {
        if self.draft.checked.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return false;
        }
        self.draft.checked = Some(std::time::Instant::now());
        self.save_draft();
        if self.settings_problem.borrow().error.is_some() {
            self.save();
        }
        self.report_unsaved()
    }

    fn report_unsaved(&mut self) -> bool {
        let draft = self.draft.problem.news().map(|error| ("Could not save the commit message", error));
        let settings = self.settings_problem.get_mut().news().map(|error| ("Could not save the settings", error));
        let problems: Vec<_> = draft.into_iter().chain(settings).collect();
        for (title, error) in &problems {
            let detail = format!("This will be lost if you quit GitScylla now. GitScylla keeps trying. {error}");
            self.push_toast(ToastVariant::Error, *title, detail, 20_000);
        }
        !problems.is_empty()
    }

    /// Call before another repository replaces the open one.
    pub(crate) fn park_repo(&mut self) {
        self.branch_cleanup = None;
        self.text_history = None;
        self.save_draft();
        self.report_unsaved();
        let summary = std::mem::take(&mut self.summary);
        let description = std::mem::take(&mut self.description);
        // An amend keeps the message that comes back after it.
        let unsaved = self.draft_before_amend.is_none() && self.draft.root == self.repo.root && {
            let saved = self.draft.text.split_once('\n').unwrap_or((&self.draft.text, ""));
            saved != (&summary, &description) && !(summary.trim().is_empty() && description.trim().is_empty())
        };
        let parked = ParkedRepo {
            unsaved: unsaved.then(|| (summary.clone(), description.clone())),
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
        let parked = self.parked.remove(root).unwrap_or_default();
        let (summary, description) = text.split_once('\n').unwrap_or((&text, ""));
        (self.summary, self.description) = parked.unsaved.unwrap_or((summary.to_owned(), description.to_owned()));
        self.undo_stack = parked.undo;
        self.redo_stack = parked.redo;
        self.stash_message = parked.stash_message;
        if let Some((draft, summary, description)) = parked.amend {
            self.draft_before_amend = Some(draft);
            self.summary = summary;
            self.description = description;
        }
        self.draft = SavedDraft { root: root.to_owned(), path, text, ..Default::default() };
    }
}
