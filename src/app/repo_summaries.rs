//! The branch and number of changes of repositories that are not open, read in the background.

use crate::*;

#[derive(Default)]
pub(crate) struct SummaryChecks {
    running: Vec<mpsc::Receiver<(String, Option<git::RepoSummary>)>>,
    waiting: HashSet<String>,
}

impl App {
    /// Reads the summaries again. The old ones stay visible until then.
    pub(crate) fn check_repo_summaries(&mut self, paths: Vec<String>) {
        let checks = &mut self.summary_checks;
        let paths: Vec<_> = paths.into_iter().filter(|path| checks.waiting.insert(path.clone())).collect();
        if paths.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for path in paths {
                let summary = std::path::Path::new(&path).exists().then(|| git::repo_summary(&path));
                if tx.send((path, summary)).is_err() {
                    return;
                }
            }
        });
        checks.running.push(rx);
    }

    pub(crate) fn poll_repo_summaries(&mut self) -> bool {
        let checks = &mut self.summary_checks;
        let mut changed = false;
        checks.running.retain(|rx| loop {
            match rx.try_recv() {
                Ok((path, summary)) => {
                    changed = true;
                    checks.waiting.remove(&path);
                    match summary {
                        Some(summary) => self.repo_summaries.insert(path, summary),
                        None => self.repo_summaries.remove(&path),
                    };
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        });
        if checks.running.is_empty() {
            checks.waiting.clear();
        }
        changed
    }

    pub(crate) fn is_checking_summary(&self, path: &str) -> bool {
        self.summary_checks.waiting.contains(path)
    }
}
