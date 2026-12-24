//! Checks what each screen offers, so that the next step is always clear.

use super::merge_tests::{confirm, diverged, resolve, stopped};
use super::mouse_tests::{bounds, click};
use super::panel_tests::drag;
use super::window_tests::{keys, open, started, type_text, with};
use crate::*;
use git::ops_tests::commit_file;
use git::PendingOperation;
use gpui::TestAppContext;

#[test]
fn an_unfinished_merge_says_what_it_does_and_offers_one_way_forward() {
    let repo = diverged("main", "topic");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    assert!(bounds(win, cx, "commit-submit").is_some());
    confirm(win, cx, "Merge branch", "topic", |_| {});
    stopped(win, cx, PendingOperation::Merge);
    with(win, cx, |app| {
        let state = app.repo.operation_state.clone().unwrap();
        assert_eq!((&*state.title, &*state.current, &*state.incoming), ("Merging topic into main", "main", "topic"));
    });
    for shown in ["operation-current", "operation-incoming", "abort-operation"] {
        assert!(bounds(win, cx, shown).is_some(), "{shown}");
    }
    resolve(win, cx, "a.txt", "both\n");
    assert!(bounds(win, cx, "continue-operation").is_some());
    for hidden in ["operation-current", "commit-submit", "amend", "compose-commits-ai", "tab-stash-box"] {
        assert!(bounds(win, cx, hidden).is_none(), "{hidden}");
    }
    click(win, cx, "continue-operation");
    with(win, cx, |app| assert!(app.repo.operation_state.is_none(), "{}", app.notice));
    assert!(bounds(win, cx, "commit-submit").is_some());
}

#[test]
fn every_kind_of_operation_names_both_sides() {
    let repo = diverged("main", "topic");
    let topic = repo.git(&["log", "-1", "--format=%h %s", "topic"]);
    let main = repo.git(&["log", "-1", "--format=%h %s", "main"]);
    let state = || git::load(&repo.root).unwrap().operation_state.unwrap();

    let _ = git::run(&repo.root, &["rebase", "main", "topic"]);
    let found = state();
    assert_eq!(found.title, "Rebasing topic, commit 1 of 1");
    assert_eq!((found.current, found.incoming), (format!("{main}, and the commits already rebased"), topic.clone()));
    repo.git(&["rebase", "--abort"]);
    repo.git(&["switch", "main"]);

    let _ = git::run(&repo.root, &["cherry-pick", "topic"]);
    let found = state();
    assert_eq!((&*found.title, found.incoming), ("Cherry-picking onto main", topic.clone()));
    repo.git(&["cherry-pick", "--abort"]);

    let _ = git::run(&repo.root, &["revert", "--no-edit", "topic"]);
    let found = state();
    assert_eq!((&*found.title, found.incoming), ("Reverting a commit on main", format!("The code before {topic}")));
    repo.git(&["revert", "--abort"]);

    // A merge message written by the user names no branch.
    let _ = git::run(&repo.root, &["merge", "-m", "Don't lose 'this'", "topic"]);
    assert_eq!(state().incoming, topic);
}

#[test]
fn the_actions_menu_offers_conflicts_only_when_there_are_some() {
    let repo = diverged("main", "topic");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.actions_open = true);
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "Merge branch").is_some() && bounds(win, cx, "Resolve conflicts").is_none());
    click(win, cx, "Merge branch");
    with(win, cx, |app| {
        assert!(!app.actions_open && app.dialog.as_ref().unwrap().kind == "Merge branch");
        app.dialog = None;
    });
    confirm(win, cx, "Merge branch", "topic", |_| {});
    stopped(win, cx, PendingOperation::Merge);
    with(win, cx, |app| app.actions_open = true);
    with(win, cx, |_| {});
    click(win, cx, "Resolve conflicts");
    with(win, cx, |app| assert!(app.merge.is_some() && !app.actions_open));
    with(win, cx, |app| app.actions_open = true);
    with(win, cx, |_| {});
    click(win, cx, "close-actions");
    with(win, cx, |app| assert!(!app.actions_open));
}

#[test]
fn bisect_offers_only_the_steps_that_apply() {
    let repo = started();
    commit_file(&repo.root, "a.txt", "two\n", "second");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let shown = |cx: &mut TestAppContext| (0..5).filter(|n| bounds(win, cx, &format!("bisect-cmd-{n}")).is_some()).collect::<Vec<_>>();
    with(win, cx, |app| app.bisect_open = true);
    with(win, cx, |_| {});
    assert_eq!(shown(cx), [0]);
    click(win, cx, "bisect-cmd-0");
    with(win, cx, |app| {
        assert!(app.repo.is_bisecting, "{}", app.notice);
        app.bisect_open = true;
    });
    with(win, cx, |_| {});
    assert_eq!(shown(cx), [1, 2, 3, 4]);
    click(win, cx, "bisect-cmd-4");
    with(win, cx, |app| assert!(!app.repo.is_bisecting, "{}", app.notice));
}

