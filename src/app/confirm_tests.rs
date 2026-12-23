//! Dialogs, undo, and follow-up steps that change a repository, run against real Git.

use super::action_tests::{act, add_origin, assert_ok, assert_refused, confirm, push_from_elsewhere, remote_tip, started, Ui};
use super::state_tests::{finish_task, refresh, Fixture};
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn head(repo: &Fixture) -> String {
    repo.git(&["rev-parse", "HEAD"])
}

fn branch(repo: &Fixture) -> String {
    repo.git(&["branch", "--show-current"])
}

/// A bare copy of `repo` served over HTTP. Git does not take submodules from local folders.
fn served(repo: &Fixture) -> (tempfile::TempDir, String) {
    let bare = tempfile::tempdir().unwrap();
    git::run(bare.path().to_str().unwrap(), &["clone", "--bare", &repo.root, "."]).unwrap();
    let url = crate::test_server::serve_git(bare.path(), "");
    (bare, url)
}

#[test]
fn tags_are_created_checked_out_and_undone() {
    let (repo, first) = started();
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    // A branch with the tag's name must not be taken for the tag.
    repo.git(&["branch", "v1", &second]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for bad in ["", "-d"] {
        for kind in ["Create tag", "Create tag at commit"] {
            confirm(&app, cx, kind, bad, |_| {});
            assert_refused(&app, cx, "valid tag name");
        }
    }
    assert_eq!(repo.git(&["tag"]), "");
    act(&app, cx, |app| {
        let index = app.repo.commits.iter().position(|commit| commit.id == first).unwrap();
        app.select_commit(index);
        app.dialog("Create tag at commit", "v1");
        app.confirm_dialog();
    });
    assert_ok(&app, cx);
    confirm(&app, cx, "Create tag", "v2", |dialog| dialog.extra = "  Second release  ".into());
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["for-each-ref", "--format=%(objecttype) %(contents:subject)", "refs/tags/v2"]), "tag Second release");
    assert_eq!(repo.git(&["rev-parse", "refs/tags/v1", "refs/tags/v2^{commit}"]), format!("{first}\n{second}"));

    confirm(&app, cx, "Checkout tag", "v1", |_| {});
    assert_ok(&app, cx);
    assert_eq!((head(&repo), branch(&repo)), (first.clone(), String::new()));
    app.read_with(cx, |app, _| assert!(app.is_detached_head()));
    // Undo goes back to the branch, and redo leaves it again.
    act(&app, cx, App::perform_undo);
    assert_ok(&app, cx);
    assert_eq!((head(&repo), branch(&repo)), (second, "main".into()));
    act(&app, cx, App::perform_redo);
    assert_ok(&app, cx);
    assert_eq!((head(&repo), branch(&repo)), (first, String::new()));
}

