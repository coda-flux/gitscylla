//! Setting uncommitted changes aside while Git changes the files, and the saved commit message.

use super::{git_bytes, git_state_path, guard_history_operation, run};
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
    /// The action stopped halfway. The stash with this ID is put back when it is over.
    Waiting(String),
    /// The changes are still in the stash, for this reason.
    Kept(String),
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
    let set_aside = || {
        guard_history_operation(root)?;
        let before = stashes(root)?;
        run(root, &["stash", "push", "--no-include-untracked", "--message", &format!("GitScylla: before {label}")])?;
        let after = stashes(root)?;
        Ok(after.first().filter(|_| after.len() > before.len()).cloned())
    };
    let stash = match set_aside() {
        Ok(stash) => stash,
        Err(error) => return (Err(error), None),
    };
    let result = act();
    let aside = stash.map(|stash| {
        if stopped_halfway(root) {
            Aside::Waiting(stash)
        } else {
            put_changes_back(root, &stash).map_or_else(Aside::Kept, |()| Aside::PutBack)
        }
    });
    (result, aside)
}

fn stopped_halfway(root: &str) -> bool {
    guard_history_operation(root).is_err()
        || git_bytes(root, &["ls-files", "--unmerged", "-z"]).map_or(true, |(files, _)| !files.is_empty())
}

/// Applies a stash with this ID and removes it from the list if that worked.
pub fn put_changes_back(root: &str, stash: &str) -> Result<(), String> {
    let index = stashes(root)?
        .iter()
        .position(|id| id == stash)
        .ok_or("The stash with your changes is no longer in the list.")?;
    let name = format!("stash@{{{index}}}");
    run(root, &["stash", "pop", "--index", &name])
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
