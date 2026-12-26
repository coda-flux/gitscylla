//! Keeping drafts between repositories, setting changes aside, and working while a server is slow.

use super::mouse_tests::{bounds, with_origin};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use gpui::{TestAppContext, VisualTestContext};

const BLOCKED: &str = "Uncommitted changes in the way";

fn act(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App)) {
    with(win, cx, run);
    settle(win, cx);
}

fn message(win: Win, cx: &mut TestAppContext) -> (String, String) {
    with(win, cx, |app| (app.summary.clone(), app.description.clone()))
}

fn has_toast(app: &App, title: &str) -> bool {
    app.toasts.iter().any(|toast| toast.title == title)
}

/// Accepts the offer to set changes aside, and waits for them to be put back.
fn accept(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| assert_eq!(app.dialog.as_ref().map(|d| d.kind.as_str()), Some(BLOCKED), "{}", app.notice));
    act(win, cx, App::confirm_dialog);
    settle(win, cx);
}

/// `topic` changes a.txt, and there is a staged, an unstaged, and an untracked change on `main`.
fn with_changes(topic: &str) -> Fixture {
    let repo = started();
    commit_file(&repo.root, "b.txt", "b\n", "b");
    commit_file(&repo.root, "c.txt", "c\n", "c");
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", topic, "topic work");
    repo.git(&["switch", "main"]);
    repo.write("b.txt", "staged\n");
    repo.git(&["add", "b.txt"]);
    repo.write("c.txt", "unstaged\n");
    repo.write("new.txt", "untracked\n");
    repo
}

const CHANGES: &str = "M  b.txt\n M c.txt\n?? new.txt";

fn status(repo: &Fixture) -> String {
    git::run(&repo.root, &["status", "--porcelain"]).unwrap().trim_end().to_string()
}

#[test]
fn each_repository_keeps_its_own_commit_message() {
    let (one, two) = (started(), started());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&one.root, &two.root]);
    keys(win, cx, "ctrl-shift-m");
    type_text(win, cx, "Half done");
    with(win, cx, |app| {
        app.description = "Line one\n\nLine two\n".into();
        app.stash_message = "for later".into();
    });
    let first = ("Half done".to_string(), "Line one\n\nLine two\n".to_string());
    act(win, cx, |app| app.open(two.root.clone()));
    assert_eq!(message(win, cx), Default::default());
    with(win, cx, |app| {
        assert!(app.stash_message.is_empty());
        app.summary = "Second".into();
    });
    act(win, cx, |app| app.open(one.root.clone()));
    assert_eq!(message(win, cx), first);
    with(win, cx, |app| assert_eq!(app.stash_message, "for later"));

    // Another window, like the next start of the app, finds both messages.
    win.update(cx, |app, window, cx| app.close_repo_tab(&one.root, window, cx)).unwrap();
    settle(win, cx);
    assert_eq!(message(win, cx).0, "Second");
    with(win, cx, App::save_draft);
    let again = open(cx, &[&one.root, &two.root]);
    assert_eq!(message(again, cx), first);
    assert_eq!(status(&one), "", "the draft is not one of the user's files");

    // A commit uses the message up.
    one.write("a.txt", "two\n");
    one.git(&["add", "a.txt"]);
    act(again, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    act(again, cx, App::commit);
    assert_eq!(one.git(&["show", "-s", "--format=%s"]), "Half done");
    assert!(!git::draft_path(&one.root).unwrap().exists());
}

fn unsaved(win: Win, cx: &mut TestAppContext) -> Vec<String> {
    let about = |toast: &ToastNotification| toast.title.starts_with("Could not save");
    with(win, cx, |app| app.toasts.iter().filter(|toast| about(toast)).map(|toast| format!("{}: {}", toast.title, toast.content)).collect())
}

