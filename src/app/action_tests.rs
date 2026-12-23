//! Runs the commit, dialog, remote, editor, and tab actions against real repositories.

use super::state_tests::{finish_task, refresh, Fixture};
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

pub(super) type Ui = gpui::Entity<App>;

/// Runs an action and waits for the Git task it starts, if any.
pub(super) fn act<R>(app: &Ui, cx: &mut TestAppContext, action: impl FnOnce(&mut App) -> R) -> R {
    let result = app.update(cx, |app, _| action(app));
    finish_task(app, cx);
    result
}

/// Opens a dialog, fills it in, and confirms it.
pub(super) fn confirm(app: &Ui, cx: &mut TestAppContext, kind: &str, value: &str, fill: impl FnOnce(&mut Dialog)) {
    act(app, cx, |app| {
        app.dialog(kind, value);
        fill(app.dialog.as_mut().unwrap());
        app.confirm_dialog();
    });
}

pub(super) fn assert_ok(app: &Ui, cx: &mut TestAppContext) {
    app.read_with(cx, |app, _| assert!(!app.error, "{}", app.notice));
}

pub(super) fn assert_refused(app: &Ui, cx: &mut TestAppContext, reason: &str) {
    app.read_with(cx, |app, _| {
        assert!(app.error, "expected a refusal, got: {}", app.notice);
        assert!(app.notice.contains(reason), "{}", app.notice);
    });
}

pub(super) fn started() -> (Fixture, String) {
    let repo = Fixture::new();
    let first = commit_file(&repo.root, "a.txt", "one\n", "one");
    (repo, first)
}

/// Adds a bare `origin` with `main` pushed and tracked.
pub(super) fn add_origin(repo: &Fixture) -> tempfile::TempDir {
    let bare = tempfile::tempdir().unwrap();
    let path = bare.path().to_str().unwrap();
    git::run(path, &["init", "--bare", "-b", "main"]).unwrap();
    repo.git(&["remote", "add", "origin", path]);
    repo.git(&["push", "-u", "origin", "main"]);
    bare
}

pub(super) fn remote_tip(bare: &tempfile::TempDir, reference: &str) -> Option<String> {
    git::head_of_ref(bare.path().to_str().unwrap(), reference)
}

/// Moves `main` on the remote from a second clone, as another person would.
pub(super) fn push_from_elsewhere(bare: &tempfile::TempDir, file: &str) -> String {
    let clone = tempfile::tempdir().unwrap();
    let path = clone.path().to_str().unwrap();
    git::run(path, &["clone", bare.path().to_str().unwrap(), "."]).unwrap();
    git::run(path, &["config", "user.name", "Other"]).unwrap();
    git::run(path, &["config", "user.email", "other@example.com"]).unwrap();
    let tip = commit_file(path, file, "theirs\n", "theirs");
    git::run(path, &["push", "origin", "main"]).unwrap();
    tip
}

#[test]
fn commit_then_amend_restores_the_draft() {
    let (repo, _) = started();
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.summary = "Nothing staged".into();
        app.commit();
    });
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "1");

    act(&app, cx, |app| app.stage_file_or_empty_dir("a.txt"));
    act(&app, cx, |app| {
        app.summary = "Second".into();
        app.description = "Body".into();
        app.commit();
    });
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["show", "-s", "--format=%B"]), "Second\n\nBody");

    act(&app, cx, |app| {
        assert!(app.summary.is_empty() && app.description.is_empty());
        app.summary = "Next draft".into();
        app.toggle_amend();
        assert_eq!((app.summary.as_str(), app.description.as_str()), ("Second", "Body"));
        app.summary = "Amended".into();
        app.commit();
    });
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "Amended");
    app.update(cx, |app, _| {
        assert_eq!(app.summary, "Next draft");
        app.toggle_amend();
        app.toggle_amend();
        assert_eq!(app.summary, "Next draft", "cancelling keeps the draft too");
    });
}

