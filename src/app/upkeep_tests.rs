//! Automatic fetching, the command palette's Git commands, and cleaning up branches.

use super::mouse_tests::{bounds, click, with_origin};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::panels::PaletteEntry;
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn wait(win: Win, cx: &mut TestAppContext, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !with(win, cx, |app| done(app)) {
        cx.background_executor.advance_clock(Duration::from_millis(45));
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Someone else pushes a commit to `main` on the server.
fn push_from_elsewhere(bare: &tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let clone = dir.path().join("clone").to_string_lossy().into_owned();
    git::run(&dir.path().to_string_lossy(), &["clone", &bare.path().to_string_lossy(), &clone]).unwrap();
    git::run(&clone, &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "--allow-empty", "-m", "theirs"]).unwrap();
    git::run(&clone, &["push"]).unwrap();
}

fn auto_fetch(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| {
        app.session.preferences.auto_fetch_minutes = 10;
        app.auto_fetch_now();
        app.poll_auto_fetch();
    });
}

#[test]
fn an_automatic_fetch_shows_new_commits_without_interrupting() {
    let (repo, bare) = with_origin();
    push_from_elsewhere(&bare);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.auto_fetch_now();
        app.poll_auto_fetch();
        assert!(!app.auto_fetch_running(), "it is off");
        app.dialog("Create branch", "");
        app.notice = "Something else".into();
    });
    auto_fetch(win, cx);
    with(win, cx, |app| assert!(app.auto_fetch_running() && app.fetch.is_none() && app.task.is_none()));
    wait(win, cx, "the new commit", |app| app.repo.commits.iter().any(|commit| commit.subject == "theirs"));
    with(win, cx, |app| {
        assert!(app.toasts.is_empty() && app.dialog.is_some() && app.notice == "Something else");
        assert_eq!(app.repo.ahead_behind.get("main"), Some(&(0, 1)));
        // It is not due again, even if asked: the repository was just fetched.
        app.auto_fetch_now();
        app.poll_auto_fetch();
    });
    push_from_elsewhere(&bare);
    wait(win, cx, "the check", |app| !app.auto_fetch_running());
    assert_eq!(repo.git(&["rev-list", "--count", "main..origin/main"]), "1");
}

#[test]
fn an_automatic_fetch_gives_way_to_the_user() {
    let (repo, bare) = with_origin();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.git(&["config", "remote.origin.uploadpack", "sleep 60; false"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    auto_fetch(win, cx);
    std::thread::sleep(Duration::from_millis(500));
    with(win, cx, |app| {
        assert!(app.auto_fetch_running());
        let started = std::time::Instant::now();
        app.push_current_branch();
        assert!(started.elapsed() < Duration::from_secs(2), "the wait is short");
        assert!(!app.auto_fetch_running() && app.task.is_some());
    });
    settle(win, cx);
    with(win, cx, |app| assert!(!app.error, "{}", app.notice));
    let pushed = git::run(&bare.path().to_string_lossy(), &["rev-parse", "main"]).unwrap();
    assert_eq!(pushed.trim(), repo.git(&["rev-parse", "HEAD"]));

    // Local work does not stop it, and turning it off does.
    auto_fetch(win, cx);
    with(win, cx, |app| app.action("Create branch", &["branch", "side"]));
    settle(win, cx);
    with(win, cx, |app| {
        assert!(app.auto_fetch_running() && !app.error);
        app.stop_auto_fetch();
        assert!(!app.auto_fetch_running());
    });
}

#[test]
fn a_failing_automatic_fetch_stays_quiet_unless_access_is_refused() {
    let (repo, _bare) = with_origin();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    repo.git(&["config", "remote.origin.uploadpack", "echo 'Could not resolve host' >&2; false"]);
    auto_fetch(win, cx);
    wait(win, cx, "the failure", |app| !app.auto_fetch_running());
    with(win, cx, |app| assert!(app.toasts.is_empty() && !app.error));
    repo.git(&["config", "remote.origin.uploadpack", "echo 'Permission denied (publickey).' >&2; false"]);
    for shown in [1, 0] {
        auto_fetch(win, cx);
        wait(win, cx, "the refusal", |app| !app.auto_fetch_running());
        with(win, cx, |app| {
            assert_eq!(app.toasts.len(), shown, "it is said once");
            assert!(!app.error && app.dialog.is_none());
            app.toasts.clear();
            app.poll_auto_fetch();
            assert!(!app.auto_fetch_running(), "it waits before trying again");
        });
    }
}

#[test]
fn the_fetch_interval_is_a_setting() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.open_preferences();
        app.prefs_section = "General";
    });
    cx.simulate_window_resize(win.into(), size(px(1400.), px(2400.)));
    cx.run_until_parked();
    for minutes in [30, 0] {
        click(win, cx, &format!("pref-auto-fetch-{minutes}"));
        with(win, cx, |app| assert_eq!(app.session.preferences.auto_fetch_minutes, minutes));
    }
}