/// Lets the next regular save happen at once, and returns the messages about failed saves.
fn save_now(win: Win, cx: &mut TestAppContext) -> Vec<String> {
    with(win, cx, |app| {
        app.toasts.clear();
        app.draft.checked = None;
    });
    settle(win, cx);
    unsaved(win, cx)
}

#[test]
fn a_message_that_cannot_be_saved_is_kept_reported_once_and_tried_again() {
    let (one, two) = (started(), started());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&one.root, &two.root]);
    let file = git::draft_path(&one.root).unwrap();
    with(win, cx, |app| app.summary = "Saved".into());
    assert!(save_now(win, cx).is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Saved\n");

    // Nothing can replace a folder with a file in it.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    std::fs::write(file.join("inside"), "").unwrap();
    with(win, cx, |app| (app.summary, app.description) = ("Newer".into(), "Why\n".into()));
    let [told] = save_now(win, cx).try_into().unwrap();
    assert!(told.starts_with("Could not save the commit message: ") && told.contains(file.to_str().unwrap()), "{told}");
    assert!(save_now(win, cx).is_empty(), "told once");

    // Another repository has its own message, and this one comes back.
    with(win, cx, |app| app.description.push_str("Because\n"));
    act(win, cx, |app| app.open(two.root.clone()));
    assert_eq!(message(win, cx), Default::default());
    act(win, cx, |app| app.open(one.root.clone()));
    assert_eq!(message(win, cx), ("Newer".into(), "Why\nBecause\n".into()));
    with(win, cx, |app| app.toasts.clear());
    // The first failure can also happen on the way to another repository.
    act(win, cx, |app| {
        app.draft.problem = Default::default();
        app.open(two.root.clone());
    });
    assert_eq!(unsaved(win, cx).len(), 1);
    act(win, cx, |app| app.open(one.root.clone()));

    std::fs::remove_dir_all(&file).unwrap();
    assert!(save_now(win, cx).is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Newer\nWhy\nBecause\n");
    // The next problem is a new one.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    with(win, cx, |app| (app.summary, app.description) = Default::default());
    assert_eq!(save_now(win, cx).len(), 1, "a message that cannot be removed would come back");
    std::fs::remove_dir(&file).unwrap();
    assert!(save_now(win, cx).is_empty());
}

#[test]
fn settings_that_cannot_be_saved_are_reported_once_and_tried_again() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let file = session_file_path();
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir(&file).unwrap();
    std::fs::write(file.join("inside"), "").unwrap();
    with(win, cx, |app| {
        app.detached_window = false; // Only the main window saves the settings.
        app.session.preferences.tab_size = 7;
        app.save();
    });
    let [told] = save_now(win, cx).try_into().unwrap();
    assert!(told.starts_with("Could not save the settings: ") && told.contains(file.to_str().unwrap()), "{told}");
    with(win, cx, |app| app.save());
    assert!(save_now(win, cx).is_empty(), "told once");

    std::fs::remove_dir_all(&file).unwrap();
    assert!(save_now(win, cx).is_empty());
    assert_eq!(Session::load().preferences.tab_size, 7, "saved without another change");
    let folder: Vec<_> = std::fs::read_dir(file.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(folder.iter().all(|name| !name.to_string_lossy().ends_with(".tmp")), "{folder:?}");
}

#[test]
fn an_amend_and_undo_survive_a_look_at_another_repository() {
    let (one, two) = (started(), started());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&one.root, &two.root]);
    act(win, cx, |app| app.action("Create branch", &["switch", "-c", "side"]));
    with(win, cx, |app| {
        app.summary = "My draft".into();
        app.toggle_amend();
        app.summary = "Better subject".into();
    });
    act(win, cx, |app| app.open(two.root.clone()));
    with(win, cx, |app| assert!(app.undo_stack.is_empty() && app.draft_before_amend.is_none()));
    act(win, cx, |app| app.open(one.root.clone()));
    with(win, cx, |app| {
        assert_eq!(app.summary, "Better subject");
        app.toggle_amend();
        assert_eq!(app.summary, "My draft");
        assert_eq!(app.undo_stack.len(), 1);
    });
    act(win, cx, App::perform_undo);
    assert_eq!(one.git(&["branch", "--show-current"]), "main");
}

