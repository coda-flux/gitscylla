//! Repository change detection driven by operating-system file events.
//!
//! A native watcher follows the working directory and its `.git` folder, and
//! Git is asked for status only after an event, never on a timer. Events are batched, `.git` events after
//! a short window and working-tree events after a longer one. Paths Git
//! ignores and Git's own `*.lock` files are skipped.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Batch window for events inside the Git directory (refs, HEAD, index).
pub const GIT_DIR_DEBOUNCE: Duration = Duration::from_millis(200);
/// Batch window for events in the working tree.
pub const WORK_TREE_DEBOUNCE: Duration = Duration::from_millis(2000);

#[derive(Default)]
struct Ignored {
    files: HashSet<String>,
    dirs: Vec<String>,
}

impl Ignored {
    fn from_git_list(entries: Vec<String>) -> Self {
        let mut out = Ignored::default();
        for entry in entries {
            if let Some(dir) = entry.strip_suffix('/') {
                out.dirs.push(format!("{dir}/"));
            } else {
                out.files.insert(entry);
            }
        }
        out
    }

    fn contains(&self, rel: &str) -> bool {
        self.files.contains(rel)
            || self
                .dirs
                .iter()
                .any(|dir| rel.starts_with(dir.as_str()) || rel == dir.trim_end_matches('/'))
    }
}

struct Setup {
    git_dirs: Vec<PathBuf>,
}

pub struct RepoWatcher {
    pub root: String,
    watcher: RecommendedWatcher,
    rx: mpsc::Receiver<notify::Result<Event>>,
    root_paths: Vec<PathBuf>,
    git_dirs: Vec<PathBuf>,
    setup_rx: Option<mpsc::Receiver<Setup>>,
    ignored: Arc<Mutex<Option<Ignored>>>,
    due: Option<Instant>,
    /// Set when the operating system stops delivering events.
    pub error: Option<String>,
}

fn variants(path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    if let Ok(real) = path.canonicalize() {
        if real != path {
            out.push(real);
        }
    }
    out
}

fn relative_to(path: &Path, bases: &[PathBuf]) -> Option<String> {
    bases.iter().find_map(|base| {
        path.strip_prefix(base)
            .ok()
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
    })
}

fn reload_ignored(root: String, ignored: Arc<Mutex<Option<Ignored>>>) {
    std::thread::spawn(move || {
        let list = crate::git::ignored_paths(&root).unwrap_or_default();
        if let Ok(mut guard) = ignored.lock() {
            *guard = Some(Ignored::from_git_list(list));
        }
    });
}

impl RepoWatcher {
    pub fn start(root: &str) -> Result<Self, String> {
        let root_path = PathBuf::from(root);
        if !root_path.is_dir() {
            return Err(format!("{root} is not a folder"));
        }
        let (tx, rx) = mpsc::channel();
        let watcher = notify::recommended_watcher(tx).map_err(|err| err.to_string())?;
        let mut state = Self::new(root, watcher, rx);
        state.watcher.watch(&root_path, RecursiveMode::Recursive)
            .map_err(|err| err.to_string())?;
        // Resolve the real Git directories (linked worktrees keep refs
        // elsewhere) and the ignore list off the UI thread.
        let (setup_tx, setup_rx) = mpsc::channel();
        let setup_root = root.to_string();
        std::thread::spawn(move || {
            let git_dirs = crate::git::git_dirs(&setup_root).unwrap_or_default();
            let _ = setup_tx.send(Setup { git_dirs });
        });
        state.setup_rx = Some(setup_rx);
        state.refresh_ignored();
        Ok(state)
    }

    fn new(root: &str, watcher: RecommendedWatcher, rx: mpsc::Receiver<notify::Result<Event>>) -> Self {
        let root_path = Path::new(root);
        Self {
            root: root.to_string(),
            watcher,
            rx,
            root_paths: variants(root_path),
            git_dirs: variants(&root_path.join(".git")),
            setup_rx: None,
            ignored: Arc::new(Mutex::new(None)),
            due: None,
            error: None,
        }
    }

    fn finish_setup(&mut self) {
        let Some(rx) = &self.setup_rx else { return };
        let Ok(setup) = rx.try_recv() else { return };
        self.setup_rx = None;
        for dir in setup.git_dirs {
            let inside_root = relative_to(&dir, &self.root_paths).is_some()
                || dir
                    .canonicalize()
                    .ok()
                    .is_some_and(|real| relative_to(&real, &self.root_paths).is_some());
            if !inside_root {
                if let Err(err) = self.watcher.watch(&dir, RecursiveMode::Recursive) {
                    self.error = Some(err.to_string());
                }
            }
            for variant in variants(&dir) {
                if !self.git_dirs.contains(&variant) {
                    self.git_dirs.push(variant);
                }
            }
        }
    }

