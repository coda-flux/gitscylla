//! Merges, rebases, cherry-picks and reverts that stop halfway, driven through a real window.

use super::mouse_tests::{bounds, click, dialog, with_origin};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use git::PendingOperation;
use gpui::TestAppContext;

const HASH_MESSAGE: &str = "Subject\n\n#42 is fixed here\nmore\n#9 as well";

fn commit_as(repo: &Fixture, file: &str, text: &str, message: &str) -> String {
    repo.write(file, text);
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--cleanup=verbatim", "-m", message]);
    repo.git(&["rev-parse", "HEAD"])
}

/// `main` and `topic` change the same line. `main` is checked out.
pub(super) fn diverged(main: &str, topic: &str) -> Fixture {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_as(&repo, "a.txt", "topic\n", topic);
    repo.git(&["switch", "main"]);
    commit_as(&repo, "a.txt", "main\n", main);
    repo
}

fn message(repo: &Fixture) -> String {
    repo.git(&["show", "-s", "--format=%B"])
}

fn subjects(repo: &Fixture) -> String {
    repo.git(&["log", "--format=%s"]).replace('\n', " ")
}

fn act(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App)) {
    with(win, cx, |app| {
        app.error = false;
        run(app);
    });
    settle(win, cx);
}

pub(super) fn confirm(win: Win, cx: &mut TestAppContext, kind: &str, value: &str, fill: impl FnOnce(&mut Dialog)) {
    act(win, cx, |app| {
        app.dialog(kind, value);
        fill(app.dialog.as_mut().unwrap());
        app.confirm_dialog();
    });
}

fn press(win: Win, cx: &mut TestAppContext, id: &str) {
    with(win, cx, |app| app.error = false);
    cx.run_until_parked();
    click(win, cx, id);
    settle(win, cx);
}

pub(super) fn stopped(win: Win, cx: &mut TestAppContext, operation: PendingOperation) {
    with(win, cx, |app| {
        assert_eq!(app.repo.pending_operation, Some(operation), "{}", app.notice);
        assert!(app.repo.has_conflicts(), "{}", app.notice);
        assert!(!app.can_commit());
    });
}

fn finished(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.repo.pending_operation, None);
        assert!(!app.repo.has_conflicts());
    });
}

/// Saves `text` as the resolution in the conflict editor.
pub(super) fn resolve(win: Win, cx: &mut TestAppContext, path: &str, text: &str) {
    act(win, cx, |app| {
        app.resolve_file(path.into());
        app.merge.as_mut().expect("conflict editor").text = text.into();
        app.save_merge_conflict();
    });
    with(win, cx, |app| assert!(!app.error, "{}", app.notice));
}

/// Undo and redo must move the branch and its files together.
fn undo_and_redo(win: Win, cx: &mut TestAppContext, repo: &Fixture, before: &str, label: &str) {
    let after = repo.git(&["rev-parse", "HEAD"]);
    let branch = repo.git(&["branch", "--show-current"]);
    with(win, cx, |app| assert_eq!(app.undo_stack.last().expect("an undo entry").label, label));
    for (redo, commit) in [(false, before), (true, &after)] {
        act(win, cx, |app| app.move_history(redo));
        finished(win, cx);
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), commit);
        assert_eq!(repo.git(&["branch", "--show-current"]), branch);
        assert_eq!(repo.git(&["status", "--porcelain"]), "", "files follow the branch");
    }
}

#[test]
fn the_rebase_window_edits_the_plan_and_keeps_descriptions() {
    let repo = started();
    let base = repo.git(&["rev-parse", "HEAD"]);
    commit_as(&repo, "b.txt", "b\n", "Old subject\n\nWhy it matters.\n\n#7 stays\n\nCo-authored-by: A <a@example.com>");
    commit_as(&repo, "c.txt", "c\n", "c");
    let last = commit_as(&repo, "d.txt", "d\n", "d");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let plan = |cx: &mut TestAppContext| {
        with(win, cx, |app| {
            let steps = &app.interactive_rebase.as_ref().unwrap().steps;
            steps.iter().map(|step| (step.action, step.new_message.clone())).collect::<Vec<_>>()
        })
    };
    act(win, cx, |app| app.open_interactive_rebase(&base));

    press(win, cx, "ireb-act-0");
    with(win, cx, |app| assert!(app.editing == Some(Field::RebaseReword(0))));
    keys(win, cx, "ctrl-a");
    type_text(win, cx, "New subject");
    // The new subject moves with its commit.
    press(win, cx, "ireb-dn-0");
    press(win, cx, "ireb-reword-msg-1");
    keys(win, cx, "end");
    type_text(win, cx, "!");
    assert_eq!(plan(cx)[..2], [("pick", "c".into()), ("reword", "New subject!".into())]);
    press(win, cx, "ireb-up-1");
    press(win, cx, "ireb-reword-msg-0");
    keys(win, cx, "end backspace");

    // Every action comes round again; dropping "d" is the choice kept here.
    for action in ["reword", "squash", "fixup", "drop", "pick", "reword", "squash", "fixup", "drop"] {
        press(win, cx, "ireb-act-2");
        assert_eq!(plan(cx)[2].0, action);
    }
    press(win, cx, "ireb-dn-0");
    press(win, cx, "run-irebase");
    finished(win, cx);
    assert_eq!(subjects(&repo), "New subject c one");
    assert_eq!(
        message(&repo),
        "New subject\n\nWhy it matters.\n\n#7 stays\n\nCo-authored-by: A <a@example.com>"
    );
    undo_and_redo(win, cx, &repo, &last, "Interactive rebase");
}

