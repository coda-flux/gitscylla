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
        Self::unmerged_status(self.index as u8, self.work as u8)
    }

    fn unmerged_status(index: u8, work: u8) -> bool {
        matches!((index, work),
            (b'D', b'D' | b'U') | (b'A', b'U' | b'A') | (b'U', b'D' | b'A' | b'U'))
    }

    pub fn is_staged(&self) -> bool {
        !self.is_conflicted() && !matches!(self.index, ' ' | '?')
    }

    pub fn is_unstaged(&self) -> bool {
        !self.is_conflicted() && (self.work != ' ' || self.index == '?')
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
    pub stash_ids: Vec<String>,
    pub worktrees: Vec<Worktree>,
    pub submodules: Vec<String>,
    pub ignored_files: Vec<String>,
    pub is_bisecting: bool,
    pub files: Vec<File>,
    pub non_utf8_changes: usize,
    pub non_utf8_conflicts: usize,
}

impl Repo {
    pub fn stash_id(&self, selector: &str) -> Option<&str> {
        let index: usize = selector.strip_prefix("stash@{")?.strip_suffix('}')?.parse().ok()?;
        self.stash_ids.get(index).map(String::as_str)
    }

    pub fn has_conflicts(&self) -> bool {
        self.non_utf8_conflicts > 0 || self.files.iter().any(File::is_conflicted)
    }

    pub fn change_count(&self) -> usize {
        self.files.len() + self.non_utf8_changes
    }
}

#[derive(Clone, Default, Debug)]
pub struct RepoSummary {
    pub branch: String,
    pub wip_count: usize,
}

fn git_command() -> Command {
    let mut cmd = Command::new("git");
    // A desktop client launched by a hook or another Git process must use
    // the repository and index selected in its own window.
    for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PREFIX",
        "GIT_IMPLICIT_WORK_TREE", "GIT_SHALLOW_FILE", "GIT_GRAFT_FILE",
        "GIT_NAMESPACE", "GIT_QUARANTINE_PATH", "GIT_CONFIG", "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS", "GIT_REPLACE_REF_BASE", "GIT_NO_REPLACE_OBJECTS",
        "GIT_LITERAL_PATHSPECS", "GIT_GLOB_PATHSPECS", "GIT_NOGLOB_PATHSPECS", "GIT_ICASE_PATHSPECS"] {
        cmd.env_remove(key);
    }
    cmd
}

#[derive(Clone)]
pub struct ConflictEdit {
    root: String,
    pub path: String,
    original: String,
    stages: Vec<u8>,
    pub text: String,
}

impl ConflictEdit {
    fn stages(root: &str, path: &str) -> Result<Vec<u8>, String> {
        let (stages, _) = git_bytes(root, &["--literal-pathspecs", "ls-files", "--unmerged", "-z", "--", path])?;
        if stages.is_empty() {
            return Err("This file no longer has a conflict.".into());
        }
        Ok(stages)
    }

    fn read(root: &str, path: &str) -> Result<(String, std::fs::Permissions), String> {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        if !Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_))) {
            return Err("Invalid conflict path.".into());
        }
        let root = Path::new(root).canonicalize().map_err(|e| e.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "macos")]
        options.custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK);
        #[cfg(not(target_os = "macos"))]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let mut file = options.open(root.join(path)).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("Only regular text files can be edited here.".into());
        }
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(|e| e.to_string())?;
        if text.contains('\0') {
            return Err("Use Checkout Ours/Theirs to resolve a binary conflict.".into());
        }
        Ok((text, meta.permissions()))
    }

    pub fn open(root: &str, path: String) -> Result<Self, String> {
        let stages = Self::stages(root, &path)?;
        let (original, _) = Self::read(root, &path)?;
        Ok(Self { root: root.into(), path, text: original.clone(), original, stages })
    }

    pub fn save(&self, root: &str) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawFd};
        if root != self.root || Self::stages(root, &self.path)? != self.stages {
            return Err("The conflict changed. Reopen the merge editor.".into());
        }
        let (attribute, _) = git_bytes(root, &[
            "check-attr", "-z", "conflict-marker-size", "--", &self.path,
        ])?;
        let size = attribute.split(|&byte| byte == 0).nth(2)
            .and_then(|value| std::str::from_utf8(value).ok())
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|&size| size > 0)
            .unwrap_or(7);
        if self.text.lines().any(|line| {
            let line = line.trim_end();
            let Some(marker @ (b'<' | b'=' | b'>' | b'|')) = line.bytes().next() else {
                return false;
            };
            let count = line.bytes().take_while(|&byte| byte == marker).count();
            (count == size || count == 7)
                && (count == line.len() || (marker != b'=' && line.as_bytes()[count] == b' '))
        }) {
            return Err("Conflict markers remain in the result".into());
        }
        let full = Path::new(root).canonicalize().map_err(|e| e.to_string())?.join(&self.path);
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "macos")]
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY);
        #[cfg(not(target_os = "macos"))]
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
        let parent = options.open(full.parent().ok_or("Missing conflict directory")?).map_err(|e| e.to_string())?;
        let (current, permissions) = Self::read(root, &self.path)?;
        if current != self.original {
            return Err("The file changed. Reopen the merge editor before saving.".into());
        }
        let mut replacement = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
        replacement.write_all(self.text.as_bytes()).map_err(|e| e.to_string())?;
        replacement.as_file().set_permissions(permissions).map_err(|e| e.to_string())?;
        let source = std::ffi::CString::new(replacement.path().as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let name = std::ffi::CString::new(full.file_name().ok_or("Invalid conflict path")?.as_bytes()).map_err(|e| e.to_string())?;
        // Replace the entry relative to the opened parent, without following links
        // or truncating the old contents if the write fails.
        if unsafe { libc::renameat(libc::AT_FDCWD, source.as_ptr(), parent.as_raw_fd(), name.as_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}

pub fn resolve_conflict_side(root: &str, path: &str, use_theirs: bool) -> Result<String, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before resolving conflicts.".into());
    }
    let (stages, _) = git_bytes(
        root,
        &["--literal-pathspecs", "ls-files", "--unmerged", "-z", "--", path],
    )?;
    if stages.is_empty() {
        return Err("This file no longer has a conflict.".into());
    }
    let wanted_stage = if use_theirs { b"3" } else { b"2" };
    let has_stage = stages.split(|&byte| byte == 0).any(|record| {
        let Some(tab) = record.iter().position(|&byte| byte == b'\t') else {
            return false;
        };
        record[..tab].split(|&byte| byte == b' ').nth(2) == Some(&wanted_stage[..])
    });
    if has_stage {
        let flag = if use_theirs { "--theirs" } else { "--ours" };
        run(root, &["--literal-pathspecs", "checkout", flag, "--", path])?;
        run(root, &["--literal-pathspecs", "add", "--", path])
    } else {
        run(root, &["--literal-pathspecs", "rm", "-f", "--", path])
    }
}

pub fn wip_patch(root: &str) -> Result<Vec<u8>, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before exporting a patch.".into());
    }
    guard_staging_conflicts(root, &[])?;
    let args: &[&str] = if run(root, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        &["diff", "--binary", "--no-ext-diff", "--no-textconv", "--no-color", "HEAD", "--"]
    } else {
        &["diff", "--cached", "--binary", "--no-ext-diff", "--no-textconv", "--no-color", "--"]
    };
    git_bytes(root, args).map(|(bytes, _)| bytes)
}

pub fn git_version() -> String {
    git_command()
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "System Git".into())
}

pub fn head_sha(root: &str) -> Option<String> {
    head_of_ref(root, "HEAD")
}

pub fn head_of_ref(root: &str, reference: &str) -> Option<String> {
    git_output(root, &["show-ref", "--verify", "--hash", "--", reference])
        .ok().map(|(id, _)| id.trim_end().to_owned())
}

pub fn branch_upstream(root: &str, branch: &str) -> Option<(String, String)> {
    let branch = branch.trim();
    if branch.is_empty() || branch == "HEAD" {
        return None;
    }
    let remote = run(root, &["config", "--get", &format!("branch.{branch}.remote")])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != ".")?;
    let (merges, _) = git_bytes(root, &["config", "--null", "--get-all", &format!("branch.{branch}.merge")]).ok()?;
    let merge = std::str::from_utf8(merges.split(|byte| *byte == 0).next()?).ok()?;
    let remote_branch = merge.strip_prefix("refs/heads/")?.to_string();
    if remote_branch.is_empty() {
        None
    } else {
        Some((remote, remote_branch))
    }
}

#[derive(Clone, Debug)]
pub struct PullUpstream {
    pub local_branch: String,
    pub remote: String,
    pub remote_branch: String,
}

impl PullUpstream {
    pub fn configure(
        &self,
        root: &str,
        fetch: impl FnOnce(&[&str]) -> Result<String, String>,
    ) -> Result<(), String> {
        let Self { local_branch, remote, remote_branch } = self;
        let local_ref = format!("refs/heads/{local_branch}");
        if !run(root, &["symbolic-ref", "--quiet", "HEAD"])
            .is_ok_and(|head| head.trim() == local_ref)
        {
            return Err("Switch to the branch before pulling into it.".into());
        }
        if run(root, &["show-ref", "--verify", "--quiet", &local_ref]).is_err() {
            return Err("Make a commit on the branch before setting up its upstream.".into());
        }
        let source = format!("refs/heads/{remote_branch}");
        let key = format!("remote.{remote}.fetch");
        let (prefix, tracking, configured, has_excluded_overlap) =
            self.validate_fetch_mapping(root, &key, &source)?;

        let upstream = format!("--set-upstream-to={tracking}");
        let set_upstream = ["branch", &upstream, "--", local_branch.as_str()];
        if configured && !has_excluded_overlap && run(root, &set_upstream).is_ok() {
            return Ok(());
        }

        let mapping = format!("{prefix}{source}:{tracking}");
        if !has_excluded_overlap || !configured
            || run(root, &["show-ref", "--verify", &tracking]).is_err()
        {
            fetch(&["fetch", "--no-tags", "--no-prune", "--refmap=", "--", remote, &mapping])?;
        }
        if !configured || has_excluded_overlap {
            run(root, &["show-ref", "--verify", &tracking])?;
            let merge_key = format!("branch.{local_branch}.merge");
            let remote_key = format!("branch.{local_branch}.remote");
            edit_local_config_atomically(root, || {
                let (current_prefix, current_tracking, configured, _) =
                    self.validate_fetch_mapping(root, &key, &source)?;
                if current_tracking != tracking || current_prefix != prefix {
                    return Err("The upstream fetch mapping changed during setup. Retry the pull.".into());
                }
                let mut edits = Vec::new();
                if !configured {
                    // A narrow fetch configuration needs an explicit mapping for @{upstream}.
                    edits.push(["--add", key.as_str(), mapping.as_str()]);
                }
                // Git's branch command can reject a destination with an excluded reverse match.
                edits.push(["--replace-all", &merge_key, &source]);
                edits.push(["", &remote_key, remote]);
                Ok(edits)
            })?;
        } else {
            run(root, &set_upstream)?;
        }
        Ok(())
    }

    fn validate_fetch_mapping(
        &self,
        root: &str,
        key: &str,
        source: &str,
    ) -> Result<(&'static str, String, bool, bool), String> {
        let Self { remote, remote_branch, .. } = self;
        let refspecs = fetch_refspecs(root, key)?;
        if fetch_source_is_excluded(&refspecs, source) {
            return Err(format!("The fetch refspecs for {remote} exclude {source}."));
        }
        let mappings: Vec<_> = fetch_mappings(&refspecs).collect();

        let conflict = || format!("Conflicting fetch refspecs for {remote} and {source}.");
        let mut destinations = mappings.iter()
            .filter_map(|(prefix, from, to)| {
                map_fetch_ref(from, to, source).map(|destination| (*prefix, destination))
            });
        let configured = destinations.next();
        let (prefix, tracking) = configured.as_ref().map_or_else(
            || ("+", format!("refs/remotes/{remote}/{remote_branch}")),
            |(prefix, destination)| (*prefix, destination.clone()),
        );
        if !tracking.starts_with("refs/remotes/")
            || run(root, &["check-ref-format", &tracking]).is_err()
            || run(root, &["symbolic-ref", "--quiet", &tracking]).is_ok()
        {
            return Err(format!("Unsafe upstream tracking ref {tracking}."));
        }
        let competing_sources: Vec<_> = mappings.iter()
            .filter_map(|(_, from, to)| map_fetch_ref(to, from, &tracking))
            .filter(|mapped| mapped.as_str() != source)
            .collect();
        if destinations.any(|(_, destination)| destination != tracking)
            || competing_sources.iter().any(|mapped| !fetch_source_is_excluded(&refspecs, mapped))
        {
            return Err(conflict());
        }

        for other in run(root, &["remote"])?.lines().filter(|other| *other != remote) {
            let other_refspecs = fetch_refspecs(root, &format!("remote.{other}.fetch"))?;
            if fetch_mappings(&other_refspecs)
                .filter_map(|(_, from, to)| map_fetch_ref(to, from, &tracking))
                .any(|mapped| !fetch_source_is_excluded(&other_refspecs, &mapped))
            {
                return Err(format!("Remotes {remote} and {other} share the tracking ref {tracking}."));
            }
        }

        Ok((prefix, tracking, configured.is_some(), !competing_sources.is_empty()))
    }
}

pub(crate) fn edit_local_config_atomically<'a>(
    root: &str,
    prepare_edits: impl FnOnce() -> Result<Vec<[&'a str; 3]>, String>,
) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;

    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before editing Git config.".into());
    }
    let (path, _) = git_bytes(root, &["rev-parse", "--path-format=absolute", "--git-path", "config"])?;
    let config = Path::new(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)));
    let config = config.canonicalize().map_err(|error| error.to_string())?;
    let directory = config.parent().ok_or("Missing Git config directory.")?;
    let staged = tempfile::tempdir_in(directory).map_err(|error| error.to_string())?;
    let replacement = staged.path().join("config");
    let mut lock = config.as_os_str().to_owned();
    lock.push(".lock");
    let lock = Path::new(&lock);
    // Hold Git's config lock across the read, both edits, and publication.
    let _lock_file = std::fs::OpenOptions::new().write(true).create_new(true).open(&lock)
        .map_err(|error| format!("Could not lock Git config: {error}"))?;
    let result = (|| {
        let edits = prepare_edits()?;
        std::fs::copy(&config, &replacement).map_err(|error| error.to_string())?;
        for edit in edits {
            let mut args = vec![OsStr::new("config"), OsStr::new("--file"), replacement.as_os_str()];
            let [option, key, value] = edit;
            if !option.is_empty() {
                args.push(OsStr::new(option));
            }
            args.extend([OsStr::new("--"), OsStr::new(key), OsStr::new(value)]);
            git_bytes_with_index(root, &args, None)?;
        }
        std::fs::rename(&replacement, &config).map_err(|error| error.to_string())
    })();
    let unlock = std::fs::remove_file(&lock).map_err(|error| error.to_string());
    result.and(unlock)
}

fn fetch_refspecs(root: &str, key: &str) -> Result<String, String> {
    let config = git_command_output(root, &["config", "--null", "--get-all", key], None)?;
    match config.status.code() {
        Some(0) => String::from_utf8(config.stdout).map_err(|error| error.to_string()),
        Some(1) if config.stderr.is_empty() => Ok(String::new()),
        _ => Err(String::from_utf8_lossy(&config.stderr).trim_end().to_owned()),
    }
}