#[test]
fn undoing_a_checkout_refuses_when_the_branch_moved() {
    let (repo, first) = started();
    repo.git(&["branch", "topic"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, App::perform_undo);
    app.read_with(cx, |app, _| assert_eq!(app.notice, "Nothing to undo"));
    confirm(&app, cx, "Checkout branch", "topic", |_| {});
    assert_ok(&app, cx);
    assert_eq!(branch(&repo), "topic");
    let elsewhere = repo.git(&["commit-tree", "-p", &first, "-m", "x", "HEAD^{tree}"]);
    repo.git(&["branch", "-f", "main", &elsewhere]);
    act(&app, cx, App::perform_undo);
    assert_refused(&app, cx, "Branch main moved");
    assert_eq!(branch(&repo), "topic");
    repo.git(&["branch", "-f", "main", &first]);
    act(&app, cx, App::perform_undo);
    assert_ok(&app, cx);
    assert_eq!(branch(&repo), "main");
    // Something was committed outside the app, so redo no longer fits.
    commit_file(&repo.root, "b.txt", "b\n", "outside");
    let tip = head(&repo);
    act(&app, cx, App::perform_redo);
    assert_refused(&app, cx, "changed outside");
    assert_eq!((head(&repo), branch(&repo)), (tip, "main".into()));
}

#[test]
fn undo_keeps_the_last_thirty_actions() {
    let (repo, _) = started();
    repo.git(&["branch", "topic"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Checkout branch", "topic", |_| {});
    act(&app, cx, |app| {
        let entry = app.undo_stack[0].clone();
        app.undo_stack = vec![entry; 30];
        app.undo_stack[0].label = "oldest".into();
    });
    confirm(&app, cx, "Checkout branch", "main", |_| {});
    app.read_with(cx, |app, _| {
        assert_eq!(app.undo_stack.len(), 30);
        assert!(app.undo_stack.iter().all(|entry| entry.label != "oldest"));
    });
    act(&app, cx, App::perform_undo);
    assert_ok(&app, cx);
    assert_eq!(branch(&repo), "topic");
}

#[test]
fn remote_branches_check_out_with_their_upstream() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    repo.git(&["push", "origin", "main:refs/heads/team/login"]);
    let theirs = push_from_elsewhere(&bare, "b.txt");
    repo.git(&["fetch", "origin"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Checkout remote branch", "origin/team/login", |_| {});
    assert_ok(&app, cx);
    assert_eq!(branch(&repo), "team/login");
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "@{upstream}"]), "origin/team/login");
    // The local branch exists now, so it is only switched to and keeps its commits.
    let mine = commit_file(&repo.root, "mine.txt", "mine\n", "mine");
    confirm(&app, cx, "Checkout remote branch", "origin/main", |_| {});
    assert_ok(&app, cx);
    assert_eq!(branch(&repo), "main");
    assert_ne!(head(&repo), theirs, "checking out does not pull");
    confirm(&app, cx, "Checkout remote branch", "origin/team/login", |_| {});
    assert_ok(&app, cx);
    assert_eq!((head(&repo), branch(&repo)), (mine, "team/login".into()));
    // A local branch that follows something else is not taken over.
    repo.git(&["branch", "--unset-upstream", "main"]);
    confirm(&app, cx, "Checkout remote branch", "origin/main", |_| {});
    assert_refused(&app, cx, "already exists");
    confirm(&app, cx, "Checkout remote branch", "gone/main", |_| {});
    app.read_with(cx, |app, _| assert!(app.error));
    assert_eq!(branch(&repo), "team/login");
    // Remote branches also merge and rebase by name.
    for kind in ["Merge branch", "Rebase onto branch"] {
        confirm(&app, cx, kind, "origin/main", |_| {});
        assert_ok(&app, cx);
        repo.git(&["merge-base", "--is-ancestor", &theirs, "HEAD"]);
    }
}

#[test]
fn stashes_come_back_with_what_was_staged() {
    let (repo, first) = started();
    let stash = |repo: &Fixture| {
        repo.write("a.txt", "staged\n");
        repo.git(&["add", "a.txt"]);
        repo.write("a.txt", "staged\nand more\n");
        repo.git(&["stash", "push", "-m", "both"]);
    };
    stash(&repo);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Apply stash", "stash@{0}", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(repo.read("a.txt"), "staged\nand more\n");
    repo.git(&["checkout", "--", "."]);
    confirm(&app, cx, "Pop stash", "stash@{0}", |dialog| dialog.restore_stash_index = true);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["show", ":a.txt"]), "staged");
    assert_eq!(repo.read("a.txt"), "staged\nand more\n");
    assert_eq!(repo.git(&["stash", "list"]), "");

    repo.git(&["reset", "--hard"]);
    stash(&repo);
    commit_file(&repo.root, "a.txt", "other\n", "two");
    refresh(&app, cx);
    for name in ["-b", "main"] {
        confirm(&app, cx, "Create branch from stash", name, |dialog| dialog.extra = "stash@{0}".into());
        app.read_with(cx, |app, _| assert!(app.error));
        assert_eq!((branch(&repo).as_str(), repo.git(&["stash", "list"]).lines().count()), ("main", 1));
    }
    confirm(&app, cx, "Create branch from stash", "rescued", |dialog| dialog.extra = "stash@{0}".into());
    assert_ok(&app, cx);
    assert_eq!((head(&repo), branch(&repo)), (first, "rescued".into()));
    assert_eq!(repo.git(&["show", ":a.txt"]), "staged");
    assert_eq!(repo.read("a.txt"), "staged\nand more\n");

    repo.git(&["reset", "--hard"]);
    stash(&repo);
    refresh(&app, cx);
    for bad in ["", "--all"] {
        confirm(&app, cx, "Drop stash", bad, |_| {});
        app.read_with(cx, |app, _| assert!(app.error));
        assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1);
    }
    confirm(&app, cx, "Drop stash", "stash@{0}", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["stash", "list"]), "");
}

