//! Finding local branches that are finished with, and deleting them.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[derive(Clone, Debug, PartialEq)]
pub struct FinishedBranch {
    pub name: String,
    pub tip: String,
    pub subject: String,
    pub age: String,
    /// Its branch on the server was deleted.
    pub gone: bool,
    /// Commits that are not in the main branch.
    pub unique: usize,
    /// Merging it would change nothing, as after a squash merge.
    pub included: bool,
}

impl FinishedBranch {
    pub fn is_safe(&self) -> bool {
        self.unique == 0 || self.included
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FinishedBranches {
    /// What the branches were compared with.
    pub base: String,
    pub branches: Vec<FinishedBranch>,
}

/// The main branch on the server and here, whichever exist.
fn main_branches(root: &str, remote: &str, preferred: &str) -> Vec<String> {
    let exists = |reference: &String| head_of_ref(root, reference).is_some();
    let prefix = format!("refs/remotes/{remote}/");
    let default = git_output(root, &["symbolic-ref", "--quiet", &format!("{prefix}HEAD")])
        .ok()
        .and_then(|(name, _)| Some(name.trim().strip_prefix(&prefix)?.to_owned()));
    let found = default
        .as_deref()
        .into_iter()
        .chain([preferred, "main", "master"])
        .filter(|name| !name.is_empty())
        .map(|name| [format!("{prefix}{name}"), format!("refs/heads/{name}")].into_iter().filter(exists).collect::<Vec<_>>())
        .find(|found| !found.is_empty());
    found.unwrap_or_default()
}

/// Lists branches that are merged, or whose branch on the server is gone.
/// Leaves out the main branch and every branch that is checked out somewhere.
/// `progress` gets the number of branches checked and the total, and returns false to stop early.
pub fn finished_branches(
    root: &str,
    remote: &str,
    preferred: &str,
    progress: impl Fn(usize, usize) -> bool + Sync,
) -> Result<FinishedBranches, String> {
    let mut bases = main_branches(root, remote, preferred);
    if bases.is_empty() {
        bases.push("HEAD".into());
    }
    let short = |name: &str| {
        name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/remotes/")).unwrap_or(name).to_owned()
    };
    let in_use: Vec<String> = load_worktrees(root).into_iter().filter_map(|tree| tree.branch).collect();
    let (list, _) = git_output(
        root,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:lstrip=2)%00%(objectname)%00%(upstream:track,nobracket)%00%(committerdate:relative)%00%(subject)",
            "refs/heads",
        ],
    )?;
    let trees: Vec<String> = bases
        .iter()
        .filter_map(|base| git_output(root, &["rev-parse", &format!("{base}^{{tree}}")]).ok())
        .map(|(tree, _)| tree.trim().to_owned())
        .collect();
    let candidates: Vec<[&str; 5]> = list
        .lines()
        .filter_map(|line| line.splitn(5, '\0').collect::<Vec<_>>().try_into().ok())
        .filter(|[name, ..]: &[&str; 5]| {
            let is_main = *name == preferred || bases.iter().any(|base| *base == format!("refs/heads/{name}"));
            !is_main && !in_use.iter().any(|used| used == name)
        })
        .collect();
    let check = |[name, tip, track, age, subject]: [&str; 5]| -> Result<Option<FinishedBranch>, String> {
        let mut args = vec!["rev-list", "--count", tip, "--not"];
        args.extend(bases.iter().map(String::as_str));
        args.push("--");
        let unique = git_output(root, &args)?.0.trim().parse().map_err(|_| format!("Could not compare {name}."))?;
        // Before Git 2.38 this fails, and then the branch only counts as not merged.
        let included = unique > 0
            && bases.iter().zip(&trees).any(|(base, tree)| {
                git_output(root, &["merge-tree", "--write-tree", base, tip])
                    .is_ok_and(|(merged, _)| merged.lines().next() == Some(tree))
            });
        let gone = track == "gone";
        Ok((gone || unique == 0 || included).then(|| FinishedBranch {
            name: name.into(),
            tip: tip.into(),
            subject: subject.into(),
            age: age.into(),
            gone,
            unique,
            included,
        }))
    };
    // Each check starts Git, which can take a while in a long history, so several run at once.
    let workers = std::thread::available_parallelism().map_or(4, usize::from).min(8).min(candidates.len());
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, FinishedBranch)>, String> {
        let mut found = Vec::new();
        while let Some((index, &candidate)) = Some(next.fetch_add(1, Relaxed)).and_then(|i| Some((i, candidates.get(i)?))) {
            if let Some(branch) = check(candidate).inspect_err(|_| next.store(candidates.len(), Relaxed))? {
                found.push((index, branch));
            }
            if !progress(done.fetch_add(1, Relaxed) + 1, candidates.len()) {
                next.store(candidates.len(), Relaxed);
            }
        }
        Ok(found)
    };
    let results: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        threads.into_iter().map(|thread| thread.join().unwrap_or_else(|_| Err("The check stopped unexpectedly.".into()))).collect()
    });
    let mut found = results.into_iter().collect::<Result<Vec<_>, _>>()?.concat();
    found.sort_by_key(|(index, _)| *index);
    let mut branches: Vec<_> = found.into_iter().map(|(_, branch)| branch).collect();
    branches.sort_by_key(|branch| (!branch.gone, !branch.is_safe()));
    Ok(FinishedBranches { base: short(&bases[0]), branches })
}

/// Fails if a branch has moved since it was reviewed.
pub fn guard_branch_tips(root: &str, branches: &[(String, String)]) -> Result<(), String> {
    for (name, tip) in branches {
        if head_of_ref(root, &format!("refs/heads/{name}")).as_ref() != Some(tip) {
            return Err(format!("{name} has changed since the list was made. Nothing was deleted. Check again."));
        }
    }
    Ok(())
}
