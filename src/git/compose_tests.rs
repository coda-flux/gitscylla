//! Splitting changes into several commits, checked with many random plans.

use super::ops_tests::init_repo;
use super::patch_tests::Random;
use super::*;
use std::path::Path;

/// Every file as Git has it staged, with modes.
fn staged(root: &str) -> String {
    run(root, &["ls-files", "--stage"]).unwrap()
}

fn tree(root: &str, revision: &str) -> String {
    run(root, &["rev-parse", &format!("{revision}^{{tree}}")]).unwrap()
}

/// The exact bytes of every file on disk.
fn on_disk(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() || path.is_symlink())
        .map(|path| (path.file_name().unwrap().to_str().unwrap().to_string(), std::fs::read(&path).unwrap_or_default()))
        .collect();
    files.sort();
    files
}

/// Changes a few random lines of a file.
fn edit(random: &mut Random, path: &Path, ending: &[u8], odd: bool) {
    let old = std::fs::read(path).unwrap();
    let mut new = Vec::new();
    for line in old.split_inclusive(|&byte| byte == b'\n') {
        let fresh = |random: &mut Random| {
            let mut line = format!("new {}", random.below(1000)).into_bytes();
            if odd {
                line.push(0xE9); // "é" as older editors save it, not valid UTF-8
            }
            line.extend_from_slice(ending);
            line
        };
        match random.below(12) {
            0 => {}
            1 => new.extend(fresh(random)),
            2 => {
                new.extend(fresh(random));
                new.extend_from_slice(line);
            }
            _ => new.extend_from_slice(line),
        }
    }
    std::fs::write(path, new).unwrap();
}

const TEXT: [&str; 4] = ["a.txt", "b c.txt", "crlf.txt", "ünï.txt"];

