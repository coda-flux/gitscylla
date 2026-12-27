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
        let unmerged = b"100644 deadbeef 1\thidden_conflict.txt\x00100644 deadbeef 2\thidden_conflict.txt\x00100644 deadbeef 3\tomitted_conflict.txt\x00100644 deadbeef 1\t\xff\x00100644 deadbeef 2\t\xff\0";
        merge_unmerged_index_entries(unmerged, &mut files, &mut non_utf8_changes, &mut non_utf8_conflicts);
        assert_eq!((non_utf8_changes, non_utf8_conflicts), (1, 1));
        assert_eq!(
            files.iter().filter(|f| f.is_conflicted()).map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["hidden_conflict.txt", "omitted_conflict.txt"]
        );
        assert!(!files.iter().any(|f| f.is_staged()));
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
        // One file with many matches is listed in full when there is room, up to the limit.
        let many = std::path::Path::new(root).join("many.txt");
        std::fs::write(&many, "needle\n".repeat(30)).unwrap();
        run(root, &["add", "many.txt"]).unwrap();
        assert_eq!(grep_files(root, "needle").unwrap().len(), 30);
        std::fs::write(&many, "needle\n".repeat(300)).unwrap();
        assert_eq!(grep_files(root, "needle").unwrap().len(), 100);
        // A match far into a long line is still visible.
        std::fs::write(&many, format!("{}é Needle end\n", "ü ".repeat(200))).unwrap();
        let found = grep_files(root, "needle").unwrap();
        assert!(found[0].2.starts_with('…') && found[0].2.ends_with("é Needle end") && found[0].2.chars().count() < 60, "{found:?}");
        run(root, &["rm", "-qf", "many.txt"]).unwrap();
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
                PendingOperation::Patch => unreachable!("started with a patch file"),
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
        // Finder can add this file while the test runs.
        std::fs::write(dir.join(".git/info/exclude"), ".DS_Store\n").unwrap();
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

    #[test]
    fn parses_and_renders_three_way_conflict_hunks() {
        let sample = concat!(
            "header\n",
            "<<<<<<< HEAD\n",
            "ours_a\n",
            "||||||| base\n",
            "base_a\n",
            "=======\n",
            "theirs_a\n",
            ">>>>>>> feature\n",
            "middle\n",
            "<<<<<<< HEAD\n",
            "ours_b\n",
            "=======\n",
            "theirs_b\n",
            ">>>>>>> feature\n",
            "footer\n",
        );
        let mut segs = parse_conflict_segments(sample);
        assert_eq!(segs.len(), 5);
        match &segs[1] {
            ConflictSegment::Conflict(h) => {
                assert_eq!(h.id, 0);
                assert_eq!(h.ours_label, "HEAD");
                assert_eq!(h.theirs_label, "feature");
                assert_eq!(h.ours, vec!["ours_a"]);
                assert_eq!(h.base, Some(vec!["base_a".to_string()]));
                assert_eq!(h.theirs, vec!["theirs_a"]);
                assert_eq!(h.choice, HunkChoice::Unresolved);
            }
            _ => panic!("expected first conflict hunk"),
        }
        if let ConflictSegment::Conflict(h) = &mut segs[1] {
            h.choice = HunkChoice::BothOursFirst;
        }
        if let ConflictSegment::Conflict(h) = &mut segs[3] {
            h.choice = HunkChoice::Theirs;
        }
        let rendered = render_conflict_segments(&segs, true);
        assert_eq!(
            rendered,
            "header\nours_a\ntheirs_a\nmiddle\ntheirs_b\nfooter\n"
        );
    }

    #[test]
    fn working_tree_file_editor_preserves_eol_and_rejects_binary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();

        let crlf_path = dir.path().join("notes.txt");
        std::fs::write(&crlf_path, "line1\r\nline2\r\n").unwrap();
        let (text, eol) = read_working_tree_file(root, "notes.txt").unwrap();
        assert_eq!(text, "line1\nline2\n");
        assert_eq!(eol, "\r\n");

        save_working_tree_file(root, "notes.txt", "line1\nedited\n", eol).unwrap();
        let raw = std::fs::read_to_string(&crlf_path).unwrap();
        assert_eq!(raw, "line1\r\nedited\r\n");

        std::fs::write(dir.path().join("bin.dat"), b"\x00\x01\x02").unwrap();
        assert!(read_working_tree_file(root, "bin.dat").is_err());
        assert!(read_working_tree_file(root, "../escape.txt").is_err());
    }

    #[test]
    fn detects_missing_git_hooks_only_when_repo_is_configured_for_them() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        // 1. Plain repo without hook config -> None
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        assert_eq!(detect_missing_git_hooks(root), None);

        // 2. pre-commit configured but not installed -> Some("pre-commit")
        std::fs::write(dir.path().join(".pre-commit-config.yaml"), "repos: []\n").unwrap();
        let warn = detect_missing_git_hooks(root).expect("should warn for pre-commit");
        assert_eq!(warn.tool, "pre-commit");
        assert_eq!(warn.install_hint, "pre-commit install");

        // Install executable pre-commit hook -> None
        let hook = dir.path().join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\n# File generated by pre-commit\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(detect_missing_git_hooks(root), None);
        std::fs::remove_file(dir.path().join(".pre-commit-config.yaml")).unwrap();
        std::fs::remove_file(&hook).unwrap();

        // 3. .githooks/ tracked directory without core.hooksPath -> Some("Git Hooks")
        std::fs::create_dir_all(dir.path().join(".githooks")).unwrap();
        let gh = dir.path().join(".githooks/pre-commit");
        std::fs::write(&gh, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let warn = detect_missing_git_hooks(root).expect("should warn for .githooks");
        assert_eq!(warn.install_hint, "git config core.hooksPath .githooks");

        run(root, &["config", "core.hooksPath", ".githooks"]).unwrap();
        assert_eq!(detect_missing_git_hooks(root), None);
        std::fs::remove_dir_all(dir.path().join(".githooks")).unwrap();
        run(root, &["config", "--unset", "core.hooksPath"]).unwrap();

        // 4. Husky directory without core.hooksPath -> Some("Husky")
        std::fs::create_dir_all(dir.path().join(".husky")).unwrap();
        std::fs::write(dir.path().join(".husky/pre-commit"), "npm test\n").unwrap();
        let warn = detect_missing_git_hooks(root).expect("should warn for Husky");
        assert_eq!(warn.tool, "Husky");

        run(root, &["config", "core.hooksPath", ".husky"]).unwrap();
        assert_eq!(detect_missing_git_hooks(root), None);
    }

    #[test]
    fn discarding_modified_lines_and_sections_restores_original_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        let path = dir.path().join("demo.txt");
        std::fs::write(&path, "top\na\nb\nc\nbottom\n").unwrap();
        run(root, &["add", "demo.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        // 1. Discard only the middle modified line (+y) -> restores 'b' in place between x and z
        std::fs::write(&path, "top\nx\ny\nz\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "demo.txt"]).unwrap();
        let y_idx = diff.lines().position(|l| l == "+y").unwrap();
        discard_line(root, &diff, y_idx).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "top\nx\nb\nz\nbottom\n"
        );

        // 2. Replace 3 lines with 5 lines, then discard all 5 '+' lines -> restores original 3 lines
        std::fs::write(&path, "top\nv\nw\nx\ny\nz\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "demo.txt"]).unwrap();
        let plus_idxs: Vec<usize> = diff
            .lines()
            .enumerate()
            .filter_map(|(i, l)| (l.starts_with('+') && !l.starts_with("+++")).then_some(i))
            .collect();
        assert_eq!(plus_idxs.len(), 5);
        discard_lines(root, &diff, &plus_idxs).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "top\na\nb\nc\nbottom\n"
        );

        // 3. Stage only the middle modified line (-b and +y) -> stages 'y' in place between a and c
        std::fs::write(&path, "top\nx\ny\nz\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "demo.txt"]).unwrap();
        let b_idx = diff.lines().position(|l| l == "-b").unwrap();
        let y_idx = diff.lines().position(|l| l == "+y").unwrap();
        stage_lines(root, &diff, &[b_idx, y_idx]).unwrap();
        assert_eq!(run(root, &["show", ":demo.txt"]).unwrap(), "top\na\ny\nc\nbottom\n");

        // 4. Unstage that staged replacement passing ONLY '+y' -> restores 'b' cleanly without a hole
        let staged = run(root, &["diff", "--cached", "--", "demo.txt"]).unwrap();
        let sy_idx = staged.lines().position(|l| l == "+y").unwrap();
        unstage_line(root, &staged, sy_idx).unwrap();
        assert_eq!(run(root, &["show", ":demo.txt"]).unwrap(), "top\na\nb\nc\nbottom\n");
    }

    #[test]
    fn discard_and_unstage_handle_pure_additions_deletions_and_uneven_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        let path = dir.path().join("block.txt");
        std::fs::write(&path, "top\na\nb\nc\nd\ne\nbottom\n").unwrap();
        run(root, &["add", "block.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();

        // Pure additions: discarding one added line keeps the other added line
        std::fs::write(&path, "top\nadd1\nadd2\na\nb\nc\nd\ne\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "block.txt"]).unwrap();
        let add1 = diff.lines().position(|l| l == "+add1").unwrap();
        discard_line(root, &diff, add1).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "top\nadd2\na\nb\nc\nd\ne\nbottom\n"
        );

        // Pure deletions: discarding one deleted line restores only that line
        std::fs::write(&path, "top\nc\nd\ne\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "block.txt"]).unwrap();
        let del_a = diff.lines().position(|l| l == "-a").unwrap();
        discard_line(root, &diff, del_a).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "top\na\nc\nd\ne\nbottom\n"
        );

        // Uneven 5-to-3 replacement: discarding all 3 '+' lines restores all 5 original lines
        std::fs::write(&path, "top\nx\ny\nz\nbottom\n").unwrap();
        let diff = run(root, &["diff", "--", "block.txt"]).unwrap();
        let plus_idxs: Vec<usize> = diff
            .lines()
            .enumerate()
            .filter_map(|(i, l)| (l.starts_with('+') && !l.starts_with("+++")).then_some(i))
            .collect();
        assert_eq!(plus_idxs.len(), 3);
        discard_lines(root, &diff, &plus_idxs).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "top\na\nb\nc\nd\ne\nbottom\n"
        );

        // Staged uneven 5-to-3 replacement: unstaging all 3 '+' lines restores all 5 original lines in index
        std::fs::write(&path, "top\nx\ny\nz\nbottom\n").unwrap();
        run(root, &["add", "block.txt"]).unwrap();
        let staged = run(root, &["diff", "--cached", "--", "block.txt"]).unwrap();
        let staged_plus: Vec<usize> = staged
            .lines()
            .enumerate()
            .filter_map(|(i, l)| (l.starts_with('+') && !l.starts_with("+++")).then_some(i))
            .collect();
        unstage_lines(root, &staged, &staged_plus).unwrap();
        assert_eq!(
            run(root, &["show", ":block.txt"]).unwrap(),
            "top\na\nb\nc\nd\ne\nbottom\n"
        );

        // Unstaging via the '-' side of a 1-to-1 replacement restores original without duplicating
        std::fs::write(&path, "top\na\nB_NEW\nc\nd\ne\nbottom\n").unwrap();
        run(root, &["add", "block.txt"]).unwrap();
        let staged = run(root, &["diff", "--cached", "--", "block.txt"]).unwrap();
        let del_b = staged.lines().position(|l| l == "-b").unwrap();
        unstage_line(root, &staged, del_b).unwrap();
        assert_eq!(
            run(root, &["show", ":block.txt"]).unwrap(),
            "top\na\nb\nc\nd\ne\nbottom\n"
        );
    }

    #[test]
    fn conflict_editor_resolves_hunks_preserves_crlf_and_guards_markers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        run(root, &["config", "core.autocrlf", "false"]).unwrap();

        let path = dir.path().join("conflict.txt");
        std::fs::write(&path, "top\r\nold\r\nbottom\r\n").unwrap();
        run(root, &["add", "conflict.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();

        run(root, &["switch", "-c", "feature"]).unwrap();
        std::fs::write(&path, "top\r\ntheirs_line\r\nbottom\r\n").unwrap();
        run(root, &["add", "conflict.txt"]).unwrap();
        run(root, &["commit", "-m", "feature"]).unwrap();

        run(root, &["switch", "main"]).unwrap();
        std::fs::write(&path, "top\r\nours_line\r\nbottom\r\n").unwrap();
        run(root, &["add", "conflict.txt"]).unwrap();
        run(root, &["commit", "-m", "main"]).unwrap();

        assert!(run(root, &["merge", "feature"]).is_err());

        let mut edit = ConflictEdit::open(root, "conflict.txt".into()).unwrap();
        assert_eq!(edit.eol, "\r\n");
        assert_eq!(edit.total_hunks(), 1);
        assert_eq!(edit.resolved_hunks(), 0);
        assert!(edit.save(root).is_err(), "unresolved markers must be rejected");

        edit.toggle_hunk_side(0, false);
        assert_eq!(edit.resolved_hunks(), 1);
        assert_eq!(edit.text, "top\nours_line\nbottom\n");

        edit.toggle_hunk_side(0, true);
        assert_eq!(edit.text, "top\nours_line\ntheirs_line\nbottom\n");

        edit.toggle_hunk_side(0, false);
        assert_eq!(edit.text, "top\ntheirs_line\nbottom\n");

        edit.reset_choices();
        assert_eq!(edit.resolved_hunks(), 0);

        edit.accept_all(HunkChoice::BothTheirsFirst);
        assert_eq!(edit.resolved_hunks(), 1);
        edit.save(root).unwrap();

        let saved = std::fs::read(&path).unwrap();
        assert_eq!(saved, b"top\r\ntheirs_line\r\nours_line\r\nbottom\r\n");
    }

    #[test]
    fn partial_unstage_on_newly_added_file_keeps_remaining_lines_in_index() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        std::fs::write(dir.path().join("init.txt"), "init\n").unwrap();
        run(root, &["add", "init.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        std::fs::write(dir.path().join("brand_new.txt"), "one\ntwo\nthree\n").unwrap();
        run(root, &["add", "brand_new.txt"]).unwrap();
        let staged = run(root, &["diff", "--cached", "--", "brand_new.txt"]).unwrap();
        let two_idx = staged.lines().position(|l| l == "+two").unwrap();
        unstage_line(root, &staged, two_idx).unwrap();
        assert_eq!(run(root, &["show", ":brand_new.txt"]).unwrap(), "one\nthree\n");
    }

    #[test]
    fn multi_hunk_discard_and_stage_lines_apply_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();
        let path = dir.path().join("multi.txt");
        let base: String = (1..=20).map(|i| format!("line{i}\n")).collect();
        std::fs::write(&path, &base).unwrap();
        run(root, &["add", "multi.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();

        let edited = base
            .replace("line2\n", "TWO\n")
            .replace("line19\n", "NINETEEN\n");
        std::fs::write(&path, &edited).unwrap();
        let diff = run(root, &["diff", "--", "multi.txt"]).unwrap();
        let idx1 = diff.lines().position(|l| l == "+TWO").unwrap();
        let idx2 = diff.lines().position(|l| l == "+NINETEEN").unwrap();

        // Discard modified lines across two separate hunks at once -> restores both originals
        discard_lines(root, &diff, &[idx1, idx2]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), base);
    }

    #[test]
    fn conflict_editor_rejects_external_edits_and_supports_neither_choice() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.invalid"]).unwrap();

        let path = dir.path().join("c.txt");
        std::fs::write(&path, "head\nbase\ntail\n").unwrap();
        run(root, &["add", "c.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();

        run(root, &["switch", "-c", "side"]).unwrap();
        std::fs::write(&path, "head\nside\ntail\n").unwrap();
        run(root, &["add", "c.txt"]).unwrap();
        run(root, &["commit", "-m", "side"]).unwrap();

        run(root, &["switch", "main"]).unwrap();
        std::fs::write(&path, "head\nmain\ntail\n").unwrap();
        run(root, &["add", "c.txt"]).unwrap();
        run(root, &["commit", "-m", "main"]).unwrap();
        assert!(run(root, &["merge", "side"]).is_err());

        let mut edit = ConflictEdit::open(root, "c.txt".into()).unwrap();
        assert!(edit.has_conflict_markers());
        edit.set_hunk_choice(0, HunkChoice::Neither);
        assert!(!edit.has_conflict_markers());
        assert_eq!(edit.text, "head\ntail\n");

        // External modification on disk must be rejected before overwriting
        let backup = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{backup}\nextra\n")).unwrap();
        assert!(edit.save(root).is_err());

        // Restoring original disk content allows save to succeed cleanly
        std::fs::write(&path, backup).unwrap();
        edit.save(root).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "head\ntail\n");
    }

    #[test]
    fn detects_missing_hooks_for_lefthook_overcommit_non_executable_and_bad_hookspath() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();

        // Lefthook
        std::fs::write(dir.path().join("lefthook.yml"), "pre-commit:\n").unwrap();
        let w = detect_missing_git_hooks(root).expect("should warn for lefthook");
        assert_eq!(w.tool, "Lefthook");
        assert_eq!(w.install_hint, "lefthook install");
        std::fs::remove_file(dir.path().join("lefthook.yml")).unwrap();

        // Overcommit
        std::fs::write(dir.path().join(".overcommit.yml"), "PreCommit:\n").unwrap();
        let w = detect_missing_git_hooks(root).expect("should warn for overcommit");
        assert_eq!(w.tool, "Overcommit");
        std::fs::remove_file(dir.path().join(".overcommit.yml")).unwrap();

        // package.json Husky
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"devDependencies":{"husky":"^9.0.0"}}"#,
        )
        .unwrap();
        let w = detect_missing_git_hooks(root).expect("should warn for package.json husky");
        assert_eq!(w.tool, "Husky");
        std::fs::remove_file(dir.path().join("package.json")).unwrap();

        // core.hooksPath pointing to missing dir
        run(root, &["config", "core.hooksPath", "missing-hooks-dir"]).unwrap();
        let w = detect_missing_git_hooks(root).expect("should warn for missing hooksPath");
        assert_eq!(w.tool, "core.hooksPath");

        // core.hooksPath pointing to dir with non-executable hook
        std::fs::create_dir_all(dir.path().join("missing-hooks-dir")).unwrap();
        std::fs::write(
            dir.path().join("missing-hooks-dir/pre-commit"),
            "#!/bin/sh\nexit 0\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                dir.path().join("missing-hooks-dir/pre-commit"),
                std::fs::Permissions::from_mode(0o644),
            )
            .unwrap();
            let w = detect_missing_git_hooks(root).expect("should warn for non-executable hook");
            assert!(w.install_hint.contains("chmod +x"));
        }
    }

    #[test]
    fn interactive_rebase_picks_drops_and_fixups_commits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("a.txt"), "base\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();
        let base_sha = head_sha(root).unwrap();

        std::fs::write(dir.path().join("a.txt"), "base\nkeep1\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "first"]).unwrap();

        std::fs::write(dir.path().join("drop.txt"), "temporary\n").unwrap();
        run(root, &["add", "drop.txt"]).unwrap();
        run(root, &["commit", "-m", "drop-me"]).unwrap();

        std::fs::write(dir.path().join("a.txt"), "base\nkeep1\nfixup2\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "fixup-first"]).unwrap();

        let commits = rebase_commits(root, &base_sha).unwrap();
        assert_eq!(commits.len(), 3);
        assert_eq!(commits[0].1, "first");
        assert_eq!(commits[1].1, "drop-me");
        assert_eq!(commits[2].1, "fixup-first");

        // Reject malformed rebase instructions
        assert!(run_interactive_rebase(root, &base_sha, &["exec rm -rf /".into()], &[]).is_err());

        // Pick first, drop second, fixup third into first
        let plan = vec![
            format!("pick {}", commits[0].0),
            format!("drop {}", commits[1].0),
            format!("fixup {}", commits[2].0),
        ];
        run_interactive_rebase(root, &base_sha, &plan, &[]).unwrap();

        let after = rebase_commits(root, &base_sha).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].1, "first");
        assert!(!dir.path().join("drop.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "base\nkeep1\nfixup2\n"
        );
    }

    #[test]
    fn binary_kind_detection_and_image_dimensions_parse_headers() {
        // PNG header (120 x 80)
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&120u32.to_be_bytes());
        png.extend_from_slice(&80u32.to_be_bytes());
        assert_eq!(detect_binary_kind("icon.bin", &png), "PNG Image");
        assert_eq!(image_dimensions(&png), Some((120, 80)));

        // GIF89a header (320 x 240)
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&240u16.to_le_bytes());
        assert_eq!(detect_binary_kind("anim.dat", &gif), "GIF Image");
        assert_eq!(image_dimensions(&gif), Some((320, 240)));

        // BMP header (64 x 48)
        let mut bmp = vec![0u8; 26];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[18..22].copy_from_slice(&64i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-48i32).to_le_bytes());
        assert_eq!(detect_binary_kind("pic.bin", &bmp), "BMP Image");
        assert_eq!(image_dimensions(&bmp), Some((64, 48)));

        // JPEG SOF0 header (640 x 480)
        let jpeg = [
            0xff, 0xd8, // SOI
            0xff, 0xc0, // SOF0
            0x00, 0x0b, // length
            0x08, // precision
            0x01, 0xe0, // height = 480
            0x02, 0x80, // width = 640
            0x03, 0x00,
        ];
        assert_eq!(detect_binary_kind("photo.dat", &jpeg), "JPEG Image");
        assert_eq!(image_dimensions(&jpeg), Some((640, 480)));
        assert_eq!(image_dimensions(b"not an image"), None);

        // Other binary signatures and extension fallbacks
        assert_eq!(detect_binary_kind("f", b"RIFF\x00\x00\x00\x00WEBP"), "WebP Image");
        assert_eq!(detect_binary_kind("f", b"%PDF-1.7"), "PDF Document");
        assert_eq!(detect_binary_kind("f", b"PK\x03\x04"), "ZIP Archive");
        assert_eq!(detect_binary_kind("f", &[0x1f, 0x8b, 0x08]), "GZIP Archive");
        assert_eq!(detect_binary_kind("f", b"\x00asm\x01\x00"), "WebAssembly Module");
        assert_eq!(detect_binary_kind("f", b"SQLite format 3\0"), "SQLite Database");
        assert_eq!(detect_binary_kind("f", b"\x7fELF"), "ELF Executable");
        assert_eq!(detect_binary_kind("f", &[0xcf, 0xfa, 0xed, 0xfe]), "Mach-O Binary");
        assert_eq!(detect_binary_kind("font.woff2", b"xxxx"), "Font File");
        assert_eq!(detect_binary_kind("clip.mp4", b"xxxx"), "Video File");
        assert_eq!(detect_binary_kind("unknown.xyz", b"xxxx"), "Binary File");

        assert!(is_image_path("assets/Logo.PNG"));
        assert!(is_image_path("photo.webp"));
        assert!(!is_image_path("src/main.rs"));
    }

    #[test]
    fn branch_comparison_grep_contributors_and_reflog() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Alice"]).unwrap();
        run(root, &["config", "user.email", "alice@example.com"]).unwrap();

        std::fs::write(dir.path().join("app.rs"), "fn main() { println!(\"hello\"); }\n").unwrap();
        run(root, &["add", "app.rs"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        run(root, &["checkout", "-b", "feature"]).unwrap();
        std::fs::write(dir.path().join("feat.rs"), "pub fn needle_token() -> i32 { 7 }\n").unwrap();
        run(root, &["add", "feat.rs"]).unwrap();
        run(root, &["commit", "-m", "add feature"]).unwrap();
        let feat_sha = head_sha(root).unwrap();

        let main_ids = branch_commit_ids(root, "main", 50).unwrap();
        let feat_ids = branch_commit_ids(root, "feature", 50).unwrap();
        assert_eq!(main_ids.len(), 1);
        assert_eq!(feat_ids.len(), 2);

        let exclusive = branch_exclusive_commit_ids(root, "refs/heads/feature", 50).unwrap();
        assert_eq!(exclusive.len(), 1);
        assert!(exclusive.contains(&feat_sha));

        let diff = compare_revisions(root, "main", "feature").unwrap();
        assert!(diff.contains("feat.rs"));

        let hits = grep_files(root, "needle_token").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "feat.rs");
        assert_eq!(hits[0].1, 1);

        let contribs = contributors(root).unwrap();
        assert_eq!(contribs.len(), 1);
        assert_eq!(contribs[0].0, 2);
        assert!(contribs[0].1.contains("Alice"));

        let log = reflog(root).unwrap();
        assert!(log.len() >= 2);
    }

    #[test]
    fn conflict_editor_toggle_accept_all_reset_and_branch_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        let path = dir.path().join("m.txt");
        std::fs::write(&path, "top\na\nmid1\nmid2\nmid3\nmid4\nb\nend\n").unwrap();
        run(root, &["add", "m.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();

        run(root, &["checkout", "-b", "side"]).unwrap();
        std::fs::write(&path, "top\na-theirs\nmid1\nmid2\nmid3\nmid4\nb-theirs\nend\n").unwrap();
        run(root, &["add", "m.txt"]).unwrap();
        run(root, &["commit", "-m", "side"]).unwrap();

        run(root, &["switch", "main"]).unwrap();
        std::fs::write(&path, "top\na-ours\nmid1\nmid2\nmid3\nmid4\nb-ours\nend\n").unwrap();
        run(root, &["add", "m.txt"]).unwrap();
        run(root, &["commit", "-m", "main"]).unwrap();
        assert!(run(root, &["merge", "side"]).is_err());

        let mut edit = ConflictEdit::open(root, "m.txt".into()).unwrap();
        assert_eq!(edit.total_hunks(), 2);
        assert_eq!(edit.resolved_hunks(), 0);

        // Toggle ours on -> both -> theirs -> unresolved
        edit.toggle_hunk_side(0, false);
        assert_eq!(edit.resolved_hunks(), 1);
        edit.toggle_hunk_side(0, true);
        assert!(edit.text.contains("a-ours\na-theirs"));
        edit.toggle_hunk_side(0, false);
        assert!(!edit.text.contains("a-ours"));
        assert!(edit.text.contains("a-theirs"));
        edit.toggle_hunk_side(0, true);
        assert_eq!(edit.resolved_hunks(), 0);

        edit.accept_all(HunkChoice::Ours);
        assert_eq!(edit.resolved_hunks(), 2);
        assert!(!edit.has_conflict_markers());
        assert!(!edit.is_manually_edited());
        assert_eq!(edit.text, "top\na-ours\nmid1\nmid2\nmid3\nmid4\nb-ours\nend\n");

        // Hunk navigation wraps around cleanly
        edit.active_hunk = 0;
        edit.next_hunk();
        assert_eq!(edit.active_hunk, 1);
        edit.next_hunk();
        assert_eq!(edit.active_hunk, 0);
        edit.prev_hunk();
        assert_eq!(edit.active_hunk, 1);

        // Manual edit detection
        edit.text.push_str("// custom note\n");
        assert!(edit.is_manually_edited());

        // Preview sample has diff3 base lines and mixed resolved/unresolved hunks
        let sample = ConflictEdit::sample_for_preview();
        assert_eq!(sample.total_hunks(), 2);
        assert_eq!(sample.resolved_hunks(), 1);
        assert!(sample.has_base_lines());
        assert!(sample.has_conflict_markers());

        edit.reset_choices();
        assert_eq!(edit.resolved_hunks(), 0);
        assert!(edit.has_conflict_markers());

        // Branch name validation, literal ignore patterns, and remote URLs
        assert!(is_valid_branch_name("feature/my-branch"));
        assert!(!is_valid_branch_name("bad..name"));
        assert!(!is_valid_branch_name("has space"));
        assert_eq!(literal_ignore_pattern("src/[test]*.rs"), "/src/\\[test\\]\\*.rs");
        assert_eq!(
            branch_remote_url("git@github.com:org/repo.git", "feat/ui").as_deref(),
            Some("https://github.com/org/repo/tree/feat/ui")
        );
        assert_eq!(
            branch_remote_url("https://gitlab.example.com/team/app.git", "main").as_deref(),
            Some("https://gitlab.example.com/team/app/-/tree/main")
        );
    }

    #[test]
    fn create_branch_from_earlier_commit_checks_out_target_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("f.txt"), "v1\n").unwrap();
        run(root, &["add", "f.txt"]).unwrap();
        run(root, &["commit", "-m", "first"]).unwrap();
        let first_sha = head_sha(root).unwrap();

        std::fs::write(dir.path().join("f.txt"), "v2\n").unwrap();
        run(root, &["add", "f.txt"]).unwrap();
        run(root, &["commit", "-m", "second"]).unwrap();

        run(root, &["switch", "-c", "from-first", "--", &first_sha]).unwrap();
        assert_eq!(current_branch(root).as_deref(), Some("from-first"));
        assert_eq!(head_sha(root).as_deref(), Some(first_sha.as_str()));
        assert_eq!(std::fs::read_to_string(dir.path().join("f.txt")).unwrap(), "v1\n");
    }

    #[test]
    fn file_history_blame_and_commit_metadata_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Alice"]).unwrap();
        run(root, &["config", "user.email", "alice@example.com"]).unwrap();

        std::fs::write(dir.path().join("lib.rs"), "fn a() {}\n").unwrap();
        run(root, &["add", "lib.rs"]).unwrap();
        run(root, &["commit", "-m", "add a"]).unwrap();

        std::fs::write(dir.path().join("lib.rs"), "fn a() {}\nfn b() {}\n").unwrap();
        run(root, &["add", "lib.rs"]).unwrap();
        run(root, &["commit", "-m", "add b"]).unwrap();
        let tip = head_sha(root).unwrap();

        let entries = file_history_entries(root, "HEAD", "lib.rs").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].subject, "add b");
        assert_eq!(entries[1].subject, "add a");
        assert!(entries.iter().all(|entry| entry.email == run(root, &["config", "user.email"]).unwrap().trim()));

        let blame = file_blame_lines(root, "HEAD", "lib.rs").unwrap();
        assert_eq!(blame.len(), 2);
        assert_eq!(blame[0].summary, "add a");
        assert_eq!(blame[1].summary, "add b");

        let statuses = commit_file_statuses(root, &tip).unwrap();
        assert_eq!(statuses.get("lib.rs").copied(), Some('M'));

        let numstat = commit_file_numstat(root, &tip).unwrap();
        assert_eq!(numstat.get("lib.rs"), Some(&(1, 0)));

        let bytes = show_file_bytes(root, &tip, "lib.rs").unwrap();
        assert_eq!(bytes, b"fn a() {}\nfn b() {}\n");
        assert_eq!(object_size(root, &tip, "lib.rs"), Some(20));

        let patch = String::from_utf8(commit_patch(root, &tip).unwrap()).unwrap();
        assert!(patch.contains("+fn b() {}"));
    }

    #[test]
    fn wip_patch_and_list_local_config_reflect_repo_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();
        run(root, &["config", "gitscylla.customkey", "customval"]).unwrap();

        std::fs::write(dir.path().join("note.txt"), "hello\n").unwrap();
        run(root, &["add", "note.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        std::fs::write(dir.path().join("note.txt"), "hello\nworld\n").unwrap();
        let patch = String::from_utf8(wip_patch(root).unwrap()).unwrap();
        assert!(patch.contains("+world"));

        let cfg = list_local_config(root).unwrap();
        assert!(cfg
            .iter()
            .any(|(k, v)| k == "gitscylla.customkey" && v == "customval"));
    }

    #[test]
    fn guard_undo_redo_and_guard_history_target_detect_drift() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "c1"]).unwrap();
        let c1 = head_sha(root).unwrap();

        assert!(guard_undo_redo(root, &c1, "main").is_ok());
        assert!(guard_undo_redo(root, &c1, "other").is_err());
        assert!(guard_history_target(root, &(Some("main".into()), Some(c1.clone()))).is_ok());

        std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "c2"]).unwrap();

        assert!(guard_undo_redo(root, &c1, "main").is_err());
        assert!(guard_history_target(root, &(Some("main".into()), Some(c1))).is_err());
    }

    #[test]
    fn worktrees_list_and_stash_inspection_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("app.txt"), "v1\n").unwrap();
        run(root, &["add", "app.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        // Stash a modification and inspect it
        std::fs::write(dir.path().join("app.txt"), "v2-stashed\n").unwrap();
        run(root, &["stash", "push", "-m", "my-stash"]).unwrap();

        let st_commit = stash_commit(root, "stash@{0}").unwrap();
        assert!(st_commit.subject.contains("my-stash"));
        let (paths, statuses) = stash_paths_and_statuses(root, "stash@{0}").unwrap();
        assert_eq!(paths, vec!["app.txt".to_string()]);
        assert_eq!(statuses.get("app.txt").copied(), Some('M'));
        let st_diff = stash_file_diff(root, "stash@{0}", "app.txt", 3, false).unwrap();
        assert!(st_diff.contains("+v2-stashed"));

        // Add a linked worktree and verify load() discovers it
        let wt_dir = tempfile::tempdir().unwrap();
        let wt_path = wt_dir.path().join("linked-wt");
        run(
            root,
            &["worktree", "add", "-b", "wt-branch", wt_path.to_str().unwrap()],
        )
        .unwrap();
        let repo = load(root).unwrap();
        assert!(repo
            .worktrees
            .iter()
            .any(|wt| wt.branch.as_deref() == Some("wt-branch")));
    }

    #[test]
    fn diff_paths_and_statuses_and_numstat_cover_added_modified_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("keep.txt"), "a\n").unwrap();
        std::fs::write(dir.path().join("gone.txt"), "bye\n").unwrap();
        run(root, &["add", "."]).unwrap();
        run(root, &["commit", "-m", "c1"]).unwrap();
        let c1 = head_sha(root).unwrap();

        std::fs::write(dir.path().join("keep.txt"), "a\nb\n").unwrap();
        std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
        std::fs::write(dir.path().join("added.txt"), "hi\nthere\n").unwrap();
        run(root, &["add", "-A"]).unwrap();
        run(root, &["commit", "-m", "c2"]).unwrap();
        let c2 = head_sha(root).unwrap();

        let (paths, statuses) = diff_paths_and_statuses(root, &c1, &c2).unwrap();
        assert_eq!(paths.len(), 3);
        assert_eq!(statuses.get("added.txt").copied(), Some('A'));
        assert_eq!(statuses.get("keep.txt").copied(), Some('M'));
        assert_eq!(statuses.get("gone.txt").copied(), Some('D'));

        let numstat = diff_file_numstat(root, &c1, &c2).unwrap();
        assert_eq!(numstat.get("added.txt"), Some(&(2, 0)));
        assert_eq!(numstat.get("keep.txt"), Some(&(1, 0)));
        assert_eq!(numstat.get("gone.txt"), Some(&(0, 1)));
    }

    #[test]
    fn repo_summary_and_is_own_git_repo_root_and_empty_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        assert!(!is_own_git_repo_root(root));

        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();
        assert!(is_own_git_repo_root(root));

        let sub = dir.path().join("nested");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(!is_own_git_repo_root(sub.to_str().unwrap()));

        let empty = find_empty_untracked_dirs(root, &[]);
        assert!(empty.iter().any(|d| d == "nested/"));
        ensure_gitkeep_in_empty_dir(root, "nested/").unwrap();
        assert!(sub.join(".gitkeep").exists());

        std::fs::write(dir.path().join("a.txt"), "ok\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "first"]).unwrap();
        let summary = repo_summary(root);
        assert_eq!(summary.branch, "main");
        assert!(summary.wip_count >= 1);
    }

    #[test]
    fn untracked_file_diff_supports_staging_and_no_trailing_newline() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("init.txt"), "base\n").unwrap();
        run(root, &["add", "init.txt"]).unwrap();
        run(root, &["commit", "-m", "init"]).unwrap();

        // Untracked file without trailing newline
        let content = "alpha\nbeta";
        std::fs::write(dir.path().join("added.txt"), content).unwrap();
        let diff = format_untracked_file_diff("added.txt", content);
        assert!(diff.contains("\\ No newline at end of file"));

        // Applying hunk 0 to the index stages the newly added file cleanly
        apply_hunk(root, &diff, 0, false).unwrap();
        let staged = run(root, &["show", ":added.txt"]).unwrap();
        assert_eq!(staged, "alpha\nbeta");

        // Empty untracked file produces valid headers with no hunk
        let empty = format_untracked_file_diff("empty.txt", "");
        assert!(empty.contains("--- /dev/null"));
        assert!(!empty.contains("@@"));
    }

    #[test]
    fn apply_composed_commits_splits_working_tree_and_recomposes_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Test"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("a.txt"), "base\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // 1. Compose 2 commits from 2 staged files (modified + newly staged)
        std::fs::write(dir.path().join("a.txt"), "updated\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "new file\n").unwrap();
        run(root, &["add", "a.txt", "b.txt"]).unwrap();
        let created = apply_composed_commits(
            root,
            &[
                ("Update a".into(), "Body a".into(), vec!["a.txt".into()]),
                ("Add b".into(), String::new(), vec!["b.txt".into()]),
            ],
            false,
        )
        .unwrap();
        assert_eq!(created, 2);
        let log = run(root, &["log", "--format=%s", "-n", "3"]).unwrap();
        let subjects: Vec<&str> = log.lines().collect();
        assert_eq!(subjects, vec!["Add b", "Update a", "initial"]);

        // 2. Make a combined HEAD commit touching 2 files, then recompose HEAD into 2 commits
        std::fs::write(dir.path().join("a.txt"), "a2\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "b2\n").unwrap();
        run(root, &["add", "a.txt", "b.txt"]).unwrap();
        run(root, &["commit", "-m", "combined"]).unwrap();

        let split = apply_composed_commits(
            root,
            &[
                ("Split a2".into(), String::new(), vec!["a.txt".into()]),
                ("Split b2".into(), String::new(), vec!["b.txt".into()]),
            ],
            true,
        )
        .unwrap();
        assert_eq!(split, 2);
        let log2 = run(root, &["log", "--format=%s", "-n", "3"]).unwrap();
        let subjects2: Vec<&str> = log2.lines().collect();
        assert_eq!(subjects2, vec!["Split b2", "Split a2", "Add b"]);

        // 3. Recompose must reject merge commits instead of dropping the second parent
        run(root, &["checkout", "-b", "side"]).unwrap();
        std::fs::write(dir.path().join("side.txt"), "s\n").unwrap();
        run(root, &["add", "side.txt"]).unwrap();
        run(root, &["commit", "-m", "side"]).unwrap();
        run(root, &["switch", "main"]).unwrap();
        std::fs::write(dir.path().join("main2.txt"), "m\n").unwrap();
        run(root, &["add", "main2.txt"]).unwrap();
        run(root, &["commit", "-m", "main2"]).unwrap();
        run(root, &["merge", "--no-ff", "-m", "merge side", "side"]).unwrap();
        let merge_head = head_sha(root).unwrap();
        let err = apply_composed_commits(
            root,
            &[("Bad split".into(), String::new(), vec!["side.txt".into()])],
            true,
        )
        .unwrap_err();
        assert!(err.contains("merge commit"));
        assert_eq!(head_sha(root).as_deref(), Some(merge_head.as_str()));

        // 4. Compose works cleanly on an unborn branch with pre-staged files
        let dir2 = tempfile::tempdir().unwrap();
        let root2 = dir2.path().to_str().unwrap();
        run(root2, &["init", "-b", "main"]).unwrap();
        run(root2, &["config", "user.name", "Test"]).unwrap();
        run(root2, &["config", "user.email", "test@example.com"]).unwrap();
        std::fs::write(dir2.path().join("x.txt"), "x\n").unwrap();
        std::fs::write(dir2.path().join("y.txt"), "y\n").unwrap();
        run(root2, &["add", "x.txt", "y.txt"]).unwrap();
        let n = apply_composed_commits(
            root2,
            &[
                ("First x".into(), String::new(), vec!["x.txt".into()]),
                ("Second y".into(), String::new(), vec!["y.txt".into()]),
            ],
            false,
        )
        .unwrap();
        assert_eq!(n, 2);
        let log_unborn = run(root2, &["log", "--format=%s"]).unwrap();
        assert_eq!(log_unborn.lines().collect::<Vec<_>>(), vec!["Second y", "First x"]);
    }

    #[test]
    fn branch_upstream_accepts_short_merge_ref_without_refs_heads_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "branch.main.remote", "origin"]).unwrap();
        run(root, &["config", "branch.main.merge", "main"]).unwrap();

        assert_eq!(
            branch_upstream(root, "main"),
            Some(("origin".into(), "main".into()))
        );
    }

    #[test]
    fn blame_porcelain_preserves_original_metadata_when_commit_repeats_non_contiguously() {
        let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let raw = format!(
            "{sha_a} 1 1 1\n\
             author Alice\n\
             author-time 1700000000\n\
             summary Initial commit\n\
             \tline 1 from A\n\
             {sha_b} 2 2 1\n\
             author Bob\n\
             author-mail <bob@example.com>\n\
             author-time 1700086400\n\
             summary Middle fix\n\
             \tline 2 from B\n\
             {sha_a} 3 3 1\n\
             \tline 3 from A again\n"
        );
        let parsed = parse_blame_porcelain(&raw);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].author, "Alice");
        assert_eq!(parsed[0].summary, "Initial commit");
        assert_eq!(parsed[1].author, "Bob");
        assert_eq!((&*parsed[1].email, &*parsed[2].email), ("bob@example.com", ""));
        assert_eq!(parsed[1].summary, "Middle fix");
        // Line 3 repeats sha_a without metadata headers; must restore Alice's metadata, not Bob's!
        assert_eq!(parsed[2].sha, sha_a);
        assert_eq!(parsed[2].author, "Alice");
        assert_eq!(parsed[2].summary, "Initial commit");
        assert_eq!(parsed[2].timestamp, 1_700_000_000);
    }

    #[test]
    fn history_action_cherry_pick_and_revert_accept_end_of_options_and_commit_paths_disambiguates_refs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();

        std::fs::write(dir.path().join("main"), "same name as branch\n").unwrap();
        run(root, &["add", "main"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // commit_paths must disambiguate a branch name that matches a working-tree filename.
        let paths = commit_paths(root, "main", false).unwrap();
        assert_eq!(paths, vec!["main".to_string()]);
        let all_paths = commit_paths(root, "main", true).unwrap();
        assert_eq!(all_paths, vec!["main".to_string()]);

        std::fs::write(dir.path().join("feature.txt"), "hello\n").unwrap();
        run(root, &["add", "feature.txt"]).unwrap();
        run(root, &["commit", "-m", "add feature"]).unwrap();
        let feature_sha = head_sha(root).unwrap();

        // UI passes `--end-of-options` before the SHA; revert and cherry-pick must both succeed.
        run_history_action(root, &["revert", "--no-edit", "--end-of-options", &feature_sha])
            .expect("revert with --end-of-options should succeed");
        assert!(!dir.path().join("feature.txt").exists());

        run_history_action(root, &["cherry-pick", "--end-of-options", &feature_sha])
            .expect("cherry-pick with --end-of-options should succeed");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("feature.txt")).unwrap(),
            "hello\n"
        );
    }

    #[test]
    fn export_commit_archive_writes_valid_zip_for_commit_sha() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();
        std::fs::write(dir.path().join("hello.txt"), "archive content\n").unwrap();
        run(root, &["add", "hello.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();
        let sha = head_sha(root).unwrap();

        let zip_path = dir.path().join("snapshot.zip");
        export_commit_archive(root, &sha, zip_path.to_str().unwrap())
            .expect("export_commit_archive should succeed");
        let bytes = std::fs::read(&zip_path).unwrap();
        assert!(bytes.starts_with(b"PK\x03\x04"), "expected ZIP magic header");
    }

    #[test]
    fn unset_fixed_value_removes_single_entry_from_multivalued_local_config() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "--local", "--add", "custom.multi", "alpha"]).unwrap();
        run(root, &["config", "--local", "--add", "custom.multi", "beta"]).unwrap();

        run(
            root,
            &["config", "--local", "--unset", "--fixed-value", "--", "custom.multi", "alpha"],
        )
        .expect("unsetting one value from a multi-valued key should succeed");

        let entries = list_local_config(root).unwrap();
        let remaining: Vec<&str> = entries
            .iter()
            .filter(|(k, _)| k == "custom.multi")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(remaining, vec!["beta"]);
    }

    #[test]
    fn atomic_config_edit_supports_unsetting_existing_and_absent_keys() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "--local", "user.signingkey", "KEY123"]).unwrap();

        edit_local_config_atomically(root, || {
            Ok(vec![
                ["--unset-all", "user.signingkey", ""],
                ["--unset-all", "user.nonexistent", ""],
                ["", "user.name", "Alice"],
            ])
        })
        .expect("atomic config edit should unset existing and ignore absent keys");

        assert!(run(root, &["config", "--local", "--get", "user.signingkey"]).is_err());
        assert_eq!(
            run(root, &["config", "--local", "--get", "user.name"]).unwrap().trim(),
            "Alice"
        );
    }

    #[test]
    fn parse_coauthors_handles_multibyte_utf8_across_prefix_boundary() {
        let body = "🚀🎉🔥✨🌟💡 release notes\n日本語のコミットメッセージです\nCo-authored-by: Ada Lovelace <ada@example.com>\n";
        let authors = parse_coauthors(body);
        assert_eq!(authors, vec!["Ada Lovelace"]);
    }

    #[test]
    fn apply_composed_hunk_commits_splits_same_file_hunks_out_of_order_and_recomposes_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();

        let mut base_lines: Vec<String> = (1..=30).map(|i| format!("line {i}")).collect();
        std::fs::write(dir.path().join("app.txt"), base_lines.join("\n") + "\n").unwrap();
        run(root, &["add", "app.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // Modify 3 separated regions in the SAME file (3 distinct hunks) + add a new file,
        // stage them, then make unstaged edits to notes.txt and add an untracked unstaged.txt.
        base_lines[1] = "line 2 edited\nline 2 extra".into();
        base_lines[14] = "line 15 edited".into();
        base_lines[28] = "line 29 edited\nline 29 extra a\nline 29 extra b".into();
        std::fs::write(dir.path().join("app.txt"), base_lines.join("\n") + "\n").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "staged v1\n").unwrap();
        run(root, &["add", "app.txt", "notes.txt"]).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "working v2\n").unwrap();
        std::fs::write(dir.path().join("unstaged.txt"), "keep out of commits\n").unwrap();

        let diff = run(root, &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap();
        let files = vec!["app.txt".to_string(), "notes.txt".to_string()];
        let hunks = extract_diff_hunks(&diff, &files);
        assert_eq!(hunks.len(), 4, "expected 3 staged hunks in app.txt + 1 staged whole-file unit for notes.txt");
        assert!(!hunks[0].whole_file && !hunks[1].whole_file && !hunks[2].whole_file);
        assert!(hunks[3].whole_file);

        // Apply OUT OF ORDER across 3 commits: H3 first, then H1 + H4, then H2!
        let plan = vec![
            ("Bottom change".to_string(), String::new(), vec!["H3".to_string()]),
            ("Top change and notes".to_string(), String::new(), vec!["H1".to_string(), "H4".to_string()]),
            ("Middle change".to_string(), String::new(), vec!["H2".to_string()]),
        ];
        let created = apply_composed_hunk_commits(root, &hunks, &plan, false, false)
            .expect("hunk-level compose should succeed");
        assert_eq!(created, 3);

        // Unstaged changes must remain untouched and out of all commits!
        assert_eq!(
            run(root, &["show", "HEAD:notes.txt"]).unwrap(),
            "staged v1\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "working v2\n"
        );
        let status = run(root, &["status", "--porcelain"]).unwrap();
        assert!(status.contains(" M notes.txt"), "notes.txt unstaged edit must remain: {status}");
        assert!(status.contains("?? unstaged.txt"), "unstaged.txt must remain untracked: {status}");
        assert!(run(root, &["show", "HEAD:unstaged.txt"]).is_err());

        // Clean unstaged changes before testing Recompose HEAD.
        run(root, &["checkout", "--", "notes.txt"]).unwrap();
        std::fs::remove_file(dir.path().join("unstaged.txt")).unwrap();
        assert!(run(root, &["status", "--porcelain"]).unwrap().trim().is_empty());

        let log = run(root, &["log", "--format=%s", "-n", "4"]).unwrap();
        let subjects: Vec<&str> = log.lines().collect();
        assert_eq!(subjects, vec!["Middle change", "Top change and notes", "Bottom change", "initial"]);

        // Now test Recompose HEAD on a single commit with 2 hunks in the same file.
        let mut v2 = base_lines.clone();
        v2[0] = "header updated".into();
        v2[29] = "footer updated".into();
        std::fs::write(dir.path().join("app.txt"), v2.join("\n") + "\n").unwrap();
        run(root, &["add", "app.txt"]).unwrap();
        run(root, &["commit", "-m", "combined header and footer"]).unwrap();
        let head = head_sha(root).unwrap();
        let show_diff = run(root, &["show", "--format=", "--no-ext-diff", "--no-textconv", "--no-color", &head, "--"]).unwrap();
        let re_hunks = extract_diff_hunks(&show_diff, &["app.txt".to_string()]);
        assert_eq!(re_hunks.len(), 2);
        let re_plan = vec![
            ("Update header".to_string(), String::new(), vec!["H1".to_string()]),
            ("Update footer".to_string(), String::new(), vec!["H2".to_string()]),
        ];
        let re_created = apply_composed_hunk_commits(root, &re_hunks, &re_plan, true, false)
            .expect("hunk-level recompose of HEAD should succeed");
        assert_eq!(re_created, 2);
        assert!(run(root, &["status", "--porcelain"]).unwrap().trim().is_empty());
        let log2 = run(root, &["log", "--format=%s", "-n", "3"]).unwrap();
        let subjects2: Vec<&str> = log2.lines().collect();
        assert_eq!(subjects2, vec!["Update footer", "Update header", "Middle change"]);
    }

    #[test]
    fn apply_composed_hunk_commits_handles_renames_commas_and_restores_index_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();

        std::fs::write(dir.path().join("old.txt"), "hello world\n").unwrap();
        run(root, &["add", "old.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // Stage a rename + a newly staged file whose name contains a comma.
        run(root, &["mv", "old.txt", "new.txt"]).unwrap();
        std::fs::write(dir.path().join("a,b.txt"), "comma file\n").unwrap();
        run(root, &["add", "a,b.txt"]).unwrap();
        let staged_before = run(root, &["write-tree"]).unwrap();

        // 1. Failing plan before commit #1 must restore the exact original staged index!
        let diff = run(
            root,
            &[
                "-c", "core.quotePath=false",
                "-c", "diff.noprefix=false",
                "-c", "diff.mnemonicPrefix=false",
                "diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "--",
            ],
        )
        .unwrap();
        let hunks = extract_diff_hunks(&diff, &["new.txt".into(), "a,b.txt".into()]);
        assert_eq!(hunks.len(), 2, "expected 1 rename unit + 1 comma-file unit");
        let rename_unit = hunks.iter().find(|h| h.path == "new.txt").unwrap();
        assert_eq!(rename_unit.old_path.as_deref(), Some("old.txt"));

        let bad_plan = vec![("No matching hunk".to_string(), String::new(), vec!["H999".to_string()])];
        assert!(apply_composed_hunk_commits(root, &hunks, &bad_plan, false, false).is_err());
        assert_eq!(
            run(root, &["write-tree"]).unwrap(),
            staged_before,
            "failed compose must restore original staged index"
        );

        // 2. Valid plan commits rename (removing old.txt!) and comma filename cleanly.
        let comma_unit = hunks.iter().find(|h| h.path == "a,b.txt").unwrap();
        let plan = vec![
            ("Rename old to new".to_string(), String::new(), vec![rename_unit.id.clone()]),
            ("Add comma file".to_string(), String::new(), vec![comma_unit.id.clone()]),
        ];
        let created = apply_composed_hunk_commits(root, &hunks, &plan, false, false)
            .expect("rename + comma file compose should succeed");
        assert_eq!(created, 2);
        assert!(run(root, &["show", "HEAD:old.txt"]).is_err(), "old.txt must be removed on rename");
        assert_eq!(run(root, &["show", "HEAD:new.txt"]).unwrap(), "hello world\n");
        assert_eq!(run(root, &["show", "HEAD:a,b.txt"]).unwrap(), "comma file\n");
        assert!(run(root, &["status", "--porcelain"]).unwrap().trim().is_empty());

        // 3. Mode-only diff with " b/" in path and symlink/submodule diffs must be whole-file units.
        let special_diff = "\
diff --git a/dir b/script.sh b/dir b/script.sh
old mode 100644
new mode 100755
diff --git a/link b/link
index 1111111..2222222 120000
--- a/link
+++ b/link
@@ -1 +1 @@
-target1
+target2
diff --git a/sub b/sub
index 1111111..2222222 160000
--- a/sub
+++ b/sub
@@ -1 +1 @@
-Subproject commit 1111111111111111111111111111111111111111
+Subproject commit 2222222222222222222222222222222222222222
";
        let special = extract_diff_hunks(special_diff, &[]);
        assert_eq!(special.len(), 3);
        assert_eq!(special[0].path, "dir b/script.sh");
        assert!(special[0].whole_file);
        assert_eq!(special[1].path, "link");
        assert!(special[1].whole_file);
        assert_eq!(special[2].path, "sub");
        assert!(special[2].whole_file);
    }

    #[test]
    fn apply_composed_hunk_commits_supports_individual_out_of_order_commits_preserving_remaining_staged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init", "-b", "main"]).unwrap();
        run(root, &["config", "user.name", "Tester"]).unwrap();
        run(root, &["config", "user.email", "tester@example.com"]).unwrap();

        let mut base_lines: Vec<String> = (1..=30).map(|i| format!("line {i}")).collect();
        std::fs::write(dir.path().join("app.txt"), base_lines.join("\n") + "\n").unwrap();
        run(root, &["add", "app.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // Stage 3 separated hunks in app.txt + 1 newly staged file notes.txt, plus unstaged edits.
        base_lines[1] = "line 2 staged\nline 2 extra".into();
        base_lines[14] = "line 15 staged".into();
        base_lines[28] = "line 29 staged\nline 29 extra".into();
        std::fs::write(dir.path().join("app.txt"), base_lines.join("\n") + "\n").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "staged note\n").unwrap();
        run(root, &["add", "app.txt", "notes.txt"]).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "unstaged note edit\n").unwrap();
        std::fs::write(dir.path().join("extra.txt"), "untracked\n").unwrap();

        let diff = run(root, &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap();
        let hunks = extract_diff_hunks(&diff, &["app.txt".into(), "notes.txt".into()]);
        assert_eq!(hunks.len(), 4);

        let mut deltas = std::collections::HashMap::new();
        // Commit #1 individually: H2 (middle hunk) — H1, H3, H4 must remain staged!
        let n1 = apply_composed_hunk_commits_with_state(
            root,
            &hunks,
            &[("Middle hunk only".into(), String::new(), vec!["H2".into()])],
            false,
            false,
            true,
            &mut deltas,
        )
        .expect("first individual commit should succeed");
        assert_eq!(n1, 1);
        let staged_after_1 = run(root, &["diff", "--cached", "--name-only"]).unwrap();
        assert!(staged_after_1.contains("app.txt") && staged_after_1.contains("notes.txt"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "unstaged note edit\n"
        );

        // Commit #2 individually: H1 + H4 — H3 must still remain staged!
        let n2 = apply_composed_hunk_commits_with_state(
            root,
            &hunks,
            &[("Top hunk and notes".into(), String::new(), vec!["H1".into(), "H4".into()])],
            false,
            false,
            true,
            &mut deltas,
        )
        .expect("second individual commit should succeed");
        assert_eq!(n2, 1);
        assert_eq!(run(root, &["show", "HEAD:notes.txt"]).unwrap(), "staged note\n");
        let staged_after_2 = run(root, &["diff", "--cached", "--name-only"]).unwrap();
        assert_eq!(staged_after_2.trim(), "app.txt");

        // Commit #3 individually: H3 (last remaining) — no more staged changes!
        let n3 = apply_composed_hunk_commits_with_state(
            root,
            &hunks,
            &[("Bottom hunk".into(), String::new(), vec!["H3".into()])],
            false,
            false,
            false,
            &mut deltas,
        )
        .expect("third individual commit should succeed");
        assert_eq!(n3, 1);
        assert!(run(root, &["diff", "--cached", "--name-only"]).unwrap().trim().is_empty());
        let log = run(root, &["log", "--format=%s", "-n", "4"]).unwrap();
        assert_eq!(
            log.lines().collect::<Vec<_>>(),
            vec!["Bottom hunk", "Top hunk and notes", "Middle hunk only", "initial"]
        );
        // Unstaged & untracked edits remained completely untouched throughout!
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "unstaged note edit\n"
        );
        assert!(run(root, &["status", "--porcelain"]).unwrap().contains("?? extra.txt"));
    }

    #[test]
    fn tag_remote_url_supports_github_gitlab_and_bitbucket() {
        assert_eq!(
            tag_remote_url("git@github.com:org/repo.git", "v1.2.3").as_deref(),
            Some("https://github.com/org/repo/releases/tag/v1.2.3")
        );
        assert_eq!(
            tag_remote_url("https://gitlab.example.com/team/app.git", "refs/tags/v2.0").as_deref(),
            Some("https://gitlab.example.com/team/app/-/tags/v2.0")
        );
        assert_eq!(
            tag_remote_url("https://bitbucket.org/team/repo.git", "v3.1").as_deref(),
            Some("https://bitbucket.org/team/repo/src/v3.1")
        );
    }

    #[test]
    fn amend_stash_message_preserves_stack_and_untracked_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        run(root, &["config", "user.name", "Test User"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();
        std::fs::write(dir.path().join("a.txt"), "base\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "initial"]).unwrap();

        // Older stash (becomes stash@{1}) with an untracked file.
        std::fs::write(dir.path().join("a.txt"), "older\n").unwrap();
        std::fs::write(dir.path().join("untracked.txt"), "hello\n").unwrap();
        run(root, &["stash", "push", "--include-untracked", "-m", "older stash"]).unwrap();

        // Newer stash (becomes stash@{0}).
        std::fs::write(dir.path().join("a.txt"), "newer\n").unwrap();
        run(root, &["stash", "push", "-m", "newer stash"]).unwrap();

        // Amend stash@{1} message.
        amend_stash_message(root, "stash@{1}", "renamed older stash").unwrap();
        let list = run(root, &["stash", "list", "--format=%gs"]).unwrap();
        let msgs: Vec<&str> = list.lines().collect();
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].contains("newer stash"));
        assert!(msgs[1].contains("renamed older stash"));

        // Applying stash@{1} still restores the untracked file!
        run(root, &["stash", "apply", "stash@{1}"]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("untracked.txt")).unwrap(), "hello\n");
    }

    #[test]
    fn interactive_rebase_reword_updates_commit_message() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        run(root, &["config", "user.name", "Test User"]).unwrap();
        run(root, &["config", "user.email", "test@example.com"]).unwrap();

        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "base"]).unwrap();
        let base = head_sha(root).unwrap();

        std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "old subject"]).unwrap();
        let c1 = head_sha(root).unwrap();

        std::fs::write(dir.path().join("a.txt"), "three\n").unwrap();
        run(root, &["add", "a.txt"]).unwrap();
        run(root, &["commit", "-m", "keep subject"]).unwrap();
        let c2 = head_sha(root).unwrap();

        let todo = vec![format!("reword {c1}"), format!("pick {c2}")];
        run_interactive_rebase(root, &base, &todo, &["reworded subject".to_string()]).unwrap();

        let log = run(root, &["log", "--format=%s", "-n", "3"]).unwrap();
        assert_eq!(
            log.lines().collect::<Vec<_>>(),
            vec!["keep subject", "reworded subject", "base"]
        );
    }

    #[test]
    fn load_empty_repo_with_many_changed_files_is_fast_and_complete() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored_dir/\n*.log\n").unwrap();
        std::fs::create_dir_all(dir.path().join("ignored_dir")).unwrap();
        std::fs::write(dir.path().join("ignored_dir/skip.txt"), "x").unwrap();
        std::fs::write(dir.path().join("debug.log"), "log").unwrap();
        std::fs::create_dir_all(dir.path().join("empty_sub")).unwrap();

        for batch in 0..20 {
            let sub = dir.path().join(format!("dir_{batch:02}"));
            std::fs::create_dir_all(&sub).unwrap();
            for i in 0..100 {
                std::fs::write(sub.join(format!("file_{i:03}.txt")), "x").unwrap();
            }
        }

        let started = std::time::Instant::now();
        let repo = load_with_history(root, 300).expect("empty repo with 2000 files should load");
        assert!(!repo.has_head);
        assert!(repo.commits.is_empty());
        // 2000 untracked files + .gitignore + empty_sub/
        assert!(repo.files.len() >= 2002, "expected >= 2002 files, got {}", repo.files.len());
        assert!(repo.ignored_files.iter().any(|p| p == "debug.log"));
        assert!(repo.ignored_files.iter().any(|p| p == "ignored_dir/"));
        assert!(
            started.elapsed().as_secs() < 10,
            "loading 2000-file empty repo took too long: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn ignore_directory_pattern_hides_nested_untracked_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        run(root, &["init"]).unwrap();
        let sub = dir.path().join("build output/nested");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("artifact.o"), "bin").unwrap();
        std::fs::write(dir.path().join("keep.txt"), "ok").unwrap();

        let pattern = literal_ignore_pattern("build output/");
        assert_eq!(pattern, "/build\\ output/");
        append_gitignore(root, &pattern).unwrap();

        let repo = load_with_history(root, 300).unwrap();
        assert!(!repo.files.iter().any(|f| f.path.starts_with("build output/")));
        assert!(repo.files.iter().any(|f| f.path == "keep.txt"));
        assert!(repo.ignored_files.iter().any(|p| p == "build output/"));
    }