#[test]
fn worktrees_have_separate_drafts() {
    let repo = started();
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().canonicalize().unwrap().join("tree").to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-b", "side", &tree]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.summary = "On main".into());
    act(win, cx, |app| app.open_worktree(&tree));
    assert_eq!(message(win, cx).0, "");
    with(win, cx, |app| app.summary = "On side".into());
    act(win, cx, |app| app.open(repo.root.clone()));
    assert_eq!(message(win, cx).0, "On main");
    act(win, cx, |app| app.open(tree.clone()));
    assert_eq!(message(win, cx).0, "On side");
}

#[test]
fn a_blocked_switch_merge_or_rebase_can_set_changes_aside() {
    let cx = &mut TestAppContext::single();
    for (name, args) in [
        ("Checkout branch", &["switch", "--", "topic"][..]),
        ("Merge branch", &["merge", "--no-edit", "--", "topic"]),
        ("Rebase branch", &["rebase", "--no-update-refs", "--no-autostash", "--", "topic"]),
    ] {
        let repo = with_changes("topic\n");
        if args[0] == "switch" {
            // Git switches unless a changed file differs between the branches.
            repo.write("b.txt", "one\ntwo\nthree\nfour\nfive\n");
            repo.git(&["commit", "-m", "longer", "b.txt"]);
            repo.write("b.txt", "one\ntwo\nthree\nfour\nmine\n");
            repo.git(&["add", "b.txt"]);
            let base = repo.git(&["rev-parse", "HEAD"]);
            let tree = tempfile::tempdir().unwrap();
            let path = tree.path().canonicalize().unwrap().join("tree").to_string_lossy().into_owned();
            repo.git(&["worktree", "add", "-B", "topic", &path, &base]);
            std::fs::write(format!("{path}/a.txt"), "topic\n").unwrap();
            std::fs::write(format!("{path}/b.txt"), "ONE\ntwo\nthree\nfour\nfive\n").unwrap();
            git::run(&path, &["commit", "-am", "topic"]).unwrap();
            repo.git(&["worktree", "remove", &path]);
        }
        let win = open(cx, &[&repo.root]);
        let before = status(&repo);
        act(win, cx, |app| app.action(name, args));
        with(win, cx, |app| {
            assert!(!app.toasts.iter().any(|toast| toast.variant == ToastVariant::Error), "the offer replaces the error");
        });
        assert_eq!(status(&repo), before, "{name}: nothing changes before the answer");
        accept(win, cx);
        with(win, cx, |app| assert!(has_toast(app, "Your changes are back") && !app.error, "{name}: {}", app.notice));
        assert_eq!(repo.read("a.txt"), "topic\n", "{name}");
        assert_eq!(status(&repo), CHANGES, "{name}: staging is kept too");
        assert_eq!(repo.git(&["stash", "list"]), "");
        if args[0] == "switch" {
            assert_eq!(repo.git(&["branch", "--show-current"]), "topic");
            assert_eq!(repo.read("b.txt"), "ONE\ntwo\nthree\nfour\nmine\n", "both edits are kept");
        }
    }
}