#[test]
fn a_reworded_commit_keeps_its_description_across_a_conflict() {
    let repo = diverged("Old\n\nBody\n#5 stays", "topic");
    commit_as(&repo, "b.txt", "b\n", "Next\n\nNext body");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| {
        app.open_interactive_rebase("topic");
        for (step, name) in app.interactive_rebase.as_mut().unwrap().steps.iter_mut().zip(["First", "Second"]) {
            step.action = "reword";
            step.new_message = name.into();
        }
        app.execute_interactive_rebase();
    });
    stopped(win, cx, PendingOperation::Rebase);
    resolve(win, cx, "a.txt", "both\n");
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(message(&repo), "Second\n\nNext body");
    assert_eq!(repo.git(&["show", "-s", "--format=%B", "HEAD^"]), "First\n\nBody\n#5 stays");
}

#[test]
fn message_lines_starting_with_a_hash_survive_conflicts() {
    let cx = &mut TestAppContext::single();
    for cleanup in [None, Some("scissors")] {
        let configure = |repo: &Fixture| {
            if let Some(mode) = cleanup {
                repo.git(&["config", "commit.cleanup", mode]);
            }
        };
        // Rebase
        let repo = diverged(HASH_MESSAGE, "topic");
        configure(&repo);
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Rebase onto branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Rebase);
        resolve(win, cx, "a.txt", "both\n");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(message(&repo), HASH_MESSAGE, "rebase, {cleanup:?}");

        // Cherry-pick
        let repo = diverged("main", HASH_MESSAGE);
        configure(&repo);
        let topic = repo.git(&["rev-parse", "topic"]);
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Cherry-pick commit", &topic, |_| {});
        stopped(win, cx, PendingOperation::CherryPick);
        resolve(win, cx, "a.txt", "both\n");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(message(&repo), HASH_MESSAGE, "cherry-pick, {cleanup:?}");

        // Git's own notes about the conflict are still left out of other messages.
        let repo = diverged("main", "topic");
        configure(&repo);
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Merge branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Merge);
        resolve(win, cx, "a.txt", "both\n");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(message(&repo), "Merge branch 'topic'", "merge, {cleanup:?}");
    }
}

#[test]
fn squashing_keeps_hash_lines_with_and_without_conflicts() {
    let cx = &mut TestAppContext::single();
    let squash = |app: &mut App, base: &str| {
        app.open_interactive_rebase(base);
        app.interactive_rebase.as_mut().unwrap().steps[1].action = "squash";
        app.execute_interactive_rebase();
    };
    let expected = format!("{HASH_MESSAGE}\n\nSecond\n\n#7 too");

    let repo = started();
    let base = repo.git(&["rev-parse", "HEAD"]);
    commit_as(&repo, "b.txt", "b\n", HASH_MESSAGE);
    commit_as(&repo, "c.txt", "c\n", "Second\n\n#7 too");
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| squash(app, &base));
    finished(win, cx);
    assert_eq!(message(&repo), expected);
    assert_eq!(subjects(&repo), "Subject one");

    let repo = diverged(HASH_MESSAGE, "topic");
    commit_as(&repo, "a.txt", "main again\n", "Second\n\n#7 too");
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| squash(app, "topic"));
    for text in ["both\n", "both again\n"] {
        stopped(win, cx, PendingOperation::Rebase);
        resolve(win, cx, "a.txt", text);
        press(win, cx, "continue-operation");
    }
    finished(win, cx);
    assert_eq!(message(&repo), expected);
    assert_eq!(subjects(&repo), "Subject topic one");
}

/// `main` has a merge commit holding a file found nowhere else. `up` has moved on.
fn with_merge() -> Fixture {
    let repo = started();
    repo.git(&["branch", "up"]);
    repo.git(&["switch", "-c", "side"]);
    commit_file(&repo.root, "side.txt", "s\n", "side");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "main.txt", "m\n", "main");
    repo.git(&["merge", "--no-ff", "--no-commit", "side"]);
    repo.write("only.txt", "only in the merge\n");
    repo.git(&["add", "only.txt"]);
    repo.git(&["commit", "-m", "merge side"]);
    repo.git(&["switch", "up"]);
    commit_file(&repo.root, "up.txt", "u\n", "up");
    repo.git(&["switch", "main"]);
    repo
}

#[test]
fn rebasing_over_a_merge_asks_first() {
    let cx = &mut TestAppContext::single();
    let repo = with_merge();
    let head = repo.git(&["rev-parse", "HEAD"]);
    let win = open(cx, &[&repo.root]);
    let warning = |win: Win, cx: &mut TestAppContext| {
        let text = with(win, cx, |app| app.dialog.as_ref().expect("a warning").preview.clone().unwrap().unwrap());
        assert!(text.contains("removes 1 merge commit.") && text.contains("merge side"), "{text}");
    };
    // The branch menu, which rebases at once when nothing would be lost.
    act(win, cx, |app| app.rebase_onto("refs/heads/up"));
    warning(win, cx);
    with(win, cx, |app| app.dialog = None);
    // The commit menu
    act(win, cx, |app| app.dialog("Rebase onto branch", "up"));
    warning(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    act(win, cx, App::confirm_dialog);
    finished(win, cx);
    assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "0");
    undo_and_redo(win, cx, &repo, &head, "Rebase branch");
    act(win, cx, App::perform_undo);
    assert_eq!(repo.read("only.txt"), "only in the merge\n");

    // The interactive window
    act(win, cx, |app| app.open_interactive_rebase("up"));
    with(win, cx, |app| assert!(app.interactive_rebase.take().unwrap().merges.contains("merge side")));

    // Without a merge nothing is asked.
    repo.git(&["reset", "--hard", "main^1"]);
    act(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    act(win, cx, |app| app.rebase_onto("refs/heads/up"));
    finished(win, cx);
    assert_eq!(subjects(&repo), "main up one");
    act(win, cx, |app| app.open_interactive_rebase("up"));
    with(win, cx, |app| assert_eq!(app.interactive_rebase.as_ref().unwrap().merges, ""));
}

#[test]
fn pulling_with_rebase_over_a_merge_asks_first() {
    let cx = &mut TestAppContext::single();
    for upstream_known in [true, false] {
        let (repo, bare) = with_origin();
        repo.git(&["switch", "-c", "elsewhere"]);
        commit_file(&repo.root, "up.txt", "u\n", "up");
        repo.git(&["push", "origin", "elsewhere:main"]);
        repo.git(&["switch", "main"]);
        repo.git(&["merge", "--no-ff", "-m", "merge topic", "topic"]);
        if !upstream_known {
            repo.git(&["branch", "--unset-upstream"]);
        }
        let head = repo.git(&["rev-parse", "HEAD"]);
        let win = open(cx, &[&repo.root]);
        let pull = |app: &mut App| app.execute_specific_pull_mode(PullMode::PullRebase);
        act(win, cx, pull);
        if !upstream_known {
            act(win, cx, App::submit_toolbar_prompt);
            with(win, cx, |app| assert!(app.error && app.notice.contains("nothing was pulled"), "{}", app.notice));
            assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
            act(win, cx, pull);
        }
        assert_eq!(dialog(win, cx).0, "Pull (rebase)");
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
        act(win, cx, App::confirm_dialog);
        finished(win, cx);
        assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "0");
        assert!(repo.dir.path().join("up.txt").exists());
        drop(bare);
    }
}

