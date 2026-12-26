//! What an AI needs to know about a stopped merge or rebase, and applying its answers safely.

use super::*;
use std::collections::HashSet;

pub struct ConflictContext {
    pub operation: Option<PendingOperation>,
    pub head: Option<String>,
    /// The commit being applied now, for people.
    pub step: String,
    /// What is happening, and what "ours" and "theirs" mean here.
    pub overview: String,
    /// Commit messages of both sides.
    pub history: String,
    pub files: Vec<ConflictFile>,
    /// Conflicts that only a person can resolve: (path, reason).
    pub left: Vec<(String, String)>,
    /// Changes of both sides in files without a conflict: (path, patch).
    pub related: Vec<(String, String)>,
    /// The newest commit of each side. The AI may look at these and what came before them.
    pub tips: Vec<String>,
}

#[derive(Clone)]
pub struct ConflictFile {
    pub path: String,
    pub body: ConflictBody,
    /// How each side changed the file.
    pub changes: String,
}

#[derive(Clone)]
pub enum ConflictBody {
    /// Text with conflict markers. Each conflict gets its own answer.
    Text(Box<ConflictEdit>),
    /// Only one whole side can be taken.
    Sides(SideChoice),
}

#[derive(Clone, Debug)]
pub struct SideChoice {
    path: String,
    stages: Vec<u8>,
    work: Option<String>,
    pub ours: String,
    pub theirs: String,
    submodule: bool,
}

