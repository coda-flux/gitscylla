//! Files that `git update-index --assume-unchanged` marks, such as a local configuration.
//! Git doesn't show edits in them, and some commands undo those edits without a word.

use super::{git_bytes, git_bytes_with_index, git_state_path, os_string_from_git_path, private_index};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Runs `act`, and puts back every hidden edit that it undid.
pub fn keeping_hidden_edits(root: &str, act: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    // Git leaves skipped files alone.
    let marked = marked(root, false)?;
    let edited = if marked.is_empty() { marked } else { edited(root, &marked)? };
    if edited.is_empty() {
        return act();
    }
    // Next to the index, so that nothing is lost if the app is stopped now.
    let index = git_state_path(root, "index")?;
    let folder = tempfile::Builder::new()
        .prefix("gitscylla-hidden-edits-")
        .tempdir_in(index.parent().ok_or("Missing Git folder")?)
        .map_err(|error| error.to_string())?;
    let mut copies = Vec::new();
    for (number, path) in edited.into_iter().enumerate() {
        let copy = folder.path().join(number.to_string());
        copy_file(&Path::new(root).join(&path), &copy)
            .map_err(|error| format!("Could not keep a copy of {}: {error}", path.to_string_lossy()))?;
        copies.push((path, copy));
    }
    let result = act();
    match put_back(root, copies) {
        Ok(()) => result,
        Err(error) => {
            let folder = folder.keep();
            let before = result.err().map(|error| format!("{error}\n")).unwrap_or_default();
            Err(format!(
                "{before}Git undid your edits in a file that is marked as unchanged, and they could not be put back: {error}. Copies are in {}.",
                folder.display()
            ))
        }
    }
}

