mod aside;
mod ask;
mod binary;
mod cleanup;
mod console;
mod conflicts;
mod hand_edits;
mod hidden;
mod network;
mod pull;
mod submodules;
mod undo;
pub use aside::*;
pub use ask::*;
pub use hidden::keeping_hidden_edits;
pub use network::{Cancel, CANCELLED};
pub use conflicts::*;
pub use undo::{guard_saved, put_back, save_file, save_index, Saved};
pub use binary::*;
pub use cleanup::*;
pub use console::*;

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
    /// Patches being applied by `git am`.
    Patch,
}

impl PendingOperation {
    pub fn command(self) -> &'static str {
        match self {
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Merge => "merge",
            Self::Revert => "revert",
            Self::Patch => "am",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rebase => "Rebase",
            Self::CherryPick => "Cherry-pick",
            Self::Merge => "Merge",
            Self::Revert => "Revert",
            Self::Patch => "Patch",
        }
    }

    pub fn can_skip(self) -> bool {
        self != Self::Merge
    }
}

fn pending_operation(root: &str) -> Option<PendingOperation> {
    const NAMES: [&str; 7] = [
        "rebase-merge",
        "rebase-apply/rebasing",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "MERGE_HEAD",
        "rebase-apply/applying",
        "sequencer/todo",
    ];
    let paths = git_state_paths(root, &NAMES).ok()?;
    let path = |name: &str| &paths[NAMES.iter().position(|known| *known == name).unwrap()];
    let exists = |name| path(name).exists();
    if exists("rebase-merge") || exists("rebase-apply/rebasing") {
        Some(PendingOperation::Rebase)
    } else if exists("CHERRY_PICK_HEAD") {
        Some(PendingOperation::CherryPick)
    } else if exists("REVERT_HEAD") {
        Some(PendingOperation::Revert)
    } else if exists("MERGE_HEAD") {
        Some(PendingOperation::Merge)
    } else if exists("rebase-apply/applying") {
        Some(PendingOperation::Patch)
    } else {
        // Between two of several picks or reverts, only the list of steps is left.
        let steps = std::fs::read_to_string(path("sequencer/todo")).ok()?;
        match steps.split_whitespace().next()? {
            "pick" => Some(PendingOperation::CherryPick),
            "revert" => Some(PendingOperation::Revert),
            _ => None,
        }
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingHooksWarning {
    pub tool: String,
    pub config_path: String,
    pub install_hint: String,
    pub detail: String,
}

#[derive(Clone, Default)]
pub struct Repo {
    pub has_head: bool,
    pub pending_operation: Option<PendingOperation>,
    pub operation_state: Option<OperationState>,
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
    /// Changes to put back when the current operation is over.
    pub set_aside: Option<SetAside>,
    pub worktrees: Vec<Worktree>,
    pub submodules: Vec<String>,
    pub ignored_files: Vec<String>,
    pub is_bisecting: bool,
    pub missing_hooks_warning: Option<MissingHooksWarning>,
    pub files: Vec<File>,
    pub non_utf8_changes: usize,
    pub non_utf8_conflicts: usize,
    /// State recorded just before loading, so later changes can be detected.
    pub fingerprint: Option<String>,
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

/// The real Git behind Apple's /usr/bin/git, and the variables that one sets for it and its hooks.
struct DirectGit {
    program: std::path::PathBuf,
    env: Vec<(&'static str, std::ffi::OsString)>,
}

impl DirectGit {
    /// On a Mac, /usr/bin/git looks up the real Git on every call, which takes as long again as Git
    /// itself. This looks it up once. Any other Git is started as usual.
    #[cfg(target_os = "macos")]
    fn find() -> Option<Self> {
        use std::os::unix::ffi::OsStringExt;
        const NAMES: [&str; 4] = ["SDKROOT", "CPATH", "LIBRARY_PATH", "MANPATH"];
        const LOOKUP: &str =
            r#"printf '%s\0' "$(xcrun -f git)" "$SDKROOT" "$CPATH" "$LIBRARY_PATH" "$MANPATH""#;
        let path = std::env::var_os("PATH")?;
        let first = std::env::split_paths(&path).map(|dir| dir.join("git")).find(|git| git.is_file())?;
        if first != Path::new("/usr/bin/git") {
            return None;
        }
        let out = Command::new("/usr/bin/xcrun").args(["sh", "-c", LOOKUP]).output().ok()?;
        let mut fields = out.stdout.split(|&byte| byte == 0).map(|field| std::ffi::OsString::from_vec(field.to_vec()));
        let program = std::path::PathBuf::from(fields.next()?);
        let env = NAMES.into_iter().zip(fields).filter(|(_, value)| !value.is_empty()).collect();
        (out.status.success() && program.is_absolute()).then_some(Self { program, env })
    }

    #[cfg(not(target_os = "macos"))]
    fn find() -> Option<Self> {
        None
    }

    /// Apple's own is used again if the real one has moved, such as after an Xcode update.
    fn command(git: Option<&Self>) -> Command {
        let Some(git) = git.filter(|git| git.program.is_file()) else { return Command::new("git") };
        let mut cmd = Command::new(&git.program);
        cmd.envs(git.env.iter().map(|(name, value)| (name, value)));
        cmd
    }
}

fn git_command() -> Command {
    static GIT: std::sync::LazyLock<Option<DirectGit>> = std::sync::LazyLock::new(DirectGit::find);
    let mut cmd = DirectGit::command(GIT.as_ref());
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkChoice {
    Unresolved,
    Ours,
    Theirs,
    BothOursFirst,
    BothTheirsFirst,
    Neither,
}

impl HunkChoice {
    pub fn includes_ours(self) -> bool {
        matches!(self, Self::Ours | Self::BothOursFirst | Self::BothTheirsFirst)
    }

    pub fn includes_theirs(self) -> bool {
        matches!(self, Self::Theirs | Self::BothOursFirst | Self::BothTheirsFirst)
    }

    pub fn is_resolved(self) -> bool {
        !matches!(self, Self::Unresolved)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictHunk {
    pub id: usize,
    pub marker_len: usize,
    pub ours_label: String,
    pub base_label: Option<String>,
    pub theirs_label: String,
    pub ours: Vec<String>,
    pub base: Option<Vec<String>>,
    pub theirs: Vec<String>,
    pub choice: HunkChoice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictSegment {
    Common(Vec<String>),
    Conflict(ConflictHunk),
}

fn match_marker_line(line: &str, ch: u8, min_len: usize, exact_len: Option<usize>) -> Option<(usize, String)> {
    let trimmed = line.trim_end_matches('\r');
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    if let Some(exact) = exact_len {
        if count != exact {
            return None;
        }
    } else if count < min_len {
        return None;
    }
    let rest = &trimmed[count..];
    if rest.is_empty() {
        Some((count, String::new()))
    } else if ch != b'=' && rest.starts_with(' ') {
        Some((count, rest[1..].trim().to_string()))
    } else {
        None
    }
}

/// The marker character when a line is exactly a conflict marker.
fn conflict_marker(line: &str, size: usize) -> Option<u8> {
    let line = line.trim_end();
    let marker @ (b'<' | b'=' | b'>' | b'|') = line.bytes().next()? else {
        return None;
    };
    let count = line.bytes().take_while(|&byte| byte == marker).count();
    (count == size.max(1)
        && (count == line.len() || (marker != b'=' && line.as_bytes()[count] == b' ')))
        .then_some(marker)
}

pub fn parse_conflict_segments(text: &str) -> Vec<ConflictSegment> {
    parse_conflict_segments_with_size(text, 7)
}

pub fn parse_conflict_segments_with_size(text: &str, min_marker_len: usize) -> Vec<ConflictSegment> {
    let min_len = min_marker_len.max(1);
    let mut segments: Vec<ConflictSegment> = Vec::new();
    let mut common: Vec<String> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;
    let mut next_id = 0usize;

    while i < lines.len() {
        if let Some((open_count, ours_label)) = match_marker_line(lines[i], b'<', min_len, None) {
            let start_i = i;
            i += 1;
            let mut ours: Vec<String> = Vec::new();
            let mut base: Option<Vec<String>> = None;
            let mut base_label: Option<String> = None;
            let mut theirs: Vec<String> = Vec::new();
            let mut state = 0u8; // 0 = ours, 1 = base, 2 = theirs
            let mut theirs_label = String::new();
            let mut closed = false;

            while i < lines.len() {
                if state == 0 {
                    if let Some((_, blbl)) = match_marker_line(lines[i], b'|', min_len, Some(open_count)) {
                        base = Some(Vec::new());
                        base_label = Some(blbl);
                        state = 1;
                        i += 1;
                        continue;
                    }
                    if match_marker_line(lines[i], b'=', min_len, Some(open_count)).is_some() {
                        state = 2;
                        i += 1;
                        continue;
                    }
                    ours.push(lines[i].trim_end_matches('\r').to_string());
                } else if state == 1 {
                    if match_marker_line(lines[i], b'=', min_len, Some(open_count)).is_some() {
                        state = 2;
                        i += 1;
                        continue;
                    }
                    if let Some(b) = base.as_mut() {
                        b.push(lines[i].trim_end_matches('\r').to_string());
                    }
                } else if let Some((_, lbl)) = match_marker_line(lines[i], b'>', min_len, Some(open_count)) {
                    theirs_label = lbl;
                    closed = true;
                    i += 1;
                    break;
                } else {
                    theirs.push(lines[i].trim_end_matches('\r').to_string());
                }
                i += 1;
            }

            if closed {
                if !common.is_empty() {
                    segments.push(ConflictSegment::Common(std::mem::take(&mut common)));
                }
                segments.push(ConflictSegment::Conflict(ConflictHunk {
                    id: next_id,
                    marker_len: open_count,
                    ours_label: if ours_label.is_empty() {
                        "Current (Ours)".into()
                    } else {
                        ours_label
                    },
                    base_label,
                    theirs_label: if theirs_label.is_empty() {
                        "Incoming (Theirs)".into()
                    } else {
                        theirs_label
                    },
                    ours,
                    base,
                    theirs,
                    choice: HunkChoice::Unresolved,
                }));
                next_id += 1;
                continue;
            } else {
                // Malformed/unclosed marker: keep as common text
                for &raw in &lines[start_i..i] {
                    common.push(raw.trim_end_matches('\r').to_string());
                }
                continue;
            }
        }
        common.push(lines[i].trim_end_matches('\r').to_string());
        i += 1;
    }

    if !common.is_empty() {
        segments.push(ConflictSegment::Common(common));
    }
    segments
}

pub fn render_conflict_segments(segments: &[ConflictSegment], trailing_newline: bool) -> String {
    join_lines(&conflict_lines(segments).concat(), trailing_newline)
}

/// The result of each part of the file, with the choices made so far.
fn conflict_lines(segments: &[ConflictSegment]) -> Vec<Vec<String>> {
    let lines_of = |segment: &ConflictSegment| {
        let mut out: Vec<String> = Vec::new();
        match segment {
            ConflictSegment::Common(lines) => out.extend(lines.iter().cloned()),
            ConflictSegment::Conflict(hunk) => match hunk.choice {
                HunkChoice::Ours => out.extend(hunk.ours.iter().cloned()),
                HunkChoice::Theirs => out.extend(hunk.theirs.iter().cloned()),
                HunkChoice::BothOursFirst => {
                    out.extend(hunk.ours.iter().cloned());
                    out.extend(hunk.theirs.iter().cloned());
                }
                HunkChoice::BothTheirsFirst => {
                    out.extend(hunk.theirs.iter().cloned());
                    out.extend(hunk.ours.iter().cloned());
                }
                HunkChoice::Neither => {}
                HunkChoice::Unresolved => {
                    let m = hunk.marker_len.max(1);
                    let lt = "<".repeat(m);
                    let bar = "|".repeat(m);
                    let eq = "=".repeat(m);
                    let gt = ">".repeat(m);
                    out.push(format!("{lt} {}", hunk.ours_label));
                    out.extend(hunk.ours.iter().cloned());
                    if let Some(base) = &hunk.base {
                        match hunk.base_label.as_deref() {
                            Some("") => out.push(bar),
                            Some(lbl) => out.push(format!("{bar} {lbl}")),
                            None => out.push(format!("{bar} base")),
                        }
                        out.extend(base.iter().cloned());
                    }
                    out.push(eq);
                    out.extend(hunk.theirs.iter().cloned());
                    out.push(format!("{gt} {}", hunk.theirs_label));
                }
            },
        }
        out
    };
    segments.iter().map(lines_of).collect()
}

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    let mut joined = lines.join("\n");
    if trailing_newline && !joined.is_empty() {
        joined.push('\n');
    }
    joined
}

#[derive(Clone)]
pub struct ConflictEdit {
    root: String,
    pub path: String,
    original: String,
    stages: Vec<u8>,
    pub text: String,
    pub eol: &'static str,
    pub segments: Vec<ConflictSegment>,
    pub trailing_newline: bool,
    pub ours_label: String,
    pub theirs_label: String,
    pub active_hunk: usize,
    pub marker_size: usize,
    /// Lines identical to a conflict separator that the merged file may contain.
    separator_lines: usize,
    history: crate::text_history::TextHistory,
}

/// Git LFS keeps a few lines about a file in its place. Mixing two versions of them breaks the file.
fn is_lfs_pointer<'a>(mut lines: impl Iterator<Item = &'a str>) -> bool {
    lines.next().is_some_and(|line| line.trim_end() == "version https://git-lfs.github.com/spec/v1")
}

const LFS_CONFLICT: &str = "Use Checkout Ours/Theirs to resolve a file stored with Git LFS.";

impl ConflictEdit {
    fn marker_size_for(root: &str, path: &str) -> Result<usize, String> {
        let (attribute, _) = git_bytes(
            root,
            &["check-attr", "-z", "conflict-marker-size", "--", path],
        )?;
        Ok(attribute
            .split(|&byte| byte == 0)
            .nth(2)
            .and_then(|value| std::str::from_utf8(value).ok())
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|&size| size > 0)
            .unwrap_or(7))
    }
    fn stages(root: &str, path: &str) -> Result<Vec<u8>, String> {
        let (stages, _) = git_bytes(root, &["--literal-pathspecs", "ls-files", "--unmerged", "-z", "--", path])?;
        if stages.is_empty() {
            return Err("This file no longer has a conflict.".into());
        }
        Ok(stages)
    }

    fn read(root: &str, path: &str) -> Result<(String, std::fs::Permissions), String> {
        use std::io::Read;
        if !Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_))) {
            return Err("Invalid conflict path.".into());
        }
        let root = Path::new(root).canonicalize().map_err(|e| e.to_string())?;
        let full = root.join(path);
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            #[cfg(target_os = "macos")]
            options.custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK);
            #[cfg(not(target_os = "macos"))]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(not(unix))]
        {
            let link_meta = std::fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
            if link_meta.file_type().is_symlink() {
                return Err("Only regular text files can be edited here.".into());
            }
        }
        let mut file = options.open(&full).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("Only regular text files can be edited here.".into());
        }
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(|e| e.to_string())?;
        if text.contains('\0') {
            return Err("Use Checkout Ours/Theirs to resolve a binary conflict.".into());
        }
        if is_lfs_pointer(text.lines().skip_while(|line| line.starts_with("<<<<<<<"))) {
            return Err(LFS_CONFLICT.into());
        }
        Ok((text, meta.permissions()))
    }

    pub fn open(root: &str, path: String) -> Result<Self, String> {
        let stages = Self::stages(root, &path)?;
        let marker_size = Self::marker_size_for(root, &path)?;
        let (original, _) = Self::read(root, &path)?;
        let eol = if original.contains("\r\n") { "\r\n" } else { "\n" };
        let normalized = if eol == "\r\n" {
            original.replace("\r\n", "\n")
        } else {
            original.clone()
        };
        let trailing_newline = normalized.ends_with('\n');
        let segments = parse_conflict_segments_with_size(&normalized, marker_size);
        let separator_lines = Self::count_separator_lines(root, &stages, &segments, marker_size);
        let (ours_label, theirs_label) = segments
            .iter()
            .find_map(|s| match s {
                ConflictSegment::Conflict(h) => Some((h.ours_label.clone(), h.theirs_label.clone())),
                _ => None,
            })
            .unwrap_or_else(|| ("Current (Ours)".into(), "Incoming (Theirs)".into()));
        Ok(Self {
            root: root.into(),
            path,
            text: normalized,
            original,
            stages,
            eol,
            segments,
            trailing_newline,
            ours_label,
            theirs_label,
            active_hunk: 0,
            marker_size,
            separator_lines,
            history: Default::default(),
        })
    }

    pub fn total_hunks(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(_)))
            .count()
    }

    pub fn resolved_hunks(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(h) if h.choice.is_resolved()))
            .count()
    }

    pub fn set_hunk_choice(&mut self, hunk_id: usize, choice: HunkChoice) {
        self.active_hunk = hunk_id;
        self.choose(|hunk| (hunk.id == hunk_id).then_some(choice));
    }

    pub fn toggle_hunk_side(&mut self, hunk_id: usize, side_theirs: bool) {
        self.active_hunk = hunk_id;
        let (this, other) = if side_theirs { (HunkChoice::Theirs, HunkChoice::Ours) } else { (HunkChoice::Ours, HunkChoice::Theirs) };
        self.choose(|hunk| {
            (hunk.id == hunk_id).then(|| match hunk.choice {
                HunkChoice::Unresolved | HunkChoice::Neither => this,
                HunkChoice::BothOursFirst | HunkChoice::BothTheirsFirst => other,
                choice if choice == this => HunkChoice::Unresolved,
                _ => HunkChoice::BothOursFirst,
            })
        });
    }

    pub fn accept_all(&mut self, choice: HunkChoice) {
        self.choose(|_| Some(choice));
    }

    /// A heading underline can look exactly like a conflict separator. Count
    /// the ones outside every conflict, limited to what the merged versions hold.
    fn count_separator_lines(root: &str, stages: &[u8], segments: &[ConflictSegment], size: usize) -> usize {
        let is_separator = |line: &str| conflict_marker(line, size) == Some(b'=');
        let mut counts = [0usize; 3];
        for record in stages.split(|&byte| byte == 0) {
            let Some(tab) = record.iter().position(|&byte| byte == b'\t') else { continue };
            let Ok(header) = std::str::from_utf8(&record[..tab]) else { continue };
            let mut fields = header.split(' ').skip(1);
            let (Some(id), Some(stage)) = (fields.next(), fields.next()) else { continue };
            let index = match stage { "1" => 0, "2" => 1, "3" => 2, _ => continue };
            if let Ok((blob, _)) = git_bytes(root, &["cat-file", "blob", id]) {
                counts[index] = String::from_utf8_lossy(&blob).lines().filter(|line| is_separator(line)).count();
            }
        }
        let [base, ours, theirs] = counts;
        let merged = (ours + theirs).saturating_sub(base).max(ours).max(theirs);
        let common = segments.iter().filter_map(|segment| match segment {
            ConflictSegment::Common(lines) => Some(lines),
            ConflictSegment::Conflict(_) => None,
        });
        merged.min(common.flatten().filter(|line| is_separator(line)).count())
    }

    fn has_markers_of_size(&self, size: usize) -> bool {
        let mut separators = 0;
        self.text.lines().any(|line| match conflict_marker(line, size) {
            Some(b'=') => {
                separators += 1;
                separators > self.separator_lines
            }
            Some(_) => true,
            None => false,
        })
    }

    pub fn has_conflict_markers(&self) -> bool {
        self.has_markers_of_size(self.marker_size)
    }

    /// The file as it was when the conflicts were read.
    pub fn original(&self) -> &str {
        &self.original
    }

    pub fn next_hunk(&mut self) {
        let total = self.total_hunks();
        if total > 0 {
            self.active_hunk = (self.active_hunk + 1) % total;
        }
    }

    pub fn prev_hunk(&mut self) {
        let total = self.total_hunks();
        if total > 0 {
            self.active_hunk = (self.active_hunk + total - 1) % total;
        }
    }

    pub fn has_base_lines(&self) -> bool {
        self.segments
            .iter()
            .any(|s| matches!(s, ConflictSegment::Conflict(h) if h.base.is_some()))
    }

    pub fn is_manually_edited(&self) -> bool {
        if self.total_hunks() == 0 {
            let orig_norm = if self.eol == "\r\n" {
                self.original.replace("\r\n", "\n")
            } else {
                self.original.clone()
            };
            return self.text != orig_norm;
        }
        self.text != render_conflict_segments(&self.segments, self.trailing_newline)
    }

    pub fn has_unsaved_work(&self) -> bool {
        self.text != self.original.replace("\r\n", "\n")
    }

    pub fn is_preview(&self) -> bool {
        self.root.is_empty() && self.stages.is_empty()
    }

    pub fn sample_for_preview() -> Self {
        let sample = "\
use crate::config::AppConfig;
use crate::network::RetryPolicy;
use std::time::Duration;

pub struct SyncEngine {
    pub config: AppConfig,
    pub retry: RetryPolicy,
}

impl SyncEngine {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            retry: RetryPolicy::default(),
        }
    }

