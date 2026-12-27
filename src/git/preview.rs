use super::*;

/// The name of the file on disk that `path` opens, if its capitals differ, as they can on macOS and Windows.
fn other_name(root: &str, path: &str) -> Option<String> {
    let full = Path::new(root).join(path);
    full.symlink_metadata().ok()?;
    // This also gives the folders their real names.
    let folder = full.parent()?.canonicalize().ok()?;
    let name = full.file_name()?;
    let names: Vec<_> = std::fs::read_dir(&folder).ok()?.flatten().map(|entry| entry.file_name()).collect();
    let real = names.iter().find(|found| *found == name).or_else(|| {
        names.iter().find(|found| found.to_string_lossy().to_lowercase() == name.to_string_lossy().to_lowercase())
    })?;
    let folder = folder.strip_prefix(Path::new(root).canonicalize().ok()?).ok()?.to_owned();
    let real = folder.join(real).to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
    (real != path).then_some(real)
}

pub(crate) fn impact(root: &str, kind: &str, value: &str) -> Option<Result<String, String>> {
    let read = |args: &[&str]| {
        git_output(root, args).map(|(out, _)| out.trim_end_matches('\n').to_owned())
    };
    let log = |range: &str| {
        read(&[
            "log",
            "--no-color",
            "--no-show-signature",
            "--format=%h  %s",
            "--end-of-options",
            range,
            "--",
        ])
    };
    let status = |dir: &str, path: Option<&str>, ignored: bool| {
        let mut args = vec![
            "--literal-pathspecs",
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--no-renames",
        ];
        if ignored {
            args.push("--ignored");
        }
        args.push("--");
        args.extend(path);
        let (s, _) = git_output(dir, &args)?;
        Ok::<_, String>(
            s.lines()
                .map(|line| {
                    let (xy, file) = line.split_at(2);
                    let state = match xy {
                        "??" => "Untracked",
                        "!!" => "Ignored",
                        _ if xy.starts_with(' ') => "Unstaged",
                        _ if xy.ends_with(' ') => "Staged",
                        _ => "Staged and unstaged",
                    };
                    format!("{state}   {file}")
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };
    let section = |name: &str, list: String| format!("{name}  ·  {}\n{list}", list.lines().count());
    let calculate = || -> Result<String, String> {
        Ok(match kind {
            "Abort operation" | "Skip commit" | "Abort conflicted changes" => section("Local changes at risk", status(root, None, false)?),
            "Discard all changes" => {
                let files = status(root, None, false)?;
                let clean = read(&["clean", "-nd"])?;
                // Cleaning also removes empty folders, which the status leaves out.
                // Sorted, because there can be tens of thousands of both.
                let untracked: std::collections::BTreeSet<&str> = files
                    .lines()
                    .filter_map(|file| Some(file.strip_prefix("Untracked   ")?.trim_start().trim_matches('"')))
                    .collect();
                let listed = |path: &str| {
                    let next = untracked.range(path..).next();
                    next.is_some_and(|file| *file == path || (path.ends_with('/') && file.starts_with(path)))
                };
                let extra: Vec<&str> = clean
                    .lines()
                    .filter(|line| !listed(line.strip_prefix("Would remove ").unwrap_or(line).trim_matches('"')))
                    .collect();
                format!("{}\n{}", section("Local changes to discard", files), extra.join("\n"))
            }
            "Restore file version" | "Discard file changes" => {
                let restore = kind == "Restore file version";
                let mut files = status(root, Some(value), restore)?;
                if let Some(other) = restore.then(|| other_name(root, value)).flatten() {
                    let more = status(root, Some(&other), true)?;
                    files = [files, more].into_iter().filter(|list| !list.is_empty()).collect::<Vec<_>>().join("\n");
                }
                format!(
                    "{}\n{files}",
                    match (restore, files.is_empty()) {
                        (true, true) => "The file has no uncommitted changes.",
                        (true, false) => "These uncommitted contents will be replaced:",
                        _ => "Keep staged changes",
                    }
                )
            }
            "Reset Hard" | "Reset Soft" | "Reset Mixed" => {
                let target = read(&[
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{value}^{{commit}}"),
                ])?;
                let mut text = format!(
                    "{} → {}\n{}",
                    current_branch(root).unwrap_or("Detached HEAD".into()),
                    target,
                    section(
                        "Commits leaving this branch",
                        log(&format!("{target}..HEAD"))?
                    )
                );
                if kind != "Reset Soft" {
                    let mut args = vec![
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--name-status",
                        "--no-renames",
                    ];
                    if kind == "Reset Mixed" {
                        args.push("--cached");
                    }
                    args.extend([&target, "--"]);
                    text.push_str(&format!(
                        "\n{}\n{}",
                        section(
                            if kind == "Reset Hard" {
                                "Working files different from target"
                            } else {
                                "Index entries different from target"
                            },
                            read(&args)?
                        ),
                        section("Current local changes", status(root, None, false)?)
                    ));
                }
                text
            }
            // Shown only when the rebase would lose something.
            "Rebase onto branch" | "Pull (rebase)" => {
                let merges = if kind == "Pull (rebase)" {
                    merges_lost_by_pull(root)?
                } else {
                    let branch = format!("refs/heads/{value}");
                    let target = if head_of_ref(root, &branch).is_some() { &branch } else { value };
                    merges_lost_by_rebase(root, target)?
                };
                if merges.is_empty() {
                    return Ok(merges);
                }
                format!("{}\n{merges}", merge_loss_warning(merges.lines().count()))
            }
            "Drop commit" => format!(
                "Remove  {}\n{}",
                read(&[
                    "show",
                    "-s",
                    "--format=%h  %s",
                    "--end-of-options",
                    value,
                    "--"
                ])?,
                section(
                    "Later commits subject to rewrite",
                    log(&format!("{value}..HEAD"))?
                )
            ),
            "Delete branch" | "Force delete branch" | "Delete remote branch" => {
                let prefix = if kind == "Delete remote branch" {
                    "remotes"
                } else {
                    "heads"
                };
                let reference = format!("refs/{prefix}/{value}");
                let tip = read(&["rev-parse", "--verify", &reference])?;
                let commits = if staged_review_head(root)?.is_some() {
                    log(&format!("HEAD..{tip}"))?
                } else {
                    log(&tip)?
                };
                format!(
                    "{reference}  ·  {tip}\n{}",
                    section("Commits absent from current HEAD", commits)
                )
            }
            "Delete tag" | "Delete tag from remote" => format!(
                "Remove tag {value}\nLocal target  {}",
                read(&["rev-parse", "--verify", &format!("refs/tags/{value}")])?
            ),
            "Clear all stashes" => {
                section("Stashes to remove", read(&["stash", "list", "--no-color"])?)
            }
            "Drop stash" | "Pop stash" => section(
                "Saved files",
                read(&[
                    "stash",
                    "show",
                    "--include-untracked",
                    "--name-status",
                    "--no-ext-diff",
                    "--no-textconv",
                    value,
                ])?,
            ),
            "Remove worktree" => worktree_removal(root, value)?.text,
            "Clean up missing worktrees" => {
                let (out, err) = git_output(root, &["worktree", "prune", "--dry-run", "--verbose"])?;
                let records = format!("{out}{err}");
                if records.trim().is_empty() {
                    return Err("There are no missing worktrees to clean up. Locked ones are skipped.".into());
                }
                format!("Only Git's records are cleared. No files or branches are deleted.\n\n{}", records.trim_end())
            }
            "Remove remote" => section(
                "Remove local tracking references only",
                read(&[
                    "for-each-ref",
                    "--format=%(refname:short)",
                    &format!("refs/remotes/{value}/"),
                ])?,
            ),
            "Review force push" => {
                let (remote, spec) = value.split_once('\n').ok_or("Missing remote")?;
                let (src, dst) = spec
                    .split_once(":refs/heads/")
                    .ok_or("Missing destination")?;
                let tip = read(&["rev-parse", "--verify", src])?;
                let tracking = format!("refs/remotes/{remote}/{dst}");
                let mut text = format!("{src} → {remote}/{dst}\nLocal tip  {tip}");
                if let Some(old) = head_of_ref(root, &tracking) {
                    text.push_str(&format!(
                        "\nLast fetched  {old}\n{}\n{}",
                        section(
                            "Remote commits being replaced",
                            log(&format!("{tip}..{old}"))?
                        ),
                        section("Commits to send", log(&format!("{old}..{tip}"))?)
                    ));
                } else {
                    text.push_str("\nNo local tracking tip. Remote history unknown. Git will check the lease.");
                }
                text
            }
            _ => return Ok(String::new()),
        })
    };
    match calculate() {
        Ok(s) if s.is_empty() => None,
        result => Some(result),
    }
}

#[test]
fn preview_lists_real_changes_without_modifying_them() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path().to_str().unwrap();
    run(r, &["init"]).unwrap();
    std::fs::write(dir.path().join("a"), "base").unwrap();
    run(r, &["add", "a"]).unwrap();
    run(
        r,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "base",
        ],
    )
    .unwrap();
    std::fs::write(dir.path().join("a"), "draft").unwrap();
    std::fs::write(dir.path().join("b"), "new").unwrap();
    let before = impact(r, "Discard all changes", "").unwrap().unwrap();
    assert!(before.contains("Unstaged") && before.contains("Untracked") && before.contains("b"));
    assert!(impact(r, "Reset Hard", "HEAD")
        .unwrap()
        .unwrap()
        .contains("a"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a")).unwrap(),
        "draft"
    );
    assert!(impact(r, "Reset Hard", "missing").unwrap().is_err());
}