#[test]
fn a_revert_can_wait_for_its_commit() {
    let (repo, first) = started();
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Revert commit", &second, |dialog| dialog.no_commit = true);
    assert_ok(&app, cx);
    assert_eq!(head(&repo), second);
    assert_eq!(repo.git(&["show", ":a.txt"]), "one");
    assert_eq!(repo.read("a.txt"), "one\n");
    app.read_with(cx, |app, _| assert!(app.undo_stack.is_empty()));
    act(&app, cx, |app| {
        app.summary = "Back to one".into();
        app.commit_no_gpg_sign = true;
        app.commit_signoff = true;
        app.commit();
    });
    assert_ok(&app, cx);
    assert!(repo.git(&["log", "-1", "--format=%B"]).contains("Signed-off-by: "));
    assert_eq!(repo.git(&["rev-parse", "HEAD^{tree}"]), repo.git(&["rev-parse", &format!("{first}^{{tree}}")]));
}

#[test]
fn missing_hooks_are_pointed_out_once() {
    let (repo, first) = started();
    repo.write("lefthook.yml", "pre-commit:\n  commands: {}\n");
    repo.git(&["add", "."]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.summary = "two".into();
        app.commit();
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Commit without Git hooks");
        assert!(app.task.is_none());
        app.dialog = None;
        app.commit();
        assert!(app.dialog.is_some(), "cancelling does not count as an answer");
    });
    assert_eq!(head(&repo), first);
    act(&app, cx, App::confirm_dialog);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "two");
    repo.write("a.txt", "three\n");
    repo.git(&["add", "."]);
    refresh(&app, cx);
    act(&app, cx, |app| {
        app.summary = "three".into();
        app.commit();
        assert!(app.dialog.is_none());
    });
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "three");
}

#[test]
fn a_repository_without_commits_can_stage_and_unstage() {
    let repo = Fixture::new();
    std::fs::create_dir(repo.dir.path().join("dir")).unwrap();
    for (name, text) in [("a.txt", "a\n"), ("[b].txt", "b\n"), ("b.txt", "b\n"), ("dir/c.txt", "c\n")] {
        repo.write(name, text);
    }
    repo.git(&["add", "."]);
    // The file changed again after it was staged.
    repo.write("a.txt", "a\nmore\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.push_branch("main", false);
        assert!(app.error && app.notice.contains("Make a commit"));
        app.push_branch_to_target("main", "origin", "main", false);
        assert!(app.error && app.task.is_none());
    });
    let staged = || repo.git(&["ls-files"]);
    act(&app, cx, |app| app.action("Unstage file", &["restore", "--staged", "--", "[b].txt"]));
    assert_ok(&app, cx);
    assert_eq!(staged(), "a.txt\nb.txt\ndir/c.txt");
    act(&app, cx, |app| app.action("Unstage file", &["restore", "--staged", "--", "a.txt"]));
    assert_ok(&app, cx);
    assert_eq!(staged(), "b.txt\ndir/c.txt");
    act(&app, cx, |app| app.action("Unstage folder", &["restore", "--staged", "--", "dir"]));
    assert_ok(&app, cx);
    assert_eq!(staged(), "b.txt");
    repo.git(&["add", "."]);
    repo.write("b.txt", "b\nmore\n");
    act(&app, cx, |app| app.action("Unstage all", &["restore", "--staged", "--", "."]));
    assert_ok(&app, cx);
    assert_eq!(staged(), "");
    assert_eq!((repo.read("a.txt"), repo.read("b.txt")), ("a\nmore\n".into(), "b\nmore\n".into()));
}