#[cfg(unix)]
#[test]
fn failed_hook_keeps_the_message_and_skips_the_push() {
    use std::os::unix::fs::PermissionsExt;
    let (repo, first) = started();
    let bare = add_origin(&repo);
    repo.write(".git/hooks/pre-commit", "#!/bin/sh\necho lint failed >&2\nexit 1\n");
    std::fs::set_permissions(repo.dir.path().join(".git/hooks/pre-commit"), std::fs::Permissions::from_mode(0o755)).unwrap();
    repo.write("a.txt", "two\n");
    repo.git(&["add", "a.txt"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.summary = "Keep me".into();
        app.commit_and_push();
    });
    app.read_with(cx, |app, _| {
        assert_eq!(app.summary, "Keep me");
        assert!(app.commit_failure_output.contains("lint failed"));
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Commit Failed");
        assert!(!app.push_after_commit);
    });

    act(&app, cx, |app| {
        app.dialog = None;
        app.commit_no_verify = true;
        app.commit_signoff = true;
        app.commit_and_push();
    });
    assert_ok(&app, cx);
    assert!(repo.git(&["show", "-s", "--format=%B"]).contains("Signed-off-by: Test User"));
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_ne!(head, first);
    assert_eq!(remote_tip(&bare, "refs/heads/main"), Some(head));
}

#[test]
fn first_push_asks_for_an_upstream_and_checks_the_name() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    repo.git(&["switch", "-c", "topic"]);
    let tip = commit_file(&repo.root, "b.txt", "b\n", "b");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.push_current_branch();
        assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::SetUpstream { .. })));
        app.upstream_branch_input = "bad..name".into();
        app.submit_toolbar_prompt();
        assert!(matches!(&app.toolbar_prompt, Some(ToolbarPrompt::SetUpstream { error: Some(_), .. })));
        assert!(app.task.is_none());
        app.upstream_branch_input = "shared".into();
        app.submit_toolbar_prompt();
    });
    assert_ok(&app, cx);
    assert_eq!(remote_tip(&bare, "refs/heads/shared"), Some(tip));
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "topic@{upstream}"]), "origin/shared");
}

#[test]
fn rejected_pushes_never_replace_unseen_work() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    let theirs = push_from_elsewhere(&bare, "theirs.txt");
    commit_file(&repo.root, "mine.txt", "mine\n", "mine");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, App::push_current_branch);
    app.read_with(cx, |app, _| {
        assert!(matches!(&app.toolbar_prompt, Some(ToolbarPrompt::PushRejected { branch, .. }) if branch == "main"));
    });
    act(&app, cx, |app| {
        app.push_branch("main", true);
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Review force push");
        assert!(app.task.is_none(), "force push waits for review");
        app.confirm_dialog();
    });
    app.read_with(cx, |app, _| {
        assert!(app.error);
        assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::PushRejected { stale_lease: true, .. })));
    });
    assert_eq!(remote_tip(&bare, "refs/heads/main"), Some(theirs.clone()));

    act(&app, cx, |app| app.execute_specific_pull_mode(PullMode::PullRebase));
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD^"]), theirs);
    act(&app, cx, App::push_current_branch);
    assert_ok(&app, cx);
    assert_eq!(remote_tip(&bare, "refs/heads/main"), Some(repo.git(&["rev-parse", "HEAD"])));
}

#[test]
fn pull_and_push_explain_missing_remotes_and_detached_head() {
    let (repo, _) = started();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.execute_specific_pull_mode(PullMode::PullMerge);
        assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::NoRemote { op: "pull" })));
        app.push_current_branch();
        assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::NoRemote { op: "push" })));
        assert!(app.task.is_none());
    });
    // Adding the remote continues the push that was waiting for it.
    let bare = tempfile::tempdir().unwrap();
    let path = bare.path().to_str().unwrap().to_string();
    git::run(&path, &["init", "--bare", "-b", "main"]).unwrap();
    confirm(&app, cx, "Add remote", "origin", |d| d.extra = path);
    act(&app, cx, |app| {
        assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::SetUpstream { .. })));
        app.toolbar_prompt = None;
        app.dialog("Checkout commit", &app.repo.commits[0].id.clone());
        app.confirm_dialog();
    });
    app.update(cx, |app, _| {
        assert!(app.is_detached_head());
        app.execute_specific_pull_mode(PullMode::PullMerge);
        assert!(app.error && app.notice.contains("detached") && app.task.is_none());
        app.push_current_branch();
        assert!(app.error && app.notice.contains("local branch") && app.task.is_none());
    });
}