#[test]
fn finished_conflicts_can_be_undone() {
    let cx = &mut TestAppContext::single();
    let topic = |repo: &Fixture| repo.git(&["rev-parse", "topic"]);
    let cases: [(&str, PendingOperation); 4] = [
        ("Merge branch", PendingOperation::Merge),
        ("Rebase onto branch", PendingOperation::Rebase),
        ("Cherry-pick commit", PendingOperation::CherryPick),
        ("Revert commit", PendingOperation::Revert),
    ];
    for (kind, operation) in cases {
        let repo = diverged("main", "topic");
        let value = match kind {
            "Cherry-pick commit" => topic(&repo),
            "Revert commit" => {
                let old = repo.git(&["rev-parse", "HEAD"]);
                commit_as(&repo, "a.txt", "later\n", "later");
                old
            }
            _ => "topic".into(),
        };
        let before = repo.git(&["rev-parse", "HEAD"]);
        let win = open(cx, &[&repo.root]);
        // An older entry must not be mistaken for this one.
        act(win, cx, |app| app.action("Create branch", &["switch", "-c", "work"]));
        confirm(win, cx, kind, &value, |_| {});
        stopped(win, cx, operation);
        resolve(win, cx, "a.txt", "both\n");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(repo.read("a.txt"), "both\n");
        undo_and_redo(win, cx, &repo, &before, &format!("Continue {}", operation.name()));
        act(win, cx, App::perform_undo);
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    }
}