<<<<<<< HEAD (main)
    pub fn poll_interval(&self) -> Duration {
        Duration::from_secs(self.config.refresh_seconds.max(10))
    }
||||||| base
    pub fn poll_interval(&self) -> Duration {
        Duration::from_secs(30)
    }
=======
    pub fn poll_interval(&self) -> Duration {
        // Use native file watcher with a gentle 60s fallback
        Duration::from_secs(self.config.fallback_seconds.clamp(15, 300))
    }
>>>>>>> feature/native-fs-watch

    pub fn max_concurrent_fetches(&self) -> usize {
        self.config.worker_threads.clamp(1, 8)
    }

<<<<<<< HEAD (main)
    pub fn telemetry_enabled(&self) -> bool {
        false
    }
=======
    pub fn telemetry_enabled(&self) -> bool {
        // Telemetry is permanently disabled in this build
        false
    }
>>>>>>> feature/native-fs-watch
}
";
        let mut edit = Self {
            root: String::new(),
            path: "src/sync/engine.rs".into(),
            original: sample.into(),
            stages: Vec::new(),
            text: sample.into(),
            eol: "\n",
            segments: parse_conflict_segments(sample),
            trailing_newline: true,
            ours_label: "HEAD (main)".into(),
            theirs_label: "feature/native-fs-watch".into(),
            active_hunk: 0,
            marker_size: 7,
            separator_lines: 0,
            history: Default::default(),
        };
        edit.set_hunk_choice(1, HunkChoice::Theirs);
        edit.active_hunk = 0;
        edit
    }

    /// Refuses when the conflict or the file changed, or when the result still has markers.
    pub fn check(&self, root: &str) -> Result<std::fs::Permissions, String> {
        if root != self.root || Self::stages(root, &self.path)? != self.stages {
            return Err("The conflict changed. Reopen the merge editor.".into());
        }
        let size = Self::marker_size_for(root, &self.path)?;
        if self.has_markers_of_size(size) || self.has_conflict_markers() {
            return Err("Conflict markers remain in the result".into());
        }
        let (current, permissions) = Self::read(root, &self.path)?;
        if current != self.original {
            return Err("The file changed. Reopen the merge editor before saving.".into());
        }
        Ok(permissions)
    }

    pub fn save(&self, root: &str) -> Result<(), String> {
        use std::io::Write;
        let permissions = self.check(root)?;
        let full = Path::new(root).canonicalize().map_err(|e| e.to_string())?.join(&self.path);
        let out_text = restore_line_endings(&self.original, &self.text, self.eol);
        #[cfg(unix)]
        {
            use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawFd};
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(target_os = "macos")]
            options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY);
            #[cfg(not(target_os = "macos"))]
            options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
            let parent = options.open(full.parent().ok_or("Missing conflict directory")?).map_err(|e| e.to_string())?;
            let mut replacement = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
            replacement.write_all(out_text.as_bytes()).map_err(|e| e.to_string())?;
            replacement.as_file().set_permissions(permissions).map_err(|e| e.to_string())?;
            let source = std::ffi::CString::new(replacement.path().as_os_str().as_bytes()).map_err(|e| e.to_string())?;
            let name = std::ffi::CString::new(full.file_name().ok_or("Invalid conflict path")?.as_bytes()).map_err(|e| e.to_string())?;
            // Replace the entry relative to the opened parent, without following links
            // or truncating the old contents if the write fails.
            if unsafe { libc::renameat(libc::AT_FDCWD, source.as_ptr(), parent.as_raw_fd(), name.as_ptr()) } != 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        #[cfg(not(unix))]
        {
            let parent = full.parent().ok_or("Missing conflict directory")?;
            let mut replacement = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
            replacement.write_all(out_text.as_bytes()).map_err(|e| e.to_string())?;
            let _ = replacement.as_file().set_permissions(permissions);
            replacement.persist(&full).map_err(|e| e.error.to_string())?;
        }
        Ok(())
    }
}

