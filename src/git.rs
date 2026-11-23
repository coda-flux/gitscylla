use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};
#[derive(Clone, Default, Debug)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub refs: String,
    pub subject: String,
    pub author: String,
    pub author_email: String,
    pub date: String,
    pub date_time: String,
    pub body: String,
    pub committer: String,
    pub committed_date: String,
    pub sig_status: String,
    pub signer: String,
}
#[derive(Clone, Default, Debug)]
pub struct File {
    pub path: String,
    pub index: char,
    pub work: char,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingOperation {
    Rebase,
    CherryPick,
    Merge,
    Revert,
}

impl PendingOperation {
    pub fn command(self) -> &'static str {
        match self {
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Merge => "merge",
            Self::Revert => "revert",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rebase => "Rebase",
            Self::CherryPick => "Cherry-pick",
            Self::Merge => "Merge",
            Self::Revert => "Revert",
        }
    }

    pub fn can_skip(self) -> bool {
        self != Self::Merge
    }
}

fn pending_operation(root: &str) -> Option<PendingOperation> {
    let exists = |name| {
        run(
            root,
            &["rev-parse", "--path-format=absolute", "--git-path", name],
        )
        .is_ok_and(|path| Path::new(path.trim_end_matches('\n')).exists())
    };
    if exists("rebase-merge") || exists("rebase-apply/rebasing") {
        Some(PendingOperation::Rebase)
    } else if exists("CHERRY_PICK_HEAD") {
        Some(PendingOperation::CherryPick)
    } else if exists("REVERT_HEAD") {
        Some(PendingOperation::Revert)
    } else if exists("MERGE_HEAD") {
        Some(PendingOperation::Merge)
    } else {
        None
    }
}

impl File {
    pub fn is_conflicted(&self) -> bool {
        self.index == 'U'
            || self.work == 'U'
            || matches!((self.index, self.work), ('A', 'A') | ('D', 'D'))
    }
}

#[derive(Clone, Default)]
pub struct Repo {
    pub has_head: bool,
    pub pending_operation: Option<PendingOperation>,
    pub root: String,
    pub branch: String,
    pub commits: Vec<Commit>,
    pub has_more_commits: bool,
    pub branches: Vec<String>,
    pub remote_branches: Vec<String>,
    pub ahead_behind: std::collections::HashMap<String, (usize, usize)>,
    pub remotes: Vec<String>,
    pub tags: Vec<String>,
    pub stashes: Vec<String>,
    pub worktrees: Vec<String>,
    pub submodules: Vec<String>,
    pub ignored_files: Vec<String>,
    pub is_bisecting: bool,
    pub files: Vec<File>,
}

#[derive(Clone, Default, Debug)]
pub struct RepoSummary {
    pub branch: String,
    pub wip_count: usize,
}

pub fn git_version() -> String {
    Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "System Git".into())
}

pub fn head_sha(root: &str) -> Option<String> {
    run(root, &["rev-parse", "--verify", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn branch_upstream(root: &str, branch: &str) -> Option<(String, String)> {
    let branch = branch.trim();
    if branch.is_empty() || branch == "HEAD" {
        return None;
    }
    if let Ok(up) = run(
        root,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            &format!("{branch}@{{u}}"),
        ],
    ) {
        let up = up.trim();
        if let Some((remote, remote_branch)) = up.split_once('/') {
            if !remote.is_empty() && !remote_branch.is_empty() {
                return Some((remote.to_string(), remote_branch.to_string()));
            }
        }
    }
    let remote = run(root, &["config", "--get", &format!("branch.{branch}.remote")])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != ".")?;
    let merge = run(root, &["config", "--get", &format!("branch.{branch}.merge")])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let remote_branch = merge
        .strip_prefix("refs/heads/")
        .unwrap_or(&merge)
        .trim()
        .to_string();
    if remote_branch.is_empty() {
        None
    } else {
        Some((remote, remote_branch))
    }
}

pub fn is_valid_branch_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    run(".", &["check-ref-format", "--branch", trimmed]).is_ok()
}

pub fn set_branch_upstream(
    root: &str,
    local_branch: &str,
    remote: &str,
    remote_branch: &str,
) -> Result<(), String> {
    let local_branch = local_branch.trim();
    let remote = remote.trim();
    let remote_branch = remote_branch.trim();
    if local_branch.is_empty() || remote.is_empty() || remote_branch.is_empty() {
        return Err("Branch and remote names cannot be empty".into());
    }
    let target = format!("{remote}/{remote_branch}");
    if run(
        root,
        &[
            "branch",
            &format!("--set-upstream-to={target}"),
            local_branch,
        ],
    )
    .is_ok()
    {
        return Ok(());
    }
    // When setting the upstream, if the remote-tracking ref doesn't exist locally yet,
    // create the remote-tracking ref at the local branch tip (if HEAD/branch exists) and set config.
    let local_ref = format!("refs/heads/{local_branch}");
    let remote_ref = format!("refs/remotes/{remote}/{remote_branch}");
    if run(root, &["rev-parse", "--verify", &local_ref]).is_ok() {
        let _ = run(root, &["update-ref", &remote_ref, &local_ref]);
        let _ = run(
            root,
            &["remote", "set-branches", "--add", remote, remote_branch],
        );
        if run(
            root,
            &[
                "branch",
                &format!("--set-upstream-to={target}"),
                local_branch,
            ],
        )
        .is_ok()
        {
            return Ok(());
        }
    }
    run(
        root,
        &["config", &format!("branch.{local_branch}.remote"), remote],
    )?;
    run(
        root,
        &[
            "config",
            &format!("branch.{local_branch}.merge"),
            &format!("refs/heads/{remote_branch}"),
        ],
    )?;
    Ok(())
}

pub fn is_own_git_repo_root(path: &str) -> bool {
    let candidate = Path::new(path);
    if candidate.join(".git").exists() {
        return true;
    }
    let Ok(toplevel) = run(path, &["rev-parse", "--show-toplevel"]) else {
        return false;
    };
    let top_trimmed = toplevel.trim();
    if top_trimmed.is_empty() {
        return false;
    }
    match (
        std::fs::canonicalize(candidate),
        std::fs::canonicalize(Path::new(top_trimmed)),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => Path::new(top_trimmed) == candidate,
    }
}

pub fn is_empty_dir_path(root: &str, rel_path: &str) -> bool {
    let trimmed = rel_path.trim_end_matches('/');
    let relative = Path::new(trimmed);
    if trimmed.is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return false;
    }
    let root = Path::new(root);
    let full = root.join(relative);
    if !root
        .canonicalize()
        .ok()
        .is_some_and(|root| full.canonicalize().ok().as_ref() == Some(&root.join(relative)))
    {
        return false;
    }
    std::fs::read_dir(full).ok().is_some_and(|mut entries| {
        entries.all(|entry| {
            entry.ok().is_some_and(|entry| {
                entry.file_name() == ".DS_Store"
                    && entry.file_type().is_ok_and(|kind| kind.is_file())
            })
        })
    })
}

pub fn ensure_gitkeep_in_empty_dir(root: &str, rel_path: &str) -> Result<String, String> {
    if !is_empty_dir_path(root, rel_path) {
        return Err(format!("{rel_path} is no longer an empty directory"));
    }
    let keep_rel = format!("{}/.gitkeep", rel_path.trim_end_matches('/'));
    std::fs::File::create_new(Path::new(root).join(&keep_rel)).map_err(|e| e.to_string())?;
    Ok(keep_rel)
}

pub fn find_empty_untracked_dirs(root: &str, ignored_files: &[String]) -> Vec<String> {
    const MAX_DIRS_VISITED: usize = 2500;
    const MAX_DEPTH: usize = 8;
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return Vec::new();
    }
    let ignored_dirs: Vec<&str> = ignored_files
        .iter()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .collect();
    let mut visited = 0usize;
    let mut candidates = Vec::new();

    fn walk(
        root_path: &Path,
        cur: &Path,
        depth: usize,
        visited: &mut usize,
        ignored_dirs: &[&str],
        candidates: &mut Vec<String>,
    ) {
        if depth > MAX_DEPTH || *visited >= MAX_DIRS_VISITED {
            return;
        }
        let Some(rel) = cur.strip_prefix(root_path).ok().and_then(Path::to_str) else {
            return;
        };
        if ignored_dirs.iter().any(|ignored| {
            rel == *ignored
                || rel
                    .strip_prefix(ignored)
                    .is_some_and(|tail| tail.starts_with('/'))
        }) || cur.join(".git").exists()
        {
            return;
        }
        *visited += 1;
        let Ok(entries) = std::fs::read_dir(cur) else {
            return;
        };
        let mut empty = true;
        for entry in entries {
            let Ok(entry) = entry else {
                return;
            };
            let Ok(kind) = entry.file_type() else {
                return;
            };
            let name = entry.file_name();
            if name == ".DS_Store" && kind.is_file() {
                continue;
            }
            empty = false;
            if kind.is_dir()
                && !matches!(
                    name.to_str(),
                    Some(
                        ".git"
                            | "target"
                            | "node_modules"
                            | ".build"
                            | ".next"
                            | "dist"
                            | "__pycache__"
                    )
                )
            {
                walk(
                    root_path,
                    &entry.path(),
                    depth + 1,
                    visited,
                    ignored_dirs,
                    candidates,
                );
            }
        }
        if empty {
            candidates.push(format!("{rel}/"));
        }
    }

    let Ok((output, _)) = git_output(
        root,
        &[
            "ls-files",
            "-z",
            "--others",
            "--directory",
            "--exclude-standard",
        ],
    ) else {
        return candidates;
    };
    for relative in output
        .split_terminator('\0')
        .filter_map(|path| path.strip_suffix('/'))
    {
        let start = root_path.join(relative);
        if start.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            walk(
                root_path,
                &start,
                relative.split('/').count(),
                &mut visited,
                &ignored_dirs,
                &mut candidates,
            );
        }
    }
    if !candidates.is_empty() {
        // Git may collapse a whole untracked tree into a single root. Ask separately
        // about its empty descendants so ignore patterns inside that tree still apply.
        let Ok(ignored) = ignored_empty_dirs(root, &candidates) else {
            return Vec::new();
        };
        candidates.retain(|path| !ignored.contains(path.as_str()));
    }
    candidates.sort();
    candidates
}

fn ignored_empty_dirs(
    root: &str,
    paths: &[String],
) -> std::io::Result<std::collections::HashSet<String>> {
    use std::{io::Write, process::Stdio};

    let mut git = Command::new("git")
        .current_dir(root)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = git.stdin.take().expect("Git stdin is piped");
    let input = paths.join("\0") + "\0";
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = git.wait_with_output();
    writer.join().expect("Git input writer panicked")?;
    let output = output?;
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Err(std::io::Error::other(
            "Git could not check ignored directories",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}

pub fn repo_summary(path: &str) -> RepoSummary {
    let branch = run(path, &["symbolic-ref", "--short", "HEAD"])
        .unwrap_or_else(|_| "HEAD".into())
        .trim()
        .to_string();
    let wip_count = run(path, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|status| status.split('\0').filter(|e| e.len() >= 3).count())
        .unwrap_or(0);
    RepoSummary { branch, wip_count }
}

#[cfg(test)]
pub fn run_shell(root: &str, shell: &str, command: &str) -> Result<String, String> {
    let shell_bin = if shell.trim().is_empty() {
        "/bin/zsh"
    } else {
        shell.trim()
    };
    let output = Command::new(shell_bin)
        .arg("-c")
        .arg(command)
        .current_dir(root)
        .env("TERM", "dumb")
        .env("GIT_PAGER", "cat")
        .output()
        .map_err(|e| format!("Failed to start {shell_bin}: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
    if output.status.success() {
        Ok(combined)
    } else if combined.trim().is_empty() {
        Err(format!("Exited with status {}", output.status))
    } else {
        Err(combined)
    }
}

pub fn list_ssh_public_keys() -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("HOME") else {
        return vec![];
    };
    let ssh_dir = std::path::PathBuf::from(home).join(".ssh");
    let Ok(entries) = std::fs::read_dir(&ssh_dir) else {
        return vec![];
    };
    let mut keys = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("pub") {
            if let (Some(name), Ok(content)) = (
                path.file_name().and_then(|n| n.to_str()),
                std::fs::read_to_string(&path),
            ) {
                keys.push((name.to_string(), content.trim().to_string()));
            }
        }
    }
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    keys
}

pub fn generate_ssh_key(name: &str) -> Result<String, String> {
    let home = std::env::var_os("HOME").ok_or("HOME directory is not set")?;
    let ssh_dir = std::path::PathBuf::from(home).join(".ssh");
    std::fs::create_dir_all(&ssh_dir).map_err(|e| e.to_string())?;
    let clean = name
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .collect::<String>();
    let filename = if clean.is_empty() {
        "id_ed25519_gitscylla".to_string()
    } else {
        clean
    };
    let target = ssh_dir.join(&filename);
    if target.exists() {
        return Err(format!("SSH key {filename} already exists"));
    }
    let out = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", "gitscylla", "-f"])
        .arg(&target)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(format!("Generated ~/.ssh/{filename}.pub"))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn discard_file(root: &str, path: &str, untracked: bool) -> Result<String, String> {
    if untracked {
        let full = Path::new(root).join(path.trim_end_matches('/'));
        if path.ends_with('/') {
            if !is_empty_dir_path(root, path) {
                return Err(format!("{path} is no longer an empty directory"));
            }
            match std::fs::remove_file(full.join(".DS_Store")) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
            std::fs::remove_dir(&full).map_err(|e| format!("Could not delete {path}: {e}"))?;
            return Ok(format!("Removed empty directory {path}"));
        }
        match std::fs::remove_file(&full) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        Ok(format!("Removed untracked file {path}"))
    } else {
        run(root, &["checkout", "--", path])
    }
}

pub fn append_gitignore(root: &str, pattern: &str) -> Result<String, String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err("Empty ignore pattern".into());
    }
    let path = Path::new(root).join(".gitignore");
    let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.lines().any(|line| line.trim() == pattern) {
        return Ok(format!("{pattern} is already in .gitignore"));
    }
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    existing.push_str(pattern);
    existing.push('\n');
    std::fs::write(&path, existing).map_err(|e| e.to_string())?;
    Ok(format!("Added {pattern} to .gitignore"))
}

pub fn reflog(root: &str) -> Result<Vec<(String, String, String)>, String> {
    let out = run(root, &["reflog", "-n", "50", "--format=%h%x1f%gd%x1f%gs"])?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\x1f');
            Some((
                parts.next()?.to_string(),
                parts.next()?.to_string(),
                parts.next()?.to_string(),
            ))
        })
        .collect())
}