#[test]
fn a_long_rebase_can_be_continued_skipped_reopened_and_undone() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_as(&repo, "a.txt", "t1\n", "t1");
    commit_as(&repo, "b.txt", "t2\n", "t2");
    let before = commit_as(&repo, "a.txt", "t3\n", "t3");
    repo.git(&["switch", "main"]);
    commit_as(&repo, "a.txt", "m1\n", "m1");
    commit_as(&repo, "b.txt", "m2\n", "m2");
    repo.git(&["switch", "topic"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let start = |cx: &mut TestAppContext| {
        confirm(win, cx, "Rebase onto branch", "main", |_| {});
        stopped(win, cx, PendingOperation::Rebase);
        assert!(bounds(win, cx, "continue-operation").is_none(), "conflicts come first");
        resolve(win, cx, "a.txt", "r1\n");
        press(win, cx, "continue-operation");
        stopped(win, cx, PendingOperation::Rebase);
        with(win, cx, |app| assert!(app.undo_stack.is_empty(), "nothing is finished yet"));
    };
    start(cx);
    press(win, cx, "abort-operation");
    act(win, cx, App::confirm_dialog);
    finished(win, cx);
    assert_eq!(repo.git(&["rev-parse", "topic"]), before);
    with(win, cx, |app| assert!(app.repo.branch == "topic" && app.undo_stack.is_empty()));

    start(cx);
    // A new window knows nothing but what Git has saved.
    let win = open(cx, &[&repo.root]);
    stopped(win, cx, PendingOperation::Rebase);
    press(win, cx, "skip-operation");
    act(win, cx, App::confirm_dialog);
    stopped(win, cx, PendingOperation::Rebase);
    resolve(win, cx, "a.txt", "r3\n");
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(subjects(&repo), "t3 t1 m2 m1 one");
    undo_and_redo(win, cx, &repo, &before, "Continue Rebase");
}

#[test]
fn skipping_the_last_commit_can_be_undone() {
    let repo = diverged("main", "topic");
    let before = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    confirm(win, cx, "Rebase onto branch", "topic", |_| {});
    stopped(win, cx, PendingOperation::Rebase);
    press(win, cx, "skip-operation");
    act(win, cx, App::confirm_dialog);
    finished(win, cx);
    assert_eq!(subjects(&repo), "topic one");
    undo_and_redo(win, cx, &repo, &before, "Skip commit");
}

#[test]
fn conflicts_without_an_operation_can_be_aborted() {
    let cx = &mut TestAppContext::single();
    for kind in ["Merge branch", "Cherry-pick commit", "Pop stash"] {
        let repo = diverged("main", "topic");
        commit_file(&repo.root, "other.txt", "kept\n", "other");
        if kind == "Pop stash" {
            repo.write("a.txt", "stashed\n");
            repo.git(&["stash"]);
            commit_file(&repo.root, "a.txt", "moved on\n", "moved on");
        } else {
            repo.git(&["switch", "topic"]);
            commit_file(&repo.root, "new.txt", "n\n", "adds a file");
            repo.git(&["commit", "--amend", "-m", "both"]);
            repo.git(&["reset", "--soft", "HEAD~2"]);
            repo.git(&["commit", "-m", "topic"]);
            repo.git(&["switch", "main"]);
        }
        let head = repo.git(&["rev-parse", "HEAD"]);
        let text = repo.read("a.txt");
        let topic = repo.git(&["rev-parse", "topic"]);
        let win = open(cx, &[&repo.root]);
        cx.run_until_parked();
        assert!(bounds(win, cx, "abort-conflicts").is_none());
        match kind {
            "Merge branch" => confirm(win, cx, kind, "topic", |dialog| dialog.merge_mode = 3),
            "Cherry-pick commit" => confirm(win, cx, kind, &topic, |dialog| dialog.no_commit = true),
            _ => confirm(win, cx, kind, "stash@{0}", |_| {}),
        }
        with(win, cx, |app| {
            assert!(app.repo.has_conflicts() && app.repo.pending_operation.is_none(), "{kind}: {}", app.notice);
        });
        if kind == "Pop stash" {
            assert_eq!(dialog(win, cx).0, "Details");
            keys(win, cx, "escape");
        }
        // An unrelated edit made meanwhile stays.
        repo.write("other.txt", "edited\n");
        press(win, cx, "abort-conflicts");
        assert_eq!(dialog(win, cx).0, "Abort conflicted changes");
        assert_ne!(repo.read("a.txt"), text, "nothing happens before confirming");
        act(win, cx, App::confirm_dialog);
        finished(win, cx);
        assert_eq!(repo.read("a.txt"), text, "{kind}");
        assert_eq!(repo.read("other.txt"), "edited\n");
        assert!(!repo.dir.path().join("new.txt").exists());
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(repo.git(&["diff", "--name-only", "HEAD"]), "other.txt");
        assert_eq!(repo.git(&["stash", "list"]).lines().count(), usize::from(kind == "Pop stash"));
        assert!(git::abort_conflicts(&repo.root).is_err(), "nothing is left to abort");
        assert_eq!(repo.read("other.txt"), "edited\n");
    }
}

#[test]
fn a_real_merge_is_never_aborted_as_loose_conflicts() {
    let repo = diverged("main", "topic");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    confirm(win, cx, "Merge branch", "topic", |_| {});
    stopped(win, cx, PendingOperation::Merge);
    cx.run_until_parked();
    assert!(bounds(win, cx, "abort-conflicts").is_none());
    assert!(git::abort_conflicts(&repo.root).unwrap_err().contains("Finish or abort"));
    assert!(repo.dir.path().join(".git/MERGE_HEAD").exists());
}

#[test]
fn renames_folders_and_links_in_conflict_can_be_resolved() {
    let cx = &mut TestAppContext::single();
    let merge = |cx: &mut TestAppContext, repo: &Fixture| {
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Merge branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Merge);
        win
    };
    let choose = |win: Win, cx: &mut TestAppContext, path: &str, theirs: bool| {
        act(win, cx, |app| app.resolve_conflict_side(path, theirs));
        with(win, cx, |app| assert!(!app.error, "{path}: {}", app.notice));
    };
    let files = |repo: &Fixture| repo.git(&["ls-tree", "-r", "--name-only", "HEAD"]).replace('\n', " ");

    // Each side renamed the same file.
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    repo.git(&["mv", "a.txt", "theirs.txt"]);
    repo.git(&["commit", "-m", "theirs"]);
    repo.git(&["switch", "main"]);
    repo.git(&["mv", "a.txt", "ours.txt"]);
    repo.git(&["commit", "-m", "ours"]);
    let win = merge(cx, &repo);
    for path in ["a.txt", "ours.txt", "theirs.txt"] {
        choose(win, cx, path, false);
    }
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(files(&repo), "ours.txt");

    // A file on one side is a folder on the other.
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    std::fs::create_dir(repo.dir.path().join("x")).unwrap();
    commit_file(&repo.root, "x/inner", "t\n", "folder");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "x", "m\n", "file");
    let win = merge(cx, &repo);
    choose(win, cx, "x~HEAD", true);
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(files(&repo), "a.txt x/inner");

    // Links are never opened as text.
    #[cfg(unix)]
    {
        let repo = started();
        let link = repo.dir.path().join("link");
        for (branch, target) in [("topic", "theirs"), ("main", "ours")] {
            if branch == "topic" {
                repo.git(&["switch", "-c", "topic"]);
            } else {
                repo.git(&["switch", "main"]);
            }
            std::os::unix::fs::symlink(target, &link).unwrap();
            repo.git(&["add", "link"]);
            repo.git(&["commit", "-m", target]);
        }
        let win = merge(cx, &repo);
        act(win, cx, |app| app.resolve_file("link".into()));
        with(win, cx, |app| assert!(app.error && app.merge.is_none()));
        choose(win, cx, "link", true);
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(std::fs::read_link(&link).unwrap().to_string_lossy(), "theirs");
    }
}

#[test]
fn pulls_that_conflict_can_be_finished_or_aborted() {
    let cx = &mut TestAppContext::single();
    for (mode, operation) in [
        (PullMode::PullMerge, PendingOperation::Merge),
        (PullMode::PullRebase, PendingOperation::Rebase),
    ] {
        let (repo, _bare) = with_origin();
        repo.git(&["switch", "-c", "elsewhere"]);
        commit_file(&repo.root, "a.txt", "theirs\n", "theirs");
        repo.git(&["push", "origin", "elsewhere:main"]);
        repo.git(&["switch", "main"]);
        let before = commit_file(&repo.root, "a.txt", "ours\n", "ours");
        let win = open(cx, &[&repo.root]);
        let pull = |app: &mut App| app.execute_specific_pull_mode(mode);
        act(win, cx, pull);
        stopped(win, cx, operation);
        press(win, cx, "abort-operation");
        act(win, cx, App::confirm_dialog);
        finished(win, cx);
        assert_eq!(repo.git(&["rev-parse", "main"]), before);

        act(win, cx, pull);
        stopped(win, cx, operation);
        resolve(win, cx, "a.txt", "both\n");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert!(subjects(&repo).contains("theirs"));
        undo_and_redo(win, cx, &repo, &before, &format!("Continue {}", operation.name()));
    }
}