/// A change to a file that Git merged without a conflict.
#[derive(Clone, Debug)]
pub struct FollowUp {
    pub path: String,
    pub text: String,
    eol: &'static str,
    original: String,
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const DIFF: [&str; 5] = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--submodule=short"];

fn read_state(root: &str, name: &str) -> Option<String> {
    let text = std::fs::read(git_state_path(root, name).ok()?).ok()?;
    Some(String::from_utf8_lossy(&text).trim().to_owned()).filter(|text| !text.is_empty())
}

fn commit(root: &str, revision: &str) -> Option<String> {
    let (id, _) = git_output(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{revision}^{{commit}}")]).ok()?;
    Some(id.trim().to_owned()).filter(|id| !id.is_empty())
}

fn describe(root: &str, revision: &str) -> String {
    git_output(root, &["show", "-s", "--no-show-signature", "--no-color", "--format=%h %s", "--end-of-options", revision])
        .map_or_else(|_| revision.into(), |(text, _)| text.trim().to_owned())
}

/// What an unfinished operation is doing, in the words shown to the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OperationState {
    pub title: String,
    /// What each side of a conflict holds.
    pub current: String,
    pub incoming: String,
}

pub(super) fn operation_state(root: &str, operation: PendingOperation) -> OperationState {
    let branch = current_branch(root).unwrap_or_else(|| "a detached HEAD".into());
    let applied = |name| commit(root, name).map_or_else(|| "a commit".into(), |id| describe(root, &id));
    match operation {
        PendingOperation::Merge => {
            // Git writes "Merge branch 'topic' into main".
            let message = read_state(root, "MERGE_MSG").unwrap_or_default();
            let incoming = message
                .lines()
                .next()
                .filter(|line| line.starts_with("Merge "))
                .and_then(|line| line.split('\'').nth(1))
                .map_or_else(|| applied("MERGE_HEAD"), str::to_owned);
            OperationState { title: format!("Merging {incoming} into {branch}"), current: branch, incoming }
        }
        PendingOperation::Rebase => {
            let either = |merge: &str, apply: &str| {
                read_state(root, &format!("rebase-merge/{merge}")).or_else(|| read_state(root, &format!("rebase-apply/{apply}")))
            };
            let name = operation_start(root, operation).map_or("a branch".into(), |(_, branch)| branch);
            let onto = either("onto", "onto").map_or("another commit".into(), |id| describe(root, &id));
            let step = either("msgnum", "next").zip(either("end", "last"));
            let step = step.map_or(String::new(), |(step, all)| format!(", commit {step} of {all}"));
            OperationState {
                title: format!("Rebasing {name}{step}"),
                current: format!("{onto}, and the commits already rebased"),
                incoming: applied("REBASE_HEAD"),
            }
        }
        PendingOperation::CherryPick => {
            let incoming = applied("CHERRY_PICK_HEAD");
            OperationState { title: format!("Cherry-picking onto {branch}"), current: branch, incoming }
        }
        PendingOperation::Revert => OperationState {
            title: format!("Reverting a commit on {branch}"),
            current: branch,
            incoming: format!("The code before {}", applied("REVERT_HEAD")),
        },
        PendingOperation::Patch => OperationState {
            title: format!("Applying a patch to {branch}"),
            current: branch,
            incoming: "The patched code".into(),
        },
    }
}

struct Sides {
    step: String,
    overview: String,
    /// The commits (from, to) of each side.
    ours: Option<(String, String)>,
    theirs: Option<(String, String)>,
}

fn sides(root: &str, operation: Option<PendingOperation>) -> Sides {
    let branch = current_branch(root).unwrap_or_else(|| "a detached HEAD".into());
    let head = head_sha(root).unwrap_or_else(|| EMPTY_TREE.into());
    let single = |name: &str| commit(root, name).map(|id| (commit(root, &format!("{id}^1")).unwrap_or_else(|| EMPTY_TREE.into()), id));
    // What the current side changed since it and the applied commit parted.
    let since = |base: &str| {
        let (fork, _) = git_output(root, &["merge-base", "--", &head, base]).ok()?;
        Some((fork.lines().next()?.to_owned(), head.clone()))
    };
    match operation {
        Some(PendingOperation::Merge) => {
            let theirs = commit(root, "MERGE_HEAD");
            let message = read_state(root, "MERGE_MSG").unwrap_or_default();
            let title = message.lines().next().unwrap_or("Merge").to_owned();
            let ours = theirs.as_deref().and_then(&since);
            Sides {
                overview: format!("A merge into branch {branch} stopped at conflicts. Git describes it as: {title}\nOURS is {branch}, the branch being merged into. THEIRS is the branch being merged in. Both sides' work must survive unless one clearly replaces the other."),
                step: title,
                theirs: ours.as_ref().zip(theirs).map(|((fork, _), theirs)| (fork.clone(), theirs)),
                ours,
            }
        }
        Some(PendingOperation::Rebase) => {
            let theirs = single("REBASE_HEAD");
            let name = operation_start(root, PendingOperation::Rebase).map_or("the branch".into(), |(_, branch)| branch);
            let onto = ["rebase-merge/onto", "rebase-apply/onto"].iter().find_map(|name| read_state(root, name));
            let number = |names: [&str; 2]| names.iter().find_map(|name| read_state(root, name));
            let position = number(["rebase-merge/msgnum", "rebase-apply/next"])
                .zip(number(["rebase-merge/end", "rebase-apply/last"]))
                .map_or(String::new(), |(step, all)| format!(" (step {step} of {all})"));
            let applied = theirs.as_ref().map_or("a commit".into(), |(_, id)| describe(root, id));
            let onto = onto.map_or("another commit".into(), |id| describe(root, &id));
            let todo = read_state(root, "rebase-merge/git-rebase-todo").unwrap_or_default();
            let todo: Vec<&str> = todo.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#')).take(40).collect();
            let later = if todo.is_empty() { "None.".into() } else { todo.join("\n") };
            Sides {
                overview: format!("Branch {name} is being rebased onto {onto}. The rebase stopped at commit {applied}{position}.\nIn a rebase the names are swapped: OURS is the new base together with the commits already replayed. THEIRS is the one commit of {name} being replayed now. The result must be the new base plus only what THEIRS intended. Do not add changes that belong to later commits.\nCommits still to be replayed after this one:\n{later}"),
                step: format!("{applied}{position}"),
                ours: theirs.as_ref().and_then(|(parent, _)| since(parent)),
                theirs,
            }
        }
        Some(PendingOperation::CherryPick) => {
            let theirs = single("CHERRY_PICK_HEAD");
            let applied = theirs.as_ref().map_or("a commit".into(), |(_, id)| describe(root, id));
            Sides {
                overview: format!("Commit {applied} is being cherry-picked onto {branch}.\nOURS is {branch}. THEIRS is the picked commit. The result must be {branch} plus only what that commit changed, not other work it was built on."),
                step: applied,
                ours: theirs.as_ref().and_then(|(parent, _)| since(parent)),
                theirs,
            }
        }
        Some(PendingOperation::Revert) => {
            let reverted = single("REVERT_HEAD");
            let applied = reverted.as_ref().map_or("a commit".into(), |(_, id)| describe(root, id));
            Sides {
                overview: format!("Commit {applied} is being reverted on {branch}.\nOURS is {branch}. THEIRS is the state from before that commit. The result must remove what that commit did and keep all later work."),
                step: format!("Revert of {applied}"),
                ours: reverted.as_ref().and_then(|(_, id)| since(id)),
                theirs: reverted.map(|(parent, id)| (id, parent)),
            }
        }
        Some(PendingOperation::Patch) => {
            let message = read_state(root, "rebase-apply/final-commit").unwrap_or_default();
            Sides {
                overview: format!("A patch is being applied to {branch}.\nOURS is {branch}. THEIRS is the patched version. The patch's message:\n{message}"),
                step: message.lines().next().unwrap_or("Patch").into(),
                ours: None,
                theirs: None,
            }
        }
        None => {
            let message = read_state(root, "SQUASH_MSG").unwrap_or_default();
            Sides {
                overview: format!("Changes applied to {branch} (a stash, a squash merge, or a pick without a commit) conflict with it.\nOURS is {branch}. THEIRS is the applied change. Keep both intentions.\n{message}"),
                step: "Applied changes".into(),
                ours: None,
                theirs: None,
            }
        }
    }
}

/// Unmerged entries by path: (mode, id) of the base, ours and theirs.
type Stages = [Option<(String, String)>; 3];

fn unmerged(root: &str) -> Result<Vec<(String, Stages)>, String> {
    let (list, _) = git_bytes(root, &["ls-files", "--unmerged", "-z"])?;
    let mut found: Vec<(String, Stages)> = Vec::new();
    for record in list.split(|&byte| byte == 0).filter(|record| !record.is_empty()) {
        // Paths that are not UTF-8 are reported by the caller.
        let Ok(record) = std::str::from_utf8(record) else { continue };
        let Some((meta, path)) = record.split_once('\t') else { continue };
        let [mode, id, stage] = meta.split(' ').collect::<Vec<_>>()[..] else { continue };
        let Some(stage) = stage.parse::<usize>().ok().filter(|stage| (1..=3).contains(stage)) else { continue };
        if found.last().is_none_or(|(last, _)| last != path) {
            found.push((path.into(), Stages::default()));
        }
        if let Some((_, stages)) = found.last_mut() {
            stages[stage - 1] = Some((mode.into(), id.into()));
        }
    }
    Ok(found)
}

/// The id of the file in the working tree. `None` when there is no file.
fn work_id(root: &str, path: &str) -> Result<Option<String>, String> {
    match Path::new(root).join(path).symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(found) if found.is_file() => {
            let (id, _) = git_output(root, &["hash-object", "--", path])?;
            Ok(Some(id.trim().to_owned()))
        }
        _ => Err("It is not a regular file.".into()),
    }
}