/// Convert edited text back to the file's line endings. In a file that mixes
/// them, unchanged lines keep their own ending and new lines follow their neighbor.
fn restore_line_endings(original: &str, text: &str, eol: &str) -> String {
    if eol != "\r\n" {
        return text.to_string();
    }
    let text = text.replace("\r\n", "\n");
    let crlf = original.matches("\r\n").count();
    if crlf == 0 || crlf == original.matches('\n').count() {
        return text.replace('\n', "\r\n");
    }
    // Each original line with its ending; None marks an unterminated last line.
    let old: Vec<(&str, Option<&str>)> = original
        .split_inclusive('\n')
        .map(|line| match line.strip_suffix('\n') {
            Some(body) => match body.strip_suffix('\r') {
                Some(body) => (body, Some("\r\n")),
                None => (body, Some("\n")),
            },
            None => (line, None),
        })
        .collect();
    let new: Vec<&str> = text.split_inclusive('\n').map(|line| line.trim_end_matches('\n')).collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a.0 == **b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a.0 == **b).count();
    let (old_mid, new_mid) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);

    // Longest common subsequence of the changed region. Past the size limit,
    // lines are paired by position instead.
    let mut matches = Vec::new();
    let width = new_mid.len() + 1;
    if old_mid.len().saturating_mul(new_mid.len()) <= 4_000_000 {
        let mut lengths = vec![0u32; (old_mid.len() + 1) * width];
        for i in (0..old_mid.len()).rev() {
            for j in (0..new_mid.len()).rev() {
                lengths[i * width + j] = if old_mid[i].0 == new_mid[j] {
                    lengths[(i + 1) * width + j + 1] + 1
                } else {
                    lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < old_mid.len() && j < new_mid.len() {
            if old_mid[i].0 == new_mid[j] {
                matches.push((prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    matches.extend((0..suffix).map(|k| (old.len() - suffix + k, new.len() - suffix + k)));
    matches.push((old.len(), new.len()));

    let mut endings: Vec<Option<&str>> = old[..prefix].iter().map(|line| line.1).collect();
    let mut old_at = prefix;
    for (old_match, new_match) in matches {
        while endings.len() < new_match {
            // A replaced line takes the ending of the line it replaced.
            endings.push((old_at < old_match).then(|| old[old_at].1).flatten());
            old_at += 1;
        }
        if let Some(line) = old.get(old_match) {
            endings.push(line.1);
        }
        old_at = old_match + 1;
    }

    let mut out = String::with_capacity(text.len() + new.len());
    let mut previous = old[0].1.unwrap_or(eol);
    for (index, line) in new.iter().enumerate() {
        out.push_str(line);
        if index + 1 < new.len() || text.ends_with('\n') {
            previous = endings[index].unwrap_or(previous);
            out.push_str(previous);
        }
    }
    out
}

#[cfg(test)]
pub fn read_working_tree_file(root: &str, path: &str) -> Result<(String, &'static str), String> {
    editor_snapshot(root, path).map(|(text, eol, _)| (text, eol))
}

/// Whether the built-in editor can open this. It leaves links alone.
pub fn is_editable_file(root: &str, path: &str) -> bool {
    Path::new(root).join(path).symlink_metadata().is_ok_and(|meta| meta.is_file())
}

fn explain_open_error(error: std::io::Error) -> String {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ELOOP) {
        return "This is a symbolic link, or is in a linked folder. Edit the original file instead.".into();
    }
    match error.kind() {
        std::io::ErrorKind::NotFound => "This file no longer exists on disk.".into(),
        std::io::ErrorKind::PermissionDenied => {
            "You don't have permission to open this file. Check its permissions and try again.".into()
        }
        _ => error.to_string(),
    }
}

pub fn editor_snapshot(root: &str, path: &str) -> Result<(String, &'static str, String), String> {
    use std::io::Read;
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before editing files.".into());
    }
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Invalid file path.".into());
    }
    let root_canon = Path::new(root).canonicalize().map_err(|e| e.to_string())?;
    let full = root_canon.join(path);
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(target_os = "macos")]
        options.custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK);
        #[cfg(not(target_os = "macos"))]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    {
        let link_meta = std::fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
        if link_meta.file_type().is_symlink() {
            return Err("Only regular files can be edited here.".into());
        }
    }
    let mut file = options.open(&full).map_err(explain_open_error)?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Only regular files can be edited here.".into());
    }
    if meta.len() > 2 * 1024 * 1024 {
        return Err("File is larger than 2 MB; open it in an external editor instead.".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("Binary files cannot be edited in the text editor.".into());
    }
    let raw = String::from_utf8(bytes)
        .map_err(|_| "File is not valid UTF-8; open it in an external editor instead.".to_string())?;
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = if eol == "\r\n" {
        raw.replace("\r\n", "\n")
    } else {
        raw.clone()
    };
    Ok((normalized, eol, raw))
}

#[cfg(test)]
pub fn save_working_tree_file(
    root: &str,
    path: &str,
    text_lf: &str,
    eol: &str,
) -> Result<(), String> {
    let (_, _, original) = editor_snapshot(root, path)?;
    save_editor_snapshot(root, path, text_lf, eol, &original).map(|_| ())
}

pub fn save_editor_snapshot(root: &str, path: &str, text_lf: &str, eol: &str, original: &str) -> Result<String, String> {
    let verify = || -> Result<(), String> {
        let on_disk = Path::new(root).join(path).symlink_metadata();
        if on_disk.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
            return Err("The file was deleted on disk. Your draft is still open. Copy it if you want to keep it.".into());
        }
        if editor_snapshot(root, path)?.2 != original {
            return Err("The file changed on disk. Your draft is still open. Copy it before reopening the file.".into());
        }
        Ok(())
    };
    use std::io::Write;
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before saving files.".into());
    }
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Invalid file path.".into());
    }
    verify()?;
    let full = Path::new(root)
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(path);
    let permissions = std::fs::symlink_metadata(&full)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.permissions());
    let content = restore_line_endings(original, text_lf, eol);
    #[cfg(unix)]
    {
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawFd};
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "macos")]
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY);
        #[cfg(not(target_os = "macos"))]
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
        let parent = options
            .open(full.parent().ok_or("Missing file directory")?)
            .map_err(|e| e.to_string())?;
        let mut replacement = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
        replacement
            .write_all(content.as_bytes())
            .map_err(|e| e.to_string())?;
        if let Some(perms) = permissions {
            replacement
                .as_file()
                .set_permissions(perms)
                .map_err(|e| e.to_string())?;
        }
        let source = std::ffi::CString::new(replacement.path().as_os_str().as_bytes())
            .map_err(|e| e.to_string())?;
        let name = std::ffi::CString::new(
            full.file_name()
                .ok_or("Invalid file name")?
                .as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        verify()?;
        if unsafe {
            libc::renameat(
                libc::AT_FDCWD,
                source.as_ptr(),
                parent.as_raw_fd(),
                name.as_ptr(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    #[cfg(not(unix))]
    {
        let parent = full.parent().ok_or("Missing file directory")?;
        let mut replacement = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        replacement
            .write_all(content.as_bytes())
            .map_err(|e| e.to_string())?;
        if let Some(perms) = permissions {
            let _ = replacement.as_file().set_permissions(perms);
        }
        verify()?;
        replacement.persist(&full).map_err(|e| e.error.to_string())?;
    }
    Ok(content)
}

/// Checks out `commit` in the submodule folder at `path`, unless something there could get lost.
/// `known` are commits the parent repository refers to.
fn move_submodule(root: &str, path: &str, commit: &str, known: &[String]) -> Result<(), String> {
    let folder = Path::new(root).join(path);
    let sub = folder.to_string_lossy();
    // Not checked out, or something else took its place.
    let parent = git_output(&sub, &["rev-parse", "--show-superproject-working-tree"]).map(|(parent, _)| parent);
    let is_ours = parent.is_ok_and(|parent| {
        let parent = Path::new(parent.trim_end_matches(['\r', '\n'])).canonicalize();
        parent.is_ok_and(|parent| Path::new(root).canonicalize().is_ok_and(|root| root == parent))
    });
    if !is_ours || !is_own_git_repo_root(&sub) {
        return Ok(());
    }
    let short = commit.get(..7).unwrap_or(commit);
    let head = head_sha(&sub);
    if head.as_deref() == Some(commit) {
        return Ok(());
    }
    if git_bytes(&sub, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err() {
        return Err(format!("Commit {short} is not downloaded yet. Update the submodule to get it."));
    }
    if let Some(head) = head.filter(|head| !known.contains(head)) {
        let (refs, _) = git_output(&sub, &["for-each-ref", "--count=1", "--contains", &head])?;
        if refs.is_empty() {
            return Err(format!("Its current commit {} is on no branch, so it was left alone.", head.get(..7).unwrap_or(&head)));
        }
    }
    git_bytes(&sub, &["switch", "--detach", "--no-overwrite-ignore", "--no-recurse-submodules", commit]).map(|_| ())
}

/// Takes one side of a conflict. `Some` explains why a submodule folder still has another version.
pub fn resolve_conflict_side(root: &str, path: &str, use_theirs: bool) -> Result<Option<String>, String> {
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
    let entry = stages.split(|&byte| byte == 0).find_map(|record| {
        let tab = record.iter().position(|&byte| byte == b'\t')?;
        let mut fields = record[..tab].split(|&byte| byte == b' ');
        let (mode, id, stage) = (fields.next()?, fields.next()?, fields.next()?);
        (stage == wanted_stage).then_some((mode, id))
    });
    if let Some((b"160000", commit)) = entry {
        // Adding a submodule would record whatever it has checked out.
        let commit = String::from_utf8_lossy(commit).into_owned();
        run(root, &["update-index", "--add", "--cacheinfo", &format!("160000,{commit},{path}")])?;
        let known: Vec<String> = stages
            .split(|&byte| byte == 0)
            .filter_map(|record| Some(String::from_utf8_lossy(record.split(|&byte| byte == b' ').nth(1)?).into_owned()))
            .collect();
        Ok(move_submodule(root, path, &commit, &known).err())
    } else if entry.is_some() {
        guard_place(root, path, false)?;
        let flag = if use_theirs { "--theirs" } else { "--ours" };
        run(root, &["--literal-pathspecs", "checkout", flag, "--", path])?;
        run(root, &["--literal-pathspecs", "add", "--", path]).map(|_| None)
    } else {
        run(root, &["--literal-pathspecs", "rm", "-f", "--", path]).map(|_| None)
    }
}

/// Git's merge tool script reads a path as a shell pattern, so `[ab].txt`
/// can open `a.txt` instead. It also fails to read names starting with `-`.
pub fn guard_external_merge(root: &str, path: &str) -> Result<(), String> {
    if path.starts_with('-') {
        return Err("Git cannot open names starting with '-' in an external tool. Resolve this file here instead.".into());
    }
    if ConflictEdit::read(root, path).is_err_and(|error| error == LFS_CONFLICT) {
        return Err(LFS_CONFLICT.into());
    }
    let (matches, _) = git_bytes(root, &["ls-files", "--unmerged", "-z", "--", &format!(":(top){path}")])?;
    let other = matches.split(|&byte| byte == 0).any(|record| {
        let name = record.iter().position(|&byte| byte == b'\t').map(|tab| &record[tab + 1..]);
        name.is_some_and(|name| name != path.as_bytes())
    });
    if other {
        return Err(format!("Git would open another conflicted file that also matches {path}. Resolve this file here instead."));
    }
    Ok(())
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
    let merge = std::str::from_utf8(merges.split(|byte| *byte == 0).next()?).ok()?.trim();
    let remote_branch = merge.strip_prefix("refs/heads/").unwrap_or(merge).to_string();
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
    /// Sets the upstream, then stops a pull that would silently remove merge commits.
    pub fn prepare_pull(
        &self,
        root: &str,
        pull_args: &[String],
        fetch: impl FnOnce(&[&str]) -> Result<String, String>,
    ) -> Result<(), String> {
        guard_history_operation(root)?;
        self.configure(root, fetch)?;
        // The upstream was unknown until now, so nothing could be reviewed.
        if pull_args.iter().any(|arg| arg == "--rebase") && !merges_lost_by_pull(root)?.is_empty() {
            return Err("The upstream is set, but nothing was pulled: rebasing would remove merge commits. Pull again to review them.".into());
        }
        Ok(())
    }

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

fn path_from_git_bytes(bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    let trimmed = bytes
        .strip_suffix(b"\r\n")
        .or_else(|| bytes.strip_suffix(b"\n"))
        .unwrap_or(bytes);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(std::path::PathBuf::from(OsStr::from_bytes(trimmed)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(trimmed)
            .map(std::path::PathBuf::from)
            .map_err(|_| "Git returned a non-UTF-8 path.".to_string())
    }
}

pub(crate) fn edit_local_config_atomically<'a>(
    root: &str,
    prepare_edits: impl FnOnce() -> Result<Vec<[&'a str; 3]>, String>,
) -> Result<(), String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before editing Git config.".into());
    }
    let (path, _) = git_bytes(root, &["rev-parse", "--path-format=absolute", "--git-path", "config"])?;
    let config = path_from_git_bytes(&path)?;
    let config = config.canonicalize().map_err(|error| error.to_string())?;
    let directory = config.parent().ok_or("Missing Git config directory.")?;
    let staged = tempfile::tempdir_in(directory).map_err(|error| error.to_string())?;
    let replacement = staged.path().join("config");
    let mut lock = config.as_os_str().to_owned();
    lock.push(".lock");
    let lock = Path::new(&lock);
    // Hold Git's config lock across the read, both edits, and publication.
    let _lock_file = std::fs::OpenOptions::new().write(true).create_new(true).open(lock)
        .map_err(|error| format!("Could not lock Git config: {error}"))?;
    let result = (|| {
        let edits = prepare_edits()?;
        std::fs::copy(&config, &replacement).map_err(|error| error.to_string())?;
        for edit in edits {
            let mut args = vec![OsStr::new("config"), OsStr::new("--file"), replacement.as_os_str()];
            let [option, key, value] = edit;
            if option == "--unset-all" {
                args.extend([OsStr::new("--unset-all"), OsStr::new("--"), OsStr::new(key)]);
                let out = git_in_directory(root).args(&args).output().map_err(|e| e.to_string())?;
                // Exit code 5 means the key does not exist, which is already the desired state.
                if !out.status.success() && out.status.code() != Some(5) {
                    return Err(git_failure(
                        out.status,
                        &String::from_utf8_lossy(&out.stdout),
                        &String::from_utf8_lossy(&out.stderr),
                    ));
                }
                continue;
            }
            if !option.is_empty() {
                args.push(OsStr::new(option));
            }
            args.extend([OsStr::new("--"), OsStr::new(key), OsStr::new(value)]);
            git_bytes_with_index(root, &args, None)?;
        }
        std::fs::rename(&replacement, &config).map_err(|error| error.to_string())
    })();
    let unlock = std::fs::remove_file(lock).map_err(|error| error.to_string());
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
    if trimmed.is_empty() || trimmed.starts_with('-') {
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

/// The short name of a branch, which Git writes into merge messages and conflict markers.
/// Stays in full when the short name means something else, such as a tag.
pub fn merge_name(root: &str, reference: &str) -> String {
    let short = reference.strip_prefix("refs/heads/").or_else(|| reference.strip_prefix("refs/remotes/")).unwrap_or(reference);
    let is_same = git_output(root, &["rev-parse", "--symbolic-full-name", short, "--"])
        .is_ok_and(|(found, _)| found.lines().next() == Some(reference));
    if is_same { short } else { reference }.to_string()
}

/// Git replaces a folder or a parent that is now a file without asking, with everything inside it.
pub fn guard_restore(root: &str, revision: &str, path: &str) -> Result<(), String> {
    let (entry, _) = git_output(root, &["--literal-pathspecs", "ls-tree", "--full-tree", "-z", "--end-of-options", revision, "--", path])?;
    if entry.is_empty() {
        return Err(format!("{path} does not exist in this version."));
    }
    let is_submodule = entry.split(' ').nth(1) == Some("commit");
    guard_place(root, path, is_submodule)
}

/// Git deletes a folder that is where a file belongs, and a file that is where its folder belongs.
fn guard_place(root: &str, path: &str, is_submodule: bool) -> Result<(), String> {
    guard_parents(root, path)?;
    if !is_submodule && Path::new(root).join(path).symlink_metadata().is_ok_and(|found| found.is_dir()) {
        return Err(format!("{path} is now a folder. Move it away before restoring the file."));
    }
    Ok(())
}

fn guard_parents(root: &str, path: &str) -> Result<(), String> {
    for parent in Path::new(path).ancestors().skip(1).take_while(|parent| !parent.as_os_str().is_empty()) {
        if Path::new(root).join(parent).symlink_metadata().is_ok_and(|found| !found.is_dir()) {
            return Err(format!("{} is no longer a folder. Move it away before restoring {path}.", parent.display()));
        }
    }
    Ok(())
}

/// Git can only restore a version under the name it had then. This makes a tree
/// that holds the version of `old_path` in `revision` as `path`.
pub fn renamed_version(root: &str, revision: &str, old_path: &str, path: &str) -> Result<String, String> {
    let (mode, _, id) = undo::tree_entry(root, revision, old_path)?
        .filter(|(_, kind, _)| kind != "tree")
        .ok_or_else(|| format!("{old_path} does not exist in this version."))?;
    let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
    let index = folder.path().join("index");
    let entry = format!("{mode},{id},{path}");
    git_bytes_with_index(root, &["update-index", "--add", "--cacheinfo", &entry], Some(&index))?;
    let (tree, _) = git_bytes_with_index(root, &["write-tree"], Some(&index))?;
    Ok(String::from_utf8_lossy(&tree).trim().to_owned())
}

/// `git stash` saves the files at the paths it knows. When a file has taken the place of a tracked
/// folder, or a folder that of a tracked file, it deletes what is there without saving it.
pub fn guard_stash(root: &str, args: &[&str]) -> Result<(), String> {
    if staged_review_head(root)?.is_none() {
        return Ok(());
    }
    if args.contains(&"--staged") {
        return guard_staged_stash(root);
    }
    let untracked_too = args.iter().any(|arg| matches!(*arg, "-u" | "--include-untracked"));
    guard_replaced(root, untracked_too)
        .map_err(|error| format!("{error} Move or delete it, or commit your changes instead."))
}

/// `git stash --staged` first makes the stash, and then takes the changes out of the files. If that
/// fails, the stash stays, and files with other edits can already be gone.
fn guard_staged_stash(root: &str) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    let advice = "Stage the other edits as well, or stash everything.";
    // A file added with `git add -N` has nothing staged.
    let diff = ["diff-index", "--cached", "--ita-invisible-in-index", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames"];
    // Git puts these back, which fails halfway if something else is there now.
    let (paths, _) = git_bytes(root, &[&diff[..], &["--name-only", "--diff-filter=DMT", "-z", "HEAD", "--"]].concat())?;
    guard_paths(root, &paths, false, "Stashing").map_err(|error| format!("{error} {advice}"))?;
    let (patch, _) = git_bytes(root, &[&diff[..], &["--patch", "--binary", "HEAD", "--"]].concat())?;
    if patch.is_empty() {
        return Ok(());
    }
    let mut input = tempfile::tempfile().map_err(|error| error.to_string())?;
    input.write_all(&patch).and_then(|()| input.seek(SeekFrom::Start(0))).map_err(|error| error.to_string())?;
    let out = git_in_directory(root)
        .args(["apply", "--reverse", "--check", "-"])
        .stdin(input)
        .output()
        .map_err(|error| error.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&out.stderr);
    let reason = errors.lines().find_map(|line| line.strip_prefix("error: ")).unwrap_or(errors.trim());
    Err(format!("The staged changes can't be separated from other edits in the same place ({reason}). {advice}"))
}

fn guard_replaced(root: &str, ignored_only: bool) -> Result<(), String> {
    guard_repositories(root, "HEAD")?;
    guard_history_obstructions(root, "HEAD", ignored_only, STASH, false)
}

const STASH: &str = "Stashing";

/// Where `target` has a file, Git deletes a submodule or another repository that is there now,
/// with its history and everything unsaved in it.
pub fn guard_repositories(root: &str, target: &str) -> Result<(), String> {
    let (changes, _) = git_bytes(root, &["diff-index", "--raw", "--no-renames", "--ignore-submodules=all", "-z", target, "--"])?;
    refuse_repositories(root, &changes, false)
}

/// The same for taking over what changed between two commits.
fn guard_repositories_changed(root: &str, from: &str, to: &str) -> Result<(), String> {
    let (changes, _) = git_bytes(root, &["diff-tree", "-r", "--raw", "--no-renames", "-z", from, to, "--"])?;
    refuse_repositories(root, &changes, true)
}

/// The same for a merge, which takes over what changed there since the branches split.
fn guard_repositories_merged(root: &str, target: &str) -> Result<(), String> {
    match git_output(root, &["merge-base", "HEAD", target]) {
        Ok((base, _)) => guard_repositories_changed(root, base.trim_end(), target),
        // Git refuses to merge without a common commit.
        Err(_) => Ok(()),
    }
}

/// The changes lead from a file to a repository, or the other way round if `forward`.
fn refuse_repositories(root: &str, changes: &[u8], forward: bool) -> Result<(), String> {
    let mut fields = changes.split(|byte| *byte == 0);
    while let (Some(change), Some(path)) = (fields.next(), fields.next()) {
        let mut modes: Vec<&[u8]> = change.strip_prefix(b":").unwrap_or(change).split(|byte| *byte == b' ').take(2).collect();
        if forward {
            modes.reverse();
        }
        if let [b"100644" | b"100755" | b"120000", b"160000"] = modes[..] {
            let path = os_string_from_git_path(path.to_vec())?;
            // One that isn't checked out is an empty folder.
            if Path::new(root).join(&path).read_dir().is_ok_and(|mut entries| entries.next().is_some()) {
                let path = path.to_string_lossy();
                return Err(format!("This would delete the repository in {path}, with everything in it. Move it away first."));
            }
        }
    }
    Ok(())
}

/// Git replaces ignored files when it takes changes out of a stash.
pub fn guard_unstash(root: &str, args: &[&str]) -> Result<(), String> {
    let stash = args.iter().rev().find(|arg| arg.starts_with("stash@{")).unwrap_or(&"stash@{0}");
    let base = format!("{stash}^1");
    let (mut paths, _) = git_bytes(root, &["diff", "--name-only", "--no-renames", "--diff-filter=AMT", "-z", &base, stash, "--"])?;
    if args.get(1) == Some(&"branch") {
        // This checks out the commit the stash was made on first.
        paths.extend(git_bytes(root, &["ls-tree", "-r", "--name-only", "-z", &base, "--"])?.0);
    }
    guard_paths(root, &paths, true, "The stash")?;
    guard_repositories_changed(root, &base, stash)
}

/// Applies or pops a stash, with what was staged. For a file outside a sparse checkout, Git only
/// brings back the staged version, and then drops the stash with the other one.
pub fn unstash_with_index(root: &str, action: &str, stash: &str) -> Result<String, String> {
    if !is_sparse(root) {
        return run(root, &["stash", action, "--index", stash]);
    }
    let mut out = run(root, &["stash", "apply", "--index", stash])?;
    let staged = format!("{stash}^2");
    let (paths, _) = git_bytes(root, &["diff-tree", "-r", "--name-only", "--no-renames", "--diff-filter=AMT", "-z", &staged, stash, "--"])?;
    let missing = paths
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| os_string_from_git_path(path.to_vec()))
        .filter(|path| path.as_ref().map_or(true, |path| Path::new(root).join(path).symlink_metadata().is_err()))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(first) = missing.first() {
        let with_paths = |args: &[&str]| args.iter().map(std::ffi::OsString::from).chain(missing.iter().cloned()).collect::<Vec<_>>();
        // The version in the stash would undo what was committed since.
        let base = format!("{stash}^1");
        git_bytes_with_index(root, &with_paths(&["--literal-pathspecs", "diff", "--quiet", &base, "HEAD", "--"]), None).map_err(|_| {
            format!("{} is outside the sparse checkout, and has changed since. {stash} keeps a full copy.", Path::new(first).display())
        })?;
        git_bytes_with_index(root, &with_paths(&[
            "--literal-pathspecs", "restore", "--worktree", "--ignore-skip-worktree-bits", &format!("--source={stash}"), "--",
        ]), None)?;
    }
    if action == "pop" {
        out.push_str(&run(root, &["stash", "drop", stash])?);
    }
    Ok(out)
}

/// Moving to `target` keeps uncommitted changes, or Git refuses. But it drops staged ones without a
/// word when either commit has a file where their folder is, or a folder where the file is.
pub fn guard_move(root: &str, target: &str) -> Result<(), String> {
    use std::collections::HashSet;
    fn folders(path: &[u8]) -> impl Iterator<Item = &[u8]> {
        path.iter().enumerate().filter(|(_, byte)| **byte == b'/').map(|(at, _)| &path[..at])
    }
    guard_repositories(root, target)?;
    if is_sparse(root) {
        guard_history_obstructions(root, target, false, "Checkout", false)?;
    }
    let (staged, _) = git_bytes(root, &["diff", "--cached", "--name-only", "--no-renames", "--diff-filter=AMT", "-z", "--"])?;
    let staged: HashSet<&[u8]> = staged.split(|byte| *byte == 0).filter(|path| !path.is_empty()).collect();
    let head = head_sha(root);
    if staged.is_empty() || head.as_deref() == Some(target) {
        return Ok(());
    }
    let mut tree = Vec::new();
    for commit in [Some(target), head.as_deref()].into_iter().flatten() {
        tree.extend(git_bytes(root, &["ls-tree", "-r", "--name-only", "-z", commit, "--"])?.0);
    }
    let files: HashSet<&[u8]> = tree.split(|byte| *byte == 0).filter(|path| !path.is_empty()).collect();
    let folder_taken = staged.iter().find(|path| folders(path).any(|folder| files.contains(folder)));
    let taken = folder_taken.or_else(|| files.iter().flat_map(|file| folders(file)).find_map(|folder| staged.get(folder)));
    match taken {
        Some(path) => Err(format!(
            "Your local changes would be overwritten by this. They put {} where a commit has a file or folder of the same name. Commit or stash them first.",
            String::from_utf8_lossy(path)
        )),
        None => Ok(()),
    }
}

/// A new branch starts here, so its name isn't found and there is nothing to check.
pub fn guard_switch(root: &str, target: &str) -> Result<(), String> {
    let branch = format!("refs/heads/{target}");
    let target = if head_of_ref(root, &branch).is_some() { &branch } else { target };
    match git_output(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{target}^{{commit}}")]) {
        Ok((commit, _)) => guard_move(root, commit.trim_end()),
        Err(_) => Ok(()),
    }
}

pub fn guard_reset_obstructions(root: &str, target: &str, ignored_only: bool) -> Result<(), String> {
    guard_repositories(root, target)?;
    guard_history_obstructions(root, target, ignored_only, "Reset", false)
}

fn guard_no_changes(root: &str) -> Result<(), String> {
    let (changes, _) = git_bytes(root, &["status", "--porcelain", "-uno", "--ignore-submodules=none"])?;
    if changes.is_empty() { Ok(()) } else { Err("Commit or stash tracked changes before merging.".into()) }
}

/// With a sparse checkout, Git replaces untracked files without a word instead of refusing.
fn is_sparse(root: &str) -> bool {
    run(root, &["config", "--type=bool", "--get", "core.sparseCheckout"]).is_ok_and(|value| value.trim() == "true")
}

fn guard_history_obstructions(
    root: &str,
    target: &str,
    ignored_only: bool,
    operation: &str,
    replay: bool,
) -> Result<(), String> {
    let (tree, _) = git_output(root, &["rev-parse", "--verify", "--end-of-options", &format!("{target}^{{tree}}")])?;
    let (mut tracked, _) = git_bytes(root, &["ls-tree", "-r", "--name-only", "-z", tree.trim_end(), "--"])?;
    if replay {
        let range = format!("{target}..HEAD");
        let (paths, _) = git_bytes(root, &[
            "log", "--format=", "--name-only", "-z", "--no-renames",
            "--diff-filter=AMT", "--no-merges", "--end-of-options", &range, "--",
        ])?;
        tracked.extend(paths);
    }
    guard_paths(root, &tracked, ignored_only, operation)
}

/// Refuses if a file that Git doesn't keep is at, below or above one of these paths.
#[cfg(unix)]
fn guard_paths(root: &str, tracked: &[u8], ignored_only: bool, operation: &str) -> Result<(), String> {
    use std::collections::{HashMap, HashSet};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    // Stashing saves the untracked files first.
    let ignored_only = ignored_only && (operation == STASH || !is_sparse(root));
    let mut args = vec!["ls-files", "--others", "-z"];
    if ignored_only {
        args.extend(["--ignored", "--exclude-standard"]);
    }
    let (ignored, _) = git_bytes(root, &args)?;
    if ignored.is_empty() {
        return Ok(());
    }
    let tracked: HashSet<_> = tracked.split(|byte| *byte == 0).filter(|path| !path.is_empty()).collect();
    let root = Path::new(root);
    // The tracked path itself is stashed, even if it is no longer staged.
    let stashed = |path: &[u8]| operation == STASH && tracked.contains(path);
    let kind = if ignored_only { "ignored" } else { "untracked" };
    let obstruction = |path: &Path| format!("{operation} would overwrite the {kind} path {}.", path.display());
    let mut visited = HashSet::new();
    let mut ignored_identities = HashMap::new();
    let mut ignored_leaves = HashMap::new();
    for path in ignored.split(|byte| *byte == 0).filter(|path| !path.is_empty() && !stashed(path)) {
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

#[cfg(not(unix))]
fn guard_paths(root: &str, tracked: &[u8], ignored_only: bool, operation: &str) -> Result<(), String> {
    use std::collections::HashSet;

    // Stashing saves the untracked files first.
    let ignored_only = ignored_only && (operation == STASH || !is_sparse(root));
    let mut args = vec!["ls-files", "--others", "-z"];
    if ignored_only {
        args.extend(["--ignored", "--exclude-standard"]);
    }
    let (ignored, _) = git_bytes(root, &args)?;
    if ignored.is_empty() {
        return Ok(());
    }
    let tracked: HashSet<String> = tracked
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|p| std::str::from_utf8(p).ok())
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let kind = if ignored_only { "ignored" } else { "untracked" };
    for raw in ignored.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        let Ok(s) = std::str::from_utf8(raw.strip_suffix(b"/").unwrap_or(raw)) else {
            continue;
        };
        let path = Path::new(s);
        // The tracked path itself is stashed, even if it is no longer staged.
        if operation == STASH && tracked.contains(&s.to_ascii_lowercase()) {
            continue;
        }
        for ancestor in path.ancestors().take_while(|a| !a.as_os_str().is_empty()) {
            let norm = ancestor.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if tracked.contains(&norm) {
                return Err(format!("{operation} would overwrite the {kind} path {}.", path.display()));
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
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

#[cfg(not(unix))]
fn discard_unborn_changes(root: &str) -> Result<(), String> {
    let (entries, _) = git_bytes(root, &["ls-files", "--stage", "-z"])?;
    let root_path = Path::new(root);
    let mut to_remove: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in entries.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
        let tab = entry.iter().position(|byte| *byte == b'\t').ok_or("Invalid staged file entry.")?;
        let rel = std::str::from_utf8(&entry[tab + 1..]).map_err(|_| "Invalid staged UTF-8 path.".to_string())?;
        if entry.starts_with(b"160000 ") {
            return Err(format!("Cannot discard the staged submodule or embedded repository {rel}."));
        }
        to_remove.push((rel.to_string(), root_path.join(rel)));
    }
    for (rel, full) in to_remove {
        if let Ok(meta) = std::fs::symlink_metadata(&full) {
            if meta.is_file() || meta.file_type().is_symlink() {
                std::fs::remove_file(&full).map_err(|e| format!("{rel}: {e}"))?;
            }
        }
    }
    run(root, &["read-tree", "--empty"])?;
    Ok(())
}

pub fn guard_history_operation(root: &str) -> Result<(), String> {
    let (dir, _) = git_bytes(root, &["rev-parse", "--absolute-git-dir"])?;
    let git_dir = path_from_git_bytes(&dir)?;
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
    // What the commit is compared with. A merge has several parents to choose from.
    let parent = || -> Result<Option<String>, String> {
        let mainline = options
            .iter()
            .position(|option| *option == "-m")
            .and_then(|index| options.get(index + 1))
            .and_then(|number| number.parse::<usize>().ok())
            .unwrap_or(1);
        let (parents, _) = git_output(root, &["rev-list", "--parents", "-n", "1", "--end-of-options", revision, "--"])?;
        Ok(parents.split_whitespace().nth(mainline).map(str::to_owned))
    };
    match *command {
        "merge" => {
            guard_history_obstructions(root, revision, true, "Merge", false)?;
            if run(root, &["merge-base", "--is-ancestor", "HEAD", revision]).is_ok() {
                guard_move(root, revision)?;
            } else {
                guard_repositories_merged(root, revision)?;
            }
            // Git's merge abort may be unable to restore pre-existing edits.
            if !options.contains(&"--ff-only") {
                guard_no_changes(root)?;
            }
            let mut args = vec!["-c", "submodule.recurse=false", "merge", "--no-autostash", "--no-overwrite-ignore"];
            args.extend_from_slice(options);
            run(root, &args)
        }
        "cherry-pick" => {
            guard_history_obstructions(root, revision, true, "Cherry-pick", false)?;
            if let Some(parent) = &parent()? {
                guard_repositories_changed(root, parent, revision)?;
            }
            let mut args = vec!["-c", "submodule.recurse=false", "cherry-pick"];
            let mut flags = &options[..options.len() - 1];
            while let Some(rest) = flags
                .strip_suffix(&["--"])
                .or_else(|| flags.strip_suffix(&["--end-of-options"]))
            {
                flags = rest;
            }
            args.extend_from_slice(flags);
            args.extend(["--", revision]);
            run(root, &args)
        }
        "rebase" => {
            guard_history_obstructions(root, revision, true, "Rebase", true)?;
            guard_repositories(root, revision)?;
            let mut args = vec!["-c", "submodule.recurse=false", "rebase", "--merge"];
            args.extend_from_slice(&options[..options.len() - 1]);
            args.push(revision);
            run(root, &args)
        }
        "revert" => {
            guard_history_obstructions(root, revision, true, "Revert", false)?;
            // Reverting restores files the commit deleted. Those exist only in
            // the parent, so an ignored copy there must be checked as well.
            if let Some(parent) = &parent()? {
                guard_history_obstructions(root, parent, true, "Revert", false)?;
                guard_repositories_changed(root, revision, parent)?;
            }
            let mut args = vec!["-c", "submodule.recurse=false", "revert"];
            let mut flags = &options[..options.len() - 1];
            while let Some(rest) = flags
                .strip_suffix(&["--"])
                .or_else(|| flags.strip_suffix(&["--end-of-options"]))
            {
                flags = rest;
            }
            args.extend_from_slice(flags);
            args.extend(["--", revision]);
            let output = run(root, &args)?;
            if flags.contains(&"--no-commit") {
                // Git still marks the revert as in progress, which would block a normal commit.
                run(root, &["revert", "--quit"])?;
            }
            Ok(output)
        }
        _ => Err("Unsupported Git history operation.".into()),
    }
}

const REBASE_MSG_EDITOR: &str = r##"sh -c '
    set -eu
    done_file=$(git rev-parse --git-path rebase-merge/done)
    last_cmd=""
    if [ -f "$done_file" ]; then
        last_cmd=$(grep -v -e "^[[:space:]]*$" -e "^[[:space:]]*#" "$done_file" | tail -n 1 || true)
    fi
    case "$last_cmd" in
        "reword "*|"r "*)
            idx=$(cat "$GITSCYLLA_REWORD_IDX")
            msg_file="$GITSCYLLA_REWORD_DIR/$idx.txt"
            if [ -f "$msg_file" ]; then
                cat "$msg_file" > "$1"
                echo $((idx + 1)) > "$GITSCYLLA_REWORD_IDX"
            fi
            ;;
        *)
            grep -a -v "^$GITSCYLLA_COMMENT" "$1" > "$1.tmp" && mv "$1.tmp" "$1" || true
            ;;
    esac
' msg_editor"##;

/// Marks Git's own message lines when `#` may begin a line the user wrote.
const PRIVATE_COMMENT_CHAR: &str = "\u{1}";

/// The comment character that Git should use to finish the current commit.
fn continue_comment_char(root: &str) -> Result<&'static str, String> {
    let state = git_state_path(root, "rebase-merge")?;
    // A squash message already contains comments, written when it was started.
    match std::fs::read(state.join("message-squash")).ok().as_deref().and_then(<[u8]>::first) {
        Some(1) | None => {}
        Some(b';') => return Ok(";"),
        Some(_) => return Ok("#"),
    }
    for path in [git_state_path(root, "MERGE_MSG")?, state.join("message")] {
        if let Ok(message) = std::fs::read(&path) {
            let kept = without_conflict_list(&message);
            if kept.len() != message.len() {
                std::fs::write(&path, kept).map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(PRIVATE_COMMENT_CHAR)
}

/// Removes the commented list of conflicted files that Git adds to a message.
fn without_conflict_list(message: &[u8]) -> &[u8] {
    let mut lines: Vec<&[u8]> = message.split_inclusive(|byte| *byte == b'\n').collect();
    while lines.last().is_some_and(|line| line.trim_ascii().is_empty()) {
        lines.pop();
    }
    let files = lines.iter().rev().take_while(|line| line.contains(&b'\t')).count();
    let Some(heading) = lines.len().checked_sub(files + 1).filter(|_| files > 0) else {
        return message;
    };
    let Some(comment) = lines[heading].trim_ascii_end().strip_suffix(b" Conflicts:") else {
        return message;
    };
    let is_comment = |line: &[u8]| line.starts_with(comment);
    if comment.is_empty()
        || comment.iter().any(u8::is_ascii_alphanumeric)
        || !lines[heading + 1..].iter().all(|line| line.strip_prefix(comment).is_some_and(|rest| rest.starts_with(b"\t")))
    {
        return message;
    }
    // With commit.cleanup=scissors, Git puts a cut line above the list.
    let cut = lines[..heading]
        .iter()
        .rposition(|line| is_comment(line) && line.trim_ascii_end().ends_with(b"- >8 ------------------------"))
        .filter(|cut| lines[*cut..heading].iter().all(|line| is_comment(line)))
        .unwrap_or(heading);
    let length = lines[..cut].iter().map(|line| line.len()).sum();
    &message[..length]
}

fn git_state_path(root: &str, name: &str) -> Result<std::path::PathBuf, String> {
    let (mut raw, _) = git_bytes(root, &["rev-parse", "--path-format=absolute", "--git-path", name])?;
    if raw.last() == Some(&b'\n') {
        raw.pop();
    }
    Ok(std::path::PathBuf::from(os_string_from_git_path(raw)?))
}

/// Looks up several paths with one command.
fn git_state_paths(root: &str, names: &[&str]) -> Result<Vec<std::path::PathBuf>, String> {
    let mut args = vec!["rev-parse", "--path-format=absolute"];
    args.extend(names.iter().flat_map(|name| ["--git-path", name]));
    let (raw, _) = git_bytes(root, &args)?;
    let lines: Vec<_> = raw.strip_suffix(b"\n").unwrap_or(&raw).split(|&byte| byte == b'\n').collect();
    // A folder's name can contain a line break.
    if lines.len() != names.len() {
        return names.iter().map(|name| git_state_path(root, name)).collect();
    }
    lines.into_iter().map(|line| Ok(os_string_from_git_path(line.to_vec())?.into())).collect()
}

/// The commit and branch that were current before an unfinished operation.
pub fn operation_start(root: &str, operation: PendingOperation) -> Option<(String, String)> {
    let read = |name: &str| {
        let text = std::fs::read_to_string(git_state_path(root, name).ok()?).ok()?;
        Some(text.trim_end().to_owned()).filter(|text| !text.is_empty())
    };
    if operation == PendingOperation::Rebase {
        return ["rebase-merge", "rebase-apply"].iter().find_map(|dir| {
            let head = read(&format!("{dir}/orig-head"))?;
            let name = read(&format!("{dir}/head-name"))?;
            let branch = name.strip_prefix("refs/heads/").unwrap_or("Detached HEAD");
            Some((head, branch.to_owned()))
        });
    }
    // Several commits can be picked, reverted or patched in at once outside this app.
    let head = match operation {
        PendingOperation::Patch => read("ORIG_HEAD"),
        _ => read("sequencer/head").or_else(|| head_sha(root)),
    }?;
    Some((head, current_branch(root).unwrap_or_else(|| "Detached HEAD".into())))
}

/// Clears conflicts left by a squash merge, a pick without a commit, or a stash.
/// Git keeps unrelated unstaged edits, or refuses if it cannot.
pub fn abort_conflicts(root: &str) -> Result<String, String> {
    guard_history_operation(root)?;
    if git_bytes(root, &["ls-files", "--unmerged", "-z"])?.0.is_empty() {
        return Err("There are no conflicts left to abort. Review the repository and try again.".into());
    }
    guard_history_obstructions(root, "HEAD", true, "Aborting", false)?;
    run(root, &["-c", "submodule.recurse=false", "reset", "--merge"])
}

/// Merge commits that rebasing onto `target` would remove, one per line.
pub fn merges_lost_by_rebase(root: &str, target: &str) -> Result<String, String> {
    list_merges(root, &["--end-of-options", &format!("{target}..HEAD")])
}

pub fn merges_lost_by_pull(root: &str) -> Result<String, String> {
    if run(root, &["rev-parse", "--verify", "--quiet", "@{upstream}^{commit}"]).is_ok() {
        merges_lost_by_rebase(root, "@{upstream}")
    } else {
        list_merges(root, &["HEAD", "--not", "--remotes"])
    }
}

fn list_merges(root: &str, revisions: &[&str]) -> Result<String, String> {
    let mut args = vec!["log", "--merges", "--no-color", "--no-show-signature", "--format=%h  %s"];
    args.extend_from_slice(revisions);
    args.push("--");
    Ok(git_output(root, &args)?.0.trim_end_matches('\n').to_owned())
}

pub fn merge_loss_warning(count: usize) -> String {
    let (commits, them) = if count == 1 { ("merge commit", "it") } else { ("merge commits", "them") };
    format!("Rebasing removes {count} {commits}. Changes made only in {them}, such as conflict fixes, will be lost.")
}

fn rebase_reword_state_dir(root: &str) -> Option<std::path::PathBuf> {
    let (raw, _) = git_bytes(root, &["rev-parse", "--path-format=absolute", "--git-path", "rebase-merge"]).ok()?;
    let mut trimmed = raw;
    if trimmed.last() == Some(&b'\n') {
        trimmed.pop();
    }
    let dir = std::path::PathBuf::from(os_string_from_git_path(trimmed).ok()?);
    dir.is_dir().then(|| dir.join("gitscylla-rewords"))
}

/// Paths that the rest of a rebase writes.
fn paths_still_to_replay(root: &str, todo: &str) -> Result<Vec<u8>, String> {
    let commits: Vec<&str> = todo
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let action = words.next()?;
            let commit = words.find(|word| !word.starts_with('-'))?;
            matches!(action, "pick" | "p" | "reword" | "r" | "edit" | "e" | "squash" | "s" | "fixup" | "f").then_some(commit)
        })
        .collect();
    let mut paths = Vec::new();
    for commits in commits.chunks(500) {
        let show = ["show", "--format=", "--name-only", "-z", "--no-renames", "--diff-filter=AMT", "--end-of-options"];
        paths.extend(git_bytes(root, &[&show, commits, &["--"]].concat())?.0);
    }
    Ok(paths)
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
    if flag == "--abort" {
        if let Some((start, _)) = operation_start(root, operation) {
            // Whatever isn't ignored was listed before the user agreed.
            guard_history_obstructions(root, &start, true, "Aborting", false)?;
        }
    }
    if flag == "--skip" {
        // This resets the files first.
        guard_history_obstructions(root, "HEAD", true, "Skipping", false)?;
    }
    if operation == PendingOperation::Rebase && flag != "--abort" {
        // An ignored file may have appeared since the rebase stopped.
        if let Ok(todo) = std::fs::read_to_string(git_state_path(root, "rebase-merge/git-rebase-todo")?) {
            guard_paths(root, &paths_still_to_replay(root, &todo)?, true, "Rebase")?;
        }
    }
    let mut comment = PRIVATE_COMMENT_CHAR;
    if flag == "--continue" {
        guard_staging_conflicts(root, &[])?;
        comment = continue_comment_char(root)?;
    } else if operation == PendingOperation::Rebase && flag == "--skip" {
        comment = continue_comment_char(root)?;
    }
    let comment_config = format!("core.commentChar={comment}");
    if operation == PendingOperation::Rebase {
        if let Some(state_dir) = rebase_reword_state_dir(root).filter(|d| d.is_dir()) {
            let reword_dir = state_dir.join("rewords");
            let idx_path = state_dir.join("reword_idx");
            if flag == "--skip" && idx_path.is_file() {
                if let Some(rebase_dir) = state_dir.parent() {
                    let done_path = rebase_dir.join("done");
                    if let Ok(done) = std::fs::read_to_string(done_path) {
                        let last_cmd = done
                            .lines()
                            .rev()
                            .map(str::trim)
                            .find(|l| !l.is_empty() && !l.starts_with('#'))
                            .unwrap_or("");
                        if last_cmd.starts_with("reword ") || last_cmd.starts_with("r ") {
                            if let Ok(cur) = std::fs::read_to_string(&idx_path)
                                .ok()
                                .and_then(|s| s.trim().parse::<usize>().ok())
                                .ok_or(())
                            {
                                let _ = std::fs::write(&idx_path, format!("{}\n", cur + 1));
                            }
                        }
                    }
                }
            }
            if matches!(flag, "--continue" | "--skip") && reword_dir.is_dir() && idx_path.is_file() {
                let started = std::time::Instant::now();
                let mut cmd = git_command();
                cmd.arg("-C")
                    .arg(root)
                    .args([
                        "-c",
                        "submodule.recurse=false",
                        "-c",
                        &comment_config,
                        "-c",
                        "commit.cleanup=whitespace",
                        "rebase",
                        flag,
                    ])
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .env("GIT_PAGER", "cat")
                    .env("GIT_EDITOR", REBASE_MSG_EDITOR)
                    .env("GITSCYLLA_COMMENT", comment)
                    .env("GITSCYLLA_REWORD_DIR", &reword_dir)
                    .env("GITSCYLLA_REWORD_IDX", &idx_path);
                let out = cmd.output().map_err(|e| e.to_string())?;
                let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                let exit_code = out.status.code().unwrap_or(if out.status.success() { 0 } else { 1 });
                record_console(
                    root,
                    &["rebase", flag],
                    stdout.as_bytes(),
                    stderr.as_bytes(),
                    exit_code,
                    started.elapsed().as_millis() as u64,
                );
                return if out.status.success() {
                    Ok(stdout.trim().to_string())
                } else {
                    let combined = format!("{stdout}{stderr}");
                    Err(combined.trim().to_string())
                };
            }
        }
    }
    run(
        root,
        &[
            "-c",
            "core.editor=true",
            "-c",
            &comment_config,
            "-c",
            "commit.cleanup=strip",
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
    guard_undo_position(root, expected_head, expected_branch)?;
    if !run(root, &["diff", "--cached", "--ignore-submodules=none", "--name-only", "-z"])?.is_empty() {
        return Err("Commit or unstage your staged changes before undoing or redoing.".into());
    }
    Ok(())
}

/// Undo starts from the commit and branch that the action left.
pub fn guard_undo_position(root: &str, expected_head: &str, expected_branch: &str) -> Result<(), String> {
    guard_history_operation(root)?;
    let branch = current_branch(root).unwrap_or_else(|| "Detached HEAD".into());
    if head_sha(root).as_deref() != Some(expected_head) || branch.trim() != expected_branch {
        return Err("The current branch or commit changed outside this action's history.".into());
    }
    Ok(())
}

/// Undo and redo normally keep the changes in the work tree. These actions
/// replaced the files themselves, so moving back must restore the files too.
pub fn undo_reset_mode(label: &str) -> &'static str {
    if matches!(
        label,
        "Merge"
            | "Merge branch"
            | "Fast-forward"
            | "Continue Merge"
            | "Continue Rebase"
            | "Continue Cherry-pick"
            | "Continue Revert"
            | "Continue Patch"
            | "Skip commit"
            | "Rebase"
            | "Rebase branch"
            | "Interactive rebase"
            | "Drop commit"
            | "Pull"
            | "Pull (ff-only)"
            | "Pull (rebase)"
            | "Cherry-pick"
            | "Revert"
            | "Reset Hard"
    ) {
        "--keep"
    } else {
        "--mixed"
    }
}

fn worktree_root(path: &str) -> Result<String, String> {
    let (mut bytes, _) = git_bytes(path, &["rev-parse", "--show-toplevel"])?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    String::from_utf8(bytes).map_err(|_| "The repository path cannot be displayed as UTF-8.".into())
}

/// Why the repository at `path` cannot be opened.
pub fn open_problem(path: &str) -> String {
    if !Path::new(path).is_dir() {
        return "The folder was not found.".into();
    }
    match worktree_root(path) {
        Err(error) => error,
        Ok(_) => "The folder is not a repository of its own.".into(),
    }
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
    find_empty_untracked_dirs_inner(root, ignored_files, false)
}

fn find_empty_untracked_dirs_inner(
    root: &str,
    ignored_files: &[String],
    silent: bool,
) -> Vec<String> {
    const MAX_DIRS_VISITED: usize = 2500;
    const MAX_DEPTH: usize = 8;
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return Vec::new();
    }
    let ignored_identities: std::collections::HashSet<&str> = ignored_files
        .iter()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .collect();
    let mut visited = 0usize;
    let mut candidates = Vec::new();

    fn is_ignored_rel(rel: &str, ignored: &std::collections::HashSet<&str>) -> bool {
        if ignored.is_empty() {
            return false;
        }
        if ignored.contains(rel) {
            return true;
        }
        let mut prefix = rel;
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            if ignored.contains(parent) {
                return true;
            }
            prefix = parent;
        }
        false
    }

    fn walk(
        root_path: &Path,
        cur: &Path,
        depth: usize,
        visited: &mut usize,
        ignored_identities: &std::collections::HashSet<&str>,
        candidates: &mut Vec<String>,
    ) {
        if depth > MAX_DEPTH || *visited >= MAX_DIRS_VISITED {
            return;
        }
        let Some(rel) = cur.strip_prefix(root_path).ok().and_then(Path::to_str) else {
            return;
        };
        if is_ignored_rel(rel, ignored_identities) || cur.join(".git").exists() {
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

    let ls_args = [
        "ls-files",
        "-z",
        "--others",
        "--directory",
        "--exclude-standard",
    ];
    let output = if silent {
        let Some(bytes) = run_silent_bytes(root, &ls_args) else {
            return candidates;
        };
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        let Ok((output, _)) = git_output(root, &ls_args) else {
            return candidates;
        };
        output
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
    let default = crate::platform::default_shell();
    let shell_bin = if shell.trim().is_empty() {
        default.as_str()
    } else {
        shell.trim()
    };
    let output = Command::new(shell_bin)
        .arg(crate::platform::shell_command_flag(shell_bin))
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
    let Some(home) = crate::platform::home_dir() else {
        return vec![];
    };
    let ssh_dir = home.join(".ssh");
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
    let home = crate::platform::home_dir().ok_or("Home directory is not set")?;
    let ssh_dir = home.join(".ssh");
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
        let relative = Path::new(path.trim_end_matches('/'));
        if relative.as_os_str().is_empty()
            || !relative.components().all(|part| matches!(part, std::path::Component::Normal(_)))
            || !is_own_git_repo_root(root)
        {
            return Err("Reopen the repository and select a file before discarding changes.".into());
        }
        let (index, _) = git_bytes(root, &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", path])?;
        let worktree = match Path::new(root).join(relative).symlink_metadata() {
            Ok(meta) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    Some((
                        meta.dev(), meta.ino(), meta.len(),
                        meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec(),
                    ))
                }
                #[cfg(not(unix))]
                {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| (d.as_secs() as i64, d.subsec_nanos() as i64))
                        .unwrap_or((0, 0));
                    Some((0, 0, meta.len(), mtime.0, mtime.1, 0, 0))
                }
            }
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
            run(root, &["--literal-pathspecs", "clean", "-f", "-x", "--", &metadata_path])?;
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
        let (entry, _) = git_bytes(root, &["--literal-pathspecs", "ls-files", "--stage", "--", path])?;
        guard_place(root, path, entry.starts_with(b"160000 "))?;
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

    let gitignore_path = Path::new(root).join(".gitignore");
    #[cfg(not(unix))]
    if let Ok(meta) = std::fs::symlink_metadata(&gitignore_path) {
        if meta.file_type().is_symlink() {
            return Err(".gitignore must be a regular file".into());
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options
        .open(&gitignore_path)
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
    let range = format!("{base}...HEAD");
    let out = run(
        root,
        &[
            "log",
            "--reverse",
            "--no-merges",
            "--right-only",
            "--cherry-pick",
            "--format=%H%x1f%s",
            "--end-of-options",
            &range,
            "--",
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let (sha, subj) = line.split_once('\x1f')?;
            Some((sha.to_string(), subj.to_string()))
        })
        .collect())
}

/// Everything after the subject of a commit message.
pub fn commit_body(root: &str, commit: &str) -> Result<String, String> {
    let (body, _) = git_output(root, &["show", "-s", "--no-notes", "--no-show-signature", "--format=%b", "--end-of-options", commit, "--"])?;
    Ok(body.trim_end().to_owned())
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
    guard_history_obstructions(root, &parent, false, "Drop commit", true)
}

/// A copy of the index, to look at it with other settings.
fn private_index(root: &str) -> Result<tempfile::TempDir, String> {
    let folder = private_git_tempdir()?;
    std::fs::copy(git_state_path(root, "index")?, folder.path().join("index")).map_err(|error| error.to_string())?;
    Ok(folder)
}

fn private_git_tempdir() -> Result<tempfile::TempDir, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        tempfile::Builder::new()
            .tempdir()
            .map_err(|e| e.to_string())
    }
}

pub fn run_interactive_rebase(
    root: &str,
    base: &str,
    todo_lines: &[String],
    reword_messages: &[String],
) -> Result<String, String> {
    guard_history_operation(root)?;
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before rebasing.".into());
    }
    guard_history_obstructions(root, base, true, "Rebase", true)?;
    guard_repositories(root, base)?;
    let directory = private_git_tempdir()?;
    let todo_path = directory.path().join("todo");
    let expected_path = directory.path().join("expected");
    let mut ids = Vec::new();
    let mut reword_count = 0usize;
    for line in todo_lines {
        let mut fields = line.split_whitespace();
        let action = fields.next();
        let id = fields.next().unwrap_or("");
        if !matches!(action, Some("pick" | "reword" | "squash" | "fixup" | "drop"))
            || !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || line.contains(['\r', '\n']) {
            return Err("Invalid rebase step.".into());
        }
        if action == Some("reword") {
            reword_count += 1;
        }
        ids.push(id);
    }
    if reword_count != reword_messages.len() {
        return Err("Reword message count does not match rebase plan.".into());
    }
    if reword_messages.iter().any(|m| m.trim().is_empty()) {
        return Err("Enter a non-empty commit message for each reword step.".into());
    }
    ids.sort_unstable();
    std::fs::write(&expected_path, ids.join("\n") + "\n").map_err(|e| e.to_string())?;
    std::fs::write(&todo_path, todo_lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    let reword_dir = directory.path().join("rewords");
    let reword_idx_path = directory.path().join("reword_idx");
    if !reword_messages.is_empty() {
        std::fs::create_dir_all(&reword_dir).map_err(|e| e.to_string())?;
        for (i, msg) in reword_messages.iter().enumerate() {
            std::fs::write(reword_dir.join(format!("{i}.txt")), format!("{}\n", msg.trim()))
                .map_err(|e| e.to_string())?;
        }
        std::fs::write(&reword_idx_path, "0\n").map_err(|e| e.to_string())?;
    }
    // Other Git tools can finish a squash more tidily with the usual character.
    let messages = git_bytes(root, &["log", "--format=%B", "--end-of-options", &format!("{base}..HEAD"), "--"])?.0;
    let comment = if messages.split(|byte| *byte == b'\n').any(|line| line.starts_with(b"#")) {
        PRIVATE_COMMENT_CHAR
    } else {
        "#"
    };
    let comment_config = format!("core.commentChar={comment}");
    // Compare with Git's actual plan after it starts the rebase. Refuse to
    // discard new commits or replace instructions this editor cannot represent.
    let editor = r##"sh -c '
        set -eu
        while read -r action sha rest; do
            case "$action" in
                "" | "#"* | "$GITSCYLLA_COMMENT"*) continue ;;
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
    let mut cmd = git_command();
    cmd.arg("-C")
        .arg(root)
        .args([
            "-c",
            "submodule.recurse=false",
            "-c",
            "core.quotepath=false",
            "-c",
            "rebase.abbreviateCommands=false",
            "-c",
            &comment_config,
            "-c",
            "commit.cleanup=whitespace",
            "rebase",
            "-i",
            "--no-autosquash",
            "--no-update-refs",
            "--no-autostash",
            "--no-rebase-merges",
            "--",
            base,
        ])
        .env("GIT_SEQUENCE_EDITOR", editor)
        .env("GITSCYLLA_COMMENT", comment)
        .env("GITSCYLLA_TODO", todo_path)
        .env("GITSCYLLA_EXPECTED", expected_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        // Also strips Git's comment template from squash messages, which
        // commit.cleanup=whitespace would otherwise keep.
        .env("GIT_EDITOR", REBASE_MSG_EDITOR);
    if !reword_messages.is_empty() {
        cmd.env("GITSCYLLA_REWORD_DIR", &reword_dir)
            .env("GITSCYLLA_REWORD_IDX", &reword_idx_path);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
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
        // Persist remaining reword messages inside rebase-merge/ so `rebase --continue`
        // applies them after the user resolves a conflict.
        if !reword_messages.is_empty() && pending_operation(root) == Some(PendingOperation::Rebase) {
            if let Some(persist_root) = rebase_reword_state_dir(root) {
                let persist_rewords = persist_root.join("rewords");
                if std::fs::create_dir_all(&persist_rewords).is_ok() {
                    if let Ok(entries) = std::fs::read_dir(&reword_dir) {
                        for entry in entries.flatten() {
                            let _ = std::fs::copy(entry.path(), persist_rewords.join(entry.file_name()));
                        }
                    }
                    let _ = std::fs::copy(&reword_idx_path, persist_root.join("reword_idx"));
                }
            }
        }
        let combined = format!("{stdout}{stderr}");
        Err(combined.trim().to_string())
    }
}

mod worktree;
pub use worktree::*;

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
    let head_is_branch = run(root, &["symbolic-ref", "-q", "HEAD"])
        .ok()
        .map(|s| s.trim() == branch)
        .unwrap_or(false);
    let mut args = vec!["rev-list", count.as_str(), branch, "--not", exclude.as_str()];
    if head_is_branch {
        args.push("--exclude=HEAD");
    }
    args.extend(["--exclude=refs/stash", "--all", "--"]);
    let (out, _) = git_all_output(root, &args)?;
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
    let parse_url_rest = |scheme: &str, rest: &str, strip_port: bool| -> Option<String> {
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        let host = if strip_port {
            host_port
                .rsplit_once(':')
                .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
                .map(|(h, _)| h)
                .unwrap_or(host_port)
        } else {
            host_port
        };
        if host.is_empty() || path.is_empty() {
            return None;
        }
        Some(format!("{scheme}://{host}/{path}"))
    };
    let base = if let Some(rest) = trimmed.strip_prefix("https://") {
        parse_url_rest("https", rest, false)?
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        parse_url_rest("http", rest, false)?
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        parse_url_rest("https", rest, true)?
    } else if let Some((left, path)) = trimmed.split_once(':') {
        let host = left.rsplit_once('@').map(|(_, h)| h).unwrap_or(left);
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

/// Convert a Git remote URL and tag name into a web tag URL (local string transform, no network).
pub fn tag_remote_url(remote_url: &str, tag: &str) -> Option<String> {
    let base = remote_web_url(remote_url)?;
    let tag = tag.trim().strip_prefix("refs/tags/").unwrap_or(tag.trim());
    if tag.is_empty() {
        return None;
    }
    let segment = if base.contains("bitbucket.org") {
        "src"
    } else if base.contains("gitlab.") {
        "-/tags"
    } else {
        "releases/tag"
    };
    Some(format!("{base}/{segment}/{tag}"))
}

/// Amend the message of an existing stash entry (`stash@{N}`) while preserving
/// its tree, index/untracked parent commits, author metadata, and stack order.
pub fn amend_stash_message(
    root: &str,
    stash_ref: &str,
    new_message: &str,
) -> Result<String, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before editing a stash.".into());
    }
    let trimmed = new_message.trim();
    if trimmed.is_empty() {
        return Err("Stash message cannot be empty.".into());
    }
    let idx: usize = stash_ref
        .strip_prefix("stash@{")
        .and_then(|rest| rest.strip_suffix('}'))
        .and_then(|num| num.parse().ok())
        .ok_or_else(|| format!("Invalid stash reference: {stash_ref}"))?;

    let (list_raw, _) = git_output(root, &["stash", "list", "--no-color", "--format=%H%x1f%gs"])?;
    let mut entries: Vec<(String, String)> = list_raw
        .lines()
        .filter_map(|line| {
            let (oid, msg) = line.split_once('\x1f')?;
            Some((oid.trim().to_string(), msg.to_string()))
        })
        .collect();
    if idx >= entries.len() {
        return Err(format!("Stash {stash_ref} no longer exists."));
    }

    let target_oid = entries[idx].0.clone();
    let tree = run(root, &["rev-parse", "--verify", &format!("{target_oid}^{{tree}}")])?
        .trim()
        .to_string();
    let meta = run(
        root,
        &[
            "show",
            "-s",
            "--date=raw",
            "--format=%P%x1f%an%x1f%ae%x1f%ad%x1f%cn%x1f%ce%x1f%cd",
            &target_oid,
        ],
    )?;
    let parts: Vec<&str> = meta.trim_end_matches('\n').split('\x1f').collect();
    if parts.len() < 7 {
        return Err("Could not read stash metadata.".into());
    }
    let parents: Vec<&str> = parts[0].split_whitespace().collect();
    if parents.is_empty() {
        return Err("Stash commit has no parent commits.".into());
    }

    let mut commit_cmd = git_command();
    commit_cmd
        .arg("-C")
        .arg(root)
        .args(["-c", "commit.gpgSign=false", "commit-tree", "--no-gpg-sign", &tree]);
    for parent in &parents {
        commit_cmd.args(["-p", parent]);
    }
    commit_cmd
        .args(["-m", trimmed])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", parts[1])
        .env("GIT_AUTHOR_EMAIL", parts[2])
        .env("GIT_AUTHOR_DATE", parts[3])
        .env("GIT_COMMITTER_NAME", parts[4])
        .env("GIT_COMMITTER_EMAIL", parts[5])
        .env("GIT_COMMITTER_DATE", parts[6]);
    let out = commit_cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let new_oid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut expected: Vec<_> = entries.iter().map(|(oid, _)| oid.clone()).collect();
    if new_oid == target_oid && entries[idx].1 == trimmed {
        return Ok("Stash message is unchanged.".into());
    }
    entries[idx] = (new_oid, trimmed.to_string());

    // Build and verify the replacement prefix before removing any originals.
    // An interruption can leave duplicates, but every stash stays reachable.
    for (oid, msg) in entries[..=idx].iter().rev() {
        guard_stash_snapshot(root, &expected)?;
        run(root, &["stash", "store", "-m", msg, oid])?;
        expected.insert(0, oid.clone());
    }
    let original = format!("stash@{{{}}}", idx + 1);
    for _ in 0..=idx {
        guard_stash_snapshot(root, &expected)?;
        run(root, &["stash", "drop", &original])?;
        expected.remove(idx + 1);
    }
    guard_stash_snapshot(root, &expected)?;
    Ok(format!("Updated message for {stash_ref}"))
}

pub fn read_commit_template(root: &str) -> Option<(String, String)> {
    let raw_path = run(root, &["config", "--get", "commit.template"]).ok()?;
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        crate::platform::home_dir()
            .map(|h| h.join(rest))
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

#[allow(dead_code)]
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

/// Longer lists of search results are cut off here.
pub const MAX_GREP_RESULTS: usize = 100;

pub fn grep_files(root: &str, query: &str) -> Result<Vec<(String, usize, String)>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    // A few from each file show more of the repository when there are too many. When there is
    // space left, one file can fill it.
    let hits = grep_limited(root, q, 5)?;
    if hits.len() >= MAX_GREP_RESULTS || !hits.chunk_by(|a, b| a.0 == b.0).any(|file| file.len() >= 5) {
        return Ok(hits);
    }
    grep_limited(root, q, MAX_GREP_RESULTS)
}

/// The part of a line around a match, because the start of a long line can leave no space for it.
fn around_match(line: &str, query: &str) -> String {
    const BEFORE: usize = 24;
    let line = line.trim();
    let lower = line.to_lowercase();
    let Some(at) = lower.find(&query.to_lowercase()) else { return line.to_owned() };
    let chars = lower[..at].chars().count();
    if chars <= BEFORE * 2 {
        return line.to_owned();
    }
    let rest: String = line.chars().skip(chars - BEFORE).collect();
    format!("…{}", rest.trim_start())
}

fn grep_limited(root: &str, q: &str, per_file: usize) -> Result<Vec<(String, usize, String)>, String> {
    let limit = format!("--max-count={per_file}");
    let out = git_command_output(root, &["grep", "--no-color", "--no-column", "-z", "-n", "-I", "-i",
        &limit, "-F", "-e", q, "--"], None)?;
    if out.status.code() == Some(1) && out.stderr.is_empty() {
        return Ok(Vec::new());
    }
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim_end().to_owned());
    }
    let mut records = out.stdout.as_slice();
    let mut hits = Vec::new();
    while !records.is_empty() && hits.len() < MAX_GREP_RESULTS {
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
            hits.push((path.to_owned(), number, around_match(&String::from_utf8_lossy(snippet), q)));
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

pub fn unset_local_config_entry(root: &str, key: &str, value: &str) -> Result<String, String> {
    match run(
        root,
        &[
            "config",
            "--local",
            "--unset-all",
            "--fixed-value",
            "--",
            key,
            value,
        ],
    ) {
        Ok(out) => Ok(out),
        Err(err) if value.is_empty() => {
            run(root, &["config", "--local", "--unset-all", "--", key]).or(Err(err))
        }
        Err(err) => Err(err),
    }
}

pub fn contributors(root: &str) -> Result<Vec<(usize, String)>, String> {
    let (out, _) = git_all_output(root, &["shortlog", "-sn", "--all"])?;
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
    let mut cmd = network_config(path, args, config)?;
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

/// Git with the settings for this network action, but without the action itself.
fn network_config(path: &str, args: &[&str], config: &[&str]) -> Result<Command, String> {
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
            if args.iter().take_while(|a| **a != "--").any(|a| matches!(*a, "--force" | "-f" | "--mirror"))
                || args.iter().skip_while(|a| **a != "--").skip(2).any(|spec| spec.starts_with('+'))
            {
                return Err("Unconditional force push blocked. Fetch and review remote changes first.".into());
            }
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
    Ok(cmd)
}

pub fn run_network_action(path: &str, args: &[&str]) -> Result<String, String> {
    if args.first() == Some(&"pull") {
        return pull::pull(path, args, &[], |_| {});
    }
    guard_submodules(path, args, &[], |_| {})?;
    let mut cmd = network_command(path, args, &[])?;
    network_output(path, args, &mut cmd)
}

/// `prepare` adds what the connection needs, such as a sign-in.
fn guard_submodules(path: &str, args: &[&str], config: &[&str], prepare: impl Fn(&mut Command)) -> Result<(), String> {
    if !args.starts_with(&["submodule", "update"]) {
        return Ok(());
    }
    submodules::guard_update(path, args, &|sub| {
        // If this fails, the update fails as well and says why.
        if let Ok(mut cmd) = network_command(sub, &["fetch"], config) {
            prepare(&mut cmd);
            let _ = network_output(sub, &["fetch"], &mut cmd);
        }
    })
}

/// Fetches without ever asking the user for anything.
pub fn fetch_quietly(path: &str, args: &[&str]) -> Result<String, String> {
    if !is_own_git_repo_root(path) {
        return Err("The repository moved or is unavailable.".into());
    }
    let mut cmd = network_command(path, args, &["-c", "core.askPass=", "-c", "credential.interactive=false"])?;
    cmd.env("GIT_ASKPASS", "").env("SSH_ASKPASS", "").env("SSH_ASKPASS_REQUIRE", "never").env("GCM_INTERACTIVE", "never");
    network_output(path, args, &mut cmd)
}

/// How long ago anything last fetched into this repository.
pub fn last_fetch(root: &str) -> Option<std::time::Duration> {
    // A fetch that failed leaves this file empty.
    let files = git_dirs(root)?.into_iter().filter_map(|dir| dir.join("FETCH_HEAD").metadata().ok());
    files.filter(|file| file.len() > 0).filter_map(|file| file.modified().ok()).max()?.elapsed().ok()
}

/// Whether a server refused access, rather than being out of reach.
pub fn was_refused(error: &str) -> bool {
    needs_http_auth(error)
        || ["Permission denied (", "Host key verification failed", "Repository not found", "returned error: 403"]
            .iter()
            .any(|text| error.contains(text))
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
    /// Why the patch is not complete.
    pub warning: Option<String>,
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
        None => {
            let output = git_in_directory(root)
                .args(["hash-object", "-t", "tree", "--stdin"])
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| e.to_string())?;
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        }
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
        warning: rename_warning.or_else(|| skipped_rename_warning(&stderr)),
    })
}

fn skipped_rename_warning(stderr: &[u8]) -> Option<String> {
    let stderr = String::from_utf8_lossy(stderr);
    stderr
        .contains("exhaustive rename detection was skipped")
        .then(|| format!("Modified renames may appear as additions or deletions. {}", stderr.trim()))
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

fn run_silent_bytes(root: &str, args: &[&str]) -> Option<Vec<u8>> {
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
    Some(out.stdout)
}

/// Paths Git ignores in the working tree (folders end with `/`), used to skip
/// file events that cannot change what the app shows.
pub fn ignored_paths(root: &str) -> Option<Vec<String>> {
    let out = run_silent_bytes(
        root,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ],
    )?;
    Some(
        out.split(|&byte| byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect(),
    )
}

/// The repository's own Git directory and its common directory (they differ
/// for linked worktrees), as absolute paths.
pub fn git_dirs(root: &str) -> Option<Vec<std::path::PathBuf>> {
    let bytes = run_silent_bytes(
        root,
        &["rev-parse", "--absolute-git-dir", "--git-common-dir"],
    )?;
    let out = String::from_utf8_lossy(&bytes);
    let mut dirs = Vec::new();
    for line in out.lines().filter(|line| !line.is_empty()) {
        let path = std::path::PathBuf::from(line);
        let path = if path.is_absolute() {
            path
        } else {
            Path::new(root).join(path)
        };
        if !dirs.contains(&path) {
            dirs.push(path);
        }
    }
    Some(dirs)
}

/// Computes a fast, silent local fingerprint of a Git repository's working tree,
/// index, HEAD, refs, stashes, pending operations, and (optionally) currently open file.
/// Does not perform any network I/O and does not log to the live Git Console.
pub fn repo_fingerprint(root: &str, open_file: Option<&str>) -> Option<String> {
    let stamp = open_file_stamp(root, open_file);
    Some(join_fingerprint(&repo_state_fingerprint(root)?, &stamp))
}

pub fn join_fingerprint(state: &str, file_stamp: &str) -> String {
    format!("{state}\x1e{file_stamp}")
}

/// Size and modification time of the open file.
pub fn open_file_stamp(root: &str, open_file: Option<&str>) -> String {
    open_file
        .filter(|p| !p.is_empty())
        .and_then(|rel| std::fs::metadata(Path::new(root).join(rel)).ok())
        .map(|m| {
            let nanos = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}:{nanos}", m.len())
        })
        .unwrap_or_default()
}

fn repo_state_fingerprint(root: &str) -> Option<String> {
    let run_silent = |args: &[&str]| -> Option<String> {
        run_silent_bytes(root, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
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
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_START",
        "BISECT_LOG",
    ] {
        if git_dir.join(marker).exists() {
            ops.push_str(marker);
            ops.push(',');
        }
    }
    let empty_dirs = find_empty_untracked_dirs_inner(root, &[], true).join("\0");
    Some(format!(
        "{}\x1e{}\x1e{}\x1e{}\x1e{}\x1e{}",
        head.trim(),
        ops,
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
        date: just_now(parts.next().unwrap_or("")),
        date_time: parts.next().unwrap_or("").to_string(),
        body: parts.next().unwrap_or("").trim().to_string(),
        committer: parts.next().unwrap_or("").to_string(),
        committed_date: just_now(parts.next().unwrap_or("")),
    })
}

pub fn stash_paths_and_statuses(
    root: &str,
    stash_ref: &str,
) -> Result<(Vec<String>, std::collections::HashMap<String, char>), String> {
    let (stdout, _) = git_bytes(root, &[
        "stash", "show", "--no-color", "--no-ext-diff", "--no-textconv", "--include-untracked", "--name-status", "-z", "--end-of-options", stash_ref,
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
    args.extend(["--end-of-options", &base, stash_ref, "--", path]);
    let (mut diff, _) = git_output(root, &args)?;
    let untracked = format!("{stash_ref}^3");
    if git_bytes(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &untracked]).is_ok() {
        let mut args = vec!["--literal-pathspecs", "diff-tree", "--root", "--no-commit-id", "-r", "-p"];
        args.extend_from_slice(&options);
        args.extend(["--end-of-options", &untracked, "--", path]);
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
        "show",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--format=",
        "--diff-merges=first-parent",
        "--numstat",
        "-z",
        "--end-of-options",
        revision,
        "--",
    ])?;
    Ok(parse_numstat(&stdout))
}

pub fn diff_file_numstat(
    root: &str,
    base: &str,
    head: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let (stdout, _) = git_bytes(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            "-z",
            "--end-of-options",
            base,
            head,
            "--",
        ],
    )?;
    Ok(parse_numstat(&stdout))
}

/// Added and removed lines for each file in a stash, untracked files included.
pub fn stash_file_numstat(
    root: &str,
    stash: &str,
) -> Result<std::collections::HashMap<String, (usize, usize)>, String> {
    let mut stats = diff_file_numstat(root, &format!("{stash}^1"), stash)?;
    // Only stashes with untracked files have a third parent.
    stats.extend(commit_file_numstat(root, &format!("{stash}^3")).unwrap_or_default());
    Ok(stats)
}

pub fn parse_coauthors(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed
            .as_bytes()
            .get(..15)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"co-authored-by:"))
        {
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
            "--end-of-options",
            revision,
        ]
    } else {
        vec![
            "show",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--format=",
            "--diff-merges=first-parent",
            "--name-only",
            "-z",
            "--end-of-options",
            revision,
            "--",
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
    /// The name the file had in this commit.
    pub path: String,
    pub sha: String,
    pub short_sha: String,
    pub date: String,
    pub author: String,
    pub email: String,
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameLine {
    pub sha: String,
    pub short_sha: String,
    pub author: String,
    pub email: String,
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
            "-c",
            "core.quotePath=false",
            "log",
            "--no-color",
            "--no-show-signature",
            "--name-only",
            "--follow",
            "--date-order",
            "--date=format:%d/%m/%Y",
            "--format=%H%x1f%h%x1f%ad%x1f%an%x1f%ae%x1f%s",
            "--end-of-options",
            revision,
            "--",
            path,
        ],
    )?;
    let mut entries: Vec<FileHistoryEntry> = Vec::new();
    for line in stdout.lines().filter(|line| !line.is_empty()) {
        let mut parts = line.split('\x1f');
        let first = parts.next().unwrap_or("");
        let Some(short_sha) = parts.next() else {
            // The file's name follows the commit. Git quotes unusual names.
            if let Some(entry) = entries.last_mut() {
                entry.path = if first.starts_with('"') { unquote_git_path(first) } else { first.to_string() };
            }
            continue;
        };
        entries.push(FileHistoryEntry {
            // Entries run from new to old, so without a name of its own the last one still applies.
            path: entries.last().map_or(path, |entry| &entry.path).to_string(),
            sha: first.to_string(),
            short_sha: short_sha.to_string(),
            date: parts.next().unwrap_or("").to_string(),
            author: parts.next().unwrap_or("").to_string(),
            email: parts.next().unwrap_or("").to_string(),
            subject: parts.next().unwrap_or("").to_string(),
        });
    }
    Ok(entries)
}

pub fn parse_blame_porcelain(raw: &str) -> Vec<BlameLine> {
    let mut out = Vec::new();
    let mut commit_meta: std::collections::HashMap<String, (String, String, String, i64, String)> =
        std::collections::HashMap::new();
    let mut sha = String::new();
    let mut author = String::new();
    let mut email = String::new();
    let mut date = String::new();
    let mut timestamp = 0i64;
    let mut summary = String::new();
    let mut line_no = 0usize;

    for line in raw.lines() {
        if let Some(code) = line.strip_prefix('\t') {
            if !sha.is_empty() {
                commit_meta.insert(
                    sha.clone(),
                    (author.clone(), email.clone(), date.clone(), timestamp, summary.clone()),
                );
            }
            let short_sha = sha.chars().take(7).collect();
            out.push(BlameLine {
                sha: sha.clone(),
                short_sha,
                author: author.clone(),
                email: email.clone(),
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
        } else if let Some(val) = line.strip_prefix("author-mail ") {
            email = val.trim().trim_start_matches('<').trim_end_matches('>').to_string();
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
            // `git blame --porcelain` omits author/time/summary when a commit SHA repeats later
            // in the file; restore cached metadata so lines don't inherit the previous commit's info.
            if let Some((a, e, d, ts, s)) = commit_meta.get(&sha) {
                author = a.clone();
                email = e.clone();
                date = d.clone();
                timestamp = *ts;
                summary = s.clone();
            } else {
                author.clear();
                email.clear();
                date.clear();
                timestamp = 0;
                summary.clear();
            }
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
            // Describes each commit once, which is much shorter than --line-porcelain.
            "--porcelain",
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

fn export_temp(dest: &Path) -> Result<tempfile::NamedTempFile, String> {
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())
}

fn publish_export(file: tempfile::NamedTempFile, dest: &Path) -> Result<(), String> {
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist_noclobber(dest).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "A file already exists there. Choose a different export name.".to_string()
        } else { e.error.to_string() }
    })?;
    Ok(())
}

pub fn export_patch(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut file = export_temp(dest)?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    publish_export(file, dest)
}

pub fn export_commit_archive(root: &str, revision: &str, dest: &str) -> Result<String, String> {
    let dest = Path::new(dest);
    let file = export_temp(dest)?;
    let output = file.path().canonicalize().map_err(|e| e.to_string())?;
    let result = run(root, &["archive", "--format=zip", "--output",
        output.to_str().ok_or("Invalid export location")?, "--end-of-options", revision])?;
    publish_export(file, dest)?;
    Ok(result)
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
            "--end-of-options",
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

/// Runs a command that uses `--all`, without the branches and tags whose commit is missing.
/// Git gives up on the first of those, for example after a crash or an incomplete copy.
fn git_all_output(root: &str, args: &[&str]) -> Result<(String, String), String> {
    let mut damaged: Vec<String> = Vec::new();
    loop {
        let args: Vec<&str> = args
            .iter()
            .flat_map(|&arg| damaged.iter().map(String::as_str).filter(move |_| arg == "--all").chain([arg]))
            .collect();
        let error = match git_output(root, &args) {
            Err(error) => error,
            done => return done,
        };
        let name = error.lines().find_map(|line| line.strip_prefix("fatal: bad object ")).filter(|name| name.starts_with("refs/"));
        match name.map(|name| format!("--exclude={name}")) {
            Some(exclude) if damaged.len() < 100 && !damaged.contains(&exclude) => damaged.push(exclude),
            _ => return Err(error),
        }
    }
}

static SELECTED_SSH_KEY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn needs_http_auth(error: &str) -> bool {
    error.contains("could not read Username")
        || error.contains("could not read Password")
        || error.contains("terminal prompts disabled")
        || error.contains("Authentication failed")
}

pub fn extract_auth_url(error: &str) -> Option<String> {
    let extract_at = |slice: &str| -> Option<String> {
        let end = slice
            .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"'))
            .unwrap_or(slice.len());
        let url = slice[..end].trim_end_matches(['.', ':', ';']);
        (!url.is_empty()).then(|| url.to_string())
    };
    let mut rest = error;
    while let Some(idx) = rest.find("for '") {
        let after = &rest[idx + 5..];
        if after.starts_with("https://") || after.starts_with("http://") {
            if let Some(url) = extract_at(after) {
                return Some(url);
            }
        }
        rest = after;
    }
    let earliest = ["https://", "http://"]
        .into_iter()
        .filter_map(|prefix| error.find(prefix))
        .min()?;
    extract_at(&error[earliest..])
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
        #[cfg(target_os = "macos")]
        config.extend(["-c", "credential.helper=osxkeychain"]);
        #[cfg(target_os = "windows")]
        config.extend(["-c", "credential.helper=manager"]);
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        config.extend(["-c", "credential.helper=libsecret"]);
    }
    let sign_in = |cmd: &mut Command| {
        cmd.env("GIT_ASKPASS", &script_path)
            .env("GITSCYLLA_ORIGIN", &origin)
            .env("GITSCYLLA_USER", username)
            .env("GITSCYLLA_PASS", password);
    };
    if args.first() == Some(&"pull") {
        return keeping_hidden_edits(path, || pull::pull(path, args, &config, sign_in));
    }
    guard_submodules(path, args, &config, sign_in)?;
    let mut cmd = network_command(path, args, &config)?;
    sign_in(&mut cmd);
    network_output(path, args, &mut cmd)
}

fn network_output(path: &str, args: &[&str], cmd: &mut Command) -> Result<String, String> {
    let started = std::time::Instant::now();
    let operation = args.first().copied().unwrap_or_default();
    let o = network::output(cmd, operation).inspect_err(|error| {
        record_console(path, args, b"", error.as_bytes(), -1, started.elapsed().as_millis() as u64);
    })?;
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
    if stderr.contains("'lfs' is not a git command") {
        return "Git LFS is not installed. Install it from https://git-lfs.com, then try again.".into();
    }
    let stderr: String = stderr
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("hint: Disable this message with"))
        .collect();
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
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        // The app reads some of Git's messages, so they must be in English.
        .env("LANGUAGE", "en")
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
        crate::terminal::capture_command(cmd).map_err(|e| e.to_string())?
    } else if args.first().is_some_and(|arg| arg.as_ref() == "grep") {
        network::output(&mut cmd, "grep")?
    } else {
        cmd.output().map_err(|e| e.to_string())?
    };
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

/// Verify one commit's signature, returning Git's status letter and the signer.
/// Verification starts a helper process per commit, so history never asks for it.
pub fn commit_signature(root: &str, id: &str) -> Option<(String, String)> {
    let out = run_silent_bytes(root, &[
        "log", "-1", "--no-color", "--no-show-signature", "--no-patch", "--format=%G?%x00%GS", "--end-of-options", id, "--",
    ])?;
    let out = String::from_utf8_lossy(&out);
    let (status, signer) = out.trim_end_matches('\n').split_once('\0')?;
    Some((status.to_owned(), signer.trim().to_owned()))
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
        "--format=%H%x00%P%x00%D%x00%s%x00%an%x00%ae%x00%ar%x00%ad%x00%cn%x00%cr%x00%b",
    ];
    if run(root, &["rev-parse", "--verify", "HEAD"]).is_ok() {
        args.push("HEAD");
    }
    args.push("--");
    let (log, _) = git_all_output(root, &args)?;
    let fields: Vec<_> = log.split_terminator('\0').collect();
    if fields.len() % 11 != 0 {
        return Err("Git returned an incomplete history record.".into());
    }
    let mut commits: Vec<_> = fields.as_chunks::<11>().0.iter()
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
                date: just_now(fields.next()?),
                date_time: fields.next()?.into(),
                committer: fields.next()?.into(),
                committed_date: just_now(fields.next()?),
                body: fields.next()?.into(),
            })
        })
        .collect();
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok((commits, has_more))
}