#[test]
fn console_filter_matches_search_and_errors_only() {
    let entry = |command: &str, stderr: &str, exit_code: i32| GitConsoleEntry {
        timestamp: "00:00:00".into(),
        repo_name: "repo".into(),
        command: command.into(),
        stdout: String::new(),
        stderr: stderr.into(),
        exit_code,
        duration_ms: 1,
    };
    let ok = entry("git status", "", 0);
    let failed = entry("git push", "error: rejected", 1);
    assert!(console_entry_matches(&ok, "", false));
    assert!(!console_entry_matches(&ok, "", true));
    assert!(console_entry_matches(&failed, "", true));
    assert!(console_entry_matches(&failed, "rejected", true));
    assert!(!console_entry_matches(&failed, "status", false));
    assert!(console_entry_matches(&ok, "status", false));
}

#[test]
fn interactive_rebase_squash_and_reword_preserve_both_messages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init", "-b", "main"]).unwrap();
    run(root, &["config", "user.name", "Test"]).unwrap();
    run(root, &["config", "user.email", "test@example.com"]).unwrap();

    let f = dir.path().join("f.txt");
    std::fs::write(&f, "base\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "base commit"]).unwrap();
    let base = run(root, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

    std::fs::write(&f, "base\none\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "first change"]).unwrap();
    let c1 = run(root, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

    std::fs::write(&f, "base\none\ntwo\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "second change"]).unwrap();
    let c2 = run(root, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

    std::fs::write(&f, "base\none\ntwo\nthree\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "old third msg"]).unwrap();
    let c3 = run(root, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

    let todo = vec![
        format!("pick {c1} first change"),
        format!("squash {c2} second change"),
        format!("reword {c3} old third msg"),
    ];
    run_interactive_rebase(root, &base, &todo, &["custom reworded third".into()]).unwrap();

    let msgs = run(root, &["log", "--format=%B%x1e", &format!("{base}..HEAD")]).unwrap();
    let commits: Vec<&str> = msgs
        .split('\x1e')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0], "custom reworded third");
    assert!(commits[1].contains("first change"), "squash commit lost first msg: {}", commits[1]);
    assert!(commits[1].contains("second change"), "squash commit lost second msg: {}", commits[1]);
}

#[test]
fn remote_web_url_handles_at_in_path_and_ssh_port() {
    assert_eq!(
        remote_web_url("https://gitlab.example.com/team/repo@v2.git").as_deref(),
        Some("https://gitlab.example.com/team/repo@v2")
    );
    assert_eq!(
        remote_web_url("https://user@gitlab.example.com/team/repo@v2.git").as_deref(),
        Some("https://gitlab.example.com/team/repo@v2")
    );
    assert_eq!(
        remote_web_url("ssh://git@gitlab.example.com:2222/team/repo.git").as_deref(),
        Some("https://gitlab.example.com/team/repo")
    );
}

#[test]
fn conflict_edit_is_not_manually_edited_on_open_for_diff3_and_crlf() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init", "-b", "main"]).unwrap();
    run(root, &["config", "user.name", "Test"]).unwrap();
    run(root, &["config", "user.email", "test@example.com"]).unwrap();
    run(root, &["config", "merge.conflictStyle", "diff3"]).unwrap();

    let p = dir.path().join("d.txt");
    std::fs::write(&p, "a\r\norig\r\nb\r\n").unwrap();
    run(root, &["add", "d.txt"]).unwrap();
    run(root, &["commit", "-m", "base"]).unwrap();

    run(root, &["checkout", "-b", "side"]).unwrap();
    std::fs::write(&p, "a\r\nside\r\nb\r\n").unwrap();
    run(root, &["add", "d.txt"]).unwrap();
    run(root, &["commit", "-m", "side"]).unwrap();

    run(root, &["switch", "main"]).unwrap();
    std::fs::write(&p, "a\r\nmain\r\nb\r\n").unwrap();
    run(root, &["add", "d.txt"]).unwrap();
    run(root, &["commit", "-m", "main"]).unwrap();
    assert!(run(root, &["merge", "side"]).is_err());

    let edit = ConflictEdit::open(root, "d.txt".into()).unwrap();
    assert!(edit.has_base_lines());
    assert!(!edit.is_manually_edited());
}

#[test]
fn extract_diff_hunks_unquotes_rename_paths() {
    let diff = "\
diff --git \"a/old\\\"name.txt\" \"b/new\\\"name.txt\"
similarity index 100%
rename from \"old\\\"name.txt\"
rename to \"new\\\"name.txt\"
";
    let hunks = extract_diff_hunks(diff, &[]);
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].path, "new\"name.txt");
    assert_eq!(hunks[0].old_path.as_deref(), Some("old\"name.txt"));
}

#[test]
fn extract_diff_hunks_handles_quoted_binary_headers_and_octal_overflow() {
    let diff = "\
diff --git \"a/bin\\\"file.dat\" \"b/bin\\\"file.dat\"
index 1111111..2222222 100644
Binary files \"a/bin\\\"file.dat\" and \"b/bin\\\"file.dat\" differ
";
    let hunks = extract_diff_hunks(diff, &[]);
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].path, "bin\"file.dat");
    assert!(hunks[0].whole_file);

    // Out-of-range octal (\400) must not panic in debug mode
    let safe = unquote_git_path("\"a\\400b\"");
    assert!(!safe.is_empty());

    // Untracked diff C-quotes filenames with quotes/backslashes
    let udiff = format_untracked_file_diff("a\"b.txt", "hello\n");
    assert!(udiff.starts_with("diff --git \"a/a\\\"b.txt\" \"b/a\\\"b.txt\"\n"));
    assert!(udiff.contains("+++ \"b/a\\\"b.txt\"\n"));
}