fn describe_side(root: &str, side: Option<&(String, String)>, other: &str) -> String {
    let Some((mode, id)) = side else { return format!("The file does not exist on this side, so taking it deletes the file.{other}") };
    if mode == "160000" {
        return format!("Submodule at commit {id}");
    }
    match git_bytes(root, &["cat-file", "blob", id]) {
        Ok((bytes, _)) => match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => shorten(&text, 20_000),
            Ok(text) => format!("Binary file, {} bytes", text.len()),
            Err(error) => format!("Binary file, {} bytes", error.as_bytes().len()),
        },
        Err(error) => format!("Unreadable: {error}"),
    }
}

/// Cuts text at a line end and says so.
/// Every shortened text ends with this.
pub const SHORTENED: &str = "more bytes left out ...]";

pub fn shorten(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.into();
    }
    let cut = &text[..text.floor_char_boundary(limit)];
    let cut = cut.rfind('\n').map_or(cut, |end| &cut[..end]);
    format!("{cut}\n[... {} {SHORTENED}", text.len() - cut.len())
}

fn file_changes(root: &str, [base, ours, theirs]: &Stages) -> String {
    let Some((_, base)) = base.as_ref().filter(|(mode, _)| mode != "160000") else {
        return String::new();
    };
    let mut text = String::new();
    for (name, side) in [("OURS", ours), ("THEIRS", theirs)] {
        let Some((_, id)) = side.as_ref().filter(|(mode, _)| mode != "160000") else { continue };
        let args: Vec<&str> = DIFF.into_iter().chain([base.as_str(), id]).collect();
        if let Ok((patch, _)) = git_output(root, &args) {
            // The header only names the two versions by id.
            let hunks = patch.find("\n@@").map_or("", |start| &patch[start + 1..]);
            text.push_str(&format!("Changes {name} made since the common version:\n{hunks}\n"));
        }
    }
    text
}