pub fn rebase_commits(root: &str, base: &str) -> Result<Vec<(String, String)>, String> {
    let range = format!("{base}..HEAD");
    let out = run(root, &["log", "--reverse", "--format=%h%x1f%s", &range])?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let (sha, subj) = line.split_once('\x1f')?;
            Some((sha.to_string(), subj.to_string()))
        })
        .collect())
}

pub fn run_interactive_rebase(
    root: &str,
    base: &str,
    todo_lines: &[String],
) -> Result<String, String> {
    let stamp = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let todo_path = std::env::temp_dir().join(format!("gitscylla-rebase-todo-{stamp}.txt"));
    let editor_path = std::env::temp_dir().join(format!("gitscylla-rebase-editor-{stamp}.sh"));
    let mut content = todo_lines.join("\n");
    content.push('\n');
    std::fs::write(&todo_path, &content).map_err(|e| e.to_string())?;
    let escaped_todo = todo_path.to_string_lossy().replace('\'', "'\\''");
    let script = format!("#!/bin/sh\ncp '{escaped_todo}' \"$1\"\n");
    std::fs::write(&editor_path, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&editor_path, std::fs::Permissions::from_mode(0o700));
    }
    let started = std::time::Instant::now();
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=false", "-c", "core.editor=true", "rebase", "-i", base])
        .env("GIT_SEQUENCE_EDITOR", &editor_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&todo_path);
    let _ = std::fs::remove_file(&editor_path);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let exit_code = out.status.code().unwrap_or(if out.status.success() { 0 } else { 1 });
    record_console(
        root,
        &["rebase", "-i", base],
        stdout.as_bytes(),
        stderr.as_bytes(),
        exit_code,
        started.elapsed().as_millis() as u64,
    );
    if out.status.success() {
        Ok(stdout.trim().to_string())
    } else {
        let combined = format!("{stdout}{stderr}");
        Err(combined.trim().to_string())
    }
}

fn parse_worktrees(root: &str) -> Vec<String> {
    let Ok(out) = run(root, &["worktree", "list", "--porcelain"]) else {
        return vec![];
    };
    let mut list = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_branch: Option<String> = None;
    let flush = |list: &mut Vec<String>, path: &mut Option<String>, branch: &mut Option<String>| {
        if let Some(p) = path.take() {
            if let Some(b) = branch.take() {
                list.push(format!("{p}  [{b}]"));
            } else {
                list.push(p);
            }
        }
    };
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            flush(&mut list, &mut cur_path, &mut cur_branch);
            cur_path = Some(p.trim().to_string());
        } else if let Some(b) = line.strip_prefix("branch ") {
            cur_branch = Some(
                b.trim()
                    .trim_start_matches("refs/heads/")
                    .to_string(),
            );
        }
    }
    flush(&mut list, &mut cur_path, &mut cur_branch);
    list
}

pub fn parse_track_counts(track: &str) -> Option<(usize, usize)> {
    let mut ahead = 0usize;
    let mut behind = 0usize;
    for part in track.split(',') {
        let p = part.trim();
        if let Some(n) = p.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = p.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    if ahead > 0 || behind > 0 {
        Some((ahead, behind))
    } else {
        None
    }
}

fn load_ahead_behind(root: &str) -> std::collections::HashMap<String, (usize, usize)> {
    let Ok(out) = run(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:short)\t%(upstream:track,nobracket)",
            "refs/heads",
        ],
    ) else {
        return std::collections::HashMap::new();
    };
    out.lines()
        .filter_map(|line| {
            let (branch, track) = line.split_once('\t')?;
            let counts = parse_track_counts(track)?;
            Some((branch.trim().to_string(), counts))
        })
        .collect()
}

pub fn branch_commit_ids(root: &str, branch: &str, limit: usize) -> Result<std::collections::HashSet<String>, String> {
    let count = format!("--max-count={limit}");
    let out = run(root, &["rev-list", &count, branch])?;
    Ok(out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

pub fn branch_exclusive_commit_ids(
    root: &str,
    branch: &str,
    limit: usize,
) -> Result<std::collections::HashSet<String>, String> {
    let count = format!("--max-count={limit}");
    let excl_local = format!("--exclude=refs/heads/{branch}");
    let excl_remote = format!("--exclude=refs/remotes/{branch}");
    let out = run(
        root,
        &[
            "rev-list",
            &count,
            branch,
            "--not",
            &excl_local,
            &excl_remote,
            "--exclude=refs/stash",
            "--all",
        ],
    )?;
    Ok(out
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

pub fn compare_revisions(root: &str, from: &str, to: &str) -> Result<String, String> {
    let range = format!("{from}..{to}");
    run(root, &["diff", "--stat", "--no-color", &range])
}

/// Convert a Git remote URL (SSH or HTTPS) and commit SHA into a web commit URL (local string transform, no network).
pub fn commit_remote_url(remote_url: &str, sha: &str) -> Option<String> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let base = if let Some(rest) = trimmed.strip_prefix("https://") {
        let host_path = rest.split('@').next_back().unwrap_or(rest);
        format!("https://{host_path}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        let host_path = rest.split('@').next_back().unwrap_or(rest);
        format!("http://{host_path}")
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let host_path = rest.split('@').next_back().unwrap_or(rest);
        format!("https://{host_path}")
    } else if let Some((left, path)) = trimmed.split_once(':') {
        let host = left.split('@').next_back().unwrap_or(left);
        if host.is_empty() || path.is_empty() {
            return None;
        }
        format!("https://{host}/{}", path.trim_start_matches('/'))
    } else {
        return None;
    };
    let segment = if base.contains("bitbucket.org") {
        "commits"
    } else if base.contains("gitlab.") {
        "-/commit"
    } else {
        "commit"
    };
    Some(format!("{base}/{segment}/{sha}"))
}

pub fn read_commit_template(root: &str) -> Option<(String, String)> {
    let raw_path = run(root, &["config", "--get", "commit.template"]).ok()?;
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(rest))
            .unwrap_or_else(|| std::path::PathBuf::from(trimmed))
    } else {
        let p = std::path::PathBuf::from(trimmed);
        if p.is_absolute() {
            p
        } else {
            Path::new(root).join(p)
        }
    };
    let content = std::fs::read_to_string(expanded).ok()?;
    let mut lines = content
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'));
    let summary = lines.next().unwrap_or("").trim().to_string();
    let description = lines
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    if summary.is_empty() && description.is_empty() {
        None
    } else {
        Some((summary, description))
    }
}

pub fn remote_url(root: &str, remote: &str) -> String {
    run(root, &["remote", "get-url", remote])
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn load_ignored_files(root: &str) -> Vec<String> {
    let Ok(out) = run(root, &["status", "--porcelain=v1", "-z", "--ignored=matching"]) else {
        return vec![];
    };
    out.split('\0')
        .filter_map(|entry| {
            let path = entry.strip_prefix("!! ")?;
            (!path.is_empty()).then(|| path.to_string())
        })
        .collect()
}

fn is_bisecting(root: &str) -> bool {
    run(root, &["rev-parse", "--path-format=absolute", "--git-path", "BISECT_START"])
        .is_ok_and(|p| Path::new(p.trim_end_matches('\n')).exists())
}

pub fn grep_files(root: &str, query: &str) -> Result<Vec<(String, usize, String)>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=false"])
        .args(["grep", "-n", "-I", "-i", "--max-count=5", "-F", "--", q])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&o.stdout);
    Ok(stdout
        .lines()
        .take(100)
        .filter_map(|line| {
            let (path, rest) = line.split_once(':')?;
            let (line_no, snippet) = rest.split_once(':')?;
            let num = line_no.parse::<usize>().ok()?;
            Some((path.to_string(), num, snippet.trim().to_string()))
        })
        .collect())
}

pub fn list_local_config(root: &str) -> Result<Vec<(String, String)>, String> {
    let out = run(root, &["config", "--local", "--list"])?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect())
}

pub fn contributors(root: &str) -> Result<Vec<(usize, String)>, String> {
    let out = run(root, &["shortlog", "-sn", "--all"])?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let (count_str, name) = trimmed.split_once('\t').or_else(|| trimmed.split_once(' '))?;
            let count = count_str.trim().parse::<usize>().ok()?;
            Some((count, name.trim().to_string()))
        })
        .collect())
}

fn parse_submodules(root: &str) -> Vec<String> {
    let Ok(out) = run(root, &["submodule", "status"]) else {
        return vec![];
    };
    out.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let mut parts = trimmed.split_whitespace();
            let _sha = parts.next()?;
            let path = parts.next()?;
            Some(path.to_string())
        })
        .collect()
}
pub fn run(path: &str, args: &[&str]) -> Result<String, String> {
    let out = git_output(path, args)?;
    Ok(if out.0.trim().is_empty() {
        out.1
    } else {
        out.0
    })
}

pub fn show_file(root: &str, revision: &str, path: &str) -> Result<String, String> {
    git_output(root, &["show", &format!("{revision}:{path}")]).map(|(stdout, _)| stdout)
}

pub struct ReviewDiff {
    pub patch: String,
    pub rename_warning: Option<String>,
}

pub fn staged_review_diff(root: &str, path: Option<&str>) -> Result<ReviewDiff, String> {
    staged_review_diff_with(root, path, || {}, || {})
}

fn staged_review_head(root: &str) -> Result<Option<String>, String> {
    match git_output(root, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        Ok((head, _)) => Ok(Some(head.trim().to_owned())),
        Err(err) => {
            let (target, _) = git_output(root, &["symbolic-ref", "--quiet", "--no-recurse", "HEAD"])
                .map_err(|_| err.clone())?;
            let check = git_command_output(
                root,
                &["show-ref", "--exists", "--", target.trim_end_matches('\n')],
                None,
            )?;
            match check.status.code() {
                Some(2) => Ok(None),
                Some(129) => Err(
                    "Reviewing staged changes before the first commit requires Git 2.43 or later. Update Git and try again."
                        .into(),
                ),
                _ => Err(err),
            }
        }
    }
}

fn staged_review_base(root: &str, head: Option<&str>) -> Result<String, String> {
    match head {
        Some(head) => run(root, &["rev-parse", "--verify", &format!("{head}^{{tree}}")]),
        None => run(root, &["hash-object", "-t", "tree", "/dev/null"]),
    }
}

fn staged_review_index(
    root: &str,
    index_override: Option<&Path>,
) -> Result<std::path::PathBuf, String> {
    let (mut index, _) = git_bytes_with_index(
        root,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        index_override,
    )?;
    if index.last() == Some(&b'\n') {
        index.pop();
    }
    os_string_from_git_path(index).map(Into::into)
}

fn staged_review_diff_with(
    root: &str,
    path: Option<&str>,
    after_base_resolution: impl FnOnce(),
    after_rename_discovery: impl FnOnce(),
) -> Result<ReviewDiff, String> {
    let index = staged_review_index(root, None)?;
    let mut after_base_resolution = Some(after_base_resolution);
    let mut retries = 0;
    let (base, _snapshot, snapshot_index) = loop {
        let head = staged_review_head(root)?;
        let base = staged_review_base(root, head.as_deref())?;
        if let Some(after_base_resolution) = after_base_resolution.take() {
            after_base_resolution();
        }
        let snapshot = tempfile::tempdir().map_err(|err| err.to_string())?;
        let snapshot_index = snapshot.path().join("index");
        // Git publishes index updates by replacing the file. Copying it keeps both
        // commands on the same version, including indexes with unmerged entries.
        match std::fs::copy(&index, &snapshot_index) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("Could not snapshot the Git index: {err}")),
        }
        if staged_review_head(root)? == head {
            break (base, snapshot, snapshot_index);
        }
        if retries == 2 {
            return Err("HEAD kept changing while capturing the staged changes. Try again.".into());
        }
        retries += 1;
    };
    let snapshot_diff = |args: &[OsString]| {
        git_bytes_with_index(root, args, Some(&snapshot_index))
    };
    let mut args: Vec<OsString> = [
        "diff",
        "--cached",
        "--ignore-submodules=none",
        "--find-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        base.trim(),
    ]
    .map(OsString::from)
    .into();

    let mut rename_warning = None;
    if let Some(path) = path {
        // Git needs both paths to detect the rename in a path-filtered diff.
        let mut rename_args = args.clone();
        rename_args.extend(["--name-status", "-z", "--diff-filter=R", "--"].map(OsString::from));
        let (renames, stderr) = snapshot_diff(&rename_args)?;
        rename_warning = skipped_rename_warning(&stderr);
        after_rename_discovery();
        args.push("--".into());
        args.push(exact_diff_pathspec(path.as_bytes())?);
        let mut fields = renames.split(|&byte| byte == 0);
        while let (Some(_status), Some(source), Some(destination)) =
            (fields.next(), fields.next(), fields.next())
        {
            let other = if destination == path.as_bytes() {
                source
            } else if source == path.as_bytes() {
                destination
            } else {
                continue;
            };
            args.push(exact_diff_pathspec(other)?);
            break;
        }
    } else {
        args.push("--".into());
    }
    let (stdout, stderr) = snapshot_diff(&args)?;
    Ok(ReviewDiff {
        patch: String::from_utf8_lossy(&stdout).into_owned(),
        rename_warning: rename_warning.or_else(|| skipped_rename_warning(&stderr)),
    })
}

