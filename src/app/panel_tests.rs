//! Signing in again after a refusal, the built-in terminal, and dragging, in a real window.

use super::mouse_tests::{bounds, click, dialog, with_origin};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use gpui::{ClipboardItem, Modifiers, MouseButton, TestAppContext, VisualTestContext};

/// "alice:s3cret" in the Basic format Git sends.
const LOGIN: &str = "YWxpY2U6czNjcmV0";

fn act(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App)) {
    with(win, cx, |app| {
        app.error = false;
        run(app);
    });
    settle(win, cx);
}

/// Fills in the login that was asked for. Nothing is saved in the system keychain.
fn sign_in(win: Win, cx: &mut TestAppContext, password: &str) {
    assert_eq!(dialog(win, cx).0, "Git Credentials");
    act(win, cx, |app| {
        let dialog = app.dialog.as_mut().unwrap();
        (dialog.value, dialog.extra) = ("alice".into(), password.into());
        dialog.save_credentials = false;
        app.confirm_dialog();
    });
}

/// `main` is behind an `origin` that only answers after signing in.
fn private_origin() -> (Fixture, tempfile::TempDir) {
    let (repo, bare) = with_origin();
    repo.git(&["switch", "-c", "elsewhere"]);
    commit_file(&repo.root, "theirs.txt", "t\n", "theirs");
    repo.git(&["push", "origin", "elsewhere:main"]);
    repo.git(&["switch", "main"]);
    repo.git(&["branch", "-D", "elsewhere"]);
    repo.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let url = crate::test_server::serve_git(bare.path(), LOGIN);
    repo.git(&["remote", "set-url", "origin", &url]);
    // Keep the login helpers of this computer out of the test.
    repo.git(&["config", "credential.helper", ""]);
    (repo, bare)
}

#[test]
fn signing_in_finishes_the_pull_and_it_can_be_undone() {
    let (repo, bare) = private_origin();
    let before = repo.git(&["rev-parse", "HEAD"]);
    let theirs = git::head_of_ref(&bare.path().to_string_lossy(), "refs/heads/main").unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.execute_specific_pull_mode(PullMode::PullMerge));
    // A wrong password asks again and shows nothing of it.
    sign_in(win, cx, "wr0ng-pass");
    with(win, cx, |app| {
        assert!(app.error && !app.notice.contains("wr0ng-pass"), "{}", app.notice);
        assert!(app.activity_log.iter().all(|entry| !format!("{entry:?}").contains("wr0ng-pass")));
    });
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    sign_in(win, cx, "s3cret");
    with(win, cx, |app| {
        assert!(!app.error && app.dialog.is_none(), "{}", app.notice);
        assert!(app.activity_log.iter().all(|entry| !format!("{entry:?}").contains("s3cret")));
        assert_eq!(app.repo.commits[0].id, theirs);
    });
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), theirs);
    assert!(!repo.read(".git/config").contains("s3cret"));
    for (redo, commit) in [(false, &before), (true, &theirs)] {
        act(win, cx, |app| app.move_history(redo));
        with(win, cx, |app| assert!(!app.error, "{}", app.notice));
        assert_eq!(&repo.git(&["rev-parse", "HEAD"]), commit);
        assert_eq!(repo.git(&["status", "--porcelain"]), "");
    }
}

#[test]
fn a_pull_is_not_retried_after_the_branch_moved() {
    let (repo, _bare) = private_origin();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.execute_specific_pull_mode(PullMode::PullMerge));
    repo.git(&["switch", "topic"]);
    let before = repo.git(&["for-each-ref"]);
    sign_in(win, cx, "s3cret");
    with(win, cx, |app| assert!(app.error && app.notice.contains("changed"), "{}", app.notice));
    assert_eq!(repo.git(&["for-each-ref"]), before);
    assert!(!repo.dir.path().join("theirs.txt").exists());
}