/// A count of seconds is out of date as soon as it is shown.
fn just_now(age: &str) -> String {
    if age.ends_with(" seconds ago") || age.ends_with(" second ago") { "just now" } else { age }.into()
}

fn parse_worktree_status_with_ignored(
    status: &[u8],
) -> (Vec<File>, Vec<String>, usize, usize) {
    let mut entries = status.split(|byte| *byte == 0);
    let mut files = vec![];
    let mut ignored_files = vec![];
    let mut non_utf8_changes = 0;
    let mut non_utf8_conflicts = 0;
    while let Some(entry) = entries.next() {
        let [index, work, b' ', path @ ..] = entry else {
            continue;
        };
        if *index == b'!' && *work == b'!' {
            if let Ok(path) = std::str::from_utf8(path) {
                if !path.is_empty() {
                    ignored_files.push(path.to_string());
                }
            }
            continue;
        }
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
    (files, ignored_files, non_utf8_changes, non_utf8_conflicts)
}

fn parse_worktree_status(status: &[u8]) -> (Vec<File>, usize, usize) {
    let (files, _, non_utf8_changes, non_utf8_conflicts) =
        parse_worktree_status_with_ignored(status);
    (files, non_utf8_changes, non_utf8_conflicts)
}

fn merge_unmerged_index_entries(
    unmerged: &[u8],
    files: &mut Vec<File>,
    non_utf8_changes: &mut usize,
    non_utf8_conflicts: &mut usize,
) {
    if unmerged.is_empty() {
        return;
    }
    let mut path_index: std::collections::HashMap<String, usize> = files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.path.clone(), i))
        .collect();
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
            if let Some(&idx) = path_index.get(path) {
                let existing = &mut files[idx];
                if !existing.is_conflicted() {
                    existing.index = 'U';
                    existing.work = 'U';
                }
            } else {
                let idx = files.len();
                files.push(File {
                    path: path.into(),
                    index: 'U',
                    work: 'U',
                });
                path_index.insert(path.into(), idx);
            }
        } else {
            seen_non_utf8.insert(raw_path);
        }
    }
    if seen_non_utf8.len() > *non_utf8_conflicts {
        let extra = seen_non_utf8.len() - *non_utf8_conflicts;
        *non_utf8_conflicts += extra;
        *non_utf8_changes += extra;
    }
}