#[test]
fn searching_files_reports_matches_only_after_a_search() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_grep);
    with(win, cx, |app| assert_eq!(app.grep_searched, None));
    type_text(win, cx, "absent");
    keys(win, cx, "enter");
    with(win, cx, |app| assert_eq!((app.grep_searched.as_deref(), app.grep_results.len()), (Some("absent"), 0)));
}

#[test]
fn typing_starts_at_the_beginning_of_a_field_that_shows_its_hint() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    // Clicking the middle of the hint must not place the cursor in it.
    click(win, cx, "Description");
    with(win, cx, |app| assert!(app.editing == Some(Field::Description) && app.cursor == 0));
    with(win, cx, |_| {});
    with(win, cx, |app| {
        let shown = app.active_text_layout.borrow();
        assert_eq!(shown.as_ref().unwrap().1.text(), "Description", "the hint stays until something is typed");
    });
    keys(win, cx, "right down end");
    type_text(win, cx, "why");
    with(win, cx, |app| assert_eq!((&*app.description, app.cursor), ("why", 3)));
}

#[test]
fn files_stay_visible_in_a_short_window() {
    let repo = started();
    for n in 0..8 {
        repo.write(&format!("new{n}.txt"), "x\n");
    }
    repo.git(&["add", "new0.txt"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.session.preferences.commit_box_height = 360.);
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_resize(gpui::size(px(1000.), px(650.)));
    with(win, cx, |_| {});
    let files = bounds(win, cx, "working-files").unwrap();
    assert!(files.size.height >= px(150.), "{files:?}");
    let submit = bounds(win, cx, "commit-submit").unwrap();
    assert!(submit.top() >= files.bottom() && submit.bottom() <= px(650. - 24.), "{submit:?}");
}

#[test]
fn discarding_everything_lists_each_file_once() {
    let repo = started();
    repo.write("new.txt", "x\n");
    for dir in ["dir", "empty"] {
        std::fs::create_dir(format!("{}/{dir}", repo.root)).unwrap();
    }
    repo.write("dir/a.txt", "x\n");
    let text = git::impact(&repo.root, "Discard all changes", "").unwrap().unwrap();
    assert_eq!((text.matches("new.txt").count(), text.matches("dir/").count(), text.matches("empty").count()), (1, 1, 1), "{text}");
}

#[test]
fn commits_from_a_moment_ago_have_no_stale_seconds() {
    let repo = started();
    let commit = git::load(&repo.root).unwrap().commits.remove(0);
    assert_eq!((&*commit.date, &*commit.committed_date), ("just now", "just now"));
}

#[test]
fn the_diff_buttons_all_fit_in_a_narrow_window() {
    let repo = started();
    repo.write("a.txt", "changed\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_resize(gpui::size(px(1000.), px(650.)));
    with(win, cx, |app| app.select_file("a.txt".into(), false));
    with(win, cx, |_| {});
    let edge = bounds(win, cx, "working-files").unwrap().left();
    for button in ["edit-file", "blame-toggle", "Split", "minimap-toggle", "close-file"] {
        let place = bounds(win, cx, button).unwrap_or_else(|| panic!("{button}"));
        assert!(place.right() <= edge, "{button} ends at {:?}, the panel at {edge:?}", place.right());
    }
}

#[test]
fn an_ai_explanation_is_a_centred_column_that_either_edge_resizes() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let text = "A long explanation that wraps. ".repeat(40);
    with(win, cx, |app| app.open_ai_result_tab("Commit explanation", &text));
    let column = |cx: &mut TestAppContext| {
        with(win, cx, |_| {});
        let found = bounds(win, cx, "ai-result-column").unwrap();
        (f32::from(found.size.width), f32::from(found.center().x))
    };
    assert_eq!(column(cx), (720., 700.));
    // Both edges stay under the mouse, so the width changes by twice the distance.
    drag(win, cx, "resize-ai-result-right", (50., 0.));
    assert_eq!(column(cx), (820., 700.));
    drag(win, cx, "resize-ai-result-left", (30., 0.));
    assert_eq!(column(cx), (760., 700.));
    drag(win, cx, "resize-ai-result-left", (600., 0.));
    assert_eq!(column(cx), (360., 700.));
    drag(win, cx, "resize-ai-result-right", (900., 0.));
    assert_eq!(column(cx), (1360., 700.));

    // A smaller window narrows the column without forgetting the chosen width.
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_resize(gpui::size(px(1000.), px(650.)));
    assert_eq!(column(cx), (960., 500.));
    with(win, cx, |app| assert_eq!(app.session.preferences.ai_result_width, 1360.));
    // Dragging starts from the width on screen.
    drag(win, cx, "resize-ai-result-right", (-50., 0.));
    assert_eq!(column(cx), (860., 500.));
    // The edges reach the bottom even when the text is short.
    let edge = bounds(win, cx, "resize-ai-result-left").unwrap();
    assert!(f32::from(edge.size.height) > 400., "{edge:?}");
}
