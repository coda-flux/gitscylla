//! What the AI may see when it answers a question about the repository: the files that Git tracks, as
//! they are on disk. Untracked and ignored files can be private, so they stay out.

use super::*;

const NOTHING: &str = "Nothing found.";

fn list(root: &str, args: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = git_output(root, args)
        .map(|(text, _)| text.split_terminator('\0').map(str::to_owned).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

pub fn tracked_files(root: &str) -> Vec<String> {
    list(root, &["ls-files", "-z"])
}

/// A file with its line numbers, or only the lines from `first` to `last`.
pub fn read_lines_for_ai(root: &str, path: &str, lines: Option<(usize, usize)>) -> String {
    let tracked = git_output(root, &["--literal-pathspecs", "ls-files", "--error-unmatch", "--", path]).is_ok();
    if !tracked || path.is_empty() {
        return "There is no tracked file with this path.".into();
    }
    // This does not follow links, which can lead out of the repository.
    let text = match editor_snapshot(root, path) {
        Ok((text, ..)) => text,
        Err(error) => return format!("This file cannot be read. {error}"),
    };
    let (first, last) = lines.unwrap_or((1, usize::MAX));
    let numbered: String = text
        .lines()
        .enumerate()
        .skip(first.saturating_sub(1))
        .take(last.saturating_sub(first).saturating_add(1))
        .map(|(index, line)| format!("{}\t{line}\n", index + 1))
        .collect();
    if numbered.is_empty() {
        return format!("There is nothing here. The file has {} lines.", text.lines().count());
    }
    shorten(&numbered, 60_000)
}

/// Lines that contain the text, in any case.
pub fn search_files_for_ai(root: &str, text: &str) -> String {
    let found = git_output(root, &["grep", "--no-color", "-z", "-I", "-n", "-i", "-F", "--max-count=20", "-e", text, "--"]);
    let lines: Vec<String> = found.map_or(Vec::new(), |(found, _)| {
        found.lines().take(100).map(|line| line.chars().take(300).collect::<String>().replace('\0', ":")).collect()
    });
    match lines.len() {
        0 => NOTHING.into(),
        100 => format!("{}\n(Only the first 100 lines are shown.)", lines.join("\n")),
        _ => lines.join("\n"),
    }
}

/// What was changed in tracked files since the last commit, in one path or everywhere.
pub fn uncommitted_for_ai(root: &str, path: &str) -> String {
    let mut args = vec!["--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "--no-color", "--submodule=short", "HEAD", "--"];
    args.extend(Some(path).filter(|path| !path.is_empty()));
    match git_output(root, &args) {
        Ok((text, _)) if !text.trim().is_empty() => text,
        _ => "There are no uncommitted changes here.".into(),
    }
}

/// The names of the changed files, and the newest commits.
pub fn state_for_ai(root: &str) -> (String, String) {
    let changed = list(root, &["diff", "--name-only", "-z", "HEAD", "--"]).join("\n");
    let commits = git_output(root, &["log", "--no-color", "--no-show-signature", "-n30", "--format=%h %as %s"]);
    (changed, commits.map(|(text, _)| text).unwrap_or_default())
}

/// Whether any tracked file contains the text.
pub fn is_in_files(root: &str, text: &str) -> bool {
    git_output(root, &["grep", "-q", "-F", "-e", text, "--"]).is_ok()
}