fn classify(root: &str, path: &str, stages: &Stages) -> Result<ConflictBody, String> {
    let [_, ours, theirs] = stages;
    let mode = |side: &Option<(String, String)>| side.as_ref().map_or(String::new(), |(mode, _)| mode.clone());
    if stages.iter().any(|side| mode(side) == "120000") {
        return Err("It is a symbolic link.".into());
    }
    let submodule = stages.iter().any(|side| mode(side) == "160000");
    let raw = ConflictEdit::stages(root, path)?;
    let mut work = None;
    if !submodule {
        if ours.is_some() && theirs.is_some() {
            if let Ok(edit) = ConflictEdit::open(root, path.into()) {
                if edit.total_hunks() > 0 {
                    return Ok(ConflictBody::Text(Box::new(edit)));
                }
            }
        }
        work = work_id(root, path)?;
        // Taking a side replaces the file, which would lose anything done by hand.
        if work.as_ref().is_some_and(|work| !stages.iter().flatten().any(|(_, id)| id == work)) {
            return Err("It was already edited. Check it and stage it yourself.".into());
        }
    }
    let note = |other: &Option<(String, String)>| if other.is_some() { " The other side still has it." } else { "" };
    Ok(ConflictBody::Sides(SideChoice {
        path: path.into(),
        stages: raw,
        work,
        ours: describe_side(root, ours.as_ref(), note(theirs)),
        theirs: describe_side(root, theirs.as_ref(), note(ours)),
        submodule,
    }))
}

fn words(text: &str) -> HashSet<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|word| word.len() >= 4).collect()
}

/// Patches of the files without a conflict, those that share the most names with the conflicts first.
fn related_changes(root: &str, sides: &Sides, conflicts: &[ConflictFile]) -> Vec<(String, String)> {
    let mut names: HashSet<&str> = HashSet::new();
    for file in conflicts {
        match &file.body {
            ConflictBody::Text(edit) => {
                for segment in &edit.segments {
                    if let ConflictSegment::Conflict(hunk) = segment {
                        names.extend(hunk.ours.iter().chain(&hunk.theirs).flat_map(|line| words(line)));
                    }
                }
            }
            ConflictBody::Sides(side) => names.extend(words(&side.ours).into_iter().chain(words(&side.theirs))),
        }
    }
    let skip: Vec<String> = conflicts.iter().map(|file| format!(":(top,exclude,literal){}", file.path)).collect();
    let mut found = Vec::new();
    for (side, range) in [("THEIRS", &sides.theirs), ("OURS", &sides.ours)] {
        let Some((from, to)) = range else { continue };
        let mut args: Vec<&str> = DIFF.to_vec();
        args.extend(["--no-renames", "--end-of-options", from, to, "--", "."]);
        args.extend(skip.iter().map(String::as_str));
        let Ok((patch, _)) = git_output(root, &args) else { continue };
        for part in format!("\n{patch}").split("\ndiff --git ").skip(1) {
            let path = part.lines().find_map(|line| line.strip_prefix("+++ b/").or_else(|| line.strip_prefix("--- a/")));
            let path = path.unwrap_or(part.lines().next().unwrap_or("")).trim_end_matches('\t').to_owned();
            let score = words(part).intersection(&names).count();
            found.push((score, format!("{path} (changed by {side})"), part.split_once('\n').map_or("", |(_, rest)| rest).to_owned()));
        }
    }
    found.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, title, patch)| (title, patch)).collect()
}