#[test]
fn changes_that_conflict_with_the_new_branch_stay_in_the_stash() {
    let repo = with_changes("topic\n");
    repo.write("a.txt", "mine\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.action("Checkout branch", &["switch", "--", "topic"]));
    accept(win, cx);
    assert_eq!(repo.git(&["branch", "--show-current"]), "topic");
    with(win, cx, |app| {
        assert!(app.error && app.notice.contains("stash@{0}"), "{}", app.notice);
        assert!(app.repo.has_conflicts());
        assert!(app.repo.set_aside.is_none());
    });
    assert_eq!(repo.git(&["show", "stash@{0}:a.txt"]), "mine");
}

#[test]
fn changes_come_back_after_a_conflicted_merge_is_over() {
    for abort in [true, false] {
        let repo = with_changes("topic\n");
        repo.git(&["stash", "-u"]);
        commit_file(&repo.root, "a.txt", "main\n", "main work");
        repo.git(&["stash", "pop", "--index"]);
        let cx = &mut TestAppContext::single();
        let win = open(cx, &[&repo.root]);
        act(win, cx, |app| app.action("Merge branch", &["merge", "--no-edit", "--", "topic"]));
        accept(win, cx);
        with(win, cx, |app| {
            assert!(app.repo.has_conflicts() && app.repo.set_aside.is_some(), "{}", app.notice);
            assert!(has_toast(app, "Your changes are in a stash"));
        });
        assert!(repo.git(&["stash", "list"]).contains("GitScylla: before Merge branch"));
        if abort {
            act(win, cx, |app| {
                app.dialog("Abort operation", "");
                app.confirm_dialog();
            });
        } else {
            repo.write("a.txt", "both\n");
            repo.git(&["add", "a.txt"]);
            act(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
            act(win, cx, App::continue_operation);
        }
        settle(win, cx);
        with(win, cx, |app| assert!(!app.error && app.repo.set_aside.is_none(), "{}", app.notice));
        assert_eq!(status(&repo), CHANGES, "abort: {abort}");
        assert_eq!(repo.git(&["stash", "list"]), "");
        assert_eq!(repo.read("a.txt"), if abort { "main\n" } else { "both\n" });
    }
}

#[test]
fn a_pull_can_set_changes_aside() {
    let (repo, _bare) = with_origin();
    repo.git(&["commit", "--allow-empty", "-m", "remote work"]);
    commit_file(&repo.root, "a.txt", "remote\n", "more");
    repo.git(&["push"]);
    repo.git(&["reset", "--hard", "HEAD~2"]);
    commit_file(&repo.root, "local.txt", "local\n", "local");
    repo.write("local.txt", "edited\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.execute_specific_pull_mode(PullMode::PullRebase));
    accept(win, cx);
    assert_eq!(repo.read("a.txt"), "remote\n");
    assert_eq!(status(&repo), " M local.txt");
}

/// Makes the remote hang, like a connection that never answers.
fn hang(repo: &Fixture, program: &str) {
    repo.git(&["config", &format!("remote.origin.{program}"), "sleep 60; false"]);
}

#[test]
fn work_continues_beside_a_stuck_fetch_and_a_push_waits_for_it() {
    let (repo, bare) = with_origin();
    hang(&repo, "uploadpack");
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let finish = |cx: &mut TestAppContext| {
        // Waits for the Git action only. The fetch is still stuck.
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while with(win, cx, |app| app.task.is_some()) {
            cx.background_executor.advance_clock(Duration::from_millis(45));
            cx.run_until_parked();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    keys(win, cx, "ctrl-l");
    with(win, cx, |app| {
        assert!(app.fetch.is_some());
        app.execute_specific_pull_mode(PullMode::PullMerge);
        assert!(app.task.is_none() && has_toast(app, "Not started yet"));
        app.execute_specific_pull_mode(PullMode::FetchAll);
        app.stage_all_changes_with_empty_dirs();
    });
    finish(cx);
    with(win, cx, |app| {
        app.summary = "Beside a fetch".into();
        app.commit_and_push();
    });
    finish(cx);
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "Beside a fetch");
    let toast = with(win, cx, |app| {
        assert!(app.push_after_fetch.is_some());
        let toast = app.fetch.as_ref().expect("still fetching").toast;
        assert!(app.toasts.iter().any(|shown| shown.id == toast), "other messages don't hide it");
        app.cancel_network_action(toast);
        toast
    });
    settle(win, cx);
    settle(win, cx);
    with(win, cx, |app| {
        assert!(!app.error && !app.toasts.iter().any(|shown| shown.id == toast), "{}", app.notice);
        assert!(has_toast(app, "Pushed Successfully"));
    });
    let pushed = git::run(&bare.path().to_string_lossy(), &["rev-parse", "main"]).unwrap();
    assert_eq!(pushed.trim(), repo.git(&["rev-parse", "HEAD"]));
}

#[test]
fn a_finished_fetch_shows_the_new_commits() {
    let (repo, bare) = with_origin();
    let other = tempfile::tempdir().unwrap();
    let clone = other.path().join("clone").to_string_lossy().into_owned();
    git::run(&other.path().to_string_lossy(), &["clone", &bare.path().to_string_lossy(), &clone]).unwrap();
    git::run(&clone, &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "--allow-empty", "-m", "theirs"]).unwrap();
    git::run(&clone, &["push"]).unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.execute_specific_pull_mode(PullMode::FetchAll));
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !with(win, cx, |app| app.repo.commits.iter().any(|commit| commit.subject == "theirs")) {
        settle(win, cx);
        assert!(std::time::Instant::now() < deadline, "the new commit never appeared");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_stuck_push_pull_or_clone_can_be_cancelled() {
    let (repo, bare) = with_origin();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    let head = repo.git(&["rev-parse", "HEAD"]);
    hang(&repo, "uploadpack");
    hang(&repo, "receivepack");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for name in ["Push", "Pull"] {
        with(win, cx, |app| {
            match name {
                "Push" => app.push_current_branch(),
                _ => app.execute_specific_pull_mode(PullMode::PullMerge),
            }
            let toast = app.task.as_ref().and_then(|task| task.toast).expect(name);
            // Anything else says what it is waiting for.
            app.perform_undo();
            app.stage_all_changes_with_empty_dirs();
            let busy: Vec<_> = app.toasts.iter().filter(|toast| toast.title == "Not started yet").collect();
            assert!(busy.len() == 1 && busy[0].content.contains(name), "{name}");
            // Long enough for Git to be waiting for the server.
            std::thread::sleep(Duration::from_millis(700));
            app.poll();
            assert!(app.task.is_some(), "{name} is stuck");
            app.cancel_network_action(toast);
            assert!(app.cancel_of_toast(toast).is_some_and(git::Cancel::requested));
        });
        settle(win, cx);
        with(win, cx, |app| {
            assert!(!app.error && app.dialog.is_none() && has_toast(app, &format!("{name} cancelled")), "{}", app.notice);
        });
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(status(&repo), "");
    }
    // Cloning removes what it had written.
    let parent = tempfile::tempdir().unwrap();
    let dest = parent.path().join("copy").to_string_lossy().into_owned();
    with(win, cx, |app| {
        app.dialog("Clone repository", &bare.path().to_string_lossy());
        app.dialog.as_mut().unwrap().extra = dest.clone();
        app.confirm_dialog();
        let toast = app.task.as_ref().and_then(|task| task.toast).unwrap();
        app.cancel_network_action(toast);
    });
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, repo.root));
    assert!(!std::path::Path::new(&dest).exists());
}

#[test]
fn the_cancel_message_stays_in_the_corner_and_blocks_clicks_below_it() {
    let (repo, _bare) = with_origin();
    hang(&repo, "uploadpack");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let running = with(win, cx, |app| {
        app.execute_specific_pull_mode(PullMode::FetchAll);
        app.fetch.as_ref().unwrap().toast
    });
    let corner = |cx: &mut TestAppContext| {
        with(win, cx, |_| {});
        bounds(win, cx, &format!("notice-toast-{running}")).unwrap()
    };
    let before = corner(cx);
    let later = with(win, cx, |app| app.push_toast(ToastVariant::Error, "Later", "message", 60_000));
    assert_eq!(corner(cx), before);
    let sections = with(win, cx, |app| app.sidebar_sections.clone());
    for id in [running, later] {
        let card = bounds(win, cx, &format!("notice-toast-{id}")).unwrap();
        // The left edge has no buttons of its own, and covers several section headers.
        let mut y = card.top() + px(4.);
        while y < card.bottom() {
            let at = gpui::point(card.left() + px(24.), y);
            VisualTestContext::from_window(win.into(), cx).simulate_click(at, Default::default());
            y += px(8.);
        }
    }
    with(win, cx, |app| {
        assert!(app.sidebar_sections == sections, "a click went through the message");
        app.cancel_network_action(running);
    });
    settle(win, cx);
}

/// A merge that stopped at a conflict, with the changes from `with_changes` set aside.
fn stopped_merge(cx: &mut TestAppContext) -> Fixture {
    let repo = with_changes("topic\n");
    repo.git(&["stash", "-u"]);
    commit_file(&repo.root, "a.txt", "main\n", "main work");
    repo.git(&["stash", "pop", "--index"]);
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.action("Merge branch", &["merge", "--no-edit", "--", "topic"]));
    accept(win, cx);
    with(win, cx, |app| assert!(app.repo.set_aside.is_some()));
    win.update(cx, |_, window, _| window.remove_window()).unwrap();
    repo
}

#[test]
fn changes_come_back_after_a_restart() {
    for finished_elsewhere in [false, true] {
        let cx = &mut TestAppContext::single();
        let repo = stopped_merge(cx);
        if finished_elsewhere {
            repo.git(&["merge", "--abort"]);
        }
        let win = open(cx, &[&repo.root]);
        if !finished_elsewhere {
            with(win, cx, |app| assert!(app.repo.set_aside.is_some() && app.repo.has_conflicts()));
            act(win, cx, |app| {
                app.dialog("Abort operation", "");
                app.confirm_dialog();
            });
        }
        settle(win, cx);
        settle(win, cx);
        assert_eq!(status(&repo), CHANGES, "finished elsewhere: {finished_elsewhere}");
        assert_eq!(repo.git(&["stash", "list"]), "");
        with(win, cx, |app| assert!(app.repo.set_aside.is_none() && !app.error, "{}", app.notice));
        // A second window that is a moment late has nothing left to do.
        assert_eq!(git::put_back_changes_set_aside(&repo.root, "already restored"), Ok(()));
        assert_eq!(status(&repo), CHANGES);
    }
}

#[test]
fn changes_are_not_put_on_another_branch_after_a_restart() {
    let cx = &mut TestAppContext::single();
    let repo = stopped_merge(cx);
    repo.git(&["merge", "--abort"]);
    repo.git(&["switch", "topic"]);
    let win = open(cx, &[&repo.root]);
    settle(win, cx);
    settle(win, cx);
    with(win, cx, |app| assert!(has_toast(app, "You still have changes in a stash")));
    assert_eq!(status(&repo), "?? new.txt");
    assert!(repo.git(&["stash", "list"]).contains("GitScylla: before Merge branch"));
    // It is only said once.
    let again = open(cx, &[&repo.root]);
    settle(again, cx);
    with(again, cx, |app| assert!(!has_toast(app, "You still have changes in a stash")));
}

#[test]
fn a_reload_ignores_changes_that_are_still_set_aside() {
    let repo = with_changes("topic\n");
    let ids = || git::load(&repo.root).unwrap().stash_ids;
    let (result, aside) = git::with_changes_aside(&repo.root, "Test", || {
        assert_eq!(ids().len(), 1);
        assert_eq!(git::changes_set_aside(&repo.root, &ids()), None);
        let (nested, _) = git::with_changes_aside(&repo.root, "Second", || Ok(String::new()));
        assert!(nested.unwrap_err().contains("already setting changes aside"));
        Ok(String::new())
    });
    assert!(result.is_ok());
    assert_eq!(aside, Some(git::Aside::PutBack));
    assert_eq!(status(&repo), CHANGES);
    assert!(!repo.dir.path().join(".git/GITSCYLLA_ASIDE").exists());
}

#[test]
fn quitting_during_an_action_asks_first() {
    const QUIT: &str = "Quit while Git is working";
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let kind = |cx: &mut TestAppContext| with(win, cx, |app| app.dialog.as_ref().map(|dialog| dialog.kind.clone()));
    let close = |cx: &mut TestAppContext| VisualTestContext::from_window(win.into(), cx).simulate_close();
    // Reading the repository can stop at any time.
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    assert!(close(cx));
    settle(win, cx);

    with(win, cx, |app| app.action("Create branch", &["switch", "-c", "slow"]));
    assert!(!close(cx));
    assert_eq!(kind(cx).as_deref(), Some(QUIT));
    keys(win, cx, "enter");
    assert_eq!(kind(cx).as_deref(), Some(QUIT), "Enter must not quit");
    with(win, cx, |app| {
        app.confirm_dialog();
        assert!(app.dialog.is_none() && app.quit == app::file_editor::Quit::Agreed);
        assert!(!app.guard_quit(), "the answer counts");
        // Another window may ask as well, and then quitting starts again.
        assert!(!app.guard_quit(), "this action needs no second answer");
    });
    settle(win, cx);
    with(win, cx, |app| {
        assert!(app.quit == app::file_editor::Quit::No);
        app.action("Create branch", &["switch", "-c", "slower"]);
        assert!(app.guard_quit(), "the next action asks again");
        app.dialog = None;
    });
    settle(win, cx);
    assert!(close(cx), "nothing is running any more");
}

#[test]
fn changes_come_back_after_a_rebase_in_a_worktree_and_a_restart() {
    for abort in [true, false] {
        let repo = started();
        commit_file(&repo.root, "b.txt", "b\n", "b");
        repo.git(&["branch", "topic"]);
        commit_file(&repo.root, "a.txt", "main\n", "main work");
        let place = tempfile::tempdir().unwrap();
        let tree = place.path().canonicalize().unwrap().join("tree").to_string_lossy().into_owned();
        repo.git(&["worktree", "add", &tree, "topic"]);
        commit_file(&tree, "a.txt", "topic\n", "topic work");
        std::fs::write(format!("{tree}/b.txt"), "unfinished\n").unwrap();
        let git = |args: &[&str]| git::run(&tree, args).unwrap().trim().to_owned();

        let cx = &mut TestAppContext::single();
        let win = open(cx, &[&tree]);
        act(win, cx, |app| app.action("Rebase branch", &["rebase", "main"]));
        accept(win, cx);
        with(win, cx, |app| assert!(app.repo.set_aside.is_some() && app.repo.has_conflicts(), "{}", app.notice));
        win.update(cx, |_, window, _| window.remove_window()).unwrap();

        // The main folder has the same stash list, but it is not where the changes belong.
        let main = open(cx, &[&repo.root]);
        settle(main, cx);
        with(main, cx, |app| assert!(app.repo.set_aside.is_none() && app.repo.stashes.len() == 1));
        assert_eq!(status(&repo), "");

        let win = open(cx, &[&tree]);
        if abort {
            act(win, cx, |app| {
                app.dialog("Abort operation", "");
                app.confirm_dialog();
            });
        } else {
            std::fs::write(format!("{tree}/a.txt"), "both\n").unwrap();
            git(&["add", "a.txt"]);
            act(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
            act(win, cx, App::continue_operation);
        }
        settle(win, cx);
        settle(win, cx);
        with(win, cx, |app| assert!(!app.error && app.repo.set_aside.is_none(), "{}", app.notice));
        assert_eq!(git(&["status", "--porcelain"]), "M b.txt", "abort: {abort}");
        assert_eq!(git(&["stash", "list"]), "");
        assert_eq!(git(&["branch", "--show-current"]), "topic");
    }
}