#[test]
fn submodules_are_added_and_follow_checkouts() {
    let (source, _) = started();
    let (_bare, url) = served(&source);
    let (repo, _) = started();
    repo.git(&["config", "credential.helper", ""]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (address, path) in [("--upload-pack=x", "sub"), (url.as_str(), "-f")] {
        confirm(&app, cx, "Add submodule", address, |dialog| dialog.extra = path.into());
        assert_refused(&app, cx, "cannot start with '-'");
    }
    confirm(&app, cx, "Add submodule", &url, |dialog| dialog.extra = " my sub ".into());
    assert_ok(&app, cx);
    assert_eq!(repo.read("my sub/a.txt"), "one\n");
    app.read_with(cx, |app, _| assert_eq!(app.repo.submodules, ["my sub"]));
    repo.git(&["commit", "-m", "Add sub"]);

    // Another branch uses a newer commit of the submodule.
    let inside = repo.dir.path().join("my sub");
    let inside = inside.to_str().unwrap();
    let old = git::head_sha(inside).unwrap();
    repo.git(&["switch", "-c", "newer"]);
    git::run(inside, &["config", "user.name", "T"]).unwrap();
    git::run(inside, &["config", "user.email", "t@example.com"]).unwrap();
    let new = commit_file(inside, "a.txt", "two\n", "two");
    repo.git(&["commit", "-am", "Newer sub"]);
    refresh(&app, cx);
    confirm(&app, cx, "Checkout branch", "main", |_| {});
    // The update starts by itself once the checkout is done.
    finish_task(&app, cx);
    assert_ok(&app, cx);
    assert_eq!(git::head_sha(inside).unwrap(), old);
    act(&app, cx, |app| app.session.preferences.auto_update_submodules = false);
    confirm(&app, cx, "Checkout branch", "newer", |_| {});
    finish_task(&app, cx);
    assert_eq!(git::head_sha(inside).unwrap(), old, "the setting is off");
    confirm(&app, cx, "Update submodule", "my sub", |_| {});
    assert_ok(&app, cx);
    assert_eq!(git::head_sha(inside).unwrap(), new);
}

#[test]
fn clones_can_be_shallow_sparse_or_start_on_a_branch() {
    let (source, _) = started();
    source.git(&["switch", "-c", "dev"]);
    commit_file(&source.root, "dir/b.txt", "b\n", "two");
    source.git(&["switch", "main"]);
    let url = format!("file://{}", source.root);
    let cx = &mut TestAppContext::single();
    let app = source.open(cx);
    confirm(&app, cx, "Clone repository", "  ", |_| {});
    assert_refused(&app, cx, "Enter a repository URL");
    let parent = tempfile::tempdir().unwrap();
    let dest = parent.path().canonicalize().unwrap().join("a copy");
    confirm(&app, cx, "Clone repository", &url, |dialog| {
        dialog.extra = dest.to_str().unwrap().into();
        dialog.clone_branch = Some(" dev ".into());
        dialog.shallow_clone = true;
        dialog.sparse_checkout = true;
    });
    assert_ok(&app, cx);
    let copy = dest.to_str().unwrap();
    let git = |args: &[&str]| git::run(copy, args).unwrap().trim().to_string();
    assert_eq!(git(&["branch", "--show-current"]), "dev");
    assert_eq!(git(&["rev-parse", "--is-shallow-repository"]), "true");
    assert_eq!(git(&["rev-list", "--count", "HEAD"]), "1");
    assert!(dest.join("a.txt").exists() && !dest.join("dir").exists());
    app.read_with(cx, |app, _| assert_eq!(app.repo.root, copy));
}

#[test]
fn a_plain_folder_becomes_a_repository() {
    let (repo, _) = started();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (name, expected) in [("trunk", "trunk"), ("-x", "")] {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("notes.txt"), "keep\n").unwrap();
        let path = folder.path().canonicalize().unwrap().to_str().unwrap().to_string();
        act(&app, cx, |app| app.session.preferences.default_branch_name = name.into());
        confirm(&app, cx, "Initialize existing folder", "?", |dialog| dialog.extra = path.clone());
        assert_ok(&app, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.repo.root, path);
            assert!(!app.repo.has_head && app.repo.files.iter().any(|file| file.path == "notes.txt"));
        });
        let current = git::current_branch(&path).unwrap();
        assert!(!current.starts_with('-') && (expected.is_empty() || current == expected), "{current}");
    }
}