#[test]
fn branch_dialogs_validate_names_and_protect_unmerged_work() {
    let (repo, first) = started();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for kind in ["Create branch", "Create tag"] {
        for name in ["", "-f"] {
            confirm(&app, cx, kind, name, |_| {});
            assert_refused(&app, cx, "Enter a valid");
        }
    }
    confirm(&app, cx, "Create branch", "topic", |_| {});
    let topic = commit_file(&repo.root, "b.txt", "b\n", "b");
    confirm(&app, cx, "Checkout branch", "main", |_| {});
    confirm(&app, cx, "Rename branch", "renamed", |d| d.extra = "topic".into());
    assert_ok(&app, cx);
    confirm(&app, cx, "Delete branch", "renamed", |_| {});
    app.read_with(cx, |app, _| assert!(app.error, "an unmerged branch needs a force delete"));
    assert_eq!(repo.git(&["rev-parse", "renamed"]), topic);

    // The branch moves while its confirmation is open.
    act(&app, cx, |app| {
        app.dialog("Force delete branch", "renamed");
        repo.git(&["branch", "-f", "renamed", &first]);
        app.confirm_dialog();
    });
    assert_refused(&app, cx, "");
    assert_eq!(repo.git(&["rev-parse", "renamed"]), first);

    confirm(&app, cx, "Force delete branch", "renamed", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["branch", "--format=%(refname:short)"]), "main");
}

#[test]
fn stale_confirmations_change_nothing() {
    let (repo, first) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let mut head = String::new();
    act(&app, cx, |app| {
        app.dialog("Reset Hard", &first);
        head = commit_file(&repo.root, "a.txt", "three\n", "three");
        app.confirm_dialog();
    });
    assert_refused(&app, cx, "");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);

    confirm(&app, cx, "Reset Hard", &first, |d| d.repository = Some("/elsewhere".into()));
    assert_refused(&app, cx, "active repository changed");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);

    // A new local edit would be lost without having been shown.
    act(&app, cx, |app| {
        app.dialog("Reset Hard", &first);
        repo.write("a.txt", "unsaved work\n");
        app.confirm_dialog();
    });
    assert_refused(&app, cx, "preview changed");
    assert_eq!(repo.read("a.txt"), "unsaved work\n");
}

#[test]
fn soft_and_mixed_resets_keep_the_files() {
    let (repo, first) = started();
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (kind, status) in [("Reset Soft", "M  a.txt"), ("Reset Mixed", " M a.txt")] {
        confirm(&app, cx, kind, &first, |_| {});
        assert_ok(&app, cx);
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), first);
        assert_eq!(git::run(&repo.root, &["status", "--porcelain"]).unwrap().trim_end(), status);
        assert_eq!(repo.read("a.txt"), "two\n");
        repo.git(&["reset", "--hard", &second]);
        refresh(&app, cx);
    }
}

#[test]
fn merge_modes_produce_the_chosen_history() {
    let (repo, first) = started();
    repo.git(&["switch", "-c", "topic"]);
    let topic = commit_file(&repo.root, "b.txt", "b\n", "b");
    repo.git(&["switch", "main"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (mode, head, parents) in [(0, Some(&topic), 1), (1, None, 2), (2, Some(&topic), 1), (3, Some(&first), 0)] {
        confirm(&app, cx, "Merge branch", "topic", |d| d.merge_mode = mode);
        assert_ok(&app, cx);
        let actual = repo.git(&["rev-parse", "HEAD"]);
        if let Some(head) = head {
            assert_eq!(&actual, head, "mode {mode}");
        }
        assert_eq!(repo.git(&["show", "-s", "--format=%P"]).split_whitespace().count(), parents, "mode {mode}");
        assert_eq!(repo.read("b.txt"), "b\n");
        repo.git(&["reset", "--hard", &first]);
        refresh(&app, cx);
    }
}

#[test]
fn conflicted_merge_blocks_committing_and_can_be_aborted() {
    let (repo, _) = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "topic\n", "topic");
    repo.git(&["switch", "main"]);
    let main = commit_file(&repo.root, "a.txt", "main\n", "main");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Merge branch", "topic", |_| {});
    app.update(cx, |app, _| {
        assert!(app.error && app.repo.pending_operation.is_some() && app.repo.has_conflicts());
        app.summary = "Too early".into();
        assert!(!app.can_commit());
        app.toggle_amend();
        assert!(app.draft_before_amend.is_none());
        app.stage_all_changes_with_empty_dirs();
        assert!(app.task.is_none(), "conflicts are never staged in bulk");
    });
    app.update(cx, |app, _| {
        app.dialog("Skip commit", "");
        app.confirm_dialog();
        assert!(app.task.is_none(), "a merge cannot be skipped");
    });
    confirm(&app, cx, "Abort operation", "", |_| {});
    app.read_with(cx, |app, _| assert!(app.repo.pending_operation.is_none(), "{}", app.notice));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), main);
    assert_eq!(repo.read("a.txt"), "main\n");
}