const STANDARD_GIT_HOOKS: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-push",
];

fn is_executable_hook_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn hooks_dir_has_installed(hooks_dir: &Path, needle: Option<&str>) -> bool {
    for name in STANDARD_GIT_HOOKS {
        let p = hooks_dir.join(name);
        if !is_executable_hook_file(&p) {
            continue;
        }
        let Some(needle) = needle else {
            return true;
        };
        if let Ok(contents) = std::fs::read_to_string(&p) {
            if contents.to_ascii_lowercase().contains(&needle.to_ascii_lowercase()) {
                return true;
            }
        }
    }
    false
}

fn dir_standard_hook_files(dir: &Path) -> Vec<String> {
    STANDARD_GIT_HOOKS
        .iter()
        .filter(|name| dir.join(name).is_file())
        .map(|name| (*name).to_string())
        .collect()
}

pub fn detect_missing_git_hooks(root: &str) -> Option<MissingHooksWarning> {
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return None;
    }

    let configured_hooks_path = run(root, &["config", "--get", "core.hooksPath"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let hooks_dir = if let Some(ref cfg) = configured_hooks_path {
        let expanded = crate::platform::expand_tilde(cfg);
        let p = Path::new(&expanded);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root_path.join(p)
        }
    } else if let Ok(raw) = run(root, &["rev-parse", "--git-path", "hooks"]) {
        let p = Path::new(raw.trim());
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root_path.join(p)
        }
    } else {
        root_path.join(".git").join("hooks")
    };

    // 1. pre-commit framework (.pre-commit-config.yaml / .yml)
    for cfg_name in [".pre-commit-config.yaml", ".pre-commit-config.yml"] {
        if root_path.join(cfg_name).is_file() {
            if !hooks_dir_has_installed(&hooks_dir, Some("pre-commit")) {
                return Some(MissingHooksWarning {
                    tool: "pre-commit".into(),
                    config_path: cfg_name.into(),
                    install_hint: "pre-commit install".into(),
                    detail: format!(
                        "This repository has {cfg_name}, but pre-commit hooks are not installed."
                    ),
                });
            }
            return None;
        }
    }

    // 2. Husky (.husky/ directory with hook scripts, or package.json referencing husky)
    let husky_dir = root_path.join(".husky");
    let husky_hooks = if husky_dir.is_dir() {
        dir_standard_hook_files(&husky_dir)
    } else {
        Vec::new()
    };
    let pkg_has_husky = root_path
        .join("package.json")
        .is_file()
        .then(|| std::fs::read_to_string(root_path.join("package.json")).ok())
        .flatten()
        .is_some_and(|txt| txt.contains("\"husky\""));

    if !husky_hooks.is_empty() || pkg_has_husky {
        let husky_configured_via_path = configured_hooks_path
            .as_deref()
            .is_some_and(|p| p.contains(".husky"))
            && hooks_dir.is_dir();
        if !husky_configured_via_path && !hooks_dir_has_installed(&hooks_dir, Some("husky")) {
            let cfg = if !husky_hooks.is_empty() {
                ".husky/"
            } else {
                "package.json"
            };
            return Some(MissingHooksWarning {
                tool: "Husky".into(),
                config_path: cfg.into(),
                install_hint: "npx husky install".into(),
                detail: format!(
                    "This repository is configured for Husky ({cfg}), but its git hooks are not installed."
                ),
            });
        }
        return None;
    }

    // 3. Lefthook
    for cfg_name in [
        "lefthook.yml",
        ".lefthook.yml",
        "lefthook.toml",
        ".lefthook.toml",
        "lefthook.json",
        ".lefthook.json",
    ] {
        if root_path.join(cfg_name).is_file() {
            if !hooks_dir_has_installed(&hooks_dir, Some("lefthook")) {
                return Some(MissingHooksWarning {
                    tool: "Lefthook".into(),
                    config_path: cfg_name.into(),
                    install_hint: "lefthook install".into(),
                    detail: format!(
                        "This repository has {cfg_name}, but Lefthook git hooks are not installed."
                    ),
                });
            }
            return None;
        }
    }

    // 4. Overcommit (.overcommit.yml)
    if root_path.join(".overcommit.yml").is_file() {
        if !hooks_dir_has_installed(&hooks_dir, Some("overcommit")) {
            return Some(MissingHooksWarning {
                tool: "Overcommit".into(),
                config_path: ".overcommit.yml".into(),
                install_hint: "overcommit --install".into(),
                detail: "This repository has .overcommit.yml, but Overcommit git hooks are not installed."
                    .into(),
            });
        }
        return None;
    }

    // 5. Repo-tracked hooks directory (.githooks/ or githooks/)
    for dir_name in [".githooks", "githooks"] {
        let tracked_dir = root_path.join(dir_name);
        if !tracked_dir.is_dir() {
            continue;
        }
        let tracked_hooks = dir_standard_hook_files(&tracked_dir);
        if tracked_hooks.is_empty() {
            continue;
        }
        let same_dir = std::fs::canonicalize(&tracked_dir).ok()
            == std::fs::canonicalize(&hooks_dir).ok();
        let installed_in_effective_dir = tracked_hooks
            .iter()
            .any(|name| is_executable_hook_file(&hooks_dir.join(name)));
        if !same_dir && !installed_in_effective_dir {
            return Some(MissingHooksWarning {
                tool: "Git Hooks".into(),
                config_path: format!("{dir_name}/"),
                install_hint: format!("git config core.hooksPath {dir_name}"),
                detail: format!(
                    "This repository includes hooks in {dir_name}/, but core.hooksPath is not configured and they are not installed."
                ),
            });
        }
        if same_dir && !installed_in_effective_dir {
            return Some(MissingHooksWarning {
                tool: "Git Hooks".into(),
                config_path: format!("{dir_name}/"),
                install_hint: format!("chmod +x {dir_name}/*"),
                detail: format!(
                    "Hooks in {dir_name}/ are configured, but none of them are executable."
                ),
            });
        }
        return None;
    }

    // 6. Explicit core.hooksPath pointing to a missing dir or non-executable hooks
    if let Some(cfg) = configured_hooks_path {
        if !hooks_dir.is_dir() {
            return Some(MissingHooksWarning {
                tool: "core.hooksPath".into(),
                config_path: cfg.clone(),
                install_hint: format!("git config core.hooksPath {cfg}"),
                detail: format!("core.hooksPath is set to '{cfg}', but that directory does not exist."),
            });
        }
        let present = dir_standard_hook_files(&hooks_dir);
        if !present.is_empty()
            && !present
                .iter()
                .any(|name| is_executable_hook_file(&hooks_dir.join(name)))
        {
            return Some(MissingHooksWarning {
                tool: "Git Hooks".into(),
                config_path: cfg.clone(),
                install_hint: format!("chmod +x {cfg}/*"),
                detail: format!(
                    "Hooks exist in '{cfg}', but none of them are executable."
                ),
            });
        }
    }

    None
}