fn skipped_rename_warning(stderr: &[u8]) -> Option<String> {
    let stderr = String::from_utf8_lossy(stderr);
    stderr
        .contains("exhaustive rename detection was skipped")
        .then(|| stderr.trim().to_owned())
}

fn exact_diff_pathspec(path: &[u8]) -> Result<OsString, String> {
    let mut pathspec = b":(top,glob)".to_vec();
    for (index, &byte) in path.iter().enumerate() {
        // Force glob matching even for plain names, which Git would treat
        // as directory prefixes. Escape metacharacters to keep the match literal.
        if index == 0 || matches!(byte, b'\\' | b'*' | b'?' | b'[' | b']') {
            pathspec.push(b'\\');
        }
        pathspec.push(byte);
    }
    os_string_from_git_path(pathspec)
}

fn os_string_from_git_path(path: Vec<u8>) -> Result<OsString, String> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(OsString::from_vec(path))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(path)
            .map(OsString::from)
            .map_err(|err| format!("Git path is not valid UTF-8: {err}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryFileInfo {
    pub path: String,
    pub kind: &'static str,
    pub old_size: Option<u64>,
    pub new_size: Option<u64>,
    pub old_dims: Option<(u32, u32)>,
    pub new_dims: Option<(u32, u32)>,
    pub is_image: bool,
    pub old_preview_path: Option<std::path::PathBuf>,
    pub preview_path: Option<std::path::PathBuf>,
}

pub fn read_file_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(max_bytes.min(8192));
    file.by_ref()
        .take(max_bytes as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

pub fn detect_binary_kind(path: &str, head: &[u8]) -> &'static str {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "PNG Image";
    }
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        return "JPEG Image";
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return "GIF Image";
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return "WebP Image";
    }
    if head.starts_with(b"BM") && head.len() >= 26 {
        return "BMP Image";
    }
    if head.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return "ICO Icon";
    }
    if head.starts_with(b"%PDF-") {
        return "PDF Document";
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return "ZIP Archive";
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        return "GZIP Archive";
    }
    if head.starts_with(b"\x00asm") {
        return "WebAssembly Module";
    }
    if head.starts_with(b"SQLite format 3\0") {
        return "SQLite Database";
    }
    if head.starts_with(b"\x7fELF") {
        return "ELF Executable";
    }
    if head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xfe, 0xed, 0xfa, 0xcf])
        || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
    {
        return "Mach-O Binary";
    }
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "PNG Image",
        "jpg" | "jpeg" => "JPEG Image",
        "gif" => "GIF Image",
        "webp" => "WebP Image",
        "bmp" => "BMP Image",
        "ico" => "ICO Icon",
        "icns" => "macOS Icon",
        "pdf" => "PDF Document",
        "zip" | "jar" | "apk" | "ipa" => "ZIP Archive",
        "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" => "Compressed Archive",
        "dmg" => "macOS Disk Image",
        "ttf" | "otf" | "woff" | "woff2" => "Font File",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "Audio File",
        "mp4" | "mov" | "mkv" | "webm" => "Video File",
        "db" | "sqlite" | "sqlite3" => "Database File",
        _ => "Binary File",
    }
}

pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + 4-byte length + "IHDR" + 4-byte width + 4-byte height
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF: "GIF87a"/"GIF89a" + little-endian u16 width, u16 height
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }
    // BMP: "BM" + DIB header width/height at offsets 18..26
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG: scan SOF0..SOF3 markers
    if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xff {
                break;
            }
            while i < bytes.len() && bytes[i] == 0xff {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if matches!(marker, 0xc0..=0xc3) && i + 7 <= bytes.len() {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            if seg_len < 2 {
                break;
            }
            i += seg_len;
        }
    }
    None
}

pub fn write_preview_temp(key: &str, path: &str, bytes: &[u8]) -> Option<std::path::PathBuf> {
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return None;
    }
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("bin")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let dir = std::env::temp_dir().join("gitscylla-img-preview");
    std::fs::create_dir_all(&dir).ok()?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes.iter().take(4096).chain(bytes.iter().rev().take(1024)) {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash ^= bytes.len() as u64;
    let safe_key: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(64)
        .collect();
    let out = dir.join(format!("{safe_key}_{hash:016x}.{ext}"));
    if !out.exists() {
        std::fs::write(&out, bytes).ok()?;
    }
    Some(out)
}

pub fn is_binary_bytes(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8000)];
    if sample.contains(&0) {
        return true;
    }
    match std::str::from_utf8(sample) {
        Ok(_) => false,
        Err(err) => {
            // Allow a truncated multi-byte UTF-8 sequence right at the 8000-byte boundary.
            !(err.error_len().is_none() && sample.len() == 8000 && err.valid_up_to() >= 7996)
        }
    }
}

pub fn is_binary_diff(diff: &str) -> bool {
    diff.lines().any(|line| {
        (line.starts_with("Binary files ") && line.ends_with(" differ"))
            || line == "GIT binary patch"
    })
}

pub fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

pub fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn show_file_bytes(root: &str, revision: &str, path: &str) -> Result<Vec<u8>, String> {
    let spec = format!("{revision}:{path}");
    git_bytes(root, &["show", &spec]).map(|(stdout, _)| stdout)
}

pub fn object_size(root: &str, revision: &str, path: &str) -> Option<u64> {
    let spec = format!("{revision}:{path}");
    let (stdout, _) = git_output(root, &["cat-file", "-s", &spec]).ok()?;
    stdout.trim().parse::<u64>().ok()
}

/// Computes a fast, silent local fingerprint of a Git repository's working tree,
/// index, HEAD, refs, stashes, pending operations, and (optionally) currently open file.
/// Does not perform any network I/O and does not log to the live Git Console.
pub fn repo_fingerprint(root: &str, open_file: Option<&str>) -> Option<String> {
    let run_silent = |args: &[&str]| -> Option<String> {
        let mut cmd = Command::new("git");
        cmd.current_dir(root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "core.quotepath=false"])
            .args(args);
        let out = cmd.output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let status = run_silent(&["status", "--porcelain=v1", "-uall", "--branch"])?;
    let refs = run_silent(&[
        "for-each-ref",
        "--format=%(refname):%(objectname)",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
        "refs/stash",
    ])
    .unwrap_or_default();
    let head = run_silent(&["rev-parse", "--verify", "HEAD"]).unwrap_or_else(|| "UNBORN".into());
    let git_dir = run_silent(&["rev-parse", "--git-dir"])
        .map(|s| {
            let p = std::path::PathBuf::from(s.trim());
            if p.is_absolute() {
                p
            } else {
                std::path::Path::new(root).join(p)
            }
        })
        .unwrap_or_else(|| std::path::Path::new(root).join(".git"));
    let mut ops = String::new();
    for marker in [
        "MERGE_HEAD",
        "REBASE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
    ] {
        if git_dir.join(marker).exists() {
            ops.push_str(marker);
            ops.push(',');
        }
    }
    let open_meta = open_file
        .filter(|p| !p.is_empty())
        .and_then(|rel| std::fs::metadata(std::path::Path::new(root).join(rel)).ok())
        .map(|m| {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}:{secs}", m.len())
        })
        .unwrap_or_default();
    let empty_dirs = find_empty_untracked_dirs(root, &[]).join("\0");
    Some(format!(
        "{}\x1e{}\x1e{}\x1e{}\x1e{}\x1e{}",
        head.trim(),
        ops,
        open_meta,
        status,
        refs,
        empty_dirs
    ))
}

pub fn stash_commit(root: &str, stash_ref: &str) -> Result<Commit, String> {
    let (stdout, _) = git_output(
        root,
        &[
            "show",
            "-s",
            "--date=format:%b %d, %Y at %H:%M",
            "--format=%H%x1f%P%x1f%D%x1f%s%x1f%an%x1f%ae%x1f%ar%x1f%ad%x1f%b%x1f%cn%x1f%cr",
            stash_ref,
        ],
    )?;
    let mut parts = stdout.trim_end_matches('\n').split('\x1f');
    let id = parts.next().unwrap_or(stash_ref).to_string();
    let parents = parts
        .next()
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let refs = parts.next().unwrap_or("").to_string();
    let raw_subject = parts.next().unwrap_or(stash_ref);
    let subject = raw_subject
        .strip_prefix("On ")
        .and_then(|s| s.split_once(": "))
        .map(|(_, msg)| msg)
        .unwrap_or(raw_subject)
        .to_string();
    Ok(Commit {
        id,
        parents,
        refs,
        subject,
        author: parts.next().unwrap_or("").to_string(),
        author_email: parts.next().unwrap_or("").to_string(),
        date: parts.next().unwrap_or("").to_string(),
        date_time: parts.next().unwrap_or("").to_string(),
        body: parts.next().unwrap_or("").trim().to_string(),
        committer: parts.next().unwrap_or("").to_string(),
        committed_date: parts.next().unwrap_or("").to_string(),
        sig_status: String::new(),
        signer: String::new(),
    })
}

pub fn stash_paths_and_statuses(
    root: &str,
    stash_ref: &str,
) -> Result<(Vec<String>, std::collections::HashMap<String, char>), String> {
    let (stdout, _) = git_output(
        root,
        &[
            "stash",
            "show",
            "--include-untracked",
            "--name-status",
            "-z",
            stash_ref,
        ],
    )
    .or_else(|_| {
        git_output(
            root,
            &[
                "show",
                "--format=",
                "--diff-merges=first-parent",
                "--name-status",
                "-z",
                stash_ref,
            ],
        )
    })?;
    let mut map = std::collections::HashMap::new();
    let mut paths = Vec::new();
    let mut iter = stdout.split_terminator('\0').filter(|s| !s.is_empty());
    while let Some(status) = iter.next() {
        let code = status.chars().next().unwrap_or('M');
        if matches!(code, 'R' | 'C') {
            let _old = iter.next();
            if let Some(new_path) = iter.next() {
                map.insert(new_path.to_owned(), code);
                paths.push(new_path.to_owned());
            }
        } else if let Some(path) = iter.next() {
            map.insert(path.to_owned(), code);
            paths.push(path.to_owned());
        }
    }
    paths.sort_unstable();
    paths.dedup();
    Ok((paths, map))
}

pub fn stash_file_diff(
    root: &str,
    stash_ref: &str,
    path: &str,
    context_lines: usize,
    ignore_whitespace: bool,
) -> Result<String, String> {
    let unified = format!("--unified={context_lines}");
    let mut args = vec![
        "--literal-pathspecs",
        "stash",
        "show",
        "--include-untracked",
        "-p",
        "--no-ext-diff",
        "--no-color",
        &unified,
    ];
    if ignore_whitespace {
        args.push("--ignore-space-change");
    }
    args.extend([stash_ref, "--", path]);
    let diff = run(root, &args)?;
    if !diff.trim().is_empty() {
        return Ok(diff);
    }
    // Fallback for untracked files stored in the stash's 3rd parent commit (stash^3).
    let rev3 = format!("{stash_ref}^3");
    if let Ok(content) = show_file(root, &rev3, path) {
        let count = content.lines().count();
        let mut synthetic = format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{count} @@\n"
        );
        for line in content.lines() {
            synthetic.push('+');
            synthetic.push_str(line);
            synthetic.push('\n');
        }
        return Ok(synthetic);
    }
    Ok(diff)
}

pub fn diff_paths_and_statuses(
    root: &str,
    base: &str,
    head: &str,
) -> Result<(Vec<String>, std::collections::HashMap<String, char>), String> {
    let (stdout, _) = git_output(root, &["diff", "--name-status", "-z", base, head])?;
    let mut paths = Vec::new();
    let mut map = std::collections::HashMap::new();
    let mut iter = stdout.split_terminator('\0').filter(|s| !s.is_empty());
    while let Some(status) = iter.next() {
        let code = status.chars().next().unwrap_or('M');
        if matches!(code, 'R' | 'C') {
            let _old = iter.next();
            if let Some(new_path) = iter.next() {
                paths.push(new_path.to_owned());
                map.insert(new_path.to_owned(), code);
            }
        } else if let Some(path) = iter.next() {
            paths.push(path.to_owned());
            map.insert(path.to_owned(), code);
        }
    }
    Ok((paths, map))
}

pub fn commit_file_statuses(
    root: &str,
    revision: &str,
) -> Result<std::collections::HashMap<String, char>, String> {
    let (stdout, _) = git_output(
        root,
        &[
            "show",
            "--format=",
            "--diff-merges=first-parent",
            "--name-status",
            "-z",
            revision,
        ],
    )?;
    let mut map = std::collections::HashMap::new();
    let mut iter = stdout.split_terminator('\0').filter(|s| !s.is_empty());
    while let Some(status) = iter.next() {
        let code = status.chars().next().unwrap_or('M');
        if matches!(code, 'R' | 'C') {
            let _old = iter.next();
            if let Some(new_path) = iter.next() {
                map.insert(new_path.to_owned(), code);
            }
        } else if let Some(path) = iter.next() {
            map.insert(path.to_owned(), code);
        }
    }
    Ok(map)
}