#[cfg(unix)]
#[test]
fn a_hook_that_refuses_a_merge_leaves_it_open() {
    use std::os::unix::fs::PermissionsExt;
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "t.txt", "t\n", "t");
    repo.git(&["switch", "main"]);
    let head = commit_file(&repo.root, "m.txt", "m\n", "m");
    let hook = repo.dir.path().join(".git/hooks/commit-msg");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho REFUSED >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    confirm(win, cx, "Merge branch", "topic", |_| {});
    for _ in 0..2 {
        with(win, cx, |app| {
            assert!(app.error && app.notice.contains("REFUSED"), "{}", app.notice);
            assert_eq!(app.repo.pending_operation, Some(PendingOperation::Merge));
        });
        press(win, cx, "continue-operation");
    }
    std::fs::remove_file(&hook).unwrap();
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD^1"]), head);
    undo_and_redo(win, cx, &repo, &head, "Continue Merge");
}

#[test]
fn a_rebase_in_a_linked_worktree_stays_there() {
    let repo = diverged("main", "topic");
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().canonicalize().unwrap().join("linked").to_string_lossy().into_owned();
    repo.git(&["worktree", "add", &path, "topic"]);
    let before = repo.git(&["rev-parse", "topic"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&path]);
    confirm(win, cx, "Rebase onto branch", "main", |_| {});
    stopped(win, cx, PendingOperation::Rebase);
    let main = open(cx, &[&repo.root]);
    with(main, cx, |app| assert_eq!(app.repo.pending_operation, None));
    resolve(win, cx, "a.txt", "both\n");
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(repo.git(&["log", "--format=%s", "topic"]).replace('\n', " "), "topic main one");
    act(win, cx, App::perform_undo);
    finished(win, cx);
    assert_eq!(repo.git(&["rev-parse", "topic"]), before);
    assert_eq!(std::fs::read_to_string(format!("{path}/a.txt")).unwrap(), "topic\n");
}

#[cfg(unix)]
#[test]
fn a_rebase_from_a_terminal_is_undone_only_as_a_whole() {
    let repo = diverged("main", "topic");
    let before = commit_file(&repo.root, "b.txt", "b\n", "edit me");
    // This app never plans an "edit" step, where Git pauses without an error.
    let plan = "sequence.editor=sed -i.bak '2s/^pick/edit/'";
    assert!(git::run(&repo.root, &["-c", plan, "rebase", "-i", "topic"]).is_err());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    stopped(win, cx, PendingOperation::Rebase);
    resolve(win, cx, "a.txt", "both\n");
    press(win, cx, "continue-operation");
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.repo.pending_operation, Some(PendingOperation::Rebase));
        assert!(app.undo_stack.is_empty(), "the rebase is only paused");
    });
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(subjects(&repo), "edit me main topic one");
    undo_and_redo(win, cx, &repo, &before, "Continue Rebase");
}

/// Each branch moves the submodule `sub` to a commit of its own.
fn submodule_conflict() -> (Fixture, tempfile::TempDir, [String; 2]) {
    let source = started();
    let base = source.git(&["rev-parse", "HEAD"]);
    source.git(&["switch", "-c", "one"]);
    let ours = commit_file(&source.root, "sub.txt", "ours\n", "sub ours");
    source.git(&["switch", "-c", "two", &base]);
    let theirs = commit_file(&source.root, "sub.txt", "theirs\n", "sub theirs");
    source.git(&["switch", "main"]);
    let repo = started();
    repo.git(&["-c", "protocol.file.allow=always", "submodule", "add", "--", &source.root, "sub"]);
    repo.git(&["commit", "-m", "add sub"]);
    let sub = format!("{}/sub", repo.root);
    for (branch, commit) in [("topic", &theirs), ("main", &ours)] {
        if branch == "topic" {
            repo.git(&["switch", "-c", "topic"]);
        } else {
            repo.git(&["switch", "main"]);
        }
        git::run(&sub, &["checkout", commit]).unwrap();
        repo.git(&["commit", "-am", branch]);
    }
    (repo, source.dir, [ours, theirs])
}

#[test]
fn a_submodule_conflict_takes_the_chosen_commit() {
    let cx = &mut TestAppContext::single();
    for theirs in [false, true] {
        let (repo, _source, commits) = submodule_conflict();
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Merge branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Merge);
        act(win, cx, |app| app.resolve_file("sub".into()));
        with(win, cx, |app| assert!(app.error && app.merge.is_none(), "not a text file"));
        act(win, cx, |app| app.resolve_conflict_side("sub", theirs));
        with(win, cx, |app| assert!(!app.error && !app.repo.has_conflicts(), "{}", app.notice));
        assert_eq!(repo.git(&["rev-parse", ":sub"]), commits[usize::from(theirs)]);
        assert_eq!(repo.read("sub/sub.txt"), if theirs { "theirs\n" } else { "ours\n" }, "the folder follows");
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(repo.git(&["rev-parse", "HEAD:sub"]), commits[usize::from(theirs)]);
    }
}