    fn schedule(&mut self, delay: Duration) {
        let at = Instant::now() + delay;
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Classifies one changed path. Returns the batch window it needs, or
    /// `None` when the path cannot affect what the app shows.
    fn classify(&mut self, path: &Path) -> Option<Duration> {
        if let Some(rel) = relative_to(path, &self.git_dirs) {
            let name = rel.rsplit('/').next().unwrap_or(&rel);
            if rel.ends_with(".lock") || rel.starts_with("lfs/tmp") || name.starts_with(crate::git::DRAFT_FILE) {
                return None;
            }
            if rel == "info/exclude" {
                reload_ignored(self.root.clone(), self.ignored.clone());
            }
            return Some(GIT_DIR_DEBOUNCE);
        }
        let rel = relative_to(path, &self.root_paths)?;
        if rel.is_empty() {
            return Some(WORK_TREE_DEBOUNCE);
        }
        if rel == ".gitignore" || rel.ends_with("/.gitignore") {
            reload_ignored(self.root.clone(), self.ignored.clone());
            return Some(WORK_TREE_DEBOUNCE);
        }
        if Path::new(&rel).file_name().is_some_and(|name| name == ".DS_Store") {
            return None;
        }
        if let Ok(guard) = self.ignored.lock() {
            if guard.as_ref().is_some_and(|ignored| ignored.contains(&rel)) {
                return None;
            }
        }
        Some(WORK_TREE_DEBOUNCE)
    }

    /// Reloads the cached `.gitignore` list off the UI thread.
    pub fn refresh_ignored(&self) {
        reload_ignored(self.root.clone(), self.ignored.clone());
    }

    /// Drains pending file events. Returns true once a batch of relevant
    /// changes has settled and the repository should be checked.
    pub fn take_due(&mut self) -> bool {
        self.finish_setup();
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Ok(event) => {
                    if event.need_rescan() {
                        self.schedule(GIT_DIR_DEBOUNCE);
                        continue;
                    }
                    if matches!(event.kind, EventKind::Access(_)) {
                        continue;
                    }
                    for path in &event.paths {
                        if let Some(delay) = self.classify(path) {
                            self.schedule(delay);
                        }
                    }
                }
                Err(err) => {
                    self.error = Some(err.to_string());
                    self.schedule(GIT_DIR_DEBOUNCE);
                }
            }
        }
        match self.due {
            Some(at) if Instant::now() >= at => {
                self.due = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Inject paths directly, without subscribing to unrelated OS events or
    // racing the initial asynchronous ignore scan against the test fixture.
    fn classifier(root: &str) -> RepoWatcher {
        let (tx, rx) = mpsc::channel();
        RepoWatcher::new(root, notify::recommended_watcher(tx).unwrap(), rx)
    }

    #[test]
    fn ignored_list_matches_files_and_folders() {
        let ignored = Ignored::from_git_list(vec!["target/".into(), "notes.log".into()]);
        assert!(ignored.contains("target/debug/app"));
        assert!(ignored.contains("target"));
        assert!(ignored.contains("notes.log"));
        assert!(!ignored.contains("src/main.rs"));
        assert!(!ignored.contains("targets.txt"));
    }

    #[test]
    fn watcher_skips_locks_and_ignored_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap().to_string();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let mut watcher = classifier(&root);
        *watcher.ignored.lock().unwrap() = Some(Ignored::from_git_list(vec!["target/".into()]));
        assert_eq!(watcher.classify(&dir.path().join(".git/index.lock")), None);
        for draft in ["GITSCYLLA_DRAFT", "GITSCYLLA_DRAFTa1b2c3.tmp", "worktrees/one/GITSCYLLA_DRAFTa1b2c3.tmp"] {
            assert_eq!(watcher.classify(&dir.path().join(".git").join(draft)), None, "{draft}");
        }
        assert_eq!(watcher.classify(&dir.path().join(".git/refs/heads/main")), Some(GIT_DIR_DEBOUNCE));
        assert_eq!(watcher.classify(&dir.path().join("target/debug/x")), None);
        assert_eq!(watcher.classify(&dir.path().join("src/lib.rs")), Some(WORK_TREE_DEBOUNCE));
    }

    #[test]
    fn refresh_ignored_reloads_gitignore_rules() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap().to_string();
        assert!(crate::git::run(&root, &["init"]).is_ok());
        std::fs::write(dir.path().join("gen.log"), "hello").unwrap();
        let mut watcher = classifier(&root);

        // Initially gen.log is not ignored.
        assert_eq!(watcher.classify(&dir.path().join("gen.log")), Some(WORK_TREE_DEBOUNCE));

        // Add *.log to .gitignore and trigger manual refresh_ignored().
        std::fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
        watcher.refresh_ignored();

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if watcher.classify(&dir.path().join("gen.log")).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(watcher.classify(&dir.path().join("gen.log")), None);
    }
}