fn fetch_source_is_excluded(refspecs: &str, source: &str) -> bool {
    refspecs.split_terminator('\0')
        .filter_map(|refspec| refspec.strip_prefix('^'))
        .any(|pattern| map_fetch_ref(pattern, pattern, source).is_some())
}

fn fetch_mappings(refspecs: &str) -> impl Iterator<Item = (&'static str, &str, &str)> {
    refspecs.split_terminator('\0')
        .filter(|refspec| !refspec.starts_with('^'))
        .filter_map(|refspec| {
            let (prefix, spec) = match refspec.strip_prefix('+') {
                Some(spec) => ("+", spec),
                None => ("", refspec),
            };
            let (from, to) = spec.split_once(':')?;
            (!from.is_empty() && !to.is_empty()).then_some((prefix, from, to))
        })
}

fn map_fetch_ref(pattern: &str, destination: &str, reference: &str) -> Option<String> {
    if let Some((prefix, suffix)) = pattern.split_once('*') {
        let matched = reference.strip_prefix(prefix)?.strip_suffix(suffix)?;
        Some(destination.replacen('*', matched, 1))
    } else {
        (pattern == reference).then(|| destination.to_owned())
    }
}

pub fn remote_branch_target(root: &str, tracking_name: &str) -> Result<(String, String), String> {
    let tracking_ref = format!("refs/remotes/{tracking_name}");
    let mut target: Option<(String, String)> = None;
    let (remotes, _) = git_output(root, &["remote"])?;
    for remote in remotes.lines() {
        let refspecs = fetch_refspecs(root, &format!("remote.{remote}.fetch"))?;
        for source in fetch_mappings(&refspecs)
            .filter_map(|(_, from, to)| map_fetch_ref(to, from, &tracking_ref))
            .filter(|source| !fetch_source_is_excluded(&refspecs, source))
        {
            let candidate = (remote.to_owned(), source);
            if target.as_ref().is_some_and(|previous| previous != &candidate) {
                return Err(format!("Several remote refs map to {tracking_name}."));
            }
            target = Some(candidate);
        }
    }
    target
        .filter(|(_, source)| source.starts_with("refs/heads/"))
        .ok_or_else(|| format!("No remote branch maps to {tracking_name}."))
}

pub fn is_valid_branch_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    run(".", &["check-ref-format", "--branch", trimmed]).is_ok_and(|name| name.trim_end() == trimmed)
}

pub fn discard_all_changes(root: &str) -> Result<String, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before discarding changes.".into());
    }
    guard_history_operation(root)?;
    // Keep paths ignored by the current rules protected during cleanup, even
    // when restoring tracked files changes those rules.
    let (ignored, _) = git_bytes(root, &[
        "ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z",
    ])?;
    let mut clean_args = vec![OsString::from("clean"), OsString::from("-fd")];
    for path in ignored.split(|&byte| byte == 0).filter(|path| !path.is_empty()) {
        let mut pattern = vec![b'/'];
        for &byte in path {
            if matches!(byte, b'*' | b'?' | b'[' | b']' | b'\\' | b' ') {
                pattern.push(b'\\');
            }
            pattern.push(byte);
        }
        clean_args.push(OsString::from("-e"));
        clean_args.push(os_string_from_git_path(pattern)?);
    }
    let discard_error = |error| format!("Could not discard tracked changes: {error}");
    if let Some(head) = staged_review_head(root)? {
        guard_reset_obstructions(root, &head, true).map_err(discard_error)?;
        run(root, &["reset", "--hard", "--no-recurse-submodules", "HEAD"]).map_err(discard_error)?;
    } else {
        discard_unborn_changes(root).map_err(discard_error)?;
    }
    let (stdout, stderr) = git_bytes_with_index(root, &clean_args, None)
        .map_err(|error| format!("Tracked changes were discarded. Cleanup failed: {error}"))?;
    Ok(String::from_utf8_lossy(if stdout.is_empty() { &stderr } else { &stdout }).into_owned())
}

pub fn guard_reset_obstructions(root: &str, target: &str, ignored_only: bool) -> Result<(), String> {
    guard_history_obstructions(root, target, ignored_only, "Reset", false)
}

fn guard_history_obstructions(
    root: &str,
    target: &str,
    ignored_only: bool,
    operation: &str,
    replay: bool,
) -> Result<(), String> {
    use std::collections::{HashMap, HashSet};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    let mut args = vec!["ls-files", "--others", "-z"];
    if ignored_only {
        args.extend(["--ignored", "--exclude-standard"]);
    }
    let (ignored, _) = git_bytes(root, &args)?;
    if ignored.is_empty() {
        return Ok(());
    }
    let (tree, _) = git_output(root, &["rev-parse", "--verify", "--end-of-options", &format!("{target}^{{tree}}")])?;
    let (mut tracked, _) = git_bytes(root, &["ls-tree", "-r", "--name-only", "-z", tree.trim_end(), "--"])?;
    if replay {
        let range = format!("{target}..HEAD");
        let (paths, _) = git_bytes(root, &[
            "log", "--format=", "--name-only", "-z", "--no-renames",
            "--diff-filter=AMT", "--no-merges", &range, "--",
        ])?;
        tracked.extend(paths);
    }
    let tracked: HashSet<_> = tracked.split(|byte| *byte == 0).filter(|path| !path.is_empty()).collect();
    let root = Path::new(root);
    let kind = if ignored_only { "ignored" } else { "untracked" };
    let obstruction = |path: &Path| format!("{operation} would overwrite the {kind} path {}.", path.display());
    let mut visited = HashSet::new();
    let mut ignored_identities = HashMap::new();
    let mut ignored_leaves = HashMap::new();
    for path in ignored.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        let path = Path::new(OsStr::from_bytes(path.strip_suffix(b"/").unwrap_or(path)));
        if let Ok(metadata) = root.join(path).symlink_metadata() {
            ignored_leaves.insert((metadata.dev(), metadata.ino()), path);
        }
        for ancestor in path.ancestors().take_while(|ancestor| !ancestor.as_os_str().is_empty()) {
            if !visited.insert(ancestor) {
                break;
            }
            if tracked.contains(ancestor.as_os_str().as_bytes()) {
                return Err(obstruction(path));
            }
            if let Ok(metadata) = root.join(ancestor).symlink_metadata() {
                ignored_identities.insert((metadata.dev(), metadata.ino()), path);
            }
        }
    }
    // Compare filesystem identities too, since the worktree can spell a path
    // differently from HEAD on a case-insensitive or normalization-insensitive volume.
    if !ignored_identities.is_empty() {
        for path in tracked {
            let path = Path::new(OsStr::from_bytes(path));
            let ancestors: Vec<_> = path.ancestors()
                .take_while(|ancestor| !ancestor.as_os_str().is_empty())
                .collect();
            for ancestor in ancestors.into_iter().rev() {
                let Ok(metadata) = root.join(ancestor).symlink_metadata() else {
                    break;
                };
                let identity = (metadata.dev(), metadata.ino());
                if ancestor == path {
                    if let Some(ignored) = ignored_identities.get(&identity) {
                        return Err(obstruction(ignored));
                    }
                }
                if !metadata.is_dir() {
                    if let Some(ignored) = ignored_leaves.get(&identity) {
                        return Err(obstruction(ignored));
                    }
                    break;
                }
            }
        }
    }
    Ok(())
}

fn discard_unborn_changes(root: &str) -> Result<(), String> {
    use std::collections::BTreeSet;
    use std::ffi::{CStr, CString};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;

    fn open_directory(parent: libc::c_int, path: &CStr) -> std::io::Result<OwnedFd> {
        // Each call opens one component relative to an already opened directory.
        let fd = unsafe {
            libc::openat(parent, path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY
                | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // openat returned a fresh descriptor owned by this call.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    let (index_path, _) = git_bytes(root, &["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
    let index = Path::new(OsStr::from_bytes(index_path.strip_suffix(b"\n").unwrap_or(&index_path)));
    let mut lock_path = index.as_os_str().to_owned();
    lock_path.push(".lock");
    let lock_path = Path::new(&lock_path);
    let index_dir = index.parent().ok_or("Git did not return an absolute index path.")?;
    let temporary = tempfile::tempdir_in(index_dir).map_err(|error| error.to_string())?;
    let empty_index = temporary.path().join("index");
    git_bytes_with_index(root, &["read-tree", "--empty"], Some(&empty_index))?;

    // A hard link acquires Git's lock exclusively and puts the finished replacement
    // index in place before any worktree files are touched.
    std::fs::hard_link(&empty_index, lock_path)
        .map_err(|error| format!("Could not acquire {}: {error}", lock_path.display()))?;

    let result = (|| {
        let (entries, _) = git_bytes(root, &["ls-files", "--stage", "-z"])?;
        let worktree = CString::new(root).map_err(|error| error.to_string())?;
        let worktree = open_directory(libc::AT_FDCWD, &worktree)
            .map_err(|error| format!("{root}: {error}"))?;
        let open_parent = |parent: &Path| -> Result<Option<OwnedFd>, String> {
            let mut directory = None;
            for component in parent.components() {
                let name = CString::new(component.as_os_str().as_bytes())
                    .map_err(|error| error.to_string())?;
                let fd = directory.as_ref().unwrap_or(&worktree).as_raw_fd();
                match open_directory(fd, &name) {
                    Ok(opened) => directory = Some(opened),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(error) => return Err(format!(
                        "Cannot open staged file parent {} without following symlinks: {error}",
                        parent.display()
                    )),
                }
            }
            Ok(directory)
        };
        let mut removals = BTreeSet::new();
        for entry in entries.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
            let tab = entry.iter().position(|byte| *byte == b'\t')
                .ok_or("Invalid staged file entry.")?;
            let relative = Path::new(OsStr::from_bytes(&entry[tab + 1..]));
            if !relative.components().all(|part| matches!(part, Component::Normal(_))) {
                return Err(format!("Invalid staged path {}.", relative.display()));
            }
            let parent = relative.parent().ok_or("Missing staged file parent.")?;
            let name = relative.file_name().ok_or("Missing staged file name.")?;
            let name = CString::new(name.as_bytes()).map_err(|error| error.to_string())?;
            let directory = open_parent(parent)?;
            if directory.is_none() && !parent.as_os_str().is_empty() {
                continue;
            }
            let directory = directory.as_ref().unwrap_or(&worktree);
            let mut metadata = std::mem::MaybeUninit::<libc::stat>::uninit();
            // Do not follow a symlink at the file itself. Its directory entry is removable.
            let status = unsafe {
                libc::fstatat(directory.as_raw_fd(), name.as_ptr(), metadata.as_mut_ptr(),
                    libc::AT_SYMLINK_NOFOLLOW)
            };
            if status != 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::NotFound {
                    continue;
                }
                return Err(format!("{}: {error}", relative.display()));
            }
            if entry.starts_with(b"160000 ") {
                return Err(format!(
                    "Cannot discard the staged submodule or embedded repository {}.",
                    relative.display()
                ));
            }
            // fstatat succeeded and initialized the metadata.
            let mode = unsafe { metadata.assume_init() }.st_mode & libc::S_IFMT;
            if mode != libc::S_IFREG && mode != libc::S_IFLNK {
                return Err(format!("Cannot remove {} as a staged file.", relative.display()));
            }
            removals.insert((relative, parent, name));
        }

        let mut deleted = Vec::new();
        let partial_error = |mut error: String, deleted: &[String]| {
            if !deleted.is_empty() {
                error.push_str("\nAlready deleted from the working tree:\n");
                error.push_str(&deleted.join("\n"));
            }
            error
        };
        for (relative, parent, name) in removals {
            let directory = open_parent(parent).map_err(|error| partial_error(error, &deleted))?;
            if directory.is_none() && !parent.as_os_str().is_empty() {
                continue;
            }
            let directory = directory.as_ref().unwrap_or(&worktree);
            // unlinkat uses the parent descriptor even if its pathname is replaced after opening.
            if unsafe { libc::unlinkat(directory.as_raw_fd(), name.as_ptr(), 0) } == 0 {
                deleted.push(format!("{relative:?}"));
            } else {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(partial_error(format!("{}: {error}", relative.display()), &deleted));
                }
            }
        }
        // A successful rename publishes the empty index and releases the lock atomically.
        std::fs::rename(lock_path, index)
            .map_err(|error| partial_error(format!("Could not replace the Git index: {error}"), &deleted))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(lock_path);
    }
    result
}

pub fn guard_history_operation(root: &str) -> Result<(), String> {
    let (dir, _) = git_bytes(root, &["rev-parse", "--absolute-git-dir"])?;
    use std::os::unix::ffi::OsStrExt;
    let git_dir = Path::new(OsStr::from_bytes(dir.strip_suffix(b"\n").unwrap_or(&dir)));
    let operation_markers = [
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "MERGE_HEAD",
        "BISECT_START",
    ];
    for marker in operation_markers {
        if git_dir.join(marker).try_exists().map_err(|error| error.to_string())? {
            return Err("Finish or abort the Git operation in progress first.".into());
        }
    }
    Ok(())
}

pub fn run_history_action(root: &str, args: &[&str]) -> Result<String, String> {
    let (command, options) = args.split_first().ok_or("Missing Git operation.")?;
    guard_history_operation(root)?;
    let target = options.last().ok_or("Missing Git operation target.")?;
    let (revision, _) = git_output(
        root,
        &["rev-parse", "--verify", "--end-of-options", &format!("{target}^{{commit}}")],
    )?;
    let revision = revision.trim_end();
    match *command {
        "merge" => {
            guard_history_obstructions(root, revision, true, "Merge", false)?;
            // Git's merge abort may be unable to restore pre-existing edits.
            if !options.contains(&"--ff-only") {
                let (changes, _) = git_bytes(root, &["status", "--porcelain", "-uno", "--ignore-submodules=none"])?;
                if !changes.is_empty() {
                    return Err("Commit or stash tracked changes before merging.".into());
                }
            }
            let mut args = vec!["-c", "submodule.recurse=false", "merge", "--no-autostash", "--no-overwrite-ignore"];
            args.extend_from_slice(options);
            run(root, &args)
        }
        "cherry-pick" => {
            guard_history_obstructions(root, revision, true, "Cherry-pick", false)?;
            let mut args = vec!["-c", "submodule.recurse=false", "cherry-pick"];
            let flags = &options[..options.len() - 1];
            args.extend_from_slice(flags.strip_suffix(&["--"]).unwrap_or(flags));
            args.extend(["--", revision]);
            run(root, &args)
        }
        "rebase" => {
            guard_history_obstructions(root, revision, true, "Rebase", true)?;
            let mut args = vec!["-c", "submodule.recurse=false", "rebase", "--merge"];
            args.extend_from_slice(&options[..options.len() - 1]);
            args.push(revision);
            run(root, &args)
        }
        "revert" => {
            guard_history_obstructions(root, revision, true, "Revert", false)?;
            let mut args = vec!["-c", "submodule.recurse=false", "revert"];
            let flags = &options[..options.len() - 1];
            args.extend_from_slice(flags.strip_suffix(&["--"]).unwrap_or(flags));
            args.extend(["--", revision]);
            run(root, &args)
        }
        _ => Err("Unsupported Git history operation.".into()),
    }
}

pub fn run_operation_control(
    root: &str,
    operation: PendingOperation,
    flag: &str,
) -> Result<String, String> {
    if !matches!(flag, "--continue" | "--skip" | "--abort") {
        return Err("Unsupported Git recovery action.".into());
    }
    if pending_operation(root) != Some(operation) {
        return Err("The Git operation changed. Review the repository and try again.".into());
    }
    if flag == "--continue" {
        guard_staging_conflicts(root, &[])?;
    }
    run(
        root,
        &[
            "-c",
            "core.editor=true",
            "-c",
            "submodule.recurse=false",
            operation.command(),
            flag,
        ],
    )
}

pub fn guard_history_target(root: &str, expected: &(Option<String>, Option<String>)) -> Result<(), String> {
    if (&current_branch(root), &head_sha(root)) != (&expected.0, &expected.1) {
        return Err("The current branch or commit changed. Review the repository and try again.".into());
    }
    Ok(())
}

pub fn guard_undo_redo(root: &str, expected_head: &str, expected_branch: &str) -> Result<(), String> {
    guard_history_operation(root)?;
    let branch = current_branch(root).unwrap_or_else(|| "Detached HEAD".into());
    if head_sha(root).as_deref() != Some(expected_head) || branch.trim() != expected_branch {
        return Err("The current branch or commit changed outside this action's history.".into());
    }
    if !run(root, &["diff", "--cached", "--ignore-submodules=none", "--name-only", "-z"])?.is_empty() {
        return Err("Commit or unstage your staged changes before undoing or redoing.".into());
    }
    Ok(())
}

fn worktree_root(path: &str) -> Result<String, String> {
    let (mut bytes, _) = git_bytes(path, &["rev-parse", "--show-toplevel"])?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    String::from_utf8(bytes).map_err(|_| "The repository path cannot be displayed as UTF-8.".into())
}

pub fn is_own_git_repo_root(path: &str) -> bool {
    let Ok(top) = worktree_root(path) else { return false };
    Path::new(path).canonicalize().is_ok_and(|candidate| {
        Path::new(&top).canonicalize().is_ok_and(|root| root == candidate)
    })
}

pub fn current_branch(root: &str) -> Option<String> {
    let (name, _) = git_bytes(root, &["symbolic-ref", "--quiet", "HEAD"]).ok()?;
    let name = std::str::from_utf8(&name).ok()?;
    Some(name.strip_suffix('\n')?.strip_prefix("refs/heads/")?.to_owned())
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
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before creating .gitkeep.".into());
    }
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
    let ignored_identities: Vec<&str> = ignored_files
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
        ignored_identities: &[&str],
        candidates: &mut Vec<String>,
    ) {
        if depth > MAX_DEPTH || *visited >= MAX_DIRS_VISITED {
            return;
        }
        let Some(rel) = cur.strip_prefix(root_path).ok().and_then(Path::to_str) else {
            return;
        };
        if ignored_identities.iter().any(|ignored| {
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
                    ignored_identities,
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
                &ignored_identities,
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

    let mut git = git_command()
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
    let branch = current_branch(path).unwrap_or_else(|| "HEAD".into());
    let wip_count = git_bytes(path, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|(status, _)| {
            let (files, non_utf8_changes, _) = parse_worktree_status(&status);
            files.len() + non_utf8_changes
        })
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

#[derive(PartialEq, Eq)]
pub struct DiscardFileSnapshot {
    index: Vec<u8>,
    worktree: Option<(u64, u64, u64, i64, i64, i64, i64)>,
}

impl DiscardFileSnapshot {
    pub fn read(root: &str, path: &str) -> Result<Self, String> {
        use std::os::unix::fs::MetadataExt;

        let relative = Path::new(path.trim_end_matches('/'));
        if relative.as_os_str().is_empty()
            || !relative.components().all(|part| matches!(part, std::path::Component::Normal(_)))
            || !is_own_git_repo_root(root)
        {
            return Err("Reopen the repository and select a file before discarding changes.".into());
        }
        let (index, _) = git_bytes(root, &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", path])?;
        let worktree = match Path::new(root).join(relative).symlink_metadata() {
            Ok(meta) => Some((
                meta.dev(), meta.ino(), meta.len(),
                meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec(),
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        Ok(Self { index, worktree })
    }

    pub fn discard(&self, root: &str, path: &str, untracked: bool) -> Result<String, String> {
        if &Self::read(root, path)? != self {
            return Err("The file changed. Reopen the discard confirmation.".into());
        }
        discard_file(root, path, untracked)
    }
}

pub fn discard_file(root: &str, path: &str, untracked: bool) -> Result<String, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before discarding changes.".into());
    }
    guard_staging_conflicts(root, &[path])?;
    if untracked {
        let full = Path::new(root).join(path.trim_end_matches('/'));
        if path.ends_with('/') {
            if !is_empty_dir_path(root, path) {
                return Err(format!("{path} is no longer an empty directory"));
            }
            let metadata_path = format!("{path}.DS_Store");
            run(root, &["--literal-pathspecs", "clean", "-f", "--", &metadata_path])?;
            std::fs::remove_dir(&full).map_err(|e| format!("Could not delete {path}: {e}"))?;
            return Ok(format!("Removed empty directory {path}"));
        }
        let relative = Path::new(path);
        if !relative.components().all(|part| matches!(part, std::path::Component::Normal(_)))
            || !std::fs::symlink_metadata(&full).is_ok_and(|meta| !meta.is_dir())
        {
            return Err(format!("{path} is no longer an untracked file"));
        }
        let output = run(root, &["--literal-pathspecs", "clean", "-f", "--", path])?;
        if output.is_empty() {
            return Err(format!("{path} is no longer an untracked file"));
        }
        Ok(output)
    } else {
        run(root, &["--literal-pathspecs", "restore", "--no-recurse-submodules", "--", path])
    }
}

pub fn literal_ignore_pattern(path: &str) -> String {
    let mut pattern = String::from("/");
    for ch in path.chars() {
        if matches!(ch, '*' | '?' | '[' | ']' | '\\' | ' ') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern
}

pub fn append_gitignore(root: &str, pattern: &str) -> Result<String, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before editing .gitignore.".into());
    }
    if pattern.is_empty() || pattern.contains(['\r', '\n', '\0']) {
        return Err("Enter one nonempty ignore pattern.".into());
    }
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(Path::new(root).join(".gitignore"))
        .map_err(|error| error.to_string())?;
    if !file.metadata().map_err(|error| error.to_string())?.is_file() {
        return Err(".gitignore must be a regular file".into());
    }
    let mut existing = String::new();
    file.read_to_string(&mut existing).map_err(|error| error.to_string())?;
    if existing.lines().any(|line| line == pattern) {
        return Ok(format!("{pattern} is already in .gitignore"));
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    file.write_all(format!("{separator}{pattern}\n").as_bytes())
        .map_err(|error| error.to_string())?;
    Ok(format!("Added {pattern} to .gitignore"))
}

pub fn reflog(root: &str) -> Result<Vec<(String, String, String)>, String> {
    let out = run(root, &["reflog", "-n", "50", "--format=%H%x1f%gd%x1f%gs"])?;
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
    let out = run(root, &["log", "--reverse", "--format=%H%x1f%s", &range, "--"])?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let (sha, subj) = line.split_once('\x1f')?;
            Some((sha.to_string(), subj.to_string()))
        })
        .collect())
}

pub fn guard_drop_commit(root: &str, commit: &str) -> Result<(), String> {
    guard_history_operation(root)?;
    if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("Select a commit from the current branch.".into());
    }
    run(root, &["merge-base", "--is-ancestor", commit, "HEAD"])
        .map_err(|_| "The selected commit is outside the current branch history.".to_owned())?;
    let parent = format!("{commit}^");
    let range = format!("{parent}..HEAD");
    let (merges, _) = git_bytes(root, &["rev-list", "--merges", "--max-count=1", &range, "--"])?;
    if !merges.is_empty() {
        return Err("Dropping this commit would rewrite a merge. Choose a commit after the merge.".into());
    }
    guard_reset_obstructions(root, &parent, false)
}

fn private_git_tempdir() -> Result<tempfile::TempDir, String> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(|e| e.to_string())
}

