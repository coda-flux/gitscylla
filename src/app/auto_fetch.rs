//! Fetching now and then without being asked. It stays out of the way of everything else.

use crate::*;

/// How long to wait after a repository is opened.
const SETTLE: Duration = Duration::from_secs(5);
/// Longest pause between attempts when they keep failing, unless the setting is longer.
const LONGEST: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Default)]
pub(crate) struct AutoFetch {
    running: Option<Running>,
    /// When each repository is next due, and how often it has failed in a row.
    due: HashMap<String, (std::time::Instant, u32)>,
    /// Repositories whose user knows that automatic fetching does not work.
    reported: HashSet<String>,
}

struct Running {
    root: String,
    rx: mpsc::Receiver<Result<bool, String>>,
    cancel: git::Cancel,
}

impl App {
    /// Starts an automatic fetch when it is due, and picks up the result of the last one.
    pub(crate) fn poll_auto_fetch(&mut self) {
        if let Some(running) = &self.auto_fetch.running {
            let result = match running.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("The automatic fetch stopped unexpectedly".into()),
            };
            let root = self.auto_fetch.running.take().unwrap().root;
            self.auto_fetched(root, result);
        }
        let interval = Duration::from_secs(u64::from(self.session.preferences.auto_fetch_minutes) * 60);
        if interval.is_zero() || !self.real() || self.shot.is_some() || self.task.is_some() || self.fetch.is_some() {
            return;
        }
        let root = self.repo.root.clone();
        let now = std::time::Instant::now();
        let (due, _) = *self.auto_fetch.due.entry(root.clone()).or_insert((now + SETTLE, 0));
        if now < due {
            return;
        }
        if self.remote_names().is_empty() {
            self.auto_fetch.due.insert(root, (now + SETTLE * 6, 0));
            return;
        }
        let args = PullMode::FetchAll.args(self.session.preferences.auto_prune);
        let cancel = git::Cancel::default();
        let watched = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let path = root.clone();
        std::thread::spawn(move || {
            watched.watch_this_thread();
            // Another window, a terminal, or an earlier session may have fetched already.
            let recent = git::last_fetch(&path).is_some_and(|age| age < interval);
            let _ = tx.send(if recent { Ok(false) } else { git::fetch_quietly(&path, &args).map(|_| true) });
        });
        self.auto_fetch.running = Some(Running { root, rx, cancel });
    }

    fn auto_fetched(&mut self, root: String, result: Result<bool, String>) {
        let interval = Duration::from_secs(u64::from(self.session.preferences.auto_fetch_minutes.max(1)) * 60);
        let failures = self.auto_fetch.due.get(&root).map_or(0, |(_, failures)| *failures);
        let here = self.repo.root == root;
        let (wait, failures) = match &result {
            // Only the age of the last fetch was checked, so look again soon.
            Ok(false) => (Duration::from_secs(60).min(interval), 0),
            Ok(true) => (interval, 0),
            Err(_) => ((interval * 2u32.pow((failures + 1).min(8))).min(LONGEST).max(interval), failures + 1),
        };
        self.auto_fetch.due.insert(root.clone(), (std::time::Instant::now() + wait, failures));
        if here && !matches!(result, Ok(false)) {
            // Even a failed fetch may have updated some branches.
            self.bg_sync_rx = None;
            self.sync_retry_at = Some(std::time::Instant::now());
        }
        match result {
            Ok(_) => {
                self.auto_fetch.reported.remove(&root);
            }
            // Being offline is normal. A refused sign-in needs the user.
            Err(error) if git::was_refused(&error) && self.auto_fetch.reported.insert(root.clone()) => {
                self.push_toast(
                    ToastVariant::Info,
                    "Automatic fetch needs your attention",
                    format!("The server refused access for {}. Choose Pull → Fetch All to sign in.", git::name(&root)),
                    12_000,
                );
            }
            Err(_) => {}
        }
    }

    /// Applies a new interval now, not after the old one has passed.
    pub(crate) fn auto_fetch_setting_changed(&mut self) {
        if self.session.preferences.auto_fetch_minutes == 0 {
            self.stop_auto_fetch();
        }
        self.auto_fetch.due.clear();
    }

    /// Stops an automatic fetch, because the user wants to do something with a remote.
    pub(crate) fn stop_auto_fetch(&mut self) {
        let Some(running) = self.auto_fetch.running.take() else { return };
        running.cancel.request();
        // It normally ends within a few hundredths of a second, and then its locks are gone.
        let _ = running.rx.recv_timeout(Duration::from_secs(3));
        self.auto_fetch.due.insert(running.root, (std::time::Instant::now() + Duration::from_secs(60), 0));
    }

    #[cfg(test)]
    pub(crate) fn auto_fetch_running(&self) -> bool {
        self.auto_fetch.running.is_some()
    }

    #[cfg(test)]
    pub(crate) fn auto_fetch_now(&mut self) {
        self.auto_fetch_due_in(Duration::ZERO);
    }

    #[cfg(test)]
    pub(crate) fn auto_fetch_due_in(&mut self, wait: Duration) {
        self.auto_fetch.due.insert(self.repo.root.clone(), (std::time::Instant::now() + wait, 0));
    }

    #[cfg(test)]
    pub(crate) fn auto_fetch_wait(&self) -> Option<Duration> {
        let (due, _) = self.auto_fetch.due.get(&self.repo.root)?;
        Some(due.saturating_duration_since(std::time::Instant::now()))
    }
}
