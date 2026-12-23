//! Shortcuts, Escape, and long runs of random keys in a real window.

use super::state_tests::Fixture;
use super::window_tests::{busy_repo, is_open, keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::patch_tests::Random;
use gpui::TestAppContext;

/// The cursor must always point between two characters of the field being edited.
fn check_cursor(app: &App, what: &str) {
    if let Some(text) = app.editing.and_then(|field| app.field_text(field)) {
        for at in [app.cursor, app.selection_anchor] {
            assert!(text.is_char_boundary(at.min(text.len())), "{what}: {at} in {text:?}");
        }
    }
}

/// Nothing that opens a file picker, another program, the keychain, or a shell.
const KEYS: [&str; 78] = [
    "escape", "escape", "escape", "enter", "tab", "shift-tab", "backspace", "delete", "left", "right", "up", "down", "home", "end",
    "shift-left", "shift-right", "shift-up", "shift-down", "shift-home", "shift-end", "alt-left", "alt-right", "alt-backspace",
    "alt-up", "alt-down", "pageup", "pagedown", "ctrl-left", "ctrl-right", "ctrl-up", "ctrl-down", "ctrl-a", "ctrl-c", "ctrl-x",
    "ctrl-v", "ctrl-z", "ctrl-shift-z", "ctrl-y", "ctrl-f", "ctrl-shift-f", "ctrl-alt-f", "ctrl-h", "ctrl-g", "ctrl-shift-g",
    "ctrl-j", "ctrl-k", "ctrl-p", "ctrl-w", "ctrl-shift-t", "ctrl-t", "ctrl-tab", "ctrl-shift-tab", "ctrl-shift-]", "ctrl-1",
    "ctrl-2", "ctrl-=", "ctrl--", "ctrl-0", "ctrl-b", "ctrl-\\", "ctrl-shift-s", "ctrl-shift-u", "ctrl-shift-m", "ctrl-enter",
    "ctrl-s", "ctrl-r", "ctrl-alt-o", "j", "k", "a", "space", "\"", "(", "1", "/", "é", "🎉", ".",
];

fn press_random_keys(seed: u64) {
    let (repo, other) = (busy_repo(), started());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root, &other.root]);
    let mut random = Random(seed);
    let mut pressed: Vec<&str> = Vec::new();
    for step in 0..220 {
        if step % 20 == 0 {
            with(win, cx, |app| {
                if app.real() && app.task.is_none() && app.dialog.is_none() {
                    match random.below(4) {
                        0 => app.open_file_editor("a.txt".into()),
                        1 => app.select_file("a.txt".into(), false),
                        2 if !app.repo.commits.is_empty() => app.select_commit(0),
                        _ => app.select_stash("stash@{0}"),
                    }
                }
            });
        }
        let key = KEYS[random.below(KEYS.len())];
        // The palette can start other programs.
        if key.contains("enter") && with(win, cx, |app| app.palette_open || app.tab == "Repository Management") {
            continue;
        }
        pressed.push(key);
        if key.chars().count() == 1 || key == "space" {
            type_text(win, cx, if key == "space" { " " } else { key });
        } else {
            keys(win, cx, key);
        }
        let recent = &pressed[pressed.len().saturating_sub(12)..];
        assert!(is_open(win, cx), "seed {seed}: {recent:?}");
        settle(win, cx);
        with(win, cx, |app| check_cursor(app, &format!("seed {seed}: {recent:?}")));
    }
    // Escape always leads back out, except that unsaved edits ask first.
    for _ in 0..25 {
        keys(win, cx, "escape");
        settle(win, cx);
    }
    with(win, cx, |app| {
        assert!(app.editing.is_none() && !app.has_focused_popup() && !app.settings, "seed {seed}");
        assert!(app.file.is_empty() || app.file_editor.as_ref().is_some_and(|editor| editor.dirty), "seed {seed}: {}", app.file);
    });
    for repo in [&repo, &other] {
        repo.git(&["fsck", "--connectivity-only"]);
    }
}

#[test]
fn random_keys_never_break_the_window_1() {
    press_random_keys(1);
}

#[test]
fn random_keys_never_break_the_window_2() {
    press_random_keys(2);
}

#[test]
fn random_keys_never_break_the_window_3() {
    press_random_keys(3);
}

#[test]
fn escape_clears_one_thing_at_a_time() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.solo_branch("main", false);
        app.ref_filter = "ma".into();
        app.select_commit(0);
        app.select_file("a.txt".into(), false);
        app.toggle_blame();
        app.diff_search_open = true;
        app.toolbar_prompt = Some(ToolbarPrompt::NoRemote { op: "push" });
    });
    let state = |win: Win, cx: &mut TestAppContext| {
        with(win, cx, |app| {
            [
                app.toolbar_prompt.is_some(), app.diff_search_open, app.blame_lines.is_some(), !app.file.is_empty(),
                !app.ref_filter.is_empty(), app.solo_branch.is_some(),
            ]
        })
    };
    for cleared in 0..=6 {
        assert_eq!(state(win, cx), std::array::from_fn(|n| n >= cleared), "after {cleared}");
        keys(win, cx, "escape");
    }
}

fn three_tabs() -> [Fixture; 3] {
    [started(), started(), started()]
}