fn history(root: &str, sides: &Sides, paths: &[&str]) -> String {
    let mut text = String::new();
    for (name, range) in [("OURS", &sides.ours), ("THEIRS", &sides.theirs)] {
        let Some((from, to)) = range else { continue };
        let revert = git_output(root, &["merge-base", "--is-ancestor", to, from]).is_ok();
        let range = if from == EMPTY_TREE { to.clone() } else if revert { format!("{to}..{from}") } else { format!("{from}..{to}") };
        let log = |format: &str, limit: &str, paths: &[&str]| {
            let mut args = vec!["--literal-pathspecs", "log", "--no-color", "--no-show-signature", limit, format, "--end-of-options", &range, "--"];
            args.extend_from_slice(paths);
            git_output(root, &args).map(|(text, _)| text.trim().to_owned()).unwrap_or_default()
        };
        let touching = log("--format=%h %s%n%w(0,4,4)%b", "-n20", paths);
        let all = log("--format=%h %s", "-n60", &[]);
        text.push_str(&format!("Commits of {name} that changed the conflicted files:\n{touching}\n\nAll commits of {name}, newest first:\n{all}\n\n"));
    }
    text
}

/// The newest commit of each side, without duplicates.
fn tips(root: &str, sides: &Sides, operation: Option<PendingOperation>) -> Vec<String> {
    let mut tips: Vec<String> = head_sha(root).into_iter().collect();
    tips.extend(sides.theirs.iter().map(|(_, to)| to.clone()));
    if operation.is_none() {
        // Git lists the squashed commits here, newest first.
        let message = read_state(root, "SQUASH_MSG").unwrap_or_default();
        tips.extend(message.lines().find_map(|line| line.strip_prefix("commit ")).and_then(|id| commit(root, id.trim())));
    }
    tips.retain(|id| id != EMPTY_TREE);
    let mut known = HashSet::new();
    tips.retain(|id| known.insert(id.clone()));
    tips
}

pub fn conflict_context(root: &str) -> Result<ConflictContext, String> {
    if !is_own_git_repo_root(root) {
        return Err("Reopen the repository before resolving conflicts.".into());
    }
    let operation = pending_operation(root);
    let mut files = Vec::new();
    let mut left = Vec::new();
    for (path, stages) in unmerged(root)? {
        match classify(root, &path, &stages) {
            Ok(body) => files.push(ConflictFile { changes: file_changes(root, &stages), path, body }),
            Err(reason) => left.push((path, reason)),
        }
    }
    let sides = sides(root, operation);
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    Ok(ConflictContext {
        head: head_sha(root),
        history: history(root, &sides, &paths),
        related: related_changes(root, &sides, &files),
        tips: tips(root, &sides, operation),
        operation,
        files,
        left,
        overview: sides.overview,
        step: sides.step,
    })
}

/// A file the AI asked for. Only tracked files can be read, so nothing private or ignored leaves the computer.
pub fn read_for_ai(root: &str, path: &str) -> String {
    match git_bytes(root, &["cat-file", "blob", &format!(":0:{path}")]) {
        Ok((bytes, _)) if !bytes.contains(&0) => shorten(&String::from_utf8_lossy(&bytes), 60_000),
        Ok(_) => "This is a binary file.".into(),
        Err(_) => match ConflictEdit::open(root, path.into()) {
            Ok(edit) => shorten(&edit.text, 60_000),
            Err(_) => "There is no tracked file with this path.".into(),
        },
    }
}

pub fn search_for_ai(root: &str, text: &str) -> String {
    let found = git_output(root, &["grep", "--cached", "--no-color", "-I", "-n", "-F", "-e", text, "--"]);
    let lines: Vec<String> = found.map_or(Vec::new(), |(found, _)| {
        found.lines().take(100).map(|line| line.chars().take(300).collect()).collect()
    });
    if lines.is_empty() { "Nothing found.".into() } else { lines.join("\n") }
}