#[test]
fn cherry_pick_revert_and_drop_edit_history() {
    let (repo, first) = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "b.txt", "b\n", "b");
    repo.git(&["switch", "main"]);
    repo.git(&["merge", "--no-ff", "-m", "merge", "topic"]);
    let merge = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    // Merge commits are compared with their first parent.
    confirm(&app, cx, "Revert commit", &merge, |_| {});
    assert_ok(&app, cx);
    assert!(!repo.dir.path().join("b.txt").exists());
    confirm(&app, cx, "Cherry-pick commit", &merge, |d| d.no_commit = true);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "A  b.txt");
    assert_eq!(repo.git(&["rev-parse", "HEAD^"]), merge);

    repo.git(&["reset", "--hard", &first]);
    let dropped = commit_file(&repo.root, "drop.txt", "x\n", "drop me");
    commit_file(&repo.root, "keep.txt", "x\n", "keep me");
    refresh(&app, cx);
    confirm(&app, cx, "Drop commit", &dropped, |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["log", "--format=%s"]), "keep me\none");
    assert!(!repo.dir.path().join("drop.txt").exists());
}

#[test]
fn stash_dialogs_save_restore_and_notice_changes() {
    let (repo, _) = started();
    repo.write("a.txt", "edited\n");
    repo.write("new.txt", "new\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Save stash", "mine", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    confirm(&app, cx, "Edit stash message", "renamed", |d| d.extra = "stash@{0}".into());
    assert_ok(&app, cx);
    assert!(repo.git(&["stash", "list"]).contains("renamed"));

    // Another stash shifts the numbering, so the old confirmation is unsafe.
    act(&app, cx, |app| {
        app.dialog("Drop stash", "stash@{0}");
        repo.write("a.txt", "other\n");
        repo.git(&["stash", "push", "-m", "other"]);
        app.confirm_dialog();
    });
    refresh(&app, cx);
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 2, "nothing was dropped");
    // The same applies when the app has already noticed the new stash.
    act(&app, cx, |app| app.dialog("Apply stash", "stash@{0}"));
    repo.git(&["stash", "drop", "stash@{0}"]);
    repo.write("a.txt", "other\n");
    repo.git(&["stash", "push", "-m", "other again"]);
    refresh(&app, cx);
    act(&app, cx, App::confirm_dialog);
    assert_refused(&app, cx, "stash list changed");
    assert_eq!(repo.read("a.txt"), "one\n");

    confirm(&app, cx, "Pop stash", "stash@{1}", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.read("a.txt"), "edited\n");
    assert_eq!(repo.read("new.txt"), "new\n");
    confirm(&app, cx, "Clear all stashes", "", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["stash", "list"]), "");

    repo.git(&["add", "a.txt"]);
    refresh(&app, cx);
    confirm(&app, cx, "Save stash", "", |d| d.stash_staged_only = true);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? new.txt");
    confirm(&app, cx, "Apply stash", "--index", |_| {});
    app.read_with(cx, |app, _| assert!(app.error));
}