fn change_everything(random: &mut Random, dir: &Path, odd: bool) {
    use std::os::unix::fs::PermissionsExt;
    for name in TEXT {
        edit(random, &dir.join(name), if name == "crlf.txt" { b"\r\n" } else { b"\n" }, odd && name == "a.txt");
    }
    match random.below(3) {
        0 => std::fs::remove_file(dir.join("gone.txt")).unwrap(),
        1 => std::fs::rename(dir.join("gone.txt"), dir.join("moved.txt")).unwrap(),
        _ => std::fs::write(dir.join("fresh.txt"), format!("fresh {}", random.below(9))).unwrap(),
    }
    if random.below(2) == 0 {
        std::fs::write(dir.join("picture.bin"), [0, 1, 2, random.below(200) as u8 + 5]).unwrap();
        std::fs::set_permissions(dir.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Puts every change into one of a few commits, in a random order.
fn plan(random: &mut Random, hunks: &[DiffHunkUnit]) -> Vec<(String, String, Vec<String>)> {
    let mut groups = vec![Vec::new(); 1 + random.below(4)];
    for hunk in hunks {
        let group = random.below(groups.len());
        let at = random.below(groups[group].len() + 1);
        groups[group].insert(at, hunk.id.clone());
    }
    groups.retain(|group| !group.is_empty());
    groups.into_iter().enumerate().map(|(n, ids)| (format!("part {n}"), "Why".into(), ids)).collect()
}

fn split_random_changes(seed: u64, odd: bool, config: &[(&str, &str)]) {
    let mut random = Random(seed);
    for round in 0..6 {
        let dir = tempfile::tempdir().unwrap();
        let root = init_repo(&dir);
        for (key, value) in config {
            run(&root, &["config", key, value]).unwrap();
        }
        for name in TEXT {
            let ending = if name == "crlf.txt" { "\r\n" } else { "\n" };
            // Repeated lines tempt Git to apply a change in the wrong place.
            let lines = if name == "ünï.txt" { 1 } else { 60 };
            let text: String = (0..60).map(|n| format!("{name} {}{ending}", n % lines)).collect();
            std::fs::write(dir.path().join(name), if name == "a.txt" { text.trim_end() } else { &text }).unwrap();
        }
        std::fs::write(dir.path().join("gone.txt"), "gone\n".repeat(9)).unwrap();
        std::fs::write(dir.path().join("picture.bin"), [0, 1, 2, 3]).unwrap();
        std::fs::write(dir.path().join("run.sh"), "echo\n").unwrap();
        run(&root, &["add", "-A"]).unwrap();
        run(&root, &["commit", "-m", "base"]).unwrap();
        let base = head_sha(&root).unwrap();
        change_everything(&mut random, dir.path(), odd);
        run(&root, &["add", "-A"]).unwrap();
        let wanted = staged(&root);
        let recompose = round % 3 == 2;
        let diff = if recompose {
            run(&root, &["commit", "-m", "big"]).unwrap();
            commit_compose_diff(&root, "HEAD").unwrap()
        } else {
            // Edits that are not staged must stay out of every commit.
            edit(&mut random, &dir.path().join("a.txt"), b"\n", false);
            edit(&mut random, &dir.path().join("b c.txt"), b"\n", false);
            staged_compose_diff(&root).unwrap()
        };
        let names = run(&root, &["-c", "core.quotePath=false", "diff", "--name-only", "-z", &base, "--cached"]).unwrap();
        let names: Vec<String> = names.split_terminator('\0').map(str::to_string).collect();
        let hunks = extract_diff_hunks(&diff, &names);
        let mut commits = plan(&mut random, &hunks);
        let count = commits.len();
        let before = on_disk(dir.path());
        let what = format!("seed {seed} round {round} {config:?} {commits:?}");
        if round % 3 == 1 {
            let mut shifts = std::collections::HashMap::new();
            while !commits.is_empty() {
                let one = commits.remove(random.below(commits.len()));
                let more = !commits.is_empty();
                apply_composed_hunk_commits_with_state(&root, &hunks, &[one], false, false, more, &mut shifts)
                    .unwrap_or_else(|error| panic!("{error}\n{what}"));
                assert_eq!(staged(&root), wanted, "the rest stays staged, {what}");
            }
        } else {
            let made = apply_composed_hunk_commits(&root, &hunks, &commits, recompose, false);
            assert_eq!(made, Ok(count), "{what}");
        }
        assert_eq!(staged(&root), wanted, "{what}");
        assert_eq!(run(&root, &["write-tree"]).unwrap(), tree(&root, "HEAD"), "{what}");
        assert_eq!(on_disk(dir.path()), before, "{what}");
        assert_eq!(run(&root, &["rev-list", "--count", &format!("{base}..HEAD")]).unwrap().trim(), count.to_string());
    }
}

/// Runs each case on its own thread, because every one starts hundreds of Git commands.
fn in_parallel<T: Copy + Send>(cases: &[T], check: impl Fn(T) + Sync) {
    std::thread::scope(|scope| {
        for &case in cases {
            let check = &check;
            scope.spawn(move || check(case));
        }
    });
}

#[test]
fn random_splits_add_up_to_the_original_changes() {
    in_parallel(&[1, 2, 3], |seed| split_random_changes(seed, false, &[]));
}

#[test]
fn splitting_keeps_bytes_that_are_not_utf8() {
    in_parallel(&[5, 6], |seed| split_random_changes(seed, true, &[]));
}

#[test]
fn splitting_does_not_depend_on_diff_settings() {
    let configs = [
        &[("diff.context", "0"), ("diff.renames", "false")][..],
        &[("diff.renames", "copies"), ("diff.algorithm", "histogram"), ("diff.interHunkContext", "4")],
        &[("diff.noprefix", "true"), ("color.ui", "always"), ("diff.suppressBlankEmpty", "true")],
        &[("diff.srcPrefix", "old/"), ("diff.dstPrefix", "new/"), ("diff.relative", "true")],
        &[("core.autocrlf", "input"), ("core.safecrlf", "warn"), ("apply.whitespace", "fix")],
    ];
    in_parallel(&configs, |config| split_random_changes(9, false, config));
}

/// Files that Git is told not to look at stay that way, and their content stays private.
#[test]
fn splitting_leaves_hidden_files_alone() {
    for (recompose, fail) in [(false, false), (false, true), (true, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let root = init_repo(&dir);
        let git = |args: &[&str]| run(&root, args).unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        for name in ["a.txt", "b.txt", "conf", "d/old"] {
            std::fs::write(dir.path().join(name), "x\n").unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-m", "base"]);
        std::fs::write(dir.path().join("a.txt"), "staged\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "staged\n").unwrap();
        std::fs::write(dir.path().join("d/new"), "new\n").unwrap();
        git(&["add", "-A"]);
        git(&["update-index", "--chmod=+x", "conf"]);
        if recompose {
            git(&["commit", "-m", "big"]);
            git(&["checkout", "--", "."]);
        }
        let wanted = git(&["write-tree"]);
        let diff = if recompose { commit_compose_diff(&root, "HEAD") } else { staged_compose_diff(&root) }.unwrap();
        git(&["sparse-checkout", "set", "--no-cone", "/*", "!/d/"]);
        let _ = std::fs::remove_dir_all(dir.path().join("d"));
        git(&["update-index", "--skip-worktree", "d/new", "d/old"]);
        git(&["update-index", "--assume-unchanged", "conf"]);
        std::fs::write(dir.path().join("conf"), "private\n").unwrap();
        let seen = || (git(&["ls-files", "-v"]), git(&["status", "--porcelain"]), git(&["write-tree"]));
        let before = seen();
        assert!(before.0.contains("S d/new") && before.0.contains("h conf"), "{before:?}");

        let hunks = extract_diff_hunks(&diff, &[]);
        let mut commits: Vec<_> = hunks.iter().map(|hunk| (hunk.path.clone(), String::new(), vec![hunk.id.clone()])).collect();
        assert_eq!(commits.len(), 4);
        if fail {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let hook = dir.path().join(".git/hooks/pre-commit");
                std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
                std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
                std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            assert!(apply_composed_hunk_commits(&root, &hunks, &commits, recompose, false).is_err());
            assert_eq!(seen(), before);
            continue;
        }
        if !recompose {
            let one = commits.remove(0);
            apply_composed_hunk_commits_with_state(&root, &hunks, &[one], false, false, true, &mut Default::default()).unwrap();
            assert_eq!((git(&["ls-files", "-v"]), git(&["write-tree"])), (before.0.clone(), wanted.clone()));
        }
        assert_eq!(apply_composed_hunk_commits(&root, &hunks, &commits, recompose, false), Ok(commits.len()));
        assert_eq!((git(&["ls-files", "-v"]), git(&["write-tree"])), (before.0, wanted.clone()));
        assert_eq!((tree(&root, "HEAD").trim(), git(&["status", "--porcelain"])), (wanted.trim(), String::new()));
        assert_eq!(std::fs::read_to_string(dir.path().join("conf")).unwrap(), "private\n");
    }
}

#[test]
fn a_file_that_became_a_folder_can_be_split_in_any_order() {
    for (recompose, folder_first) in [(false, false), (false, true), (true, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let root = init_repo(&dir);
        super::ops_tests::commit_file(&root, "d", "file\n", "base");
        std::fs::remove_file(dir.path().join("d")).unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        std::fs::write(dir.path().join("d/in"), "folder\n").unwrap();
        run(&root, &["add", "-A"]).unwrap();
        let wanted = run(&root, &["write-tree"]).unwrap();
        let diff = if recompose {
            run(&root, &["commit", "-m", "big"]).unwrap();
            commit_compose_diff(&root, "HEAD").unwrap()
        } else {
            staged_compose_diff(&root).unwrap()
        };
        let hunks = extract_diff_hunks(&diff, &[]);
        let mut commits: Vec<_> = hunks.iter().map(|hunk| (hunk.path.clone(), String::new(), vec![hunk.id.clone()])).collect();
        commits.sort_by_key(|(path, ..)| (path != "d/in") == folder_first);
        assert_eq!(commits.len(), 2);
        // The folder already takes the file away, which leaves nothing for a second commit.
        let made = if folder_first { 1 } else { 2 };
        assert_eq!(apply_composed_hunk_commits(&root, &hunks, &commits, recompose, false), Ok(made), "{commits:?}");
        assert_eq!(tree(&root, "HEAD").trim(), wanted.trim());
        assert_eq!(run(&root, &["status", "--porcelain"]).unwrap(), "");
    }
}

#[test]
fn a_commit_with_an_ignored_file_can_be_split() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    super::ops_tests::commit_file(&root, ".gitignore", "*.log\n", "base");
    for name in ["a.txt", "kept.log"] {
        std::fs::write(dir.path().join(name), "x\n").unwrap();
    }
    run(&root, &["add", "-f", "a.txt", "kept.log"]).unwrap();
    run(&root, &["commit", "-m", "big"]).unwrap();
    let wanted = tree(&root, "HEAD");
    let hunks = extract_diff_hunks(&commit_compose_diff(&root, "HEAD").unwrap(), &[]);
    let commits: Vec<_> = hunks.iter().map(|hunk| (hunk.path.clone(), String::new(), vec![hunk.id.clone()])).collect();
    assert_eq!(apply_composed_hunk_commits(&root, &hunks, &commits, true, false), Ok(2));
    assert_eq!(tree(&root, "HEAD"), wanted);
}