/// One commit with its changes, for the AI. Only commits that the two sides are built on can be opened.
/// The first text names the commit for people.
pub fn commit_for_ai(root: &str, tips: &[String], id: &str, path: Option<&str>) -> Result<(String, String), String> {
    let missing = || "This is not a commit in the history of either side.".to_owned();
    // Only an id: no branch names, and nothing that Git could read as something else.
    if id.len() < 4 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(missing());
    }
    let id = commit(root, id).ok_or_else(missing)?;
    if !tips.iter().any(|tip| git_output(root, &["merge-base", "--is-ancestor", &id, tip]).is_ok()) {
        return Err(missing());
    }
    // Names and email addresses of people are left out.
    let mut args = vec![
        "--literal-pathspecs", "show", "--no-ext-diff", "--no-textconv", "--no-color", "--no-show-signature", "--no-notes",
        "--submodule=short", "--stat", "--patch", "--format=commit %h%nDate: %as%nParents: %p%n%n%B", "--end-of-options", &id, "--",
    ];
    args.extend(path);
    let (text, _) = git_output(root, &args)?;
    if text.trim().is_empty() {
        return Err("This commit did not change that path.".into());
    }
    Ok((describe(root, &id), text))
}

const LOG: [&str; 5] = ["--literal-pathspecs", "log", "--no-color", "--no-show-signature", "--name-status"];
/// A mark before each commit, because file names follow it.
const LOG_FORMAT: &str = "--format=%x1e%h %as %s";

/// The commits that changed a file, also under its earlier names and before the two sides parted.
pub fn file_history_for_ai(root: &str, tips: &[String], path: &str) -> String {
    if path.is_empty() {
        return "Nothing found.".into();
    }
    let mut known = HashSet::new();
    let mut text = String::new();
    // Git follows a rename from one starting point only.
    for tip in tips {
        let args: Vec<&str> = LOG.into_iter().chain(["--follow", "-n40", LOG_FORMAT, "--end-of-options", tip, "--", path]).collect();
        let found = git_output(root, &args).map(|(text, _)| text).unwrap_or_default();
        for entry in found.split('\x1e').map(str::trim).filter(|entry| !entry.is_empty()) {
            if known.insert(entry.to_owned()) {
                text.push_str(&format!("{entry}\n"));
            }
        }
    }
    if text.is_empty() { "Nothing found.".into() } else { text }
}

/// The commits that added or removed a text. Only the newest `limit` commits are searched, because this is slow.
pub fn text_history_for_ai(root: &str, tips: &[String], text: &str, limit: usize) -> String {
    if text.is_empty() || tips.is_empty() {
        return "Nothing found.".into();
    }
    let skip = format!("--skip={limit}");
    let mut args = vec!["rev-list", "-n1", &skip, "--end-of-options"];
    args.extend(tips.iter().map(String::as_str));
    let end = git_output(root, &args).ok().and_then(|(id, _)| id.lines().next().map(|id| format!("^{id}")));
    let pick = format!("-S{text}");
    let mut args: Vec<&str> = LOG.into_iter().chain(["-n30", "--no-textconv", LOG_FORMAT, &pick, "--end-of-options"]).collect();
    args.extend(tips.iter().map(String::as_str));
    args.extend(end.as_deref());
    args.push("--");
    let found = git_output(root, &args).map(|(text, _)| text).unwrap_or_default();
    let entries: Vec<&str> = found.split('\x1e').map(str::trim).filter(|entry| !entry.is_empty()).collect();
    let mut found = if entries.is_empty() { "Nothing found.".into() } else { entries.join("\n") };
    if end.is_some() {
        found.push_str(&format!("\n(Only about the newest {limit} commits were searched.)"));
    }
    found
}

impl ConflictFile {
    /// The file as the AI sees it: every conflict is numbered, and long unchanged parts may be left out.
    pub fn describe(&self, full: bool) -> String {
        match &self.body {
            ConflictBody::Sides(side) => format!("This file has no conflicts to edit. Take one whole side.\n--- OURS ---\n{}\n--- THEIRS ---\n{}\n", side.ours, side.theirs),
            ConflictBody::Text(edit) => {
                let mut out = String::new();
                let last = edit.segments.len() - 1;
                for (index, segment) in edit.segments.iter().enumerate() {
                    match segment {
                        ConflictSegment::Common(lines) => {
                            let near = 60;
                            let head = if index == 0 { 0 } else { near };
                            let tail = if index == last { 0 } else { near };
                            if full || lines.len() <= head + tail + 10 {
                                lines.iter().for_each(|line| out.push_str(&format!("{line}\n")));
                            } else {
                                lines[..head].iter().for_each(|line| out.push_str(&format!("{line}\n")));
                                out.push_str(&format!("[... {} unchanged lines left out ...]\n", lines.len() - head - tail));
                                lines[lines.len() - tail..].iter().for_each(|line| out.push_str(&format!("{line}\n")));
                            }
                        }
                        ConflictSegment::Conflict(hunk) => {
                            let number = hunk.id + 1;
                            out.push_str(&format!("[[ CONFLICT {number}: OURS ]]\n"));
                            hunk.ours.iter().for_each(|line| out.push_str(&format!("{line}\n")));
                            if let Some(base) = &hunk.base {
                                out.push_str(&format!("[[ CONFLICT {number}: COMMON VERSION ]]\n"));
                                base.iter().for_each(|line| out.push_str(&format!("{line}\n")));
                            }
                            out.push_str(&format!("[[ CONFLICT {number}: THEIRS ]]\n"));
                            hunk.theirs.iter().for_each(|line| out.push_str(&format!("{line}\n")));
                            out.push_str(&format!("[[ CONFLICT {number}: END ]]\n"));
                        }
                    }
                }
                out
            }
        }
    }
}