#[test]
fn tags_and_remote_branches_are_deleted_only_when_unchanged() {
    let (repo, first) = started();
    let bare = add_origin(&repo);
    commit_file(&repo.root, "b.txt", "b\n", "b");
    repo.git(&["push", "origin", "HEAD:refs/heads/topic"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        let index = app.repo.commits.iter().position(|commit| commit.id == first).unwrap();
        app.select_commit(index);
        app.dialog("Create tag at commit", "v1");
        app.dialog.as_mut().unwrap().extra = "Release".into();
        app.confirm_dialog();
    });
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["rev-parse", "v1^{commit}"]), first);
    assert_eq!(repo.git(&["cat-file", "-t", "v1"]), "tag");
    confirm(&app, cx, "Push tag", "v1", |_| {});
    assert_ok(&app, cx);
    assert!(remote_tip(&bare, "refs/tags/v1").is_some());
    confirm(&app, cx, "Delete tag from remote", "v1", |d| d.extra = "origin".into());
    assert_ok(&app, cx);
    assert!(remote_tip(&bare, "refs/tags/v1").is_none());
    confirm(&app, cx, "Delete tag", "v1", |_| {});
    assert_eq!(repo.git(&["tag"]), "");

    // Someone else moved the remote branch since the last fetch.
    git::run(bare.path().to_str().unwrap(), &["update-ref", "refs/heads/topic", &first]).unwrap();
    confirm(&app, cx, "Delete remote branch", "origin/topic", |_| {});
    app.read_with(cx, |app, _| assert!(app.error));
    assert_eq!(remote_tip(&bare, "refs/heads/topic"), Some(first));
    act(&app, cx, |app| app.execute_specific_pull_mode(PullMode::FetchAll));
    confirm(&app, cx, "Delete remote branch", "origin/topic", |_| {});
    assert_ok(&app, cx);
    assert!(remote_tip(&bare, "refs/heads/topic").is_none());
}

#[test]
fn discarding_uses_only_the_reviewed_contents() {
    let (repo, _) = started();
    repo.write("a.txt", "edit\n");
    repo.write("new.txt", "new\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.dialog("Discard file changes", "a.txt");
        repo.write("a.txt", "newer edit\n");
        app.confirm_dialog();
    });
    app.read_with(cx, |app, _| assert!(app.error));
    assert_eq!(repo.read("a.txt"), "newer edit\n");
    confirm(&app, cx, "Discard file changes", "a.txt", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.read("a.txt"), "one\n");
    assert_eq!(repo.read("new.txt"), "new\n");

    repo.write("a.txt", "edit\n");
    refresh(&app, cx);
    confirm(&app, cx, "Discard all changes", "", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn worktree_remote_and_ignore_dialogs_work() {
    let (repo, first) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.git(&["branch", "side"]);
    repo.write("debug.log", "x\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let other = tempfile::tempdir().unwrap();
    let tree = other.path().canonicalize().unwrap().join("tree");
    let tree = tree.to_str().unwrap().to_string();
    confirm(&app, cx, "Add worktree", &tree, |d| d.extra = "side".into());
    assert_ok(&app, cx);
    assert_eq!(git::head_sha(&tree), git::head_sha(&repo.root));
    std::fs::write(std::path::Path::new(&tree).join("draft.txt"), "keep").unwrap();
    confirm(&app, cx, "Remove worktree", &tree, |_| {});
    app.read_with(cx, |app, _| assert!(app.error));
    assert!(std::path::Path::new(&tree).join("draft.txt").exists(), "unsaved files are kept");

    confirm(&app, cx, "Add remote", "up", |d| d.extra = "/one".into());
    confirm(&app, cx, "Edit remote URL", "up", |d| d.extra = "/two".into());
    assert_eq!(repo.git(&["remote", "get-url", "up"]), "/two");
    confirm(&app, cx, "Remove remote", "up", |_| {});
    assert_eq!(repo.git(&["remote"]), "");

    confirm(&app, cx, "Add to .gitignore", "*.log", |_| {});
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| assert!(app.repo.files.iter().all(|file| file.path != "debug.log")));

    confirm(&app, cx, "Restore file version", "a.txt", |d| d.extra = first);
    assert_ok(&app, cx);
    assert_eq!(repo.read("a.txt"), "one\n");
}

#[test]
fn cloning_opens_the_new_repository_and_clears_old_state() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    let parent = tempfile::tempdir().unwrap();
    let parent = parent.path().canonicalize().unwrap();
    let source = bare.path().to_str().unwrap().to_string();
    let clone = |dest: String| Dialog {
        kind: "Clone repository".into(),
        value: source.clone(),
        extra: dest,
        repository: Some(repo.root.clone()),
        ..Dialog::default()
    };
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.dialog = Some(clone(parent.join("missing/copy").to_str().unwrap().into()));
        app.confirm_dialog();
    });
    assert_refused(&app, cx, "existing folder");

    act(&app, cx, |app| {
        app.solo_branch("main", false);
        app.toggle_amend();
        app.dialog = Some(clone(parent.join("copy").to_str().unwrap().into()));
        app.confirm_dialog();
    });
    app.read_with(cx, |app, _| {
        assert!(!app.error, "{}", app.notice);
        assert!(app.repo.root.ends_with("/copy"));
        assert_eq!(app.repo.commits.len(), 1);
        assert!(app.solo_branch.is_none() && app.draft_before_amend.is_none() && app.summary.is_empty());
        assert_eq!(app.session.active, app.repo.root);
        assert_eq!(app.session.open_tabs.len(), 2);
    });
}