pub fn parse_numstat(raw: &str) -> std::collections::HashMap<String, (usize, usize)> {
    let mut map = std::collections::HashMap::new();
    for line in raw.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(add_s), Some(del_s), Some(path_s)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let add = add_s.trim().parse::<usize>().unwrap_or(0);
        let del = del_s.trim().parse::<usize>().unwrap_or(0);
        // Handle rename syntax like "dir/{old => new}/file" or "old => new"
        let path = if let Some((prefix, rest)) = path_s.split_once('{') {
            if let Some((mid, suffix)) = rest.split_once('}') {
                let new_part = mid.split_once(" => ").map(|(_, n)| n).unwrap_or(mid);
                format!("{prefix}{new_part}{suffix}")
                    .replace("//", "/")
            } else {
                path_s.to_owned()
            }
        } else if let Some((_, new_path)) = path_s.split_once(" => ") {
            new_path.to_owned()
        } else {
            path_s.to_owned()
        };
        if !path.is_empty() {
            map.insert(path, (add, del));
        }
    }
    map
}

pub fn commit_file_numstat(
    root: &str,
    revision: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let (stdout, _) = git_output(
        root,
        &[
            "show",
            "--format=",
            "--diff-merges=first-parent",
            "--numstat",
            revision,
        ],
    )?;
    Ok(parse_numstat(&stdout))
}

pub fn diff_file_numstat(
    root: &str,
    base: &str,
    head: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let (stdout, _) = git_output(root, &["diff", "--numstat", base, head])?;
    Ok(parse_numstat(&stdout))
}

