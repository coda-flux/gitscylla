//! Setting uncommitted changes aside while Git changes the files, and the saved commit message.

use super::{current_branch, git_bytes, git_state_path, guard_history_operation, guard_stash, guard_unstash, keeping_hidden_edits, run, unstash_with_index};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::PathBuf;

/// The commit message being written, kept in the worktree's own Git folder.
pub const DRAFT_FILE: &str = "GITSCYLLA_DRAFT";

pub fn draft_path(root: &str) -> Option<PathBuf> {
    git_state_path(root, DRAFT_FILE).ok()
}

/// Whether Git refused an action only because of uncommitted changes to tracked files.
pub fn blocked_by_changes(error: &str) -> bool {
    [
        "Your local changes to the following files would be overwritten by",
        "our local changes would be overwritten by",
        "Commit or stash tracked changes before merging.",
        "You have unstaged changes",
        "index contains uncommitted changes",
    ]
    .iter()
    .any(|text| error.contains(text))
}

/// What became of the changes that were set aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aside {
    PutBack,
    /// The action stopped halfway. The changes are put back when it is over.
    Waiting,
    /// The changes are still in the stash, for this reason.
    Kept(String),
}

/// Changes that an earlier action set aside, and that nobody has put back yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetAside {
    pub stash: String,
    /// Where the changes may be put back without asking.
    pub branches: Vec<String>,
}

/// Remembers the stash in the worktree's own Git folder, so that quitting doesn't strand it.
/// The file is locked for as long as the action that made the stash is running.
const ASIDE_FILE: &str = "GITSCYLLA_ASIDE";

struct Note(File, PathBuf);

impl Note {
    fn new(root: &str) -> Result<Self, String> {
        let path = git_state_path(root, ASIDE_FILE)?;
        let open = File::options().read(true).write(true).create(true).truncate(false).open(&path);
        let file = open.map_err(|error| format!("Could not write {}: {error}", path.display()))?;
        file.try_lock().map_err(|_| "Another action is already setting changes aside here.")?;
        Ok(Self(file, path))
    }

    fn write(&mut self, stash: &str, branches: &[String]) -> std::io::Result<()> {
        self.0.set_len(0)?;
        self.0.rewind()?;
        self.0.write_all(format!("{stash}\n{}", branches.join("\n")).as_bytes())?;
        self.0.sync_all()
    }

    fn remove(self) {
        let _ = std::fs::remove_file(&self.1);
    }
}

fn branch_name(root: &str) -> String {
    current_branch(root).unwrap_or_else(|| "Detached HEAD".into())
}

/// The branch that a stopped rebase returns to when it is finished.
fn rebased_branch(root: &str) -> Option<String> {
    ["rebase-merge/head-name", "rebase-apply/head-name"].iter().find_map(|name| {
        let text = std::fs::read_to_string(git_state_path(root, name).ok()?).ok()?;
        Some(text.trim().strip_prefix("refs/heads/")?.to_owned())
    })
}

/// Finds changes that were set aside, unless the action that did it is still running.
pub fn changes_set_aside(root: &str, stash_ids: &[String]) -> Option<SetAside> {
    if stash_ids.is_empty() {
        return None;
    }
    let mut file = File::open(git_state_path(root, ASIDE_FILE).ok()?).ok()?;
    file.try_lock_shared().ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let mut lines = text.lines().map(str::to_owned);
    let stash = lines.next().filter(|stash| stash_ids.contains(stash))?;
    Some(SetAside { stash, branches: lines.collect() })
}

/// Leaves the changes in the stash list for the user.
pub fn forget_changes_set_aside(root: &str) {
    if let Ok(note) = Note::new(root) {
        note.remove();
    }
}

/// Puts back changes from an earlier action. They are never tried twice.
pub fn put_back_changes_set_aside(root: &str, stash: &str) -> Result<(), String> {
    let note = Note::new(root)?;
    if note.0.metadata().is_ok_and(|file| file.len() == 0) {
        // Another window has just put them back.
        note.remove();
        return Ok(());
    }
    let result = put_changes_back(root, stash);
    note.remove();
    result
}

fn stashes(root: &str) -> Result<Vec<String>, String> {
    Ok(run(root, &["stash", "list", "--format=%H"])?.lines().map(str::to_owned).collect())
}

/// Stashes the tracked changes, runs `act`, and puts the changes back.
/// `None` means that there was nothing to set aside.
pub fn with_changes_aside(
    root: &str,
    label: &str,
    act: impl FnOnce() -> Result<String, String>,
) -> (Result<String, String>, Option<Aside>) {
    let set_aside = || -> Result<Option<String>, String> {
        guard_history_operation(root)?;
        let before = stashes(root)?;
        let message = format!("GitScylla: before {label}");
        let args = ["stash", "push", "--no-include-untracked", "--message", &message];
        guard_stash(root, &args)?;
        keeping_hidden_edits(root, || run(root, &args))?;
        let after = stashes(root)?;
        Ok(after.first().filter(|_| after.len() > before.len()).cloned())
    };
    let mut branches = vec![branch_name(root)];
    let (mut note, stash) = match Note::new(root).and_then(|note| Ok((note, set_aside()?))) {
        Ok(ready) => ready,
        Err(error) => return (Err(error), None),
    };
    if let Some(stash) = &stash {
        let _ = note.write(stash, &branches); // Without it, only quitting now would need a manual restore.
    }
    let result = act();
    let Some(stash) = stash else {
        note.remove();
        return (result, None);
    };
    if stopped_halfway(root) {
        branches.extend(rebased_branch(root));
        let aside = note.write(&stash, &branches).map_or_else(
            |error| Aside::Kept(format!("They are in the newest stash. GitScylla can't restore them for you later: {error}")),
            |()| Aside::Waiting,
        );
        return (result, Some(aside));
    }
    let aside = put_changes_back(root, &stash).map_or_else(Aside::Kept, |()| Aside::PutBack);
    note.remove();
    (result, Some(aside))
}

fn stopped_halfway(root: &str) -> bool {
    guard_history_operation(root).is_err()
        || git_bytes(root, &["ls-files", "--unmerged", "-z"]).map_or(true, |(files, _)| !files.is_empty())
}

/// Applies a stash with this ID and removes it from the list if that worked.
fn put_changes_back(root: &str, stash: &str) -> Result<(), String> {
    let index = stashes(root)?
        .iter()
        .position(|id| id == stash)
        .ok_or("The stash with your changes is no longer in the list.")?;
    let name = format!("stash@{{{index}}}");
    guard_unstash(root, &["stash", "pop", &name])
        .and_then(|()| unstash_with_index(root, "pop", &name))
        .or_else(|error| {
            // Git stops before changing any file when only the staging can't be repeated.
            if error.contains("--index") && !stopped_halfway(root) {
                run(root, &["stash", "pop", &name])
            } else {
                Err(error)
            }
        })
        .map(|_| ())
        .map_err(|error| {
            if stopped_halfway(root) {
                format!("Some of your changes conflict with the new files. Resolve them here. {name} keeps a full copy until you drop it.")
            } else {
                let reason = error.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
                format!("Your changes are still in {name}. Git could not apply them: {reason}")
            }
        })
}