#[test]
fn failed_open_keeps_the_current_repository() {
    let (repo, _) = started();
    let missing = tempfile::tempdir().unwrap().path().join("gone").to_str().unwrap().to_string();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| app.start("Opening repository", missing, vec![], true));
    app.read_with(cx, |app, _| {
        assert!(app.error);
        assert_eq!(app.repo.root, repo.root);
        assert_eq!(app.session.active, repo.root);
    });
}

#[test]
fn interactive_rebase_checks_steps_then_rewrites() {
    let (repo, first) = started();
    for name in ["b", "c", "d"] {
        commit_file(&repo.root, &format!("{name}.txt"), "x\n", name);
    }
    let head = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.open_interactive_rebase(&first);
        let steps = &mut app.interactive_rebase.as_mut().unwrap().steps;
        assert_eq!(steps.len(), 3);
        steps[0].action = "squash";
        app.execute_interactive_rebase();
        assert!(app.error && app.notice.contains("cannot be squash") && app.task.is_none());
        let steps = &mut app.interactive_rebase.as_mut().unwrap().steps;
        steps[0].action = "reword";
        steps[0].new_message = " ".into();
        app.execute_interactive_rebase();
        assert!(app.error && app.notice.contains("message") && app.task.is_none());
    });
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    act(&app, cx, |app| {
        for step in &mut app.interactive_rebase.as_mut().unwrap().steps {
            match step.subject.as_str() {
                "b" => step.new_message = "B again".into(),
                "c" => step.action = "drop",
                _ => {}
            }
        }
        app.execute_interactive_rebase();
    });
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["log", "--format=%s"]), "d\nB again\none");
    act(&app, cx, App::perform_undo);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
}

#[test]
fn file_editor_protects_drafts_and_outside_edits() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\r\ntwo\r\n", "one");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.open_file_editor("a.txt".into());
        let editor = app.file_editor.as_mut().unwrap();
        editor.text = editor.text.replace("two", "2");
        editor.dirty = true;
        app.close_file_editor();
        assert!(app.file_editor.is_some(), "closing asks first");
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Discard unsaved edits");
        app.dialog = None;
        app.save_file_editor();
    });
    assert_ok(&app, cx);
    assert_eq!(repo.read("a.txt"), "one\r\n2\r\n");

    act(&app, cx, |app| {
        let editor = app.file_editor.as_mut().unwrap();
        assert!(!editor.dirty);
        editor.text.push_str("draft\n");
        editor.dirty = true;
        repo.write("a.txt", "changed elsewhere\n");
        app.save_file_editor();
        assert!(app.error);
        assert!(app.file_editor.as_ref().unwrap().dirty, "the draft survives a refused save");
        app.close_file_editor();
        app.confirm_dialog();
        assert!(app.file_editor.is_none());
    });
    assert_eq!(repo.read("a.txt"), "changed elsewhere\n");
}

