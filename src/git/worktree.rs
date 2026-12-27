//! Linked worktrees: listing them, and checking what removing one would delete.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    /// The original repository folder. Git never removes it.
    pub main: bool,
    pub bare: bool,
    /// Why it is locked, which may be empty.
    pub locked: Option<String>,
    /// The folder is gone, but Git still has a record of it.
    pub missing: bool,
}

impl Worktree {
    /// The folder's own name, which is what people know a worktree by.
    pub fn name(&self) -> &str {
        Path::new(&self.path).file_name().and_then(|name| name.to_str()).unwrap_or(&self.path)
    }
}

pub fn load_worktrees(root: &str) -> Vec<Worktree> {
    git_bytes(root, &["worktree", "list", "--porcelain", "-z"])
        .map(|(out, _)| parse_worktrees(&out))
        .unwrap_or_default()
}

pub(crate) fn parse_worktrees(out: &[u8]) -> Vec<Worktree> {
    let mut entries = out.split(|&byte| byte == 0);
    let mut worktrees = Vec::new();
    let mut main = true; // Git always lists the main worktree first.
    while let Some(entry) = entries.next() {
        let Some(path) = entry.strip_prefix(b"worktree ") else { continue };
        let mut worktree = Worktree { main: std::mem::take(&mut main), ..Worktree::default() };
        for field in entries.by_ref().take_while(|field| !field.is_empty()) {
            let field = String::from_utf8_lossy(field);
            let (key, value) = field.split_once(' ').unwrap_or((&field, ""));
            match key {
                "HEAD" => worktree.head = value.to_owned(),
                "branch" => worktree.branch = value.strip_prefix("refs/heads/").map(str::to_owned),
                "bare" => worktree.bare = true,
                "locked" => worktree.locked = Some(value.to_owned()),
                "prunable" => worktree.missing = true,
                _ => {}
            }
        }
        if let Ok(path) = std::str::from_utf8(path) {
            worktree.path = path.to_owned();
            // Git does not call a locked worktree prunable, even when its folder is gone.
            worktree.missing |= !Path::new(path).is_dir();
            worktrees.push(worktree);
        }
    }
    worktrees
}

/// How many files of each kind a removal lists by name.
const SHOWN: usize = 200;

/// What removing a worktree would delete.
#[derive(Debug, PartialEq)]
pub struct WorktreeRemoval {
    pub text: String,
    /// Git refuses to remove it unless told to delete everything in it.
    pub needs_force: bool,
}

pub fn worktree_removal(root: &str, path: &str) -> Result<WorktreeRemoval, String> {
    let worktree = load_worktrees(root)
        .into_iter()
        .find(|worktree| worktree.path == path)
        .ok_or("This worktree no longer exists.")?;
    if worktree.main {
        return Err("This is the main worktree, which holds the repository itself. Git cannot remove it.".into());
    }
    if let Some(reason) = &worktree.locked {
        let reason = if reason.is_empty() { String::new() } else { format!(" ({reason})") };
        return Err(format!("This worktree is locked{reason}. Unlock it from its menu first."));
    }
    let kept = match &worktree.branch {
        Some(branch) => format!("Branch {branch} and its commits are kept."),
        None => format!(
            "It is not on a branch. Create a branch at {} first if you need commits made here.",
            worktree.head.chars().take(7).collect::<String>()
        ),
    };
    if worktree.missing {
        if Path::new(path).exists() {
            return Err("This folder is no longer linked to the repository. Use “Clean up missing worktrees” to clear Git's record of it. The folder stays.".into());
        }
        return Ok(WorktreeRemoval {
            text: format!("The folder is already gone:\n{path}\n\nThis only clears Git's record of it. If it is on a disconnected drive, reconnect the drive instead.\n{kept}"),
            needs_force: false,
        });
    }
    let (status, _) = git_bytes(
        path,
        &["status", "--porcelain=v1", "-z", "-uall", "--ignored=matching", "--no-renames", "--ignore-submodules=none"],
    )?;
    let mut changes = Vec::new();
    let mut ignored = Vec::new();
    for entry in status.split(|&byte| byte == 0).filter(|entry| entry.len() > 3) {
        let name = String::from_utf8_lossy(&entry[3..]).into_owned();
        match &entry[..2] {
            b"!!" => ignored.push(format!("  {name}")),
            b"??" => changes.push(format!("  {name}  (untracked)")),
            _ => changes.push(format!("  {name}")),
        }
    }
    for name in super::hidden::hidden_edits(path)? {
        changes.push(format!("  {}  (marked as unchanged)", name.to_string_lossy()));
    }
    // Git treats any submodule as unsaved work here.
    let (index, _) = git_bytes(path, &["ls-files", "--stage", "-z"])?;
    let submodules = index.split(|&byte| byte == 0).any(|entry| entry.starts_with(b"160000 "));
    let mut text = format!("Delete folder:\n{path}\n\n{kept}");
    if submodules {
        text.push_str("\n\nIt contains submodules. Commits made in them and not pushed are lost.");
    }
    for (title, names) in [
        ("Uncommitted changes that will be lost", &changes),
        ("Ignored files that will be deleted", &ignored),
    ] {
        if !names.is_empty() {
            text.push_str(&format!("\n\n{title}  ·  {}\n{}", names.len(), names[..names.len().min(SHOWN)].join("\n")));
            if names.len() > SHOWN {
                text.push_str(&format!("\n  and {} more", names.len() - SHOWN));
            }
        }
    }
    if changes.is_empty() && ignored.is_empty() {
        text.push_str("\n\nThere are no uncommitted changes or ignored files in it.");
    }
    Ok(WorktreeRemoval { text, needs_force: submodules || !changes.is_empty() })
}
