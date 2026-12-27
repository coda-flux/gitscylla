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
        run(root, &["init", "-b", "main"]).unwrap();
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
            let warning = diff.warning.unwrap();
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
        assert!(diff.warning.is_none());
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
        assert!(run_interactive_rebase(root, &first_sha, &todo, &[]).is_err());
        assert_eq!(head_sha(root), changed);
        run(root, &["reset", "--soft", "HEAD^"]).unwrap();
        run_interactive_rebase(root, &first_sha, &todo, &[]).unwrap();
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