fn put_back(root: &str, copies: Vec<(OsString, PathBuf)>) -> Result<(), String> {
    let paths: Vec<OsString> = copies.iter().map(|(path, _)| path.clone()).collect();
    let still_edited = edited(root, &paths)?;
    for (path, copy) in copies.into_iter().filter(|(path, _)| !still_edited.contains(path)) {
        let full = Path::new(root).join(&path);
        std::fs::rename(&copy, &full).map_err(|error| format!("{}: {error}", path.to_string_lossy()))?;
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    if from.symlink_metadata()?.is_symlink() {
        return std::os::unix::fs::symlink(from.read_link()?, to);
    }
    std::fs::copy(from, to).map(|_| ())
}

/// Edits that the status leaves out, also those in files marked with `--skip-worktree`.
pub(super) fn hidden_edits(root: &str) -> Result<Vec<OsString>, String> {
    let mut marked = marked(root, true)?;
    marked.retain(|path| Path::new(root).join(path).symlink_metadata().is_ok());
    if marked.is_empty() { Ok(marked) } else { edited(root, &marked) }
}

/// Runs `act`, and marks files again that lost their mark, because Git wrote a new entry for them.
/// Without it, hidden edits show up, and files outside a sparse checkout look deleted.
pub(super) fn keeping_marks<T>(root: &str, act: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let marks = |root| -> Result<Vec<(u8, Vec<u8>)>, String> {
        let (files, _) = git_bytes(root, &["ls-files", "-v", "-z"])?;
        Ok(files.split(|byte| *byte == 0).filter(|file| file.len() > 2).map(|file| (file[0], file[2..].to_vec())).collect())
    };
    let skipped = |mark: u8| mark.eq_ignore_ascii_case(&b's');
    let mut before = marks(root)?;
    before.retain(|(mark, _)| skipped(*mark) || mark.is_ascii_lowercase());
    let result = act();
    if before.is_empty() {
        return result;
    }
    let restore = || -> Result<(), String> {
        let now: std::collections::HashMap<Vec<u8>, u8> = marks(root)?.into_iter().map(|(mark, path)| (path, mark)).collect();
        for (flag, has) in [
            ("--skip-worktree", &skipped as &dyn Fn(u8) -> bool),
            ("--assume-unchanged", &|mark: u8| mark.is_ascii_lowercase()),
        ] {
            let lost = before.iter().filter(|(mark, path)| has(*mark) && now.get(path).is_some_and(|now| !has(*now)));
            let lost = lost.map(|(_, path)| os_string_from_git_path(path.clone())).collect::<Result<Vec<_>, _>>()?;
            for paths in lost.chunks(500) {
                let args: Vec<OsString> = ["update-index", flag, "--"].iter().map(OsString::from).chain(paths.iter().cloned()).collect();
                git_bytes_with_index(root, &args, None)?;
            }
        }
        Ok(())
    };
    let restored = restore();
    result.and_then(|value| restored.map(|()| value))
}

fn marked(root: &str, with_skipped: bool) -> Result<Vec<OsString>, String> {
    let (files, _) = git_bytes(root, &["ls-files", "-v", "-z"])?;
    files
        .split(|byte| *byte == 0)
        .filter_map(|file| match file {
            [b'h', b' ', path @ ..] => Some(path),
            [b's' | b'S', b' ', path @ ..] if with_skipped => Some(path),
            _ => None,
        })
        .map(|path| os_string_from_git_path(path.to_vec()))
        .collect()
}

/// Which of these files differ from the index. Deleted ones are left out.
fn edited(root: &str, paths: &[OsString]) -> Result<Vec<OsString>, String> {
    let folder = private_index(root)?;
    let index = folder.path().join("index");
    let mut edited = Vec::new();
    for paths in paths.chunks(500) {
        let with = |args: &[&str]| -> Vec<OsString> {
            args.iter().map(OsString::from).chain(paths.iter().cloned()).collect()
        };
        // Git takes one of these at a time. They fail for a file that has left the index, which can't be edited either.
        for mark in ["--no-assume-unchanged", "--no-skip-worktree"] {
            let _ = git_bytes_with_index(root, &with(&["update-index", mark, "--"]), Some(&index));
        }
        let diff = ["--literal-pathspecs", "diff", "--name-only", "--no-renames", "--no-ext-diff", "--ignore-submodules=all", "--diff-filter=MT", "-z", "--"];
        let (files, _) = git_bytes_with_index(root, &with(&diff), Some(&index))?;
        for path in files.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
            edited.push(os_string_from_git_path(path.to_vec())?);
        }
    }
    Ok(edited)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{ops_tests::init_repo, run};

    #[test]
    fn an_edit_that_cannot_be_put_back_is_kept_as_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = init_repo(&dir);
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "shared\n").unwrap();
        run(&root, &["add", "a.txt"]).unwrap();
        run(&root, &["update-index", "--assume-unchanged", "a.txt"]).unwrap();
        std::fs::write(&file, "private\n").unwrap();
        let error = keeping_hidden_edits(&root, || {
            std::fs::remove_file(&file).unwrap();
            std::fs::create_dir_all(file.join("in the way")).unwrap();
            Err("Git failed.".into())
        })
        .unwrap_err();
        assert!(error.starts_with("Git failed.\n") && error.contains("a.txt"), "{error}");
        let folder = error.split("Copies are in ").nth(1).unwrap().trim_end_matches('.');
        assert_eq!(std::fs::read_to_string(Path::new(folder).join("0")).unwrap(), "private\n");
    }

    #[test]
    fn an_edit_made_meanwhile_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let root = init_repo(&dir);
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "shared\n").unwrap();
        run(&root, &["add", "a.txt"]).unwrap();
        run(&root, &["update-index", "--assume-unchanged", "a.txt"]).unwrap();
        std::fs::write(&file, "private\n").unwrap();
        keeping_hidden_edits(&root, || {
            std::fs::write(&file, "newer\n").map_err(|error| error.to_string())?;
            Ok(String::new())
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer\n");
    }
}