#[cfg(unix)]
#[test]
fn choosing_a_submodule_side_never_loses_work_in_its_folder() {
    let cx = &mut TestAppContext::single();
    type Change = fn(&str, &str);
    let cases: [(&str, Change, &str); 7] = [
        ("a local edit", |sub, _| std::fs::write(format!("{sub}/sub.txt"), "mine\n").unwrap(), "sub.txt"),
        ("an ignored file", |sub, _| {
            git::run(sub, &["switch", "--detach", "HEAD~1"]).unwrap();
            std::fs::write(format!("{sub}/.git-exclude"), "sub.txt\n").unwrap();
            git::run(sub, &["config", "core.excludesFile", &format!("{sub}/.git-exclude")]).unwrap();
            std::fs::write(format!("{sub}/sub.txt"), "mine\n").unwrap();
        }, "sub.txt"),
        ("a commit on no branch", |sub, _| {
            commit_file(sub, "sub.txt", "mine\n", "mine");
        }, "on no branch"),
        ("a missing commit", |sub, theirs| {
            let object = git::run(sub, &["rev-parse", "--git-path", &format!("objects/{}/{}", &theirs[..2], &theirs[2..])]).unwrap();
            let object = std::path::Path::new(sub).join(object.trim());
            assert!(object.exists(), "a loose object");
            std::fs::remove_file(object).unwrap();
        }, "not downloaded"),
        ("another repository", |sub, _| {
            std::fs::remove_dir_all(sub).unwrap();
            std::fs::create_dir(sub).unwrap();
            git::run(sub, &["init", "-b", "main"]).unwrap();
            commit_file(sub, "sub.txt", "mine\n", "mine");
        }, "not downloaded"),
        ("a link to another copy", |sub, _| {
            let source = git::run(sub, &["remote", "get-url", "origin"]).unwrap();
            let copy = format!("{sub}-copy");
            git::run(sub, &["clone", "-b", "one", source.trim(), &copy]).unwrap();
            std::fs::remove_dir_all(sub).unwrap();
            std::os::unix::fs::symlink(copy, sub).unwrap();
        }, ""),
        ("not checked out", |sub, _| {
            std::fs::remove_dir_all(sub).unwrap();
            std::fs::create_dir(sub).unwrap();
            std::fs::write(format!("{sub}/sub.txt"), "mine\n").unwrap();
        }, ""),
    ];
    for (name, change, reason) in cases {
        let (repo, _source, [_, theirs]) = submodule_conflict();
        let sub = format!("{}/sub", repo.root);
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, "Merge branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Merge);
        change(&sub, &theirs);
        let state = || (git::head_sha(&sub), repo.read("sub/sub.txt"));
        let before = state();
        act(win, cx, |app| app.resolve_conflict_side("sub", true));
        assert_eq!(state(), before, "{name}");
        assert_eq!(repo.git(&["rev-parse", ":sub"]), theirs, "{name}");
        with(win, cx, |app| {
            if name == "a link to another copy" {
                // Git itself refuses to read the status until the link is gone.
                assert!(app.error && app.notice.contains("symbolic link"), "{}", app.notice);
                return;
            }
            assert!(!app.error && !app.repo.has_conflicts(), "{name}: {}", app.notice);
            let told = app.toasts.iter().any(|toast| toast.title.contains("folder not updated") && toast.content.contains(reason));
            assert_eq!(told, !reason.is_empty(), "{name}: {:?}", app.toasts);
        });
    }
}

#[test]
fn a_submodule_conflict_can_be_aborted() {
    let (repo, _source, [ours, _]) = submodule_conflict();
    let before = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for kind in ["Merge branch", "Rebase onto branch"] {
        confirm(win, cx, kind, "topic", |_| {});
        press(win, cx, "abort-operation");
        act(win, cx, App::confirm_dialog);
        finished(win, cx);
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
        assert_eq!(repo.git(&["rev-parse", ":sub"]), ours);
        assert_eq!(repo.read("sub/sub.txt"), "ours\n", "{kind}");
    }
}

