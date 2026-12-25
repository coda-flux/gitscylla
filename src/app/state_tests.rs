//! Drives the real `App` state against temporary repositories.
//! Detached windows never write the session file, so user settings stay untouched.

use crate::*;
use git::ops_tests::{commit_file, init_repo};
use gpui::TestAppContext;

pub(super) struct Fixture {
    pub(super) dir: tempfile::TempDir,
    pub(super) root: String,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap();
        init_repo(&dir);
        Self { root: real.to_str().unwrap().into(), dir }
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        git::run(&self.root, args).unwrap().trim().to_string()
    }

    pub(super) fn write(&self, path: &str, text: &str) {
        std::fs::write(self.dir.path().join(path), text).unwrap();
    }

    pub(super) fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(path)).unwrap()
    }

    pub(super) fn open(&self, cx: &mut TestAppContext) -> gpui::Entity<App> {
        let session = Session {
            active: self.root.clone(),
            open_tabs: vec![self.root.clone()],
            ..Session::default()
        };
        let app = cx.update(|cx| cx.new(|cx| App::from_session(cx, session, None, None, true)));
        finish_task(&app, cx);
        app.read_with(cx, |app, _| assert_eq!(app.repo.root, self.root, "{}", app.notice));
        app
    }
}

/// Runs the same polling the window timer does until `done` holds.
fn wait_until(app: &gpui::Entity<App>, cx: &mut TestAppContext, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let finished = app.update(cx, |app, _| {
            if app.task.is_some() || app.fetch.is_some() {
                app.poll();
            }
            app.poll_commit_signature();
            app.poll_branch_filters();
            app.poll_bg_sync();
            done(app)
        });
        if finished {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits for the running task only, so nothing else has been checked yet.
pub(super) fn finish_task(app: &gpui::Entity<App>, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while app.update(cx, |app, _| {
        app.poll();
        app.task.is_some() || app.fetch.is_some()
    }) {
        assert!(std::time::Instant::now() < deadline, "task did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn refresh(app: &gpui::Entity<App>, cx: &mut TestAppContext) {
    app.update(cx, |app, _| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    finish_task(app, cx);
}

#[test]
fn change_made_right_after_opening_is_shown() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.read_with(cx, |app, _| {
        assert!(app.last_repo_fingerprint.is_none(), "the first check must not have run yet");
        assert!(app.repo.files.is_empty());
    });
    repo.write("new.txt", "new\n");
    wait_until(&app, cx, "the new file", |app| app.repo.files.iter().any(|f| f.path == "new.txt"));
}

#[test]
fn second_edit_right_after_refresh_updates_the_open_diff() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "first edit\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| app.select_file("a.txt".into(), false));
    refresh(&app, cx);
    app.read_with(cx, |app, _| assert!(app.diff.contains("first edit"), "{}", app.diff));
    // The file was already modified, so only its size and time reveal this.
    repo.write("a.txt", "second, longer edit\n");
    wait_until(&app, cx, "the second edit", |app| app.diff.contains("second, longer edit"));
}

#[test]
fn branch_filters_follow_new_commits_and_deleted_branches() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    for branch in ["solo", "hidden"] {
        repo.git(&["switch", "-c", branch, "main"]);
        commit_file(&repo.root, &format!("{branch}.txt"), "1\n", branch);
    }
    repo.git(&["switch", "main"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.solo_branch("solo", false);
        app.toggle_pin_branch("solo", false);
        app.toggle_hide_branch("hidden", false);
    });

    let mut tips = Vec::new();
    for branch in ["solo", "hidden"] {
        repo.git(&["switch", branch]);
        tips.push(commit_file(&repo.root, &format!("{branch}.txt"), "2\n", "more"));
    }
    repo.git(&["switch", "main"]);
    let (solo, hidden) = (tips[0].clone(), tips[1].clone());
    refresh(&app, cx);
    wait_until(&app, cx, "updated filters", |app| app.branch_filter_rx.is_none());
    app.read_with(cx, |app, _| {
        assert!(app.solo_branch.as_ref().unwrap().1.contains(&solo));
        assert_eq!(app.pinned_branch.as_ref().unwrap().1, solo);
        assert!(app.hidden_branches["hidden"].contains(&hidden));
        assert!(!app.hidden_branches["hidden"].contains(&solo));
    });

    repo.git(&["branch", "-D", "solo", "hidden"]);
    refresh(&app, cx);
    wait_until(&app, cx, "removed filters", |app| app.branch_filter_rx.is_none());
    app.read_with(cx, |app, _| {
        assert!(app.solo_branch.is_none());
        assert!(app.pinned_branch.is_none());
        assert!(app.hidden_branches.is_empty());
    });
}

#[test]
fn filter_turned_off_during_an_update_stays_off() {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.git(&["branch", "topic"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.solo_branch("topic", false);
        app.toggle_hide_branch("topic", false);
        app.refresh_branch_filters();
        assert!(app.branch_filter_rx.is_some());
        app.solo_branch("topic", false);
        app.toggle_hide_branch("topic", false);
    });
    wait_until(&app, cx, "the update", |app| app.branch_filter_rx.is_none());
    app.read_with(cx, |app, _| {
        assert!(app.solo_branch.is_none());
        assert!(app.hidden_branches.is_empty());
    });
}

#[cfg(unix)]
#[test]
fn selected_commit_gets_its_own_signature() {
    let repo = Fixture::new();
    let tools = tempfile::tempdir().unwrap();
    git::ops_tests::use_fake_gpg(&repo.root, tools.path());
    let unsigned = commit_file(&repo.root, "a.txt", "one\n", "unsigned");
    repo.git(&["commit", "--allow-empty", "-S", "-m", "signed"]);
    let signed = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (id, status, signer) in [(signed, "G", "Test Signer"), (unsigned, "N", "")] {
        app.update(cx, |app, _| {
            let index = app.repo.commits.iter().position(|commit| commit.id == id).unwrap();
            app.select_commit(index);
        });
        let expected = (id, status.to_string(), signer.to_string());
        wait_until(&app, cx, "the signature", |app| app.commit_signature.as_ref() == Some(&expected));
    }
}

#[test]
fn undo_and_redo_reset_hard_move_files_with_the_branch() {
    let repo = Fixture::new();
    let first = commit_file(&repo.root, "a.txt", "one\n", "one");
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.start("Reset Hard", app.repo.root.clone(), vec!["reset".into(), "--hard".into(), first.clone()], true);
    });
    finish_task(&app, cx);
    assert_eq!(repo.read("a.txt"), "one\n");

    for (redo, head, text) in [(false, &second, "two\n"), (true, &first, "one\n")] {
        app.update(cx, |app, _| app.move_history(redo));
        finish_task(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(!app.error, "{}", app.notice);
            assert!(app.repo.files.is_empty(), "undo must not leave reversed edits");
        });
        assert_eq!(&repo.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(repo.read("a.txt"), text);
    }
}

#[test]
fn undo_never_overwrites_an_ignored_file() {
    let repo = Fixture::new();
    let tracked = commit_file(&repo.root, "local.cfg", "committed\n", "track");
    repo.git(&["rm", "local.cfg"]);
    let ignored = commit_file(&repo.root, ".gitignore", "local.cfg\n", "ignore");
    repo.git(&["reset", "--hard", &tracked]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.start("Reset Hard", app.repo.root.clone(), vec!["reset".into(), "--hard".into(), ignored.clone()], true);
    });
    finish_task(&app, cx);
    repo.write("local.cfg", "secret\n");

    app.update(cx, |app, _| app.move_history(false));
    finish_task(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.error);
        assert!(app.notice.contains("local.cfg"), "{}", app.notice);
        assert_eq!(app.undo_stack.len(), 1, "a refused undo can be tried again");
    });
    assert_eq!(repo.read("local.cfg"), "secret\n");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), ignored);
}