impl ConflictEdit {
    /// The file with every conflict replaced by the given lines. Everything else stays as it is.
    pub fn with_answers(&self, answers: &std::collections::BTreeMap<usize, Vec<String>>) -> String {
        let mut lines: Vec<&str> = Vec::new();
        for segment in &self.segments {
            match segment {
                ConflictSegment::Common(common) => lines.extend(common.iter().map(String::as_str)),
                ConflictSegment::Conflict(hunk) => {
                    lines.extend(answers.get(&hunk.id).into_iter().flatten().map(String::as_str));
                }
            }
        }
        let mut text = lines.join("\n");
        if self.trailing_newline && !text.is_empty() {
            text.push('\n');
        }
        text
    }

    /// Saves the resolution and marks the conflict as resolved.
    pub fn save_and_stage(&self, root: &str) -> Result<(), String> {
        self.save(root)?;
        run(root, &["--literal-pathspecs", "add", "--", &self.path]).map(|_| ())
    }
}

impl SideChoice {
    pub fn check(&self, root: &str) -> Result<(), String> {
        let work = if self.submodule { None } else { work_id(root, &self.path)? };
        if ConflictEdit::stages(root, &self.path)? != self.stages || work != self.work {
            return Err("The file changed since the AI looked at it.".into());
        }
        Ok(())
    }

    /// Returns a note when a submodule's folder could not follow.
    pub fn take(&self, root: &str, theirs: bool) -> Result<Option<String>, String> {
        self.check(root)?;
        resolve_conflict_side(root, &self.path, theirs)
    }
}

impl FollowUp {
    pub fn open(root: &str, path: &str) -> Result<Self, String> {
        Self::guard(root, path)?;
        let (text, eol, original) = editor_snapshot(root, path)?;
        Ok(Self { path: path.into(), text, eol, original })
    }

    /// Unstaged edits would end up in the commit too, and untracked files are not the AI's business.
    fn guard(root: &str, path: &str) -> Result<(), String> {
        let (entry, _) = git_output(root, &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", path])?;
        let entries: Vec<_> = entries_of(&entry).filter(|(_, name)| *name == path).collect();
        let [(meta, _)] = entries[..] else {
            return Err("Git does not track this file, or it has a conflict.".into());
        };
        if !meta.starts_with("100") || !meta.ends_with(" 0") {
            return Err("Only regular files without a conflict can be changed.".into());
        }
        if git_bytes(root, &["--literal-pathspecs", "diff", "--no-ext-diff", "--quiet", "--", path]).is_err() {
            return Err("It has unstaged changes of yours.".into());
        }
        Ok(())
    }

    pub fn check(&self, root: &str) -> Result<(), String> {
        Self::guard(root, &self.path)?;
        if editor_snapshot(root, &self.path)?.2 != self.original {
            return Err("The file changed since the AI looked at it.".into());
        }
        Ok(())
    }

    pub fn save_and_stage(&self, root: &str) -> Result<(), String> {
        self.check(root)?;
        save_editor_snapshot(root, &self.path, &self.text, self.eol, &self.original)?;
        run(root, &["--literal-pathspecs", "add", "--", &self.path]).map(|_| ())
    }
}

fn entries_of(list: &str) -> impl Iterator<Item = (&str, &str)> {
    list.split('\0').filter_map(|record| record.split_once('\t'))
}
