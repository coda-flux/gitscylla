//! Exact copies of what an action replaces, so that undo can put it back.

use super::*;
use std::path::PathBuf;

/// The staged state, or one file, at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Index { tree: String },
    File { path: String, staged: Option<Staged>, work: Work },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    mode: String,
    blob: String,
    /// Added with `git add -N`: listed, but with nothing staged.
    intent_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Missing,
    /// A submodule folder, which restoring a version never touches.
    Folder,
    File { blob: String, mode: u32 },
    Link(PathBuf),
}

pub fn save_index(root: &str) -> Result<Saved, String> {
    let (tree, _) = git_output(root, &["write-tree"])?;
    Ok(Saved::Index { tree: tree.trim().to_owned() })
}

/// The entry of `path` in `tree` as (mode, type, id).
pub(super) fn tree_entry(root: &str, tree: &str, path: &str) -> Result<Option<(String, String, String)>, String> {
    let (entry, _) = git_output(root, &["--literal-pathspecs", "ls-tree", "--full-tree", "-z", "--end-of-options", tree, "--", path])?;
    let mut fields = entry.split(['\t', ' ']);
    Ok((|| Some((fields.next()?.into(), fields.next()?.into(), fields.next()?.into())))())
}

fn staged_entry(root: &str, path: &str) -> Result<Option<Staged>, String> {
    let (entries, _) = git_output(root, &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", path])?;
    let Some((meta, _)) = entries.split('\0').find_map(|entry| entry.split_once('\t').filter(|(_, name)| *name == path)) else {
        return Ok(None);
    };
    let [mode, blob, stage] = meta.split(' ').collect::<Vec<_>>()[..] else {
        return Err(format!("Could not read the staged copy of {path}."));
    };
    if stage != "0" {
        return Err(format!("Resolve the conflict in {path} first."));
    }
    let (changed, _) = git_output(root, &["--literal-pathspecs", "diff", "--cached", "--name-only", "--ignore-submodules=none", "--", path])?;
    let intent_only = changed.is_empty() && tree_entry(root, "HEAD", path)?.is_none();
    Ok(Some(Staged { mode: mode.into(), blob: blob.into(), intent_only }))
}

pub fn save_file(root: &str, path: &str) -> Result<Saved, String> {
    guard_parents(root, path)?;
    let staged = staged_entry(root, path)?;
    let full = Path::new(root).join(path);
    let work = match full.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Work::Missing,
        Err(error) => return Err(format!("Could not read {path}: {error}")),
        Ok(found) if found.is_dir() => Work::Folder,
        Ok(found) if found.is_symlink() => Work::Link(std::fs::read_link(&full).map_err(|error| error.to_string())?),
        Ok(found) if found.is_file() => {
            let (blob, _) = git_output(root, &["hash-object", "-w", "--no-filters", "--", path])?;
            Work::File { blob: blob.trim().to_owned(), mode: file_mode(&found) }
        }
        Ok(_) => return Err(format!("{path} is not a regular file.")),
    };
    Ok(Saved::File { path: path.into(), staged, work })
}

#[cfg(unix)]
fn file_mode(found: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    found.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn file_mode(_: &std::fs::Metadata) -> u32 {
    0
}

/// Undo only moves on from the state the action left. Staged changes may also
/// have been committed or unstaged since, because then nothing staged is lost.
pub fn guard_saved(root: &str, expected: &Saved) -> Result<(), String> {
    match expected {
        Saved::Index { tree } => {
            let nothing_staged = || {
                run(root, &["diff", "--cached", "--ignore-submodules=none", "--name-only", "-z"]).map(|files| files.is_empty())
            };
            if save_index(root)? != (Saved::Index { tree: tree.clone() }) && !nothing_staged()? {
                return Err("Commit or unstage your staged changes before undoing or redoing.".into());
            }
        }
        Saved::File { path, staged, work } => {
            let changed = || format!("{path} has changed since.");
            let Saved::File { staged: staged_now, work: work_now, .. } = save_file(root, path)? else {
                return Err(changed());
            };
            let committed = || -> Result<bool, String> {
                let head = tree_entry(root, "HEAD", path)?.map(|(mode, _, blob)| (mode, blob));
                Ok(head == staged_now.as_ref().map(|now| (now.mode.clone(), now.blob.clone())))
            };
            if work_now != *work || (staged_now != *staged && !committed()?) {
                return Err(changed());
            }
        }
    }
    Ok(())
}

/// Puts a saved state back. `head` is the commit it belongs to.
pub fn put_back(root: &str, saved: &Saved, head: &str) -> Result<(), String> {
    match saved {
        Saved::Index { tree } => {
            let Saved::Index { tree: now } = save_index(root)? else { unreachable!() };
            git_bytes(root, &["read-tree", "-m", tree])?;
            if let Err(error) = git_bytes(root, &["reset", "--soft", "--no-recurse-submodules", head]) {
                git_bytes(root, &["read-tree", "-m", &now])?;
                return Err(error);
            }
            Ok(())
        }
        Saved::File { path, staged, work } => {
            guard_parents(root, path)?;
            let before = staged_entry(root, path)?;
            // Read everything first, so that a problem leaves the file alone.
            let content = match work {
                Work::File { blob, .. } => git_bytes(root, &["cat-file", "blob", blob])?.0,
                _ => Vec::new(),
            };
            set_staged(root, path, staged.as_ref())?;
            write_work(root, path, work, &content).map_err(|error| {
                match set_staged(root, path, before.as_ref()) {
                    Ok(()) => format!("Could not write {path}: {error}"),
                    Err(also) => format!("Could not write {path}: {error}. Its staged copy was already replaced: {also}"),
                }
            })?;
            if staged.as_ref().is_some_and(|entry| entry.intent_only) && *work != Work::Missing {
                // This needs the file to be back.
                git_bytes(root, &["--literal-pathspecs", "add", "-N", "-f", "--", path])?;
            }
            Ok(())
        }
    }
}

fn set_staged(root: &str, path: &str, staged: Option<&Staged>) -> Result<(), String> {
    if let Some(entry) = staged.filter(|entry| !entry.intent_only) {
        let entry = format!("{},{},{path}", entry.mode, entry.blob);
        git_bytes(root, &["update-index", "--add", "--cacheinfo", &entry])?;
    } else {
        git_bytes(root, &["update-index", "--force-remove", "--", path])?;
    }
    Ok(())
}

fn write_work(root: &str, path: &str, work: &Work, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let root = Path::new(root);
    let full = root.join(path);
    let parent = full.parent().unwrap_or(root);
    match work {
        Work::Folder => {}
        Work::Missing => {
            match std::fs::remove_file(&full) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            // Like Git, leave no empty folders behind. A folder with content stays.
            for folder in parent.ancestors().take_while(|folder| *folder != root) {
                if std::fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
        Work::File { mode, .. } => {
            std::fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(content)?;
            set_mode(file.as_file(), *mode)?;
            file.persist(&full).map_err(|error| error.error)?;
        }
        Work::Link(target) => {
            std::fs::create_dir_all(parent)?;
            let folder = tempfile::tempdir_in(parent)?;
            let link = folder.path().join("link");
            make_link(target, &link)?;
            std::fs::rename(link, &full)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(file: &std::fs::File, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_: &std::fs::File, _: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}
