//! Pulling in two steps. `git pull` replaces ignored files without asking,
//! so what arrived is checked before anything changes.

use super::{
    git_bytes, git_output, git_state_path, guard_history_obstructions, guard_move, guard_no_changes, guard_paths, guard_replaced,
    guard_repositories, guard_repositories_merged, head_sha, network_command, network_config,
    network_output, is_sparse, run, STASH,
};
use std::process::Command;

/// `prepare` adds what the connection needs, such as a sign-in.
pub(super) fn pull(root: &str, args: &[&str], config: &[&str], prepare: impl Fn(&mut Command)) -> Result<String, String> {
    let rebase = args.contains(&"--rebase");
    let head = head_sha(root);
    // The upstream may have been rewritten. Its old commits are not replayed, just as `git pull` does.
    let fork = head.as_ref().filter(|_| rebase).and_then(|head| {
        let (fork, _) = git_output(root, &["merge-base", "--fork-point", "@{upstream}", head]).ok()?;
        Some(fork.trim().to_owned()).filter(|fork| !fork.is_empty())
    });

    let source = args.iter().position(|arg| *arg == "--").map_or(&[][..], |at| &args[at..]);
    let fetch = [&["fetch", "--no-recurse-submodules"], source].concat();
    let mut cmd = network_config(root, args, config)?;
    cmd.args(&fetch);
    prepare(&mut cmd);
    network_output(root, &fetch, &mut cmd)?;

    let fetched = std::fs::read_to_string(git_state_path(root, "FETCH_HEAD")?).map_err(|error| error.to_string())?;
    let wanted: Vec<&str> = fetched
        .lines()
        .filter(|line| !line.contains("\tnot-for-merge\t"))
        .filter_map(|line| line.split('\t').next())
        .collect();
    let (Some(head), [target]) = (&head, &wanted[..]) else {
        // Nothing to compare with, or nothing usable. Git explains the rest.
        for target in &wanted {
            guard_history_obstructions(root, target, true, "Pull", false)?;
        }
        let mut cmd = network_command(root, args, config)?;
        prepare(&mut cmd);
        return network_output(root, args, &mut cmd);
    };

    let contains = |new: &str, old: &str| git_output(root, &["merge-base", "--is-ancestor", old, new]).is_ok();
    let forward = contains(target, head);
    let up_to_date = contains(head, target);
    let mut git = vec!["-c", "submodule.recurse=false"];
    if rebase && !forward {
        let rewritten = fork.as_ref().is_some_and(|fork| fork != target);
        if !up_to_date || rewritten {
            guard_history_obstructions(root, target, true, "Pull", true)?;
            guard_repositories(root, target)?;
        }
        git.extend(["rebase", "--no-update-refs", "--no-autostash"]);
        match &fork {
            Some(fork) => git.extend(["--onto", target, fork]),
            None => git.push(target),
        }
        return run(root, &git);
    }
    // What they changed since the branches split is all that a merge writes.
    // Without a common commit, Git refuses.
    let range = format!("{head}...{target}");
    if let Ok((paths, _)) = git_bytes(root, &["diff", "--name-only", "--no-renames", "--diff-filter=AMT", "-z", &range, "--"]) {
        guard_paths(root, &paths, true, "Pull")?;
    }
    if forward {
        guard_move(root, target)?;
    } else if !up_to_date {
        guard_repositories_merged(root, target)?;
        // With uncommitted changes, a merge that fails stashes them, resets everything, and applies them again.
        guard_replaced(root, false).map_err(|error| error.replace(STASH, "Pull"))?;
    }
    git.extend(["merge", "--no-edit", "--no-autostash", "--no-overwrite-ignore"]);
    let configured = git_output(root, &["config", "--get", "pull.ff"]).map(|(value, _)| value.trim().to_lowercase());
    if rebase || args.contains(&"--ff-only") {
        git.push("--ff-only");
    } else {
        match configured.as_deref() {
            Ok("false" | "no" | "off" | "0") => git.push("--no-ff"),
            // Choosing how to pull overrides "only".
            Ok("true" | "yes" | "on" | "1" | "only") => git.push("--ff"),
            _ => {}
        }
    }
    let merges = !up_to_date && !git.contains(&"--ff-only") && (!forward || git.contains(&"--no-ff"));
    if merges && is_sparse(root) {
        // What Git puts back after a merge that fails can miss edits outside the sparse checkout.
        guard_no_changes(root)?;
    }
    git.push("FETCH_HEAD");
    run(root, &git)
}