/// Load a repository together with the state it was read from. The state is
/// taken first, so a change made while loading is seen by the next check.
pub fn load_with_fingerprint(path: &str, limit: usize) -> Result<Repo, String> {
    let fingerprint = repo_state_fingerprint(&worktree_root(path)?);
    let mut repo = load_with_history(path, limit)?;
    repo.fingerprint = fingerprint;
    Ok(repo)
}

pub fn load_with_history(path: &str, limit: usize) -> Result<Repo, String> {
    let root = worktree_root(path)?;
    let branch = current_branch(&root).unwrap_or_else(|| "Detached HEAD".into());
    let (commits, has_more_commits) = history(&root, limit)?;
    // File actions use a single literal path. Show both sides of a rename
    // so the staged deletion can be reviewed and unstaged independently.
    // Request --ignored=matching in the same status pass so we only scan the
    // working tree once even when there are thousands of changed/untracked files.
    let (status, _) = git_bytes(
        &root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "-uall",
            "--ignored=matching",
            "--no-renames",
            "--ignore-submodules=none",
        ],
    )?;
    let (mut files, ignored_files, mut non_utf8_changes, mut non_utf8_conflicts) =
        parse_worktree_status_with_ignored(&status);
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
    let empty_dirs = find_empty_untracked_dirs(&root, &ignored_files);
    if !empty_dirs.is_empty() {
        let existing_paths: std::collections::HashSet<String> =
            files.iter().map(|f| f.path.clone()).collect();
        for empty_dir in empty_dirs {
            if !existing_paths.contains(&empty_dir) {
                files.push(File {
                    path: empty_dir,
                    index: '?',
                    work: '?',
                });
            }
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
    let pending_operation = pending_operation(&root);
    Ok(Repo {
        operation_state: pending_operation.map(|operation| operation_state(&root, operation)),
        pending_operation,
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
        set_aside: changes_set_aside(&root, &stash_ids),
        stash_ids,
        worktrees: load_worktrees(&root),
        submodules: parse_submodules(&root),
        ignored_files,
        is_bisecting: is_bisecting(&root),
        missing_hooks_warning: detect_missing_git_hooks(&root),
        fingerprint: None,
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
mod tests;

/// Apply one changed line while keeping every other change outside the index.
pub fn stage_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    apply_lines_patch(root, diff, &[selected], true, false)
}

/// Remove one changed line from the index while keeping every other staged change.
pub fn unstage_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    let expanded = expand_discard_targets(diff, &[selected]);
    apply_lines_patch(root, diff, &expanded, true, true)
}

/// Expand discard targets so discarding modified lines/sections restores their paired
/// original `-` lines (and removes paired `+` lines) instead of leaving holes.
pub(crate) fn expand_discard_targets(diff: &str, selected: &[usize]) -> Vec<usize> {
    let lines: Vec<&str> = diff.split_terminator('\n').collect();
    let mut out: std::collections::BTreeSet<usize> = selected
        .iter()
        .copied()
        .filter(|&i| {
            i < lines.len() && matches!(lines[i].as_bytes().first(), Some(b'+') | Some(b'-'))
        })
        .collect();
    if out.is_empty() {
        return Vec::new();
    }

    let mut i = 0usize;
    while i < lines.len() {
        if !lines[i].starts_with("@@ ") {
            i += 1;
            continue;
        }
        let hunk_end = (i + 1..lines.len())
            .find(|&k| lines[k].starts_with("@@ ") || lines[k].starts_with("diff --git "))
            .unwrap_or(lines.len());
        let mut j = i + 1;
        while j < hunk_end {
            if lines[j].starts_with('-') {
                let m_start = j;
                while j < hunk_end && lines[j].starts_with('-') {
                    j += 1;
                }
                let m_end = j;
                let p_start = j;
                while j < hunk_end && lines[j].starts_with('+') {
                    j += 1;
                }
                let p_end = j;
                let m_len = m_end - m_start;
                let p_len = p_end - p_start;
                if m_len > 0 && p_len > 0 {
                    let sel_m: Vec<usize> = (0..m_len)
                        .filter(|&k| out.contains(&(m_start + k)))
                        .collect();
                    let sel_p: Vec<usize> = (0..p_len)
                        .filter(|&k| out.contains(&(p_start + k)))
                        .collect();
                    if !sel_p.is_empty() && sel_m.is_empty() {
                        if sel_p.len() == p_len {
                            for k in 0..m_len {
                                out.insert(m_start + k);
                            }
                        } else {
                            for &k in &sel_p {
                                if k < m_len {
                                    out.insert(m_start + k);
                                }
                            }
                        }
                    } else if !sel_m.is_empty() && sel_p.is_empty() {
                        if sel_m.len() == m_len {
                            for k in 0..p_len {
                                out.insert(p_start + k);
                            }
                        } else {
                            for &k in &sel_m {
                                if k < p_len {
                                    out.insert(p_start + k);
                                }
                            }
                        }
                    } else if !sel_m.is_empty() && !sel_p.is_empty() {
                        if sel_p.len() == p_len && sel_m.len() < m_len {
                            for k in 0..m_len {
                                out.insert(m_start + k);
                            }
                        }
                        if sel_m.len() == m_len && sel_p.len() < p_len {
                            for k in 0..p_len {
                                out.insert(p_start + k);
                            }
                        }
                    }
                }
            } else {
                j += 1;
            }
        }
        i = hunk_end;
    }

    out.into_iter().collect()
}

/// Discard one changed line from the working tree while keeping every other unstaged change.
pub fn discard_line(root: &str, diff: &str, selected: usize) -> Result<(), String> {
    let expanded = expand_discard_targets(diff, &[selected]);
    apply_lines_patch(root, diff, &expanded, false, true)
}

/// Apply one or more selected changed lines to the index.
pub fn stage_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    apply_lines_patch(root, diff, selected, true, false)
}

/// Remove one or more selected changed lines from the index.
pub fn unstage_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    let expanded = expand_discard_targets(diff, selected);
    apply_lines_patch(root, diff, &expanded, true, true)
}