#[test]
fn editor_find_and_replace_handles_unicode_and_wraps() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "É cat é\nCat\n", "one");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.open_file_editor("a.txt".into());
        app.open_editor_find(true);
        app.file_editor.as_mut().unwrap().find_query = "é".into();
        app.jump_editor_match(true);
        assert_eq!(app.file_editor.as_ref().unwrap().find_matches.len(), 2, "case is ignored");
        let start = app.file_editor.as_ref().unwrap().find_current;
        app.jump_editor_match(true);
        app.jump_editor_match(true);
        assert_eq!(app.file_editor.as_ref().unwrap().find_current, start, "wraps around");
        let editor = app.file_editor.as_mut().unwrap();
        editor.replace_query = "e".into();
        app.replace_all_editor_matches();
        assert_eq!(app.file_editor.as_ref().unwrap().text, "e cat e\nCat\n");
        let editor = app.file_editor.as_mut().unwrap();
        editor.find_query = "Cat".into();
        editor.find_case_sensitive = true;
        editor.replace_query = "Dog".into();
        editor.recompute_matches(0);
        app.replace_current_editor_match();
        assert_eq!(app.file_editor.as_ref().unwrap().text, "e cat e\nDog\n");
        app.revert_file_editor();
        let editor = app.file_editor.as_ref().unwrap();
        assert!(!editor.dirty && editor.text == "É cat é\nCat\n");
    });
}

#[test]
fn tabs_keep_their_order_when_moved() {
    let (repo, _) = started();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        let tab = |path: &str| WorkspaceTab::Repo(path.into());
        app.session.open_tabs = vec!["/a".into(), "/b".into(), "/c".into()];
        app.open_ai_result_tab("Summary", "text");
        let document = WorkspaceTab::Document(DocTab::AiResult);
        assert_eq!(app.ordered_tabs(), [tab("/a"), tab("/b"), tab("/c"), document.clone()]);
        assert!(!app.in_repo_view());
        app.reorder_tabs(&document, 0);
        app.reorder_tabs(&tab("/a"), 4);
        assert_eq!(app.ordered_tabs(), [document.clone(), tab("/b"), tab("/c"), tab("/a")]);
        assert_eq!(app.session.open_tabs, ["/b", "/c", "/a"]);
        app.reorder_tabs(&tab("/missing"), 0);
        app.place_transferred_tab(tab("/d"), 99);
        // A repository opened later goes after the other repositories.
        app.session.open_tabs.push("/e".into());
        app.ai_result_tab = None;
        assert_eq!(app.ordered_tabs(), [tab("/b"), tab("/c"), tab("/a"), tab("/d"), tab("/e")]);
    });
}

#[test]
fn history_blame_and_comparison_follow_the_selection() {
    let (repo, first) = started();
    let second = commit_file(&repo.root, "a.txt", "one\ntwo\n", "two");
    commit_file(&repo.root, "b.txt", "b\n", "three");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.select_file("a.txt".into(), false);
        app.open_file_history();
        let history = app.file_history_state.as_ref().unwrap();
        assert_eq!(history.entries.iter().map(|entry| &entry.sha).collect::<Vec<_>>(), [&second, &first]);
        app.toggle_blame();
        assert_eq!(app.blame_lines.as_ref().unwrap().as_ref().unwrap().len(), 2);
        app.select_file_history_commit(1);
        assert_eq!(app.blame_lines.as_ref().unwrap().as_ref().unwrap().len(), 1);
        app.jump_to_blame_commit(&second);
        assert_eq!(app.file_history_state.as_ref().unwrap().selected_idx, 0);
        assert!(app.blame_lines.is_none() && app.diff.contains("+two"));

        app.compare_ref_with_head(&first);
        assert_eq!(app.commit_files, ["a.txt", "b.txt"]);
        app.compare_ref_with_head("missing");
        assert!(app.error);
        app.go_to_commit_sha(&second[..10]);
        assert_eq!(app.repo.commits[app.selected.unwrap()].id, second);
    });
}

#[test]
fn hiding_all_branches_can_be_reversed_and_empty_folders_can_be_staged() {
    let (repo, _) = started();
    repo.git(&["branch", "side"]);
    std::fs::create_dir(repo.dir.path().join("empty")).unwrap();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.hide_all_branches(false);
        assert_eq!(app.hidden_branches.len(), 2);
        app.show_all_branches(false);
        assert!(app.hidden_branches.is_empty());
    });
    act(&app, cx, |app| app.stage_file_or_empty_dir("empty/"));
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "empty/.gitkeep");
}
