//! `git submodule update` leaves commits behind that are on no branch, and replaces ignored files.

use super::{git_bytes, git_output, guard_paths, head_sha, is_own_git_repo_root};
use std::path::Path;

/// Refuses an update that would lose something. `fetch` downloads what a submodule lacks.
pub(super) fn guard_update(root: &str, args: &[&str], fetch: &dyn Fn(&str)) -> Result<(), String> {
    let paths = args.iter().position(|arg| *arg == "--").map_or(&[][..], |at| &args[at + 1..]);
    let (entries, _) = git_bytes(root, &[&["--literal-pathspecs", "ls-files", "--stage", "-z", "--"], paths].concat())?;
    guard_folders(root, "", &entries, fetch)
}

/// `entries` name the commit that each submodule moves to. `prefix` is where `root` is, for messages.
fn guard_folders(root: &str, prefix: &str, entries: &[u8], fetch: &dyn Fn(&str)) -> Result<(), String> {
    for entry in entries.split(|byte| *byte == 0).filter(|entry| entry.starts_with(b"160000 ")) {
        let Some((info, path)) = std::str::from_utf8(entry).ok().and_then(|entry| entry.split_once('\t')) else { continue };
        // `ls-tree` also names the type.
        let Some(commit) = info.split(' ').find(|word| matches!(word.len(), 40 | 64)) else { continue };
        let folder = Path::new(root).join(path);
        let sub = folder.to_string_lossy();
        if !folder.is_dir() || !is_own_git_repo_root(&sub) || !checks_out(root, path) {
            continue;
        }
        let name = format!("{prefix}{path}");
        let exists = || git_bytes(&sub, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok();
        if !exists() {
            fetch(&sub);
        }
        let head = head_sha(&sub);
        if head.as_deref() != Some(commit) {
            if let Some(head) = &head {
                let on_branch = !git_output(&sub, &["for-each-ref", "--count=1", "--contains", head])?.0.is_empty();
                let is_known = || {
                    let find = format!("--find-object={head}");
                    git_output(root, &["log", "--all", "-1", "--format=%H", &find, "--"]).is_ok_and(|(found, _)| !found.is_empty())
                };
                if !on_branch && !is_known() {
                    return Err(format!(
                        "The submodule {name} was not updated. Its current commit {} is on no branch and would be lost. Create a branch there first, or commit the submodule here.",
                        head.get(..7).unwrap_or(head)
                    ));
                }
            }
            if exists() {
                let (files, _) = git_bytes(&sub, &["ls-tree", "-r", "--name-only", "-z", commit, "--"])?;
                guard_paths(&sub, &files, true, &format!("Updating the submodule {name}"))?;
            }
        }
        if exists() {
            let (inner, _) = git_bytes(&sub, &["ls-tree", "-r", "-z", commit, "--"])?;
            guard_folders(&sub, &format!("{name}/"), &inner, fetch)?;
        }
    }
    Ok(())
}

/// Whether an update checks out the new commit, rather than merging or rebasing onto it.
fn checks_out(root: &str, path: &str) -> bool {
    let read = |args: &[&str]| git_output(root, &[&["config"], args].concat()).map(|(value, _)| value).unwrap_or_default();
    let paths = read(&["-z", "-f", ".gitmodules", "--get-regexp", r"^submodule\..*\.path$"]);
    let name = paths.split('\0').find_map(|entry| {
        let (key, value) = entry.split_once('\n')?;
        (value == path).then(|| key.strip_prefix("submodule.")?.strip_suffix(".path")).flatten()
    });
    let Some(name) = name else { return true };
    let key = format!("submodule.{name}.update");
    let mut method = read(&["--get", &key]);
    if method.is_empty() {
        method = read(&["-f", ".gitmodules", "--get", &key]);
    }
    !matches!(method.trim(), "merge" | "rebase" | "none")
}