pub fn run_interactive_rebase(
    root: &str,
    base: &str,
    todo_lines: &[String],
) -> Result<String, String> {
    guard_history_operation(root)?;
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before rebasing.".into());
    }
    guard_history_obstructions(root, base, true, "Rebase", true)?;
    let directory = private_git_tempdir()?;
    let todo_path = directory.path().join("todo");
    let expected_path = directory.path().join("expected");
    let mut ids = Vec::new();
    for line in todo_lines {
        let mut fields = line.split_whitespace();
        let action = fields.next();
        let id = fields.next().unwrap_or("");
        if !matches!(action, Some("pick" | "squash" | "fixup" | "drop"))
            || !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || line.contains(['\r', '\n']) {
            return Err("Invalid rebase step.".into());
        }
        ids.push(id);
    }
    ids.sort_unstable();
    std::fs::write(&expected_path, ids.join("\n") + "\n").map_err(|e| e.to_string())?;
    std::fs::write(&todo_path, todo_lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    // Compare with Git's actual plan after it starts the rebase. Refuse to
    // discard new commits or replace instructions this editor cannot represent.
    let editor = r##"sh -c '
        set -eu
        while read -r action sha rest; do
            case "$action" in
                "" | "#"*) continue ;;
                pick) git rev-parse --verify "$sha^{commit}" ;;
                *) exit 1 ;;
            esac
        done < "$1" > "$GITSCYLLA_EXPECTED.actual"
        sort "$GITSCYLLA_EXPECTED.actual" > "$GITSCYLLA_EXPECTED.sorted"
        cmp -s "$GITSCYLLA_EXPECTED.sorted" "$GITSCYLLA_EXPECTED" || {
            echo "The rebase plan changed. Reopen the rebase editor." >&2
            exit 1
        }
        cat "$GITSCYLLA_TODO" > "$1"
    ' editor"##;
    let started = std::time::Instant::now();
    let out = git_command()
        .arg("-C")
        .arg(root)
        .args(["-c", "submodule.recurse=false", "-c", "core.quotepath=false", "-c", "core.editor=true", "-c", "rebase.abbreviateCommands=false", "-c", "core.commentChar=#", "rebase", "-i", "--no-update-refs", "--no-autostash", "--no-rebase-merges", "--", base])
        .env("GIT_SEQUENCE_EDITOR", editor)
        .env("GITSCYLLA_TODO", todo_path)
        .env("GITSCYLLA_EXPECTED", expected_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .output()
        .map_err(|e| e.to_string())?;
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

#[derive(Clone, Debug)]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
}

fn parse_worktrees(root: &str) -> Vec<Worktree> {
    let Ok((out, _)) = git_bytes(root, &["worktree", "list", "--porcelain", "-z"]) else {
        return vec![];
    };
    let mut entries = out.split(|&byte| byte == 0);
    let mut worktrees = Vec::new();
    while let Some(entry) = entries.next() {
        let Some(path) = entry.strip_prefix(b"worktree ") else { continue };
        let branch = entries.by_ref()
            .take_while(|entry| !entry.is_empty())
            .find_map(|entry| entry.strip_prefix(b"branch refs/heads/"))
            .and_then(|name| std::str::from_utf8(name).ok())
            .map(str::to_owned);
        if let Ok(path) = std::str::from_utf8(path) {
            worktrees.push(Worktree { path: path.to_owned(), branch });
        }
    }
    worktrees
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
    let Ok(out) = git_in_directory(root)
        .env("LC_ALL", "C")
        .args([
            "for-each-ref",
            "--format=%(refname:lstrip=2)\t%(upstream:track,nobracket)",
            "refs/heads",
        ])
        .output()
    else {
        return std::collections::HashMap::new();
    };
    if !out.status.success() {
        return std::collections::HashMap::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (branch, track) = line.split_once('\t')?;
            let counts = parse_track_counts(track)?;
            Some((branch.trim().to_string(), counts))
        })
        .collect()
}