#[test]
fn tabs_close_reopen_and_switch_with_the_keyboard() {
    let repos = three_tabs();
    let [a, b, c] = repos.each_ref().map(|repo| repo.root.as_str());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[a, b, c]);
    let press = |win: Win, cx: &mut TestAppContext, stroke: &str, expected: &str| {
        keys(win, cx, stroke);
        settle(win, cx);
        with(win, cx, |app| assert_eq!(app.repo.root, expected, "{stroke}: {}", app.notice));
    };
    press(win, cx, "ctrl-2", b);
    press(win, cx, "ctrl-tab", c);
    press(win, cx, "ctrl-tab", a);
    press(win, cx, "ctrl-shift-tab", c);
    press(win, cx, "ctrl-9", c);
    keys(win, cx, "ctrl-w");
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.session.open_tabs, [a, b]));
    press(win, cx, "ctrl-shift-t", c);
    with(win, cx, |app| assert_eq!(app.session.open_tabs, [a, b, c]));

    with(win, cx, |app| app.close_repo_tabs_to_right(a));
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.root, a, "the open tab was closed");
        assert_eq!(app.session.open_tabs, [a]);
        app.close_repo_tabs_to_right(a);
    });
    press(win, cx, "ctrl-shift-t", c);
    press(win, cx, "ctrl-shift-t", b);
    with(win, cx, |app| app.close_other_repo_tabs(c));
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!((app.repo.root.as_str(), app.session.open_tabs.len()), (c, 1));
        assert!(app.task.is_none());
    });
}

#[test]
fn a_draft_keeps_its_tab_and_the_closed_tabs() {
    let repos = three_tabs();
    let [a, b, c] = repos.each_ref().map(|repo| repo.root.as_str());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[a, b, c]);
    keys(win, cx, "ctrl-3");
    settle(win, cx);
    keys(win, cx, "ctrl-w");
    settle(win, cx);
    keys(win, cx, "ctrl-1");
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.root, a);
        app.open_file_editor("a.txt".into());
        let editor = app.file_editor.as_mut().unwrap();
        editor.text.push_str("draft\n");
        editor.dirty = true;
        app.close_other_repo_tabs(b);
        assert_eq!(app.dialog.take().unwrap().kind, "Discard unsaved edits");
        assert_eq!(app.session.open_tabs, [a, b]);
        app.reopen_closed_tab();
        assert_eq!(app.dialog.take().unwrap().kind, "Discard unsaved edits");
        app.file_editor.as_mut().unwrap().dirty = false;
        app.file_editor = None;
        app.reopen_closed_tab();
    });
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, c, "a refused reopen does not forget the tab"));
}

#[test]
fn repository_shortcuts_only_work_while_it_is_on_screen() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    repo.write("a.txt", "two\n");
    repo.write("b.txt", "new\n");
    keys(win, cx, "ctrl-r");
    settle(win, cx);
    with(win, cx, |app| app.action("Stage", &["add", "a.txt"]));
    settle(win, cx);
    with(win, cx, |app| app.summary = "Hidden".into());
    let state = |repo: &Fixture| (repo.git(&["rev-parse", "HEAD"]), repo.git(&["status", "--porcelain"]));
    let before = state(&repo);
    for hide in ["ctrl-,", "ctrl-t"] {
        keys(win, cx, hide);
        for stroke in ["ctrl-enter", "ctrl-shift-s", "ctrl-shift-u", "ctrl-l", "ctrl-z", "ctrl-shift-z", "ctrl-y"] {
            keys(win, cx, stroke);
            with(win, cx, |app| assert!(app.task.is_none(), "{hide} {stroke}"));
        }
        assert_eq!(state(&repo), before, "{hide}");
        with(win, cx, |app| {
            app.settings = false;
            app.tab = "Graph".into();
        });
    }
    keys(win, cx, "ctrl-shift-s");
    settle(win, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  a.txt\nA  b.txt");
    keys(win, cx, "ctrl-shift-u");
    settle(win, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    keys(win, cx, "ctrl-shift-s");
    settle(win, cx);
    keys(win, cx, "ctrl-enter");
    settle(win, cx);
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "Hidden");
}

#[test]
fn a_tab_stays_open_while_its_git_action_runs() {
    let repos = three_tabs();
    let [a, b, c] = repos.each_ref().map(|repo| repo.root.as_str());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[a, b, c]);
    with(win, cx, |app| {
        app.closed_tabs = vec![c.to_string()];
        app.action("Create branch", &["branch", "x"]);
        assert!(app.task.is_some());
    });
    for close in [0, 1, 2, 3] {
        if close == 0 {
            // The key must arrive before the action's result does.
            win.update(cx, |app, window, cx| app.close_repo_tab(a, window, cx)).unwrap();
        }
        with(win, cx, |app| {
            match close {
                1 => app.close_other_repo_tabs(b),
                2 => {
                    app.session.open_tabs.rotate_left(1);
                    app.close_repo_tabs_to_right(b);
                    app.session.open_tabs.rotate_right(1);
                }
                3 => app.reopen_closed_tab(),
                _ => {}
            }
            assert_eq!(app.session.open_tabs, [a, b, c], "{close}");
            assert_eq!(app.closed_tabs, [c], "{close}");
            assert!(app.error && app.notice.starts_with("Wait"), "{close}: {}", app.notice);
        });
    }
    settle(win, cx);
    win.update(cx, |app, window, cx| app.close_repo_tab(a, window, cx)).unwrap();
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.root, b);
        assert_eq!(app.session.open_tabs, [b, c]);
    });
}
