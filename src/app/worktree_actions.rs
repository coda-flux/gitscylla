//! Adding, opening and removing linked worktrees.

use crate::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum WorktreeMode {
    #[default]
    NewBranch,
    Existing,
    Detached,
}

/// The parts of the “Add worktree” form that other dialogs do not have.
/// The new branch's name is the dialog's `value` and the folder is its `extra`.
#[derive(Default)]
pub(crate) struct WorktreeForm {
    pub(crate) mode: WorktreeMode,
    /// A full ref name, or a commit id.
    pub(crate) start: String,
    pub(crate) search: String,
    /// New folders are suggested inside this one.
    pub(crate) parent: String,
    /// The last folder suggested. The user changed it if the dialog holds another one.
    pub(crate) suggested: String,
    pub(crate) keep_closed: bool,
    /// Why it cannot be created yet. Empty when something is simply not filled in.
    pub(crate) problem: Option<String>,
    pub(crate) note: Option<&'static str>,
    /// What Git said about the last try.
    pub(crate) failure: Option<String>,
    checked_name: Option<(String, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorktreeRef {
    pub(crate) reference: String,
    pub(crate) label: String,
    pub(crate) kind: &'static str,
    /// The worktree that already has this branch checked out.
    pub(crate) used_by: Option<git::Worktree>,
}

/// A ref the way people read it.
pub(crate) fn short_ref(reference: &str) -> String {
    ["refs/heads/", "refs/remotes/", "refs/tags/"]
        .iter()
        .find_map(|prefix| reference.strip_prefix(prefix))
        .map_or_else(|| reference.chars().take(7).collect(), str::to_owned)
}

/// One plain folder name for a branch such as `feature/login`.
pub(crate) fn worktree_folder_name(branch: &str) -> String {
    let name: String = branch
        .chars()
        .map(|ch| if ch.is_whitespace() || ch.is_control() || "/\\:*?\"<>|".contains(ch) { '-' } else { ch })
        .collect();
    name.trim_matches(['-', '.']).to_owned()
}

fn same_folder(a: &str, b: &str) -> bool {
    a == b || matches!((Path::new(a).canonicalize(), Path::new(b).canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn typed_folder(text: &str) -> String {
    platform::expand_tilde(text.trim())
}

impl App {
    /// The folder of the main worktree, which is the same whichever worktree is open.
    fn main_worktree(&self) -> &str {
        self.repo.worktrees.iter().find(|tree| tree.main).map_or(&self.repo.root, |tree| &tree.path)
    }

    fn default_worktree_parent(&self) -> String {
        let main = Path::new(self.main_worktree());
        let name = main.file_name().and_then(|name| name.to_str()).unwrap_or("repository");
        let name = name.strip_suffix(".git").filter(|name| !name.is_empty()).unwrap_or(name);
        main.with_file_name(format!("{name}-worktrees")).to_string_lossy().into_owned()
    }

    /// Another worktree that has this branch checked out.
    pub(crate) fn worktree_using(&self, branch: &str) -> Option<&git::Worktree> {
        self.repo
            .worktrees
            .iter()
            .find(|tree| tree.path != self.repo.root && tree.branch.as_deref() == Some(branch))
    }

    /// The local name of a remote branch, such as `topic` for `origin/topic`.
    fn local_name_of(&self, remote_branch: &str) -> String {
        self.remote_names()
            .iter()
            .filter_map(|remote| remote_branch.strip_prefix(remote.as_str())?.strip_prefix('/'))
            .min_by_key(|name| name.len())
            .or_else(|| remote_branch.split_once('/').map(|(_, name)| name))
            .unwrap_or(remote_branch)
            .to_owned()
    }

    /// Everything a new worktree can start from, narrowed by the search.
    pub(crate) fn worktree_refs(&self, form: &WorktreeForm) -> Vec<WorktreeRef> {
        let existing = form.mode == WorktreeMode::Existing;
        let entry = |prefix: &str, name: &String, kind| WorktreeRef {
            reference: format!("{prefix}{name}"),
            label: name.clone(),
            kind,
            used_by: None,
        };
        let search = form.search.trim().to_lowercase();
        let mut refs: Vec<_> = self
            .repo
            .branches
            .iter()
            .map(|name| WorktreeRef {
                used_by: self
                    .repo
                    .worktrees
                    .iter()
                    .find(|tree| existing && tree.branch.as_ref() == Some(name))
                    .cloned(),
                ..entry("refs/heads/", name, "")
            })
            .chain(
                self.repo
                    .remote_branches
                    .iter()
                    .filter(|name| !existing || !self.repo.branches.contains(&self.local_name_of(name)))
                    .map(|name| entry("refs/remotes/", name, "remote")),
            )
            .chain(self.repo.tags.iter().filter(|_| !existing).map(|name| entry("refs/tags/", name, "tag")))
            .filter(|item| item.label.to_lowercase().contains(&search))
            .collect();
        if !existing && (4..=64).contains(&search.len()) && search.chars().all(|ch| ch.is_ascii_hexdigit()) {
            refs.push(WorktreeRef { reference: search.clone(), label: search, kind: "commit", used_by: None });
        }
        refs
    }

    fn current_start(&self) -> String {
        git::current_branch(&self.repo.root)
            .map(|branch| format!("refs/heads/{branch}"))
            .or_else(|| git::head_sha(&self.repo.root))
            .unwrap_or_default()
    }

    /// `start` is a full ref name or a commit id. Empty means the current branch.
    pub(crate) fn open_worktree_form(&mut self, start: &str) {
        let start = if start.is_empty() { self.current_start() } else { start.to_owned() };
        // Use the chosen branch itself where Git allows it, and offer a new one where it does not.
        let free = if let Some(branch) = start.strip_prefix("refs/heads/") {
            !self.repo.worktrees.iter().any(|tree| tree.branch.as_deref() == Some(branch))
        } else {
            start.strip_prefix("refs/remotes/")
                .is_some_and(|name| !self.repo.branches.contains(&self.local_name_of(name)))
        };
        let parent = self
            .session
            .worktree_folders
            .get(self.main_worktree())
            .cloned()
            .unwrap_or_else(|| self.default_worktree_parent());
        self.dialog = Some(Dialog {
            kind: "Add worktree".into(),
            repository: Some(self.repo.root.clone()),
            worktree: Some(WorktreeForm {
                mode: if free { WorktreeMode::Existing } else { WorktreeMode::NewBranch },
                start,
                parent,
                ..WorktreeForm::default()
            }),
            ..Dialog::default()
        });
        self.focus_worktree_field(if free { Field::WorktreeSearch } else { Field::Value });
        self.sync_worktree_form();
    }

    fn focus_worktree_field(&mut self, field: Field) {
        let end = self.field_text(field).map_or(0, str::len);
        self.editing = Some(field);
        self.cursor = end;
        self.selection_anchor = end;
    }

    pub(crate) fn set_worktree_mode(&mut self, mode: WorktreeMode) {
        let current = self.current_start();
        let Some(mut form) = self.dialog.as_mut().and_then(|dialog| dialog.worktree.take()) else { return };
        form.mode = mode;
        form.search.clear();
        form.failure = None;
        if mode == WorktreeMode::Existing {
            // Keep the choice only if it is a branch that can be checked out.
            if !self.worktree_refs(&form).iter().any(|item| item.reference == form.start && item.used_by.is_none()) {
                form.start.clear();
            }
        } else if form.start.is_empty() {
            form.start = current;
        }
        if let Some(dialog) = self.dialog.as_mut() {
            dialog.worktree = Some(form);
        }
        self.focus_worktree_field(if mode == WorktreeMode::NewBranch { Field::Value } else { Field::WorktreeSearch });
        self.sync_worktree_form();
    }

    pub(crate) fn choose_worktree_start(&mut self, reference: &str) {
        let reference = if reference.starts_with("refs/") {
            reference.to_owned()
        } else {
            let commit = format!("{reference}^{{commit}}");
            match git::run(&self.repo.root, &["rev-parse", "--verify", "--end-of-options", &commit]) {
                Ok(id) => id.trim().to_owned(),
                Err(_) => {
                    self.notice = format!("There is no commit {reference}.");
                    self.error = true;
                    return;
                }
            }
        };
        if let Some(form) = self.dialog.as_mut().and_then(|dialog| dialog.worktree.as_mut()) {
            form.start = reference;
            form.failure = None;
        }
        self.sync_worktree_form();
    }

    pub(crate) fn set_worktree_parent(&mut self, parent: String) {
        if let Some(dialog) = self.dialog.as_mut() {
            if let Some(form) = dialog.worktree.as_mut() {
                form.parent = parent;
                form.suggested.clone_from(&dialog.extra); // Replaces a folder typed by hand.
            }
        }
        self.sync_worktree_form();
    }

    /// Keeps the suggested folder and the checks up to date with what is filled in.
    pub(crate) fn sync_worktree_form(&mut self) {
        let Some(mut dialog) = self.dialog.take() else { return };
        if let Some(mut form) = dialog.worktree.take() {
            let branch = match form.mode {
                WorktreeMode::NewBranch => dialog.value.trim().to_owned(),
                WorktreeMode::Existing => match form.start.strip_prefix("refs/remotes/") {
                    Some(name) => self.local_name_of(name),
                    None => form.start.strip_prefix("refs/heads/").unwrap_or_default().to_owned(),
                },
                WorktreeMode::Detached => short_ref(&form.start),
            };
            if dialog.extra == form.suggested {
                form.suggested = self.suggest_worktree_folder(&form.parent, &branch);
                dialog.extra.clone_from(&form.suggested);
            }
            let folder = typed_folder(&dialog.extra);
            form.problem = self.worktree_problem(&mut form, &branch, &folder);
            form.note = self
                .repo
                .worktrees
                .iter()
                .any(|tree| !tree.bare && Path::new(&folder).starts_with(&tree.path))
                .then_some("This folder is inside a worktree, where it shows up as untracked unless it is ignored.");
            dialog.worktree = Some(form);
        }
        self.dialog = Some(dialog);
    }

    fn suggest_worktree_folder(&self, parent: &str, branch: &str) -> String {
        let name = worktree_folder_name(branch);
        if name.is_empty() {
            return String::new();
        }
        let taken = |folder: &PathBuf| {
            folder.exists() || self.repo.worktrees.iter().any(|tree| Path::new(&tree.path) == folder)
        };
        let parent = Path::new(parent);
        std::iter::once(parent.join(&name))
            .chain((2..1000).map(|n| parent.join(format!("{name}-{n}"))))
            .find(|folder| !taken(folder))
            .unwrap_or_else(|| parent.join(&name))
            .to_string_lossy()
            .into_owned()
    }

    fn worktree_problem(&self, form: &mut WorktreeForm, branch: &str, folder: &str) -> Option<String> {
        if !self.repo.has_head {
            return Some("Make a first commit before adding a worktree.".into());
        }
        match form.mode {
            WorktreeMode::NewBranch => {
                if branch.is_empty() {
                    return Some(String::new());
                }
                if self.repo.branches.iter().any(|name| name == branch) {
                    return Some(format!("Branch {branch} already exists. Use “Existing branch” to check it out."));
                }
                if form.checked_name.as_ref().is_none_or(|(name, _)| name != branch) {
                    form.checked_name = Some((branch.to_owned(), git::is_valid_branch_name(branch)));
                }
                if form.checked_name.as_ref().is_some_and(|(_, valid)| !valid) {
                    return Some("Git does not allow this branch name.".into());
                }
            }
            WorktreeMode::Existing if branch.is_empty() => return Some(String::new()),
            WorktreeMode::Existing => {
                if let Some(tree) = self.repo.worktrees.iter().find(|tree| tree.branch.as_deref() == Some(branch)) {
                    return Some(if tree.path == self.repo.root {
                        format!("{branch} is checked out here. Choose another branch, or make a new one from it.")
                    } else {
                        format!("{branch} is already checked out in {}.", tree.path)
                    });
                }
            }
            WorktreeMode::Detached => {}
        }
        if form.start.is_empty() {
            return Some("Choose where to start.".into());
        }
        let path = Path::new(folder);
        if folder.is_empty() {
            return Some("Choose a folder.".into());
        }
        if !path.is_absolute() {
            return Some("Enter a full path, or one that starts with ~/.".into());
        }
        if self.repo.worktrees.iter().any(|tree| Path::new(&tree.path) == path) {
            return Some("A worktree is already registered in this folder.".into());
        }
        if path.is_file() || path.read_dir().is_ok_and(|mut entries| entries.next().is_some()) {
            return Some("This folder already exists and is not empty.".into());
        }
        if path.ancestors().skip(1).find(|parent| parent.exists()).is_some_and(|parent| !parent.is_dir()) {
            return Some("Part of this path is a file, not a folder.".into());
        }
        None
    }

    /// Returns true when the key was used.
    pub(crate) fn worktree_form_key(&mut self, field: Field, key: &str, shift: bool) -> bool {
        let Some(form) = self.dialog.as_ref().and_then(|dialog| dialog.worktree.as_ref()) else { return false };
        match key {
            "tab" => {
                let fields: &[Field] = if form.mode == WorktreeMode::NewBranch {
                    &[Field::Value, Field::WorktreeSearch, Field::Extra]
                } else {
                    &[Field::WorktreeSearch, Field::Extra]
                };
                let at = fields.iter().position(|item| *item == field).unwrap_or(0);
                let step = if shift { fields.len() - 1 } else { 1 };
                self.focus_worktree_field(fields[(at + step) % fields.len()]);
            }
            "enter" if field == Field::WorktreeSearch && !form.search.trim().is_empty() => {
                let first = self.worktree_refs(form).into_iter().find(|item| item.used_by.is_none());
                if let Some(first) = first {
                    self.choose_worktree_start(&first.reference);
                    if let Some(form) = self.dialog.as_mut().and_then(|dialog| dialog.worktree.as_mut()) {
                        form.search.clear();
                    }
                    self.focus_worktree_field(Field::WorktreeSearch);
                }
            }
            "enter" => {
                self.sync_worktree_form();
                let ready = self
                    .dialog
                    .as_ref()
                    .and_then(|dialog| dialog.worktree.as_ref())
                    .is_some_and(|form| form.problem.is_none());
                if ready {
                    self.confirm_dialog();
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn add_worktree(&mut self, mut dialog: Dialog) {
        let Some(form) = dialog.worktree.as_mut() else { return };
        form.failure = None;
        let folder = typed_folder(&dialog.extra);
        let start = form.start.clone();
        let args = if let Some(problem) = &form.problem {
            Err(if problem.is_empty() { "Choose or name a branch first.".to_owned() } else { problem.clone() })
        } else {
            match form.mode {
                WorktreeMode::NewBranch => {
                    Ok(vec!["--no-track".into(), "-b".into(), dialog.value.trim().to_owned(), "--".into(), folder, start])
                }
                WorktreeMode::Detached => Ok(vec!["--detach".into(), "--".into(), folder, start]),
                WorktreeMode::Existing => match start.strip_prefix("refs/remotes/") {
                    Some(name) => git::remote_branch_target(&self.repo.root, name).map(|(_, source)| {
                        let branch = source.trim_start_matches("refs/heads/").to_owned();
                        vec!["--track".into(), "-b".into(), branch, "--".into(), folder, start.clone()]
                    }),
                    // Git only checks out the branch itself when given its short name.
                    None => Ok(vec!["--".into(), folder, short_ref(&start)]),
                },
            }
        };
        match args {
            Ok(args) => {
                let mut command = vec!["worktree", "add"];
                command.extend(args.iter().map(String::as_str));
                self.action("Add worktree", &command);
                self.pending_worktree = self.task.is_some().then_some(dialog);
            }
            Err(problem) => {
                self.notice = problem;
                self.error = true;
                self.dialog = Some(dialog);
            }
        }
    }

    pub(crate) fn worktree_added(&mut self) {
        let Some(dialog) = self.pending_worktree.take() else { return };
        let Some(form) = dialog.worktree else { return };
        let folder = typed_folder(&dialog.extra);
        self.remember_worktree_parent(&folder);
        self.notice = format!("Created worktree in {folder}");
        self.show_toast(ToastVariant::Success, "Worktree Created", folder.clone(), 5_000);
        if !form.keep_closed {
            self.open(folder);
        }
    }

    fn remember_worktree_parent(&mut self, folder: &str) {
        let Some(parent) = Path::new(folder).parent().map(|parent| parent.to_string_lossy().into_owned()) else { return };
        let main = self.main_worktree().to_owned();
        if parent == self.default_worktree_parent() {
            self.session.worktree_folders.remove(&main);
        } else {
            self.session.worktree_folders.insert(main, parent);
        }
        self.save();
    }

    /// Brings the form back with what was filled in, so nothing has to be typed again.
    pub(crate) fn worktree_failed(&mut self, error: &str) {
        let Some(mut dialog) = self.pending_worktree.take() else { return };
        let folder = typed_folder(&dialog.extra);
        // Git also reports a failure when only a checkout hook failed.
        if self.dialog.is_some() || self.repo.worktrees.iter().any(|tree| same_folder(&tree.path, &folder)) {
            return;
        }
        if let Some(form) = dialog.worktree.as_mut() {
            let line = error.lines().rev().find(|line| line.starts_with("fatal: ")).or(error.lines().last());
            form.failure = line.map(|line| line.trim_start_matches("fatal: ").to_owned());
        }
        self.dialog = Some(dialog);
        self.focus_worktree_field(Field::Extra);
        self.sync_worktree_form();
    }

    /// Opens a worktree, or explains what to do when its folder is gone.
    pub(crate) fn open_worktree(&mut self, path: &str) {
        self.dialog = None;
        if self.repo.worktrees.iter().any(|tree| tree.path == path && tree.missing) {
            self.dialog("Remove worktree", path);
        } else if path == self.repo.root {
            self.notice = "This worktree is already open.".into();
            self.error = false;
        } else {
            self.open(path.to_owned());
        }
    }

    pub(crate) fn remove_worktree(&mut self, path: &str, force: bool) {
        // Git cannot be left running in a folder that it deletes.
        let from = if path == self.repo.root {
            self.repo.worktrees.iter().find(|tree| tree.path != path && !tree.bare && !tree.missing).map(|tree| tree.path.clone())
        } else {
            Some(self.repo.root.clone())
        };
        let Some(from) = from else {
            self.notice = "This is the only worktree that can be opened, so it cannot be removed from here.".into();
            self.error = true;
            return;
        };
        let mut args = vec!["worktree".to_owned(), "remove".to_owned()];
        if force {
            args.push("--force".into());
        }
        args.extend(["--".to_owned(), path.to_owned()]);
        self.removing_worktree = Some(path.to_owned());
        self.start("Remove worktree", from, args, true);
    }

    /// Drops the tab and list entries of a folder that no longer exists.
    pub(crate) fn worktree_removed(&mut self) {
        let Some(path) = self.removing_worktree.take() else { return };
        for list in [&mut self.session.open_tabs, &mut self.session.paths, &mut self.session.favorites, &mut self.closed_tabs] {
            list.retain(|item| *item != path);
        }
        self.tab_order.retain(|tab| !matches!(tab, WorkspaceTab::Repo(item) if *item == path));
        self.save();
        self.notice = format!("Removed worktree {path}");
        self.show_toast(ToastVariant::Success, "Worktree Removed", path, 5_000);
    }
}