#[test]
fn signing_in_still_asks_before_a_rebase_removes_merges() {
    let (repo, _bare) = private_origin();
    repo.git(&["merge", "--no-ff", "-m", "merge topic", "topic"]);
    repo.git(&["branch", "--unset-upstream"]);
    repo.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let pull = |app: &mut App| app.execute_specific_pull_mode(PullMode::PullRebase);
    act(win, cx, pull);
    act(win, cx, App::submit_toolbar_prompt);
    sign_in(win, cx, "s3cret");
    with(win, cx, |app| assert!(app.error && app.notice.contains("nothing was pulled"), "{}", app.notice));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    act(win, cx, pull);
    assert_eq!(dialog(win, cx).0, "Pull (rebase)");
}

/// A stand-in for a shell that writes every byte it receives to a file.
#[cfg(unix)]
pub(super) fn recorder(dir: &std::path::Path, name: &str) -> (String, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (program, log) = (dir.join(name), dir.join(format!("{name}.log")));
    std::fs::write(&program, "#!/bin/sh\nstty raw -echo\necho \"ready ${0##*/}\"\nexec cat > \"$0.log\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    (program.to_string_lossy().into_owned(), log)
}

#[cfg(unix)]
pub(super) fn received(cx: &mut TestAppContext, log: &std::path::Path, expected: &[u8]) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let got = std::fs::read(log).unwrap_or_default();
        if got == expected {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} is not {:?}",
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(expected)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
fn screen(app: &App, index: usize) -> String {
    let rows = app.terminals[index].snapshot(false);
    rows.iter().flat_map(|row| &row.spans).map(|span| span.text.as_str()).collect()
}

#[cfg(unix)]
pub(super) fn add_terminal(win: Win, cx: &mut TestAppContext, program: &str, name: &str) {
    with(win, cx, |app| {
        app.session.preferences.terminal_shell = program.into();
        app.spawn_terminal_tab();
        assert!(!app.error, "{}", app.notice);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !with(win, cx, |app| screen(app, app.active_terminal).contains(&format!("ready {name}"))) {
        assert!(std::time::Instant::now() < deadline, "{name} did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn keys_typed_in_the_terminal_reach_the_shell_and_nothing_else() {
    let repo = started();
    repo.write("a.txt", "edited\n");
    let tools = tempfile::tempdir().unwrap();
    let (program, log) = recorder(tools.path(), "one");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    add_terminal(win, cx, &program, "one");
    type_text(win, cx, "git é");
    keys(win, cx, "enter backspace tab escape up down right left home end delete ctrl-c ctrl-d ctrl-z ctrl-s");
    cx.write_to_clipboard(ClipboardItem::new_string("pasted\n\u{1b}text".into()));
    keys(win, cx, "cmd-v");
    let expected = "git é\r\x7f\t\x1b\x1b[A\x1b[B\x1b[C\x1b[D\x1b[H\x1b[F\x1b[3~\x03\x04\x1a\x13pasted\rtext";
    received(cx, &log, expected.as_bytes());
    with(win, cx, |app| {
        assert!(app.terminal_open && app.editing == Some(Field::Terminal), "escape belongs to the shell");
        assert!(app.task.is_none() && app.dialog.is_none());
    });
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");

    // Hiding the terminal keeps it running, and typing goes back to the app.
    keys(win, cx, "ctrl-`");
    with(win, cx, |app| assert!(!app.terminal_open && app.editing.is_none() && app.terminals.len() == 1));
    type_text(win, cx, "x");
    keys(win, cx, "ctrl-`");
    type_text(win, cx, "y");
    received(cx, &log, format!("{expected}y").as_bytes());
}

#[cfg(unix)]
#[test]
fn closing_a_terminal_keeps_typing_in_the_same_one() {
    let repo = started();
    let tools = tempfile::tempdir().unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let logs: Vec<_> = ["one", "two", "three"]
        .iter()
        .map(|name| {
            let (program, log) = recorder(tools.path(), name);
            add_terminal(win, cx, &program, name);
            log
        })
        .collect();
    click(win, cx, "term-tab-1");
    type_text(win, cx, "a");
    received(cx, &logs[1], b"a");
    // Closing one to the left, then one to the right.
    for (tab, typed, all) in [("term-tab-close-0", "b", "ab"), ("term-tab-close-1", "c", "abc")] {
        click(win, cx, tab);
        with(win, cx, |app| {
            assert_eq!(app.terminals[app.active_terminal].title, "two", "{tab}");
            assert!(app.editing == Some(Field::Terminal), "{tab}");
        });
        type_text(win, cx, typed);
        received(cx, &logs[1], all.as_bytes());
    }
    assert_eq!(std::fs::read(&logs[2]).unwrap(), b"", "nothing was typed elsewhere");
    click(win, cx, "term-tab-close-0");
    with(win, cx, |app| assert!(!app.terminal_open && app.terminals.is_empty() && app.editing.is_none()));
}

pub(super) fn drag(win: Win, cx: &mut TestAppContext, id: &str, by: (f32, f32)) {
    with(win, cx, |_| {});
    let from = bounds(win, cx, id).unwrap_or_else(|| panic!("{id} is not on screen")).center();
    // Stay inside the 1400 × 900 window.
    let inside = |at: gpui::Pixels, by: f32, size: f32| px((f32::from(at) + by).clamp(2., size - 2.));
    let to = point(inside(from.x, by.0, 1400.), inside(from.y, by.1, 900.));
    let none = Modifiers::default();
    let mut window = VisualTestContext::from_window(win.into(), cx);
    window.simulate_mouse_move(from, None, none);
    window.simulate_mouse_down(from, MouseButton::Left, none);
    window.simulate_mouse_move(to, MouseButton::Left, none);
    window.simulate_mouse_up(to, MouseButton::Left, none);
    // Moving on without the button must change nothing.
    window.simulate_mouse_move(from, None, none);
}

fn show_columns(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| {
        let preferences = &mut app.session.preferences;
        (preferences.show_col_ref, preferences.show_col_author, preferences.show_col_date) = (true, true, true);
    });
}

#[test]
fn letting_go_outside_the_window_ends_the_drag() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    show_columns(win, cx);
    with(win, cx, |_| {});
    for id in ["resize-sidebar", "hdr-col-author"] {
        let from = bounds(win, cx, id).unwrap().center();
        let (outside, back) = (point(px(-50.), px(-50.)), bounds(win, cx, "hdr-col-ref").unwrap().center());
        let state = |cx: &mut TestAppContext| {
            with(win, cx, |app| {
                let preferences = &app.session.preferences;
                (preferences.sidebar_width, normalized_graph_columns(&preferences.graph_col_order))
            })
        };
        let before = state(cx);
        let none = Modifiers::default();
        let mut window = VisualTestContext::from_window(win.into(), cx);
        window.simulate_mouse_down(from, MouseButton::Left, none);
        window.simulate_mouse_move(outside, MouseButton::Left, none);
        window.simulate_mouse_up(outside, MouseButton::Left, none);
        // Back over the window with no button held.
        window.simulate_mouse_move(back, None, none);
        assert_eq!(state(cx), before, "{id}");
        with(win, cx, |app| assert!(app.resizing.is_none() && app.dragging_graph_col.is_none(), "{id}"));
    }
}

#[test]
fn panels_follow_the_mouse_within_limits() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.activity_open = true);
    show_columns(win, cx);
    type Case = (&'static str, (f32, f32), f32, f32, fn(&Preferences) -> f32);
    let cases: [Case; 6] = [
        ("resize-sidebar", (1., 0.), 140., 420., |p| p.sidebar_width),
        ("resize-inspector", (-1., 0.), 260., 640., |p| p.inspector_width),
        ("resize-activity", (0., -1.), 90., 420., |p| p.activity_height),
        ("resize-col-ref", (1., 0.), 80., 360., |p| p.ref_col_width),
        ("resize-col-author", (-1., 0.), 70., 280., |p| p.author_col_width),
        ("resize-col-date", (-1., 0.), 70., 260., |p| p.date_col_width),
    ];
    for (id, (x, y), least, most, read) in cases {
        drag(win, cx, id, (-600. * x, -600. * y));
        assert_eq!(with(win, cx, |app| read(&app.session.preferences)), least, "{id} at its smallest");
        drag(win, cx, id, (25. * x, 25. * y));
        assert_eq!(with(win, cx, |app| read(&app.session.preferences)), least + 25., "{id} follows the mouse");
        drag(win, cx, id, (600. * x, 600. * y));
        assert_eq!(with(win, cx, |app| read(&app.session.preferences)), most, "{id} at its largest");
        drag(win, cx, id, (-60. * x, -60. * y));
        with(win, cx, |app| assert!(app.resizing.is_none()));
    }
}

#[test]
fn graph_columns_can_be_dragged_into_another_order() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    show_columns(win, cx);
    let order = |cx: &mut TestAppContext| {
        with(win, cx, |app| normalized_graph_columns(&app.session.preferences.graph_col_order))
    };
    let start = order(cx);
    let place = |cx: &mut TestAppContext, id: &str| bounds(win, cx, id).unwrap().center().x;
    let distance = f32::from(place(cx, "hdr-col-ref") - place(cx, "hdr-col-author"));
    drag(win, cx, "hdr-col-author", (distance, 0.));
    let moved = order(cx);
    let position = |list: &[GraphColumn], column| list.iter().position(|&c| c == column).unwrap();
    assert_eq!(position(&moved, GraphColumn::Author), position(&start, GraphColumn::Ref));
    let rest = |list: &[GraphColumn]| list.iter().copied().filter(|&c| c != GraphColumn::Author).collect::<Vec<_>>();
    assert_eq!(rest(&moved), rest(&start), "the others keep their order");
    with(win, cx, |_| {});
    assert!(place(cx, "hdr-col-author") < place(cx, "hdr-col-ref"));
    // Letting go where it started changes nothing.
    drag(win, cx, "hdr-col-author", (2., 0.));
    assert_eq!(order(cx), moved);
}

#[cfg(unix)]
#[test]
fn every_terminal_fits_the_panel() {
    let repo = started();
    let tools = tempfile::tempdir().unwrap();
    let (program, _) = recorder(tools.path(), "one");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    add_terminal(win, cx, &program, "one");
    add_terminal(win, cx, &program, "one");
    drag(win, cx, "resize-terminal", (0., 600.));
    with(win, cx, |app| assert_eq!(app.session.preferences.terminal_height, 120.));
    add_terminal(win, cx, &program, "one");
    let rows = |cx: &mut TestAppContext| {
        with(win, cx, |app| app.terminals.iter().map(|t| t.snapshot(false).len()).collect::<Vec<_>>())
    };
    assert_eq!(rows(cx), [4, 4, 4]);
    drag(win, cx, "resize-terminal", (0., -200.));
    let grown = rows(cx);
    assert!(grown[0] > 14 && grown.iter().all(|&n| n == grown[0]), "{grown:?}");
}

#[test]
fn a_private_repository_is_cloned_after_signing_in() {
    let (repo, _bare) = private_origin();
    let url = repo.git(&["remote", "get-url", "origin"]);
    let folder = tempfile::tempdir().unwrap();
    let dest = folder.path().canonicalize().unwrap().join("copy");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| {
        app.dialog("Clone repository", &url);
        app.dialog.as_mut().unwrap().extra = dest.to_string_lossy().into_owned();
        app.confirm_dialog();
    });
    assert!(!dest.exists());
    sign_in(win, cx, "s3cret");
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.repo.root, dest.to_string_lossy());
        assert_eq!(app.repo.commits[0].subject, "theirs");
        assert!(app.undo_stack.is_empty());
    });
    assert!(!std::fs::read_to_string(dest.join(".git/config")).unwrap().contains("s3cret"));
}