/// Discard one or more selected changed lines from the working tree.
pub fn discard_lines(root: &str, diff: &str, selected: &[usize]) -> Result<(), String> {
    let expanded = expand_discard_targets(diff, selected);
    apply_lines_patch(root, diff, &expanded, false, true)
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
        if is_lfs_pointer(lines[start + 1..end].iter().filter_map(|line| line.get(1..))) {
            return Err("This file is stored with Git LFS, so its lines can't be used one by one. Use the whole file.".into());
        }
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
    let mut hunks_patch = String::new();
    let mut total_before = 0usize;
    let mut total_after = 0usize;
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
        let mut i = start + 1;
        while i < end {
            if lines[i].starts_with('-') {
                let m_start = i;
                while i < end && lines[i].starts_with('-') {
                    i += 1;
                }
                let m_end = i;
                let p_start = i;
                while i < end && lines[i].starts_with('+') {
                    i += 1;
                }
                let p_end = i;
                let m_len = m_end - m_start;
                let p_len = p_end - p_start;
                if reverse {
                    let all_p_selected = (0..p_len).all(|k| valid.contains(&(p_start + k)));
                    if p_len == 0 || all_p_selected {
                        for k in 0..m_len {
                            if valid.contains(&(m_start + k)) {
                                body.push_str(lines[m_start + k]);
                                body.push('\n');
                                before += 1;
                            }
                        }
                        for k in 0..p_len {
                            body.push_str(lines[p_start + k]);
                            body.push('\n');
                            after += 1;
                        }
                    } else {
                        // Partial reverse within a replacement block: place each restored `-` line
                        // right at its paired `+` line so `git apply --reverse` restores it in place.
                        for k in 0..p_len {
                            let p_idx = p_start + k;
                            if valid.contains(&p_idx) {
                                if k < m_len && valid.contains(&(m_start + k)) {
                                    body.push_str(lines[m_start + k]);
                                    body.push('\n');
                                    before += 1;
                                }
                                body.push_str(lines[p_idx]);
                                body.push('\n');
                                after += 1;
                            } else {
                                if k < m_len && valid.contains(&(m_start + k)) {
                                    body.push_str(lines[m_start + k]);
                                    body.push('\n');
                                    before += 1;
                                }
                                body.push(' ');
                                body.push_str(&lines[p_idx][1..]);
                                body.push('\n');
                                before += 1;
                                after += 1;
                            }
                        }
                        for k in p_len..m_len {
                            if valid.contains(&(m_start + k)) {
                                body.push_str(lines[m_start + k]);
                                body.push('\n');
                                before += 1;
                            }
                        }
                    }
                } else {
                    let has_sel_m = (0..m_len).any(|k| valid.contains(&(m_start + k)));
                    let all_m_selected = (0..m_len).all(|k| valid.contains(&(m_start + k)));
                    if p_len == 0 || !has_sel_m || all_m_selected {
                        for k in 0..m_len {
                            let m_idx = m_start + k;
                            before += 1;
                            if valid.contains(&m_idx) {
                                body.push_str(lines[m_idx]);
                            } else {
                                body.push(' ');
                                body.push_str(&lines[m_idx][1..]);
                                after += 1;
                            }
                            body.push('\n');
                        }
                        for k in 0..p_len {
                            let p_idx = p_start + k;
                            if valid.contains(&p_idx) {
                                body.push_str(lines[p_idx]);
                                body.push('\n');
                                after += 1;
                            }
                        }
                    } else {
                        // Partial forward stage within a replacement block: place each staged `+`
                        // line right after its paired `-` line so replacements stay in place.
                        for k in 0..m_len {
                            let m_idx = m_start + k;
                            before += 1;
                            if valid.contains(&m_idx) {
                                body.push_str(lines[m_idx]);
                                body.push('\n');
                                if k < p_len && valid.contains(&(p_start + k)) {
                                    body.push_str(lines[p_start + k]);
                                    body.push('\n');
                                    after += 1;
                                }
                            } else {
                                body.push(' ');
                                body.push_str(&lines[m_idx][1..]);
                                body.push('\n');
                                after += 1;
                                if k < p_len && valid.contains(&(p_start + k)) {
                                    body.push_str(lines[p_start + k]);
                                    body.push('\n');
                                    after += 1;
                                }
                            }
                        }
                        for k in m_len..p_len {
                            let p_idx = p_start + k;
                            if valid.contains(&p_idx) {
                                body.push_str(lines[p_idx]);
                                body.push('\n');
                                after += 1;
                            }
                        }
                    }
                }
                continue;
            }
            let line = lines[i];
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
                _ => {
                    i += 1;
                    continue;
                }
            }
            body.push('\n');
            i += 1;
        }
        let (source_count, target_count) = if reverse { (after, before) } else { (before, after) };
        let target = base + offset + isize::from(source_count == 0) - isize::from(target_count == 0);
        let (old, new) = if reverse { (target, base) } else { (base, target) };
        hunks_patch.push_str(&format!("@@ -{old},{before} +{new},{after} @@\n{body}"));
        total_before += before as usize;
        total_after += after as usize;
        offset += target_count - source_count;
    }
    let partial_on_both_sides = total_before > 0 && total_after > 0;
    let counterpart_old_hdr = lines[..header]
        .iter()
        .find_map(|l| l.strip_prefix("+++ "))
        .and_then(|rhs| {
            if let Some(rest) = rhs.strip_prefix("\"b/") {
                Some(format!("--- \"a/{rest}"))
            } else {
                rhs.strip_prefix("b/").map(|rest| format!("--- a/{rest}"))
            }
        });
    let counterpart_new_hdr = lines[..header]
        .iter()
        .find_map(|l| l.strip_prefix("--- "))
        .and_then(|rhs| {
            if let Some(rest) = rhs.strip_prefix("\"a/") {
                Some(format!("+++ \"b/{rest}"))
            } else {
                rhs.strip_prefix("a/").map(|rest| format!("+++ b/{rest}"))
            }
        });
    let mut patch = String::new();
    for &hdr_line in &lines[..header] {
        if partial_on_both_sides
            && (hdr_line.starts_with("new file mode ") || hdr_line.starts_with("deleted file mode "))
        {
            continue;
        }
        if partial_on_both_sides && hdr_line == "--- /dev/null" {
            if let Some(ref replacement) = counterpart_old_hdr {
                patch.push_str(replacement);
                patch.push('\n');
                continue;
            }
        }
        if partial_on_both_sides && hdr_line == "+++ /dev/null" {
            if let Some(ref replacement) = counterpart_new_hdr {
                patch.push_str(replacement);
                patch.push('\n');
                continue;
            }
        }
        patch.push_str(hdr_line);
        patch.push('\n');
    }
    patch.push_str(&hunks_patch);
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
    if lines
        .iter()
        .filter(|line| line.starts_with("diff --git "))
        .count()
        != 1
        || lines[..first].iter().any(|line| {
            ["old mode ", "new mode ", "rename from ", "copy from "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
    {
        return Err("Apply this change as a whole file.".into());
    }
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

fn unquote_git_path(raw: &str) -> String {
    if !(raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2) {
        return raw.to_owned();
    }
    let inner = &raw[1..raw.len() - 1];
    let bytes = inner.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
            match bytes[i] {
                b'a' => out.push(0x07),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0c),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'v' => out.push(0x0b),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'0'..=b'3' if i + 2 < bytes.len() => {
                    let o0 = bytes[i] - b'0';
                    let o1 = bytes[i + 1].wrapping_sub(b'0');
                    let o2 = bytes[i + 2].wrapping_sub(b'0');
                    if o1 < 8 && o2 < 8 {
                        out.push((o0 << 6) | (o1 << 3) | o2);
                        i += 2;
                    } else {
                        out.push(bytes[i]);
                    }
                }
                other => out.push(other),
            }
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn patch_target_paths(patch: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut in_header = true;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            in_header = true;
            continue;
        }
        if line.starts_with("@@ ") {
            in_header = false;
            continue;
        }
        if !in_header {
            continue;
        }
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
        let unquoted = unquote_git_path(raw);
        let cleaned = unquoted
            .strip_prefix("a/")
            .or_else(|| unquoted.strip_prefix("b/"))
            .unwrap_or(&unquoted);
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


fn quote_git_diff_path(prefix: &str, path: &str) -> String {
    let needs_quote = path
        .bytes()
        .any(|b| b == b'"' || b == b'\\' || b < 0x20 || b == 0x7f);
    if !needs_quote {
        return format!("{prefix}{path}");
    }
    let mut out = String::with_capacity(prefix.len() + path.len() + 4);
    out.push('"');
    out.push_str(prefix);
    for ch in path.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\{:03o}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Format an untracked (newly added) working-tree file as a standard unified diff
/// so Split, Inline, and Hunks views display every line as an addition against `/dev/null`.
pub fn format_untracked_file_diff(path: &str, text: &str) -> String {
    let a_path = quote_git_diff_path("a/", path);
    let b_path = quote_git_diff_path("b/", path);
    let mut out = format!(
        "diff --git {a_path} {b_path}\nnew file mode 100644\n--- /dev/null\n+++ {b_path}\n"
    );
    if text.is_empty() {
        return out;
    }
    let has_trailing_newline = text.ends_with('\n');
    let body = text.strip_suffix('\n').unwrap_or(text);
    let lines: Vec<&str> = body.split('\n').collect();
    out.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
    for line in lines {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    if !has_trailing_newline {
        out.push_str("\\ No newline at end of file\n");
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunkUnit {
    pub id: String,
    pub path: String,
    pub old_path: Option<String>,
    pub header_lines: Vec<String>,
    pub hunk_header: String,
    pub old_start: isize,
    pub old_count: isize,
    pub new_start: isize,
    pub new_count: isize,
    pub body: String,
    pub whole_file: bool,
}

fn parse_hunk_range_header(line: &str) -> Option<(isize, isize, isize, isize)> {
    let mut parts = line.split_whitespace().skip(1);
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let parse_pair = |s: &str| -> Option<(isize, isize)> {
        let (start, count) = s.split_once(',').unwrap_or((s, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let (os, oc) = parse_pair(old_part)?;
    let (ns, nc) = parse_pair(new_part)?;
    Some((os, oc, ns, nc))
}

/// The staged changes, in the form that `extract_diff_hunks` reads.
pub fn staged_compose_diff(root: &str) -> Result<String, String> {
    compose_diff(root, &["diff", "--cached"], &["--"])
}

/// The changes one commit made, in the form that `extract_diff_hunks` reads.
pub fn commit_compose_diff(root: &str, sha: &str) -> Result<String, String> {
    compose_diff(root, &["show", "--format=", "--diff-merges=first-parent"], &["--end-of-options", sha, "--"])
}

fn compose_diff(root: &str, command: &[&str], target: &[&str]) -> Result<String, String> {
    let mut args = vec!["-c", "core.quotePath=false"];
    args.extend_from_slice(command);
    args.extend(["--no-ext-diff", "--no-textconv", "--no-color", "--src-prefix=a/", "--dst-prefix=b/"]);
    args.extend_from_slice(target);
    git_output(root, &args).map(|(diff, _)| diff)
}

/// Split a unified diff (plus any untracked/binary files in `all_files`) into numbered hunk units
/// (`H1`, `H2`, ...) so AI Compose/Recompose can group individual hunks across commits.
pub fn extract_diff_hunks(diff: &str, all_files: &[String]) -> Vec<DiffHunkUnit> {
    let lines: Vec<&str> = diff.split_terminator('\n').collect();
    let mut file_starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| l.starts_with("diff --git ").then_some(i))
        .collect();
    file_starts.push(lines.len());

    let mut units = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut next_id = 1usize;

    for win in file_starts.windows(2) {
        let section = &lines[win[0]..win[1]];
        if section.is_empty() {
            continue;
        }
        let first_hunk = section
            .iter()
            .position(|l| l.starts_with("@@ -"))
            .unwrap_or(section.len());
        let header_slice = &section[..first_hunk];
        let header_text = header_slice.join("\n");
        let rename_from = header_slice
            .iter()
            .find_map(|l| l.strip_prefix("rename from ").map(unquote_git_path));
        let rename_or_copy_to = header_slice.iter().find_map(|l| {
            l.strip_prefix("rename to ")
                .or_else(|| l.strip_prefix("copy to "))
                .map(unquote_git_path)
        });
        let path = rename_or_copy_to
            .or_else(|| {
                header_slice
                    .iter()
                    .find_map(|l| {
                        // Git ends the line with a tab when the name contains a space.
                        let rhs = l.strip_prefix("+++ ")?;
                        let rhs = rhs.strip_suffix('\t').unwrap_or(rhs);
                        if rhs == "/dev/null" {
                            return None;
                        }
                        let unq = unquote_git_path(rhs);
                        unq.strip_prefix("b/").map(str::to_string)
                    })
                    .or_else(|| patch_target_paths(&header_text).into_iter().next())
            })
            .or_else(|| {
                if let Some(rest) = section[0].strip_prefix("diff --git \"") {
                    let bytes = rest.as_bytes();
                    let mut i = 0;
                    let mut escaped = false;
                    while i < bytes.len() {
                        if escaped {
                            escaped = false;
                        } else if bytes[i] == b'\\' {
                            escaped = true;
                        } else if bytes[i] == b'"' {
                            break;
                        }
                        i += 1;
                    }
                    let after_first = rest.get(i + 1..)?.trim_start();
                    if after_first.starts_with('"') {
                        let unquoted = unquote_git_path(after_first);
                        return unquoted.strip_prefix("b/").map(str::to_string);
                    }
                    return after_first.strip_prefix("b/").map(str::to_string);
                }
                let rest = section[0].strip_prefix("diff --git a/")?;
                if rest.len() >= 3 && (rest.len() - 3) % 2 == 0 {
                    let mid = (rest.len() - 3) / 2;
                    if rest.is_char_boundary(mid)
                        && rest.as_bytes().get(mid..mid + 3) == Some(b" b/")
                        && rest[..mid] == rest[mid + 3..]
                    {
                        return Some(rest[..mid].to_string());
                    }
                }
                rest.split(" b/").last().map(str::to_string)
            })
            .unwrap_or_default();
        if path.is_empty() {
            continue;
        }
        seen_paths.insert(path.clone());
        let old_path = rename_from.filter(|old| old != &path);
        if let Some(ref old) = old_path {
            seen_paths.insert(old.clone());
        }

        let header_lines: Vec<String> = header_slice
            .iter()
            .filter(|l| {
                [
                    "diff --git ",
                    "--- ",
                    "+++ ",
                    "new file mode ",
                    "deleted file mode ",
                ]
                .iter()
                .any(|p| l.starts_with(p))
            })
            .map(|l| (*l).to_string())
            .collect();

        let force_whole_file = header_slice.iter().any(|l| {
            [
                "old mode ",
                "new mode ",
                "rename from ",
                "copy from ",
                "Binary files ",
                "GIT binary patch",
            ]
            .iter()
            .any(|p| l.starts_with(p))
                || (l.starts_with("index ")
                    && (l.ends_with(" 160000") || l.ends_with(" 120000")))
        });
        let is_new_or_deleted = header_slice.iter().any(|l| {
            l.starts_with("new file mode ") || l.starts_with("deleted file mode ")
        });

        let mut hunk_starts: Vec<usize> = section
            .iter()
            .enumerate()
            .filter_map(|(i, l)| l.starts_with("@@ -").then_some(i))
            .collect();

        // Text that is not UTF-8 was altered when the diff was read, so its lines cannot be
        // committed separately without damaging the file.
        let altered = section[first_hunk..].iter().any(|l| l.contains(char::REPLACEMENT_CHARACTER));
        if hunk_starts.is_empty() || force_whole_file || is_new_or_deleted || altered {
            let (hunk_header, body) = if let Some(&hs) = hunk_starts.first() {
                let b = section[hs + 1..].join("\n");
                (
                    section[hs].to_string(),
                    if b.is_empty() { b } else { format!("{b}\n") },
                )
            } else {
                ("(whole file)".to_string(), String::new())
            };
            units.push(DiffHunkUnit {
                id: format!("H{next_id}"),
                path,
                old_path,
                header_lines,
                hunk_header,
                old_start: 0,
                old_count: 0,
                new_start: 0,
                new_count: 0,
                body,
                whole_file: true,
            });
            next_id += 1;
            continue;
        }

        hunk_starts.push(section.len());
        for hw in hunk_starts.windows(2) {
            let hs = hw[0];
            let he = hw[1];
            let hline = section[hs];
            let Some((os, oc, ns, nc)) = parse_hunk_range_header(hline) else {
                continue;
            };
            let mut body = section[hs + 1..he].join("\n");
            if !body.is_empty() {
                body.push('\n');
            }
            units.push(DiffHunkUnit {
                id: format!("H{next_id}"),
                path: path.clone(),
                old_path: None,
                header_lines: header_lines.clone(),
                hunk_header: hline.to_string(),
                old_start: os,
                old_count: oc,
                new_start: ns,
                new_count: nc,
                body,
                whole_file: false,
            });
            next_id += 1;
        }
    }

    for f in all_files {
        if !f.ends_with('/') && !seen_paths.contains(f) {
            units.push(DiffHunkUnit {
                id: format!("H{next_id}"),
                path: f.clone(),
                old_path: None,
                header_lines: Vec::new(),
                hunk_header: "(whole file)".into(),
                old_start: 0,
                old_count: 0,
                new_start: 0,
                new_count: 0,
                body: String::new(),
                whole_file: true,
            });
            next_id += 1;
        }
    }

    units
}

pub fn format_annotated_hunks_diff(hunks: &[DiffHunkUnit]) -> String {
    let mut out = String::new();
    for h in hunks {
        out.push_str(&format!("[{}] {} {}\n", h.id, h.path, h.hunk_header));
        if !h.body.is_empty() {
            out.push_str(&h.body);
        }
        out.push('\n');
    }
    out
}

/// Apply a sequence of AI-composed commits by staging each group's exact hunks (or whole files
/// for binary/new/deleted/mode-only entries) and committing.
/// When `recompose_head` is false, operates strictly on currently staged changes (leaving any
/// unstaged or untracked working-tree edits untouched).
/// When `recompose_head` is true, first verifies the working tree is clean, HEAD is a single-parent
/// (non-merge) commit, and resets `HEAD` back to `HEAD~1` (mixed) so the old commit's changes are
/// split across the new commits. If no commits succeed after resetting, restores the original HEAD.
#[cfg(test)]
pub fn apply_composed_hunk_commits(
    root: &str,
    all_hunks: &[DiffHunkUnit],
    commits: &[(String, String, Vec<String>)],
    recompose_head: bool,
    no_verify: bool,
) -> Result<usize, String> {
    let mut committed_deltas = std::collections::HashMap::new();
    apply_composed_hunk_commits_with_state(
        root,
        all_hunks,
        commits,
        recompose_head,
        no_verify,
        false,
        &mut committed_deltas,
    )
}

pub fn apply_composed_hunk_commits_with_state(
    root: &str,
    all_hunks: &[DiffHunkUnit],
    commits: &[(String, String, Vec<String>)],
    recompose_head: bool,
    no_verify: bool,
    restore_remaining_index: bool,
    committed_deltas: &mut std::collections::HashMap<String, Vec<(isize, isize)>>,
) -> Result<usize, String> {
    hidden::keeping_marks(root, || {
        split_commits(root, all_hunks, commits, recompose_head, no_verify, restore_remaining_index, committed_deltas)
    })
}

fn split_commits(
    root: &str,
    all_hunks: &[DiffHunkUnit],
    commits: &[(String, String, Vec<String>)],
    recompose_head: bool,
    no_verify: bool,
    restore_remaining_index: bool,
    committed_deltas: &mut std::collections::HashMap<String, Vec<(isize, isize)>>,
) -> Result<usize, String> {
    if commits.is_empty() {
        return Err("No commits to apply.".into());
    }
    guard_history_operation(root)?;
    let orig_head = staged_review_head(root)?;
    if recompose_head && orig_head.is_none() {
        return Err("No commit to recompose.".into());
    }
    let mut seen = std::collections::HashSet::new();
    for (summary, _, ids) in commits {
        if summary.trim().is_empty() || ids.is_empty()
            || ids.iter().any(|id| !seen.insert(id) || !all_hunks.iter().any(|h| h.id == *id))
        {
            return Err("Invalid or duplicate commit group. Generate a fresh plan.".into());
        }
    }

    // Snapshot the original staged index tree so we can restore it intact on failure
    // (or preserve remaining staged commits when committing one group individually).
    let orig_index_tree = if !recompose_head {
        Some(git_output(root, &["write-tree"])?.0.trim().to_owned())
    } else {
        None
    };

    // Snapshot exact index entries (mode + blob SHA) for whole-file units (and rename old_paths)
    // BEFORE resetting the index. The files can have edits that are not staged, or that Git
    // doesn't show, and a sparse checkout doesn't have all of them.
    let mut staged_whole_entries: std::collections::HashMap<String, Option<(String, String)>> =
        std::collections::HashMap::new();
    {
        let mut snapshot_path = |p: &str| -> Result<(), String> {
            if staged_whole_entries.contains_key(p) {
                return Ok(());
            }
            let (out, _) = git_output(
                root,
                &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", p],
            )?;
            let entry = out.split('\0').find_map(|rec| {
                let (meta, rec_path) = rec.split_once('\t')?;
                if rec_path != p {
                    return None;
                }
                let mut parts = meta.split_whitespace();
                let mode = parts.next()?;
                let sha = parts.next()?;
                let stage = parts.next()?;
                (stage == "0").then(|| (mode.to_string(), sha.to_string()))
            });
            staged_whole_entries.insert(p.to_string(), entry);
            Ok(())
        };
        for unit in all_hunks.iter().filter(|u| u.whole_file) {
            snapshot_path(&unit.path)?;
            if let Some(ref old) = unit.old_path {
                snapshot_path(old)?;
            }
        }
    }

    if recompose_head {
        let status = run(root, &["status", "--porcelain"])?;
        if !status.trim().is_empty() {
            return Err(
                "Clean or stash your uncommitted changes before recomposing HEAD.".into(),
            );
        }
        let parents_line = run(root, &["rev-list", "--parents", "-n", "1", "HEAD"])
            .map_err(|_| "Cannot inspect HEAD parents before recomposing.".to_string())?;
        let parent_count = parents_line.split_whitespace().count().saturating_sub(1);
        if parent_count == 0 {
            return Err("Cannot recompose the initial root commit.".into());
        }
        if parent_count > 1 {
            return Err("Cannot automatically recompose a merge commit.".into());
        }
        run(root, &["reset", "--mixed", "HEAD~1"])?;
    } else if orig_head.is_some() {
        // Clear any pre-staged index entries so only each group's hunks enter its commit.
        run(root, &["reset", "HEAD", "--"])?;
    } else {
        // Unborn branch (no HEAD yet): clear index entries without requiring HEAD.
        run(root, &["read-tree", "--empty"])?;
    }

    let hunk_map: std::collections::HashMap<&str, &DiffHunkUnit> =
        all_hunks.iter().map(|h| (h.id.as_str(), h)).collect();
    let mut created = 0usize;

    let rollback_if_needed = |created: usize| -> Result<(), String> {
        if recompose_head {
            if created == 0 {
                if let Some(ref sha) = orig_head {
                    // A failed hook or editor may have changed files after preflight.
                    run(root, &["reset", "--mixed", "--no-recurse-submodules", sha])
                        .map_err(|e| format!("Could not restore commit {sha}. Working files preserved. {e}"))?;
                }
            }
        } else if let Some(ref tree) = orig_index_tree {
            // Always restore the original index tree on failure so remaining staged hunks
            // (for commits 1..N or 2..N) are never wiped after an earlier commit succeeded.
            run(root, &["read-tree", "-i", "-m", tree])
                .map_err(|e| format!("Could not restore staged tree {tree} after {created} commits. {e}"))?;
        }
        Ok(())
    };

    let format_partial_err = |created: usize, summary: &str, err: String| -> String {
        if created > 0 {
            format!("Created {created} commit(s), then failed on \"{summary}\": {err}")
        } else {
            err
        }
    };

    for (summary, body, hunk_ids) in commits {
        let summary = summary.trim();
        if summary.is_empty() || hunk_ids.is_empty() {
            continue;
        }
        let mut whole_paths: Vec<&str> = Vec::new();
        let mut patch_hunks_by_file: std::collections::BTreeMap<&str, Vec<&DiffHunkUnit>> =
            std::collections::BTreeMap::new();
        for hid in hunk_ids {
            let Some(&unit) = hunk_map.get(hid.as_str()) else {
                continue;
            };
            if unit.whole_file {
                if let Some(ref old) = unit.old_path {
                    if !whole_paths.contains(&old.as_str()) {
                        whole_paths.push(old.as_str());
                    }
                }
                if !whole_paths.contains(&unit.path.as_str()) {
                    whole_paths.push(unit.path.as_str());
                }
            } else {
                patch_hunks_by_file
                    .entry(unit.path.as_str())
                    .or_default()
                    .push(unit);
            }
        }

        for path in &whole_paths {
            let res = match staged_whole_entries.get(*path).and_then(|e| e.as_ref()) {
                Some((mode, sha)) => run(root, &["update-index", "--add", "--replace", "--cacheinfo", mode, sha, path]),
                None => run(root, &["update-index", "--force-remove", "--", path]),
            };
            if let Err(err) = res {
                rollback_if_needed(created)?;
                return Err(format_partial_err(created, summary, err));
            }
        }

        let mut applied_this_commit: Vec<(String, isize, isize)> = Vec::new();
        for (path, mut file_hunks) in patch_hunks_by_file {
            file_hunks.sort_by_key(|h| h.old_start);
            let mut patch = String::new();
            for hdr in &file_hunks[0].header_lines {
                patch.push_str(hdr);
                patch.push('\n');
            }
            let prev_list = committed_deltas.get(path);
            let mut running_delta: isize = 0;
            for h in &file_hunks {
                let prev_shift: isize = prev_list
                    .map(|list| {
                        list.iter()
                            .filter(|&&(os, _)| os < h.old_start)
                            .map(|&(_, delta)| delta)
                            .sum()
                    })
                    .unwrap_or(0);
                let old = h.old_start + prev_shift;
                let new = old
                    + running_delta
                    + isize::from(h.old_count == 0)
                    - isize::from(h.new_count == 0);
                patch.push_str(&format!(
                    "@@ -{old},{} +{new},{} @@\n{}",
                    h.old_count, h.new_count, h.body
                ));
                let delta = h.new_count - h.old_count;
                running_delta += delta;
                applied_this_commit.push((path.to_string(), h.old_start, delta));
            }
            if let Err(err) = apply_patch(root, &patch, true, false) {
                rollback_if_needed(created)?;
                return Err(format_partial_err(created, summary, err));
            }
        }

        let staged = match run(root, &["diff", "--cached", "--name-only"]) {
            Ok(s) => s,
            Err(err) => {
                rollback_if_needed(created)?;
                return Err(format_partial_err(created, summary, err));
            }
        };
        if staged.trim().is_empty() {
            continue;
        }
        let mut commit_args = vec!["commit"];
        if no_verify {
            commit_args.push("--no-verify");
        }
        commit_args.extend(["-m", summary]);
        let body_trimmed = body.trim();
        if !body_trimmed.is_empty() {
            commit_args.extend(["-m", body_trimmed]);
        }
        if let Err(err) = run(root, &commit_args) {
            rollback_if_needed(created)?;
            return Err(format_partial_err(created, summary, err));
        }
        for (path, os, delta) in applied_this_commit {
            committed_deltas.entry(path).or_default().push((os, delta));
        }
        created += 1;
    }
    if created == 0 {
        rollback_if_needed(created)?;
        return Err("No changes were staged for the selected commit groups.".into());
    }
    if restore_remaining_index && !recompose_head {
        if let Some(ref tree) = orig_index_tree {
            run(root, &["read-tree", "-i", "-m", tree])?;
        }
    }
    Ok(created)
}

#[cfg(test)]
pub fn apply_composed_commits(
    root: &str,
    commits: &[(String, String, Vec<String>)],
    recompose_head: bool,
) -> Result<usize, String> {
    let mut all_hunks = Vec::new();
    let mut mapped = Vec::new();
    let mut next_id = 1usize;
    for (summary, body, files) in commits {
        let mut ids = Vec::new();
        for f in files {
            let id = format!("H{next_id}");
            next_id += 1;
            all_hunks.push(DiffHunkUnit {
                id: id.clone(),
                path: f.clone(),
                old_path: None,
                header_lines: Vec::new(),
                hunk_header: "(whole file)".into(),
                old_start: 0,
                old_count: 0,
                new_start: 0,
                new_count: 0,
                body: String::new(),
                whole_file: true,
            });
            ids.push(id);
        }
        mapped.push((summary.clone(), body.clone(), ids));
    }
    apply_composed_hunk_commits(root, &all_hunks, &mapped, recompose_head, false)
}

#[cfg(test)]
mod line_tests;
#[cfg(test)]
pub(crate) mod ops_tests;
#[cfg(test)]
pub(crate) mod patch_tests;
#[cfg(test)]
mod compose_tests;

mod preview;
pub(crate) use preview::impact;