/// `main` with branches in every state. Their work on the server is deleted where `gone`.
fn with_finished_branches() -> (Fixture, tempfile::TempDir) {
    let (repo, bare) = with_origin();
    let branch = |name: &str, file: &str| {
        repo.git(&["switch", "-c", name, "main"]);
        commit_file(&repo.root, file, "1\n", &format!("{name} 1"));
        commit_file(&repo.root, file, "2\n", &format!("{name} 2"));
        repo.git(&["push", "-u", "origin", name]);
        repo.git(&["switch", "main"]);
    };
    branch("gone-merged", "m.txt");
    branch("gone-squashed", "s.txt");
    branch("gone-unmerged", "u.txt");
    branch("live-merged", "l.txt");
    branch("in-use", "i.txt");
    branch("working", "w.txt");
    for name in ["gone-merged", "live-merged", "in-use"] {
        repo.git(&["merge", "--no-ff", "--no-edit", name]);
    }
    repo.git(&["merge", "--squash", "gone-squashed"]);
    repo.git(&["commit", "-m", "squashed"]);
    commit_file(&repo.root, "later.txt", "later\n", "main moves on");
    repo.git(&["push"]);
    for name in ["gone-merged", "gone-squashed", "gone-unmerged", "in-use"] {
        git::run(&bare.path().to_string_lossy(), &["branch", "-D", name]).unwrap();
    }
    (repo, bare)
}

fn listed(win: Win, cx: &mut TestAppContext) {
    settle(win, cx);
    wait(win, cx, "the list", |app| app.branch_cleanup.as_ref().is_some_and(|cleanup| !cleanup.is_checking()));
}

#[test]
fn finished_branches_are_listed_and_deleted() {
    let (repo, _bare) = with_finished_branches();
    let dir = tempfile::tempdir().unwrap();
    repo.git(&["worktree", "add", &dir.path().join("tree").to_string_lossy(), "in-use"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.ref_menu = Some(RefContextMenu { kind: "Local section actions", value: "LOCAL".into(), x: 300., y: 60. });
    });
    cx.run_until_parked();
    click(win, cx, "menu:Clean up branches");
    listed(win, cx);
    // Until a fetch prunes them, no branch is known to be gone.
    with(win, cx, |app| assert!(app.branch_cleanup.as_ref().unwrap().selected.is_empty()));
    click(win, cx, "cleanup-refresh");
    listed(win, cx);
    with(win, cx, |app| {
        let cleanup = app.branch_cleanup.as_ref().unwrap();
        let found = cleanup.found.as_ref().unwrap();
        assert_eq!(found.base, "origin/main");
        let mut rows: Vec<_> = found.branches.iter().map(|b| (b.name.as_str(), b.gone, b.unique, b.included)).collect();
        rows.sort();
        assert_eq!(
            rows,
            [
                ("gone-merged", true, 0, false),
                ("gone-squashed", true, 2, true),
                ("gone-unmerged", true, 2, false),
                ("live-merged", false, 0, false),
            ],
            "not main, topic, working, or the branch of a worktree"
        );
        let mut selected: Vec<_> = cleanup.selected.iter().map(String::as_str).collect();
        selected.sort();
        assert_eq!(selected, ["gone-merged", "gone-squashed"], "only what is certainly over");
    });
    assert!(bounds(win, cx, "cleanup-warning").is_none());
    let row = with(win, cx, |app| {
        let found = app.branch_cleanup.as_ref().unwrap().found.as_ref().unwrap();
        found.branches.iter().position(|branch| branch.name == "gone-unmerged").unwrap()
    });
    click(win, cx, &format!("cleanup-branch-{row}"));
    assert!(bounds(win, cx, "cleanup-warning").is_some(), "commits would be lost");
    click(win, cx, &format!("cleanup-branch-{row}"));
    click(win, cx, "cleanup-delete");
    with(win, cx, |app| {
        assert!(app.branch_cleanup.is_none() && !app.error, "{}", app.notice);
        assert!(app.toasts.iter().any(|toast| toast.title == "Deleted 2 branches"));
        assert_eq!(app.repo.branches, ["gone-unmerged", "in-use", "live-merged", "main", "topic", "working"]);
    });
}

#[test]
fn a_branch_that_changed_after_the_check_is_kept() {
    let (repo, _bare) = with_finished_branches();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_branch_cleanup);
    listed(win, cx);
    click(win, cx, "cleanup-select-safe");
    repo.git(&["branch", "-f", "live-merged", "gone-unmerged"]);
    click(win, cx, "cleanup-delete");
    with(win, cx, |app| {
        assert!(app.error && app.notice.contains("live-merged has changed"), "{}", app.notice);
        assert!(app.branch_cleanup.is_some());
    });
    assert_eq!(repo.git(&["branch", "--format=%(refname:short)"]).lines().count(), 8);
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(app.branch_cleanup.is_none()));
}