#[cfg(unix)]
#[test]
fn signing_that_fails_midway_can_be_retried() {
    let repo = diverged("main", "topic");
    let before = commit_file(&repo.root, "b.txt", "b\n", "second");
    let tools = tempfile::tempdir().unwrap();
    git::ops_tests::use_fake_gpg(&repo.root, tools.path());
    let works = repo.git(&["config", "gpg.program"]);
    repo.git(&["config", "commit.gpgSign", "true"]);
    repo.git(&["config", "gpg.program", "/nonexistent/gpg"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    confirm(win, cx, "Rebase onto branch", "topic", |_| {});
    stopped(win, cx, PendingOperation::Rebase);
    resolve(win, cx, "a.txt", "both\n");
    for _ in 0..2 {
        press(win, cx, "continue-operation");
        with(win, cx, |app| {
            assert!(app.error, "{}", app.notice);
            assert_eq!(app.repo.pending_operation, Some(PendingOperation::Rebase));
            assert!(app.undo_stack.is_empty());
        });
        assert_eq!(repo.read("a.txt"), "both\n", "the resolution is not lost");
    }
    repo.git(&["config", "gpg.program", &works]);
    press(win, cx, "continue-operation");
    finished(win, cx);
    assert_eq!(subjects(&repo), "second main topic one");
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "both");
    assert_eq!(repo.read("b.txt"), "b\n");
    undo_and_redo(win, cx, &repo, &before, "Continue Rebase");
}

#[cfg(unix)]
#[test]
fn the_external_merge_tool_resolves_only_the_chosen_file() {
    let cx = &mut TestAppContext::single();
    for (succeeds, delete_backup) in [(true, true), (true, false), (false, true)] {
        let repo = started();
        // Names that a shell or Git could read as something else.
        let names = ["a b$(x).txt", "[id].txt", "[ab].txt", "a.txt", "-dash.txt"];
        repo.git(&["switch", "-c", "topic"]);
        for branch in ["topic", "main"] {
            if branch == "main" {
                repo.git(&["switch", "main"]);
            }
            for name in names {
                repo.write(name, &format!("{branch}\n"));
            }
            repo.git(&["add", "-A"]);
            repo.git(&["commit", "-m", branch]);
        }
        repo.git(&["config", "merge.tool", "fake"]);
        repo.git(&["config", "mergetool.fake.trustExitCode", "true"]);
        let command = if succeeds { "cat \"$LOCAL\" \"$REMOTE\" > \"$MERGED\"" } else { "exit 1" };
        repo.git(&["config", "mergetool.fake.cmd", command]);
        let win = open(cx, &[&repo.root]);
        with(win, cx, |app| {
            app.session.preferences.external_merge_tool = "System default".into();
            app.session.preferences.delete_orig_files = delete_backup;
        });
        confirm(win, cx, "Merge branch", "topic", |_| {});
        stopped(win, cx, PendingOperation::Merge);
        for (done, name) in names.iter().take(2).enumerate() {
            act(win, cx, |app| app.external_merge(name));
            with(win, cx, |app| {
                assert_eq!(app.error, !succeeds, "{name}: {}", app.notice);
                let left = app.repo.files.iter().filter(|file| file.is_conflicted()).count();
                assert_eq!(left, if succeeds { 4 - done } else { 5 }, "{name}");
            });
            if succeeds {
                assert_eq!(repo.read(name), "main\ntopic\n");
                assert_eq!(repo.dir.path().join(format!("{name}.orig")).exists(), !delete_backup, "{name}");
            }
        }
        // Git itself would resolve "a.txt" here.
        act(win, cx, |app| app.external_merge("[ab].txt"));
        with(win, cx, |app| assert!(app.error && app.notice.contains("another conflicted file"), "{}", app.notice));
        assert!(repo.read("a.txt").contains("<<<<<<<") && repo.read("[ab].txt").contains("<<<<<<<"));
        // The built-in editor saves and stages exactly one file.
        resolve(win, cx, "[ab].txt", "both\n");
        assert_eq!(repo.git(&["diff", "--name-only", "--diff-filter=U", "--", ":(literal)a.txt"]), "a.txt");
        assert_eq!(repo.git(&["show", ":[ab].txt"]), "both");
        // Git itself would stage this one as an empty file.
        act(win, cx, |app| app.external_merge("-dash.txt"));
        with(win, cx, |app| assert!(app.error && app.notice.contains("starting with '-'"), "{}", app.notice));
        assert!(repo.read("-dash.txt").contains("<<<<<<<"));
        act(win, cx, |app| app.resolve_conflict_side("-dash.txt", true));
        assert_eq!(repo.git(&["show", ":-dash.txt"]), "topic");
    }
}

#[test]
fn a_rebase_plan_is_refused_when_the_branch_moved() {
    let repo = started();
    let base = repo.git(&["rev-parse", "HEAD"]);
    commit_file(&repo.root, "b.txt", "b\n", "b");
    commit_file(&repo.root, "c.txt", "c\n", "c");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.open_interactive_rebase(&base));
    let head = commit_file(&repo.root, "d.txt", "d\n", "made elsewhere");
    press(win, cx, "run-irebase");
    with(win, cx, |app| {
        assert!(app.error && app.notice.contains("changed"), "{}", app.notice);
        assert_eq!(app.repo.pending_operation, None);
    });
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);

    // The same commit on another branch is not the branch that was reviewed.
    act(win, cx, |app| app.open_interactive_rebase(&base));
    repo.git(&["switch", "-c", "other"]);
    press(win, cx, "run-irebase");
    with(win, cx, |app| assert!(app.error && app.notice.contains("changed"), "{}", app.notice));
    assert_eq!(repo.git(&["rev-parse", "main", "other"]), format!("{head}\n{head}"));

    // Local edits stop it before anything moves.
    repo.write("a.txt", "edited\n");
    act(win, cx, |app| app.open_interactive_rebase(&base));
    press(win, cx, "run-irebase");
    with(win, cx, |app| assert!(app.error, "{}", app.notice));
    assert_eq!(repo.read("a.txt"), "edited\n");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
}

#[test]
fn several_picks_from_a_terminal_can_be_finished_here() {
    for finish in [true, false] {
        let repo = diverged("main", "topic");
        repo.git(&["switch", "topic"]);
        commit_file(&repo.root, "a.txt", "topic again\n", "again");
        commit_file(&repo.root, "z.txt", "z\n", "last");
        repo.git(&["switch", "main"]);
        let before = repo.git(&["rev-parse", "HEAD"]);
        assert!(git::run(&repo.root, &["cherry-pick", "topic~2", "topic~1", "topic"]).is_err());
        let cx = &mut TestAppContext::single();
        let win = open(cx, &[&repo.root]);
        stopped(win, cx, PendingOperation::CherryPick);
        // Committing one pick in the terminal leaves the rest waiting.
        repo.write("a.txt", "both\n");
        repo.git(&["commit", "-am", "topic"]);
        act(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
        with(win, cx, |app| {
            assert_eq!(app.repo.pending_operation, Some(PendingOperation::CherryPick), "more picks are waiting");
        });
        if finish {
            press(win, cx, "continue-operation");
            stopped(win, cx, PendingOperation::CherryPick);
            resolve(win, cx, "a.txt", "both again\n");
            press(win, cx, "continue-operation");
            finished(win, cx);
            assert_eq!(subjects(&repo), "last again topic main one");
            undo_and_redo(win, cx, &repo, &before, "Continue Cherry-pick");
        } else {
            press(win, cx, "abort-operation");
            act(win, cx, App::confirm_dialog);
            finished(win, cx);
            assert_eq!(repo.git(&["status", "--porcelain"]), "");
        }
    }
}

#[test]
fn patches_from_a_terminal_can_be_finished_here() {
    for (button, expected) in [("continue-operation", "topic clean main one"), ("skip-operation", "clean main one"), ("abort-operation", "main one")] {
        let repo = diverged("main", "topic");
        let before = repo.git(&["rev-parse", "HEAD"]);
        // The first patch applies and the second one conflicts.
        repo.git(&["switch", "-c", "patches", "main^"]);
        commit_file(&repo.root, "clean.txt", "clean\n", "clean");
        commit_file(&repo.root, "a.txt", "topic\n", "topic");
        repo.git(&["switch", "main"]);
        let patch = repo.git(&["format-patch", "--stdout", "-2", "patches"]) + "\n";
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), patch).unwrap();
        assert!(git::run(&repo.root, &["am", "--3way", &file.path().to_string_lossy()]).is_err());
        let cx = &mut TestAppContext::single();
        let win = open(cx, &[&repo.root]);
        with(win, cx, |app| {
            assert!(app.repo.pending_operation.is_some(), "the patch must be offered for finishing");
        });
        if button == "continue-operation" {
            resolve(win, cx, "a.txt", "both\n");
        }
        press(win, cx, button);
        if button != "continue-operation" {
            act(win, cx, App::confirm_dialog);
        }
        finished(win, cx);
        assert_eq!(subjects(&repo), expected);
        assert_eq!(repo.git(&["status", "--porcelain"]), "");
        if button == "continue-operation" {
            undo_and_redo(win, cx, &repo, &before, "Continue Patch");
        }
    }
}