pub fn parse_coauthors(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.len() > 15 && trimmed[..15].eq_ignore_ascii_case("co-authored-by:") {
            let rest = trimmed[15..].trim();
            let name = rest
                .split('<')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(rest);
            if !name.is_empty() && !out.iter().any(|existing: &String| existing == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

pub fn commit_paths(root: &str, revision: &str, all: bool) -> Result<Vec<String>, String> {
    let args = if all {
        vec![
            "ls-tree",
            "-r",
            "--full-tree",
            "--name-only",
            "-z",
            revision,
        ]
    } else {
        vec![
            "show",
            "--format=",
            "--diff-merges=first-parent",
            "--name-only",
            "-z",
            revision,
        ]
    };
    let (stdout, _) = git_output(root, &args)?;
    let mut paths: Vec<_> = stdout
        .split_terminator('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    paths.sort_unstable();
    paths.dedup();
    Ok(paths)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileHistoryEntry {
    pub sha: String,
    pub short_sha: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameLine {
    pub sha: String,
    pub short_sha: String,
    pub author: String,
    pub date: String,
    pub timestamp: i64,
    pub summary: String,
    pub line_no: usize,
    pub text: String,
}

fn format_epoch_dmy(secs: i64) -> String {
    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{d:02}/{m:02}/{year:04}")
}

pub fn file_history_entries(
    root: &str,
    revision: &str,
    path: &str,
) -> Result<Vec<FileHistoryEntry>, String> {
    let (stdout, _) = git_output(
        root,
        &[
            "--literal-pathspecs",
            "log",
            "--follow",
            "--date-order",
            "--date=format:%d/%m/%Y",
            "--format=%H%x1f%h%x1f%ad%x1f%an%x1f%s",
            revision,
            "--",
            path,
        ],
    )?;
    let mut entries = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split('\x1f');
        let sha = parts.next().unwrap_or("").trim();
        if sha.is_empty() {
            continue;
        }
        entries.push(FileHistoryEntry {
            sha: sha.to_string(),
            short_sha: parts.next().unwrap_or("").to_string(),
            date: parts.next().unwrap_or("").to_string(),
            author: parts.next().unwrap_or("").to_string(),
            subject: parts.next().unwrap_or("").to_string(),
        });
    }
    Ok(entries)
}

pub fn parse_blame_porcelain(raw: &str) -> Vec<BlameLine> {
    let mut out = Vec::new();
    let mut sha = String::new();
    let mut author = String::new();
    let mut date = String::new();
    let mut timestamp = 0i64;
    let mut summary = String::new();
    let mut line_no = 0usize;

    for line in raw.lines() {
        if let Some(code) = line.strip_prefix('\t') {
            let short_sha = sha.chars().take(7).collect();
            out.push(BlameLine {
                sha: sha.clone(),
                short_sha,
                author: author.clone(),
                date: date.clone(),
                timestamp,
                summary: summary.clone(),
                line_no,
                text: code.to_string(),
            });
            continue;
        }
        if let Some(val) = line.strip_prefix("author ") {
            author = val.to_string();
        } else if let Some(val) = line.strip_prefix("author-time ") {
            if let Ok(ts) = val.trim().parse::<i64>() {
                timestamp = ts;
                date = format_epoch_dmy(ts);
            }
        } else if let Some(val) = line.strip_prefix("summary ") {
            summary = val.to_string();
        } else if line.len() >= 40 && line.as_bytes()[..40].iter().all(u8::is_ascii_hexdigit) {
            let mut parts = line.split_whitespace();
            sha = parts.next().unwrap_or("").to_string();
            let _orig_line = parts.next();
            line_no = parts
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(out.len() + 1);
        }
    }
    out
}

pub fn file_blame_lines(
    root: &str,
    revision: &str,
    path: &str,
) -> Result<Vec<BlameLine>, String> {
    let (stdout, _) = git_output(
        root,
        &["--literal-pathspecs", "blame", "--line-porcelain", revision, "--", path],
    )?;
    Ok(parse_blame_porcelain(&stdout))
}

#[allow(dead_code)]
pub fn file_history(root: &str, revision: &str, path: &str) -> Result<String, String> {
    git_output(
        root,
        &[
            "--literal-pathspecs",
            "log",
            "--follow",
            "--date-order",
            "--format=%h  %as  %an  %s",
            revision,
            "--",
            path,
        ],
    )
    .map(|(stdout, _)| stdout)
}

#[allow(dead_code)]
pub fn file_blame(root: &str, revision: &str, path: &str) -> Result<String, String> {
    git_output(root, &["blame", "--date=short", revision, "--", path]).map(|(stdout, _)| stdout)
}

pub fn commit_patch(root: &str, revision: &str) -> Result<Vec<u8>, String> {
    git_bytes(
        root,
        &[
            "show",
            "--format=",
            "--binary",
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--diff-merges=first-parent",
            revision,
            "--",
        ],
    )
    .map(|(stdout, _)| stdout)
}

fn git_output(path: &str, args: &[&str]) -> Result<(String, String), String> {
    git_bytes(path, args).map(|(stdout, stderr)| {
        (
            String::from_utf8_lossy(&stdout).into_owned(),
            String::from_utf8_lossy(&stderr).into_owned(),
        )
    })
}

static SELECTED_SSH_KEY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

#[derive(Clone, Debug)]
pub struct GitConsoleEntry {
    pub timestamp: String,
    pub repo_name: String,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub duration_ms: u64,
}

const MAX_CONSOLE_ENTRIES: usize = 400;
const MAX_CONSOLE_OUTPUT_BYTES: usize = 3072;

static GIT_CONSOLE: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<GitConsoleEntry>>> =
    std::sync::OnceLock::new();
static GIT_CONSOLE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn console_store() -> &'static std::sync::Mutex<std::collections::VecDeque<GitConsoleEntry>> {
    GIT_CONSOLE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}

fn format_now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_console_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let truncated = bytes.len() > MAX_CONSOLE_OUTPUT_BYTES;
    let slice = if truncated {
        &bytes[..MAX_CONSOLE_OUTPUT_BYTES]
    } else {
        bytes
    };
    let mut text = String::from_utf8_lossy(slice)
        .replace('\0', " ")
        .trim_end()
        .to_string();
    if truncated {
        text.push_str("\n… [output truncated]");
    }
    text
}

fn format_git_cmdline(args: &[&str]) -> String {
    let mut out = String::from("git");
    for arg in args {
        out.push(' ');
        if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
            out.push('\'');
            out.push_str(&arg.replace('\'', "'\\''"));
            out.push('\'');
        } else {
            out.push_str(arg);
        }
    }
    out
}

fn record_console(
    path: &str,
    args: &[&str],
    stdout: &[u8],
    stderr: &[u8],
    exit_code: i32,
    duration_ms: u64,
) {
    GIT_CONSOLE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let entry = GitConsoleEntry {
        timestamp: format_now_hms(),
        repo_name: name(path),
        command: format_git_cmdline(args),
        stdout: format_console_output(stdout),
        stderr: format_console_output(stderr),
        exit_code,
        duration_ms,
    };
    if let Ok(mut guard) = console_store().lock() {
        if guard.len() >= MAX_CONSOLE_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

pub fn console_entries() -> Vec<GitConsoleEntry> {
    console_store()
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn console_version() -> u64 {
    GIT_CONSOLE_SEQ.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn clear_console() {
    if let Ok(mut guard) = console_store().lock() {
        guard.clear();
    }
    GIT_CONSOLE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_selected_ssh_key(path: &str) {
    if let Ok(mut guard) = SELECTED_SSH_KEY.lock() {
        *guard = path.trim().to_string();
    }
}

pub fn needs_http_auth(error: &str) -> bool {
    error.contains("could not read Username")
        || error.contains("could not read Password")
        || error.contains("terminal prompts disabled")
        || error.contains("Authentication failed")
}

pub fn extract_auth_url(error: &str) -> Option<String> {
    for prefix in ["http://", "https://"] {
        if let Some(start) = error.find(prefix) {
            let rest = &error[start..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ')' | ']'))
                .unwrap_or(rest.len());
            let url = rest[..end].trim_end_matches(['.', ':', ';']);
            if !url.is_empty() {
                return Some(url.to_string());
            }
        }
    }
    None
}

pub fn run_with_credentials(
    path: &str,
    args: &[&str],
    username: &str,
    password: &str,
    save_to_keychain: bool,
    url: &str,
) -> Result<String, String> {
    use std::io::Write;
    let script_path = std::env::temp_dir().join(format!(
        "gitscylla-askpass-{}-{}.sh",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let script = "#!/bin/sh\ncase \"$1\" in\n  *sername*|*USER*) printf '%s\\n' \"$GITSCYLLA_USER\" ;;\n  *) printf '%s\\n' \"$GITSCYLLA_PASS\" ;;\nesac\n";
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
    }

    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(path)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .env("GIT_ASKPASS", &script_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env("GITSCYLLA_USER", username)
        .env("GITSCYLLA_PASS", password)
        .env_remove("VISUAL")
        .env_remove("EDITOR");
    let started = std::time::Instant::now();
    let out = cmd.output().map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&script_path);
    let o = out?;
    record_console(
        path,
        args,
        &o.stdout,
        &o.stderr,
        o.status.code().unwrap_or(-1),
        started.elapsed().as_millis() as u64,
    );
    if o.status.success() {
        if save_to_keychain && !url.trim().is_empty() {
            if let Ok(mut child) = Command::new("git")
                .args(["credential", "approve"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = write!(
                        stdin,
                        "url={}\nusername={}\npassword={}\n\n",
                        url.trim(),
                        username,
                        password
                    );
                }
                let _ = child.wait();
            }
        }
        let stdout = String::from_utf8_lossy(&o.stdout);
        let stderr = String::from_utf8_lossy(&o.stderr);
        Ok(if stdout.trim().is_empty() {
            stderr.into_owned()
        } else {
            stdout.into_owned()
        })
    } else {
        let out = String::from_utf8_lossy(&o.stdout);
        let err = String::from_utf8_lossy(&o.stderr);
        Err(format!("{out}{err}").trim().to_string())
    }
}

pub fn build_ssh_command(key_path: &str) -> String {
    let trimmed = key_path.trim();
    if trimmed.is_empty() {
        "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new".to_string()
    } else {
        let escaped = trimmed.replace('\'', "'\\''");
        format!(
            "ssh -i '{escaped}' -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=accept-new"
        )
    }
}

fn git_bytes(path: &str, args: &[&str]) -> Result<(Vec<u8>, Vec<u8>), String> {
    git_bytes_with_index(path, args, None)
}

fn git_bytes_with_index(
    path: &str,
    args: &[impl AsRef<OsStr>],
    index: Option<&Path>,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let o = git_command_output(path, args, index)?;
    if o.status.success() {
        Ok((o.stdout, o.stderr))
    } else {
        let out = String::from_utf8_lossy(&o.stdout);
        let err = String::from_utf8_lossy(&o.stderr);
        let output = format!("{out}{err}");
        if output.trim().is_empty() {
            Err(format!("Git exited with {}", o.status))
        } else {
            Err(output.trim_end().to_string())
        }
    }
}
fn git_command_output(
    path: &str,
    args: &[impl AsRef<OsStr>],
    index: Option<&Path>,
) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(path)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env_remove("VISUAL")
        .env_remove("EDITOR");
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index).env("GIT_OPTIONAL_LOCKS", "0");
        if args.first().is_some_and(|arg| arg.as_ref() == "diff") {
            // Match Git's rename-limit diagnostic independently of the user's locale.
            cmd.env("LC_ALL", "C");
        }
    }
    let selected_key = SELECTED_SSH_KEY
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    if !selected_key.is_empty() || std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", build_ssh_command(&selected_key));
    }
    let started = std::time::Instant::now();
    let o = if args.first().is_some_and(|arg| arg.as_ref() == "commit") {
        crate::terminal::capture_command(cmd)
    } else {
        cmd.output()
    }
    .map_err(|e| e.to_string())?;
    let display_args: Vec<_> = args
        .iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect();
    let display_args: Vec<_> = display_args.iter().map(|arg| arg.as_ref()).collect();
    record_console(
        path,
        &display_args,
        &o.stdout,
        &o.stderr,
        o.status.code().unwrap_or(-1),
        started.elapsed().as_millis() as u64,
    );
    Ok(o)
}

pub const HISTORY_PAGE_SIZE: usize = 300;

pub fn load(path: &str) -> Result<Repo, String> {
    load_with_history(path, HISTORY_PAGE_SIZE)
}

pub fn history(root: &str, limit: usize) -> Result<(Vec<Commit>, bool), String> {
    let count = format!("--max-count={}", limit + 1);
    let mut args = vec![
        "log",
        "--exclude=refs/stash",
        "--all",
        "--topo-order",
        "--date=format:%b %d, %Y at %H:%M",
        &count,
        "--format=%H%x1f%P%x1f%D%x1f%s%x1f%an%x1f%ae%x1f%ar%x1f%ad%x1f%cn%x1f%cr%x1f%G?%x1f%GS%x1f%b%x00",
    ];
    if run(root, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        args.push("HEAD");
    }
    let (log, _) = git_output(root, &args)?;
    let mut commits: Vec<_> = log
        .split('\0')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(13, '\x1f');
            Some(Commit {
                id: fields.next()?.into(),
                parents: fields
                    .next()?
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
                refs: fields.next()?.into(),
                subject: fields.next()?.into(),
                author: fields.next()?.into(),
                author_email: fields.next()?.into(),
                date: fields.next()?.into(),
                date_time: fields.next()?.into(),
                committer: fields.next()?.into(),
                committed_date: fields.next()?.into(),
                sig_status: fields.next()?.into(),
                signer: fields.next()?.into(),
                body: fields.next()?.into(),
            })
        })
        .collect();
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok((commits, has_more))
}

pub fn load_with_history(path: &str, limit: usize) -> Result<Repo, String> {
    let root = run(path, &["rev-parse", "--show-toplevel"])?
        .trim()
        .to_string();
    let branch = run(&root, &["symbolic-ref", "--short", "HEAD"])
        .unwrap_or_else(|_| "Detached HEAD".into())
        .trim()
        .to_string();
    let (commits, has_more_commits) = history(&root, limit)?;
    let status = run(&root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let mut entries = status.split('\0');
    let mut files = vec![];
    while let Some(e) = entries.next() {
        if e.len() < 3 {
            continue;
        }
        let b = e.as_bytes();
        files.push(File {
            path: e[3..].into(),
            index: b[0] as char,
            work: b[1] as char,
        });
        if b[0] == b'R' || b[0] == b'C' {
            entries.next();
        }
    }
    let ignored_files = load_ignored_files(&root);
    for empty_dir in find_empty_untracked_dirs(&root, &ignored_files) {
        if !files.iter().any(|f| f.path == empty_dir) {
            files.push(File {
                path: empty_dir,
                index: '?',
                work: '?',
            });
        }
    }
    let lines = |args: &[&str]| {
        run(&root, args)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    Ok(Repo {
        pending_operation: pending_operation(&root),
        has_head: run(&root, &["rev-parse", "--verify", "HEAD"]).is_ok(),
        branch,
        commits,
        has_more_commits,
        files,
        branches: lines(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]),
        remote_branches: lines(&["for-each-ref", "--format=%(refname:short)", "refs/remotes"])
            .into_iter()
            .filter(|b| b.contains('/') && !b.ends_with("/HEAD"))
            .collect(),
        ahead_behind: load_ahead_behind(&root),
        remotes: lines(&["remote", "-v"]),
        tags: lines(&["tag", "--list"]),
        stashes: lines(&["stash", "list"]),
        worktrees: parse_worktrees(&root),
        submodules: parse_submodules(&root),
        ignored_files,
        is_bisecting: is_bisecting(&root),
        root,
    })
}
#[allow(dead_code)]
pub fn sample() -> Repo {
    let titles = [
        "Polish the repository workspace",
        "Merge branch 'feature/search'",
        "Add keyboard shortcuts",
        "Improve commit search",
        "Keep preferences on this device",
        "Add file change preview",
        "Create project structure",
    ];
    let commits = titles
        .iter()
        .enumerate()
        .map(|(i, t)| Commit {
            id: format!("{:040x}", 0xa8f220 + i),
            parents: if i + 1 < titles.len() {
                vec![format!("{:040x}", 0xa8f221 + i)]
            } else {
                vec![]
            },
            refs: if i == 0 {
                "HEAD -> main".into()
            } else if i == 2 {
                "feature/search".into()
            } else {
                String::new()
            },
            subject: t.to_string(),
            author: if i % 3 == 0 {
                "Alex Morgan".into()
            } else {
                "Jamie Chen".into()
            },
            date: format!("{} hours ago", i + 1),
            body: "Sample history. Open a repository to see your own commits and files.".into(),
            ..Default::default()
        })
        .collect();
    Repo {
        root: String::new(),
        branch: "main".into(),
        commits,
        branches: vec!["main".into(), "feature/search".into()],
        tags: vec!["v1.0.0".into()],
        ..Default::default()
    }
}
pub fn name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_operations_can_abort_skip_and_continue() {
        for operation in [
            PendingOperation::Rebase,
            PendingOperation::CherryPick,
            PendingOperation::Merge,
            PendingOperation::Revert,
        ] {
            let dir = std::env::temp_dir().join(format!(
                "quiet-{}-{}",
                operation.command(),
                std::process::id()
            ));
            std::fs::create_dir(&dir).unwrap();
            let root = dir.to_str().unwrap();
            let git = |args: &[&str]| run(root, args).unwrap();
            let write_commit = |content: &str| {
                std::fs::write(dir.join("example"), content).unwrap();
                git(&["add", "example"]);
                git(&["commit", "-m", content]);
            };
            git(&["init", "-b", "main"]);
            git(&["config", "user.name", "Test Author"]);
            git(&["config", "user.email", "test@example.invalid"]);
            write_commit("base");
            git(&["switch", "-c", "feature"]);
            write_commit("feature");
            git(&["switch", "main"]);
            write_commit("main");
            let target = match operation {
                PendingOperation::Rebase => {
                    git(&["switch", "feature"]);
                    "main"
                }
                PendingOperation::CherryPick
                | PendingOperation::Merge
                | PendingOperation::Revert => "feature",
            };
            let original_head = git(&["rev-parse", "HEAD"]);
            for flag in ["--abort", "--skip"]
                .into_iter()
                .filter(|flag| *flag != "--skip" || operation.can_skip())
            {
                assert!(run(root, &[operation.command(), target]).is_err());
                assert_eq!(load(root).unwrap().pending_operation, Some(operation));
                git(&["-c", "core.editor=true", operation.command(), flag]);
                assert!(load(root).unwrap().pending_operation.is_none());
                let expected_head =
                    if flag == "--skip" && matches!(operation, PendingOperation::Rebase) {
                        git(&["rev-parse", "main"])
                    } else {
                        original_head.clone()
                    };
                assert_eq!(git(&["rev-parse", "HEAD"]), expected_head);
                if flag == "--skip" && matches!(operation, PendingOperation::Rebase) {
                    git(&["reset", "--hard", original_head.trim()]);
                }
            }
            assert!(run(root, &[operation.command(), target]).is_err());
            let repo = load(root).unwrap();
            assert_eq!(
                repo.pending_operation.unwrap().command(),
                operation.command()
            );
            assert!(repo.files.iter().any(File::is_conflicted));
            std::fs::write(dir.join("example"), "resolved").unwrap();
            git(&["add", "example"]);
            assert!(!load(root).unwrap().files.iter().any(File::is_conflicted));
            git(&["-c", "core.editor=true", operation.command(), "--continue"]);
            assert!(load(root).unwrap().pending_operation.is_none());
            assert_eq!(git(&["show", "HEAD:example"]), "resolved");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn repository_roundtrip_and_file_states() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("checks/git-smoke");
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.to_str().unwrap();
        run(p, &["init", "-b", "main"]).unwrap();
        run(p, &["config", "user.name", "Test Author"]).unwrap();
        run(p, &["config", "user.email", "test@example.invalid"]).unwrap();
        std::fs::write(dir.join("a file.txt"), "first\n").unwrap();
        let r = load(p).unwrap();
        assert_eq!(r.branch, "main");
        assert!(r.commits.is_empty());
        assert!(!r.has_head);
        assert_eq!(r.files[0].path, "a file.txt");
        assert_eq!(r.files[0].index, '?');
        std::fs::write(dir.join("untouched.txt"), "unchanged\n").unwrap();
        run(p, &["add", "--all"]).unwrap();
        assert_eq!(load(p).unwrap().files[0].index, 'A');
        run(p, &["commit", "-m", "Initial subject\n\nDetailed body"]).unwrap();
        let r = load(p).unwrap();
        assert_eq!(r.commits.len(), 1);
        assert!(r.has_head);
        assert!(r.commits[0].parents.is_empty());
        assert!(r.commits[0].body.contains("Detailed body"));
        assert!(r.files.is_empty());
        run(p, &["switch", "-c", "feature"]).unwrap();
        std::fs::write(dir.join("a file.txt"), "changed\n").unwrap();
        assert_eq!(load(p).unwrap().files[0].work, 'M');
        run(p, &["add", "--all"]).unwrap();
        run(p, &["reset", "--mixed", "HEAD"]).unwrap();
        assert_eq!(load(p).unwrap().files[0].index, ' ');
        run(p, &["add", "--all"]).unwrap();
        std::fs::write(dir.join("a file.txt"), "worktree version\n").unwrap();
        assert_eq!(show_file(p, "", "a file.txt").unwrap(), "changed\n");
        run(p, &["commit", "-m", "Second subject"]).unwrap();
        run(p, &["restore", "--", "a file.txt"]).unwrap();
        assert_eq!(commit_paths(p, "HEAD", false).unwrap(), ["a file.txt"]);
        assert_eq!(
            commit_paths(p, "HEAD", true).unwrap(),
            ["a file.txt", "untouched.txt"]
        );
        let r = load(p).unwrap();
        assert_eq!(r.commits.len(), 2);
        assert_eq!(r.commits[0].committer, "Test Author");
        assert!(!r.commits[0].committed_date.is_empty());
        let (first_page, has_more) = super::history(p, 1).unwrap();
        assert_eq!(first_page.len(), 1);
        assert!(has_more);
        assert_eq!(first_page[0].id, r.commits[0].id);
        let (full_page, has_more) = super::history(p, 2).unwrap();
        assert_eq!(full_page.len(), 2);
        assert!(!has_more);
        assert_eq!(r.commits[0].parents, vec![r.commits[1].id.clone()]);
        assert_eq!(r.branch, "feature");
        assert!(run(p, &["diff", "HEAD~1", "HEAD", "--", "a file.txt"])
            .unwrap()
            .contains("+changed"));
        run(p, &["mv", "a file.txt", "renamed.txt"]).unwrap();
        run(p, &["commit", "-m", "Rename file"]).unwrap();
        let history = file_history(p, "HEAD", "renamed.txt").unwrap();
        assert!(history.contains("Rename file"));
        assert!(history.contains("Initial subject"));
        assert!(!file_history(p, "HEAD~1", "a file.txt")
            .unwrap()
            .contains("Rename file"));
        assert!(file_blame(p, "HEAD", "renamed.txt")
            .unwrap()
            .contains("Test Author"));
        assert!(file_blame(p, "HEAD~1", "a file.txt")
            .unwrap()
            .contains("changed"));
        run(p, &["mv", "renamed.txt", "a file.txt"]).unwrap();
        let r = load(p).unwrap();
        assert_eq!(r.files.len(), 1);
        assert_eq!(r.files[0].path, "a file.txt");
        assert_eq!(r.files[0].index, 'R');
        assert!(run(p, &["switch", "nonexistent-branch"]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Apply one changed line while keeping every other change outside the index.
pub fn stage_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    apply_lines_patch(root, diff, &[selected], true, false)
}

/// Remove one changed line from the index while keeping every other staged change.
pub fn unstage_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    apply_lines_patch(root, diff, &[selected], true, true)
}

/// Discard one changed line from the working tree while keeping every other unstaged change.
pub fn discard_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    apply_lines_patch(root, diff, &[selected], false, true)
}

/// Apply one or more selected changed lines to the index.
pub fn stage_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    apply_lines_patch(root, diff, selected, true, false)
}

/// Remove one or more selected changed lines from the index.
pub fn unstage_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    apply_lines_patch(root, diff, selected, true, true)
}

/// Discard one or more selected changed lines from the working tree.
pub fn discard_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    apply_lines_patch(root, diff, selected, false, true)
}