#[test]
fn extract_auth_url_prefers_git_for_clause_over_earlier_http_hint() {
    let stderr = "\
remote: See http://docs.internal/git-auth for help.
fatal: Authentication failed for 'https://git.corp.example/org/repo.git/'
";
    assert_eq!(
        extract_auth_url(stderr).as_deref(),
        Some("https://git.corp.example/org/repo.git/")
    );
}

#[test]
fn apply_hunk_rejects_multi_file_and_renamed_diffs() {
    let multi = "\
diff --git a/one.txt b/one.txt
--- a/one.txt
+++ b/one.txt
@@ -1 +1 @@
-a
+b
diff --git a/two.txt b/two.txt
--- a/two.txt
+++ b/two.txt
@@ -1 +1 @@
-c
+d
";
    assert!(apply_hunk("/tmp", multi, 0, false).is_err());

    let renamed = "\
diff --git a/old.txt b/new.txt
rename from old.txt
rename to new.txt
--- a/old.txt
+++ b/new.txt
@@ -1 +1 @@
-a
+b
";
    assert!(apply_hunk("/tmp", renamed, 0, false).is_err());
}

#[test]
fn save_working_tree_file_does_not_double_crlf() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init", "-b", "main"]).unwrap();
    let p = dir.path().join("crlf.txt");
    std::fs::write(&p, "a\r\nb\r\n").unwrap();

    save_working_tree_file(root, "crlf.txt", "a\r\npasted\nb\r\n", "\r\n").unwrap();
    let raw = std::fs::read(&p).unwrap();
    assert_eq!(raw, b"a\r\npasted\r\nb\r\n");
}

#[test]
fn rebase_commits_excludes_merge_commits_matching_git_rebase_todo() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init", "-b", "main"]).unwrap();
    run(root, &["config", "user.name", "Test"]).unwrap();
    run(root, &["config", "user.email", "test@example.com"]).unwrap();

    let f = dir.path().join("f.txt");
    std::fs::write(&f, "base\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "base"]).unwrap();
    let base = run(root, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

    run(root, &["switch", "-c", "side"]).unwrap();
    std::fs::write(dir.path().join("s.txt"), "side\n").unwrap();
    run(root, &["add", "s.txt"]).unwrap();
    run(root, &["commit", "-m", "side commit"]).unwrap();

    run(root, &["switch", "main"]).unwrap();
    std::fs::write(&f, "base\nmain\n").unwrap();
    run(root, &["add", "f.txt"]).unwrap();
    run(root, &["commit", "-m", "main commit"]).unwrap();
    run(root, &["merge", "--no-ff", "-m", "merge side", "side"]).unwrap();

    let commits = rebase_commits(root, &base).unwrap();
    assert_eq!(commits.len(), 2);
    assert!(!commits.iter().any(|(_, subj)| subj == "merge side"));
}