#[test]
fn an_upstream_is_chosen_for_each_kind_of_push_and_pull() {
    let (repo, first) = started();
    let bare = add_origin(&repo);
    let theirs = push_from_elsewhere(&bare, "b.txt");
    repo.git(&["branch", "--unset-upstream"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let choose = |app: &Ui, cx: &mut TestAppContext, intent: UpstreamPromptIntent, name: &str| {
        act(app, cx, |app| {
            app.open_set_upstream_prompt("main", intent);
            app.upstream_branch_input = name.into();
            app.submit_toolbar_prompt();
            assert!(app.toolbar_prompt.is_none() && app.editing.is_none());
        });
    };
    let upstream = || git::branch_upstream(&repo.root, "main");
    choose(&app, cx, UpstreamPromptIntent::SetUpstreamOnly, "missing");
    app.read_with(cx, |app, _| assert!(app.error));
    assert_eq!(upstream(), None);
    choose(&app, cx, UpstreamPromptIntent::SetUpstreamOnly, "");
    assert_ok(&app, cx);
    assert_eq!(upstream(), Some(("origin".into(), "main".into())));
    assert_eq!(head(&repo), first);

    // A fast-forward pull refuses when both sides have commits.
    repo.git(&["branch", "--unset-upstream"]);
    let mine = commit_file(&repo.root, "mine.txt", "mine\n", "mine");
    choose(&app, cx, UpstreamPromptIntent::Pull(PullMode::PullFfOnly), "main");
    app.read_with(cx, |app, _| assert!(app.error));
    assert_eq!(head(&repo), mine);
    repo.git(&["reset", "--hard", &first]);
    choose(&app, cx, UpstreamPromptIntent::Pull(PullMode::PullFfOnly), "main");
    assert_ok(&app, cx);
    assert_eq!(head(&repo), theirs);

    // The first force push to a new name works, and one over unseen work does not.
    choose(&app, cx, UpstreamPromptIntent::ForcePush, "backup");
    act(&app, cx, |app| if app.dialog.is_some() { app.confirm_dialog() });
    assert_ok(&app, cx);
    assert_eq!(remote_tip(&bare, "refs/heads/backup"), Some(theirs));
    assert_eq!(upstream(), Some(("origin".into(), "backup".into())));

    repo.git(&["switch", "--detach"]);
    refresh(&app, cx);
    act(&app, cx, |app| {
        for (intent, why) in [
            (UpstreamPromptIntent::Push, "before pushing"),
            (UpstreamPromptIntent::Pull(PullMode::PullMerge), "before pulling"),
            (UpstreamPromptIntent::SetUpstreamOnly, "before setting an upstream"),
        ] {
            app.open_set_upstream_prompt(&app.repo.branch.clone(), intent);
            assert!(app.error && app.notice.contains(why) && app.toolbar_prompt.is_none());
        }
    });
}

#[test]
fn work_typed_while_a_clone_runs_is_kept() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    let parent = tempfile::tempdir().unwrap();
    let dest = parent.path().canonicalize().unwrap().join("copy");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.dialog("Clone repository", bare.path().to_str().unwrap());
        app.dialog.as_mut().unwrap().extra = dest.to_str().unwrap().into();
        app.confirm_dialog();
        app.open_file_editor("a.txt".into());
        let editor = app.file_editor.as_mut().unwrap();
        editor.text.push_str("draft\n");
        editor.dirty = true;
    });
    app.read_with(cx, |app, _| {
        assert_eq!(app.repo.root, repo.root);
        assert_eq!(app.session.active, repo.root);
        assert!(app.file_editor.as_ref().unwrap().text.ends_with("draft\n"));
    });
    assert!(dest.join("a.txt").exists());
}