fn apply_lines_patch(
    root: &str,
    diff: &str,
    selected: &[usize],
    cached: bool,
    reverse: bool,
) -> Result<(), String> {
    let lines: Vec<_> = diff.lines().collect();
    let valid: std::collections::HashSet<usize> = selected
        .iter()
        .copied()
        .filter(|&i| {
            i < lines.len() && matches!(lines[i].as_bytes().first(), Some(b'+') | Some(b'-'))
        })
        .collect();
    if valid.is_empty() {
        return Err("Select an added or removed line".into());
    }
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for &sel in &valid {
        let start = (0..=sel)
            .rev()
            .find(|&i| lines[i].starts_with("@@ "))
            .ok_or("Select a changed line inside a text hunk")?;
        let end = (start + 1..lines.len())
            .find(|&i| lines[i].starts_with("@@ ") || lines[i].starts_with("diff --git"))
            .unwrap_or(lines.len());
        if !hunks.contains(&(start, end)) {
            hunks.push((start, end));
        }
    }
    // Apply from bottom hunk to top hunk so line count changes never shift earlier hunk anchors.
    hunks.sort_by(|a, b| b.0.cmp(&a.0));
    let header = lines
        .iter()
        .position(|l| l.starts_with("@@ "))
        .unwrap_or(0);
    let file_header = lines[..header].join("\n");
    let anchor_field = if reverse { 2 } else { 1 };
    let anchor_prefix = if reverse { '+' } else { '-' };

    for (start, end) in hunks {
        if lines[start + 1..end]
            .iter()
            .any(|l| l.starts_with("\\ No newline"))
        {
            return Err("Stage this file as a whole: it has no final newline".into());
        }
        let base = lines[start]
            .split_whitespace()
            .nth(anchor_field)
            .ok_or("Invalid hunk")?
            .trim_start_matches(anchor_prefix)
            .split(',')
            .next()
            .ok_or("Invalid hunk")?;
        let mut body = String::new();
        let (mut before, mut after) = (0, 0);
        for (i, line) in lines.iter().enumerate().take(end).skip(start + 1) {
            match (reverse, line.as_bytes().first()) {
                (_, Some(b' ')) => {
                    body.push_str(line);
                    before += 1;
                    after += 1;
                }
                (false, Some(b'-')) => {
                    before += 1;
                    if valid.contains(&i) {
                        body.push_str(line);
                    } else {
                        body.push(' ');
                        body.push_str(&line[1..]);
                        after += 1;
                    }
                }
                (false, Some(b'+')) if valid.contains(&i) => {
                    body.push_str(line);
                    after += 1;
                }
                (true, Some(b'+')) => {
                    after += 1;
                    if valid.contains(&i) {
                        body.push_str(line);
                    } else {
                        body.push(' ');
                        body.push_str(&line[1..]);
                        before += 1;
                    }
                }
                (true, Some(b'-')) if valid.contains(&i) => {
                    body.push_str(line);
                    before += 1;
                }
                _ => continue,
            }
            body.push('\n');
        }
        let patch = format!(
            "{}\n@@ -{},{} +{},{} @@\n{}",
            file_header, base, before, base, after, body
        );
        apply_patch(root, &patch, cached, reverse)?;
    }
    Ok(())
}

pub fn apply_hunk(root: &str, diff: &str, index: usize, reverse: bool) -> Result<(), String> {
    apply_hunk_target(root, diff, index, true, reverse)
}

pub fn discard_hunk(root: &str, diff: &str, index: usize) -> Result<(), String> {
    apply_hunk_target(root, diff, index, false, true)
}

fn apply_hunk_target(
    root: &str,
    diff: &str,
    index: usize,
    cached: bool,
    reverse: bool,
) -> Result<(), String> {
    if diff.contains('\u{fffd}') {
        return Err("This patch may contain text that Git returned outside UTF-8".into());
    }
    let lines: Vec<_> = diff.split_terminator('\n').collect();
    let mut hunks = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| line.starts_with("@@ -").then_some(i));
    let first = hunks.next().ok_or("No text hunks")?;
    let start = if index == 0 {
        first
    } else {
        hunks.nth(index - 1).ok_or("Hunk no longer exists")?
    };
    let end = hunks.next().unwrap_or(lines.len());
    let mut patch = String::new();
    for line in &lines[..first] {
        if [
            "diff --git ",
            "--- ",
            "+++ ",
            "new file mode ",
            "deleted file mode ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        {
            patch.push_str(line);
            patch.push('\n');
        }
    }
    let mut ranges = lines[start].split_whitespace().skip(1).map(|range| {
        let range = range.get(1..).ok_or("Invalid hunk range")?;
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Ok::<_, &str>((
            start.parse::<usize>().map_err(|_| "Invalid hunk start")?,
            count.parse::<usize>().map_err(|_| "Invalid hunk length")?,
        ))
    });
    let (mut old, old_count) = ranges.next().ok_or("Missing old range")??;
    let (mut new, new_count) = ranges.next().ok_or("Missing new range")??;
    if cached {
        // Rebase the output range onto the index, which excludes the other hunks.
        if reverse {
            old = new
                .saturating_add(usize::from(new_count == 0))
                .saturating_sub(usize::from(old_count == 0));
        } else {
            new = old
                .saturating_add(usize::from(old_count == 0))
                .saturating_sub(usize::from(new_count == 0));
        }
    }
    patch.push_str(&format!("@@ -{old},{old_count} +{new},{new_count} @@\n"));
    for line in &lines[start + 1..end] {
        patch.push_str(line);
        patch.push('\n');
    }
    apply_patch(root, &patch, cached, reverse)
}