#[test]
fn reverted_work_is_not_called_finished() {
    let (repo, _bare) = with_origin();
    repo.git(&["merge", "--squash", "topic"]);
    repo.git(&["commit", "-m", "squashed"]);
    assert_eq!(git::finished_branches(&repo.root, "none", "main", |_, _| true).unwrap().branches.len(), 1);
    repo.git(&["revert", "--no-edit", "HEAD"]);
    assert!(git::finished_branches(&repo.root, "none", "main", |_, _| true).unwrap().branches.is_empty());
}

/// Types into the palette and runs its first entry.
fn palette(win: Win, cx: &mut TestAppContext, query: &str) {
    with(win, cx, |app| {
        if !app.palette_open {
            app.toggle_command_palette();
        }
    });
    type_text(win, cx, query);
    keys(win, cx, "enter");
    if with(win, cx, |app| app.task.is_some()) {
        settle(win, cx);
    }
}

#[test]
fn the_palette_stages_commits_amends_and_undoes() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let offered = |cx: &mut TestAppContext, name: &str| {
        with(win, cx, |app| {
            app.palette_query.clear();
            app.palette_items().iter().any(|entry| matches!(entry, PaletteEntry::Action(shown, _) if *shown == name))
        })
    };
    assert!(!offered(cx, "Commit Staged Changes") && !offered(cx, "Abort Operation…"));
    repo.write("a.txt", "two\n");
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    settle(win, cx);
    palette(win, cx, "stage all");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
    palette(win, cx, "unstage all");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    palette(win, cx, "stage all");
    // Without a message it goes to the message box.
    palette(win, cx, "commit staged");
    with(win, cx, |app| assert!(app.editing == Some(Field::Summary) && !app.palette_open));
    type_text(win, cx, "From the palette");
    palette(win, cx, "commit staged");
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "From the palette");
    palette(win, cx, "amend");
    with(win, cx, |app| assert!(app.draft_before_amend.is_some() && app.summary == "From the palette"));
    palette(win, cx, "stop amending");
    palette(win, cx, "undo last");
    assert_ne!(repo.git(&["show", "-s", "--format=%s"]), "From the palette");
}

#[test]
fn the_palette_merges_rebases_and_opens_branches_and_worktrees() {
    let (repo, _bare) = with_origin();
    commit_file(&repo.root, "main.txt", "main\n", "main work");
    repo.git(&["push", "origin", "topic:elsewhere"]);
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().canonicalize().unwrap().join("side-tree").to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-b", "side", &tree]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);

    palette(win, cx, "rebase current");
    with(win, cx, |app| assert!(app.palette_open && app.palette_query == "rebase "));
    palette(win, cx, "topic");
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), repo.git(&["rev-parse", "topic"]));

    palette(win, cx, "undo last");
    palette(win, cx, "merge branch");
    palette(win, cx, "topic");
    with(win, cx, |app| {
        let dialog = app.dialog.as_ref().expect("a merge is confirmed");
        assert_eq!((dialog.kind.as_str(), dialog.value.as_str()), ("Merge branch", "topic"));
        app.confirm_dialog();
    });
    settle(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD^2"]), repo.git(&["rev-parse", "topic"]));

    palette(win, cx, "origin/elsewhere");
    settle(win, cx);
    assert_eq!(repo.git(&["branch", "--show-current"]), "elsewhere");
    palette(win, cx, "side-tree");
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, tree));
}

#[test]
fn other_repositories_are_read_in_the_background() {
    let (here, other) = (started(), started());
    other.write("a.txt", "changed\n");
    let missing = here.dir.path().join("gone").to_string_lossy().into_owned();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&here.root]);
    let paths = vec![other.root.clone(), missing.clone()];
    with(win, cx, |app| {
        app.check_repo_summaries(paths.clone());
        app.check_repo_summaries(paths);
        assert!(app.is_checking_summary(&other.root) && !app.repo_summaries.contains_key(&other.root));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while with(win, cx, |app| app.is_checking_summary(&missing)) {
        cx.background_executor.advance_clock(Duration::from_millis(45));
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    with(win, cx, |app| {
        assert_eq!(app.repo_summaries[&other.root].wip_count, 1);
        assert!(!app.repo_summaries.contains_key(&missing));
    });
}

#[test]
fn a_shorter_interval_applies_at_once() {
    let (repo, _bare) = with_origin();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.session.preferences.auto_fetch_minutes = 60;
        app.auto_fetch_due_in(Duration::from_secs(3600));
        app.session.preferences.auto_fetch_minutes = 5;
        app.auto_fetch_setting_changed();
        app.poll_auto_fetch();
        assert!(app.auto_fetch_wait().is_some_and(|wait| wait <= Duration::from_secs(5)));
    });
}