#[test]
fn unstaging_everything_keeps_the_operation_open() {
    let cx = &mut TestAppContext::single();
    for (kind, operation) in [
        ("Merge branch", PendingOperation::Merge),
        ("Cherry-pick commit", PendingOperation::CherryPick),
        ("Rebase onto branch", PendingOperation::Rebase),
    ] {
        let repo = diverged("main", "topic");
        let topic = repo.git(&["rev-parse", "topic"]);
        let win = open(cx, &[&repo.root]);
        confirm(win, cx, kind, if operation == PendingOperation::CherryPick { &topic } else { "topic" }, |_| {});
        resolve(win, cx, "a.txt", "both\n");
        with(win, cx, |app| app.editing = None);
        keys(win, cx, "ctrl-shift-u");
        settle(win, cx);
        assert_eq!(repo.read("a.txt"), "both\n");
        with(win, cx, |app| assert_eq!(app.repo.pending_operation, Some(operation), "{kind}: {}", app.notice));
        keys(win, cx, "ctrl-shift-s");
        settle(win, cx);
        press(win, cx, "continue-operation");
        finished(win, cx);
        assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "both");
        let parents = repo.git(&["show", "-s", "--format=%P"]).split(' ').count();
        assert_eq!(parents, if operation == PendingOperation::Merge { 2 } else { 1 }, "{kind}");
    }
}

#[test]
fn an_unsaved_resolution_is_never_thrown_away_silently() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "b.txt", "topic\n", "b");
    commit_file(&repo.root, "a.txt", "topic\n", "a");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "b.txt", "main\n", "b");
    commit_file(&repo.root, "a.txt", "main\n", "a");
    let other = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root, &other.root]);
    confirm(win, cx, "Merge branch", "topic", |_| {});
    // Looking at a conflict without changing it closes without a question.
    for leave in ["escape", "ctrl-w"] {
        act(win, cx, |app| {
            app.editing = None;
            app.resolve_file("a.txt".into());
        });
        keys(win, cx, leave);
        with(win, cx, |app| assert!(app.merge.is_none() && app.dialog.is_none(), "{leave}"));
    }

    act(win, cx, |app| {
        app.resolve_file("a.txt".into());
        app.editing = Some(Field::Merge);
    });
    keys(win, cx, "ctrl-a");
    type_text(win, cx, "mine");
    let kept = |win: Win, cx: &mut TestAppContext, how: &str, asks: bool| {
        settle(win, cx);
        with(win, cx, |app| {
            let edit = app.merge.as_ref().unwrap_or_else(|| panic!("{how} lost the resolution"));
            assert_eq!((edit.path.as_str(), edit.text.as_str()), ("a.txt", "mine"), "{how}");
            assert_eq!(app.repo.root, repo.root, "{how}");
            let question = app.dialog.take().map(|dialog| dialog.kind);
            assert_eq!(question.as_deref(), asks.then_some("Discard unsaved edits"), "{how}");
        });
    };
    for (leave, asks) in [("escape", false), ("escape", true), ("ctrl-w", true), ("ctrl-r", false), ("ctrl-2", true)] {
        keys(win, cx, leave);
        kept(win, cx, leave, asks);
    }
    for button in ["merge-back-btn", "cancel-merge", "ext-mergetool"] {
        click(win, cx, button);
        kept(win, cx, button, true);
    }
    act(win, cx, |app| app.resolve_file("b.txt".into()));
    kept(win, cx, "opening another conflict", true);

    // Saying yes discards it. The file on disk was never touched.
    keys(win, cx, "escape");
    act(win, cx, App::confirm_dialog);
    with(win, cx, |app| assert!(app.merge.is_none() && app.repo.has_conflicts()));
    assert!(repo.read("a.txt").contains("<<<<<<<"));
}

#[test]
fn merge_messages_use_the_short_branch_name_unless_a_tag_shares_it() {
    let repo = started();
    repo.git(&["switch", "-c", "team/topic"]);
    let topic = commit_file(&repo.root, "t.txt", "t\n", "topic");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "m.txt", "m\n", "main");
    let start = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    confirm(win, cx, "Merge branch", "team/topic", |_| {});
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "Merge branch 'team/topic'");

    repo.git(&["reset", "--hard", &start]);
    repo.git(&["tag", "team/topic", "main"]);
    confirm(win, cx, "Merge branch", "team/topic", |_| {});
    assert_eq!(repo.git(&["rev-parse", "HEAD^2"]), topic, "the branch is merged, not the tag");

    repo.git(&["update-ref", "refs/remotes/origin/topic", &topic]);
    assert_eq!(git::merge_name(&repo.root, "refs/remotes/origin/topic"), "origin/topic");
    assert_eq!(git::merge_name(&repo.root, "refs/heads/missing"), "refs/heads/missing");
}