pub fn branch_commit_ids(root: &str, branch: &str, limit: usize) -> Result<std::collections::HashSet<String>, String> {
    let count = format!("--max-count={limit}");
    let out = run(root, &["rev-list", &count, "--end-of-options", branch, "--"])?;
    Ok(out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

pub fn branch_exclusive_commit_ids(
    root: &str,
    branch: &str,
    limit: usize,
) -> Result<std::collections::HashSet<String>, String> {
    let count = format!("--max-count={limit}");
    let exclude = format!("--exclude={branch}");
    let out = run(
        root,
        &[
            "rev-list",
            &count,
            branch,
            "--not",
            &exclude,
            "--exclude=refs/stash",
            "--all",
            "--",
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
    let (out, _) = git_output(
        root,
        &[
            "diff",
            "--stat",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            &range,
            "--",
        ],
    )?;
    Ok(out)
}

/// Convert a Git remote URL (SSH or HTTPS) into a web repository URL (local string transform, no network).
pub fn remote_web_url(remote_url: &str) -> Option<String> {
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
        if host.is_empty() || path.is_empty() || host.contains('/') {
            return None;
        }
        format!("https://{host}/{}", path.trim_start_matches('/'))
    } else {
        return None;
    };
    if base.starts_with("https://") || base.starts_with("http://") {
        Some(base)
    } else {
        None
    }
}

/// Convert a Git remote URL (SSH or HTTPS) and commit SHA into a web commit URL (local string transform, no network).
pub fn commit_remote_url(remote_url: &str, sha: &str) -> Option<String> {
    let base = remote_web_url(remote_url)?;
    let segment = if base.contains("bitbucket.org") {
        "commits"
    } else if base.contains("gitlab.") {
        "-/commit"
    } else {
        "commit"
    };
    Some(format!("{base}/{segment}/{sha}"))
}

/// Convert a Git remote URL and branch name into a web branch URL (local string transform, no network).
pub fn branch_remote_url(remote_url: &str, branch: &str) -> Option<String> {
    let base = remote_web_url(remote_url)?;
    let branch = branch.trim().strip_prefix("refs/heads/").unwrap_or(branch.trim());
    if branch.is_empty() {
        return None;
    }
    let segment = if base.contains("bitbucket.org") {
        "src"
    } else if base.contains("gitlab.") {
        "-/tree"
    } else {
        "tree"
    };
    Some(format!("{base}/{segment}/{branch}"))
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
    run(root, &["remote", "get-url", "--", remote])
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn load_ignored_files(root: &str) -> Vec<String> {
    let Ok((out, _)) = git_bytes(root, &["status", "--porcelain=v1", "-z", "--ignored=matching", "--no-renames"]) else {
        return vec![];
    };
    out.split(|&byte| byte == 0)
        .filter_map(|entry| {
            let path = std::str::from_utf8(entry.strip_prefix(b"!! ")?).ok()?;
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
    let out = git_command_output(root, &["grep", "--no-color", "--no-column", "-z", "-n", "-I", "-i",
        "--max-count=5", "-F", "-e", q, "--"], None)?;
    if out.status.code() == Some(1) && out.stderr.is_empty() {
        return Ok(Vec::new());
    }
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim_end().to_owned());
    }
    let mut records = out.stdout.as_slice();
    let mut hits = Vec::new();
    while !records.is_empty() && hits.len() < 100 {
        let mut field = |delimiter| {
            let end = records.iter().position(|byte| *byte == delimiter)?;
            let value = &records[..end];
            records = &records[end + 1..];
            Some(value)
        };
        let path = field(0).ok_or("Missing filename in Git search result")?;
        let number = field(0).ok_or("Missing line number in Git search result")?;
        let snippet = field(b'\n').ok_or("Incomplete Git search result")?;
        if let Ok(path) = std::str::from_utf8(path) {
            let number = std::str::from_utf8(number).ok().and_then(|n| n.parse().ok())
                .ok_or("Invalid line number in Git search result")?;
            hits.push((path.to_owned(), number, String::from_utf8_lossy(snippet).trim().to_owned()));
        }
    }
    Ok(hits)
}

pub fn list_local_config(root: &str) -> Result<Vec<(String, String)>, String> {
    let (out, _) = git_output(root, &["config", "--local", "--null", "--list"])?;
    Ok(out
        .split_terminator('\0')
        .map(|record| {
            let (key, value) = record.split_once('\n').unwrap_or((record, ""));
            (key.to_owned(), value.to_owned())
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
    let Ok((out, _)) = git_bytes(root, &["ls-files", "--stage", "-z"]) else {
        return vec![];
    };
    let mut paths: Vec<_> = out
        .split(|&byte| byte == 0)
        .filter_map(|record| {
            let gitlink = record.strip_prefix(b"160000 ")?;
            let tab = gitlink.iter().position(|&byte| byte == b'\t')?;
            std::str::from_utf8(&gitlink[tab + 1..]).ok().map(str::to_owned)
        })
        .collect();
    paths.dedup();
    paths
}

// Desktop actions name the refs they intend to touch. Keep repository
// defaults from extending those actions to tags, submodules, or local refs.
fn network_command(path: &str, args: &[&str], config: &[&str]) -> Result<Command, String> {
    let mut cmd = git_in_directory(path);
    let operation = args.first().copied().unwrap_or("");
    let is_remote_prune = operation == "remote" && args.get(1) == Some(&"prune");
    if matches!(operation, "fetch" | "pull" | "push" | "clone" | "submodule") || is_remote_prune {
        // Git's credential prompt and failure diagnostics are parsed by the app.
        cmd.env("LC_ALL", "C");
    }

    if operation == "push" || is_remote_prune {
        let remote = args.iter().position(|arg| *arg == "--")
            .and_then(|index| args.get(index + 1)).copied()
            .ok_or(if is_remote_prune {
                "Choose a remote before pruning."
            } else {
                "Choose a remote before pushing."
            })?;
        let (remotes, _) = git_output(path, &["remote"])?;
        if !remotes.lines().any(|name| name == remote) {
            return Err(format!("The remote {remote} is no longer configured."));
        }
        if operation == "push" {
            cmd.args(["-c", &format!("remote.{remote}.mirror=false")]);
        }
    }
    if matches!(operation, "fetch" | "pull") {
        let remotes = git_output(path, &["remote"])?.0;
        let explicit_remote = args.iter().position(|arg| *arg == "--")
            .and_then(|index| args.get(index + 1)).copied();
        if let Some(remote) = explicit_remote {
            if !remotes.lines().any(|name| name == remote) {
                return Err(format!("The remote {remote} is no longer configured."));
            }
        }
        let branch_remote = if operation == "pull" && explicit_remote.is_none() {
            current_branch(path).and_then(|branch| {
                git_output(path, &["config", "--get", &format!("branch.{branch}.remote")])
                    .ok().map(|(remote, _)| remote.trim_end_matches('\n').to_owned())
            })
        } else {
            None
        };
        let selected_remote = explicit_remote.or(branch_remote.as_deref());
        for remote in remotes.lines().filter(|remote| selected_remote.is_none_or(|name| name == *remote)) {
            // Fetch normally updates remote-tracking refs. A mirror or a
            // custom refspec can force-update or prune local branches and tags.
            if !args.contains(&"--refmap=") {
                let mappings = fetch_refspecs(path, &format!("remote.{remote}.fetch"))?;
                for refspec in mappings.split_terminator('\0').filter(|spec| !spec.starts_with('^')) {
                    if let Some((_, destination)) = refspec.split_once(':') {
                        if !destination.is_empty() && !destination.starts_with("refs/remotes/") {
                            return Err(format!("The fetch mapping for {remote} can modify {destination} outside the remote-tracking refs."));
                        }
                    }
                }
            }
            cmd.args(["-c", &format!("remote.{remote}.pruneTags=false")]);
        }
        cmd.args(["-c", "fetch.pruneTags=false"]);
    }
    if operation == "pull" {
        guard_history_operation(path)?;
        cmd.args(["-c", "rebase.updateRefs=false"]);
    }

    cmd.args(config);
    if operation == "submodule" {
        cmd.arg("--literal-pathspecs");
    }
    if let Some((operation, rest)) = args.split_first() {
        cmd.arg(operation);
        match *operation {
            "push" => { cmd.args(["--no-follow-tags", "--recurse-submodules=no"]); }
            "pull" => { cmd.args(["--no-autostash", "--no-recurse-submodules"]); }
            "fetch" => { cmd.arg("--no-recurse-submodules"); }
            _ => {}
        }
        cmd.args(rest);
    }
    Ok(cmd)
}

pub fn run_network_action(path: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = network_command(path, args, &[])?;
    network_output(path, args, &mut cmd)
}

pub fn guard_staging_conflicts(root: &str, paths: &[&str]) -> Result<(), String> {
    let mut args = vec!["--literal-pathspecs", "ls-files", "--unmerged", "-z", "--"];
    args.extend_from_slice(paths);
    let (entries, _) = git_bytes(root, &args)?;
    if !entries.is_empty() {
        return Err("Resolve the affected files in Conflicted Files before staging or unstaging.".into());
    }
    Ok(())
}

pub fn run(path: &str, args: &[&str]) -> Result<String, String> {
    let out = git_output(path, args)?;
    Ok(if out.0.trim().is_empty() {
        out.1
    } else {
        out.0
    })
}

#[cfg(test)]
fn show_file(root: &str, revision: &str, path: &str) -> Result<String, String> {
    show_file_bytes(root, revision, path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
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
    git_bytes(root, &["cat-file", "blob", "--", &spec]).map(|(stdout, _)| stdout)
}

pub fn object_size(root: &str, revision: &str, path: &str) -> Option<u64> {
    let spec = format!("{revision}:{path}");
    let (stdout, _) = git_output(root, &["cat-file", "-s", "--", &spec]).ok()?;
    stdout.trim().parse::<u64>().ok()
}

/// Computes a fast, silent local fingerprint of a Git repository's working tree,
/// index, HEAD, refs, stashes, pending operations, and (optionally) currently open file.
/// Does not perform any network I/O and does not log to the live Git Console.
pub fn repo_fingerprint(root: &str, open_file: Option<&str>) -> Option<String> {
    let run_silent = |args: &[&str]| -> Option<String> {
        let mut cmd = git_command();
        cmd.current_dir(root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "core.quotepath=false"])
            .args(args);
        let out = cmd.output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    // A missing worktree must never be mistaken for its containing repository.
    let top = run_silent(&["rev-parse", "--show-toplevel"])?;
    if Path::new(root).canonicalize().ok()? != Path::new(top.strip_suffix('\n')?).canonicalize().ok()? {
        return None;
    }
    let status = run_silent(&["status", "--porcelain=v1", "-z", "-uall", "--no-renames", "--ignore-submodules=none", "--branch"])?;
    let refs = run_silent(&[
        "for-each-ref",
        "--format=%(refname):%(objectname)",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
        "refs/stash",
    ])
    .unwrap_or_default();
    let stash_ids = run_silent(&["stash", "list", "--format=%H"]).unwrap_or_default();
    let head = run_silent(&["rev-parse", "--verify", "HEAD"]).unwrap_or_else(|| "UNBORN".into());
    let git_dir = run_silent(&["rev-parse", "--git-dir"])
        .map(|s| {
            let p = std::path::PathBuf::from(s.strip_suffix('\n').unwrap_or(&s));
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
        "{}\x1e{}\x1e{}\x1e{}\x1e{}\x1e{}\x1e{}",
        head.trim(),
        ops,
        open_meta,
        status,
        refs,
        stash_ids,
        empty_dirs
    ))
}

fn stash_entries(root: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let (out, _) = git_output(root, &["stash", "list", "-z", "--no-color", "--format=%H%x09%gs"])?;
    out.split_terminator('\0')
        .enumerate()
        .map(|(index, record)| {
            record
                .split_once('\t')
                .map(|(id, subject)| {
                    let single_line = subject.lines().next().unwrap_or("").trim();
                    (format!("stash@{{{index}}}: {single_line}"), id.to_owned())
                })
                .ok_or_else(|| "Git returned an invalid stash entry.".to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|entries| entries.into_iter().unzip())
}

pub fn guard_stash_snapshot(root: &str, expected: &[String]) -> Result<(), String> {
    let (_, current) = stash_entries(root)?;
    if current != expected {
        return Err("The stash list changed. Review it and try the action again.".into());
    }
    Ok(())
}

pub fn stash_commit(root: &str, stash_ref: &str) -> Result<Commit, String> {
    let (stdout, _) = git_output(
        root,
        &[
            "show",
            "-s",
            "--no-color",
            "--no-notes",
            "--no-show-signature",
            "--date=format:%b %d, %Y at %H:%M",
            "--format=%H%x1f%P%x1f%D%x1f%s%x1f%an%x1f%ae%x1f%ar%x1f%ad%x1f%b%x1f%cn%x1f%cr",
            "--end-of-options",
            stash_ref,
            "--",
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
    let (stdout, _) = git_bytes(root, &[
        "stash", "show", "--no-color", "--no-ext-diff", "--no-textconv", "--include-untracked", "--name-status", "-z", stash_ref,
    ])?;
    let statuses = parse_name_status(&stdout);
    let mut paths: Vec<_> = statuses.keys().cloned().collect();
    paths.sort_unstable();
    Ok((paths, statuses))
}

pub fn stash_file_diff(
    root: &str,
    stash_ref: &str,
    path: &str,
    context_lines: usize,
    ignore_whitespace: bool,
) -> Result<String, String> {
    let unified = format!("--unified={context_lines}");
    let mut options = vec!["--no-ext-diff", "--no-textconv", "--no-color", &unified];
    if ignore_whitespace {
        options.push("--ignore-space-change");
    }
    // Stash show accepts a revision but no pathspec. Diff the stash trees directly.
    let base = format!("{stash_ref}^1");
    let mut args = vec!["--literal-pathspecs", "diff"];
    args.extend_from_slice(&options);
    args.extend([&base, stash_ref, "--", path]);
    let (mut diff, _) = git_output(root, &args)?;
    let untracked = format!("{stash_ref}^3");
    if git_bytes(root, &["rev-parse", "--verify", "--quiet", &untracked]).is_ok() {
        let mut args = vec!["--literal-pathspecs", "diff-tree", "--root", "--no-commit-id", "-r", "-p"];
        args.extend_from_slice(&options);
        args.extend([&untracked, "--", path]);
        diff.push_str(&git_output(root, &args)?.0);
    }
    Ok(diff)
}

pub fn diff_paths_and_statuses(
    root: &str,
    base: &str,
    head: &str,
) -> Result<(Vec<String>, std::collections::HashMap<String, char>), String> {
    let (stdout, _) = git_bytes(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--name-status",
            "-z",
            "--end-of-options",
            base,
            head,
            "--",
        ],
    )?;
    let statuses = parse_name_status(&stdout);
    let mut paths: Vec<_> = statuses.keys().cloned().collect();
    paths.sort_unstable();
    Ok((paths, statuses))
}

pub fn commit_file_statuses(
    root: &str,
    revision: &str,
) -> Result<std::collections::HashMap<String, char>, String> {
    let (stdout, _) = git_bytes(
        root,
        &[
            "show",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--format=",
            "--diff-merges=first-parent",
            "--name-status",
            "-z",
            "--end-of-options",
            revision,
            "--",
        ],
    )?;
    Ok(parse_name_status(&stdout))
}

fn parse_name_status(raw: &[u8]) -> std::collections::HashMap<String, char> {
    let mut map = std::collections::HashMap::new();
    let mut entries = raw.split(|&byte| byte == 0);
    while let Some(status) = entries.next().and_then(|entry| entry.first()) {
        if matches!(status, b'R' | b'C') {
            entries.next();
        }
        if let Some(path) = entries.next().and_then(|entry| std::str::from_utf8(entry).ok()) {
            map.insert(path.to_owned(), *status as char);
        }
    }
    map
}

fn parse_numstat(raw: &[u8]) -> std::collections::HashMap<String, (usize, usize)> {
    let mut map = std::collections::HashMap::new();
    let mut entries = raw.split(|&byte| byte == 0);
    while let Some(entry) = entries.next() {
        let mut fields = entry.splitn(3, |&byte| byte == b'\t');
        let (Some(added), Some(deleted), Some(mut path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            break;
        };
        if path.is_empty() {
            // Rename and copy records store the old and new names after the counts.
            entries.next();
            let Some(destination) = entries.next() else { break };
            path = destination;
        }
        let count = |raw| std::str::from_utf8(raw).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
        if let Ok(path) = std::str::from_utf8(path) {
            map.insert(path.to_owned(), (count(added), count(deleted)));
        }
    }
    map
}

pub fn commit_file_numstat(
    root: &str,
    revision: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let (stdout, _) = git_bytes(root, &[
        "show", "--format=", "--diff-merges=first-parent", "--numstat", "-z", revision, "--",
    ])?;
    Ok(parse_numstat(&stdout))
}

pub fn diff_file_numstat(
    root: &str,
    base: &str,
    head: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let (stdout, _) = git_bytes(root, &["diff", "--numstat", "-z", base, head, "--"])?;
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
    let (stdout, _) = git_bytes(root, &args)?;
    let mut paths: Vec<_> = stdout
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|path| std::str::from_utf8(path).ok().map(str::to_owned))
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
            "--no-color",
            "--follow",
            "--date-order",
            "--date=format:%d/%m/%Y",
            "--format=%H%x1f%h%x1f%ad%x1f%an%x1f%s",
            "--end-of-options",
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
    let (resolved, _) = git_output(
        root,
        &["rev-parse", "--verify", "--end-of-options", &format!("{revision}^{{commit}}")],
    )?;
    let (stdout, _) = git_output(
        root,
        &[
            "--literal-pathspecs",
            "blame",
            "--line-porcelain",
            resolved.trim_end(),
            "--",
            path,
        ],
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
        if arg.is_empty() || !arg.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte)) {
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
                .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"'))
                .unwrap_or(rest.len());
            let url = rest[..end].trim_end_matches(['.', ':', ';']);
            if !url.is_empty() {
                return Some(url.to_string());
            }
        }
    }
    None
}

fn http_credential_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

pub fn run_with_credentials(
    path: &str,
    args: &[&str],
    username: &str,
    password: &str,
    save_to_keychain: bool,
    url: &str,
) -> Result<String, String> {
    if [username, password].iter().any(|field| field.contains(['\r', '\n', '\0'])) {
        return Err("Invalid line break or null character in Git credentials.".into());
    }
    let origin = http_credential_origin(url)
        .ok_or("Git did not identify the HTTP server requesting credentials.")?;
    let directory = private_git_tempdir()?;
    let script_path = directory.path().join("askpass");
    let script = r#"#!/bin/sh
case "$1" in
  "Username for '"*) kind=user ;;
  "Password for '"*) kind=pass ;;
  *) exit 1 ;;
esac
url=${1#*\'}
url=${url%%\'*}
case "$url" in
  http://*|https://*) ;;
  *) exit 1 ;;
esac
scheme=${url%%://*}
authority=${url#*://}
authority=${authority%%[/?#]*}
host=${authority##*@}
[ "$scheme://$host" = "$GITSCYLLA_ORIGIN" ] || exit 1
case "$kind" in
  user) printf '%s\n' "$GITSCYLLA_USER" ;;
  pass) printf '%s\n' "$GITSCYLLA_PASS" ;;
esac
"#;
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }

    // Limit storage on the explicit retry to the helper the user selected.
    let mut config = vec!["-c", "credential.helper="];
    if save_to_keychain {
        config.extend(["-c", "credential.helper=osxkeychain"]);
    }
    let mut cmd = network_command(path, args, &config)?;
    cmd.env("GIT_ASKPASS", &script_path)
        .env("GITSCYLLA_ORIGIN", origin)
        .env("GITSCYLLA_USER", username)
        .env("GITSCYLLA_PASS", password);
    network_output(path, args, &mut cmd)
}

fn network_output(path: &str, args: &[&str], cmd: &mut Command) -> Result<String, String> {
    let started = std::time::Instant::now();
    let out = cmd.output().map_err(|e| e.to_string());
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
        Err(git_failure(o.status, &out, &err))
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
        Err(git_failure(o.status, &out, &err))
    }
}

fn git_failure(status: std::process::ExitStatus, stdout: &str, stderr: &str) -> String {
    let output = [stderr.trim_end(), stdout.trim_end()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if output.is_empty() {
        format!("Git exited with {status}")
    } else {
        output
    }
}

fn git_in_directory(path: &str) -> Command {
    let mut cmd = git_command();
    cmd.arg("-C")
        .arg(path)
        .args(["-c", "core.quotepath=false", "-c", "submodule.recurse=false"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env_remove("VISUAL")
        .env_remove("EDITOR");
    let selected_key = SELECTED_SSH_KEY
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    if !selected_key.is_empty()
        || (std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none())
    {
        cmd.env("GIT_SSH_COMMAND", build_ssh_command(&selected_key));
    }
    cmd
}

fn git_command_output(
    path: &str,
    args: &[impl AsRef<OsStr>],
    index: Option<&Path>,
) -> Result<std::process::Output, String> {
    let mut cmd = git_in_directory(path);
    cmd.args(args);
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index).env("GIT_OPTIONAL_LOCKS", "0");
        if args.first().is_some_and(|arg| arg.as_ref() == "diff") {
            // Match Git's rename-limit diagnostic independently of the user's locale.
            cmd.env("LC_ALL", "C");
        }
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
        "-z",
        "--no-color",
        "--decorate=short",
        "--no-show-signature",
        "--no-notes",
        "--no-patch",
        "--no-graph",
        "--topo-order",
        "--date=format:%b %d, %Y at %H:%M",
        &count,
        "--format=%H%x00%P%x00%D%x00%s%x00%an%x00%ae%x00%ar%x00%ad%x00%cn%x00%cr%x00%G?%x00%GS%x00%b",
    ];
    if run(root, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        args.push("HEAD");
    }
    args.push("--");
    let (log, _) = git_output(root, &args)?;
    let fields: Vec<_> = log.split_terminator('\0').collect();
    if fields.len() % 13 != 0 {
        return Err("Git returned an incomplete history record.".into());
    }
    let mut commits: Vec<_> = fields.chunks_exact(13)
        .filter_map(|record| {
            let mut fields = record.iter().copied();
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

fn parse_worktree_status(status: &[u8]) -> (Vec<File>, usize, usize) {
    let mut entries = status.split(|byte| *byte == 0);
    let mut files = vec![];
    let mut non_utf8_changes = 0;
    let mut non_utf8_conflicts = 0;
    while let Some(entry) = entries.next() {
        let [index, work, b' ', path @ ..] = entry else {
            continue;
        };
        if matches!(index, b'R' | b'C') || matches!(work, b'R' | b'C') {
            entries.next();
        }
        // A lossy filename could select a different file with a similar name.
        if let Ok(path) = std::str::from_utf8(path) {
            files.push(File {
                path: path.into(),
                index: *index as char,
                work: *work as char,
            });
        } else {
            non_utf8_changes += 1;
            non_utf8_conflicts += usize::from(File::unmerged_status(*index, *work));
        }
    }
    (files, non_utf8_changes, non_utf8_conflicts)
}

fn merge_unmerged_index_entries(
    unmerged: &[u8],
    files: &mut Vec<File>,
    non_utf8_changes: &mut usize,
    non_utf8_conflicts: &mut usize,
) {
    let mut seen_non_utf8: std::collections::HashSet<&[u8]> = std::collections::HashSet::new();
    for entry in unmerged.split(|&byte| byte == 0) {
        let Some(tab) = entry.iter().position(|&byte| byte == b'\t') else {
            continue;
        };
        let raw_path = &entry[tab + 1..];
        if raw_path.is_empty() {
            continue;
        }
        if let Ok(path) = std::str::from_utf8(raw_path) {
            if let Some(existing) = files.iter_mut().find(|f| f.path == path) {
                if !existing.is_conflicted() {
                    existing.index = 'U';
                    existing.work = 'U';
                }
            } else {
                files.push(File {
                    path: path.into(),
                    index: 'U',
                    work: 'U',
                });
            }
        } else {
            seen_non_utf8.insert(raw_path);
        }
    }
    if seen_non_utf8.len() > *non_utf8_conflicts {
        let extra = seen_non_utf8.len() - *non_utf8_conflicts;
        *non_utf8_conflicts += extra;
        *non_utf8_changes = (*non_utf8_changes).max(*non_utf8_conflicts);
    }
}

pub fn load_with_history(path: &str, limit: usize) -> Result<Repo, String> {
    let root = worktree_root(path)?;
    let branch = current_branch(&root).unwrap_or_else(|| "Detached HEAD".into());
    let (commits, has_more_commits) = history(&root, limit)?;
    // File actions use a single literal path. Show both sides of a rename
    // so the staged deletion can be reviewed and unstaged independently.
    let (status, _) = git_bytes(&root, &["status", "--porcelain=v1", "-z", "-uall", "--no-renames", "--ignore-submodules=none"])?;
    let (mut files, mut non_utf8_changes, mut non_utf8_conflicts) = parse_worktree_status(&status);
    // Cross-check the index directly so unmerged entries (e.g. skip-worktree or
    // sparse-checkout conflicts) can never leak into Unstaged or Staged Files.
    if let Ok((unmerged, _)) = git_bytes(&root, &["ls-files", "--unmerged", "-z"]) {
        merge_unmerged_index_entries(
            &unmerged,
            &mut files,
            &mut non_utf8_changes,
            &mut non_utf8_conflicts,
        );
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
    let lines = |args: &[&str]| -> Result<Vec<String>, String> {
        let (stdout, _) = git_bytes(&root, args)?;
        Ok(stdout.split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| std::str::from_utf8(line).ok().map(str::to_owned))
            .collect())
    };
    let (stashes, stash_ids) = stash_entries(&root)?;
    Ok(Repo {
        pending_operation: pending_operation(&root),
        has_head: run(&root, &["rev-parse", "--verify", "HEAD"]).is_ok(),
        branch,
        commits,
        has_more_commits,
        files,
        non_utf8_changes,
        non_utf8_conflicts,
        branches: lines(&["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"])?,
        remote_branches: lines(&["for-each-ref", "--format=%(refname:lstrip=2)%09%(symref)", "refs/remotes"])?
            .into_iter()
            .filter_map(|entry| entry.strip_suffix('\t').map(str::to_owned))
            .filter(|branch| branch.contains('/'))
            .collect(),
        ahead_behind: load_ahead_behind(&root),
        remotes: lines(&["remote", "-v"])?,
        tags: lines(&["for-each-ref", "--format=%(refname:lstrip=2)", "refs/tags"])?,
        stashes,
        stash_ids,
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
    fn unmerged_statuses_are_excluded_from_both_staging_lists() {
        let (files, hidden, hidden_conflicts) =
            parse_worktree_status(b"DD dd\0AU au\0UD ud\0UA ua\0DU du\0AA aa\0UU uu\0UU \xff\0MM both\0A  staged\0 M unstaged\0?? new\0");
        assert_eq!((hidden, hidden_conflicts), (1, 1));
        assert_eq!(files.iter().filter(|file| file.is_conflicted()).count(), 7);
        assert_eq!(
            files.iter().filter(|file| file.is_staged()).map(|file| file.path.as_str()).collect::<Vec<_>>(),
            ["both", "staged"]
        );
        assert_eq!(
            files.iter().filter(|file| file.is_unstaged()).map(|file| file.path.as_str()).collect::<Vec<_>>(),
            ["both", "unstaged", "new"]
        );
    }

    #[test]
    fn unmerged_index_entries_override_staged_and_unstaged_status() {
        let mut files = vec![
            File { path: "hidden_conflict.txt".into(), index: 'M', work: ' ' },
            File { path: "normal.txt".into(), index: ' ', work: 'M' },
        ];
        let mut non_utf8_changes = 0;
        let mut non_utf8_conflicts = 0;
        let unmerged = b"100644 deadbeef 1\thidden_conflict.txt\0100644 deadbeef 2\thidden_conflict.txt\0100644 deadbeef 3\tomitted_conflict.txt\0100644 deadbeef 1\t\xff\0100644 deadbeef 2\t\xff\0";
        merge_unmerged_index_entries(unmerged, &mut files, &mut non_utf8_changes, &mut non_utf8_conflicts);
        assert_eq!((non_utf8_changes, non_utf8_conflicts), (1, 1));
        assert_eq!(
            files.iter().filter(|f| f.is_conflicted()).map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["hidden_conflict.txt", "omitted_conflict.txt"]
        );
        assert!(files.iter().filter(|f| f.is_staged()).next().is_none());
        assert_eq!(
            files.iter().filter(|f| f.is_unstaged()).map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["normal.txt"]
        );
    }

    #[test]
    fn guards_folder_patch_and_discard_against_conflicts() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_str().unwrap();
        std::fs::create_dir_all(repo.path().join("dir")).unwrap();
        let path = "dir/conflict.txt";
        let file = repo.path().join(path);
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.org"]).unwrap();
        let commit = |content: &str| {
            std::fs::write(&file, content).unwrap();
            run(root, &["add", "-A"]).unwrap();
            run(root, &["commit", "-m", content]).unwrap();
        };
        commit("base\n");
        run(root, &["switch", "-c", "other"]).unwrap();
        commit("other\n");
        run(root, &["switch", "main"]).unwrap();
        commit("main\n");
        assert!(run(root, &["merge", "other"]).is_err());
        assert!(guard_staging_conflicts(root, &["dir"]).is_err());
        assert!(guard_staging_conflicts(root, &["dir/"]).is_err());
        assert!(discard_file(root, path, false).is_err());
        let patch = format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,1 +1,1 @@\n-main\n+other\n");
        assert!(apply_hunk(root, &patch, 0, false).is_err());
        assert!(discard_hunk(root, &patch, 0).is_err());
        assert!(stage_line(root, &patch, 4).is_err());
        assert!(unstage_line(root, &patch, 4).is_err());
        assert!(discard_line(root, &patch, 4).is_err());
        let loaded = load_with_history(root, 10).unwrap();
        assert!(loaded.has_conflicts());
        assert!(!loaded.files.iter().any(File::is_staged));
        assert!(!loaded.files.iter().any(File::is_unstaged));
        assert!(run_operation_control(root, PendingOperation::Merge, "--continue").is_err());
        assert!(run_operation_control(root, PendingOperation::Merge, "--evil").is_err());
        let head = head_sha(root).unwrap();
        assert!(run_history_action(root, &["revert", "--no-edit", &head]).is_err());
        assert!(wip_patch(root).is_err());
        resolve_conflict_side(root, path, true).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "other\n");
        let resolved = load_with_history(root, 10).unwrap();
        assert!(!resolved.has_conflicts());
        assert!(resolved.files.iter().any(|f| f.path == path && f.is_staged()));
        let patch_bytes = wip_patch(root).unwrap();
        assert!(String::from_utf8_lossy(&patch_bytes).contains("+other"));
    }

    #[test]
    fn resolve_conflict_side_handles_delete_modify_conflicts() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_str().unwrap();
        let path = "deleted_side.txt";
        let file = repo.path().join(path);
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.org"]).unwrap();
        std::fs::write(&file, "base\n").unwrap();
        run(root, &["add", "-A"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();
        run(root, &["switch", "-c", "other"]).unwrap();
        run(root, &["rm", "--", path]).unwrap();
        run(root, &["commit", "-m", "delete"]).unwrap();
        run(root, &["switch", "main"]).unwrap();
        std::fs::write(&file, "edited on main\n").unwrap();
        run(root, &["add", "-A"]).unwrap();
        run(root, &["commit", "-m", "edit"]).unwrap();
        assert!(run(root, &["merge", "other"]).is_err());
        resolve_conflict_side(root, path, true).unwrap();
        assert!(!file.exists());
        assert!(!load_with_history(root, 10).unwrap().has_conflicts());
        assert_eq!(
            remote_web_url("git@github.com:org/repo.git").as_deref(),
            Some("https://github.com/org/repo")
        );
        assert_eq!(
            remote_web_url("https://user@gitlab.example.com/team/app.git/").as_deref(),
            Some("https://gitlab.example.com/team/app")
        );
        assert_eq!(remote_web_url("/local/bare/repo.git"), None);
        assert_eq!(
            branch_remote_url("git@github.com:org/repo.git", "refs/heads/main").as_deref(),
            Some("https://github.com/org/repo/tree/main")
        );
        assert_eq!(
            branch_remote_url("https://gitlab.com/org/repo.git", "feature/x").as_deref(),
            Some("https://gitlab.com/org/repo/-/tree/feature/x")
        );
        std::fs::write(repo.path().join("note.txt"), "draft\n").unwrap();
        run(root, &["stash", "push", "--include-untracked", "-m", "first line\nsecond line"]).unwrap();
        let loaded_with_stash = load_with_history(root, 10).unwrap();
        assert_eq!(loaded_with_stash.stashes.len(), 1);
        assert!(loaded_with_stash.stashes[0].contains("first line"));
        assert!(!loaded_with_stash.stashes[0].contains('\n'));
    }

    #[test]
    fn protects_conflicts_and_handles_literal_search_paths() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_str().unwrap();
        let path = "a:b\n[c]";
        let file = repo.path().join(path);
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.org"]).unwrap();
        let commit = |content: &str| {
            std::fs::write(&file, content).unwrap();
            run(root, &["add", "-A"]).unwrap();
            run(root, &["commit", "-m", content]).unwrap();
        };
        commit("base");
        run(root, &["switch", "-c", "other"]).unwrap();
        commit("other");
        run(root, &["switch", "main"]).unwrap();
        commit("-main");
        assert_eq!(grep_files(root, "-main").unwrap(), [(path.to_string(), 1, "-main".to_string())]);
        assert!(run(root, &["merge", "other"]).is_err());
        assert!(guard_staging_conflicts(root, &[]).is_err());
        assert!(guard_staging_conflicts(root, &["."]).is_err());
        assert!(guard_staging_conflicts(root, &[path]).is_err());
        assert!(guard_staging_conflicts(root, &["unrelated"]).is_ok());
        let mut edit = ConflictEdit::open(root, path.to_owned()).unwrap();
        std::fs::write(repo.path().join(".gitattributes"), "* conflict-marker-size=10\n").unwrap();
        for markers in ["<<<<<<<\nleft\n=======\nright\n>>>>>>>", "<<<<<<<<<< HEAD\nleft\n==========\nright\n>>>>>>>>>> other"] {
            edit.text = markers.into();
            assert_eq!(edit.save(root).unwrap_err(), "Conflict markers remain in the result");
        }
        edit.text = "resolved".into();
        std::fs::write(&file, "changed elsewhere").unwrap();
        assert!(edit.save(root).is_err());
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(outside.path(), &file).unwrap();
        assert!(edit.save(root).is_err());
        assert!(ConflictEdit::open(root, path.to_owned()).is_err());
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, &edit.original).unwrap();
        edit.save(root).unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "resolved");
    }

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
            let start = || {
                let args = [operation.command(), "--", target];
                if operation == PendingOperation::Revert {
                    run(root, &args)
                } else {
                    run_history_action(root, &args)
                }
            };
            for flag in ["--abort", "--skip"]
                .into_iter()
                .filter(|flag| *flag != "--skip" || operation.can_skip())
            {
                assert!(start().is_err());
                assert_eq!(load(root).unwrap().pending_operation, Some(operation));
                assert!(run_history_action(root, &["merge", "--", target]).is_err());
                let wrong = if operation == PendingOperation::Merge { PendingOperation::Rebase } else { PendingOperation::Merge };
                assert!(run_operation_control(root, wrong, "--abort").is_err());
                run_operation_control(root, operation, flag).unwrap();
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
            assert!(start().is_err());
            let repo = load(root).unwrap();
            assert_eq!(
                repo.pending_operation.unwrap().command(),
                operation.command()
            );
            assert!(repo.files.iter().any(File::is_conflicted));
            std::fs::write(dir.join("example"), "resolved").unwrap();
            git(&["add", "example"]);
            assert!(!load(root).unwrap().files.iter().any(File::is_conflicted));
            run_operation_control(root, operation, "--continue").unwrap();
            assert!(load(root).unwrap().pending_operation.is_none());
            assert_eq!(git(&["show", "HEAD:example"]), "resolved");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn history_actions_preserve_local_files_and_apply_the_selected_mode() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let git = |args: &[&str]| run(root, args).unwrap();
        let local = dir.path().join("local.cfg");
        git(&["init", "-b", "main"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(dir.path().join(".gitignore"), "local.cfg\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["commit", "-m", "base"]);
        let base = head_sha(root).unwrap();
        git(&["switch", "-c", "topic"]);
        std::fs::write(&local, "committed").unwrap();
        git(&["add", "-f", "local.cfg"]);
        git(&["commit", "-m", "topic"]);
        let topic = head_sha(root).unwrap();
        git(&["switch", "main"]);
        std::fs::write(&local, "local").unwrap();
        for args in [
            &["merge", "--ff-only", "--", "topic"][..],
            &["merge", "--no-ff", "--no-edit", "--", "topic"][..],
            &["cherry-pick", "--", "topic"][..],
            &["rebase", "--no-autostash", "--no-update-refs", "--", "topic"][..],
        ] {
            assert!(run_history_action(root, args).is_err(), "{args:?}");
            assert_eq!(std::fs::read_to_string(&local).unwrap(), "local");
            assert_eq!(head_sha(root).as_deref(), Some(base.as_str()));
        }

        std::fs::remove_file(&local).unwrap();
        run_history_action(root, &["cherry-pick", "--no-commit", "--", "topic"]).unwrap();
        assert_eq!(head_sha(root).as_deref(), Some(base.as_str()));
        assert_eq!(git(&["show", ":local.cfg"]), "committed");
        git(&["reset", "--hard", "HEAD"]);

        std::fs::write(dir.path().join(".gitignore"), "dirty").unwrap();
        assert!(run_history_action(root, &["merge", "--no-ff", "--no-edit", "--", "topic"]).is_err());
        assert_eq!(std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(), "dirty");
        git(&["restore", ".gitignore"]);
        run_history_action(root, &["merge", "--squash", "--", "topic"]).unwrap();
        assert_eq!(head_sha(root).as_deref(), Some(base.as_str()));
        assert_eq!(git(&["show", ":local.cfg"]), "committed");
        git(&["reset", "--hard", "HEAD"]);

        run_history_action(root, &["merge", "--ff-only", "--", "topic"]).unwrap();
        assert_eq!(head_sha(root).as_deref(), Some(topic.as_str()));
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
        assert_eq!(r.files.len(), 2);
        assert_eq!(r.files[0].path, "a file.txt");
        assert_eq!(r.files[0].index, 'A');
        assert_eq!(r.files[1].path, "renamed.txt");
        assert_eq!(r.files[1].index, 'D');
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
    if diff.contains('\u{fffd}') {
        return Err("This patch may contain text that Git returned outside UTF-8".into());
    }
    let lines: Vec<_> = diff.split_terminator('\n').collect();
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
    hunks.sort_unstable();
    let header = lines
        .iter()
        .position(|l| l.starts_with("@@ "))
        .unwrap_or(0);
    if lines.iter().filter(|line| line.starts_with("diff --git ")).count() != 1
        || lines[..header].iter().any(|line| {
            ["old mode ", "new mode ", "rename from ", "copy from "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
    {
        return Err("Apply this change as a whole file.".into());
    }
    let mut patch = lines[..header].join("\n");
    patch.push('\n');
    let anchor_field = if reverse { 2 } else { 1 };
    let anchor_prefix = if reverse { '+' } else { '-' };
    let mut offset = 0_isize;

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
            .ok_or("Invalid hunk")?
            .parse::<isize>()
            .map_err(|_| "Invalid hunk start")?;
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
        let (source_count, target_count) = if reverse { (after, before) } else { (before, after) };
        let target = base + offset + isize::from(source_count == 0) - isize::from(target_count == 0);
        let (old, new) = if reverse { (target, base) } else { (base, target) };
        patch.push_str(&format!("@@ -{old},{before} +{new},{after} @@\n{body}"));
        offset += target_count - source_count;
    }
    // Git checks the whole patch before changing the index or working tree.
    apply_patch(root, &patch, cached, reverse)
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

fn patch_target_paths(patch: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in patch.lines() {
        let raw = if let Some(rest) = line.strip_prefix("+++ ") {
            rest.split('\t').next().unwrap_or("")
        } else if let Some(rest) = line.strip_prefix("--- ") {
            rest.split('\t').next().unwrap_or("")
        } else {
            continue;
        };
        if raw == "/dev/null" || raw.is_empty() {
            continue;
        }
        let cleaned = raw
            .strip_prefix("a/")
            .or_else(|| raw.strip_prefix("b/"))
            .unwrap_or(raw);
        if !cleaned.is_empty() && !paths.iter().any(|p| p == cleaned) {
            paths.push(cleaned.to_owned());
        }
    }
    paths
}

fn apply_patch(root: &str, patch: &str, cached: bool, reverse: bool) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before applying changes.".into());
    }
    let targets = patch_target_paths(patch);
    let target_refs: Vec<&str> = targets.iter().map(String::as_str).collect();
    guard_staging_conflicts(root, &target_refs)?;
    let mut options = vec!["apply", "--unidiff-zero", "--recount", "--whitespace=nowarn"];
    if cached {
        options.push("--cached");
    }
    if reverse {
        options.push("--reverse");
    }
    options.push("-");
    let started = std::time::Instant::now();
    use std::io::{Seek, SeekFrom};
    let mut input = tempfile::tempfile().map_err(|e| e.to_string())?;
    input.write_all(patch.as_bytes()).map_err(|e| e.to_string())?;
    input.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let out = git_in_directory(root)
        .args(["-c", "apply.ignoreWhitespace=no"])
        .args(&options)
        .stdin(Stdio::from(input))
        .output()
        .map_err(|e| e.to_string())?;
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
        Err(git_failure(out.status, &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr)))
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn stages_multiple_hunks_together_and_preserves_crlf() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_str().unwrap();
        let file = directory.path().join("file.txt");
        run(root, &["init"]).unwrap();
        run(root, &["config", "core.autocrlf", "false"]).unwrap();
        let base = (1..=30).map(|n| format!("{n}\r\n")).collect::<String>();
        std::fs::write(&file, &base).unwrap();
        run(root, &["add", "--", "file.txt"]).unwrap();
        let edited = format!("first\r\n{base}").replace("30\r\n", "last\r\n");
        std::fs::write(&file, &edited).unwrap();
        let diff = run(root, &["diff", "--", "file.txt"]).unwrap();
        let selected: Vec<_> = diff.lines().enumerate()
            .filter_map(|(i, line)| matches!(line, "+first" | "+last").then_some(i))
            .collect();
        assert_eq!(selected.len(), 2);
        let invalid = diff.replace(" 29\r\n", " missing context\r\n");
        assert_ne!(invalid, diff);
        assert!(stage_lines(root, &invalid, &selected).is_err());
        assert_eq!(show_file(root, "", "file.txt").unwrap(), base);

        stage_lines(root, &diff, &selected).unwrap();
        let expected = format!("first\r\n{base}last\r\n");
        assert_eq!(show_file(root, "", "file.txt").unwrap(), expected);
    }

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
        assert!(run(root, &["branch", "--set-upstream-to=origin/main", "--", "main"]).is_err());
        assert!(branch_upstream(root, "main").is_none());
        assert!(run(root, &["show-ref", "--verify", "refs/remotes/origin/main"]).is_err());
        run(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
        run(root, &["branch", "--set-upstream-to=origin/main", "--", "main"]).unwrap();
        assert_eq!(
            branch_upstream(root, "main"),
            Some(("origin".to_string(), "main".to_string()))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn branch_upstream_uses_first_merge_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "initial",
        ]).unwrap();
        run(root, &["remote", "add", "origin", "https://example.invalid/repo.git"]).unwrap();
        for target in ["primary", "secondary"] {
            run(root, &["update-ref", &format!("refs/remotes/origin/{target}"), "HEAD"]).unwrap();
            run(root, &["config", "--add", "branch.main.merge", &format!("refs/heads/{target}")]).unwrap();
        }
        run(root, &["config", "branch.main.remote", "origin"]).unwrap();

        let (remote, branch) = branch_upstream(root, "main").unwrap();
        let upstream = run(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap();
        assert_eq!(upstream.trim(), "refs/remotes/origin/primary");
        assert_eq!(format!("refs/remotes/{remote}/{branch}"), upstream.trim());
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
    fn network_actions_keep_push_and_pruning_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let bare = dir.path().join("remote.git");
        let work = dir.path().join("work");
        let bare = bare.to_str().unwrap();
        let work = work.to_str().unwrap();
        run(root, &["init", "--bare", "-b", "main", bare]).unwrap();
        run_network_action(root, &["clone", "--", bare, work]).unwrap();
        run(work, &["config", "user.name", "Test"]).unwrap();
        run(work, &["config", "user.email", "test@example.com"]).unwrap();
        run(work, &["commit", "--allow-empty", "-m", "Initial"]).unwrap();
        run(work, &["tag", "-a", "local", "-m", "Local release"]).unwrap();
        run(work, &["config", "push.followTags", "true"]).unwrap();
        run(work, &["config", "remote.origin.mirror", "true"]).unwrap();
        run_network_action(work, &["push", "--set-upstream", "--", "origin",
            "refs/heads/main:refs/heads/main"]).unwrap();
        assert!(head_of_ref(bare, "refs/heads/main").is_some());
        assert!(head_of_ref(bare, "refs/tags/local").is_none());

        run(work, &["config", "fetch.pruneTags", "true"]).unwrap();
        run(work, &["config", "remote.origin.pruneTags", "true"]).unwrap();
        run_network_action(work, &["fetch", "--all", "--prune"]).unwrap();
        assert!(head_of_ref(work, "refs/tags/local").is_some());
        run_network_action(work, &["pull", "--ff-only"]).unwrap();

        run(work, &["config", "--add", "remote.origin.fetch",
            "+refs/heads/*:refs/heads/*"]).unwrap();
        assert!(run_network_action(work, &["fetch", "--", "origin"])
            .unwrap_err().contains("outside the remote-tracking refs"));
        assert!(run_network_action(work, &["pull", "--ff-only"]).is_err());
    }

    #[test]
    fn remote_branch_actions_use_the_fetch_mapping_and_a_delete_lease() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let bare = dir.path().join("remote.git");
        let work = dir.path().join("work");
        let bare = bare.to_str().unwrap();
        let work = work.to_str().unwrap();
        run(root, &["init", "--bare", "-b", "main", bare]).unwrap();
        run(root, &["init", "-b", "main", work]).unwrap();
        run(work, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "Initial"]).unwrap();
        run(work, &["remote", "add", "team/origin", bare]).unwrap();
        run(work, &["config", "--replace-all", "remote.team/origin.fetch",
            "+refs/heads/releases/*:refs/remotes/builds/*"]).unwrap();
        let source = "refs/heads/releases/v1";
        run_network_action(work, &["push", "--", "team/origin", &format!("HEAD:{source}")]).unwrap();
        run_network_action(work, &["fetch", "--", "team/origin"]).unwrap();
        let (remote, branch) = remote_branch_target(work, "builds/v1").unwrap();
        assert_eq!(remote, "team/origin");
        assert_eq!(branch, source);
        let old_tip = head_of_ref(work, "refs/remotes/builds/v1").unwrap();
        run(work, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "New tip"]).unwrap();
        run_network_action(work, &["push", "--", &remote, &format!("HEAD:{source}")]).unwrap();
        let stale_lease = format!("--force-with-lease={source}:{old_tip}");
        assert!(run_network_action(work, &["push", &stale_lease, "--delete", "--", &remote, source]).is_err());
        let new_tip = head_sha(work).unwrap();
        assert_eq!(head_of_ref(bare, source).as_deref(), Some(new_tip.as_str()));
        let current_lease = format!("--force-with-lease={source}:{new_tip}");
        run_network_action(work, &["push", &current_lease, "--delete", "--", &remote, source]).unwrap();
        assert!(head_of_ref(bare, source).is_none());
    }

    #[test]
    fn exact_ref_lookup_and_discard_reject_stale_targets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let file = dir.path().join("note");
        std::fs::write(&file, "original").unwrap();
        run(root, &["add", "--", "note"]).unwrap();
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "Initial"]).unwrap();
        run(root, &["tag", "refs/heads/missing"]).unwrap();
        assert!(head_of_ref(root, "refs/heads/missing").is_none());
        assert!(head_of_ref(root, "refs/tags/refs/heads/missing").is_some());

        std::fs::write(&file, "first edit").unwrap();
        let snapshot = DiscardFileSnapshot::read(root, "note").unwrap();
        std::fs::write(&file, "newer edit with more text").unwrap();
        assert!(snapshot.discard(root, "note", false).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer edit with more text");
        DiscardFileSnapshot::read(root, "note").unwrap().discard(root, "note", false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    }

    #[test]
    fn history_preserves_commit_text_with_field_separators() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let subject = "subject\u{1f}with a separator";
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", subject, "-m", "body"]).unwrap();
        let (commits, has_more) = history(root, 1).unwrap();
        assert!(!has_more);
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, subject);
        assert_eq!(commits[0].author, "Test");
        assert_eq!(commits[0].body, "body\n");
    }

    #[test]
    fn stale_stash_indices_and_pull_targets_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base"]).unwrap();
        let pull_target = (current_branch(root), head_sha(root));
        guard_history_target(root, &pull_target).unwrap();
        run(root, &["switch", "-c", "other"]).unwrap();
        assert!(guard_history_target(root, &pull_target).is_err());

        let stash = |message| {
            std::fs::write(dir.path().join("file"), message).unwrap();
            run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
                "stash", "push", "-u", "-m", message]).unwrap();
        };
        stash("first");
        let repo = load(root).unwrap();
        let original = repo.stash_id("stash@{0}").unwrap();
        assert_eq!(repo.stashes, ["stash@{0}: On other: first"]);
        guard_stash_snapshot(root, &repo.stash_ids).unwrap();
        stash("second");
        assert!(guard_stash_snapshot(root, &repo.stash_ids).is_err());
        assert_eq!(stash_commit(root, original).unwrap().subject, "first");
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
        let raw = b"12\t4\tsrc/main.rs\0-\t-\tassets/logo.png\x003\t1\t\0src/old/lib.rs\0src/new/lib.rs\0";
        let stats = parse_numstat(raw);
        assert_eq!(stats.get("src/main.rs"), Some(&(12, 4)));
        assert_eq!(stats.get("assets/logo.png"), Some(&(0, 0)));
        assert_eq!(stats.get("src/new/lib.rs"), Some(&(3, 1)));
    }

    #[test]
    fn previews_tracked_and_untracked_stash_files_by_exact_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        std::fs::write(dir.path().join("tracked"), "before\n").unwrap();
        run(root, &["add", "--", "tracked"]).unwrap();
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "Base"]).unwrap();
        std::fs::write(dir.path().join("tracked"), "after\n").unwrap();
        std::fs::write(dir.path().join("new[1]"), "untracked\n").unwrap();
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "stash", "push", "-u"]).unwrap();
        let stash = stash_commit(root, "stash@{0}").unwrap();
        let (paths, _) = stash_paths_and_statuses(root, &stash.id).unwrap();
        assert_eq!(paths, ["new[1]", "tracked"]);
        let tracked = stash_file_diff(root, &stash.id, "tracked", 3, false).unwrap();
        assert!(tracked.contains("-before\n+after"));
        assert!(!tracked.contains("new[1]"));
        let untracked = stash_file_diff(root, &stash.id, "new[1]", 3, false).unwrap();
        assert!(untracked.contains("+untracked"));
        assert!(stash_file_diff(root, &stash.id, "new1", 3, false).unwrap().is_empty());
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
        discard_all_changes(root).unwrap();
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
    fn discard_uses_ignore_rules_from_before_the_reset() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let ignore = dir.path().join(".gitignore");
        std::fs::write(&ignore, "# Base rules\n").unwrap();
        run(root, &["add", "--", ".gitignore"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "base",
        ]).unwrap();
        std::fs::write(&ignore, "/local.env\n").unwrap();
        let ignored = dir.path().join("local.env");
        let untracked = dir.path().join("scratch");
        std::fs::write(&ignored, "keep").unwrap();
        std::fs::write(&untracked, "discard").unwrap();

        discard_all_changes(root).unwrap();

        assert_eq!(std::fs::read_to_string(&ignore).unwrap(), "# Base rules\n");
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "keep");
        assert!(!untracked.exists());
    }

    #[test]
    fn discard_preserves_ignored_contents_obstructing_a_head_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let tracked = dir.path().join("tracked");
        std::fs::write(&tracked, "committed").unwrap();
        run(root, &["add", "--", "tracked"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "base",
        ]).unwrap();
        // Use the on-disk casing on case-insensitive volumes and an exact match elsewhere.
        let differently_cased = dir.path().join("Tracked");
        let obstruction = if differently_cased.exists() { differently_cased } else { tracked.clone() };
        std::fs::remove_file(&tracked).unwrap();
        std::fs::write(dir.path().join(".git/info/exclude"), "*.ignored\n").unwrap();
        std::fs::create_dir_all(obstruction.join("nested")).unwrap();
        let ignored = obstruction.join("nested/keep.ignored");
        std::fs::write(&ignored, "keep").unwrap();

        assert!(discard_all_changes(root).unwrap_err().contains("keep.ignored"));
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "keep");
        assert!(run(root, &["diff", "--cached", "--name-status"]).unwrap().is_empty());

        run(root, &["update-index", "--force-remove", "--", "tracked"]).unwrap();
        assert!(discard_all_changes(root).unwrap_err().contains("keep.ignored"));
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "keep");
        assert_eq!(run(root, &["diff", "--cached", "--name-status"]).unwrap(), "D\ttracked\n");
    }

    #[test]
    fn discard_all_preserves_dirty_submodule_with_recursion_enabled() {
        let submodule = tempfile::tempdir().unwrap();
        let repository = tempfile::tempdir().unwrap();
        let sub = submodule.path().to_str().unwrap();
        let root = repository.path().to_str().unwrap();
        for repo in [sub, root] {
            run(repo, &["init", "-b", "main"]).unwrap();
            std::fs::write(Path::new(repo).join("tracked"), "base").unwrap();
            run(repo, &["add", "tracked"]).unwrap();
            run(repo, &[
                "-c", "user.name=Test", "-c", "user.email=test@example.com",
                "commit", "-m", "base",
            ]).unwrap();
        }
        run(root, &["-c", "protocol.file.allow=always", "submodule", "add", "--", sub, "sub"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "add submodule",
        ]).unwrap();
        run(root, &["config", "submodule.recurse", "true"]).unwrap();
        let sub_file = repository.path().join("sub/tracked");
        let root_file = repository.path().join("tracked");
        std::fs::write(&sub_file, "keep submodule edit").unwrap();
        std::fs::write(&root_file, "discard superproject edit").unwrap();

        discard_all_changes(root).unwrap();

        assert_eq!(std::fs::read_to_string(sub_file).unwrap(), "keep submodule edit");
        assert_eq!(std::fs::read_to_string(root_file).unwrap(), "base");
    }

    #[test]
    fn discard_preserves_ignored_ancestors_of_head_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir(&cache).unwrap();
        let case_aliases = dir.path().join("CACHE").is_dir();
        std::fs::write(cache.join("item"), "tracked").unwrap();
        run(root, &["add", "--", "cache/item"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "base",
        ]).unwrap();
        run(root, &["rm", "--", "cache/item"]).unwrap();
        let staged = run(root, &["diff", "--cached", "--name-status"]).unwrap();

        for name in ["cache", "CACHE"].into_iter().filter(|name| *name == "cache" || case_aliases) {
            std::fs::write(dir.path().join(".git/info/exclude"), format!("/{name}\n")).unwrap();
            let ignored = dir.path().join(name);
            std::fs::write(&ignored, "keep").unwrap();
            let error = discard_all_changes(root).unwrap_err();
            assert!(error.contains(&format!("ignored path {name}")), "{error}");
            assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "keep");
            std::fs::remove_file(&ignored).unwrap();

            std::os::unix::fs::symlink("missing-target", &ignored).unwrap();
            let error = discard_all_changes(root).unwrap_err();
            assert!(error.contains(&format!("ignored path {name}")), "{error}");
            assert_eq!(std::fs::read_link(&ignored).unwrap(), Path::new("missing-target"));
            std::fs::remove_file(&ignored).unwrap();
            assert_eq!(run(root, &["diff", "--cached", "--name-status"]).unwrap(), staged);
        }
    }

    #[test]
    fn discard_preserves_case_aliased_ignored_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let tracked = dir.path().join("Foo");
        let ignored = dir.path().join("foo");
        std::fs::write(&tracked, "committed").unwrap();
        if !ignored.exists() {
            eprintln!("Case-insensitive filesystem required");
            return;
        }
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["add", "--", "Foo"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "-m", "base",
        ]).unwrap();
        run(root, &["update-index", "--force-remove", "--", "Foo"]).unwrap();
        std::fs::remove_file(&tracked).unwrap();
        std::fs::write(dir.path().join(".git/info/exclude"), "/foo\n").unwrap();

        std::fs::write(&ignored, "keep file").unwrap();
        assert!(discard_all_changes(root).unwrap_err().contains("ignored path foo"));
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "keep file");
        std::fs::remove_file(&ignored).unwrap();

        std::os::unix::fs::symlink("missing-target", &ignored).unwrap();
        assert!(discard_all_changes(root).unwrap_err().contains("ignored path foo"));
        assert_eq!(std::fs::read_link(&ignored).unwrap(), Path::new("missing-target"));
        assert_eq!(run(root, &["diff", "--cached", "--name-status"]).unwrap(), "D\tFoo\n");
    }

    #[test]
    fn discard_unborn_reopens_parents_within_the_descriptor_limit() {
        use std::os::unix::process::CommandExt;

        const LIMIT: libc::rlim_t = 64;
        const CHILD: &str = "GITSCYLLA_DISCARD_DESCRIPTOR_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child.arg("discard_unborn_reopens_parents_within_the_descriptor_limit")
                .env(CHILD, "1");
            // Apply the limit only to the child so parallel tests keep their own budget.
            unsafe {
                child.pre_exec(|| {
                    let limits = libc::rlimit { rlim_cur: LIMIT, rlim_max: LIMIT };
                    if libc::setrlimit(libc::RLIMIT_NOFILE, &limits) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let output = child.output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let parents: Vec<_> = (0..LIMIT * 2).map(|i| dir.path().join(i.to_string())).collect();
        for parent in &parents {
            std::fs::create_dir(parent).unwrap();
            std::fs::write(parent.join("staged"), "discard").unwrap();
        }
        run(root, &["add", "--all"]).unwrap();

        discard_all_changes(root).unwrap();
        assert!(run(root, &["ls-files"]).unwrap().is_empty());
        assert!(parents.iter().all(|parent| !parent.join("staged").exists()));
    }

    #[test]
    fn discard_unborn_removes_file_edited_after_staging() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let file = dir.path().join("edited.txt");
        std::fs::write(&file, "staged contents").unwrap();
        run(root, &["add", "--", "edited.txt"]).unwrap();
        std::fs::write(&file, "edited contents").unwrap();

        discard_all_changes(root).unwrap();

        assert!(run(root, &["ls-files"]).unwrap().is_empty());
        assert!(!file.exists());
    }

    #[test]
    fn discard_unborn_clears_files_outside_sparse_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["sparse-checkout", "set", "--cone", "included"]).unwrap();

        for path in ["included/inside.txt", "excluded/outside.txt"] {
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "staged contents").unwrap();
            run(root, &["add", "--sparse", "--", path]).unwrap();
        }
        assert_eq!(
            run(root, &["ls-files"]).unwrap().lines().collect::<Vec<_>>(),
            ["excluded/outside.txt", "included/inside.txt"],
        );

        discard_all_changes(root).unwrap();

        assert!(run(root, &["ls-files"]).unwrap().is_empty());
        assert!(!dir.path().join("excluded/outside.txt").exists());
        assert!(!dir.path().join("included/inside.txt").exists());
    }

    #[test]
    fn discard_unborn_preserves_staged_contents_when_removal_fails() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let earlier = dir.path().join("earlier.txt");
        std::fs::write(&earlier, "earlier staged contents").unwrap();
        let parent = dir.path().join("protected");
        std::fs::create_dir(&parent).unwrap();
        let file = parent.join("edited.txt");
        std::fs::write(&file, "staged contents").unwrap();
        run(root, &["add", "--", "earlier.txt", "protected/edited.txt"]).unwrap();
        std::fs::write(&file, "edited contents").unwrap();

        std::fs::write(&earlier, "earlier edited contents").unwrap();

        let permissions = parent.metadata().unwrap().permissions();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = discard_all_changes(root);
        std::fs::set_permissions(&parent, permissions).unwrap();

        let error = result.unwrap_err();
        assert!(error.contains("protected/edited.txt"));
        assert!(error.contains("Already deleted from the working tree:\n\"earlier.txt\""));
        assert!(!earlier.exists());
        assert_eq!(run(root, &["show", ":earlier.txt"]).unwrap(), "earlier staged contents");
        assert_eq!(run(root, &["show", ":protected/edited.txt"]).unwrap(), "staged contents");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited contents");

        discard_all_changes(root).unwrap();
        assert!(run(root, &["ls-files"]).unwrap().is_empty());
        assert!(!file.exists());
    }

    #[test]
    fn discard_unborn_removes_force_added_ignored_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        std::fs::write(dir.path().join(".git/info/exclude"), "*.ignored\n").unwrap();
        std::fs::write(dir.path().join("staged.ignored"), "discard").unwrap();
        std::fs::write(dir.path().join("unstaged.ignored"), "keep").unwrap();
        run(root, &["add", "-f", "--", "staged.ignored"]).unwrap();

        discard_all_changes(root).unwrap();

        assert!(run(root, &["ls-files"]).unwrap().is_empty());
        assert!(!dir.path().join("staged.ignored").exists());
        assert!(dir.path().join("unstaged.ignored").exists());
    }

    #[test]
    fn discard_unborn_preserves_index_when_a_gitlink_is_present() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let nested = dir.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        let nested_root = nested.to_str().unwrap();
        run(nested_root, &["init", "-b", "main"]).unwrap();
        run(nested_root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "nested",
        ]).unwrap();
        std::fs::write(dir.path().join("first"), "staged").unwrap();
        run(root, &["add", "--", "first", "nested"]).unwrap();
        let index = run(root, &["ls-files", "--stage"]).unwrap();

        assert!(discard_all_changes(root).unwrap_err().contains("embedded repository"));
        assert_eq!(run(root, &["ls-files", "--stage"]).unwrap(), index);
        assert!(dir.path().join("first").is_file());
        assert!(nested.join(".git").is_dir());
    }

    #[test]
    fn discard_unborn_preserves_index_when_a_parent_is_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let outside = tempfile::tempdir().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let parent = dir.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        std::fs::write(parent.join("file"), "staged").unwrap();
        std::fs::write(dir.path().join("first"), "staged").unwrap();
        run(root, &["add", "--", "first", "parent/file"]).unwrap();
        let index = run(root, &["ls-files", "--stage"]).unwrap();
        std::fs::remove_file(parent.join("file")).unwrap();
        std::fs::remove_dir(&parent).unwrap();
        std::fs::write(outside.path().join("file"), "keep").unwrap();
        std::os::unix::fs::symlink(outside.path(), &parent).unwrap();

        assert!(discard_all_changes(root).unwrap_err().contains("symlink"));
        assert_eq!(run(root, &["ls-files", "--stage"]).unwrap(), index);
        assert!(dir.path().join("first").is_file());
        assert_eq!(std::fs::read_to_string(outside.path().join("file")).unwrap(), "keep");
    }

    #[test]
    fn pull_resolves_custom_tracking_and_rejects_a_conflicting_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base",
        ]).unwrap();
        run(root, &["remote", "add", "origin", "."]).unwrap();
        let key = "remote.origin.fetch";
        let tracking = "refs/remotes/origin/topic";
        run(root, &["config", "--replace-all", key, "+refs/heads/other:refs/remotes/origin/topic"]).unwrap();
        run(root, &["update-ref", tracking, "HEAD"]).unwrap();

        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };
        let unexpected_fetch = |_: &[&str]| panic!("unexpected fetch");
        assert!(upstream.configure(root, unexpected_fetch).unwrap_err().contains("Conflicting fetch refspecs"));
        assert_eq!(branch_upstream(root, "main"), None);

        run(root, &["config", "--add", key, "+refs/heads/to*:refs/remotes/origin/custom/*"]).unwrap();
        let custom = "refs/remotes/origin/custom/pic";
        run(root, &["update-ref", custom, "HEAD"]).unwrap();
        upstream.configure(root, unexpected_fetch).unwrap();
        assert_eq!(branch_upstream(root, "main"), Some(("origin".into(), "topic".into())));
        assert_eq!(run(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap().trim(), custom);
    }

    #[test]
    fn pull_rejects_fetch_destinations_outside_remote_tracking_refs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let commit = |message| {
            run(root, &[
                "-c", "user.name=Test", "-c", "user.email=test@example.com",
                "commit", "--allow-empty", "-m", message,
            ]).unwrap();
        };
        commit("base");
        run(root, &["branch", "backup"]).unwrap();
        let backup = run(root, &["rev-parse", "refs/heads/backup"]).unwrap();
        commit("new tip");
        run(root, &["remote", "add", "origin", "."]).unwrap();
        run(root, &["symbolic-ref", "refs/remotes/origin/alias", "refs/heads/backup"]).unwrap();
        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "main".into(),
        };

        for destination in [
            "refs/heads/backup", "refs/heads/missing", "refs/tags/main",
            "refs/remotes/origin/alias",
        ] {
            let mapping = format!("+refs/heads/main:{destination}");
            run(root, &["config", "--replace-all", "remote.origin.fetch", &mapping]).unwrap();
            let refs = run(root, &["show-ref"]).unwrap();
            let error = upstream.configure(root, |_| panic!("unsafe destination must prevent fetching"))
                .unwrap_err();
            assert!(error.contains("Unsafe upstream tracking ref"), "{error}");
            assert_eq!(run(root, &["show-ref"]).unwrap(), refs);
            assert_eq!(run(root, &["rev-parse", "refs/heads/backup"]).unwrap(), backup);
            assert_eq!(branch_upstream(root, "main"), None);
        }
    }

    #[test]
    fn pull_on_unborn_branch_preserves_refs_and_configuration() {
        let source = tempfile::tempdir().unwrap();
        let source = source.path().to_str().unwrap();
        run(source, &["init", "-b", "topic"]).unwrap();
        run(source, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "remote tip",
        ]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["remote", "add", "-t", "main", "origin", source]).unwrap();
        let config = dir.path().join(".git/config");
        let before = std::fs::read(&config).unwrap();
        let refs = run(root, &["for-each-ref"]).unwrap();
        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };

        let error = upstream.configure(root, |args| run(root, args)).unwrap_err();
        assert!(error.contains("Make a commit"), "{error}");
        assert_eq!(run(root, &["for-each-ref"]).unwrap(), refs);
        assert_eq!(std::fs::read(config).unwrap(), before);
        assert!(!dir.path().join(".git/FETCH_HEAD").exists());
    }

    #[test]
    fn pull_rejects_shared_tracking_destinations_unless_the_other_source_is_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base",
        ]).unwrap();
        run(root, &["remote", "add", "-t", "main", "origin", "."]).unwrap();
        run(root, &["remote", "add", "mirror", "."]).unwrap();
        run(root, &["config", "--replace-all", "remote.mirror.fetch",
            "+refs/heads/archive/*:refs/remotes/origin/*",
        ]).unwrap();
        let before = std::fs::read(dir.path().join(".git/config")).unwrap();
        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };

        let error = upstream.configure(root, |_| panic!("collision must prevent fetching"))
            .unwrap_err();
        assert!(error.contains("Remotes origin and mirror share the tracking ref"), "{error}");
        assert_eq!(std::fs::read(dir.path().join(".git/config")).unwrap(), before);
        let tracking = "refs/remotes/origin/topic";
        assert!(run(root, &["show-ref", "--verify", tracking]).is_err());

        run(root, &["config", "--add", "remote.mirror.fetch", "^refs/heads/archive/*"]).unwrap();
        run(root, &["branch", "topic"]).unwrap();
        upstream.configure(root, |args| run(root, args)).unwrap();
        assert_eq!(branch_upstream(root, "main"), Some(("origin".into(), "topic".into())));
        assert_eq!(
            run(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap().trim(),
            tracking,
        );
    }

    #[test]
    fn pull_fallback_respects_non_forced_fetch_mapping() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let commit = |message| {
            run(root, &[
                "-c", "user.name=Test", "-c", "user.email=test@example.com",
                "commit", "--allow-empty", "-m", message,
            ]).unwrap();
        };
        commit("base");
        run(root, &["switch", "-c", "topic"]).unwrap();
        commit("remote change");
        run(root, &["switch", "main"]).unwrap();
        commit("local change");
        let tracking = "refs/remotes/origin/custom-topic";
        run(root, &["update-ref", tracking, "HEAD"]).unwrap();
        let original = run(root, &["rev-parse", tracking]).unwrap();
        run(root, &["remote", "add", "origin", "."]).unwrap();
        run(root, &["config", "--replace-all", "remote.origin.fetch",
            "refs/heads/topic:refs/remotes/origin/custom-topic",
        ]).unwrap();

        // Block branch configuration so setup falls back to the explicit fetch.
        let lock = dir.path().join(".git/config.lock");
        std::fs::File::create(&lock).unwrap();
        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };
        let error = upstream.configure(root, |args| {
            assert_eq!(args.last().copied(), Some("refs/heads/topic:refs/remotes/origin/custom-topic"));
            std::fs::remove_file(&lock).unwrap();
            run(root, args)
        }).unwrap_err();
        assert!(error.contains("non-fast-forward"), "{error}");
        assert_eq!(run(root, &["rev-parse", tracking]).unwrap(), original);
    }

    #[test]
    fn pull_ignores_excluded_sources_that_share_a_tracking_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base",
        ]).unwrap();
        run(root, &["remote", "add", "origin", "."]).unwrap();
        let key = "remote.origin.fetch";
        let tracking = "refs/remotes/origin/shared/topic";
        run(root, &["config", "--replace-all", key,
            "+refs/heads/topic:refs/remotes/origin/shared/topic",
        ]).unwrap();
        run(root, &["config", "--add", key,
            "+refs/heads/archive/*:refs/remotes/origin/shared/*",
        ]).unwrap();
        run(root, &["update-ref", tracking, "HEAD"]).unwrap();

        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };
        let error = upstream.configure(root, |_| panic!("conflict should prevent fetching"))
            .unwrap_err();
        assert!(error.contains("Conflicting fetch refspecs"), "{error}");

        run(root, &["config", "--add", key, "^refs/heads/archive/*"]).unwrap();
        run(root, &["config", "--add", "branch.main.merge", "refs/heads/old-one"]).unwrap();
        run(root, &["config", "--add", "branch.main.merge", "refs/heads/old-two"]).unwrap();
        let old_remotes = ["old-one", "old-two"];
        for old in old_remotes {
            run(root, &["config", "--add", "branch.main.remote", old]).unwrap();
        }
        let before = std::fs::read(dir.path().join(".git/config")).unwrap();
        let error = upstream.configure(root, |_| panic!("the tracking ref already exists")).unwrap_err();
        assert!(error.contains("multiple values"), "{error}");
        assert_eq!(std::fs::read(dir.path().join(".git/config")).unwrap(), before);
        run(root, &["config", "--unset-all", "branch.main.remote"]).unwrap();

        upstream.configure(root, |_| panic!("the tracking ref already exists")).unwrap();
        assert_eq!(
            run(root, &["config", "--get-all", "branch.main.merge"]).unwrap().trim(),
            "refs/heads/topic",
        );
        assert_eq!(
            run(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap().trim(),
            tracking,
        );
    }

    #[test]
    fn pull_rechecks_fetch_mapping_before_publishing_config() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base",
        ]).unwrap();
        run(root, &["remote", "add", "origin", "."]).unwrap();
        let key = "remote.origin.fetch";
        let tracking = "refs/remotes/origin/topic";
        run(root, &["config", "--replace-all", key, "+refs/heads/main:refs/remotes/origin/main"]).unwrap();

        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };
        let config = dir.path().join(".git/config");
        let mut concurrent_config = Vec::new();
        let error = upstream.configure(root, |_| {
            run(root, &["update-ref", tracking, "HEAD"])?;
            run(root, &["config", "--add", key, "+refs/heads/other:refs/remotes/origin/topic"])?;
            concurrent_config = std::fs::read(&config).unwrap();
            Ok(String::new())
        }).unwrap_err();

        assert!(error.contains("Conflicting fetch refspecs"), "{error}");
        assert_eq!(std::fs::read(&config).unwrap(), concurrent_config);
        assert_eq!(branch_upstream(root, "main"), None);
        assert!(!dir.path().join(".git/config.lock").exists());
    }

    #[test]
    fn pull_configures_tracking_outside_a_narrow_fetch_refspec() {
        let remote_dir = tempfile::tempdir().unwrap();
        let remote = remote_dir.path().to_str().unwrap();
        run(remote, &["init", "-b", "main"]).unwrap();
        let commit = |message| {
            run(remote, &[
                "-c", "user.name=Test", "-c", "user.email=test@example.com",
                "commit", "--allow-empty", "-m", message,
            ]).unwrap();
        };
        commit("base");
        run(remote, &["switch", "-c", "topic"]).unwrap();
        commit("topic");

        let local_dir = tempfile::tempdir().unwrap();
        let local = local_dir.path().to_str().unwrap();
        run(local, &["clone", "--single-branch", "--branch", "main", "--", remote, "."]).unwrap();
        run(local, &["branch", "--unset-upstream"]).unwrap();
        let tracking_ref = "refs/remotes/origin/topic";
        assert!(run(local, &["show-ref", "--verify", tracking_ref]).is_err());

        let upstream = PullUpstream {
            local_branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "topic".into(),
        };
        for previous in ["old-one", "old-two"] {
            run(local, &["config", "--add", "branch.main.remote", previous]).unwrap();
        }
        let config = local_dir.path().join(".git/config");
        let before = std::fs::read(&config).unwrap();
        let error = upstream.configure(local, |args| run(local, args)).unwrap_err();
        assert!(error.contains("multiple values"), "{error}");
        assert_eq!(std::fs::read(&config).unwrap(), before);
        assert!(run(local, &["show-ref", "--verify", tracking_ref]).is_ok());
        run(local, &["config", "--unset-all", "branch.main.remote"]).unwrap();

        upstream.configure(local, |args| run(local, args)).unwrap();
        run(local, &["pull", "--ff-only", "--", "origin", "topic"]).unwrap();

        assert_eq!(branch_upstream(local, "main"), Some(("origin".into(), "topic".into())));
        assert_eq!(run(local, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).unwrap().trim(), tracking_ref);
        assert_eq!(head_sha(local), head_sha(remote));
    }

    #[test]
    fn invalid_utf8_filename_is_included_in_change_counts() {
        use std::io::Write;
        use std::process::Stdio;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let blob = dir.path().join(".git/test-blob");
        std::fs::write(&blob, b"test").unwrap();
        let blob = run(root, &["hash-object", "-w", "--", blob.to_str().unwrap()]).unwrap();
        // Write the raw path directly to the index so this also runs on filesystems
        // that reject invalid UTF-8 names.
        let mut child = git_command()
            .args(["update-index", "-z", "--index-info"])
            .current_dir(root)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut record = format!("100644 {}\t", blob.trim()).into_bytes();
        record.extend_from_slice(b"invalid-\xff.txt\0");
        child.stdin.take().unwrap().write_all(&record).unwrap();
        assert!(child.wait().unwrap().success());

        let repo = load_with_history(root, 10).unwrap();
        assert_eq!(repo.non_utf8_changes, 1);
        assert_eq!(repo.change_count(), 1);
        assert_eq!(repo_summary(root).wip_count, 1);
        assert!(repo.files.is_empty());
    }

    #[test]
    fn drop_commit_checks_ancestry_and_branch_tag_names_are_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("repo\n");
        std::fs::create_dir(&nested).unwrap();
        let root = nested.to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        let commit = |message| run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", message]).unwrap();
        commit("base");
        run(root, &["tag", "main"]).unwrap();
        run(root, &["switch", "-c", "side"]).unwrap();
        commit("side");
        let side = head_sha(root).unwrap();
        run(root, &["switch", "main"]).unwrap();
        commit("main");
        let head = head_sha(root).unwrap();
        let repo = load(root).unwrap();
        assert_eq!(Path::new(&repo.root), nested.canonicalize().unwrap());
        assert_eq!(repo.branch, "main");
        assert!(repo.branches.contains(&"main".to_owned()));
        assert!(guard_drop_commit(root, &side).is_err());
        guard_drop_commit(root, &head).unwrap();
        run(root, &["-c", "user.name=Test", "-c", "user.email=test@example.com",
            "merge", "--no-edit", "--", "side"]).unwrap();
        assert!(guard_drop_commit(root, &head).is_err());
    }

    #[test]
    fn discard_stops_when_the_index_cannot_be_reset() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        std::fs::write(dir.path().join("staged"), "staged contents").unwrap();
        run(root, &["add", "--", "staged"]).unwrap();
        let lock = dir.path().join(".git/index.lock");
        let _lock_file = std::fs::File::create(&lock).unwrap();
        std::fs::write(dir.path().join("staged"), "edited after staging").unwrap();
        std::fs::write(dir.path().join("untracked"), "keep this").unwrap();
        assert!(discard_all_changes(root).unwrap_err().contains("tracked changes"));
        assert_eq!(std::fs::read_to_string(dir.path().join("untracked")).unwrap(), "keep this");
        assert!(lock.exists());
        assert_eq!(std::fs::read_to_string(dir.path().join("staged")).unwrap(), "edited after staging");
        assert_eq!(run(root, &["show", ":staged"]).unwrap(), "staged contents");
    }

    #[test]
    fn undo_redo_rejects_staged_gitlinks_even_when_submodules_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &[
            "-c", "user.name=Test", "-c", "user.email=test@example.com",
            "commit", "--allow-empty", "-m", "base",
        ]).unwrap();
        let head = head_sha(root).unwrap();
        run(root, &["config", "diff.ignoreSubmodules", "all"]).unwrap();
        guard_undo_redo(root, &head, "main").unwrap();
        run(root, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},module")]).unwrap();

        assert!(run(root, &["diff", "--cached", "--name-only"]).unwrap().is_empty());
        assert!(guard_undo_redo(root, &head, "main").unwrap_err().contains("staged changes"));
    }

    #[test]
    fn discard_respects_literal_paths_and_current_tracking_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        for name in ["a[1]", "a1"] {
            std::fs::write(dir.path().join(name), "base").unwrap();
        }
        run(root, &["add", "--all"]).unwrap();
        for name in ["a[1]", "a1"] {
            std::fs::write(dir.path().join(name), "edited").unwrap();
        }
        assert!(discard_file(root, "a[1]", true).is_err());
        discard_file(root, "a[1]", false).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("a[1]")).unwrap(), "base");
        assert_eq!(std::fs::read_to_string(dir.path().join("a1")).unwrap(), "edited");

        std::fs::create_dir(dir.path().join(".git/sequencer")).unwrap();
        assert!(guard_history_operation(root).is_err());
        assert!(discard_all_changes(root).is_err());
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
        run(root, &["commit", "--allow-empty", "-m", "arrived after review"]).unwrap();
        let changed = head_sha(root);
        assert!(run_interactive_rebase(root, &first_sha, &todo).is_err());
        assert_eq!(head_sha(root), changed);
        run(root, &["reset", "--soft", "HEAD^"]).unwrap();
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
