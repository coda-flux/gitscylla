//! The list of branches that are finished with.

use crate::*;

pub(crate) struct BranchCleanup {
    pub(crate) root: String,
    rx: Option<mpsc::Receiver<Result<git::FinishedBranches, String>>>,
    pub(crate) found: Result<git::FinishedBranches, String>,
    pub(crate) selected: HashSet<String>,
}

impl BranchCleanup {
    pub(crate) fn is_checking(&self) -> bool {
        self.rx.is_some()
    }

    pub(crate) fn chosen(&self) -> Vec<&git::FinishedBranch> {
        let branches = self.found.as_ref().map(|found| found.branches.as_slice()).unwrap_or_default();
        branches.iter().filter(|branch| self.selected.contains(&branch.name)).collect()
    }
}

impl App {
    pub(crate) fn open_branch_cleanup(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to clean up its branches".into();
            return;
        }
        let root = self.repo.root.clone();
        let remote = self.primary_remote();
        let preferred = self.session.preferences.default_branch_name.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        let path = root.clone();
        std::thread::spawn(move || {
            let _ = tx.send(git::finished_branches(&path, &remote, &preferred));
        });
        self.editing = None;
        self.branch_cleanup =
            Some(BranchCleanup { root, rx: Some(rx), found: Ok(Default::default()), selected: HashSet::new() });
    }

    pub(crate) fn poll_branch_cleanup(&mut self) -> bool {
        let Some(cleanup) = &mut self.branch_cleanup else { return false };
        if cleanup.root != self.repo.root {
            self.branch_cleanup = None;
            return true;
        }
        let Some(rx) = &cleanup.rx else { return false };
        cleanup.found = match rx.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("The check stopped unexpectedly.".into()),
        };
        cleanup.rx = None;
        // Only what is certainly over: a merged branch that is still on the server may be in use.
        cleanup.selected = cleanup
            .found
            .iter()
            .flat_map(|found| &found.branches)
            .filter(|branch| branch.gone && branch.is_safe())
            .map(|branch| branch.name.clone())
            .collect();
        true
    }

    /// Asks the server which branches still exist, then makes the list again.
    pub(crate) fn refresh_branch_cleanup(&mut self) {
        if self.remote_names().is_empty() {
            return self.open_branch_cleanup();
        }
        self.action("Fetch", &PullMode::FetchAll.args(true));
    }

    pub(crate) fn delete_finished_branches(&mut self) {
        if self.busy() {
            return;
        }
        let Some(cleanup) = &self.branch_cleanup else { return };
        let chosen: Vec<_> = cleanup.chosen().into_iter().map(|branch| (branch.name.clone(), branch.tip.clone())).collect();
        if chosen.is_empty() || cleanup.root != self.repo.root {
            return;
        }
        if let Err(error) = git::guard_branch_tips(&cleanup.root, &chosen) {
            self.push_toast(ToastVariant::Error, "Branches not deleted", error.clone(), 8_000);
            self.notice = error;
            self.error = true;
            return;
        }
        self.branch_cleanup = None;
        // Git itself still refuses a branch that is checked out or being rebased.
        let mut args = vec!["branch", "-D", "--"];
        args.extend(chosen.iter().map(|(name, _)| name.as_str()));
        self.action("Delete branches", &args);
    }
}