fn apply_patch(root: &str, patch: &str, cached: bool, reverse: bool) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut options = vec!["apply", "--unidiff-zero", "--recount"];
    if cached {
        options.push("--cached");
    }
    if reverse {
        options.push("--reverse");
    }
    options.push("-");
    let started = std::time::Instant::now();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=false"])
        .args(&options)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("No Git input")?
        .write_all(patch.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    record_console(
        root,
        &options,
        &out.stdout,
        &out.stderr,
        out.status.code().unwrap_or(if out.status.success() { 0 } else { 1 }),
        started.elapsed().as_millis() as u64,
    );
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into())
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;
    #[test]
    fn stages_only_selected_addition_and_deletion() {
        let dir = std::env::temp_dir().join(format!("quiet-lines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        run(root, &["init"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        std::fs::write(dir.join("file.txt"), "one\ntwo\nthree\n").unwrap();
        run(root, &["add", "."]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();
        std::fs::write(dir.join("file.txt"), "ONE\ntwo\nTHREE\n").unwrap();
        let diff = run(root, &["diff", "--", "file.txt"]).unwrap();
        let selected = diff.lines().position(|l| l == "+ONE").unwrap();
        stage_line(root, &diff, selected).unwrap();
        assert_eq!(
            run(root, &["show", ":file.txt"]).unwrap(),
            "one\nONE\ntwo\nthree\n"
        );
        let diff = run(root, &["diff", "--", "file.txt"]).unwrap();
        let selected = diff.lines().position(|l| l == "-one").unwrap();
        stage_line(root, &diff, selected).unwrap();
        assert_eq!(
            run(root, &["show", ":file.txt"]).unwrap(),
            "ONE\ntwo\nthree\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            "ONE\ntwo\nTHREE\n"
        );
        let first = (1..=20).map(|n| format!("{n}\n")).collect::<String>();
        let second = format!("inserted\n{first}").replace("20\n", "twenty\n");
        std::fs::write(dir.join("file.txt"), &first).unwrap();
        run(root, &["add", "."]).unwrap();
        run(root, &["commit", "-m", "numeric base"]).unwrap();
        std::fs::write(dir.join("file.txt"), &second).unwrap();
        let diff = run(root, &["diff", "--", "file.txt"]).unwrap();
        apply_hunk(root, &diff, 1, false).unwrap();
        assert_eq!(
            run(root, &["show", ":file.txt"]).unwrap(),
            first.replace("20\n", "twenty\n")
        );
        run(root, &["add", "."]).unwrap();
        let staged = run(root, &["diff", "--cached", "--", "file.txt"]).unwrap();
        apply_hunk(root, &staged, 1, true).unwrap();
        assert_eq!(
            run(root, &["show", ":file.txt"]).unwrap(),
            format!("inserted\n{first}")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            second
        );
        // Verify unstage_line removes a single staged addition from the index.
        run(root, &["add", "."]).unwrap();
        let staged_full = run(root, &["diff", "--cached", "--", "file.txt"]).unwrap();
        let inserted_idx = staged_full.lines().position(|l| l == "+inserted").unwrap();
        unstage_line(root, &staged_full, inserted_idx).unwrap();
        assert_eq!(
            run(root, &["show", ":file.txt"]).unwrap(),
            first.replace("20\n", "twenty\n")
        );
        // Verify discard_hunk reverts only the second hunk in the working tree.
        run(root, &["reset", "--mixed", "HEAD"]).unwrap();
        let unstaged = run(root, &["diff", "--", "file.txt"]).unwrap();
        discard_hunk(root, &unstaged, 1).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            format!("inserted\n{first}")
        );
        // Verify discard_line reverts a single unstaged addition in the working tree.
        let unstaged_after = run(root, &["diff", "--", "file.txt"]).unwrap();
        let ins_line = unstaged_after.lines().position(|l| l == "+inserted").unwrap();
        discard_line(root, &unstaged_after, ins_line).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            first
        );
        // Verify stage_lines stages multiple selected lines at once.
        std::fs::write(dir.join("file.txt"), "ALPHA\nBETA\n3\n").unwrap();
        let multi_diff = run(root, &["diff", "--", "file.txt"]).unwrap();
        let sel_a = multi_diff.lines().position(|l| l == "+ALPHA").unwrap();
        let sel_b = multi_diff.lines().position(|l| l == "+BETA").unwrap();
        stage_lines(root, &multi_diff, &[sel_a, sel_b]).unwrap();
        assert!(run(root, &["show", ":file.txt"])
            .unwrap()
            .starts_with("1\n2\nALPHA\nBETA\n3\n"));
        assert!(branch_upstream(root, "main").is_none());
        assert!(is_valid_branch_name("feature/upstream-test"));
        assert!(!is_valid_branch_name("bad..name"));
        run(root, &["remote", "add", "origin", "https://example.invalid/repo.git"]).unwrap();
        set_branch_upstream(root, "main", "origin", "main").unwrap();
        assert_eq!(
            branch_upstream(root, "main"),
            Some(("origin".to_string(), "main".to_string()))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn staged_rename_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let original = "first line\nold value\nthird line\nfourth line\nfifth line\nsixth line\n";
        run(root, &["init"]).unwrap();
        std::fs::write(dir.path().join("before.txt"), original).unwrap();
        run(root, &["add", "before.txt"]).unwrap();
        run(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--no-gpg-sign",
                "-m",
                "Initial file",
            ],
        )
        .unwrap();
        run(root, &["mv", "before.txt", "after [1].txt"]).unwrap();
        std::fs::write(
            dir.path().join("after [1].txt"),
            original.replace("old value", "new value"),
        )
        .unwrap();
        std::fs::write(dir.path().join("unrelated.txt"), "unrelated change\n").unwrap();
        run(root, &["add", "--all"]).unwrap();

        dir
    }

    #[test]
    fn staged_review_shows_edits_to_a_renamed_file() {
        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        let diff = staged_review_diff(root, Some("after [1].txt")).unwrap().patch;
        assert!(diff.contains("rename from before.txt\n"));
        assert!(diff.contains("rename to after [1].txt\n"));
        assert!(diff.contains("\n-old value\n+new value\n"));
        assert!(!diff.contains("\n+first line\n"));
        assert!(!diff.contains("unrelated.txt"));
    }

    #[test]
    fn staged_review_warns_when_git_skips_modified_rename_matching() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();

        for name in ["alpha", "beta"] {
            let lines = format!("{name} unchanged context\n").repeat(10);
            std::fs::write(
                dir.path().join(format!("{name}.txt")),
                format!("{lines}old value\n"),
            )
            .unwrap();
        }
        run(root, &["add", "--all"]).unwrap();
        run(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--no-gpg-sign",
                "-m",
                "Original files",
            ],
        )
        .unwrap();

        for name in ["alpha", "beta"] {
            let source = dir.path().join(format!("{name}.txt"));
            let contents = std::fs::read_to_string(&source).unwrap();
            std::fs::remove_file(source).unwrap();
            std::fs::write(
                dir.path().join(format!("{name}-moved.txt")),
                contents.replace("old value", "new value"),
            )
            .unwrap();
        }
        run(root, &["add", "--all"]).unwrap();

        run(root, &["config", "diff.renameLimit", "1"]).unwrap();
        for path in [Some("alpha-moved.txt"), Some("alpha.txt"), None] {
            let diff = staged_review_diff(root, path).unwrap();
            let warning = diff.rename_warning.unwrap();
            assert!(warning.contains("exhaustive rename detection was skipped"));
            assert!(warning.contains("diff.renameLimit"));
            assert!(!diff.patch.contains("rename from"));
            assert!(!diff.patch.contains(&warning));
            if path.is_some() {
                assert!(!diff.patch.contains("beta"));
            }
        }

        run(root, &["config", "diff.renameLimit", "10"]).unwrap();
        let diff = staged_review_diff(root, Some("alpha-moved.txt")).unwrap();
        assert!(diff.rename_warning.is_none());
        assert!(diff.patch.contains("rename from alpha.txt\n"));
        assert!(diff.patch.contains("\n-old value\n+new value\n"));
    }

    #[cfg(unix)]
    #[test]
    fn staged_review_preserves_non_utf8_index_path() {
        use std::os::unix::ffi::OsStrExt;

        let dir = staged_rename_fixture();
        let root = dir.path().canonicalize().unwrap();
        // Git reports the configured path even on filesystems that cannot create it.
        let index = root.join(OsStr::from_bytes(b"index-\xff\n"));
        let resolved = staged_review_index(root.to_str().unwrap(), Some(&index)).unwrap();
        assert_eq!(resolved.as_os_str().as_bytes(), index.as_os_str().as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn staged_review_preserves_non_utf8_rename_source() {
        use std::os::unix::ffi::OsStrExt;

        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        // Replace the base tree through a separate index so this also works on
        // filesystems that reject non-UTF-8 names.
        let base_index = dir.path().join(".git").join("test-base-index");
        git_bytes_with_index(root, &["read-tree", "HEAD"], Some(&base_index)).unwrap();
        let blob = run(root, &["rev-parse", "HEAD:before.txt"]).unwrap();
        let mut cache_entry = format!("100644,{},", blob.trim()).into_bytes();
        cache_entry.extend(b"before-\xff.txt");
        git_bytes_with_index(
            root,
            &[
                OsStr::new("update-index"),
                OsStr::new("--add"),
                OsStr::new("--cacheinfo"),
                OsStr::from_bytes(&cache_entry),
            ],
            Some(&base_index),
        )
        .unwrap();
        git_bytes_with_index(
            root,
            &["update-index", "--force-remove", "before.txt"],
            Some(&base_index),
        )
        .unwrap();
        git_bytes_with_index(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--no-gpg-sign",
                "-m",
                "Use raw source name",
            ],
            Some(&base_index),
        )
        .unwrap();

        let diff = staged_review_diff(root, Some("after [1].txt")).unwrap().patch;
        assert!(diff.contains("rename from "));
        assert!(diff.contains("rename to after [1].txt\n"));
        assert!(diff.contains("\n-old value\n+new value\n"));
        assert!(!diff.contains("unrelated.txt"));
    }

    #[test]
    fn staged_review_uses_original_index_when_rename_is_restaged() {
        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        let diff = staged_review_diff_with(root, Some("after [1].txt"), || {}, || {
            std::fs::write(dir.path().join("before.txt"), "unrelated replacement\n").unwrap();
            std::fs::write(dir.path().join("after [1].txt"), "restaged destination\n").unwrap();
            run(root, &["add", "--all"]).unwrap();
        })
        .unwrap()
        .patch;

        assert!(diff.contains("rename from before.txt\n"));
        assert!(diff.contains("rename to after [1].txt\n"));
        assert!(diff.contains("\n-old value\n+new value\n"));
        assert!(!diff.contains("unrelated replacement"));
        assert!(!diff.contains("restaged destination"));
        let live_diff = staged_review_diff(root, None).unwrap().patch;
        assert!(live_diff.contains("unrelated replacement"));
        assert!(live_diff.contains("restaged destination"));
    }

    #[test]
    fn staged_review_uses_original_tree_when_head_moves() {
        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        let diff = staged_review_diff_with(root, Some("after [1].txt"), || {}, || {
            let tree = run(root, &["write-tree"]).unwrap();
            let commit = run(
                root,
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit-tree",
                    tree.trim(),
                    "-p",
                    "HEAD",
                    "-m",
                    "Move HEAD",
                ],
            )
            .unwrap();
            run(root, &["update-ref", "HEAD", commit.trim()]).unwrap();
        })
        .unwrap()
        .patch;

        assert!(diff.contains("rename from before.txt\n"));
        assert!(diff.contains("rename to after [1].txt\n"));
        assert!(diff.contains("\n-old value\n+new value\n"));
        assert!(staged_review_diff(root, None).unwrap().patch.is_empty());
    }

    #[test]
    fn staged_review_retries_when_head_moves_before_index_capture() {
        assert_staged_review_retries_when_head_moves(Some("after [1].txt"));
    }

    #[test]
    fn all_staged_review_retries_when_head_moves_before_index_capture() {
        assert_staged_review_retries_when_head_moves(None);
    }

    fn assert_staged_review_retries_when_head_moves(selected_path: Option<&str>) {
        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        let path = "after [1].txt";
        let diff = staged_review_diff_with(
            root,
            selected_path,
            || {
                run(
                    root,
                    &[
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                        "-c",
                        "core.hooksPath=/dev/null",
                        "commit",
                        "--no-gpg-sign",
                        "-m",
                        "Commit the rename",
                    ],
                )
                .unwrap();
                let file = dir.path().join(path);
                let committed = std::fs::read_to_string(&file).unwrap();
                std::fs::write(file, committed.replace("new value", "still staged")).unwrap();
                run(root, &["add", "--", path]).unwrap();
            },
            || {},
        )
        .unwrap()
        .patch;

        assert!(diff.contains("\n-new value\n+still staged\n"));
        assert!(!diff.contains("before.txt"));
        assert!(!diff.contains("unrelated.txt"));
    }

    #[test]
    fn staged_review_of_replaced_file_excludes_directory_children() {
        let dir = staged_rename_fixture();
        let root = dir.path().to_str().unwrap();
        let replaced = dir.path().join("before.txt");
        std::fs::remove_file(dir.path().join("after [1].txt")).unwrap();
        std::fs::create_dir(&replaced).unwrap();
        std::fs::write(replaced.join("child.txt"), "new child\n").unwrap();
        run(root, &["add", "--all"]).unwrap();

        let diff = staged_review_diff(root, Some("before.txt")).unwrap().patch;
        assert!(diff.contains("deleted file mode"));
        assert!(diff.contains("\n-old value\n"));
        assert!(!diff.contains("child.txt"));
        assert!(!diff.contains("unrelated.txt"));
    }

    #[test]
    fn staged_review_uses_empty_tree_on_unborn_branch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        std::fs::write(dir.path().join("first.txt"), "first change\n").unwrap();
        run(root, &["add", "first.txt"]).unwrap();

        let diff = staged_review_diff(root, Some("first.txt")).unwrap().patch;
        assert!(diff.contains("new file mode"));
        assert!(diff.contains("\n+first change\n"));
    }

    #[test]
    fn staged_review_rejects_a_branch_ref_with_a_missing_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["-c", "init.defaultRefFormat=files", "init", "--object-format=sha1", "-b", "main"])
            .unwrap();
        std::fs::write(dir.path().join("first.txt"), "first change\n").unwrap();
        run(root, &["add", "--", "first.txt"]).unwrap();
        std::fs::write(
            dir.path().join(".git/refs/heads/main"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();

        assert!(staged_review_head(root).is_err());
        assert!(staged_review_diff(root, Some("first.txt")).is_err());
        assert!(staged_review_diff(root, None).is_err());
    }

    #[test]
    fn staged_review_shows_submodule_updates_when_configured_to_ignore_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "--object-format=sha1"]).unwrap();
        let old = "0123456789abcdef0123456789abcdef01234567";
        let new = "fedcba9876543210fedcba9876543210fedcba98";
        let stage_gitlink = |commit| {
            run(root, &["update-index", "--add", "--cacheinfo", &format!("160000,{commit},module")])
                .unwrap();
        };
        stage_gitlink(old);
        run(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--no-gpg-sign",
                "-m",
                "Add submodule",
            ],
        )
        .unwrap();
        stage_gitlink(new);
        run(root, &["config", "diff.ignoreSubmodules", "all"]).unwrap();
        assert!(run(root, &["diff", "--cached"]).unwrap().is_empty());

        for path in [None, Some("module")] {
            let diff = staged_review_diff(root, path).unwrap().patch;
            assert!(diff.contains(&format!("-Subproject commit {old}\n")));
            assert!(diff.contains(&format!("+Subproject commit {new}\n")));
        }
    }

    #[test]
    fn parses_blame_porcelain_with_dates_and_summaries() {
        let raw = concat!(
            "0123456789abcdef0123456789abcdef01234567 1 1 2\n",
            "author Nicolas Stalder\n",
            "author-time 1620864000\n",
            "summary Initial commit\n",
            "\t#[macro_use]\n",
            "0123456789abcdef0123456789abcdef01234567 2 2\n",
            "author Nicolas Stalder\n",
            "author-time 1620864000\n",
            "summary Initial commit\n",
            "\textern crate log;\n",
        );
        let lines = parse_blame_porcelain(raw);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].short_sha, "0123456");
        assert_eq!(lines[0].author, "Nicolas Stalder");
        assert_eq!(lines[0].date, "13/05/2021");
        assert_eq!(lines[0].summary, "Initial commit");
        assert_eq!(lines[0].line_no, 1);
        assert_eq!(lines[0].text, "#[macro_use]");
        assert_eq!(lines[1].line_no, 2);
        assert_eq!(lines[1].text, "extern crate log;");
    }

    #[test]
    fn remote_workflow_clone_branch_commit_push_pull_tag_and_history() {
        let base = std::env::temp_dir().join(format!(
            "gitscylla-remote-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bare = base.join("remote.git");
        let work_a = base.join("clone-a");
        let work_b = base.join("clone-b");
        std::fs::create_dir_all(&bare).unwrap();
        let bare_s = bare.to_str().unwrap();
        let a_s = work_a.to_str().unwrap();
        let b_s = work_b.to_str().unwrap();

        // 1. Bare remote & clone empty repo
        run(bare_s, &["init", "--bare", "-b", "main"]).unwrap();
        run(base.to_str().unwrap(), &["clone", bare_s, a_s]).unwrap();
        let empty = load(a_s).unwrap();
        assert!(!empty.has_head);
        assert!(empty.remotes.iter().any(|r| r.starts_with("origin\t")));

        // 2. Commit & push initial branch with --set-upstream
        run(a_s, &["config", "user.name", "GitScylla Test"]).unwrap();
        run(a_s, &["config", "user.email", "test@gitscylla.local"]).unwrap();
        std::fs::write(work_a.join("hello.py"), "def greet():\n    '''Say hi'''\n    return 'hi'\n").unwrap();
        run(a_s, &["add", "hello.py"]).unwrap();
        run(a_s, &["commit", "-m", "Initial commit"]).unwrap();
        run(a_s, &["push", "--set-upstream", "origin", "main"]).unwrap();

        // 3. Second clone, feature branch, commit, push, tag
        run(base.to_str().unwrap(), &["clone", bare_s, b_s]).unwrap();
        run(b_s, &["config", "user.name", "GitScylla Test"]).unwrap();
        run(b_s, &["config", "user.email", "test@gitscylla.local"]).unwrap();
        run(b_s, &["checkout", "-b", "feature/test"]).unwrap();
        std::fs::write(work_b.join("hello.py"), "def greet():\n    '''Say hello'''\n    return 'hello'\n").unwrap();
        run(b_s, &["add", "hello.py"]).unwrap();
        run(b_s, &["commit", "-m", "Update greeting"]).unwrap();
        run(b_s, &["push", "--set-upstream", "origin", "feature/test"]).unwrap();
        run(b_s, &["tag", "-a", "v0.1.0", "-m", "Release 0.1.0"]).unwrap();
        run(b_s, &["push", "origin", "v0.1.0"]).unwrap();

        // 4. Fetch & inspect from clone A
        run(a_s, &["fetch", "--all", "--prune"]).unwrap();
        let repo_a = load(a_s).unwrap();
        assert!(repo_a.has_head);
        assert!(repo_a.remote_branches.iter().any(|b| b == "origin/feature/test"));
        assert!(repo_a.tags.iter().any(|t| t == "v0.1.0"));

        // 5. File history & blame porcelain on clone B
        let hist = file_history_entries(b_s, "HEAD", "hello.py").unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].subject, "Update greeting");
        assert_eq!(hist[1].subject, "Initial commit");
        let blame = file_blame_lines(b_s, "HEAD", "hello.py").unwrap();
        assert_eq!(blame.len(), 3);
        assert_eq!(blame[0].summary, "Initial commit");
        assert_eq!(blame[1].summary, "Update greeting");

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn detects_http_auth_errors_and_extracts_url() {
        let err = "Cloning into '/tmp/a'...\nfatal: could not read Username for 'http://192.0.2.10:3333': terminal prompts disabled";
        assert!(needs_http_auth(err));
        assert_eq!(
            extract_auth_url(err).as_deref(),
            Some("http://192.0.2.10:3333")
        );
        assert!(!needs_http_auth("fatal: repository not found"));
    }

    #[test]
    fn parses_coauthors_from_commit_trailers() {
        let body = "Improve diff view\n\nCo-authored-by: Alice Smith <alice@example.com>\nco-authored-by: Bob Jones <bob@example.com>\n";
        assert_eq!(parse_coauthors(body), vec!["Alice Smith", "Bob Jones"]);
    }

    #[test]
    fn builds_ssh_command_for_default_and_selected_key() {
        assert_eq!(
            build_ssh_command(""),
            "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new"
        );
        assert_eq!(
            build_ssh_command("/Users/example/.ssh/id_ed25519"),
            "ssh -i '/Users/example/.ssh/id_ed25519' -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=accept-new"
        );
    }

    #[test]
    #[ignore = "Requires LAN access to git@192.0.2.10:example/gitscylla-test.git"]
    fn live_lan_test_repo_clone_and_inspect() {
        let dir = std::env::temp_dir().join(format!("gitscylla-lan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.to_str().unwrap();
        run(
            std::env::temp_dir().to_str().unwrap(),
            &["clone", "git@192.0.2.10:example/gitscylla-test.git", target],
        )
        .unwrap();
        let repo = load(target).unwrap();
        assert!(repo
            .remotes
            .iter()
            .any(|r| r.contains("git@192.0.2.10:example/gitscylla-test.git")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_commit_remote_web_urls() {
        assert_eq!(
            commit_remote_url("git@github.com:solokeys/solo2-cli.git", "abc1234").as_deref(),
            Some("https://github.com/solokeys/solo2-cli/commit/abc1234")
        );
        assert_eq!(
            commit_remote_url("https://gitlab.com/org/repo.git", "def5678").as_deref(),
            Some("https://gitlab.com/org/repo/-/commit/def5678")
        );
        assert_eq!(
            commit_remote_url("https://bitbucket.org/team/app.git", "999aaa").as_deref(),
            Some("https://bitbucket.org/team/app/commits/999aaa")
        );
    }

    #[test]
    fn failed_pre_commit_preserves_staging_and_terminal_output() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("gitscylla-hook-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| run(dir.to_str().unwrap(), args);
        git(&["init", "-b", "main"]).unwrap();
        git(&["config", "user.name", "Tester"]).unwrap();
        git(&["config", "user.email", "tester@example.invalid"]).unwrap();
        git(&["config", "commit.gpgsign", "false"]).unwrap();
        git(&["config", "core.hooksPath", "hooks"]).unwrap();
        std::fs::create_dir(dir.join("hooks")).unwrap();
        let hook = dir.join("hooks/pre-commit");
        std::fs::write(
            &hook,
            r#"#!/bin/sh
if [ -t 2 ]; then
    printf '\033[31mLint failed\033[0m\n'
fi
printf 'Fix example.txt and retry\n' >&2
exit 1
"#,
        )
        .unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("example.txt"), "staged").unwrap();
        git(&["add", "example.txt"]).unwrap();

        let error = git(&["commit", "-m", "Try commit"]).unwrap_err();
        let rows = crate::terminal::command_output_rows(&error);
        assert_eq!(rows[0].spans[0].text, "Lint failed");
        assert_ne!(rows[0].spans[0].fg, crate::terminal::DEFAULT_FG);
        assert_eq!(rows[1].spans[0].text, "Fix example.txt and retry");
        assert!(git(&["rev-parse", "--verify", "HEAD"]).is_err());
        assert_eq!(git(&["diff", "--cached", "--name-only"]).unwrap().trim(), "example.txt");
        git(&["commit", "--no-verify", "-m", "Try commit"]).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn records_git_commands_and_output_in_console() {
        let before = console_version();
        let out = run(".", &["--version"]).unwrap();
        assert!(out.contains("git version"));
        assert!(console_version() > before);
        let entries = console_entries();
        let last = entries.iter().rev().find(|e| e.command == "git --version");
        assert!(last.is_some());
        let last = last.unwrap();
        assert_eq!(last.exit_code, 0);
        assert!(last.stdout.contains("git version"));
    }

    #[test]
    fn repo_fingerprint_detects_external_edits_commits_and_branches() {
        let dir = std::env::temp_dir().join(format!("gitscylla-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();

        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();
        std::fs::write(dir.join("note.txt"), "v1\n").unwrap();
        run(root, &["add", "note.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        let fp1 = repo_fingerprint(root, Some("note.txt")).unwrap();
        assert!(
            !console_entries()
                .iter()
                .any(|e| e.command.contains("status --porcelain=v1 -uall --branch")),
            "fingerprint must not spam Git Console"
        );

        std::fs::write(dir.join("note.txt"), "v2 modified externally\n").unwrap();
        let fp2 = repo_fingerprint(root, Some("note.txt")).unwrap();
        assert_ne!(fp1, fp2, "external file edit must change fingerprint");

        run(root, &["add", "note.txt"]).unwrap();
        run(root, &["commit", "-m", "external commit"]).unwrap();
        let fp3 = repo_fingerprint(root, Some("note.txt")).unwrap();
        assert_ne!(fp2, fp3, "external commit must change fingerprint");

        run(root, &["branch", "feature-ext"]).unwrap();
        let fp4 = repo_fingerprint(root, Some("note.txt")).unwrap();
        assert_ne!(fp3, fp4, "external branch creation must change fingerprint");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_binary_bytes_diffs_and_formats_sizes() {
        assert!(is_binary_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"));
        assert!(is_binary_bytes(&[0xff, 0xfe, 0x00, 0x01]));
        assert!(!is_binary_bytes("hello world — café 🚀\n".as_bytes()));
        assert!(is_binary_diff("diff --git a/a.png b/a.png\nBinary files a/a.png and b/a.png differ\n"));
        assert!(is_binary_diff("diff --git a/a.bin b/a.bin\nGIT binary patch\nliteral 4\n"));
        assert!(!is_binary_diff("diff --git a/a.txt b/a.txt\n@@ -1 +1 @@\n-old\n+new\n"));
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KB");
        assert!(is_image_path("assets/logo.PNG"));
        assert!(!is_image_path("assets/icon.svg"));
        assert!(!is_image_path("src/main.rs"));
        assert_eq!(
            detect_binary_kind("icon.png", b"\x89PNG\r\n\x1a\n"),
            "PNG Image"
        );
        assert_eq!(detect_binary_kind("doc.pdf", b"%PDF-1.7"), "PDF Document");
        assert_eq!(
            detect_binary_kind("app.wasm", b"\x00asm\x01\x00\x00\x00"),
            "WebAssembly Module"
        );
        let mut fake_png = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
        fake_png.extend_from_slice(&320u32.to_be_bytes());
        fake_png.extend_from_slice(&200u32.to_be_bytes());
        assert_eq!(image_dimensions(&fake_png), Some((320, 200)));
        let p1 = write_preview_temp("cache_test", "a.png", b"\x89PNGv1").unwrap();
        let p2 = write_preview_temp("cache_test", "a.png", b"\x89PNGv2").unwrap();
        assert_ne!(p1, p2);
        let _ = std::fs::remove_file(p1);
        let _ = std::fs::remove_file(p2);
    }

    #[test]
    fn parses_git_numstat_including_binary_and_renames() {
        let raw = "12\t4\tsrc/main.rs\n-\t-\tassets/logo.png\n3\t1\tsrc/{old => new}/lib.rs\n";
        let stats = parse_numstat(raw);
        assert_eq!(stats.get("src/main.rs"), Some(&(12, 4)));
        assert_eq!(stats.get("assets/logo.png"), Some(&(0, 0)));
        assert_eq!(stats.get("src/new/lib.rs"), Some(&(3, 1)));
    }

    #[test]
    fn merge_commit_revert_tag_checkout_and_full_discard_work() {
        let dir = std::env::temp_dir().join(format!("gitscylla-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();

        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();
        run(root, &["tag", "v1.0"]).unwrap();

        // Create branch at commit & make a non-ff merge commit
        run(root, &["switch", "-c", "feat", "HEAD"]).unwrap();
        std::fs::write(dir.join("b.txt"), "feature\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "add b"]).unwrap();
        run(root, &["switch", "main"]).unwrap();
        std::fs::write(dir.join("c.txt"), "main\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "add c"]).unwrap();
        run(root, &["merge", "--no-ff", "-m", "merge feat", "feat"]).unwrap();
        let merge_sha = head_sha(root).unwrap();

        // Reverting a merge commit with -m 1 succeeds cleanly
        run(root, &["revert", "-m", "1", "--no-edit", &merge_sha]).unwrap();
        assert!(!dir.join("b.txt").exists());

        // Unambiguous tag checkout succeeds
        run(root, &["switch", "--detach", "refs/tags/v1.0"]).unwrap();
        run(root, &["switch", "main"]).unwrap();

        // Discard all changes clears staged, unstaged, and untracked files
        std::fs::write(dir.join("a.txt"), "staged edit\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        std::fs::write(dir.join("untracked.txt"), "temp\n").unwrap();
        run(root, &["reset", "--hard", "HEAD"]).unwrap();
        run(root, &["clean", "-fd"]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "base\n");
        assert!(!dir.join("untracked.txt").exists());

        // Non-ASCII filenames are preserved without octal escaping
        std::fs::write(dir.join("café.txt"), "hello\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "add utf8 file"]).unwrap();
        let sha = head_sha(root).unwrap();
        let stats = commit_file_numstat(root, &sha).unwrap();
        assert_eq!(stats.get("café.txt"), Some(&(1, 0)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verifies_remaining_git_commands_end_to_end() {
        let base = std::env::temp_dir().join(format!("gitscylla-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo_dir = base.join("repo");
        let wt_dir = base.join("wt");
        let zip_path = base.join("snap.zip");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let root = repo_dir.to_str().unwrap();

        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();
        std::fs::write(repo_dir.join("hello.txt"), "needle line\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "first"]).unwrap();
        let first_sha = head_sha(root).unwrap();

        // Branch rename, fast-forward merge, and delete
        run(root, &["switch", "-c", "topic"]).unwrap();
        std::fs::write(repo_dir.join("hello.txt"), "needle line\nsecond line\n").unwrap();
        run(root, &["add", "--all"]).unwrap();
        run(root, &["commit", "-m", "second"]).unwrap();
        run(root, &["branch", "-m", "topic", "topic-renamed"]).unwrap();
        run(root, &["switch", "main"]).unwrap();
        run(root, &["merge", "--ff-only", "topic-renamed"]).unwrap();
        run(root, &["branch", "-d", "topic-renamed"]).unwrap();

        // Stash push, apply, branch, pop, and drop
        std::fs::write(repo_dir.join("wip.txt"), "stashed\n").unwrap();
        run(root, &["stash", "push", "--include-untracked", "-m", "my stash"]).unwrap();
        assert!(!repo_dir.join("wip.txt").exists());
        run(root, &["stash", "apply", "stash@{0}"]).unwrap();
        assert!(repo_dir.join("wip.txt").exists());
        run(root, &["stash", "drop", "stash@{0}"]).unwrap();
        std::fs::remove_file(repo_dir.join("wip.txt")).unwrap();

        // Worktree add & remove
        run(root, &["worktree", "add", wt_dir.to_str().unwrap(), &first_sha]).unwrap();
        assert!(wt_dir.join("hello.txt").exists());
        run(root, &["worktree", "remove", wt_dir.to_str().unwrap()]).unwrap();

        // Grep, reflog, local config, patch export, and zip archive
        let hits = grep_files(root, "needle").unwrap();
        assert!(!hits.is_empty());
        assert!(!reflog(root).unwrap().is_empty());
        run(root, &["config", "--local", "gitscylla.test", "ok"]).unwrap();
        assert!(list_local_config(root)
            .unwrap()
            .iter()
            .any(|(k, v)| k == "gitscylla.test" && v == "ok"));
        assert!(!commit_patch(root, "HEAD").unwrap().is_empty());
        run(
            root,
            &["archive", "--format=zip", "-o", zip_path.to_str().unwrap(), "HEAD"],
        )
        .unwrap();
        assert!(zip_path.exists());

        // Interactive rebase (drop second commit cleanly)
        let todo = vec![format!("drop {}", head_sha(root).unwrap())];
        run_interactive_rebase(root, &first_sha, &todo).unwrap();
        assert_eq!(head_sha(root).unwrap(), first_sha);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn detects_and_tracks_empty_directories_and_expands_untracked_folders() {
        let base = std::env::temp_dir().join(format!("gitscylla-emptydir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let root = base.to_str().unwrap();

        run(root, &["init", "-b", "main"]).unwrap();
        assert!(is_own_git_repo_root(root));

        // An empty directory inside the repo is not its own git repo root
        let empty_sub = base.join("src").join("empty_folder");
        std::fs::create_dir_all(&empty_sub).unwrap();
        assert!(!is_own_git_repo_root(empty_sub.to_str().unwrap()));

        // A non-empty untracked directory should expand to individual files with -uall
        let non_empty_sub = base.join("pkg").join("nested");
        std::fs::create_dir_all(&non_empty_sub).unwrap();
        std::fs::write(non_empty_sub.join("mod.rs"), "pub fn ok() {}\n").unwrap();

        // An ignored empty directory should not be listed as an untracked empty directory
        std::fs::write(
            base.join(".gitignore"),
            "ignored_empty/\n/pkg/nested/ignored_empty/\n",
        )
        .unwrap();
        std::fs::create_dir_all(non_empty_sub.join("ignored_empty")).unwrap();
        std::fs::create_dir_all(base.join("ignored_empty")).unwrap();

        let repo = load(root).unwrap();
        let paths: Vec<&str> = repo.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"pkg/nested/mod.rs"));
        assert!(!paths.contains(&"pkg/"));
        assert!(paths.contains(&"src/empty_folder/"));
        assert!(!paths.contains(&"ignored_empty/"));
        assert!(!paths.contains(&"pkg/nested/ignored_empty/"));
        assert!(is_empty_dir_path(root, "src/empty_folder/"));

        // macOS metadata should not prevent showing or removing an empty directory.
        let metadata_dir = base.join("metadata");
        std::fs::create_dir(&metadata_dir).unwrap();
        std::fs::write(metadata_dir.join(".DS_Store"), "metadata").unwrap();
        assert!(find_empty_untracked_dirs(root, &[]).contains(&"metadata/".into()));
        assert!(is_empty_dir_path(root, "metadata/"));
        discard_file(root, "metadata/", true).unwrap();
        assert!(!metadata_dir.exists());

        // A stale empty-folder action must preserve newly added files.
        let new_file = empty_sub.join("new.txt");
        std::fs::write(&new_file, "keep me").unwrap();
        assert!(discard_file(root, "src/empty_folder/", true).is_err());
        assert!(discard_file(root, "src/empty_folder", true).is_err());
        assert!(ensure_gitkeep_in_empty_dir(root, "src/empty_folder/").is_err());
        assert_eq!(std::fs::read_to_string(&new_file).unwrap(), "keep me");
        std::fs::remove_file(&new_file).unwrap();

        // Creating .gitkeep makes the empty directory stageable in Git
        let keep_rel = ensure_gitkeep_in_empty_dir(root, "src/empty_folder/").unwrap();
        assert_eq!(keep_rel, "src/empty_folder/.gitkeep");
        assert!(!is_empty_dir_path(root, "src/empty_folder/"));
        run(root, &["add", "--", &keep_rel]).unwrap();
        let repo_after = load(root).unwrap();
        assert!(repo_after
            .files
            .iter()
            .any(|f| f.path == "src/empty_folder/.gitkeep" && f.index == 'A'));
        assert!(!repo_after
            .files
            .iter()
            .any(|f| f.path == "src/empty_folder/"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
